# aoostar-rs

Reverse-engineered open client for the AOOSTAR WTR MAX / GEM12+ PRO second LCD screen. Rust workspace;
on Windows a small C# bridge (`hwbridge`) fills in sensors `aster-sysinfo` cannot read.

## Project

- Stack: Rust (edition 2024, `rust-version = "1.92"`, workspace `members = ["crates/*"]`), Tauri v2 + Svelte 5/Vite UI; Windows
  uses `aster-launcher.exe` (tray icon, `asInvoker`) supervising `asterctl`/`aster-sysinfo` as the logged-in user, plus the
  LocalSystem `aoostar-helper` service (`crates/aster-helper`) that owns HwBridge and fixed UART PnP recovery; C# `.NET Framework`
  for `HwBridge.exe`.
- Entry points: `crates/asterctl` (LCD control, sensor panels), `crates/aster-sysinfo` (sensor provider → text
  files in `cfg/sensors/`), `crates/aster-launcher` (Tauri v2 supervisor/tray shell), `crates/aster-launcher-core`
  (shared supervisor/config/display/power library), `crates/asterctl-lcd` (serial protocol library),
  `crates/aster-hwstats` (shared-memory sensor protocol), `hwbridge/HwBridge.cs` (Windows-only hardware sensors).
- Runtime config: Windows `%LOCALAPPDATA%\aoostar-rs\launcher.toml` (seeded/migrated from `launcher.default.toml`/old A1
  config), logs/runtime in the same tree; Linux XDG state unchanged. Windows `dist/` holds immutable binaries/assets + `install.ps1`
  + `launcher.default.toml` (built by `windows/package-dist.ps1`; gitignored).

## Commands

- Workspace: build the frontend first (`cd crates/aster-launcher/ui && npm ci && npm run check && npm run build`;
  Node >=20; `npm run test:logic` runs pure onboarding/helper mapping tests on Node >=22.6; `ui/dist` is gitignored and
  embedded via Tauri `custom-protocol`), then `cargo build --release`; tests: `cargo test -p aster-launcher-core -p aster-launcher
  -p aster-sysinfo` (or `cargo test` across the workspace).
