# Windows

## Requirements

- Windows 10/11 x64.
- **Microsoft Edge WebView2 Runtime** (Evergreen). Windows 11 and up-to-date
  Windows 10 normally have it preinstalled. If it is missing,
  `aster-launcher.exe` shows a native message box with the download URL
  (<https://developer.microsoft.com/microsoft-edge/webview2/>) and exits with
  code 1 before starting Tauri. The portable distribution does not bundle the
  ~150 MB fixed-version runtime; install the shared Evergreen runtime once.
- [PawnIO](https://pawnio.eu/) for CPU/GPU/motherboard temperatures and GPU
  load via `HwBridge.exe` (basic LCD control and system sensors work without
  it). Onboarding Setup and Logs → Diagnostics detect whether PawnIO is present
  and offer a **Download PawnIO** link through the fixed `open_link("pawnio")`
  allowlist entry.

## Build from source

### asterctl / aster-sysinfo

1. Install Rust and Cargo, following the [Rust installation page](https://www.rust-lang.org/tools/install).
   At least Rust version 1.92 is required.
2. Install **Node.js 20+ with npm** for the Svelte/Vite UI in
   `crates\aster-launcher\ui`.
3. Checkout project:

```shell
git clone https://github.com/shine911/aoostar-rs.git
cd aoostar-rs
```

4. Build the frontend first, then the binaries:

```powershell
Push-Location crates\aster-launcher\ui
npm ci
npm run build
Pop-Location

cargo build --release
```

The binaries will be located in `.\target\release\`. The frontend is
embedded into `aster-launcher.exe` by Tauri's default `custom-protocol`
feature; `crates\aster-launcher\ui\dist` is generated and gitignored.

Unlike Linux, no extra C/system dev packages (`libudev-dev`, WebKitGTK, GTK3)
are required — the serial port and sysinfo crates use native Windows APIs.

The launcher manifest is now `asInvoker` (no UAC embedding for
`aster-launcher.exe` or its tests), so `cargo test -p aster-launcher` runs in
a normal shell like the other crates. The separate `aster-helper` binary
contains the privileged Windows service (SCM/service FFI in `windows-sys`).

### hwbridge

`aster-sysinfo` can only read the sensors exposed by the [sysinfo](https://github.com/GuillaumeGomez/sysinfo) crate.
On Windows, this does not include per-component temperatures, GPU load, or motherboard/memory sensors.
[hwbridge](https://github.com/shine911/aoostar-rs/blob/main/hwbridge/HwBridge.cs) is a small standalone tool that
loads [LibreHardwareMonitorLib](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) (the same library
AOOSTAR-X itself uses, taken from its official NuGet package), and writes those additional sensor values into
a text file that `asterctl` picks up like any other sensor source (see
[Text File Data Source](../sensor/provider/text_file.md)).

It is written in deliberately old-style C# (no tuples, no string interpolation, no LINQ), so it compiles with the
plain .NET Framework compiler that ships with Windows — no .NET SDK install required.

1. Build `HwBridge.exe` from the repository root:

```powershell
.\hwbridge\build.ps1
```

   The script downloads the pinned NuGet packages (LibreHardwareMonitorLib 0.9.6 and its .NET Framework
   dependencies), verifies their SHA256, extracts the DLLs into `hwbridge\lib\`, and compiles `HwBridge.cs`
   with `C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe`. Licenses are listed in
   [hwbridge/NOTICE.md](https://github.com/shine911/aoostar-rs/blob/main/hwbridge/NOTICE.md).

2. Keep `HwBridge.exe.config` next to `HwBridge.exe`; it tells .NET to load the DLLs from `lib\`.

3. `HwBridge.exe` needs Administrator/LocalSystem rights because the underlying
   `LibreHardwareMonitorLib`/PawnIO stack reads hardware registers. The
   `aoostar-helper` service launches it automatically (as LocalSystem) with
   `HwBridge.exe --shm-global <refresh>`; for manual diagnostics run it from an
   elevated shell.

   Usage: `HwBridge.exe --shm-global [refresh] [--raw] [--verbose]` (global
   service region `Global\AOOSTAR_HW_STATS_SC`), legacy
   `HwBridge.exe --shm [refresh]` (`AOOSTAR_HW_STATS`) or
   `HwBridge.exe <file> [refresh] [--raw] [--verbose]`.
   By default only the keys the panels use are published (`cpu_temperature`, `motherboard_temperature`,
   `memory_Temperature`, `gpu_core`, `gpu_temperature`) and the console/log summary is printed on the first
   tick and when the sensor count changes. `--raw` additionally publishes every individual sensor as
   `hw_<HardwareType>_<SensorType>_<Name>` (diagnostics, e.g. comparing against AOOSTAR-X), and `--verbose`
   prints the summary on every tick.

> **Prerequisite:** install [PawnIO](https://pawnio.eu/) first. `LibreHardwareMonitorLib` reads
> hardware registers through the PawnIO driver stack; without it the CPU / motherboard / memory
> temperature sensors stay empty.

See [sensor-mapping.cfg](https://github.com/shine911/aoostar-rs/blob/main/cfg/sensor-mapping.cfg) for an example
mapping between AOOSTAR-X panel sensor labels and the labels `aster-sysinfo`/`hwbridge` produce on Windows.

## Packaging and running

After building the frontend (`npm ci && npm run build` in
`crates\aster-launcher\ui`), building the workspace binaries
(`cargo build --release --bins`: `aster-launcher`, `aster-helper`,
`aster-sysinfo`, `asterctl`), and building `HwBridge.exe` as described above,
assemble the portable folder:

```powershell
.\windows\package-dist.ps1
```

This creates `dist\` containing `aster-launcher.exe`, `install.ps1`,
`uninstall.exe`, `bin\aster-helper.exe`, `bin\aster-sysinfo.exe`,
`bin\asterctl.exe`, `hwbridge\`, `cfg\`, `fonts\`, and
`launcher.default.toml`. `cargo build --release --bins` also builds
`aster-setup.exe` and `aster-uninstall.exe`; `package-dist.ps1` copies
`aster-uninstall.exe` as `dist\uninstall.exe`. The Tauri frontend is embedded
in `aster-launcher.exe`, so no web assets are copied. It checks that
`crates\aster-launcher\ui\dist\index.html` exists and reports if the
frontend was not built. `dist\` contains **no mutable**
`launcher.toml`/`logs\` (state now lives in `%LOCALAPPDATA%\aoostar-rs`), so
it can be zipped for release or installed with `install.ps1`; quit a running
`aster-launcher.exe` first.

Build the single-file installer after `package-dist.ps1`:

```powershell
.\windows\build-setup.ps1
```

`build-setup.ps1` creates a temporary payload zip from `dist\` (excluding
`aster-setup.exe`, mutable `launcher.toml`/logs and any install manifest
marker), validates the required runtime files, sets `ASTER_SETUP_PAYLOAD`,
rebuilds `aster-setup` (build.rs reads the env var, copies it to
`$OUT_DIR/payload.zip` and embeds it with `include_bytes!`; when the env var is
unset an empty marker is embedded and the binary falls back to an adjacent
`payload.zip` or `dist\` folder with a clear error if absent), and writes
`aoostar-rs-<ref>-windows-x64-setup.exe` (with matching `.sha256`) in the repo
root. The `.github/workflows/release-windows.yml` workflow builds the frontend,
`cargo build --release --bins` (empty-payload setup/uninstall), HwBridge,
`package-dist.ps1`, the portable zip+checksum, then `build-setup.ps1` and
uploads both the setup exe (primary) and the portable zip (secondary), plus
`uninstall.exe` inside the payload/zip. `crates/aster-setup` compiles on Linux
as a stub/library with cross-platform unit tests and on Windows as the native
GUI binaries (Win32 subsystem, embedded `requireAdministrator` +
Common-Controls v6 + PerMonitorV2 manifest, icon/version resources via
`winresource`).

## Privilege split (A2)

Full design background is in [privilege-split.md](privilege-split.md). The
implemented model is:

| Component | Account / privilege | Role |
| --- | --- | --- |
| `aster-launcher.exe` | logged-in user (`asInvoker`, **no UAC at launch**) | Tauri/WebView2 UI, config/state, supervisor for `aster-sysinfo` + `asterctl`, helper pipe client |
| `bin\aster-sysinfo.exe` | logged-in user | system sensors (per-session `AOOSTAR_HW_STATS` slot 1) |
| `bin\asterctl.exe` | logged-in user | LCD rendering/serial port; reads per-session `AOOSTAR_HW_STATS` (sysinfo) and read-only global `Global\AOOSTAR_HW_STATS_SC` (HwBridge) |
| `aoostar-helper` (`bin\aster-helper.exe`) | **LocalSystem** Windows service (`SERVICE_AUTO_START`, restart on failure) | fixed pipe actions: HwBridge lifecycle + fixed AOOSTAR UART PnP recovery |
| `hwbridge\HwBridge.exe` | child of `aoostar-helper` (LocalSystem) | PawnIO/LibreHardwareMonitor sensors into `Global\AOOSTAR_HW_STATS_SC` slot 0 |

- **UAC** is required only to run the setup exe / `uninstall.exe` / fallback
  `install.ps1` (install/update/uninstall or
  explicit repair/`install_helper_service`), never to start the launcher. The
  explicit helper install/repair button lives in onboarding Setup and
  Logs → Diagnostics (and calls `install_helper_service`); opening the app or
  completing/replaying onboarding never triggers UAC by itself.
- **Install directory** (`C:\Program Files\AOOSTAR LCD` by default) is
  immutable and admin-only (owner Administrators, ACL SYSTEM + Administrators
  full control, Users read + execute). **User state** is per-user in
  `%LOCALAPPDATA%\aoostar-rs`:
  - `launcher.toml` — config (comment-preserving writes);
  - `ui-state.json` — onboarding completion (`{"onboarding_version":1,
    "onboarding_completed":true}`; missing/corrupt files are treated as not
    completed and logged);
  - `logs\` — `launcher.log`, `aster-sysinfo.log`, `asterctl.log`;
  - `runtime\` — `display.state`, `uart.stuck`, `sensors\`.
  Program Files only keeps immutable assets/binaries and
  `launcher.default.toml`.
- **First-run config/migration**: if
  `%LOCALAPPDATA%\aoostar-rs\launcher.toml` is missing, the launcher seeds
  it from `<install>\launcher.default.toml`; if an old A1
  `<install>\launcher.toml` is still present and readable, that file is
  migrated verbatim (comments preserved) once and the action is logged.
  `install.ps1` also migrates an old A1 `<Destination>\launcher.toml` and
  `logs\` to the invoking user's `%LOCALAPPDATA%\aoostar-rs` before replacing
  Program Files (existing user state is never overwritten).
- **Helper service**: name `aoostar-helper`, display name
  `AOOSTAR LCD Helper`, LocalSystem, auto-start, recovery restart on failure
  (5 s / 15 s / 60 s). Binary path is the absolute
  `<install>\bin\aster-helper.exe`; logs are in
  `%ProgramData%\aoostar-rs\logs\` (`aster-helper.log`, `hwbridge.log`).
  `install.ps1` calls `bin\aster-helper.exe --install-service` (idempotent
  update) and verifies the service is running; `-NoService` skips that step.
- **Helper install root + guard**: one shared
  `aster_helper::install_root_from_exe()` derives `<root>` from
  `<root>\bin\aster-helper.exe` (file/`bin` case-insensitive; rejects any
  other layout) and is used by the guard, `service::serve_loop` (HwBridge path,
  client validation, global shm), `--install-service` and the launcher
  preflight — fixing the earlier `bin\bin` root bug. Both
  `--install-service` and service startup verify the install directory before
  doing anything privileged: require the canonical running exe to equal
  `<root>\bin\aster-helper.exe`; reject symlink/junction/reparse points on the
  root, tree and existing ancestors; reject untrusted owners (only
  Administrators `S-1-5-32-544`, LocalSystem `S-1-5-18`, TrustedInstaller);
  reject NULL DACLs and any applicable allow ACE granting write/delete/ACL/
  owner/generic rights to non-trusted SIDs (including per-file ACEs on
  `hwbridge\lib\*.dll`/configs; unknown applicable allow ACE types fail
  closed). Required dirs/files include `bin`, `hwbridge`, `hwbridge\lib`,
  `cfg`, `fonts`, `aster-launcher.exe`, `bin\aster-helper.exe`,
  `bin\aster-sysinfo.exe`, `bin\asterctl.exe`, `hwbridge\HwBridge.exe`,
  `hwbridge\HwBridge.exe.config` and
  `hwbridge\lib\LibreHardwareMonitorLib.dll`. **Ancestors** (`C:\`,
  `C:\Program Files`, `C:\ProgramData`, …) use the narrow hijack mask
  (`DELETE`, `FILE_DELETE_CHILD`, `WRITE_DAC`, `WRITE_OWNER`, `GENERIC_ALL`,
  `ACCESS_SYSTEM_SECURITY`), keep the trusted owner check and skip
  `INHERIT_ONLY_ACE` entries (they apply to children, checked individually);
  drive-root ancestors (`C:\`, `D:\`) additionally ignore the `DELETE` bit
  (a drive root cannot be renamed). The install root/subdirs/files themselves
  use the full write/delete/ACL mask. Default `C:\Program Files\AOOSTAR
  LCD` chains therefore pass logically, while portable extracts under
  Downloads/Desktop fail. A refused `--install-service` prints an error and
  exits non-zero; a refused service start is logged (when logging is safe) and
  fails the service start.
- **Read-only destination preflight (`--check-destination`)**:
  `bin\aster-helper.exe --check-destination <path>` requires no elevation,
  writes nothing (does not touch service/logs), validates an absolute
  drive-qualified path, rejects reparse points on the path and existing
  ancestors, checks existing ancestors (trusted owner, narrow mask, inherit-only
  skipped, drive-root DELETE ignored), and if `<path>` exists requires a
  directory with trusted owner/full-mask-safe DACL/no reparse; exit 0 = safe,
  non-zero with stderr = unsafe/invalid. The launcher uses the same guard for
  `get_setup_status().installable` and repeats the check before requesting UAC
  (refusing with no UAC prompt when the folder is missing the helper or is
  user-writable/untrusted). `install.ps1` calls `--check-destination` for
  destination and `%ProgramData%` path checks instead of duplicating ACL mask
  logic in PowerShell. This preflight/UAC guard is **defense-in-depth only**:
  the extracted installer script/binary is user-writable before elevation; the
  real distribution boundary is a signed installer/code signing (C, deferred).
- **ProgramData logs (safe creation + runtime verification)**:
  `%ProgramData%\aoostar-rs` and `logs\` are ensured by **both** the
  installer and the helper: `aster-helper.exe --install-service` (elevated) and
  service startup call `ensure_program_data_logs()` before any log write or
  HwBridge spawn, so manual copies (`C:\Program Files\aoostar-rs` + in-app
  **Install helper service**) and in-app UAC setup prepare the same protected
  logs directory without requiring `install.ps1`. The helper resolves
  `%ProgramData%` via Win32 Known Folder `FOLDERID_ProgramData`
  (`SHGetKnownFolderPath`, not a user-overridable env var) and validates the
  ProgramData ancestor chain (trusted owner, narrow hijack mask, inherit-only
  skipped, no reparse). Existing `aoostar-rs`/`logs` entries that pass the
  strict object check (trusted owner, full dangerous-mask safe, no reparse, no
  unsafe tree entries for `logs`) are kept; missing/missing-parent entries are
  created with `CreateDirectoryW` + `SECURITY_ATTRIBUTES`/SDDL
  `O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200A9;;;BU)`
  (`PROGRAM_DATA_LOGS_SDDL`: owner Administrators, SYSTEM + Administrators
  Full, Users Read+Execute, protected DACL, no inherit-only grants) applied
  atomically at creation, then verified by the guard; unsafe/wrong-type/
  reparse entries are quarantined by rename to
  `aoostar-rs.insecure-<timestamp>-<rand>` (or `aoostar-rs.logs.insecure-...`
  in ProgramData for just `logs`) — never in-place ACL fixes, recursive delete
  or following links — and a rename failure returns an error (fail closed).
  `--install-service` exits non-zero with clear stderr if preparation fails;
  service startup fails safe (debugger output via `OutputDebugStringW` +
  error exit). `install.ps1` has its own `Ensure-ProgramDataLogs` with the same
  ACL policy (creation-time `DirectorySecurity`, `--check-destination`
  verification, quarantine-by-rename); running either path first leaves the
  other idempotently satisfied (no drift; `-Uninstall` leaves ProgramData logs).
  The helper then verifies ProgramData/ancestors, the `aoostar-rs`/`logs` dirs
  and log files before every first write/reopen/rotation (trusted owner, DACL
  no non-admin write/delete/ACL rights, inherit-only skipped, no reparse
  points, safe log filenames); log files are opened with
  `CREATE_NEW`/`FILE_FLAG_OPEN_REPARSE_POINT` and post-open handle checks (no
  reparse, `nNumberOfLinks <= 1`, final path matches). If verification still
  fails the helper fails closed for file logging (Windows debugger output
  only, no arbitrary write) and refuses to spawn HwBridge without a verified
  log handle; normal startup after `ensure_program_data_logs()` passes so
  `EnsureSensors`/HwBridge spawn succeed. Users can read/list ProgramData logs
  but cannot write/delete/change ACLs.
- **Helper IPC (`\\.\pipe\aoostar-helper`)**: message-mode named pipe with
  SDDL `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)` (SYSTEM/Administrators
  full, Interactive Users read+write; no WRITE_DAC/WRITE_OWNER). The service
  keeps a small pool (6) of concurrent pipe instances listening continuously
  (the first instance uses `FILE_FLAG_FIRST_PIPE_INSTANCE` for anti-squatting;
  additional instances omit that flag; each worker reuses its instance via
  `DisconnectNamedPipe`/`ConnectNamedPipe`), so there is no missing-pipe gap
  between sequential clients. Each client is validated on every connection:
  interactive session (session 0 rejected), canonical executable path must
  equal `<install>\aster-launcher.exe`; messages are bounded to 4096 bytes,
  JSON-encoded, rate-limited (60 requests / 10 s) and only fixed actions are
  accepted: `ping`, `get_status`, `ensure_sensors {refresh_secs: 2|5|10|30}`,
  `stop_sensors`, `restart_uart`. No path, URL, command line or other argument
  crosses the pipe. Protocol version is `1`. Normal client disconnects
  (`ERROR_BROKEN_PIPE`/`ERROR_NO_DATA`) end a connection quietly (no error-log
  flood); the launcher client also retries transient pipe-open failures
  (`FILE_NOT_FOUND`/`PIPE_BUSY`) briefly within a bounded request budget.
- **Helper shared memory**: the service creates
  `Global\AOOSTAR_HW_STATS_SC` (128 KiB, two-slot layout) before launching
  HwBridge with SDDL `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;IU)`
  (SYSTEM/Administrators full, Interactive Users **read-only**; not writable
  by users). HwBridge runs as LocalSystem and writes slot 0 via
  `--shm-global`; `asterctl` opens that mapping read-only. `aster-sysinfo` and
  `asterctl` keep using the per-session `AOOSTAR_HW_STATS` region for slot 1,
  so basic mode (no helper) still shows system sensors, LCD themes and display
  control.
- **Launcher supervision**: on Windows the launcher supervises only
  `aster-sysinfo` and `asterctl` (kill-on-close Job Object for
  `aster-sysinfo`; `asterctl` stays alive briefly to blank the LCD after a
  launcher crash, as before). HwBridge is no longer a launcher child; the
  Logs tab lists the two supervised children and the helper/HwBridge state is
  exposed via `get_setup_status` (`SetupStatusDto`), not faked as a child.
  On startup (background thread) the launcher pings the helper and calls
  `EnsureSensors(refresh)`; the same background reconcile thread then checks
  helper status every ~2 s and re-sends `EnsureSensors` (with 2 s → 30 s
  exponential backoff and duplicate errors suppressed) if the helper becomes
  reachable later, restarts without sensors requested, HwBridge is not
  running, or the configured refresh changed; **Save changes** on refresh
  calls `EnsureSensors` immediately with the new interval; shutdown/Quit calls
  `StopSensors` (best effort, 1 s timeout) so quitting is never blocked by a
  dead service. If the helper is missing/stopped/outdated the launcher still
  runs in basic mode and logs clear diagnostics (no admin prompt, no
  auto-install).
- **Status/onboarding IPC commands** (available cross-platform; Linux returns
  `unsupported`/`not_applicable`): `get_setup_status` -> `SetupStatusDto`
  (`platform`, `helper_state`, `helper_available`, `helper_version`,
  `protocol_version`, `hwbridge_running`, `sensors_healthy`,
  `uart_recovery_available`, `pawnio_state`, `installable`, `service_name`,
  `reasons`). `installable` is true only on Windows when
  `bin\aster-helper.exe` exists **and** the install folder passes
  `verify_install_dir_at` (root + ancestors + required tree + no reparse); when
  the folder is untrusted/user-writable `reasons` carries `Install folder is
  not protected from non-administrators — run install.ps1 from an elevated
  PowerShell to install into C:\Program Files\AOOSTAR LCD (...)` and the
  onboarding/Logs guidance shows untrusted-folder copy instead of missing
  binary; `install_helper_service` (Windows only) runs the fixed installed
  `bin\aster-helper.exe --install-service` elevated via `ShellExecuteExW`
  verb `runas` (UAC cancel is reported clearly), waits for exit and polls the
  refreshed status; `get_ui_state` / `complete_onboarding` read and persist the
  narrow `UiStateDto` (`{"onboarding_version":1,"onboarding_completed":bool}`)
  with no path argument accepted from the webview. `open_link` accepts the
  fixed `pawnio` id for `https://pawnio.eu/` in addition to the repository/
  license/contributor links. See `crates/aster-launcher/README.md` for full
  JSON shapes and helper-state semantics. PawnIO detection is best-effort:
  checks `%SystemRoot%\System32\drivers\PawnIO.sys` and the
  `HKLM\SYSTEM\CurrentControlSet\Services\PawnIO[.sys]` service keys;
  `unknown` on unexpected registry errors, `not_applicable` off Windows.
