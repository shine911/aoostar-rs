<#
.SYNOPSIS
    Assembles a self-contained dist\ folder around aster-launcher.exe.

.DESCRIPTION
    Run after building the frontend (`npm ci && npm run build` in
    crates\aster-launcher\ui), after `cargo build --release` (builds
    aster-launcher, aster-sysinfo, asterctl, aster-helper), and after building
    hwbridge\HwBridge.exe (see docs/windows/README.md). The Tauri frontend is
    embedded in aster-launcher.exe, so no web assets are copied to dist\.
    Copies the immutable runtime assets (bin\ incl. aster-helper.exe,
    hwbridge\, cfg\, fonts\, launcher.default.toml) plus
    windows\install.ps1 into dist\; user state (launcher.toml/logs) lives in
    %LOCALAPPDATA%\aoostar-rs on the target machine, so dist\ contains no
    mutable launcher.toml/logs.

.EXAMPLE
    .\windows\package-dist.ps1
#>
$ErrorActionPreference = "Stop"

# Repo root is the parent of this script's directory (windows\package-dist.ps1 -> repo root)
$RepoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $RepoRoot

$FrontendIndex = Join-Path $RepoRoot "crates\aster-launcher\ui\dist\index.html"
if (-not (Test-Path $FrontendIndex)) {
    throw ("Missing $FrontendIndex - build the frontend first: " +
           "cd crates\aster-launcher\ui; npm ci; npm run build; " +
           "then rebuild aster-launcher.exe with cargo build --release.")
}

$ReleaseDir = Join-Path $RepoRoot "target\release"
$Dist = Join-Path $RepoRoot "dist"

$RequiredFiles = @(
    (Join-Path $ReleaseDir "aster-launcher.exe"),
    (Join-Path $ReleaseDir "aster-sysinfo.exe"),
    (Join-Path $ReleaseDir "asterctl.exe"),
    (Join-Path $ReleaseDir "aster-helper.exe"),
    (Join-Path $ReleaseDir "aster-uninstall.exe"),
    (Join-Path $RepoRoot "hwbridge\HwBridge.exe"),
    (Join-Path $RepoRoot "hwbridge\lib\LibreHardwareMonitorLib.dll"),
    (Join-Path $RepoRoot "windows\launcher.default.toml"),
    (Join-Path $RepoRoot "windows\install.ps1")
)
foreach ($file in $RequiredFiles) {
    if (-not (Test-Path $file)) {
        throw "Missing $file - build it first (see docs/windows/README.md)."
    }
}

$LauncherExe = Join-Path $Dist "aster-launcher.exe"

if (Test-Path $Dist) {
    # A running aster-launcher.exe holds a lock on its own image, so the
    # Remove-Item below would fail partway through and leave a half-deleted
    # dist\ behind. Probe that one file first so the user gets a clear
    # message instead of a generic "file in use" exception mid-copy.
    if (Test-Path $LauncherExe) {
        try {
            Remove-Item -Force $LauncherExe -ErrorAction Stop
        } catch {
            throw ("Cannot delete $LauncherExe - aster-launcher.exe appears to be running. " +
                   "Quit it first (tray menu Quit, or Quit in the launcher window), then re-run this script.")
        }
    }

    # Old dist launcher.toml/logs are legacy A1 state and no longer belong in
    # the portable layout (Windows state now lives in %LOCALAPPDATA%\aoostar-rs).
    Remove-Item -Recurse -Force $Dist
}
New-Item -ItemType Directory -Force -Path $Dist | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $Dist "bin") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $Dist "hwbridge") | Out-Null

Write-Host "Copying binaries and installer..."
Copy-Item (Join-Path $ReleaseDir "aster-launcher.exe") $Dist
Copy-Item (Join-Path $ReleaseDir "aster-sysinfo.exe") (Join-Path $Dist "bin")
Copy-Item (Join-Path $ReleaseDir "asterctl.exe") (Join-Path $Dist "bin")
Copy-Item (Join-Path $ReleaseDir "aster-helper.exe") (Join-Path $Dist "bin")
Copy-Item (Join-Path $ReleaseDir "aster-uninstall.exe") (Join-Path $Dist "uninstall.exe")
Copy-Item (Join-Path $RepoRoot "windows\install.ps1") $Dist

Write-Host "Copying hwbridge..."
# Only what HwBridge.exe needs at runtime: the exe, its config (probes lib\),
# the NuGet DLLs build.ps1 fetched, and the third-party notices/licenses.
Copy-Item (Join-Path $RepoRoot "hwbridge\HwBridge.exe") (Join-Path $Dist "hwbridge")
Copy-Item (Join-Path $RepoRoot "hwbridge\HwBridge.exe.config") (Join-Path $Dist "hwbridge")
Copy-Item (Join-Path $RepoRoot "hwbridge\NOTICE.md") (Join-Path $Dist "hwbridge")
Copy-Item (Join-Path $RepoRoot "hwbridge\lib") (Join-Path $Dist "hwbridge\lib") -Recurse
Copy-Item (Join-Path $RepoRoot "hwbridge\licenses") (Join-Path $Dist "hwbridge\licenses") -Recurse

Write-Host "Copying cfg..."
Copy-Item (Join-Path $RepoRoot "cfg") (Join-Path $Dist "cfg") -Recurse

# Keep an empty cfg\sensors folder for backward-compatible/manual sensor
# files; the launcher creates the active sensor directory under
# %LOCALAPPDATA%\aoostar-rs\runtime\sensors and passes it via --sensor-path.
New-Item -ItemType Directory -Force -Path (Join-Path $Dist "cfg\sensors") | Out-Null

# asterctl resolves its default --font-dir ("fonts") relative to its working
# directory, which the launcher sets to dist\. Without this copy it silently
# falls back to a compiled-in font with no CJK coverage.
Write-Host "Copying fonts..."
Copy-Item (Join-Path $RepoRoot "fonts") (Join-Path $Dist "fonts") -Recurse

Write-Host "Copying packaged default config..."
Copy-Item (Join-Path $RepoRoot "windows\launcher.default.toml") (Join-Path $Dist "launcher.default.toml")

Write-Host "dist\ ready (includes install.ps1, uninstall.exe and bin\aster-helper.exe; no mutable launcher.toml/logs)."
Write-Host "Primary UX: build and run windows\build-setup.ps1 -> aoostar-rs-<ref>-windows-x64-setup.exe"
Write-Host "Fallback from an elevated PowerShell: .\dist\install.ps1"
