<#
.SYNOPSIS
    Installs, updates or uninstalls AOOSTAR LCD.

.DESCRIPTION
    Run from an elevated PowerShell (Run as administrator). The installer
    copies the immutable binaries/assets from the extracted dist folder to
    -Destination (default C:\Program Files\AOOSTAR LCD), locks the folder's
    owner/ACL to Administrators/SYSTEM (Full) and Users (Read + Execute), and
    (unless -NoService) registers/updates and starts the LocalSystem helper
    service `aoostar-helper` from the installed bin\aster-helper.exe.

    The launcher itself runs asInvoker (no UAC at launch); writable state
    (launcher.toml, logs\, runtime\) lives in %LOCALAPPDATA%\aoostar-rs, not in
    Program Files. On first install/update an old A1 install's
    <Destination>\launcher.toml is migrated to the invoking user's
    %LOCALAPPDATA%\aoostar-rs\launcher.toml if that file does not exist yet.

    -Uninstall stops/removes the helper service and deletes -Destination;
    user state in %LOCALAPPDATA%\aoostar-rs is kept (documented, remove
    manually if desired).

.PARAMETER Source
    Folder containing aster-launcher.exe, launcher.default.toml, bin\,
    hwbridge\, cfg\, fonts\ (default: this script's folder).

.PARAMETER Destination
    Install folder (default: $env:ProgramFiles\AOOSTAR LCD).

.PARAMETER NoLaunch
    Do not start aster-launcher.exe after installing/updating.

.PARAMETER NoService
    Skip installing/updating/starting the aoostar-helper service. The launcher
    still works in basic mode (no HwBridge sensors / UART PnP recovery).

.PARAMETER Uninstall
    Stop/delete the aoostar-helper service and remove the install folder.
    %LOCALAPPDATA%\aoostar-rs (settings/logs) is preserved.

.EXAMPLE
    .\install.ps1

.EXAMPLE
    .\install.ps1 -Source .\dist -Destination 'D:\Programs\AOOSTAR LCD' -NoLaunch -NoService

.EXAMPLE
    .\install.ps1 -Uninstall
#>
[CmdletBinding()]
param(
    [string]$Source = '',
    [string]$Destination = '',
    [switch]$NoLaunch,
    [switch]$NoService,
    [switch]$Uninstall
)

$ErrorActionPreference = 'Stop'
$ServiceName = 'aoostar-helper'

# Run an external command in a child scope so a non-zero exit code never
# terminates the script unexpectedly unless we explicitly check it.
function Invoke-External {
    param(
        [Parameter(Mandatory)][string]$FilePath,
        [string[]]$Arguments = @()
    )
    $process = Start-Process -FilePath $FilePath -ArgumentList $Arguments -NoNewWindow -Wait -PassThru
    return $process.ExitCode
}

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
    throw "Refusing to use a drive root as the install folder: $Destination"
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

# User state lives in %LOCALAPPDATA%\aoostar-rs (never in Program Files).
$userStateRoot = $null
if (-not [string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
    $userStateRoot = Join-Path $env:LOCALAPPDATA 'aoostar-rs'
}

function Stop-HelperServiceIfPresent {
    $svc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
    if ($null -eq $svc) {
        return
    }
    if ($svc.Status -ne [System.ServiceProcess.ServiceControllerStatus]::Stopped) {
        Write-Host "Stopping existing helper service '$ServiceName'..."
        try {
            Stop-Service -Name $ServiceName -Force -ErrorAction Stop
            $svc.WaitForStatus([System.ServiceProcess.ServiceControllerStatus]::Stopped, [TimeSpan]::FromSeconds(15))
        } catch {
            throw "Cannot stop existing helper service '$ServiceName'. Stop it first (or quit the app) and retry: $($_.Exception.Message)"
        }
    }
    $svc.Refresh()
    if ($svc.Status -ne [System.ServiceProcess.ServiceControllerStatus]::Stopped) {
        throw "Helper service '$ServiceName' did not stop in time; close the app and retry."
    }
}

# ---------------------------------------------------------------------------
# Uninstall mode
# ---------------------------------------------------------------------------
if ($Uninstall) {
    $running = @(Get-Process -Name 'aster-launcher' -ErrorAction SilentlyContinue)
    if ($running.Count -gt 0) {
        throw 'aster-launcher.exe is running. Quit it first (tray menu Quit, or Quit in the launcher window), then run install.ps1 -Uninstall again.'
    }
    $installedHelper = Join-Path $Destination 'bin\aster-helper.exe'
    if (Test-Path -LiteralPath $installedHelper -PathType Leaf) {
        Write-Host 'Stopping and removing the helper service...'
        $rc = Invoke-External -FilePath $installedHelper -Arguments @('--uninstall-service')
        if ($rc -ne 0) {
            Write-Warning "aster-helper --uninstall-service exited with code $rc; removing the service directly."
            & (Join-Path $env:SystemRoot 'System32\sc.exe') stop $ServiceName | Out-Null
            Start-Sleep -Milliseconds 500
            & (Join-Path $env:SystemRoot 'System32\sc.exe') delete $ServiceName | Out-Null
        }
    } else {
        $svc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
        if ($null -ne $svc) {
            Write-Host 'Removing the helper service...'
            & (Join-Path $env:SystemRoot 'System32\sc.exe') stop $ServiceName | Out-Null
            Start-Sleep -Milliseconds 500
            & (Join-Path $env:SystemRoot 'System32\sc.exe') delete $ServiceName | Out-Null
        }
    }
    if (Test-Path -LiteralPath $Destination -PathType Container) {
        try {
            Remove-Item -LiteralPath $Destination -Recurse -Force -ErrorAction Stop
        } catch {
            throw "Cannot remove $Destination - close files/processes using it and retry. $($_.Exception.Message)"
        }
    }
    Write-Host ''
    Write-Host "AOOSTAR LCD removed from: $Destination"
    if ($userStateRoot) {
        Write-Host "User settings/logs were kept in: $userStateRoot"
        Write-Host 'Remove that folder manually if you also want to delete your configuration and logs.'
    }
    return
}

# ---------------------------------------------------------------------------
# Install / update mode
# ---------------------------------------------------------------------------

# 3. Validate the source tree before touching any existing install.
$requiredDirs = @('bin', 'hwbridge', 'cfg', 'fonts')
$requiredFiles = @(
    'aster-launcher.exe',
    'launcher.default.toml',
    'bin\aster-helper.exe',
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

# 4. Refuse to update while the launcher (or a running copy) is using the files.
$running = @(Get-Process -Name 'aster-launcher' -ErrorAction SilentlyContinue)
if ($running.Count -gt 0) {
    throw 'aster-launcher.exe is running. Quit it first (tray menu Quit, or Quit in the launcher window), then run install.ps1 again.'
}
if (Test-Path -LiteralPath $Destination -PathType Leaf) {
    throw "Destination exists and is not a folder: $Destination"
}

$icacls = Join-Path $env:SystemRoot 'System32\icacls.exe'

try {
    # 5. Stop the old helper service before replacing its binary (also with
    #    -NoService, otherwise the running service would lock aster-helper.exe).
    Stop-HelperServiceIfPresent
    if ($NoService) {
        Write-Host 'Skipping helper service update (-NoService); the existing service (if any) stays stopped.'
    }

    # 6. Migrate old A1 state out of Program Files into the invoking user's
    #    LocalAppData before the old directory is replaced. New mutable state
    #    is never copied into Program Files.
    if (Test-Path -LiteralPath $Destination -PathType Container) {
        $legacyToml = Join-Path $Destination 'launcher.toml'
        if ($userStateRoot -and (Test-Path -LiteralPath $legacyToml -PathType Leaf)) {
            New-Item -ItemType Directory -Force -Path $userStateRoot | Out-Null
            $userToml = Join-Path $userStateRoot 'launcher.toml'
            if (-not (Test-Path -LiteralPath $userToml -PathType Leaf)) {
                Copy-Item -LiteralPath $legacyToml -Destination $userToml -Force
                Write-Host "Migrated old launcher.toml to $userToml"
            } else {
                Write-Host "Keeping existing user launcher.toml at $userToml (old Program Files copy not migrated)."
            }
        }
        $legacyLogs = Join-Path $Destination 'logs'
        if ($userStateRoot -and (Test-Path -LiteralPath $legacyLogs -PathType Container)) {
            $userLogs = Join-Path $userStateRoot 'logs'
            New-Item -ItemType Directory -Force -Path $userLogs | Out-Null
            Get-ChildItem -LiteralPath $legacyLogs -Force | ForEach-Object {
                $target = Join-Path $userLogs $_.Name
                if (-not (Test-Path -LiteralPath $target)) {
                    Copy-Item -LiteralPath $_.FullName -Destination $target -Recurse -Force
                }
            }
            Write-Host "Migrated old logs to $userLogs"
        }
        try {
            Remove-Item -LiteralPath $Destination -Recurse -Force -ErrorAction Stop
        } catch {
            throw "Cannot replace $Destination - close any program using files there and try again. $($_.Exception.Message)"
        }
    }

    New-Item -ItemType Directory -Force -Path $Destination | Out-Null
    Get-ChildItem -LiteralPath $Source -Force | Where-Object {
        # Never install mutable user state into Program Files.
        $_.Name -notin @('launcher.toml', 'logs')
    } | ForEach-Object {
        Copy-Item -LiteralPath $_.FullName -Destination $Destination -Recurse -Force
    }
    # asterctl's file-slurper watches runtime\sensors (LocalAppData), but keep
    # the empty cfg\sensors folder for backward-compatible tools/manual use.
    New-Item -ItemType Directory -Force -Path (Join-Path $Destination 'cfg\sensors') | Out-Null

    # 7. Lock down the ACL using locale-independent well-known SIDs:
    #    SYSTEM (S-1-5-18) and Administrators (S-1-5-32-544): Full control;
    #    Users (S-1-5-32-545): Read + Execute. Remove inherited ACEs, reset all
    #    children to inherit that locked-down ACL, and make Administrators the
    #    owner (the elevated helper's startup guard checks owner + DACL).
    Write-Host 'Locking down permissions...'
    & $icacls $Destination /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-32-545:(OI)(CI)RX' /Q | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "icacls failed to set the destination ACL (exit code $LASTEXITCODE)."
    }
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

    # 8. Verify the owner and ACLs on every installed item.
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
            throw "ACL verification failed for $($item.FullName): expected 3 explicit/inherited ACEs, found $($rules.Count)."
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
    Write-Host 'The folder is writable only by Administrators/SYSTEM (Users have read + execute).'
    if ($userStateRoot) {
        Write-Host "User settings/logs live in: $userStateRoot"
    }

    # 9. Install/update and start the helper service unless -NoService.
    if ($NoService) {
        Write-Host 'Skipped helper service installation (-NoService). The launcher will run in basic mode (no HwBridge sensors or UART PnP recovery) unless aoostar-helper is installed separately.'
    } else {
        $installedHelper = Join-Path $Destination 'bin\aster-helper.exe'
        Write-Host 'Installing/starting the aoostar-helper service...'
        $serviceRc = Invoke-External -FilePath $installedHelper -Arguments @('--install-service')
        if ($serviceRc -ne 0) {
            throw "aster-helper --install-service failed with exit code $serviceRc. See %ProgramData%\aoostar-rs\logs\aster-helper.log."
        }
        $svc = Get-Service -Name $ServiceName -ErrorAction Stop
        if ($svc.Status -ne [System.ServiceProcess.ServiceControllerStatus]::Running) {
            throw "Helper service '$ServiceName' is not running after installation (status: $($svc.Status))."
        }
        Write-Host "Helper service '$ServiceName' is running."
    }

    # 10. Optionally launch via explorer.exe handoff (never elevated from this
    #     elevated process, so the app starts asInvoker without another UAC).
    $installedExe = Join-Path $Destination 'aster-launcher.exe'
    if ($NoLaunch) {
        Write-Host "Launch later (normal user, no UAC): `"$installedExe`""
    } else {
        $running = @(Get-Process -Name 'aster-launcher' -ErrorAction SilentlyContinue)
        if ($running.Count -gt 0) {
            Write-Host 'aster-launcher.exe is already running; not starting a second instance.'
        } else {
            $explorer = Join-Path $env:SystemRoot 'explorer.exe'
            Start-Process -FilePath $explorer -ArgumentList ("`"$installedExe`"")
            Write-Host 'AOOSTAR LCD started through explorer.exe (normal user, no UAC prompt). Left-click the tray icon to open it.'
        }
    }
} finally {
    $null = $null
}