- **From WSL (this dev environment):** host has NO C compiler (`cc` missing), no root, and cargo is not on
  PATH. Use `./build-from-wsl.sh [test|build|windows-check|windows-build]` — `test`/`build`/`windows-check`
  run in a Debian docker container (gcc + rustup `1.97`, `CARGO_TARGET_DIR=/tmp/target` so repo `target/`
  stays clean); `windows-build` calls the REAL Windows toolchain directly from WSL via interop
  (`cargo.exe` + `csc.exe` + `powershell.exe`) and produces `dist\` — needs the repo on `/mnt/c` and
  `aster-launcher.exe` not running. For direct cargo use: `export PATH="$HOME/.cargo/bin:$PATH"`.
- Formatting: `cargo fmt --all -- --check` (repo is currently fmt-clean).
- Windows (deployables): build the frontend (`crates/aster-launcher/ui`: `npm ci && npm run build`), then
  `cargo build --release --bins` (builds aster-launcher, aster-sysinfo, asterctl, aster-helper, aster-setup with
  empty payload, aster-uninstall), `hwbridge\build.ps1`, `windows/package-dist.ps1` (adds `dist\uninstall.exe`),
  and `windows\build-setup.ps1` (creates the payload zip from `dist\`, sets `ASTER_SETUP_PAYLOAD`, rebuilds
  `aster-setup`, emits `aoostar-rs-<ref>-windows-x64-setup.exe` + `.sha256`; needs Node.js 20+ and WebView2 at runtime).
  `cargo test -p aster-launcher-core`/`-p aster-launcher` run unprivileged (the launcher manifest is now `asInvoker`;
  `aster-helper` service/ACL APIs need Windows target checks + real Windows manual QA).
- hwbridge (C#, Windows `powershell.exe`, also works from WSL): `.\hwbridge\build.ps1` — downloads the pinned
  NuGet deps (LibreHardwareMonitorLib 0.9.6 + net472 closure, SHA256-checked) into `hwbridge/lib/` (gitignored),
  then compiles with `csc.exe`. `HwBridge.exe.config` probes `lib\`. Bumping LHM = edit the table in `build.ps1`.
- aster-sysinfo flags: `--out <file> --temp-dir <dir> --refresh <2|5|10|30> [--disk-refresh <secs>] [--smartctl] [--console]`
- asterctl: `asterctl --config Monitor3.json` (configs + images in `cfg/`, sensor files in `cfg/sensors/`);
  add `--shm` to also read shared memory (`AOOSTAR_HW_STATS` sysinfo slot; on Windows the helper's read-only
  `Global\AOOSTAR_HW_STATS_SC` HwBridge slot).

## Architecture

- `crates/aster-launcher-core` — reusable launcher library (used by `aster-launcher` and the Tauri app):
  config/TOML writes (`config.rs`), platform paths incl. `ui_state_file()` (`paths.rs`), display state/follow watcher (`display.rs`),
  child supervision/restart backoff (`process.rs`), kill-on-close job/PDEATHSIG (`job.rs`), Windows power
  sleep/resume + UART re-enumeration (`power.rs`, `device.rs`), logging (`logging.rs`), and shared
  refresh/theme/display actions (`actions.rs`).
- `crates/aster-launcher` — Tauri v2 app shell: tray icon with only Quit + left-click window show
  (`tray.rs`), managed supervisor state + snake_case `StateDto` IPC schema (`state.rs`), Tauri commands
  (`commands.rs`; `open_link` fixed About-link allowlist incl. `pawnio` + absolute opener paths; `get_setup_status`/
  `install_helper_service` helper DTO/commands; `get_ui_state`/`complete_onboarding` for `ui-state.json`;
  `ui_state.rs`), first-run window show vs hidden-to-tray (`main.rs`), idempotent shared shutdown (`shutdown.rs`),
  single-instance via `tauri-plugin-single-instance`, Svelte 5 + TypeScript + Vite frontend (`ui/`, P5/A2-2; fixed
  920x660 window with first-run onboarding Welcome/Setup/Quick tour/Ready, Home/Logs/About tabs, helper/PawnIO
  status + replay, draft/save, version constant, external links, JSON i18n en/vi; see `crates/aster-launcher/README.md`).
  Onboarding completion is persisted per user (`%LOCALAPPDATA%\aoostar-rs\ui-state.json` on Windows,
  `$XDG_STATE_HOME/aoostar-rs/ui-state.json` on Linux). The launcher is `asInvoker`; Windows installer `windows/install.ps1`
  (included in `dist\`) installs the privilege-split helper service in `crates/aster-helper` (LocalSystem
  `aoostar-helper`: HwBridge `--shm-global` + fixed UART PnP, install guard, pipe protocol) and migrates A1
  Program Files state to LocalAppData. Design/status in `docs/windows/privilege-split.md`; docs in `docs/windows/README.md`.
  Delegates supervision to
  `aster-launcher-core`; Linux needs `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `librsvg2-dev`, plus Node >=20/npm
  to build `ui/dist` before plain cargo builds.
