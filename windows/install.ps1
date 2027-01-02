<#
.SYNOPSIS
    Installs or updates AOOSTAR LCD in an administrator-only folder.

.DESCRIPTION
    Run from an elevated PowerShell (Run as administrator). Copies the full
    portable dist tree (the folder containing aster-launcher.exe, bin\,
    hwbridge\, cfg\, fonts\ and launcher.toml) to -Destination (default
    C:\Program Files\AOOSTAR LCD), preserving an existing launcher.toml and
    logs\ folder on updates, then locks the destination ACL down to SYSTEM and
    Administrators (Full control) and Users (Read + Execute) using well-known
    SIDs. The launcher runs elevated and its startup guard refuses to start
    from any folder that non-administrators can modify.

.PARAMETER Source
    Folder containing aster-launcher.exe (default: this script's folder, i.e.
    an extracted zip root or dist\ folder).

.PARAMETER Destination
    Install folder (default: $env:ProgramFiles\AOOSTAR LCD). Must not be a
    drive root, the source folder itself or one of the protected Windows
    system folders.

.PARAMETER NoLaunch
    Do not start aster-launcher.exe after installing.

.EXAMPLE
    .\install.ps1

.EXAMPLE
    .\install.ps1 -Source .\dist -Destination 'D:\Programs\AOOSTAR LCD' -NoLaunch
#>
[CmdletBinding()]
param(
    [string]$Source = '',
    [string]$Destination = '',
    [switch]$NoLaunch
)

$ErrorActionPreference = 'Stop'

