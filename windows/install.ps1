<#
.SYNOPSIS
    Installs, updates or uninstalls AOOSTAR LCD safely.

.DESCRIPTION
    Run from an elevated PowerShell (Run as administrator). Before touching
    anything, the installer validates the destination with
    `aster-helper.exe --check-destination` (trusted ancestors, no reparse
    points, trusted owner/DACL) and recognizes the destination as a new/empty
    folder, an AOOSTAR LCD install created by this installer (manifest marker),
    or a legacy A1 layout. Unrecognized non-empty folders are refused before
    any service stop or deletion.

    It copies immutable binaries/assets from the extracted dist folder to
    -Destination (default C:\Program Files\AOOSTAR LCD), writes an install
    manifest (.aoastar-lcd-manifest.json) listing every placed file/directory,
    creates/locks the destination with SYSTEM + Administrators Full and Users
    Read + Execute (owner Administrators), and (unless -NoService)
    registers/updates and starts the LocalSystem helper service
    `aoostar-helper` from bin\aster-helper.exe.

    %ProgramData%\aoostar-rs and logs are verified with
    `aster-helper.exe --check-destination`; unsafe existing entries are moved
    aside to an `.insecure-<timestamp>-<random>` quarantine name and fresh
    directories are created with the restrictive ACL applied at creation
    time (never in-place ACL fixes on untrusted ProgramData entries).

    Upgrades and -Uninstall delete ONLY entries listed in the install manifest
    (or the known legacy A1 app files/dirs when no manifest exists), never
    recursively deleting the destination root. Unknown files are left in place
    and reported; the root is removed only when empty. ProgramData logs are
    left in place by -Uninstall (documented) and user state in
    %LOCALAPPDATA%\aoostar-rs is always preserved.

    The installer script and the extracted zip are user-writable before
    elevation; the real distribution boundary is a signed installer/code
    signing (deferred). The helper guard and --check-destination are
    defense-in-depth against post-install hijacks, not a replacement for
    signing.

