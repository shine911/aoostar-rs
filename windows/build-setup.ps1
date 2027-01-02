<#
.SYNOPSIS
    Builds the single-file AOOSTAR LCD installer (aster-setup.exe) with the
    dist payload embedded.

.DESCRIPTION
    Run after windows\package-dist.ps1 has assembled dist\ (and after the
    first-pass `cargo build --release --bins`, which built aster-uninstall.exe
    and an empty-payload aster-setup.exe). This script:
      1. validates dist\ contains the required runtime files;
      2. creates a temporary payload zip from dist\ (excluding
         aster-setup.exe, mutable launcher.toml/logs and any install manifest);
      3. sets ASTER_SETUP_PAYLOAD and rebuilds `aster-setup` so build.rs embeds
         the zip into target\release\aster-setup.exe;
      4. copies it to the repo root as
         aoostar-rs-<ref>-windows-x64-setup.exe and writes a matching .sha256.

    The payload zip is a build-time input only; the temporary directory is
    removed on exit. The resulting setup exe is unsigned (SmartScreen may warn
    about an unknown publisher; signed installer remains deferred C).

.EXAMPLE
    .\windows\build-setup.ps1
#>
[CmdletBinding()]
param(
    [string]$RefName = ''
)

$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $RepoRoot

if ([string]::IsNullOrWhiteSpace($RefName)) {
    $RefName = $env:GITHUB_REF_NAME
}
if ([string]::IsNullOrWhiteSpace($RefName)) {
    try {
        $RefName = (& git rev-parse --abbrev-ref HEAD 2>$null | Out-String).Trim()
    } catch {
        $RefName = ''
    }
}
if ([string]::IsNullOrWhiteSpace($RefName)) {
    throw 'Cannot determine release ref name; pass -RefName or set GITHUB_REF_NAME.'
}
$RefName = $RefName.Trim()

$ReleaseDir = Join-Path $RepoRoot "target\release"
$Dist = Join-Path $RepoRoot "dist"
$SetupExe = Join-Path $ReleaseDir "aster-setup.exe"
$FrontendIndex = Join-Path $RepoRoot "crates\aster-launcher\ui\dist\index.html"

if (-not (Test-Path -LiteralPath $FrontendIndex)) {
    throw "Missing $FrontendIndex - build the frontend first: cd crates\aster-launcher\ui; npm ci; npm run build."
}
if (-not (Test-Path -LiteralPath $SetupExe)) {
    throw "Missing $SetupExe - run cargo build --release --bins first."
}
$RequiredDist = @(
    "aster-launcher.exe",
    "uninstall.exe",
    "launcher.default.toml",
    "install.ps1",
    "bin\aster-helper.exe",
    "bin\aster-sysinfo.exe",
    "bin\asterctl.exe",
    "hwbridge\HwBridge.exe",
    "hwbridge\HwBridge.exe.config",
    "hwbridge\lib\LibreHardwareMonitorLib.dll",
    "cfg\Monitor3.json",
    "fonts\DejaVuSans.ttf"
)
foreach ($rel in $RequiredDist) {
    $path = Join-Path $Dist $rel
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "Missing dist\$rel - run windows\package-dist.ps1 first."
    }
}

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$DistFull = [System.IO.Path]::GetFullPath($Dist).TrimEnd('\')
$TempBase = [System.IO.Path]::GetTempPath()
$PayloadDir = Join-Path $TempBase ("aoostar-setup-payload-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $PayloadDir -Force | Out-Null
$PayloadZip = Join-Path $PayloadDir "payload.zip"
$PreviousPayloadEnv = $env:ASTER_SETUP_PAYLOAD

try {
    Write-Host "Creating payload zip from dist..."
    $excludedFiles = @('aster-setup.exe', 'launcher.toml', '.aoastar-lcd-manifest.json')
    $excludedDirs = @('logs')
    $fileCount = 0
    $stream = [System.IO.File]::Open($PayloadZip, [System.IO.FileMode]::CreateNew, [System.IO.FileAccess]::ReadWrite)
    try {
        $archive = New-Object System.IO.Compression.ZipArchive($stream, [System.IO.Compression.ZipArchiveMode]::Create, $false)
        try {
            $all = Get-ChildItem -LiteralPath $DistFull -Recurse -Force
            foreach ($item in $all) {
                if (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
                    throw "Refusing reparse point in dist: $($item.FullName)"
                }
                if ($item.PSIsContainer) {
                    continue
                }
                $full = [System.IO.Path]::GetFullPath($item.FullName)
                if (-not $full.StartsWith($DistFull + '\', [System.StringComparison]::OrdinalIgnoreCase)) {
                    throw "dist entry resolves outside dist: $full"
                }
                $rel = $full.Substring($DistFull.Length).TrimStart('\')
                $relSlash = $rel.Replace('\', '/')
                $parts = $relSlash.Split('/')
                if ($excludedFiles -contains $parts[0]) { continue }
                if ($parts.Length -gt 1 -and ($excludedDirs -contains $parts[0])) { continue }
                if ($excludedFiles -contains $parts[$parts.Length - 1]) { continue }
                $entry = $archive.CreateEntry($relSlash, [System.IO.Compression.CompressionLevel]::Optimal)
                $entryStream = $entry.Open()
                try {
                    $input = [System.IO.File]::OpenRead($full)
                    try {
                        $input.CopyTo($entryStream)
                    } finally {
                        $input.Dispose()
                    }
                } finally {
                    $entryStream.Dispose()
                }
                $fileCount += 1
            }
            # Keep an explicit directory entry for cfg\sensors (package-dist
            # creates the empty folder; zip file entries alone would lose it).
            if (Test-Path -LiteralPath (Join-Path $DistFull "cfg\sensors") -PathType Container) {
                [void]$archive.CreateEntry("cfg/sensors/")
            }
        } finally {
            $archive.Dispose()
        }
    } finally {
        $stream.Dispose()
    }
    if ($fileCount -lt 10) {
        throw "Payload zip unexpectedly small ($fileCount files)."
    }
    $payloadHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $PayloadZip).Hash
    Write-Host "Payload zip: $fileCount files, sha256 $payloadHash"

    $env:ASTER_SETUP_PAYLOAD = $PayloadZip
    Write-Host "Building aster-setup with embedded payload..."
    & cargo build --release -p aster-setup --bin aster-setup
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release -p aster-setup --bin aster-setup failed with exit code $LASTEXITCODE."
    }
    if (-not (Test-Path -LiteralPath $SetupExe -PathType Leaf)) {
        throw "Missing built setup executable: $SetupExe"
    }
    $setupName = "aoostar-rs-$RefName-windows-x64-setup.exe"
    $setupOut = Join-Path $RepoRoot $setupName
    Copy-Item -LiteralPath $SetupExe -Destination $setupOut -Force
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $setupOut).Hash
    $shaPath = "$setupOut.sha256"
    Set-Content -LiteralPath $shaPath -Value "$hash  $setupName"
    $size = (Get-Item -LiteralPath $setupOut).Length
    Write-Host "Setup exe: $setupOut ($size bytes)"
    Write-Host "SHA256: $hash"
} finally {
    if ($null -eq $PreviousPayloadEnv) {
        Remove-Item Env:ASTER_SETUP_PAYLOAD -ErrorAction SilentlyContinue
    } else {
        $env:ASTER_SETUP_PAYLOAD = $PreviousPayloadEnv
    }
    Remove-Item -LiteralPath $PayloadDir -Recurse -Force -ErrorAction SilentlyContinue
}