# 1. Require an elevated Administrator PowerShell.
$identity = [System.Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object System.Security.Principal.WindowsPrincipal($identity)
if (-not $principal.IsInRole([System.Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run install.ps1 from an elevated PowerShell (right-click PowerShell -> Run as administrator).'
}

# 2. Resolve and validate paths.
if ([string]::IsNullOrWhiteSpace($Source)) {
    $Source = $PSScriptRoot
}
if ([string]::IsNullOrWhiteSpace($Destination)) {
    $Destination = Join-Path $env:ProgramFiles 'AOOSTAR LCD'
}
if (-not (Test-Path -LiteralPath $Source -PathType Container)) {
    throw "Source folder not found: $Source"
}

$Source = (Resolve-Path -LiteralPath $Source).Path.TrimEnd('\', '/')
$Destination = [System.IO.Path]::GetFullPath($Destination).TrimEnd('\', '/')

if ([string]::IsNullOrWhiteSpace($Destination)) {
    throw 'Destination must not be empty.'
}
$destRoot = [System.IO.Path]::GetPathRoot($Destination).TrimEnd('\', '/')
if ($Destination -eq $destRoot) {
    throw "Refusing to install into a drive root: $Destination"
}
if ($Destination -ieq $Source) {
    throw "Destination must differ from the source folder: $Destination"
}
if ($Destination.StartsWith($Source + '\', [System.StringComparison]::OrdinalIgnoreCase)) {
    throw "Destination must not be inside the source folder: $Destination"
}
if ($Source.StartsWith($Destination + '\', [System.StringComparison]::OrdinalIgnoreCase)) {
    throw "Source must not be inside the destination folder: $Source"
}
foreach ($protected in @($env:SystemRoot, $env:ProgramFiles, ${env:ProgramFiles(x86)})) {
    if (-not [string]::IsNullOrWhiteSpace($protected)) {
        $protectedPath = [System.IO.Path]::GetFullPath($protected).TrimEnd('\', '/')
        if ($Destination -ieq $protectedPath) {
            throw "Refusing to use a protected Windows system folder as the install folder: $Destination"
        }
    }
}

# 3. Validate the source tree before touching any existing install.
$requiredDirs = @('bin', 'hwbridge', 'cfg', 'fonts')
$requiredFiles = @(
    'aster-launcher.exe',
    'bin\aster-sysinfo.exe',
    'bin\asterctl.exe',
    'hwbridge\HwBridge.exe'
)
foreach ($dir in $requiredDirs) {
    $path = Join-Path $Source $dir
    if (-not (Test-Path -LiteralPath $path -PathType Container)) {
        throw "Source is not a complete AOOSTAR LCD dist folder (missing $path)."
    }
}
foreach ($file in $requiredFiles) {
    $path = Join-Path $Source $file
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "Source is not a complete AOOSTAR LCD dist folder (missing $path)."
    }
}
if (-not (Test-Path -LiteralPath (Join-Path $Source 'launcher.toml') -PathType Leaf) -and
    -not (Test-Path -LiteralPath (Join-Path $Destination 'launcher.toml') -PathType Leaf)) {
    Write-Warning 'Source has no launcher.toml; the launcher will create defaults on first start.'
}

# 4. Refuse to update while the launcher (or a running copy) is using the files.
$running = @(Get-Process -Name 'aster-launcher' -ErrorAction SilentlyContinue)
if ($running.Count -gt 0) {
    throw 'aster-launcher.exe is running. Quit it first (tray menu Quit, or Quit in the launcher window), then run install.ps1 again.'
}
if (Test-Path -LiteralPath $Destination -PathType Leaf) {
    throw "Destination exists and is not a folder: $Destination"
}

$preserveDir = Join-Path ([System.IO.Path]::GetTempPath()) ('aoostar-install-' + [Guid]::NewGuid().ToString('N'))
$preservedToml = $null
$preservedLogs = $null
$icacls = Join-Path $env:SystemRoot 'System32\icacls.exe'

try {
    # 5. Preserve user state across updates, then copy the complete dist tree.
    if (Test-Path -LiteralPath $Destination -PathType Container) {
        New-Item -ItemType Directory -Force -Path $preserveDir | Out-Null
        $existingToml = Join-Path $Destination 'launcher.toml'
        if (Test-Path -LiteralPath $existingToml -PathType Leaf) {
            $preservedToml = Join-Path $preserveDir 'launcher.toml'
            Copy-Item -LiteralPath $existingToml -Destination $preservedToml -Force
        }
        $existingLogs = Join-Path $Destination 'logs'
        if (Test-Path -LiteralPath $existingLogs -PathType Container) {
            $preservedLogs = Join-Path $preserveDir 'logs'
            Copy-Item -LiteralPath $existingLogs -Destination $preservedLogs -Recurse -Force
        }
        try {
            Remove-Item -LiteralPath $Destination -Recurse -Force -ErrorAction Stop
        } catch {
            throw "Cannot replace $Destination - close any program using files there and try again. $($_.Exception.Message)"
        }
    }

    New-Item -ItemType Directory -Force -Path $Destination | Out-Null
    Get-ChildItem -LiteralPath $Source -Force | ForEach-Object {
        Copy-Item -LiteralPath $_.FullName -Destination $Destination -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path (Join-Path $Destination 'cfg\sensors') | Out-Null

    if ($preservedToml) {
        Write-Host 'Keeping existing launcher.toml...'
        Copy-Item -LiteralPath $preservedToml -Destination (Join-Path $Destination 'launcher.toml') -Force
    }
    if ($preservedLogs) {
        Write-Host 'Keeping existing logs...'
        Copy-Item -LiteralPath $preservedLogs -Destination (Join-Path $Destination 'logs') -Recurse -Force
    }

    # 6. Lock down the ACL using locale-independent well-known SIDs:
    #    SYSTEM (S-1-5-18) and Administrators (S-1-5-32-544): Full control;
    #    Users (S-1-5-32-545): Read + Execute. Remove inherited ACEs, apply
    #    recursively to every file/subfolder, and make Administrators the
    #    owner (the elevated launcher's startup guard checks owner + DACL).
    Write-Host 'Locking down permissions...'
    # Lock the destination folder itself: remove inherited ACEs and grant only
    # SYSTEM/Administrators Full and Users Read+Execute (locale-independent
    # well-known SIDs, inheritable to new children).
    & $icacls $Destination /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-32-545:(OI)(CI)RX' /Q | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "icacls failed to set the destination ACL (exit code $LASTEXITCODE)."
    }
    # Reset every existing child (files and subfolders) to inherit only that
    # locked-down ACL, removing any copied explicit ACEs. Process shortest
    # paths first so each parent is reset before its children.
    $childItems = @(Get-ChildItem -LiteralPath $Destination -Recurse -Force | Sort-Object { $_.FullName.Length })
    foreach ($child in $childItems) {
        & $icacls $child.FullName /reset /Q | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "icacls failed to reset the ACL on $($child.FullName) (exit code $LASTEXITCODE)."
        }
    }
    & $icacls $Destination /setowner '*S-1-5-32-544' /T /C /Q | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "icacls failed to set the folder owner to Administrators (exit code $LASTEXITCODE)."
    }

    # 7. Verify the owner and ACLs on every installed item.
    # Raw mask bits (the FileSystemRights enum's Write/Modify values are
    # cumulative and include read bits, so test the individual rights bits).
    $writeMask = 0x2 -bor 0x4 -bor 0x10 -bor 0x40 -bor 0x100 -bor 0x10000 -bor
        0x40000 -bor 0x80000 -bor 0x01000000 -bor 0x10000000 -bor 0x40000000
    $allowedSids = @('S-1-5-18', 'S-1-5-32-544', 'S-1-5-32-545')
    $items = @(Get-Item -LiteralPath $Destination -Force) + @(Get-ChildItem -LiteralPath $Destination -Recurse -Force)
    foreach ($item in $items) {
        $acl = Get-Acl -LiteralPath $item.FullName
        $ownerSid = $acl.GetOwner([System.Security.Principal.SecurityIdentifier]).Value
        if ($ownerSid -ne 'S-1-5-32-544') {
            throw "ACL verification failed for $($item.FullName): owner is $ownerSid, expected S-1-5-32-544."
        }
        $rules = @($acl.GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier]))
        if ($rules.Count -ne 3) {
            throw "ACL verification failed for $($item.FullName): expected 3 explicit ACEs, found $($rules.Count)."
        }
        foreach ($rule in $rules) {
            $sid = $rule.IdentityReference.Value
            if ($allowedSids -notcontains $sid) {
                throw "ACL verification failed for $($item.FullName): unexpected trustee $sid."
            }
            if ($rule.AccessControlType -ne [System.Security.AccessControl.AccessControlType]::Allow) {
                throw "ACL verification failed for $($item.FullName): unexpected ACE type $($rule.AccessControlType)."
            }
            $rights = [int]$rule.FileSystemRights
            if ($sid -eq 'S-1-5-32-545') {
                if (($rights -band $writeMask) -ne 0) {
                    throw "ACL verification failed for $($item.FullName): Users has write rights ($($rule.FileSystemRights))."
                }
            } elseif (($rights -band $writeMask) -eq 0) {
                throw "ACL verification failed for $($item.FullName): $sid has no write rights ($($rule.FileSystemRights))."
            }
        }
    }

    Write-Host ''
    Write-Host "AOOSTAR LCD installed to: $Destination"
    Write-Host 'The folder is now writable only by Administrators/SYSTEM (Users have read + execute).'

    # 8. Optionally launch the installed launcher (never start a duplicate).
    $installedExe = Join-Path $Destination 'aster-launcher.exe'
    if ($NoLaunch) {
        Write-Host "Launch later with: `"$installedExe`""
    } else {
        $running = @(Get-Process -Name 'aster-launcher' -ErrorAction SilentlyContinue)
        if ($running.Count -gt 0) {
            Write-Host 'aster-launcher.exe is already running; not starting a second instance.'
        } else {
            Start-Process -FilePath $installedExe -WorkingDirectory $Destination
            Write-Host 'AOOSTAR LCD started (approve the UAC prompt if shown). Left-click the tray icon to open it.'
        }
    }
} finally {
    if (Test-Path -LiteralPath $preserveDir) {
        Remove-Item -LiteralPath $preserveDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
