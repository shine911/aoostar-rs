# AOOSTAR WTR MAX Screen Control Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

### Added
- Windows single-file installer/uninstaller (`crates/aster-setup`, P13):
  `aster-setup.exe` is a native Win32 GUI (`windows_subsystem = "windows"`,
  `requireAdministrator` + Common-Controls v6 + PerMonitorV2 manifest, app
  icon/version resources) with a payload zip embedded at build time from
  `ASTER_SETUP_PAYLOAD` (empty-payload dev builds fall back to an adjacent
  `payload.zip` or `dist\` with a clear error). `windows\build-setup.ps1`
  creates the payload from `dist\` (excluding `aster-setup.exe`, mutable
  `launcher.toml`/logs and any manifest marker) and emits
  `aoostar-rs-<ref>-windows-x64-setup.exe` + `.sha256`; the Windows release
  workflow now uploads the setup exe as primary plus the portable zip
  (which now also contains `uninstall.exe`, copied from
  `aster-uninstall.exe` by `windows\package-dist.ps1`). The wizard defaults to
  `C:\Program Files\AOOSTAR LCD` (Browse picker), optional helper service
  (default on), optional public desktop shortcut (default off), Start Menu
  shortcut always, launch-via-`explorer.exe` handoff (never elevated), Apps &
  Features entry `HKLM\...\Uninstall\AOOSTAR LCD`, and `uninstall.exe` in the
  destination. Both binaries share the `aster-helper` guard/ACL/ProgramData
  helpers and the `.aoastar-lcd-manifest.json` schema with `install.ps1`
  (cross-tool upgrade/uninstall compatible), validate embedded payload entries
  (path traversal/absolute/drive/symlinks/prohibited mutable files/required
  files) before extraction into an admin-only ProgramData staging folder,
  preflight elevation/destination/manifest-or-legacy recognition/running
  launcher before stopping the service or deleting anything, delete only
  manifest/legacy files (unknown files preserved/reported), lock + verify
  owner Administrators/DACL, call `ensure_program_data_logs()`, and clean up
  staging. Uninstaller confirms, removes service/shortcuts/registry and
  manifest files, preserves `%LOCALAPPDATA%\aoostar-rs` and ProgramData logs,
  and schedules its running self for deletion on restart. Setup/uninstall logs
  go to `%LOCALAPPDATA%\aoostar-rs\logs\setup.log` /
  `uninstall.log` (fallback `%TEMP%\aoostar-setup.log` /
  `aoostar-uninstall.log`). The binaries are unsigned for now (SmartScreen
  "Unknown publisher" caveat documented; code signing remains deferred C).
- `aster-launcher` is now a Tauri v2 application (`tauri 2.13`, `linux-ksni`
  tray backend) with a Svelte 5 + TypeScript + Vite control window (English
  and Vietnamese, dark/light system theme). The fixed 920x660 window has
  accessible Home / Logs / About tabs: Home has theme cards with preview
  thumbnails, refresh interval, display mode, staged Save/Discard and
  error recovery; Logs has child health tiles, open-logs and an auto-refreshing
  launcher log tail; About has authors, license/source links and a confirmed
  Quit. Theme/refresh/display changes persist to `launcher.toml` and
  restart affected children.
- Windows privilege split (A2 backend): new `crates/aster-helper` LocalSystem
  service `aoostar-helper` (`bin\aster-helper.exe --install-service`/
  `--uninstall-service`, auto-start, restart-on-failure) owns HwBridge
  (`HwBridge.exe --shm-global <refresh>`, fixed admin-only path, sanitized env,
  job supervision) and fixed AOOSTAR USB UART PnP recovery. It creates
  `Global\AOOSTAR_HW_STATS_SC` with SYSTEM/Admins full + Interactive Users
  read-only DACL and serves a bounded fixed-action JSON protocol on
  `\\.\pipe\aoostar-helper` (SDDL SYSTEM/Admins GA + Interactive Users
  GRGW; client session/executable validation, 60 req/10 s limit). `asterctl`
  reads the global HwBridge region read-only plus its per-session sysinfo
  region; Linux shm is unchanged. The A1 install guard moved to
  `aster-helper/src/guard.rs` and protects `--install-service` and service
  startup.
- Windows state moved to `%LOCALAPPDATA%\aoostar-rs` (`launcher.toml`,
  `logs\`, `runtime\display.state`, `runtime\uart.stuck`, `runtime\sensors\`);
  Program Files keeps immutable assets and `launcher.default.toml`. First run
  seeds from the default or migrates an old A1 `<install>\launcher.toml`
  (comments preserved, logged); `install.ps1` also migrates old A1 config/logs
  to LocalAppData before replacing Program Files.
- Windows launcher onboarding backend: `get_setup_status` -> `SetupStatusDto`
  (`platform`, `helper_state` = unsupported/not_installed/installed/running/
  stopped/outdated/error/unavailable, `helper_available`, versions,
  `hwbridge_running`, `sensors_healthy`, `uart_recovery_available`,
  best-effort `pawnio_state`, `installable`, `service_name`, `reasons`) and
  `install_helper_service` (elevated fixed `bin\aster-helper.exe
  --install-service` via `ShellExecuteExW` `runas`, UAC cancel friendly error,
  bounded wait/poll; Windows only).
- Onboarding UI (A2-2): one-time full-window flow on first run (persisted in
  `ui-state.json`, `{"onboarding_version":1,"onboarding_completed":true}`;
  Windows `%LOCALAPPDATA%\aoostar-rs`, Linux
  `$XDG_STATE_HOME/aoostar-rs`) — shared Welcome splash (~1.4 s logo/ripple/
  dots, click/any key to skip, `prefers-reduced-motion` supported), Windows
  Setup (ready LCD/sensor rows, helper service status chip, one-time UAC
  **Install helper service** with busy/cancel/error/Skip handling,
  `installable:false` guidance, PawnIO Detected/Not detected/Unknown callout
  with **Download PawnIO**), Quick tour (tray/Home/Logs+, Linux-specific
  no-helper copy), honest Ready summary (Connected only when the helper is
  running with healthy sensors) and **Open AOOSTAR LCD**. Top-right **Skip
  setup**/**Skip onboarding** completes onboarding, footer **Skip for now**/
  **Skip tour** advance, Back navigates, and **About → Replay welcome & tour**
  reopens the flow (Linux/macOS use 3 steps and skip Setup). Logs → Diagnostics
  gains a Windows helper card (localized chip, version, HwBridge/sensors,
  PawnIO status/link, **Install helper service**/**Re-check**, inline
  localized errors, ~3 s polling while visible) and a neutral no-helper note
  on Linux/macOS; Home shows a compact amber **Set up** banner while the
  Windows helper is unavailable. New commands `get_ui_state` /
  `complete_onboarding` (`UiStateDto`); `open_link` allowlist gains `pawnio`
  (`https://pawnio.eu/`, exact URL). New pure-logic frontend tests
  (`npm run test:logic`) cover step lists and helper/PawnIO mappings.
- Windows `windows\install.ps1` now installs/updates/uninstalls the immutable
  tree under `C:\Program Files\AOOSTAR LCD` (no mutable `launcher.toml`/logs
  there), locks owner/ACL via well-known SIDs and verifies every item, stops
  the existing service, runs `bin\aster-helper.exe --install-service` and
  verifies it is running unless `-NoService`, supports `-NoLaunch`/`-Source`/
  `-Destination`/`-Uninstall`, and starts the app through an `explorer.exe`
  handoff (no extra UAC). `windows\package-dist.ps1` ships
  `bin\aster-helper.exe` and `launcher.default.toml` (no `launcher.toml`/
  `logs`).
- Windows privilege-split design/status memo updated at
  `docs/windows/privilege-split.md` (hash pinning vs LocalSystem helper
  service; A2 backend and A2-2 onboarding UI implemented, code-signing C still
  pending).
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
- Windows install UX: `aster-setup.exe` is now the primary install flow
  (one UAC prompt, native wizard, Apps & Features uninstall via
  `uninstall.exe`); the portable zip plus elevated `install.ps1` remain as the
  advanced/fallback flow with the same manifest format. README,
  `docs/windows/README.md`, `docs/windows/privilege-split.md`,
  `crates/aster-launcher/README.md` and `AGENTS.md` were updated accordingly;
  the signed-installer boundary (C) remains future work.
- Brand icon: the header and onboarding Welcome splash now use the bundled
  red/white AOOSTAR LCD logo (`ui/src/assets/aoostar-logo.png`, copied from
  `crates/aster-launcher/icons/icon.png`; header 40px, Welcome 86px) via a
  decorative Vite-imported `<img>` instead of the inline blue-white monitor
  SVG; Welcome ripple/glow/loading-dot tint follows the logo's red palette
  (new `--brand-*` dark/light tokens) while keeping the pop effect and
  reduced-motion behavior. Generic UI icons (tabs, buttons, row feature icons,
  status dots, check marks, avatars) are unchanged; previews and docs
  screenshots were refreshed.
- Tray behavior: left-click opens/focuses the window; the tray menu contains
  only **Quit**; closing the window hides it to the tray. The old
  `tray-item` submenus for Refresh/Themes/Display are replaced by the control
  window.
- First-run window behavior: startup shows and focuses the control window
  while onboarding is not completed, then switches to the existing
  hidden-to-tray startup once completed (Linux XDG state and Windows
  LocalAppData both store `ui-state.json`; closing during onboarding still
  hides to tray and reopening shows onboarding again).
- Windows helper service can be installed or repaired explicitly from
  onboarding Setup and Logs → Diagnostics (same fixed elevated
  `bin\aster-helper.exe --install-service`, one UAC prompt, never on app
  start) in addition to `install.ps1`; UAC cancel/errors are shown inline in
  the localized UI. UI copy/key count grew to 209 keys with identical en/vi
  sets; launcher previews, docs screenshots and README/docs were updated for
  onboarding, helper/PawnIO status, Logs helper card, Home banner and replay.
- Minimum Rust version is 1.92; building the launcher now also requires
  Node.js 20+ / npm for the frontend. Linux needs WebKitGTK 4.1 + GTK3
  (Debian 12+/Ubuntu 22.04+, Fedora 40+) and no longer needs
  `libayatana-appindicator`; Windows needs the WebView2 Runtime.
- HwBridge now uses the official LibreHardwareMonitorLib **0.9.6** NuGet package (was a modified
  0.9.5 build copied from AOOSTAR-X). `hwbridge\build.ps1` downloads the 12 pinned, SHA256-checked
  dependency DLLs into `hwbridge\lib\` and compiles HwBridge; the 31 vendored AOOSTAR-X DLLs
  (including `inpoutx64.dll` and `libryzenadj.dll`, which HwBridge never used) are removed from the
  repository and from `dist\hwbridge\`. Third-party licenses ship in `dist\hwbridge\licenses\`.
- Windows launcher manifest changed from `requireAdministrator` to `asInvoker` (no UAC at launch);
  `aster-launcher.exe`, `asterctl.exe` and `aster-sysinfo.exe` run as the logged-in user. The
  launcher supervises only `aster-sysinfo` + `asterctl`; HwBridge is owned by `aoostar-helper`.
  Launcher helper integration: startup Ping + EnsureSensors(refresh), EnsureSensors on refresh
  save, bounded StopSensors on quit, and power/stuck-marker UART recovery via helper `RestartUart`
  (skipped with a clear log when the helper is unavailable; soft re-init still runs).
- HwBridge adds `--shm-global` (writes `Global\AOOSTAR_HW_STATS_SC`), keeping legacy
  `--shm`/file modes CLI-compatible; `aster-hwstats` adds `HELPER_REGION_NAME` and read-only
  `open_existing_named`.

### Fixed
- P15 helper pipe hotfix: the `aoostar-helper` named-pipe server now keeps a
  pool of 6 concurrent `\\.\pipe\aoostar-helper` instances listening
  continuously (first instance with `FILE_FLAG_FIRST_PIPE_INSTANCE` and
  startup failure if that fails; additional instances without that flag; each
  worker reuses its instance via `DisconnectNamedPipe`/`ConnectNamedPipe`),
  sharing `HelperRuntime`/`RateLimiter` behind mutexes with `RestartUart` run
  without the runtime lock, HwBridge supervision in the main loop, prompt
  stop-event cancellation and worker join before `stop_hwbridge`. Client
  disconnects (`ERROR_BROKEN_PIPE`/`ERROR_NO_DATA`, os error 109) are now
  normal quiet connection endings instead of logged read errors (no log
  flood). The launcher client retries transient pipe-open failures
  (`ERROR_FILE_NOT_FOUND`/`ERROR_PIPE_BUSY`) briefly within the request
  timeout, and the launcher helper thread continuously reconciles status
  every ~2 s with exponential backoff (2 s → 30 s) and duplicate-error
  suppression so startup `EnsureSensors` failures or a helper service restart
  recover HwBridge automatically without manual Save/refresh; pure retry
  classification/pool/backoff/reconcile-decision helpers have unit tests.
- P14 setup hotfix: `aster-setup.exe` payload extraction no longer assumes zip
  entries are ordered with explicit parent directories first. Explicit
  directory entries (such as `cfg/sensors/` in the build payload) are created
  through a safe component-by-component directory helper that rejects reparse
  points/file conflicts, and nested files safely create any missing parent
  chain, so zips without directory entries or with child-before-parent order
  extract reliably; staging `cfg\sensors` creation and destination copying use
  the same helper, with regression tests for both payload shapes, reparse
  rejection and partial-staging cleanup.
- P14 setup GUI hotfix: installer and uninstaller windows now paint static
  labels, checkbox captions, buttons and edit controls on the same light
  `COLOR_WINDOW` background (handling `WM_CTLCOLORSTATIC`, `WM_CTLCOLORBTN`
  and `WM_CTLCOLOREDIT` with transparent text background and matching brush)
  instead of the classic grey `COLOR_BTNFACE` boxes, consistently across all
  wizard/uninstaller views while keeping visual styles and DPI support.
- P12 helper ProgramData logs hotfix: `aster-helper --install-service`
  (elevated) and service startup now call `ensure_program_data_logs()` before
  any log write/HwBridge spawn, using Win32 Known Folder
  `FOLDERID_ProgramData` (not an env var): validates the ProgramData ancestor
  chain, keeps safe existing `aoostar-rs`/`logs`, quarantines unsafe entries by
  rename to `aoostar-rs.insecure-<timestamp>-<rand>` /
  `aoostar-rs.logs.insecure-...` without following links or deleting, and
  creates missing dirs atomically with `CreateDirectoryW` +
  `PROGRAM_DATA_LOGS_SDDL` (owner Administrators; SYSTEM+Admins Full; Users
  Read+Execute; protected DACL) then verifies. This fixes
  `EnsureSensors(...)` failing when the zip was manually copied and the helper
  was installed from the in-app UAC button without `install.ps1` creating
  ProgramData logs; failures exit non-zero / fail service startup (debugger
  output) and launcher `EnsureSensors` error logs hint to re-run `install.ps1`.
  `install.ps1` keeps the same safe policy/idempotent behavior.
- `memory_Temperature` now reports the average of the DIMM temperature sensors. It previously
  picked the highest memory "temperature", which is the SPD hub's fixed 85 °C critical-limit
  threshold, so the LCD always showed RAM at 85 °C.

### Security
- P11 security hotfix: shared `aster_helper::install_root_from_exe()`
  (fixes the `bin\bin` root bug in guard/service/install), guard required
  files include `HwBridge.exe.config` + `LibreHardwareMonitorLib.dll`,
  inherit-only ACEs skipped for objects/ancestors, ancestor narrow hijack mask
  with trusted owner checks and drive-root DELETE exception (default
  `C:\Program Files`/`C:\ProgramData` chains accepted); new read-only
  `aster-helper --check-destination <path>` shared by installer and launcher;
  `get_setup_status().installable` requires a trusted install folder and
  `install_helper_service` repeats the guard before UAC (portable extracts
  report `installable:false` with untrusted guidance; signed installer C still
  deferred).
- P11 ProgramData/log hygiene: `%ProgramData%\aoostar-rs` + `logs` created
  with restrictive owner/DACL at creation time (`DirectorySecurity`); unsafe
  existing ProgramData paths are quarantined by rename (`.insecure-<timestamp>-
  <random>`, no in-place ACL fixes/recursive delete, rename failure stops);
  helper verifies ProgramData/ancestors/log dirs/files before every first
  write/reopen/rotation (owner/DACL/inherit-only/reparse/hardlinks), opens log
  files with `CREATE_NEW`/`FILE_FLAG_OPEN_REPARSE_POINT` + post-open handle
  checks, fails closed to debugger output if unsafe, and passes a verified
  handle for HwBridge stdout/stderr; `-Uninstall` leaves ProgramData logs.
- P11 installer safety: destination preflight via `--check-destination` and
  recognition (missing/empty, `.aoostar-lcd-manifest.json` marker/manifest, or
  legacy A1 footprint) before any service stop/running check/migration/delete;
  refuses unrecognized non-empty destinations (e.g. `-Destination D:\Programs`)
  before touching anything; writes `.aoostar-lcd-manifest.json` listing every
  placed entry, locks/includes it in ACL verify, copies without nesting;
  upgrade/uninstall delete only manifest entries (or conservative known legacy
  A1 files), leave/report unknown files, remove root only when empty and never
  recursively delete the destination; creation-time restrictive ACL for new
  destination dirs; new i18n untrusted-folder guidance (211 keys en/vi).
- UI links no longer expose an arbitrary `open_url(url)` command: `open_link(link)`
  accepts only fixed IDs mapped to hardcoded repository/license/upstream/contributor
  GitHub URLs and the PawnIO download page (`repo`, `issues`, `releases`, `license_mit`,
  `license_apache`, `upstream`, `profile_shine911`, `profile_zehnm`, `profile_modhack`,
  `pawnio` -> `https://pawnio.eu/`); unknown IDs are rejected and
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
