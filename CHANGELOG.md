# AOOSTAR WTR MAX Screen Control Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

### Added
- `aster-launcher` is now a Tauri v2 application (`tauri 2.13`, `linux-ksni`
  tray backend) with a Svelte 5 + TypeScript + Vite control window (English
  and Vietnamese, dark/light system theme). The fixed 920x660 window has
  accessible Home / Logs / About tabs: Home has theme cards with preview
  thumbnails, refresh interval, display mode, staged Save/Discard and
  error recovery; Logs has child health tiles, open-logs and an auto-refreshing
  launcher log tail; About has authors, license/source links and a confirmed
  Quit. Theme/refresh/display changes persist to `launcher.toml` and
  restart affected children.
- Windows `windows\install.ps1`: elevated installer copies `dist\` to
  `C:\Program Files\AOOSTAR LCD` by default (preserving `launcher.toml` and
  `logs\` on updates), locks the ACL/owner to SYSTEM + Administrators Full
  control and Users Read+Execute via well-known SIDs, verifies the ACL, and
  starts the app unless `-NoLaunch`. `windows\package-dist.ps1` copies it
  into `dist\` so release zips include it.
- Windows startup install guard (`src/install_guard.rs`, runs before WebView2,
  Tauri, logging or any file write): refuses elevated startup when the install
  folder (or any ancestor/key subdir/file, including `hwbridge\lib\*.dll`) is
  a reparse point, is owned by a non-trusted SID (must be Administrators,
  LocalSystem or TrustedInstaller), or has a DACL granting write/delete/ACL/
  owner/generic-write rights to a non-administrator; shows a native message box
  and exits non-zero.
- Windows privilege-split research memo (`docs/windows/privilege-split.md`):
  evaluates hash pinning vs a LocalSystem helper service for HwBridge/UART
  recovery as the next security phase (A2, not implemented).
- Shared `aster-launcher-core` library crate containing config, child
  supervision, display, power/device, logging, path and launcher action logic;
  `aster-launcher` and future UI integrations use it.
- Single-instance handling via `tauri-plugin-single-instance`: a second launch
  shows/focuses the existing window and exits. Linux tray uses ksni over D-Bus.
- Windows: startup check for the WebView2 Runtime with a clear message box +
  download link when missing (runtime is not bundled).
- Linux packages: DEB/RPM/PKGBUILD declare WebKitGTK 4.1/GTK3 runtime
  dependencies; frontend build is part of `package.sh`/PKGBUILD, and Windows
  release packaging builds the UI first. Tray-failure fallback shows the
  control window instead of leaving an invisible process.

### Changed
- Tray behavior: left-click opens/focuses the window; the tray menu contains
  only **Quit**; closing the window hides it to the tray. The old
  `tray-item` submenus for Refresh/Themes/Display are replaced by the control
  window.
- Minimum Rust version is 1.92; building the launcher now also requires
  Node.js 20+ / npm for the frontend. Linux needs WebKitGTK 4.1 + GTK3
  (Debian 12+/Ubuntu 22.04+, Fedora 40+) and no longer needs
  `libayatana-appindicator`; Windows needs the WebView2 Runtime.
- HwBridge now uses the official LibreHardwareMonitorLib **0.9.6** NuGet package (was a modified
  0.9.5 build copied from AOOSTAR-X). `hwbridge\build.ps1` downloads the 12 pinned, SHA256-checked
  dependency DLLs into `hwbridge\lib\` and compiles HwBridge; the 31 vendored AOOSTAR-X DLLs
  (including `inpoutx64.dll` and `libryzenadj.dll`, which HwBridge never used) are removed from the
  repository and from `dist\hwbridge\`. Third-party licenses ship in `dist\hwbridge\licenses\`.

### Fixed
- `memory_Temperature` now reports the average of the DIMM temperature sensors. It previously
  picked the highest memory "temperature", which is the SPD hub's fixed 85 °C critical-limit
  threshold, so the LCD always showed RAM at 85 °C.

### Security
- About links no longer expose an arbitrary `open_url(url)` command: `open_link(link)`
  accepts only fixed IDs mapped to hardcoded repository/license/upstream/contributor
  GitHub URLs (`repo`, `issues`, `releases`, `license_mit`, `license_apache`, `upstream`,
  `profile_shine911`, `profile_zehnm`, `profile_modhack`); unknown IDs are rejected and
  logged. The opener is resolved by absolute path: Windows uses
  `GetSystemWindowsDirectoryW() + explorer.exe` for both folders and approved URLs (shell
  handoff instead of `ShellExecuteW` from the elevated process); Linux/macOS use absolute
  `/usr/bin/xdg-open` / `/usr/bin/open` candidates with an absolute-PATH fallback; no bare
  opener names are launched.

### Removed
- `vendor/tray-item` (old tray menu) and the P0 `crates/tauri-spike` prototype;
  their Windows/KDE submenu UI and lock files (`.launcher.lock`,
  `launcher.lock`) are replaced by Tauri's tray/single-instance handling.

## v0.5.0 - 2026-09-06

- Fixed Linux KDE tray choices persisting/applying, including repair of legacy concatenated or duplicate `launcher.toml` entries and correct async menu IDs/checkmarks.
- Add a KDE Plasma 5/6 Linux tray launcher with XDG paths, single-instance
  locking, clean signal shutdown, and DEB/RPM packaging for x86_64.
- Linux CI releases now publish versioned DEB and RPM packages instead of the
  previous tarball, with package metadata derived from the release tag.
- Linux sensor panels now use stable aliases for CPU, memory, GPU temperature,
  network speed/address, and available GPU utilization; launcher config writes
  are serialized and atomically replaced.
- Linux Monitor3 mapping now restores CPU/RAM usage percentages and uses
  value-only temperature aliases so built-in degree symbols are not duplicated.

## v0.4.0 - 2026-08-17

### Changed
- Wake now re-enumerates the AOOSTAR USB UART with a **remove + rescan ladder**
  (`CM_Query_And_Remove_SubTree` → `CM_Reenumerate_DevNode` on the parent hub;
  `CM_Reset_Device` first when available) instead of the old disable/enable
  workaround. The panel's MCU power-cycles on Modern Standby wake (boot animation)
  while the host keeps a stale USB link, so writes fail with "The semaphore
  timeout period has expired"; disable/enable recovered it but left a "restart
  required" pending state (Windows demanded a reboot after repeated sleep/wake
  cycles), and a plain `CM_Reenumerate_DevNode` on the device node looked
  successful but did not clear the stale link.
- **Escalation on every failure**: `asterctl` writes `cfg/uart.stuck` on any
  display-communication failure — init or mid-session ("The semaphore
  timeout period has expired" included) — and clears it on recovery. A
  launcher daemon polls the marker for the whole process lifetime and, each
  time it appears (30s cooldown), re-enumerates the USB UART (remove+rescan)
  and lets the watcher respawn `asterctl`. A panel that wedges again minutes
  after wake (deep sleep) still recovers, because every failure gets a fresh
  hardware-level retry instead of asterctl's soft reconnect loop spinning
  against a panel that needs a USB reset.
- `restart_uart_on_resume` stays as a switch (default `true`; set `false` on
  units that recover from the soft re-init alone — fresh serial handle +
  OpenTFT 0x0B).
- Sleep now blanks the LCD before the children are killed: on suspend the launcher writes
  `cfg/display.state` as "off" (asterctl sends CloseTFT 0x0A), waits a short grace for it to
  apply, and keeps the state file "off" for the whole sleep, then re-arms it on wake — so the
  panel enters sleep deterministically off and wake re-initializes it cleanly with OpenTFT.

### Added
- `aster-launcher` tray "Display" sub-menu with three mutually exclusive LCD modes: **On**, **Off**,
  and **Follow screen state** (the active mode carries a check mark). Picking one persists
  `display_mode = "on" | "off" | "follow"` in `launcher.toml` and applies it immediately.
  Manual On/Off need no process restart: the launcher writes `cfg/display.state`, which
  `asterctl --display-state` (new flag) polls on every refresh — `off` turns the LCD off and skips
  rendering while the serial port stays open, so picking **On** wakes it instantly.
- "Follow screen state" mirrors the Windows console display power state (off/on/dimmed, via
  `PowerSettingRegisterNotification` with `GUID_CONSOLE_DISPLAY_STATE`) into the same state file,
  so the LCD turns off when the monitor turns off (power button, idle timeout, screensaver, lid
  close) and back on when it turns on — including idle-blank transitions that never enter system sleep.
- The LCD turns off automatically when `aster-launcher` is closed or killed (e.g. via Task Manager):
  the launcher rewrites `cfg/display.state` roughly every 2s as a heartbeat, and if `asterctl` sees
  the file go stale (~10s) it switches the display off and exits to free the serial port. Quitting
  the launcher from the tray blanks the display the same way before the child processes are stopped.

### Fixed
- `aster-launcher` no longer leaves a child process running after shutdown (e.g. `HwBridge.exe`
  surviving a tray Quit). Killing was a single best-effort `kill_all` from the main thread that
  swallowed `TerminateProcess` errors and could miss a child being respawned at that moment; each
  watcher thread now force-kills its own child on quit/suspend and retries until the process is
  actually gone, logging if `kill_all` missed it. The quit grace is anchored on a `shutting_down`
  flag set together with the LCD "off" write, so the watchers cannot kill `asterctl` before it
  blanks the display.

## v0.3.0 - 2026-08-14

### Added
- New `aster-hwstats` crate: shared-memory hardware stats protocol (Windows named file mapping
  `AOOSTAR_HW_STATS`, two producer slots with per-slot `magic`/`version`/`sequence`/`timestamp` header and a
  `label: value` payload). `HwBridge.exe --shm` and `aster-sysinfo --shm` publish their sensors there and
  `asterctl --shm` reads both slots, replacing the `hwbridge.txt` / `sysinfo.txt` file hand-off on Windows;
  sequence numbers plus timestamps let asterctl detect fresh vs. stale data (useful after sleep/resume).
  The legacy text-file mode remains as fallback (`aster-sysinfo --out`, `HwBridge` without `--shm`, and
  `asterctl` without `--shm` still use `cfg/sensors/*.txt`).
- `aster-launcher` suspends all children while Windows sleeps and respawns them after wake (power-event monitor).
- On wake, the launcher optionally disables + re-enables the AOOSTAR USB UART before respawning children
  (`restart_uart_on_resume`, default `true`) — automates the old manual Device Manager fix.
- Shared `refresh_time` option in `launcher.toml` sets the sensor refresh interval for both
  `aster-sysinfo` and `hwbridge`; allowed values are 2, 5, 10, or 30 seconds. The legacy per-process
  keys `sysinfo_refresh` / `hwbridge_refresh` still work when `refresh_time` is not set, and out-of-range
  values are rejected instead of causing a respawn loop.
- The refresh interval can be changed live from the tray icon (`Refresh time` sub-menu with
  2s / 5s / 10s / 30s): the choice is written back to `launcher.toml` and `aster-sysinfo` + `hwbridge`
  are restarted automatically to apply it; the active value is marked with a check mark.
- Vendored `tray-item` (see `vendor/tray-item`) with Windows sub-menu support added — the crates.io
  release has no sub-menu API and cannot deliver sub-menu item clicks.
- `aster-launcher` tray "Themes" sub-menu with the official AOOSTAR-X theme options (Default, Cyberpunk,
  Interstellar, Cartoon): picking one persists `theme` in `launcher.toml` and restarts `asterctl`, which
  activates the matching built-in panel pair. `asterctl --theme <0-3>` selects the theme from the command
  line (the CLI flag wins over `setup.theme` in the monitor config; without either, the config's own
  `mianban` is used unchanged). Theme handling mirrors the official AOOSTAR-X behavior: theme N activates
  panels `(1+2N, 2+2N)` filtered by the `controlParams` / `controlDiskTemp` flags.
- GitHub Actions: the CI workflow additionally type-checks the Windows-only launcher code (`cargo check`
  for the `x86_64-pc-windows-msvc` target), and a new release workflow builds the full Windows `dist\`
  package (release binaries + `HwBridge.exe` + cfg/fonts, via `windows/package-dist.ps1`) and uploads
  `aoostar-rs-<tag>-windows-x64.zip` (with SHA-256 checksum) to the GitHub release.

### Fixed
- `asterctl` no longer exits when the LCD serial port fails (e.g. after resume); it reopens the port with
  backoff and re-initializes the display in-process.
- LCD frames are now flushed to the serial port once per frame instead of once per 59-byte chunk, removing
  ~15,380 blocking `tcdrain` calls per full frame and letting the kernel pipeline chunks at full UART
  throughput (cherry-picked from upstream [#26](https://github.com/zehnm/aoostar-rs/pull/26)).
- `asterctl` now retries the startup display init with backoff (1s → 2s → … → 32s, ~6 attempts) before
  giving up, so a screen that is still waking up after USB re-enumeration comes back in-process instead of
  crash-looping on the first write timeout.
- `aster-launcher` now backs off when a child repeatedly exits with a failure shortly after spawn (e.g.
  `asterctl` failing the display init after resume) instead of restarting it every few seconds forever,
  hammering the serial port.
- `aster-launcher` now re-enumerates the AOOSTAR USB UART on wake with the function-level reset
  `CM_Reset_Device` (an in-place USB port reset) instead of Device Manager-style disable/enable, which
  could leave the device in the "restart required" pending state; disable/enable is only used as a
  fallback where `CM_Reset_Device` is not exported (documented as Windows 10 1809+, but verified
  absent from `CfgMgr32.dll` even on Windows 10 25H2 build 26200, so the fallback is what runs on the
  WTR MAX).
- `aster-launcher` now waits for the UART restart to finish before respawning the children after wake.
  Previously the `suspended` flag was cleared immediately on resume, so `asterctl` could reopen COM3
  while the UART was being disabled, making `CM_Disable_DevNode` fail (`CR_INSUFFICIENT_RESOURCES`,
  launcher.log "USB UART restart failed: DisableFailed(23)") and leaving the port wedged — the LCD then
  never recovered and `asterctl.log` filled with "semaphore timeout (os error 121)" init retries.

## v0.2.0 - 2025-08-31
### Fixed
- Misplaced text sensors in custom panels ([#11](https://github.com/zehnm/aoostar-rs/issues/11)).
- Wrong start position for circular progress (fan) sensor using a counter-clockwise direction ([#12](https://github.com/zehnm/aoostar-rs/issues/12)).
- aster-sysinfo tool: make sensor file world-readable, create all parent directories.

### Added
- Simple sensor panel with a file-based data source ([#6](https://github.com/zehnm/aoostar-rs/issues/6)). 
- Initial support for fan-, progress-, & pointer-sensors ([#8](https://github.com/zehnm/aoostar-rs/pull/8)).
- Use [mdBook](https://rust-lang.github.io/mdBook/) for documentation and publish user guide to GitHub pages ([#10](https://github.com/zehnm/aoostar-rs/pull/10)).
- Initial `aster-sysinfo` tool for providing sensor values in a text file for `asterctl`.

### Changed
- Project structure using a Cargo workspace.

---

## v0.1.0 - 2025-08-02
### Added
- Initial `asterctl` tool release for controlling the LCD: on, off, display an image.
- systemd service file to switch off LCD on system start.
- Demo mode.
