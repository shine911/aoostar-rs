# aoostar-rs

Reverse-engineered open client for the AOOSTAR WTR MAX / GEM12+ PRO second LCD screen. Rust workspace;
on Windows a small C# bridge (`hwbridge`) fills in sensors `aster-sysinfo` cannot read.

## Project

- Stack: Rust (edition 2024, `rust-version = "1.92"`, workspace `members = ["crates/*"]`), Tauri v2 + Svelte 5/Vite UI; Windows uses
  `aster-launcher.exe` (tray icon) to run all children hidden + elevated; C# `.NET Framework` for `HwBridge.exe`.
- Entry points: `crates/asterctl` (LCD control, sensor panels), `crates/aster-sysinfo` (sensor provider → text
  files in `cfg/sensors/`), `crates/aster-launcher` (Tauri v2 supervisor/tray shell), `crates/aster-launcher-core`
  (shared supervisor/config/display/power library), `crates/asterctl-lcd` (serial protocol library),
  `crates/aster-hwstats` (shared-memory sensor protocol), `hwbridge/HwBridge.cs` (Windows-only hardware sensors).
- Runtime config: `dist/launcher.toml` (built from `windows/launcher.default.toml`). `dist/` is gitignored
  (output of `windows/package-dist.ps1`).

## Commands

- Workspace: build the frontend first (`cd crates/aster-launcher/ui && npm ci && npm run check && npm run build`;
  Node >=20; `ui/dist` is gitignored and embedded via Tauri `custom-protocol`), then `cargo build --release`;
  tests: `cargo test -p aster-launcher-core -p aster-launcher -p aster-sysinfo` (or `cargo test` across the workspace).
- **From WSL (this dev environment):** host has NO C compiler (`cc` missing), no root, and cargo is not on
  PATH. Use `./build-from-wsl.sh [test|build|windows-check|windows-build]` — `test`/`build`/`windows-check`
  run in a Debian docker container (gcc + rustup `1.97`, `CARGO_TARGET_DIR=/tmp/target` so repo `target/`
  stays clean); `windows-build` calls the REAL Windows toolchain directly from WSL via interop
  (`cargo.exe` + `csc.exe` + `powershell.exe`) and produces `dist\` — needs the repo on `/mnt/c` and
  `aster-launcher.exe` not running. For direct cargo use: `export PATH="$HOME/.cargo/bin:$PATH"`.
- Formatting: `cargo fmt --all -- --check` (repo is currently fmt-clean).
- Windows (deployables): build the frontend (`crates/aster-launcher/ui`: `npm ci && npm run build`), then
  `cargo build --release`, `hwbridge\build.ps1`, and `windows/package-dist.ps1` (needs Node.js 20+ and the
  WebView2 Runtime at runtime).
  `cargo test -p aster-launcher-core` runs unprivileged; `cargo test -p aster-launcher` on Windows
  still links a `requireAdministrator` manifest and needs an elevated shell or `__COMPAT_LAYER=RunAsInvoker`.
- hwbridge (C#, Windows `powershell.exe`, also works from WSL): `.\hwbridge\build.ps1` — downloads the pinned
  NuGet deps (LibreHardwareMonitorLib 0.9.6 + net472 closure, SHA256-checked) into `hwbridge/lib/` (gitignored),
  then compiles with `csc.exe`. `HwBridge.exe.config` probes `lib\`. Bumping LHM = edit the table in `build.ps1`.
- aster-sysinfo flags: `--out <file> --temp-dir <dir> --refresh <2|5|10|30> [--disk-refresh <secs>] [--smartctl] [--console]`
- asterctl: `asterctl --config Monitor3.json` (configs + images in `cfg/`, sensor files in `cfg/sensors/`);
  add `--shm` to also read the `AOOSTAR_HW_STATS` shared-memory region (HwBridge slot).

## Architecture

- `crates/aster-launcher-core` — reusable launcher library (used by `aster-launcher` and the Tauri app):
  config/TOML writes (`config.rs`), platform paths (`paths.rs`), display state/follow watcher (`display.rs`),
  child supervision/restart backoff (`process.rs`), kill-on-close job/PDEATHSIG (`job.rs`), Windows power
  sleep/resume + UART re-enumeration (`power.rs`, `device.rs`), logging (`logging.rs`), and shared
  refresh/theme/display actions (`actions.rs`).
- `crates/aster-launcher` — Tauri v2 app shell: tray icon with only Quit + left-click window show
  (`tray.rs`), managed supervisor state + snake_case `StateDto` IPC schema (`state.rs`), Tauri commands
  (`commands.rs`; `open_link` fixed About-link allowlist + absolute opener paths), Windows startup install guard
  (`install_guard.rs`), idempotent shared shutdown (`shutdown.rs`), single-instance via
  `tauri-plugin-single-instance` (`main.rs`), Svelte 5 + TypeScript + Vite frontend (`ui/`, P5; fixed 920x660
  window with Home/Logs/About tabs, draft/save, version constant, external links, JSON i18n en/vi; see
  `crates/aster-launcher/README.md`). Windows installer is `windows/install.ps1` (included in `dist\`); A2
  privilege-split research is in `docs/windows/privilege-split.md`. Delegates supervision to
  `aster-launcher-core`; Linux needs `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `librsvg2-dev`, plus Node >=20/npm
  to build `ui/dist` before plain cargo builds.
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
  CPU/GPU/mobo/memory temps + GPU load. `--shm` mode (used by the launcher) publishes into the
  `AOOSTAR_HW_STATS` region slot 0; legacy mode writes `cfg/sensors/hwbridge.txt`; needs Administrator.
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

## Notes

- TODO/known-issues live in `TODO.md` (e.g. tray edge cases, `launcher.log` rotation, config validation polish).
- WSL build recipe + gotchas are documented in `build-from-wsl.sh` (header).