- **First-run onboarding and window behavior**: when `ui-state.json` is absent
  or not completed, startup shows and focuses the control window after the
  tray is created; once completed, startup keeps the existing hidden-to-tray
  behavior. Closing the window during onboarding still hides to the tray and
  reopening shows onboarding again until it is completed. On Windows onboarding
  has four steps (Welcome → Setup → Quick tour → Ready) and Linux/macOS has
  three (Setup skipped, no helper/PawnIO copy). The shared Welcome splash
  shows the red/white AOOSTAR LCD logo (`ui/src/assets/aoostar-logo.png`,
  86px; header uses the same bundled logo at 40px) and animates ~1.4 s (logo
  pop, subtle red-tinted ripple rings/loading dots) and respects
  `prefers-reduced-motion` (static, advances promptly); click or any key skips
  it. Setup shows the two ready features (`asterctl`, `aster-sysinfo`), the
  helper service chip derived from `SetupStatusDto`, a one-time UAC
  **Install helper service** button (busy state, double-click guard, localized
  UAC-cancel/error message, retry, **Skip for now**), and PawnIO
  Detected/Not detected/Unknown callout (**Download PawnIO** via
  `open_link("pawnio")`). When `installable` is false the install button is
  disabled with `install.ps1` guidance while Skip stays available. Ready shows
  honest live rows (LCD/sensors Active; helper Connected only when running with
  `sensors_healthy`, otherwise Not installed/basic mode note; PawnIO subtle
  status); **Open AOOSTAR LCD** persists `complete_onboarding` and opens Home.
  Top-right **Skip setup** (Setup) / **Skip onboarding** (Tour) completes
  onboarding immediately; footer **Skip tour** advances to Ready. **About →
  Replay welcome & tour** reopens the flow in memory (completing again
  persists). Setup status is polled every ~3 s while onboarding or Logs is
  visible (paused when hidden).