.PARAMETER Source
    Folder containing aster-launcher.exe, launcher.default.toml, bin\,
    hwbridge\, cfg\, fonts\ (default: this script's folder).

.PARAMETER Destination
    Install folder (default: $env:ProgramFiles\AOOSTAR LCD).

.PARAMETER NoLaunch
    Do not start aster-launcher.exe after installing/updating.

.PARAMETER NoService
    Skip installing/updating/starting the aoostar-helper service.

.PARAMETER Uninstall
    Stop/delete the aoostar-helper service and remove only manifest/legacy
    application files. User state and ProgramData logs are kept.

.EXAMPLE
    .\install.ps1

.EXAMPLE
    .\install.ps1 -Source .\dist -Destination 'C:\Program Files\AOOSTAR LCD' -NoLaunch -NoService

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
$ManifestFileName = '.aoostar-lcd-manifest.json'
$ManifestProduct = 'aoostar-lcd'
$ManifestVersion = 1
$TrustedSids = @(
    'S-1-5-18',
    'S-1-5-32-544',
    'S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464'
)
$WriteMask = 0x2 -bor 0x4 -bor 0x10 -bor 0x40 -bor 0x100 -bor 0x10000 -bor
    0x40000 -bor 0x80000 -bor 0x01000000 -bor 0x10000000 -bor 0x40000000
$icacls = Join-Path $env:SystemRoot 'System32\icacls.exe'
$script:PreflightHelpers = @()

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

function Get-ItemIfExists {
    param([Parameter(Mandatory)][string]$Path)
    return (Get-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue)
}

function Assert-NoReparsePoint {
    param(
        [Parameter(Mandatory)][string]$Path,
        [string]$Label = 'Path'
    )
    $item = Get-ItemIfExists -Path $Path
    if ($null -eq $item) {
        return
    }
    if (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw "$Label is a symlink, junction or other reparse point: $Path"
    }
}

# Enumerates a directory tree without ever following reparse points. Returns
# the root first followed by every descendant; throws on any reparse point.
function Get-SafeTreeItems {
    param([Parameter(Mandatory)][string]$Root)
    $result = New-Object System.Collections.ArrayList
    $rootItem = Get-Item -LiteralPath $Root -Force -ErrorAction Stop
    if (($rootItem.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw "Refusing to traverse reparse point: $Root"
    }
    [void]$result.Add($rootItem)
    if (-not $rootItem.PSIsContainer) {
        return $result.ToArray()
    }
    $queue = New-Object System.Collections.Generic.Queue[string]
    $queue.Enqueue($Root)
    while ($queue.Count -gt 0) {
        $dir = $queue.Dequeue()
        foreach ($child in @(Get-ChildItem -LiteralPath $dir -Force -ErrorAction Stop)) {
            if (($child.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
                throw "Refusing to follow reparse point: $($child.FullName)"
            }
            [void]$result.Add($child)
            if ($child.PSIsContainer) {
                $queue.Enqueue($child.FullName)
            }
        }
    }
    return $result.ToArray()
}

function Resolve-SafeRelativePath {
    param(
        [Parameter(Mandatory)][string]$Root,
        [Parameter(Mandatory)][string]$Entry
    )
    if ([string]::IsNullOrWhiteSpace($Entry)) {
        throw 'Manifest/path entry must not be empty.'
    }
    $normalized = $Entry.Replace('\', '/')
    if ($normalized.StartsWith('/')) {
        throw "Relative entry must not be rooted: $Entry"
    }
    if ($normalized -match '^[A-Za-z]:') {
        throw "Relative entry must not contain a drive prefix: $Entry"
    }
    $rootFull = [System.IO.Path]::GetFullPath($Root).TrimEnd('\', '/')
    $current = $rootFull
    $invalidChars = [char[]]@('*', '?', '"', '<', '>', '|')
    foreach ($segment in $normalized.Split('/')) {
        if ([string]::IsNullOrEmpty($segment) -or $segment -eq '.' -or $segment -eq '..' -or
            $segment.Contains(':') -or $segment.IndexOfAny($invalidChars) -ge 0) {
            throw "Unsafe relative entry '$Entry'."
        }
        $current = Join-Path $current $segment
    }
    $full = [System.IO.Path]::GetFullPath($current)
    if ($full -ieq $rootFull -or -not $full.StartsWith($rootFull + '\', [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "Entry '$Entry' resolves outside $Root."
    }
    return $full
}

function Assert-NoReparseOnResolvedPath {
    param(
        [Parameter(Mandatory)][string]$Root,
        [Parameter(Mandatory)][string]$FullPath
    )
    $rootFull = [System.IO.Path]::GetFullPath($Root).TrimEnd('\', '/')
    Assert-NoReparsePoint -Path $rootFull -Label 'Destination root'
    $relative = $FullPath.Substring($rootFull.Length).TrimStart('\', '/')
    $current = $rootFull
    foreach ($part in $relative.Split([char[]]@('\', '/'))) {
        if ([string]::IsNullOrEmpty($part)) {
            continue
        }
        $current = Join-Path $current $part
        Assert-NoReparsePoint -Path $current -Label 'Destination entry'
    }
}

function Resolve-PreflightHelpers {
    param([string]$SourcePath, [string]$DestinationPath)
    $helpers = New-Object System.Collections.Generic.List[string]
    $candidates = @()
    if (-not [string]::IsNullOrWhiteSpace($DestinationPath)) {
        $candidates += (Join-Path $DestinationPath 'bin\aster-helper.exe')
    }
    if (-not [string]::IsNullOrWhiteSpace($SourcePath)) {
        $candidates += (Join-Path $SourcePath 'bin\aster-helper.exe')
    }
    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            $full = (Resolve-Path -LiteralPath $candidate).Path
            if ($helpers -notcontains $full) {
                $helpers.Add($full)
            }
        }
    }
    if ($helpers.Count -eq 0) {
        throw 'Cannot run destination preflight: aster-helper.exe was not found in the installed folder or the extracted source folder.'
    }
    $script:PreflightHelpers = @($helpers.ToArray())
}

function Invoke-CheckDestination {
    param([Parameter(Mandatory)][string]$Path)
    $lastOutput = ''
    $lastRc = 2
    foreach ($helper in $script:PreflightHelpers) {
        $prev = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        try {
            $lastOutput = (& $helper '--check-destination' $Path 2>&1 | Out-String).Trim()
            $lastRc = $LASTEXITCODE
        } finally {
            $ErrorActionPreference = $prev
        }
        if ($lastRc -eq 0) {
            return
        }
        if ($lastOutput -match 'unsafe destination') {
            throw "Destination path preflight refused ${Path}: $lastOutput"
        }
        # Otherwise (e.g. an older installed helper without this flag) try the
        # next candidate (extracted source helper of the same trust level).
    }
    throw "Destination path preflight failed for ${Path} (exit $lastRc): $lastOutput"
}

function Read-InstallManifest {
    param([Parameter(Mandatory)][string]$Destination)
    $manifestPath = Join-Path $Destination $ManifestFileName
    if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) {
        return $null
    }
    Assert-NoReparsePoint -Path $manifestPath -Label 'Install manifest'
    try {
        $json = Get-Content -LiteralPath $manifestPath -Raw -ErrorAction Stop | ConvertFrom-Json -ErrorAction Stop
    } catch {
        throw "Refusing to modify/delete ${Destination}: the AOOSTAR install manifest is unreadable ($($_.Exception.Message))."
    }
    if ($null -eq $json -or $json.product -ne $ManifestProduct -or $null -eq $json.entries) {
        throw "Refusing to modify/delete ${Destination}: the AOOSTAR install manifest is invalid."
    }
    $entries = @($json.entries | ForEach-Object { [string]$_ })
    foreach ($entry in $entries) {
        [void](Resolve-SafeRelativePath -Root $Destination -Entry $entry)
    }
    return $entries
}

function Test-LegacyLayout {
    param([Parameter(Mandatory)][string]$Path)
    $files = @(
        'aster-launcher.exe',
        'bin\asterctl.exe',
        'bin\aster-sysinfo.exe',
        'cfg\Monitor3.json',
        'fonts\DejaVuSans.ttf'
    )
    foreach ($rel in $files) {
        if (-not (Test-Path -LiteralPath (Join-Path $Path $rel) -PathType Leaf)) {
            return $false
        }
    }
    foreach ($dir in @('cfg', 'fonts')) {
        if (-not (Test-Path -LiteralPath (Join-Path $Path $dir) -PathType Container)) {
            return $false
        }
    }
    return $true
}

# Recognizes a destination BEFORE any service stop/migration/copy/delete:
# missing or empty directory = allowed; non-empty = only with our manifest
# marker or the legacy A1 layout footprint; anything else is refused.
function Get-DestinationState {
    param(
        [Parameter(Mandatory)][string]$Path,
        [Parameter(Mandatory)][string]$Action
    )
    if (-not (Test-Path -LiteralPath $Path)) {
        return 'new'
    }
    Assert-NoReparsePoint -Path $Path -Label 'Destination'
    if (-not (Test-Path -LiteralPath $Path -PathType Container)) {
        throw "Destination exists and is not a folder: $Path"
    }
    $children = @(Get-ChildItem -LiteralPath $Path -Force -ErrorAction Stop)
    if ($children.Count -eq 0) {
        return 'empty'
    }
    $manifestPath = Join-Path $Path $ManifestFileName
    if (Test-Path -LiteralPath $manifestPath -PathType Leaf) {
        $entries = Read-InstallManifest -Destination $Path
        if ($null -ne $entries) {
            return 'manifest'
        }
    }
    if (Test-LegacyLayout -Path $Path) {
        return 'legacy'
    }
    throw "Refusing to $Action ${Path}: not an AOOSTAR LCD installation folder (missing $ManifestFileName manifest/marker and legacy A1 layout footprint)."
}

function Remove-SafeDirectoryContents {
    param([Parameter(Mandatory)][string]$Path)
    $item = Get-ItemIfExists -Path $Path
    if ($null -eq $item) {
        return
    }
    if (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
        Write-Warning "Skipping reparse point (not traversing): $Path"
        return
    }
    if (-not $item.PSIsContainer) {
        return
    }
    try {
        $items = @(Get-SafeTreeItems -Root $Path)
    } catch {
        Write-Warning "Skipping $Path because it contains a reparse point or unreadable entry: $($_.Exception.Message)"
        return
    }
    $files = @($items | Where-Object { $_ -ne $null -and -not $_.PSIsContainer } | Sort-Object { $_.FullName.Length } -Descending)
    foreach ($file in $files) {
        try {
            [System.IO.File]::Delete($file.FullName)
        } catch {
            Write-Warning "Could not remove file $($file.FullName): $($_.Exception.Message)"
        }
    }
    $dirs = @($items | Where-Object { $_ -ne $null -and $_.PSIsContainer -and ($_.FullName -ine $item.FullName) } | Sort-Object { $_.FullName.Length } -Descending)
    foreach ($dir in $dirs) {
        $full = $dir.FullName
        if ([System.IO.Directory]::Exists($full)) {
            $remaining = @(Get-ChildItem -LiteralPath $full -Force -ErrorAction SilentlyContinue)
            if ($remaining.Count -eq 0) {
                try {
                    [System.IO.Directory]::Delete($full, $false)
                } catch {
                    Write-Warning "Could not remove directory ${full}: $($_.Exception.Message)"
                }
            }
        }
    }
}

function Remove-ManifestEntries {
    param(
        [Parameter(Mandatory)][string]$Destination,
        [Parameter(Mandatory)][string[]]$Entries
    )
    $rootFull = [System.IO.Path]::GetFullPath($Destination).TrimEnd('\', '/')
    $resolved = New-Object System.Collections.Generic.List[object]
    foreach ($entry in $Entries) {
        try {
            $full = Resolve-SafeRelativePath -Root $Destination -Entry $entry
        } catch {
            Write-Warning "Skipping unsafe manifest entry '$entry': $($_.Exception.Message)"
            continue
        }
        try {
            Assert-NoReparseOnResolvedPath -Root $Destination -FullPath $full
        } catch {
            Write-Warning "Skipping manifest entry '$entry' because it is or contains a reparse point: $($_.Exception.Message)"
            continue
        }
        $item = Get-ItemIfExists -Path $full
        if ($null -eq $item) {
            continue
        }
        [void]$resolved.Add([pscustomobject]@{
            FullPath = $full
            IsDir = $item.PSIsContainer
            Depth = $full.Length
        })
    }
    foreach ($entry in @($resolved | Where-Object { -not $_.IsDir })) {
        $full = $entry.FullPath
        $parent = Split-Path -Parent $full
        if (-not [System.IO.Directory]::Exists($parent)) {
            continue
        }
        try {
            [System.IO.File]::Delete($full)
        } catch {
            Write-Warning "Could not remove file ${full}: $($_.Exception.Message)"
        }
    }
    foreach ($entry in @($resolved | Where-Object { $_.IsDir } | Sort-Object Depth -Descending)) {
        $full = $entry.FullPath
        if (-not [System.IO.Directory]::Exists($full)) {
            continue
        }
        $children = @(Get-ChildItem -LiteralPath $full -Force -ErrorAction SilentlyContinue)
        if ($children.Count -eq 0) {
            try {
                [System.IO.Directory]::Delete($full, $false)
            } catch {
                Write-Warning "Could not remove directory ${full}: $($_.Exception.Message)"
            }
        }
    }
}

function Remove-LegacyKnownFiles {
    param([Parameter(Mandatory)][string]$Destination)
    $knownFiles = @(
        'aster-launcher.exe',
        'launcher.default.toml',
        'launcher.toml',
        'install.ps1',
        'bin\aster-helper.exe',
        'bin\aster-sysinfo.exe',
        'bin\asterctl.exe',
        'logs\launcher.log',
        'logs\launcher.log.1',
        'logs\asterctl.log',
        'logs\asterctl.log.1',
        'logs\aster-sysinfo.log',
        'logs\aster-sysinfo.log.1',
        'logs\hwbridge.log',
        'logs\hwbridge.log.1'
    )
    foreach ($rel in $knownFiles) {
        try {
            $full = Resolve-SafeRelativePath -Root $Destination -Entry $rel
            Assert-NoReparseOnResolvedPath -Root $Destination -FullPath $full
            if ([System.IO.File]::Exists($full)) {
                try {
                    [System.IO.File]::Delete($full)
                } catch {
                    Write-Warning "Could not remove legacy file ${full}: $($_.Exception.Message)"
                }
            }
        } catch {
            Write-Warning "Skipping legacy path '${rel}': $($_.Exception.Message)"
        }
    }
    foreach ($relDir in @('bin', 'logs', 'hwbridge', 'cfg', 'fonts')) {
        try {
            $dir = Resolve-SafeRelativePath -Root $Destination -Entry $relDir
            Assert-NoReparseOnResolvedPath -Root $Destination -FullPath $dir
            if ($relDir -in @('hwbridge', 'cfg', 'fonts')) {
                Remove-SafeDirectoryContents -Path $dir
            }
            if ([System.IO.Directory]::Exists($dir)) {
                $remaining = @(Get-ChildItem -LiteralPath $dir -Force -ErrorAction SilentlyContinue)
                if ($remaining.Count -eq 0) {
                    [System.IO.Directory]::Delete($dir, $false)
                }
            }
        } catch {
            Write-Warning "Skipping legacy directory '${relDir}': $($_.Exception.Message)"
        }
    }
}

function Remove-DestinationIfEmpty {
    param([Parameter(Mandatory)][string]$Destination)
    if (-not (Test-Path -LiteralPath $Destination -PathType Container)) {
        return $true
    }
    Assert-NoReparsePoint -Path $Destination -Label 'Destination'
    $remaining = @(Get-ChildItem -LiteralPath $Destination -Force -ErrorAction SilentlyContinue)
    if ($remaining.Count -eq 0) {
        try {
            [System.IO.Directory]::Delete($Destination, $false)
            return $true
        } catch {
            throw "Cannot remove empty destination ${Destination}: $($_.Exception.Message)"
        }
    }
    return $false
}

function New-RestrictiveDirectorySecurity {
    $security = New-Object System.Security.AccessControl.DirectorySecurity
    $security.SetOwner((New-Object System.Security.Principal.SecurityIdentifier('S-1-5-32-544')))
    $security.SetAccessRuleProtection($true, $false)
    $inherit = [System.Security.AccessControl.InheritanceFlags]::ContainerInherit -bor
        [System.Security.AccessControl.InheritanceFlags]::ObjectInherit
    $propagation = [System.Security.AccessControl.PropagationFlags]::None
    $allow = [System.Security.AccessControl.AccessControlType]::Allow
    $full = [System.Security.AccessControl.FileSystemRights]::FullControl
    $readExec = [System.Security.AccessControl.FileSystemRights]::ReadAndExecute -bor
        [System.Security.AccessControl.FileSystemRights]::Synchronize
    $system = New-Object System.Security.Principal.SecurityIdentifier('S-1-5-18')
    $admins = New-Object System.Security.Principal.SecurityIdentifier('S-1-5-32-544')
    $users = New-Object System.Security.Principal.SecurityIdentifier('S-1-5-32-545')
    $security.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($system, $full, $inherit, $propagation, $allow)))
    $security.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($admins, $full, $inherit, $propagation, $allow)))
    $security.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($users, $readExec, $inherit, $propagation, $allow)))
    return $security
}

# Creates a directory with the restrictive owner/DACL applied atomically at
# creation time (no create-then-fix race).
function New-SecureDirectory {
    param([Parameter(Mandatory)][string]$Path)
    if (Test-Path -LiteralPath $Path) {
        throw "Refusing to create ${Path}: path already exists."
    }
    $parent = Split-Path -Parent $Path
    if ([string]::IsNullOrWhiteSpace($parent) -or -not (Test-Path -LiteralPath $parent -PathType Container)) {
        throw "Parent folder does not exist: $parent"
    }
    $security = New-RestrictiveDirectorySecurity
    try {
        [void][System.IO.Directory]::CreateDirectory($Path, $security)
    } catch {
        throw "Cannot create restricted folder ${Path}: $($_.Exception.Message)"
    }
    Assert-NoReparsePoint -Path $Path -Label 'Created folder'
    $acl = Get-Acl -LiteralPath $Path
    $ownerSid = $acl.GetOwner([System.Security.Principal.SecurityIdentifier]).Value
    if ($TrustedSids -notcontains $ownerSid) {
        throw "Created folder ${Path} has untrusted owner ${ownerSid}."
    }
    if (-not $acl.AreAccessRulesProtected) {
        throw "Created folder ${Path} does not have a protected ACL."
    }
    $rules = @($acl.GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier]))
    if ($rules.Count -ne 3) {
        throw "Created folder ${Path} has unexpected ACL rule count $($rules.Count)."
    }
}