- `crates/aster-setup` — Windows native Win32 GUI installer `aster-setup.exe` (single-file, embedded payload zip
  read at build time from `ASTER_SETUP_PAYLOAD`; dev fallback adjacent `payload.zip`/`dist\`) and
  `aster-uninstall.exe` (installed as `<dest>\uninstall.exe`; `requireAdministrator` + Common-Controls v6 +
  PerMonitorV2 manifest, icon/version resources via `winresource`). Pure cross-platform modules (`manifest`,
  `payload`, `preflight`, `fsutil`, `paths`, `logging`) with unit tests; Windows engine/GUI (`win`, `shortcuts`,
  `install`, `uninstall`, `gui`) reuses `aster-helper::guard` (destination/ACL/ProgramData helpers) and the same
  `.aoastar-lcd-manifest.json` schema as `install.ps1` so setup/uninstaller/install.ps1 interoperate. Default
  install `C:\Program Files\AOOSTAR LCD`, helper service optional/default on, desktop shortcut default off,
  Start Menu shortcut + Apps & Features uninstall entry, `explorer.exe` launch handoff, uninstall preserves
  `%LOCALAPPDATA%\aoostar-rs` + `%ProgramData%\aoostar-rs\logs` and schedules its running self for deletion on
  restart. No console; setup/uninstall logs in `%LOCALAPPDATA%\aoostar-rs\logs\setup.log`/`uninstall.log`
  (fallback `%TEMP%`). Unsigned for now (SmartScreen "Unknown publisher" documented; signed installer = future C).
- `crates/aster-helper` — Windows LocalSystem service `aoostar-helper` (Linux stub for workspace build/tests):
  install/uninstall via SCM, install-directory guard (`guard.rs`), HwBridge `--shm-global` supervision on
  `Global\AOOSTAR_HW_STATS_SC` (explicit DACL), fixed UART PnP recovery, named-pipe protocol/client/probe
  (`aster_helper` lib); A2 privilege split.
- `crates/aster-hwstats` — shared-memory sensor protocol (named region `AOOSTAR_HW_STATS`, two fixed
  producer slots, per-slot header `magic/version/sequence/timestamp_ms` + `label: value` payload). Windows
  backend is a pagefile-backed named file mapping (`CreateFileMappingW`/`MapViewOfFile`, matching C#
  `MemoryMappedFile.CreateOrOpen`); POSIX shm backend used by unit tests. The only unsafe code lives here
  (binaries keep `#![deny(unsafe_code)]`).
- `crates/aster-sysinfo` — `SysinfoSource` (sysinfo crate: cpu/mem/swap/disks/net/temps) + Linux-only
  per-disk storage/`smartctl` sensors. Writes `label: value` text file atomically, or with `--shm`
  into the shared-memory SysInfo slot (the launcher's Windows default).
- `crates/asterctl` — LCD display: parses AOOSTAR-X `Monitor*.json` panels, renders, rotates, reads sensor
  values from text files and (with `--shm`) from the shared-memory region, speaks the serial protocol (`asterctl-lcd`).
- `hwbridge/HwBridge.cs` — loads `LibreHardwareMonitorLib` (upstream NuGet, same library AOOSTAR-X uses; no
  AOOSTAR-X binaries are redistributed — see `hwbridge/NOTICE.md`), writes
  CPU/GPU/mobo/memory temps + GPU load. The `aoostar-helper` service launches it with `--shm-global`
  (publishes into `Global\AOOSTAR_HW_STATS_SC` slot 0; legacy `--shm` uses `AOOSTAR_HW_STATS`); file mode
  writes `cfg/sensors/hwbridge.txt`; needs Administrator/LocalSystem.
- `cfg/` — `Monitor3.json` (default panel config), `sensor-mapping.cfg`, `sensors/*.txt` (runtime output,
  gitignored).

## Conventions

- SPDX headers `MIT OR Apache-2.0` on Rust files; `#![forbid(non_ascii_idents)]` + `#![deny(unsafe_code)]` in binaries.
- aster-launcher: never-panic contract — config/logging never return `Err` (bad TOML → defaults + log line);
  Windows/Linux desktop runtime (Tauri v2 + Svelte UI); unit tests must stay cross-platform (Windows-only code
  is manually verified). Packaging/CI: `linux/package.sh` and `PKGBUILD` build the UI and declare WebKitGTK 4.1
  runtime deps; `windows/package-dist.ps1` checks `ui/dist` and keeps the portable `dist\` layout.
- Refresh intervals are constrained to {2, 5, 10, 30}s everywhere (`config.rs` `REFRESH_OPTIONS`, aster-sysinfo
  `--refresh` parser, `HwBridge.cs`). `refresh_time` (launcher.toml) is the shared option; legacy
  `sysinfo_refresh` / `hwbridge_refresh` still honored when it is unset (backward compat).
- `HwBridge.cs` is deliberately old-style C# (no tuples, no string interpolation, no LINQ) — keep it that way
  so it compiles with plain .NET Framework `csc`.
- Changelog: `CHANGELOG.md` (Keep a Changelog); docs in `docs/`; branch of record: `windows`.
- Windows helper/installer safety (P11): `aster_helper::install_root_from_exe` derives `<root>` from `<root>\\bin\\aster-helper.exe`; guard checks root/ancestors/reparse/owner/DACL (inherit-only skipped, narrow ancestor mask, drive-root DELETE ignored, required config/LLM DLL); `aster-helper --check-destination <path>` is the read-only preflight used by `install.ps1` and mirrored by launcher `installable`/pre-UAC checks; ProgramData logs use creation-time ACL, quarantine-by-rename of unsafe existing paths, are ensured by `--install-service`/service startup via KnownFolder `FOLDERID_ProgramData` (`ensure_program_data_logs`) as well as `install.ps1`, verified safe logging (fail closed to debugger) and a verified HwBridge log handle; `install.ps1` recognizes destinations (empty/manifest `.aoostar-lcd-manifest.json`/legacy), deletes only manifest/known legacy entries (never recursive root delete), leaves unknown files and ProgramData logs on uninstall; signed installer (C) remains deferred.

## Notes

- TODO/known-issues live in `TODO.md` (e.g. tray edge cases, `launcher.log` rotation, config validation polish).
- WSL build recipe + gotchas are documented in `build-from-wsl.sh` (header).