- **Logs Diagnostics helper card (Windows)**: shows the localized helper state
  chip, helper version, HwBridge/sensor status, PawnIO status and
  **Install helper service** (when not running and `installable`) or
  **Re-check**, with inline localized errors and `install.ps1` guidance when
  the helper binary is missing. Linux/macOS shows a neutral note that no helper
  service is needed. After onboarding, Home shows a compact amber **Set up**
  banner whenever the helper is not available on Windows; it hides once the
  helper is running. All onboarding/Logs/About/Home layouts fit the fixed
  920×660 window without page scroll in English/Vietnamese and dark/light.

## Installing with aster-setup.exe (primary)

1. Download `aoostar-rs-<ref>-windows-x64-setup.exe` (and `.sha256`) from the
   release. It is a single self-contained native Win32 GUI installer with the
   payload zip embedded. **It is unsigned for now**: Windows SmartScreen may
   warn about an unknown publisher ("Windows protected your PC"); verify the
   SHA-256 against the release asset and choose **More info → Run anyway** only
   if you trust it. Code signing remains deferred C.
2. Double-click it; the `requireAdministrator` manifest triggers one UAC
   prompt. The wizard (`~620×424` DIP, PerMonitorV2, no console window) shows:
   - **Install folder** text box + **Browse...** folder picker (default
     `C:\Program Files\AOOSTAR LCD`; user-writable folders such as Downloads/
     Desktop/AppData and protected Windows folders are rejected with a clear
     error);
   - **Install helper service** (default checked; enables HwBridge hardware
     sensors and sleep/UART recovery; when unchecked any old service is
     stopped/removed and basic mode is reported);
   - **Create a desktop shortcut** (default off; Start Menu shortcut is always
     created under `%ProgramData%\Microsoft\Windows\Start Menu\Programs`);
   - **Launch AOOSTAR LCD when finished** (default on; uses the absolute
     `explorer.exe` handoff so the app runs as the logged-in user, never
     elevated).
   **Install** starts a background worker (Cancel/close disabled while busy)
   with a progress view; success shows a Finish view (installed path, helper/
   basic-mode note, **Launch AOOSTAR LCD**, **Close**); failures show an error
   view with the log path. Logs go to
   `%LOCALAPPDATA%\aoostar-rs\logs\setup.log` (fallback
   `%TEMP%\aoostar-setup.log` when LocalAppData is unavailable/unsafe).