function Lock-ExistingDestinationRoot {
    param([Parameter(Mandatory)][string]$Path)
    & $icacls $Path /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-32-545:(OI)(CI)RX' /Q | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "icacls failed to set the destination root ACL (exit code $LASTEXITCODE)."
    }
    & $icacls $Path /setowner '*S-1-5-32-544' /Q | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "icacls failed to set the destination root owner (exit code $LASTEXITCODE)."
    }
}

function Copy-SourceTree {
    param(
        [Parameter(Mandatory)][string]$Source,
        [Parameter(Mandatory)][string]$Destination
    )
    $sourceFull = [System.IO.Path]::GetFullPath($Source).TrimEnd('\', '/')
    $items = @(Get-SafeTreeItems -Root $Source)
    $dirs = New-Object System.Collections.Generic.List[object]
    $files = New-Object System.Collections.Generic.List[object]
    $entries = New-Object System.Collections.Generic.List[string]
    foreach ($item in $items) {
        if ($null -eq $item) { continue }
        if ($item.FullName -ieq $sourceFull) { continue }
        $rel = $item.FullName.Substring($sourceFull.Length).TrimStart('\', '/')
        $relSlash = $rel.Replace('\', '/')
        $top = $relSlash.Split('/')[0]
        if ($top -ieq 'launcher.toml' -or $top -ieq 'logs') { continue }
        if ($relSlash -ieq $ManifestFileName) { continue }
        if ($item.PSIsContainer) {
            [void]$dirs.Add([pscustomobject]@{ Rel = $relSlash; FullName = $item.FullName })
        } else {
            [void]$files.Add([pscustomobject]@{ Rel = $relSlash; FullName = $item.FullName })
        }
        if (-not $entries.Contains($relSlash)) { [void]$entries.Add($relSlash) }
    }
    foreach ($dir in @($dirs | Sort-Object { $_.Rel.Length })) {
        $target = Resolve-SafeRelativePath -Root $Destination -Entry $dir.Rel
        if (-not [System.IO.Directory]::Exists($target)) {
            [void][System.IO.Directory]::CreateDirectory($target)
        }
    }
    foreach ($file in $files) {
        $target = Resolve-SafeRelativePath -Root $Destination -Entry $file.Rel
        $parent = Split-Path -Parent $target
        if (-not [System.IO.Directory]::Exists($parent)) {
            [void][System.IO.Directory]::CreateDirectory($parent)
        }
        [System.IO.File]::Copy($file.FullName, $target, $true)
    }
    $sensorsRel = 'cfg/sensors'
    $sensorsDir = Resolve-SafeRelativePath -Root $Destination -Entry $sensorsRel
    if (-not [System.IO.Directory]::Exists($sensorsDir)) {
        [void][System.IO.Directory]::CreateDirectory($sensorsDir)
    }
    if (-not $entries.Contains($sensorsRel)) { [void]$entries.Add($sensorsRel) }
    return $entries.ToArray()
}

function Write-InstallManifest {
    param(
        [Parameter(Mandatory)][string]$Destination,
        [Parameter(Mandatory)][string[]]$Entries
    )
    $list = New-Object System.Collections.Generic.List[string]
    foreach ($entry in $Entries) {
        if (-not [string]::IsNullOrWhiteSpace($entry) -and -not $list.Contains($entry)) {
            [void]$list.Add($entry)
        }
    }
    if (-not $list.Contains($ManifestFileName)) { [void]$list.Add($ManifestFileName) }
    $sorted = @($list.ToArray() | Sort-Object)
    $manifest = [pscustomobject]@{
        product = $ManifestProduct
        manifest_version = $ManifestVersion
        entries = @($sorted)
    }
    $manifestPath = Join-Path $Destination $ManifestFileName
    Set-Content -LiteralPath $manifestPath -Value ($manifest | ConvertTo-Json -Depth 4) -Encoding ASCII
    return $sorted
}

function Set-ManifestItemOwners {
    param(
        [Parameter(Mandatory)][string]$Destination,
        [Parameter(Mandatory)][string[]]$Entries
    )
    $paths = @([System.IO.Path]::GetFullPath($Destination).TrimEnd('\', '/'))
    foreach ($entry in $Entries) {
        $paths += (Resolve-SafeRelativePath -Root $Destination -Entry $entry)
    }
    foreach ($path in $paths) {
        & $icacls $path /setowner '*S-1-5-32-544' /Q | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "icacls failed to set owner Administrators on ${path} (exit code $LASTEXITCODE)."
        }
    }
}

function Verify-RestrictiveAcl {
    param([Parameter(Mandatory)][string]$Path)
    $item = Get-Item -LiteralPath $Path -Force
    if (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw "ACL verification failed: $Path is a reparse point."
    }
    $acl = Get-Acl -LiteralPath $Path
    $ownerSid = $acl.GetOwner([System.Security.Principal.SecurityIdentifier]).Value
    if ($ownerSid -ne 'S-1-5-32-544') {
        throw "ACL verification failed for ${Path}: owner is $ownerSid, expected S-1-5-32-544."
    }
    $rules = @($acl.GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier]))
    if ($rules.Count -ne 3) {
        throw "ACL verification failed for ${Path}: expected 3 explicit/inherited ACEs, found $($rules.Count)."
    }
    $allowedSids = @('S-1-5-18', 'S-1-5-32-544', 'S-1-5-32-545')
    foreach ($rule in $rules) {
        $sid = $rule.IdentityReference.Value
        if ($allowedSids -notcontains $sid) {
            throw "ACL verification failed for ${Path}: unexpected trustee $sid."
        }
        if ($rule.AccessControlType -ne [System.Security.AccessControl.AccessControlType]::Allow) {
            throw "ACL verification failed for ${Path}: unexpected ACE type $($rule.AccessControlType)."
        }
        $rights = [int]$rule.FileSystemRights
        if ($sid -eq 'S-1-5-32-545') {
            if (($rights -band $WriteMask) -ne 0) {
                throw "ACL verification failed for ${Path}: Users has write rights ($($rule.FileSystemRights))."
            }
        } elseif (($rights -band $WriteMask) -eq 0) {
            throw "ACL verification failed for ${Path}: $sid has no write rights ($($rule.FileSystemRights))."
        }
    }
}

function Verify-DestinationAcl {
    param(
        [Parameter(Mandatory)][string]$Destination,
        [Parameter(Mandatory)][string[]]$Entries
    )
    $rootFull = [System.IO.Path]::GetFullPath($Destination).TrimEnd('\', '/')
    Verify-RestrictiveAcl -Path $rootFull
    foreach ($entry in $Entries) {
        $full = Resolve-SafeRelativePath -Root $Destination -Entry $entry
        if (-not (Test-Path -LiteralPath $full)) {
            throw "ACL verification failed: manifest entry '$entry' is missing at $full."
        }
        Verify-RestrictiveAcl -Path $full
    }
}

function Get-ProgramDataBase {
    if ([string]::IsNullOrWhiteSpace($env:ProgramData)) {
        throw 'ProgramData environment variable is not set.'
    }
    $base = [System.IO.Path]::GetFullPath($env:ProgramData).TrimEnd('\', '/')
    if (-not (Test-Path -LiteralPath $base -PathType Container)) {
        throw "ProgramData folder not found: $base"
    }
    return $base
}

function Move-ToQuarantine {
    param([Parameter(Mandatory)][string]$Path)
    $item = Get-ItemIfExists -Path $Path
    if ($null -eq $item) {
        return $null
    }
    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
    $suffix = Get-Random -Minimum 1000 -Maximum 9999
    $parent = Split-Path -Parent $Path
    $leaf = Split-Path -Leaf $Path
    if ($leaf -ieq 'logs' -and (Split-Path -Leaf $parent) -ieq 'aoostar-rs') {
        # Keep quarantined logs outside the verified aoostar-rs root.
        $parent = Split-Path -Parent $parent
        $leaf = 'aoostar-rs.logs'
    }
    $target = Join-Path $parent ("{0}.insecure-{1}-{2}" -f $leaf, $stamp, $suffix)
    $attempt = 0
    while (Get-ItemIfExists -Path $target) {
        $attempt += 1
        $target = Join-Path $parent ("{0}.insecure-{1}-{2}-{3}" -f $leaf, $stamp, $suffix, $attempt)
    }
    try {
        if ($item.PSIsContainer) {
            [System.IO.Directory]::Move($Path, $target)
        } else {
            [System.IO.File]::Move($Path, $target)
        }
    } catch {
        throw "Refusing to modify unsafe path ${Path}: could not move it to quarantine ${target}: $($_.Exception.Message)"
    }
    Write-Warning "Moved unsafe/untrusted path $Path to quarantine: $target"
    return $target
}

# Verifies/creates %ProgramData%\aoostar-rs and logs without any in-place ACL
# modification or recursive deletion of untrusted existing paths. Unsafe
# existing entries are renamed aside and fresh directories are created with
# the restrictive ACL at creation time.
function Ensure-ProgramDataLogs {
    $programData = Get-ProgramDataBase
    $root = Join-Path $programData 'aoostar-rs'
    $logs = Join-Path $root 'logs'

    # Validate ProgramData ancestor chain using a non-existent sibling probe
    # (ancestor checks only; never touches the path).
    $probe = Join-Path $programData ("aoostar-rs-preflight-" + [Guid]::NewGuid().ToString('N'))
    Invoke-CheckDestination -Path $probe

    $rootSafe = $true
    $rootReason = ''
    try {
        Invoke-CheckDestination -Path $root
        $rootItem = Get-ItemIfExists -Path $root
        if ($null -ne $rootItem) {
            if (-not $rootItem.PSIsContainer) { throw "$root exists and is not a directory" }
            $null = @(Get-SafeTreeItems -Root $root)
        }
    } catch {
        $rootSafe = $false
        $rootReason = $_.Exception.Message
    }
    if (-not $rootSafe) {
        $existingRoot = Get-ItemIfExists -Path $root
        if ($null -ne $existingRoot) {
            $quarantine = Move-ToQuarantine -Path $root
            Write-Host "Quarantined unsafe ProgramData directory to: $quarantine"
        } else {
            throw "ProgramData path is not safe to use (${root}): $rootReason"
        }
        New-SecureDirectory -Path $root
        New-SecureDirectory -Path $logs
        Invoke-CheckDestination -Path $root
        Invoke-CheckDestination -Path $logs
        Write-Host "Created restricted ProgramData logs at: $logs"
        return
    }

    $rootItem = Get-ItemIfExists -Path $root
    if ($null -eq $rootItem) {
        New-SecureDirectory -Path $root
    }

    $logsSafe = $true
    $logsReason = ''
    try {
        Invoke-CheckDestination -Path $logs
        $logsItem = Get-ItemIfExists -Path $logs
        if ($null -ne $logsItem) {
            if (-not $logsItem.PSIsContainer) { throw "$logs exists and is not a directory" }
            $null = @(Get-SafeTreeItems -Root $logs)
        }
    } catch {
        $logsSafe = $false
        $logsReason = $_.Exception.Message
    }
    if (-not $logsSafe) {
        $existingLogs = Get-ItemIfExists -Path $logs
        if ($null -ne $existingLogs) {
            $quarantine = Move-ToQuarantine -Path $logs
            Write-Host "Quarantined unsafe ProgramData logs directory to: $quarantine"
            New-SecureDirectory -Path $logs
            Invoke-CheckDestination -Path $logs
            Write-Host "Created restricted ProgramData logs at: $logs"
            return
        }
        throw "ProgramData logs path is not safe to use (${logs}): $logsReason"
    }
    $logsItem = Get-ItemIfExists -Path $logs
    if ($null -eq $logsItem) {
        New-SecureDirectory -Path $logs
        Invoke-CheckDestination -Path $logs
    }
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

function Test-AsterLauncherRunning {
    $running = @(Get-Process -Name 'aster-launcher' -ErrorAction SilentlyContinue)
    if ($running.Count -gt 0) {
        throw 'aster-launcher.exe is running. Quit it first (tray menu Quit, or Quit in the launcher window), then run install.ps1 again.'
    }
}

# 1. Require an elevated Administrator PowerShell.
$identity = [System.Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object System.Security.Principal.WindowsPrincipal($identity)
if (-not $principal.IsInRole([System.Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run install.ps1 from an elevated PowerShell (right-click PowerShell -> Run as administrator).'
}

# 2. Resolve paths and apply syntax/overlap rules (no filesystem changes).
if ([string]::IsNullOrWhiteSpace($Source)) {
    $Source = $PSScriptRoot
}
if (-not [string]::IsNullOrWhiteSpace($Source) -and (Test-Path -LiteralPath $Source -PathType Container)) {
    $Source = (Resolve-Path -LiteralPath $Source).Path.TrimEnd('\', '/')
}
if ([string]::IsNullOrWhiteSpace($Destination)) {
    $Destination = Join-Path $env:ProgramFiles 'AOOSTAR LCD'
}
$Destination = [System.IO.Path]::GetFullPath($Destination).TrimEnd('\', '/')

if ([string]::IsNullOrWhiteSpace($Destination)) {
    throw 'Destination must not be empty.'
}
$destRoot = [System.IO.Path]::GetPathRoot($Destination).TrimEnd('\', '/')
if ($Destination -eq $destRoot) {
    throw "Refusing to use a drive root as the install folder: $Destination"
}
if (-not $Uninstall -and -not [string]::IsNullOrWhiteSpace($Source)) {
    if ($Destination -ieq $Source) {
        throw "Destination must differ from the source folder: $Destination"
    }
    if ($Destination.StartsWith($Source + '\', [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "Destination must not be inside the source folder: $Destination"
    }
    if ($Source.StartsWith($Destination + '\', [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "Source must not be inside the destination folder: $Source"
    }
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

# 3. Path-chain / ancestor trust and destination recognition BEFORE any
#    stop-service, running-process check, migration, deletion or copy.
if (-not $Uninstall -and -not (Test-Path -LiteralPath $Source -PathType Container)) {
    throw "Source folder not found: $Source"
}
Resolve-PreflightHelpers -SourcePath $Source -DestinationPath $Destination
Invoke-CheckDestination -Path $Destination
$destinationState = Get-DestinationState -Path $Destination -Action $(if ($Uninstall) { 'uninstall from' } else { 'modify' })
if ($destinationState -in @('manifest', 'legacy', 'empty')) {
    if ($destinationState -in @('manifest', 'legacy')) {
        # Reject any reparse point anywhere in the existing tree before we
        # read/migrate/delete anything.
        $null = @(Get-SafeTreeItems -Root $Destination)
    }
}
$manifestEntries = @()
if ($destinationState -eq 'manifest') {
    $manifestEntries = @(Read-InstallManifest -Destination $Destination)
}

# ---------------------------------------------------------------------------
# Uninstall mode
# ---------------------------------------------------------------------------
if ($Uninstall) {
    Test-AsterLauncherRunning
    $installedHelper = Join-Path $Destination 'bin\aster-helper.exe'
    if (Test-Path -LiteralPath $installedHelper -PathType Leaf) {
        Assert-NoReparseOnResolvedPath -Root $Destination -FullPath $installedHelper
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
    if ($destinationState -eq 'manifest') {
        Remove-ManifestEntries -Destination $Destination -Entries $manifestEntries
    } elseif ($destinationState -eq 'legacy') {
        Remove-LegacyKnownFiles -Destination $Destination
    }
    $removedRoot = Remove-DestinationIfEmpty -Destination $Destination
    if (-not $removedRoot) {
        Write-Warning "Uninstall left unrecognized files in: $Destination (only manifest/known legacy files were removed)."
    }
    Write-Host ''
    Write-Host "AOOSTAR LCD removed from: $Destination"
    if ($userStateRoot) {
        Write-Host "User settings/logs were kept in: $userStateRoot"
        Write-Host 'Remove that folder manually if you also want to delete your configuration and logs.'
    }
    Write-Host 'ProgramData helper/HwBridge logs were kept in: %ProgramData%\aoostar-rs\logs'
    return
}

# ---------------------------------------------------------------------------
# Install / update mode
# ---------------------------------------------------------------------------

# 4. Validate the source tree before touching any existing install.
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
# Reject reparse points in source before copying.
$null = @(Get-SafeTreeItems -Root $Source)

# 5. Refuse to update while the launcher is using the files.
Test-AsterLauncherRunning

try {
    # 6. Stop the old helper service before replacing its binary (also with
    #    -NoService, otherwise the running service locks aster-helper.exe).
    Stop-HelperServiceIfPresent
    if ($NoService) {
        Write-Host 'Skipping helper service update (-NoService); the existing service (if any) stays stopped.'
    }

    # 7. Migrate old A1 state out of Program Files into the invoking user's
    #    LocalAppData before old files are removed. New mutable state is never
    #    copied into Program Files.
    if (Test-Path -LiteralPath $Destination -PathType Container) {
        $legacyToml = Join-Path $Destination 'launcher.toml'
        if ($userStateRoot -and (Test-Path -LiteralPath $legacyToml -PathType Leaf)) {
            Assert-NoReparseOnResolvedPath -Root $Destination -FullPath $legacyToml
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
            Assert-NoReparseOnResolvedPath -Root $Destination -FullPath $legacyLogs
            $userLogs = Join-Path $userStateRoot 'logs'
            New-Item -ItemType Directory -Force -Path $userLogs | Out-Null
            $legacyLogsItems = @(Get-SafeTreeItems -Root $legacyLogs)
            foreach ($item in $legacyLogsItems) {
                if ($item.FullName -ieq $legacyLogs) { continue }
                if ($item.PSIsContainer) { continue }
                $rel = $item.FullName.Substring($legacyLogs.Length).TrimStart('\', '/')
                $target = Join-Path $userLogs $rel
                if (-not (Test-Path -LiteralPath $target)) {
                    $targetParent = Split-Path -Parent $target
                    if (-not (Test-Path -LiteralPath $targetParent)) {
                        New-Item -ItemType Directory -Force -Path $targetParent | Out-Null
                    }
                    Copy-Item -LiteralPath $item.FullName -Destination $target -Force
                }
            }
            Write-Host "Migrated old logs to $userLogs"
        }
    }

    # 8. Remove only manifest-listed or known legacy app files; never
    #    recursively delete the destination folder or unknown files.
    if ($destinationState -eq 'manifest') {
        Remove-ManifestEntries -Destination $Destination -Entries $manifestEntries
    } elseif ($destinationState -eq 'legacy') {
        Remove-LegacyKnownFiles -Destination $Destination
    }
    if (Test-Path -LiteralPath $Destination -PathType Container) {
        $null = Remove-DestinationIfEmpty -Destination $Destination
    }
    $remainingUnknown = @()
    if (Test-Path -LiteralPath $Destination -PathType Container) {
        $remainingUnknown = @(Get-ChildItem -LiteralPath $Destination -Force -ErrorAction Stop)
        if ($remainingUnknown.Count -gt 0) {
            Write-Warning "Unknown files remain in $Destination; leaving them in place."
        }
    }

    # 9. Prepare destination: fresh directory created with restrictive ACL at
    #    creation time, or (only when unknown files remain) lock the existing
    #    trusted root before copying.
    if (-not (Test-Path -LiteralPath $Destination -PathType Container)) {
        New-SecureDirectory -Path $Destination
    } else {
        Lock-ExistingDestinationRoot -Path $Destination
    }

    # 10. Copy source tree (excluding mutable state), create the manifest and
    #     an empty cfg\sensors folder, then verify owner/ACL on every item.
    $copiedEntries = @(Copy-SourceTree -Source $Source -Destination $Destination)
    $allEntries = @(Write-InstallManifest -Destination $Destination -Entries $copiedEntries)
    Set-ManifestItemOwners -Destination $Destination -Entries $allEntries
    Verify-DestinationAcl -Destination $Destination -Entries $allEntries
    Invoke-CheckDestination -Path $Destination

    Write-Host ''
    Write-Host "AOOSTAR LCD installed to: $Destination"
    Write-Host 'The folder is writable only by Administrators/SYSTEM (Users have read + execute).'
    if ($remainingUnknown.Count -gt 0) {
        Write-Warning "Left $($remainingUnknown.Count) unrecognized entries in $Destination untouched."
    }
    if ($userStateRoot) {
        Write-Host "User settings/logs live in: $userStateRoot"
    }

    # 11. Ensure %ProgramData%\aoostar-rs and logs are safe/created with the
    #     restrictive ACL at creation time (unsafe existing entries are
    #     quarantined, never fixed in place).
    Ensure-ProgramDataLogs

    # 12. Install/update and start the helper service unless -NoService.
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

    # 13. Optionally launch via explorer.exe handoff (never elevated from this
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
