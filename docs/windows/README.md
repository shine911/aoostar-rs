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
`bin\aster-helper.exe`, `bin\aster-sysinfo.exe`, `bin\asterctl.exe`,
`hwbridge\`, `cfg\`, `fonts\`, and `launcher.default.toml`. The Tauri
frontend is embedded in `aster-launcher.exe`, so no web assets are copied. It
checks that `crates\aster-launcher\ui\dist\index.html` exists and reports if
the frontend was not built. `dist\` contains **no mutable**
`launcher.toml`/`logs\` (state now lives in `%LOCALAPPDATA%\aoostar-rs`), so
it can be zipped for release or installed with `install.ps1`; quit a running
`aster-launcher.exe` first.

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

- **UAC** is required only to run `install.ps1` (install/update/uninstall or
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
- **Helper startup guard**: the A1 install guard moved from the launcher to
  `crates/aster-helper/src/guard.rs`. Both `--install-service` and service
  startup verify the helper's own install directory before doing anything
  privileged: reject symlink/junction/reparse points (including ancestors),
  reject missing required dirs/files (`bin`, `hwbridge`, `hwbridge\lib`,
  `cfg`, `fonts`, `aster-launcher.exe`, `bin\aster-helper.exe`,
  `bin\aster-sysinfo.exe`, `bin\asterctl.exe`, `hwbridge\HwBridge.exe`),
  reject untrusted owners (only Administrators `S-1-5-32-544`, LocalSystem
  `S-1-5-18`, TrustedInstaller), reject NULL DACLs and any allow ACE granting
  write/delete/modify/ACL/owner/generic-rights to non-trusted SIDs (including
  per-file ACEs on `hwbridge\lib\*.dll` and configs; unknown allow ACE types
  fail closed). A refused `--install-service` prints an error and exits
  non-zero; a refused service start is logged to `aster-helper.log` and fails
  the service start.
- **Helper IPC (`\\.\pipe\aoostar-helper`)**: message-mode named pipe with
  SDDL `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)` (SYSTEM/Administrators
  full, Interactive Users read+write; no WRITE_DAC/WRITE_OWNER). Each client
  is validated: interactive session (session 0 rejected), canonical executable
  path must equal `<install>\aster-launcher.exe`; messages are bounded to 4096
  bytes, JSON-encoded, rate-limited (60 requests / 10 s) and only fixed
  actions are accepted: `ping`, `get_status`, `ensure_sensors {refresh_secs:
  2|5|10|30}`, `stop_sensors`, `restart_uart`. No path, URL, command line or
  other argument crosses the pipe. Protocol version is `1`.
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
  `EnsureSensors(refresh)`; **Save changes** on refresh calls `EnsureSensors`
  with the new interval; shutdown/Quit calls `StopSensors` (best effort, 1 s
  timeout) so quitting is never blocked by a dead service. If the helper is
  missing/stopped/outdated the launcher still runs in basic mode and logs
  clear diagnostics (no admin prompt, no auto-install).
- **Status/onboarding IPC commands** (available cross-platform; Linux returns
  `unsupported`/`not_applicable`): `get_setup_status` -> `SetupStatusDto`
  (`platform`, `helper_state`, `helper_available`, `helper_version`,
  `protocol_version`, `hwbridge_running`, `sensors_healthy`,
  `uart_recovery_available`, `pawnio_state`, `installable`, `service_name`,
  `reasons`); `install_helper_service` (Windows only) runs the fixed installed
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

## Installing with install.ps1

1. Extract the release zip (`aster-launcher.exe`, `install.ps1`,
   `launcher.default.toml`, `bin\` incl. `aster-helper.exe`, `hwbridge\`,
   `cfg\`, `fonts\`).
2. Open an elevated PowerShell (Run as administrator) in the extracted folder
   and run:

   ```powershell
   .\install.ps1
   ```

   Options: `-Source <folder>` (default: the script's folder),
   `-Destination <folder>` (default: `C:\Program Files\AOOSTAR LCD`),
   `-NoLaunch` (do not start the app), `-NoService` (skip installing/updating
   the helper service; existing service is stopped, app runs basic mode) and
   `-Uninstall` (stop/delete `aoostar-helper`, remove the install folder, keep
   `%LOCALAPPDATA%\aoostar-rs`).

   The installer requires an elevated Administrator PowerShell and refuses to
   run while `aster-launcher.exe` is running. It stops an existing
   `aoostar-helper`, validates the source tree, migrates old A1
   `launcher.toml`/logs from `<Destination>` to the invoking user's
   `%LOCALAPPDATA%\aoostar-rs` if needed, replaces the immutable Program Files
   tree (excluding any `launcher.toml`/`logs`), ensures `cfg\sensors`, and
   locks the destination using locale-independent well-known SIDs: SYSTEM
   (`S-1-5-18`) and Administrators (`S-1-5-32-544`) Full control, Users
   (`S-1-5-32-545`) Read + Execute; the destination ACL is protected and every
   existing child is reset to inherit it, Administrators is set as owner, and
   the installer verifies owner/rules on every item. Unless `-NoService` it
   runs `bin\aster-helper.exe --install-service` and verifies the service is
   running. Finally it starts the installed `aster-launcher.exe` through
   `explorer.exe "<path>"` (a normal-user shell handoff, **no extra UAC**) unless
   `-NoLaunch`/already running.
3. A tray icon appears once running. **Left-click the tray icon** to
   open/focus the control window; the **right-click tray menu contains only
   Quit**. Closing the window hides it to the tray while the supervisor and
   children keep running. A second launch focuses the existing window via the
   Tauri single-instance plugin instead of starting another supervisor.
4. Uninstall with `install.ps1 -Uninstall` (elevated); user state in
   `%LOCALAPPDATA%\aoostar-rs` is preserved unless deleted manually.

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
(ProgramData; readable by administrators, normally also by Users through
inherited ProgramData ACL; helper status/errors are also returned by
`get_setup_status`).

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
  different protocol version; update with `install.ps1`.
- If the launcher's `get_setup_status` says `installable: false`, the installed
  folder is missing `bin\aster-helper.exe`; reinstall with `install.ps1`.

## Manual QA checklist (real Windows)

Not run in WSL: verify on a real Windows 10/11 x64 machine:

- [ ] `install.ps1` elevated: validates dist, stops existing service, copies
      `bin\aster-helper.exe`, `launcher.default.toml`, etc. (no
      `launcher.toml`/`logs` left in Program Files), locks ACL/owner and
      verifies; `-NoService`, `-NoLaunch`, `-Uninstall` behave as documented;
      non-elevated run shows the clear admin error; running launcher refuses
      update.
- [ ] Service: `Get-Service aoostar-helper` is Running after install;
      `bin\aster-helper.exe --install-service` is idempotent (update/restart);
      `--uninstall-service` stops/deletes idempotently; service recovery
      actions restart on failure.
- [ ] Helper startup guard: `--install-service`/service startup pass in
      Program Files; refuse when helper's folder/binary/ACL/owner/reparse
      conditions are unsafe (test in a user-writable temp folder with a
      debug copy; check error/`aster-helper.log`).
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