3. Before any stop/migrate/delete/copy the engine requires elevation,
   normalizes the destination (`GetFullPathNameW`), runs the pure rules
   (absolute path, not drive root, not a protected Windows/Program Files (x86)/
   ProgramData folder, not inside the installer/source folder, not under
   user-writable roots), calls `aster-helper` guard
   `check_destination_path` (trusted ancestors owner/DACL/no reparse points,
   existing destination full mask), recognizes the destination (missing/empty,
   valid `.aoastar-lcd-manifest.json` with product `aoostar-lcd`, or legacy A1
   footprint), rejects reparse points inside an existing tree, validates the
   embedded payload zip before extraction (path-safe relative entries, no
   `..`/drive/absolute/symlinked/special entries, bounds on entry count/size,
   forbidden `launcher.toml`/`logs`/manifest/`aster-setup.exe`, required files
   present), and refuses while `aster-launcher.exe` is running. Then it stops
   `aoostar-helper` (if present), migrates old `<dest>\launcher.toml` and
   `<dest>\logs\` to `%LOCALAPPDATA%\aoostar-rs` when the user target is
   absent, deletes only old manifest entries or conservative legacy known files
   (never recursively deleting the root; unknown files are preserved and
   reported), removes the root only if it became empty, extracts the payload to
   a fresh admin-only staging folder under ProgramData (restrictive SDDL ACL
   via `create_protected_directory`, cleaned up on exit/error), creates the
   destination with the restrictive ACL at creation time (or locks an existing
   trusted root with `icacls` `/inheritance:r` + grants + owner), copies files
   without nesting and creates `cfg\sensors` (never copying `launcher.toml` or
   logs), writes `.aoastar-lcd-manifest.json` in the same schema as
   `install.ps1` (sorted entries for every copied file/dir + `cfg/sensors` +
   manifest itself), calls `aster_helper::guard::ensure_program_data_logs()`
   (unsafe existing ProgramData entries quarantined; creation-time ACL), sets
   owner Administrators and verifies the strict 3-ACE restrictive ACL
   (SYSTEM/Administrators Full, Users read+execute) on the root and every
   manifest entry plus `check_destination_path`, then installs/updates and
   verifies the helper service (`<dest>\bin\aster-helper.exe --install-service`,
   must be Running) when checked, creates/removes shortcuts via raw COM
   `IShellLinkW`/`IPersistFile`, and writes
   `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\AOOSTAR LCD`
   (`DisplayName`, `DisplayVersion` 0.7.1, `Publisher`, `InstallLocation`,
   `DisplayIcon`, `UninstallString` `"<dest>\uninstall.exe"`, `NoModify`,
   `NoRepair`, `EstimatedSize`).
4. Uninstall through **Settings → Apps → Installed apps → AOOSTAR LCD →
   Uninstall**, which runs `<dest>\uninstall.exe` (same crate/lib, native
   Win32 GUI, `requireAdministrator`, embedded icon/version, no console). It
   shows a small confirmation window (explicitly noting user state/ProgramData
   logs are kept), then a progress view. It performs the same destination
   recognition/preflight first, refuses while `aster-launcher.exe` runs, removes
   the helper service (installed helper `--uninstall-service`, direct SCM
   stop/delete fallback), deletes only manifest/legacy app files (the running
   `uninstall.exe` is skipped and scheduled for deletion on next restart via
   `MoveFileExW(..., MOVEFILE_DELAY_UNTIL_REBOOT)` together with the folder if
   otherwise empty), removes the Start Menu/Public Desktop shortcuts and the
   Apps & Features registry entry, preserves unknown files, and leaves
   `%LOCALAPPDATA%\aoostar-rs` and `%ProgramData%\aoostar-rs\logs` intact.
   Logs go to `%LOCALAPPDATA%\aoostar-rs\logs\uninstall.log` (fallback
   `%TEMP%\aoostar-uninstall.log`); errors show the log path. Both binaries
   share the `install.ps1` manifest schema, so you can mix setup exe/
   `install.ps1` for upgrades and uninstall either way.

## Fallback: installing with install.ps1

The portable zip + elevated `install.ps1` remain available as the advanced/
fallback path (and for scripted installs):

1. Extract the release zip (`aster-launcher.exe`, `install.ps1`,
   `uninstall.exe`, `launcher.default.toml`, `bin\` incl. `aster-helper.exe`,
   `hwbridge\`, `cfg\`, `fonts\`).
2. Open an elevated PowerShell (Run as administrator) in the extracted folder
   and run:

   ```powershell
   .\install.ps1
   ```

   Options: `-Source <folder>` (default: the script's folder),
   `-Destination <folder>` (default: `C:\Program Files\AOOSTAR LCD`),
   `-NoLaunch` (do not start the app), `-NoService` (skip installing/updating
   the helper service; existing service is stopped, app runs basic mode) and
   `-Uninstall` (stop/delete `aoostar-helper`, remove only manifest/legacy app
   files, keep `%LOCALAPPDATA%\aoostar-rs` and `%ProgramData%\aoostar-rs\logs`).

   Order of operations: require elevation/resolve paths → validate destination
   with `aster-helper.exe --check-destination` (trusted ancestor chain, no
   reparse points; installed copy preferred, else extracted `bin\aster-helper.exe`)
   → recognize destination (missing/empty; or non-empty with our manifest
   `.aoostar-lcd-manifest.json`; or legacy A1 footprint `aster-launcher.exe` +
   `bin\asterctl.exe` + `bin\aster-sysinfo.exe` + `cfg\Monitor3.json` +
   `fonts\DejaVuSans.ttf`) **before** stopping any service, checking the app,
   migrating or deleting → validate source tree/no reparse → refuse while
   `aster-launcher.exe` runs → stop existing `aoostar-helper` → migrate old A1
   `launcher.toml`/logs to LocalAppData → remove only manifest-listed/known
   legacy files (never `Remove-Item -Recurse` on the destination; unknown files
   are left and reported; new files are copied without nesting) → write the
   manifest `.aoostar-lcd-manifest.json` (product `aoostar-lcd`, version,
   entries for every placed file/dir + manifest) and empty `cfg\sensors` →
   create a fresh destination with the restrictive ACL **at creation time**
   (SYSTEM + Administrators Full, Users Read+Execute, owner Administrators,
   protected inheritance) or, if trusted root with unknown files remains, lock
   the root and inherit the ACL; set owner Administrators and verify owner +
   3-rule ACL on root and every manifest entry → ensure/lock ProgramData logs
   (quarantine unsafe existing entries, creation-time ACL; helper
   `--install-service` also runs the same safe preparation itself) → unless
   `-NoService` run `bin\aster-helper.exe --install-service` and verify running
   → launch via `explorer.exe "<path>"` (normal-user handoff, **no extra UAC**)
   unless `-NoLaunch`/already running. `-Uninstall` performs the same path/
   recognition preflight first, then stops/removes the service, deletes only
   manifest entries (or known legacy app files including known legacy logs
   after migration), leaves unknown files and reports them, removes the root
   only when empty, and leaves ProgramData logs intact. Unrecognized non-empty
   destinations fail with `Refusing to modify/delete <path>: not an AOOSTAR LCD
   installation folder ...` before anything is touched.
3. A tray icon appears once running. **Left-click the tray icon** to
   open/focus the control window; the **right-click tray menu contains only
   Quit**. Closing the window hides it to the tray while the supervisor and
   children keep running. A second launch focuses the existing window via the
   Tauri single-instance plugin instead of starting another supervisor.
4. Uninstall with `install.ps1 -Uninstall` (elevated) or the installed
   `uninstall.exe`; user state in `%LOCALAPPDATA%\aoostar-rs` and ProgramData
   logs are preserved unless deleted manually.

## Control window, state and logs

On first run the fixed 920×660 control window opens with onboarding
([screenshots](../../README.md#screenshots)): Welcome → Setup → Quick tour →
Ready on Windows (Welcome → Quick tour → Ready on Linux). Setup explains the
ready LCD/sensor features, shows helper service status with a one-time UAC
**Install helper service** button (or **Skip for now** / **Skip setup**) and
PawnIO detection with a **Download PawnIO** link; Ready summarizes live status
honestly (no fake Connected) and **Open AOOSTAR LCD** enters the main UI at
Home. After onboarding the main UI has three tabs: **Home** (theme cards with
preview thumbnails — Default, Cyberpunk, Interstellar, Cartoon; selecting is
preview only until **Save** — refresh interval 2/5/10/30 s, display mode,
Save/Discard, and on Windows a compact **Set up** helper banner while the
service is unavailable), **Logs** (supervised child status for `aster-sysinfo`
/ `asterctl`, **Open logs folder**, **Diagnostics → Helper service** card with
status/version/HwBridge/sensors/PawnIO and Install/Re-check on Windows or a
neutral no-helper note on Linux, and the last 200 lines of `launcher.log` with
auto-refresh while visible), and **About** (authors, license/source links,
**Replay welcome & tour**, and a confirmed **Quit application** button).
**Save** applies only changed settings: it writes them back to
`%LOCALAPPDATA%\aoostar-rs\launcher.toml` (comment-preserving) and restarts
only the affected child (`aster-sysinfo` for refresh time, `asterctl` for
theme); on Windows a refresh change also asks the helper service to update
HwBridge (`EnsureSensors`). Errors are shown in the UI and state is refreshed
from the backend. **Discard changes** resets the draft to the applied values.

Tray **Quit** and the window Quit button both run the shared shutdown: blank
the LCD, wait for `asterctl` to apply it, stop children, ask the helper to
stop HwBridge (best effort, bounded timeout), and exit. If the tray icon cannot
be created (for example a broken session), the window is shown as a fallback
instead of leaving an invisible process.

Edit `%LOCALAPPDATA%\aoostar-rs\launcher.toml` to change the monitor config
file name or the sensor refresh interval, then restart `aster-launcher.exe` to
apply hand edits. `refresh_time` sets the refresh interval in seconds for both
`aster-sysinfo` and `hwbridge`; allowed values are 2, 5, 10, or 30 (default 5).
The legacy per-process keys `sysinfo_refresh` / `hwbridge_refresh` still work
when `refresh_time` is not set. Choices changed in the control window are
persisted automatically.

### LCD display control (on / off / follow screen state)

The control window's **Display** setting (and `display_mode` in `launcher.toml`)
has three mutually exclusive modes:

- **On** — the LCD stays on (default).
- **Off** — the LCD turns off; `asterctl` keeps the serial port open and simply
  stops drawing, so picking **On** again wakes it instantly with no restart.
- **Follow screen state** — the LCD mirrors the Windows display power state: it
  turns off when the monitor turns off (power button, idle timeout, screensaver,
  lid close) and back on when the monitor turns on. The display state is
  detected via the `GUID_CONSOLE_DISPLAY_STATE` power-setting notification,
  which also covers idle-blank transitions that never enter system sleep.

The choice is persisted as `display_mode = "on" | "off" | "follow"` in
`%LOCALAPPDATA%\aoostar-rs\launcher.toml` (survives restarts; the key is
optional — when absent the LCD stays on). Internally the launcher writes the
mode to `%LOCALAPPDATA%\aoostar-rs\runtime\display.state`, which
`asterctl --display-state` polls on every refresh.

**The LCD always turns off when the launcher stops.** The launcher's background
state thread touches `display.state` roughly every 2 seconds as a heartbeat
(only its timestamp; the `on`/`off` content is rewritten, atomically, only when
the state changes); if `asterctl` sees the file go stale (~10s) — the launcher
was closed, killed in Task Manager, or crashed — it switches the display off
and exits to free the serial port. Quitting from the tray or window blanks the
display the same way before the child processes are stopped. If the launcher
crashes or is killed, `aster-sysinfo` stops with it immediately (kill-on-close
Job Object in the launcher), so a relaunch never ends up with two sensor
processes; `asterctl` is left out on purpose so it can blank the LCD first,
then exits on its own. `HwBridge.exe` is a child of `aoostar-helper` and stops
when the service is stopped or the helper is removed.

Launcher/child logs are in `%LOCALAPPDATA%\aoostar-rs\logs\`:
`launcher.log`, `aster-sysinfo.log`, `asterctl.log`. `aster-sysinfo` and
`asterctl` logs are truncated at every launcher start, so a child log covers
just the current run. A log that grows past 5 MB is moved to `<name>.log.1`
(replacing the previous `.1`) — `launcher.log` at launcher start, a child's log
whenever that child is (re)started. If a process crashes while the launcher is
running, it is automatically restarted and a marker line is appended to its
log. The helper service and HwBridge log to
`%ProgramData%\aoostar-rs\logs\aster-helper.log` and `hwbridge.log`
(ProgramData directories created/locked by `install.ps1` with owner
Administrators, SYSTEM + Administrators Full control, Users Read+Execute; no
user write/delete/ACL rights; the helper verifies the path/ACL/reparse/hardlink
state before writing and fails closed to debugger output if unsafe; helper
status/errors are also returned by `get_setup_status`).

Only one launcher can run at a time per user session: the Tauri single-instance
plugin (named mutex + activation window) forwards a second launch to the
running instance, which shows/focuses the control window and exits the
duplicate before starting any children. The old `dist\.launcher.lock` file is
no longer used.

## Sleep / resume behavior

When Windows goes to sleep, `aster-launcher` detects the power event and
blanks the LCD first (`asterctl` sends CloseTFT 0x0A), waits ~2s for it to
apply, then suspends the supervised child processes (`aster-sysinfo`,
`asterctl`; the watchers do not restart them while the machine is asleep). On
wake it waits ~4s for the USB stack, asks the helper service to re-enumerate the
AOOSTAR USB UART via the fixed `RestartUart` pipe action, and restarts the
children with fresh serial handles, so the AOOSTAR display re-initializes
automatically: `asterctl` re-sends the OpenTFT (0x0B) handshake, which is
exactly how the panel is (re)initialized on the wire. If the helper service is
not installed/available, the launcher logs a clear "UART restart skipped
(helper unavailable)" line and keeps the soft re-init path (fresh serial handle
+ OpenTFT); PnP recovery is simply unavailable in basic mode.

The USB re-enumeration is needed because on Modern Standby (S0) — the only
sleep state these AOOSTAR boards expose — the panel's MCU power-cycles on
wake (you see the AOOSTAR boot animation) while the host keeps a stale USB
link: the device is still enumerated and COM3 opens, but writes fail with
"The semaphore timeout period has expired". The helper uses a remove + rescan
ladder (or `CM_Reset_Device` when available) that tears the stale link down so
the panel enumerates fresh. It deliberately avoids the old Device Manager
"Disable → Enable" workaround (leaves a "restart required" pending state that
makes Windows demand a reboot after repeated cycles) and a plain re-enumerate
(looks successful but does not clear the stale link). Recovery does not stop at
wake: `asterctl` writes `%LOCALAPPDATA%\aoostar-rs\runtime\uart.stuck` on
every display-communication failure ("The semaphore timeout period has expired"
included), and a launcher daemon asks the helper to restart the UART each time
the marker appears (30s cooldown, doubling up to 10 minutes while consecutive
rescans do not bring the panel back, e.g. while it is unplugged; back to 30s
once the marker has stayed away for 3 minutes) and lets the watcher respawn
`asterctl` — so a panel that wedges again minutes after wake (deep sleep) still
recovers. Units whose panel recovers from the soft re-init alone (fresh handle
+ OpenTFT, no USB disturbance) can set `restart_uart_on_resume = false` in
`launcher.toml`.

Recommended power settings (reduces the chance of a wedged USB port):
- untick "Allow the computer to turn off this device to save power" for the
  AOOSTAR USB device / hub in Device Manager,
- disable USB selective suspend for the current power plan
  (`powercfg /setacvalueindex scheme_current 2a737441-1930-4402-8d77-b2bebba308a3 48e6b7a6-50f5-4782-a5d4-53bb8f07e226 0`
  then `powercfg /setactive scheme_current`).

## Troubleshooting the helper service

- `Get-Service aoostar-helper` — should be `Running`; `Get-Process aster-launcher`
  should run as the normal user (not elevated).
- Service/help logs: `%ProgramData%\aoostar-rs\logs\aster-helper.log` and
  `hwbridge.log`; launcher logs:
  `%LOCALAPPDATA%\aoostar-rs\logs\launcher.log`.
- Repair/reinstall the service from onboarding Setup (first run), Logs →
  Diagnostics → **Install helper service** (one UAC prompt; busy/cancel/error
  handled inline), or with an elevated PowerShell:
  `& 'C:\Program Files\AOOSTAR LCD\bin\aster-helper.exe' --install-service`
  or re-run `install.ps1`. Remove it with
  `& 'C:\Program Files\AOOSTAR LCD\bin\aster-helper.exe' --uninstall-service`
  or `install.ps1 -Uninstall`.
- No HwBridge sensors? Check that PawnIO is installed (Setup and Logs report
  `pawnio_state: "detected" | "not_detected" | "unknown"` and link to
  <https://pawnio.eu/> via **Download PawnIO**), the service is running, and
  `hwbridge.log` shows sensor errors. Basic LCD/`aster-sysinfo` mode works even
  without the helper service; Home may show the **Set up** banner until the
  helper is running. Use **Re-check** in Logs → Diagnostics after installing
  PawnIO or repairing the service. Onboarding can be reopened from About →
  **Replay welcome & tour**.
- `helper_state: "outdated"` means the service is reachable but speaks a
  different protocol version; update with `aster-setup.exe` (or fallback
  `install.ps1`).
- If the launcher's `get_setup_status` says `installable: false`, either
  `bin\aster-helper.exe` is missing or the install folder is not protected
  from non-administrators (for example a portable extract in Downloads/Desktop,
  which reports the untrusted-folder reason and refuses UAC/Elevation before
  `ShellExecuteExW`). Reinstall with `aster-setup.exe` (or fallback
  `install.ps1`) into Program Files; check any path with
  `& 'C:\Program Files\AOOSTAR LCD\bin\aster-helper.exe' --check-destination <path>`.
- If the setup/uninstall wizard fails, read the path shown in its error view
  (`%LOCALAPPDATA%\aoostar-rs\logs\setup.log` or `uninstall.log`; fallback
  `%TEMP%\aoostar-setup.log` / `aoostar-uninstall.log`). Setup refuses
  user-writable folders (Downloads/Desktop/AppData), protected system folders,
  reparse points, and unrecognized non-empty destinations before changing
  anything. On first launch of an unsigned setup exe, SmartScreen may show
  "Unknown publisher"; verify SHA-256 and use **More info → Run anyway** if
  trusted.
- If ProgramData logs are unavailable, check whether the setup exe/`install.ps1`
  quarantined
  an unsafe existing `%ProgramData%\aoostar-rs` (renamed to
  `aoostar-rs.insecure-...` or `aoostar-rs.logs.insecure-...`) and created
  fresh dirs; the helper also fails closed to debugger output (and refuses
  HwBridge without a verified log handle) if the log directory/files are
  reparse points, hardlinked, or writable by non-admins.
- Upgrades/uninstall remove only `.aoostar-lcd-manifest.json` entries (or known
  legacy A1 files); unknown files in a recognized install folder are left in
  place and reported.

## Manual QA checklist (real Windows)

Not run in WSL: verify on a real Windows 10/11 x64 machine:

- [ ] Root/ancestor guard on real Windows: run
      `bin\aster-helper.exe --check-destination` on default
      `C:\Program Files\AOOSTAR LCD` (missing path: ancestors accepted,
      inherit-only ACEs skipped, drive-root DELETE ignored), `C:\ProgramData\
      aoostar-rs` ancestors accepted, a user-writable/Downloads/AppData path
      rejected, relative/`C:foo` path rejected, existing user-writable folder
      rejected, reparse/junction path rejected; no writes/logs/service changes
      and no elevation required. Unit tests cover root derivation
      (`bin\bin` bug fixed in guard+serve_loop+install), inherit-only skipping,
      narrow ancestor mask, drive-root DELETE exception/default chain logic.
- [ ] `install.ps1` elevated: validates dist, calls `--check-destination`
      before any stop/migration/delete, recognizes empty/manifest/legacy
      destination, refuses an unrecognized non-empty destination WITHOUT
      stopping service/deleting (e.g. `-Destination D:\Programs`), writes
      `.aoostar-lcd-manifest.json` with every placed entry, creates fresh
      destination/ProgramData dirs with creation-time restrictive ACL
      (owner Administrators, SYSTEM+Admins Full, Users RX; verify `--check-
      destination` + ACL), migrates old A1 config/logs, copies without nesting,
      stops service, installs/starts service, launches via explorer;
      `-NoService`, `-NoLaunch`, `-Uninstall` behave as documented; non-elevated
      run shows clear admin error; running launcher refuses update.
- [ ] Manifest/upgrade/uninstall safety: upgrade deletes only old manifest
      entries (new files copied, old removed files deleted) and keeps unknown
      files; `-Uninstall` removes only manifest entries/known legacy files,
      leaves unknown files and reports `uninstall left unrecognized files ...`,
      removes destination root only if empty, keeps `%LOCALAPPDATA%\aoostar-rs`
      and ProgramData logs; legacy A1 upgrade without manifest migrates config/
      logs, removes known legacy app files, keeps unknown files; JSON/path
      traversal entries rejected; juncture/reparse entries skipped, never
      followed.
- [ ] ProgramData logs safety: fresh install (and **manual copy** of the zip +
      in-app **Install helper service**, without `install.ps1`) creates
      `%ProgramData%\aoostar-rs` + `logs` via `--install-service`/
      `ensure_program_data_logs()` with creation-time SDDL ACL (owner
      Administrators; SYSTEM/Admins Full; Users Read+Execute; protected DACL;
      no inherit-only); `EnsureSensors`/HwBridge spawn succeeds right after
      manual-copy service install; service startup recreates missing dirs as
      LocalSystem; existing safe dirs kept; unsafe existing
      owner/DACL/writable/reparse/junction/dir-as-file or unsafe entries inside
      `logs` are quarantined by rename to `aoostar-rs.insecure-...` /
      `aoostar-rs.logs.insecure-...` without in-place icacls/reset/recursive
      delete or following links (quarantine failure fails closed with clear
      error; `--install-service` non-zero stderr; service startup debugger
      output + failed start); `FOLDERID_ProgramData` Known Folder is used (not
      an env var); helper verifies ProgramData/ancestors/log dirs/files before
      first write/reopen/rotation, rejects reparse/hardlinks/unsafe owner/DACL,
      opens log files safely (`CREATE_NEW`/`OPEN_REPARSE_POINT` + handle
      checks), fails closed to debugger (no file write) and refuses HwBridge
      without verified log handle; `install.ps1` path remains compatible/
      idempotent with helper preparation; `-Uninstall` leaves ProgramData logs.
- [ ] Launcher installable/UAC guard on real Windows: portable extract in
      Downloads/Desktop reports `installable:false` with untrusted-folder
      reason and onboarding/Logs show untrusted guidance (en/vi, no scroll);
      `install_helper_service` refuses BEFORE UAC with clear error for
      untrusted folder/missing helper; installed Program Files reports
      `installable:true`; UAC cancel/success flows still work.
- [ ] Service: `Get-Service aoostar-helper` is Running after install;
      `bin\aster-helper.exe --install-service` is idempotent (update/restart);
      `--uninstall-service` stops/deletes idempotently; service recovery
      actions restart on failure.
- [ ] Helper startup guard: `--install-service`/service startup pass in
      Program Files (with fixed root, including HwBridge.exe.config +
      LibreHardwareMonitorLib.dll); refuse when helper's folder/binary/ACL/
      owner/reparse/ancestor conditions are unsafe (test in a user-writable
      temp folder with a debug copy; check error/`aster-helper.log`).
- [ ] Launcher starts via `install.ps1` explorer handoff / directly from
      Program Files as a normal user with **no UAC prompt** and no elevation
      (`whoami /groups` not High Mandatory Level); UI tabs, tray, close-to-tray,
      second launch, Save/Discard, Quit work.
- [ ] State: fresh run seeds `%LOCALAPPDATA%\aoostar-rs\launcher.toml` from
      `launcher.default.toml`; updating an old A1 install migrates old
      `launcher.toml` (comments preserved) and logs; `logs\` and `runtime\`
      (`display.state`, `uart.stuck`, `sensors\`) live in LocalAppData;
      nothing writable is needed in Program Files.
- [ ] Helper service reachable from the launcher: startup logs `Ping ok` +
      `EnsureSensors(fs)`; HwBridge runs as LocalSystem child from the fixed
      `hwbridge` path with sanitized env/logs; PawnIO sensors appear in the
      LCD/`asterctl`; Save refresh calls `EnsureSensors`; Quit/exit calls
      `StopSensors` (helper status shows HwBridge stopped) with bound timeout.
- [ ] Shared memory: `Global\AOOSTAR_HW_STATS_SC` exists with SYSTEM/Admins
      full + Interactive Users read-only DACL; `asterctl` reads HwBridge slot
      0 + per-session sysinfo slot 1; no user can write the global region; no
      helper installed -> basic mode works without errors.
- [ ] Helper absent/stopped/outdated/basic mode: launcher runs normally,
      logs clear diagnostics, `get_setup_status` reports `not_installed`/
      `stopped`/`outdated`/`unavailable` appropriately; `install_helper_service`
      triggers UAC, cancel shows friendly error, success returns running
      status; `installable:false` when helper exe missing.
- [ ] Pipe security: `\\.\pipe\aoostar-helper` rejects non-launcher
      executables, session-0 clients, oversized/malformed/repeated requests;
      only fixed actions accepted; `GetStatus`/`EnsureSensors`/`StopSensors`/
      `RestartUart` work from the installed launcher only.
- [ ] Sleep/resume: LCD blanks then helper `RestartUart` re-enumerates the
      UART and children respawn with fresh handles; with helper unavailable,
      UART PnP is skipped with clear log and soft re-init still runs; `uart.stuck`
      escalation goes through helper (30s→10min backoff).
- [ ] Logs tab shows only `aster-sysinfo` + `asterctl` as supervised children
      (no fake hwbridge child); HwBridge/helper state comes from
      `get_setup_status`; helper/HwBridge logs in ProgramData; About links
      still open default browser via absolute `explorer.exe`.
- [ ] First-run onboarding: with no `%LOCALAPPDATA%\aoostar-rs\ui-state.json`
      the window is shown and focused after tray creation (not hidden);
      closing it hides to tray and reopening shows onboarding again until
      completed; completing/skip persists
      `{"onboarding_version":1,"onboarding_completed":true}` and subsequent
      launches start hidden in the tray. Corrupt/missing UI state behaves as
      not completed and logs the parse/read error.
- [ ] Onboarding steps on Windows: Welcome splash (~1.4 s logo/ripple/dots;
      click/any key skips; reduced motion shows static content and advances
      promptly; timers cleaned up); step counter `Step n of 4` with Welcome/
      Setup/Quick tour/Ready names; Back/Next navigation; top-right Skip setup
      / Skip onboarding completes to Home; footer Skip for now / Skip tour
      behavior; no page scroll in en/vi, dark/light.
- [ ] Setup card: Ready rows for `asterctl`/`aster-sysinfo`; helper chip
      reflects `not_installed`/`stopped`/`outdated`/`unavailable`/`error`/
      `running`; **Install helper service** triggers exactly one UAC prompt,
      shows busy state and disables double-clicks; UAC cancel shows a friendly
      localized error and keeps Not installed with retry/Skip; success
      refreshes to Installed · Running and changes the primary button to
      Continue; `installable:false` disables Install with real guidance while
      Skip stays available.
- [ ] PawnIO states on Windows: `not_detected` shows amber callout + **Download
      PawnIO** opening `https://pawnio.eu/`; `detected` shows subtle success;
      `unknown` shows neutral note/link; never blocks completion. PawnIO
      installed/not installed is detected in Setup and Logs; Ready shows a
      subtle PawnIO note.
- [ ] Ready summary honesty: active LCD/sensor rows; helper row Connected only
      when running + `sensors_healthy`; skipped/not-installed shows basic-mode
      status/note (never fake Connected); Linux/macOS hides helper row,
      PawnIO, and Setup step (Step n of 3) with accurate no-helper copy.
- [ ] Post-onboarding Home: compact amber helper banner appears only on
      Windows when onboarding is complete and helper is unavailable (missing/
      stopped/outdated/unreachable), **Set up** jumps to Logs → Diagnostics, and
      it disappears once the helper is running; no page scroll in en/vi.
- [ ] Logs → Diagnostics helper card on Windows: localized chip, version,
      HwBridge/sensors state, PawnIO meta with download link when relevant,
      Install helper service when applicable (UAC cancel/error inline,
      success toast/state update), Re-check, missing-binary guidance, periodic
      refresh (~3 s while visible, paused when hidden); Linux shows the neutral
      no-helper note. Existing child tiles/log viewer/auto-refresh still work.
- [ ] About → Replay welcome & tour reopens Welcome (in-memory), Back/Next/Skip
      work, Open returns to Home and persists again; existing links/quit dialog
      still work.

## Manual QA checklist for aster-setup.exe / uninstall.exe (P13, real Windows)

Not run in WSL (no elevated Windows session); verify on a real Windows 10/11
x64 test machine/VM. Do not run elevated install tests against the owner's
real system:

- [ ] SmartScreen/unsigned expectation: downloaded `aoostar-rs-<ref>-windows-x64-setup.exe`
      shows the documented "Unknown publisher" SmartScreen prompt; SHA-256
      matches the `.sha256` asset; no code-signing changes in P13.
- [ ] UAC + manifest: double-clicking the setup exe prompts UAC once
      (`requireAdministrator`), has no console window, shows the AOOSTAR icon
      in title/taskbar, and runs at 100%/150%/200% DPI (PerMonitorV2) without
      clipped controls; title/version `0.7.1`; Common-Controls v6 progress bar
      renders.
- [ ] Install view: default destination `C:\Program Files\AOOSTAR LCD`;
      Browse folder picker works; helper service checkbox default ON; desktop
      shortcut default OFF; launch checkbox default ON; empty/relative/drive
      root/`C:\Windows`/`C:\Program Files`/`C:\ProgramData`/Downloads/Desktop/
      AppData/custom user-owned destination (missing or existing) and a path
      inside the installer folder are rejected with clear errors before
      service stop/delete/copy; unrecognized non-empty trusted folder
      (`D:\Programs` with unrelated files) is refused; `aster-launcher.exe`
      running blocks install with a clear prompt; Cancel/close work only
      before/after installing (ignored while busy).
- [ ] Install flow (fresh Program Files destination): progress view updates
      step text/progress; staging folder under `%ProgramData%\aoostar-setup-*`
      is created with restrictive ACL and removed on success/error; files are
      copied without nesting (`bin\aster-helper.exe`, `uninstall.exe`,
      `hwbridge\lib\...`, `cfg\sensors\`); no `launcher.toml`/`logs` in the
      destination; `.aoastar-lcd-manifest.json` lists every copied file/dir +
      `cfg\sensors` + manifest itself; owner Administrators, protected DACL
      with SYSTEM/Administrators Full + Users Read+Execute on root and every
      entry (check `icacls`/Explorer as non-admin cannot write); manifest
      JSON schema product `aoostar-lcd`, `manifest_version: 1` matches
      `install.ps1`; ProgramData logs created/verified; Finish view shows path
      and helper note; helper service Running; launch via `explorer.exe`
      starts `aster-launcher.exe` as normal user with no extra UAC (verify
      `whoami /groups` not High); Start Menu shortcut
      `%ProgramData%\Microsoft\Windows\Start Menu\Programs\AOOSTAR LCD.lnk`
      works; desktop shortcut absent; Apps & Features shows AOOSTAR LCD 0.7.1
      / publisher / icon / `UninstallString "<dest>\uninstall.exe"` /
      NoModify/NoRepair/EstimatedSize.
- [ ] Install options: desktop shortcut checked creates Public Desktop
      `AOOSTAR LCD.lnk` and unchecking on a later update removes it; helper
      service unchecked removes any existing service, shows the basic-mode
      note, and the app still runs basic mode without HwBridge/UART recovery;
      launch unchecked does not start the app; error path (e.g. inject a
      failure) shows the error view + `%LOCALAPPDATA%\aoostar-rs\logs\setup.log`
      (or `%TEMP%\aoostar-setup.log` fallback) and cleans staging.
- [ ] Upgrade/update and compatibility: upgrade over a `setup.exe` install
      keeps unknown files and user `%LOCALAPPDATA%\aoostar-rs` state, stops
      helper before replacing binaries, updates manifest; old A1 footprint
      (no manifest) is recognized, migrates `<dest>\launcher.toml` + `logs\` to
      LocalAppData when absent, removes conservative known legacy files and
      preserves unknown root files; `install.ps1 -Destination <same>` upgrade
      over a setup.exe install and `setup.exe` upgrade over an `install.ps1`
      install both work via the shared manifest; manifest/payload path
      traversal/symlink/prohibited-mutable rejection has unit coverage and can
      be spot-checked by tampering a test payload zip/dist fallback.
- [ ] Uninstaller: Settings → Apps → Uninstall launches `<dest>\uninstall.exe`
      elevated (UAC manifest), no console, small confirm UI explains user
      state/ProgramData logs kept; Cancel does nothing; Remove shows progress
      then result; refuses while `aster-launcher.exe` runs; stops/removes
      service, removes Start Menu + desktop shortcuts and registry entry,
      deletes only manifest/legacy files, preserves unknown files and reports
      leftovers, keeps `%LOCALAPPDATA%\aoostar-rs` and
      `%ProgramData%\aoostar-rs\logs`; running uninstall.exe is scheduled for
      deletion at next restart (`MoveFileEx` delay) and the folder is removed
      at reboot if otherwise empty; uninstall log at
      `%LOCALAPPDATA%\aoostar-rs\logs\uninstall.log` (or `%TEMP%` fallback);
      error view shows log path; reinstall after uninstall works.
- [ ] Portable fallback still works: portable zip contains `uninstall.exe`,
      `install.ps1`, `bin\aster-helper.exe`, etc.; elevated `install.ps1`
      creates manifest/ACL/ProgramData/service as before; `install.ps1
      -Uninstall` removes a setup.exe install and setup/uninstaller remove an
      `install.ps1` install; `uninstall.exe` from the zip alone without an
      install does not touch unrelated files (missing/empty destination only
      cleans app shortcuts/registry/service as documented).
- [ ] Setup/uninstall logs: `setup.log` / `uninstall.log` are concise,
      appended with timestamps, capped/rotated at 512 KiB, never written
      through reparse points, and fallback to `%TEMP%` when LocalAppData is
      unavailable/unsafe.
- [ ] P15 helper pipe hotfix (reinstall/update the helper first so the old
      single-instance service binary is replaced): launcher startup log shows
      `Ping ok` immediately followed by `EnsureSensors(...) ok` with no
      `pipe not found` failure; `hwbridge\HwBridge.exe` appears as a LocalSystem
      child in session 0 and hardware sensors eventually populate the LCD;
      `aster-helper.log` shows no repeated `pipe: read failed ... pipe has been
      ended (os error 109)` lines from normal client disconnects; killing the
      helper service briefly and letting it restart (or starting it later)
      recovers automatically via the ~2 s reconcile loop with at most one
      throttled `service unavailable` log line and a later reconciled
      `EnsureSensors` line, and no log flood while the helper is absent; quit
      still stops HwBridge via `StopSensors`.
- [ ] Unsigned boundary acknowledged: SmartScreen warning documented in
      README/docs; signed installer (C) and P11/P12 manual QA items remain
      outstanding as listed above.
