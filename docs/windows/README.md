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
  it).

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

Note for `aster-launcher`: its `requireAdministrator` manifest is linked into
every binary built from that crate, including the unit-test harness, so
`cargo test -p aster-launcher` fails with "requires elevation" (os error 740)
in a normal shell. The launcher's unit tests live in `aster-launcher-core`
(`cargo test -p aster-launcher-core` needs no elevation); if you still run
`-p aster-launcher`, use an elevated shell or prefix it with
`__COMPAT_LAYER=RunAsInvoker` (PowerShell: `$env:__COMPAT_LAYER = "RunAsInvoker"`).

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

3. Run `HwBridge.exe` **as Administrator** — required because the underlying `LibreHardwareMonitorLib`/PawnIO stack
   needs elevated access to read hardware registers, the same requirement AOOSTAR-X itself has.

   Usage: `HwBridge.exe --shm [refresh] [--raw] [--verbose]` or `HwBridge.exe <file> [refresh] [--raw] [--verbose]`.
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
`crates\aster-launcher\ui`), building `asterctl`, `aster-sysinfo`, and
`aster-launcher` with `cargo build --release`, and building `HwBridge.exe` as
described above, assemble a self-contained folder:

```powershell
.\windows\package-dist.ps1
```

This creates `dist\` containing `aster-launcher.exe`, `install.ps1`, and everything it needs:
the other 2 Rust binaries (in `dist\bin\`), `hwbridge\`, `cfg\`, `fonts\`,
and a default `launcher.toml`. The Tauri frontend is embedded in
`aster-launcher.exe`, so no web assets are copied. It checks that
`crates\aster-launcher\ui\dist\index.html` exists and reports if the
frontend was not built. The `dist\` folder can be zipped for release or
installed with `install.ps1`. Re-running the script keeps an existing
`dist\launcher.toml` and `dist\logs\`, so your edits and logs survive a
rebuild; quit a running `aster-launcher.exe` first, or the script will stop
with an error.

> **Security: install under an administrator-only folder.**
> `aster-launcher.exe` elevates once and its 3 children inherit that Administrator token, so
> *every* file under the install folder — the binaries in `bin\`, `hwbridge\*.exe`/`*.dll`, and
> the paths named in `launcher.toml` — effectively runs with full Administrator rights. If it
> lives in a user-writable location such as `Downloads\`, `Desktop\`, or anywhere under your
> profile, any non-elevated process (or malware running as your user) can replace those files and
> get a free elevation the next time you start the launcher. Always install with `install.ps1`
> (default `C:\Program Files\AOOSTAR LCD`), which also locks down the folder ACL; the launcher's
> startup guard refuses to run elevated from a user-writable folder.

### Installing with install.ps1

1. Extract the release zip (`aster-launcher.exe`, `install.ps1`, `bin\`, `hwbridge\`, `cfg\`,
   `fonts\`, `launcher.toml`).
2. Open an elevated PowerShell (Run as administrator) in the extracted folder and run:

   ```powershell
   .\install.ps1
   ```

   Options: `-Source <folder>` (default: the script's folder), `-Destination <folder>` (default:
   `C:\Program Files\AOOSTAR LCD`) and `-NoLaunch` (install without starting the app).

   The installer requires an elevated Administrator PowerShell and refuses to run while
   `aster-launcher.exe` is running. It validates the source tree, preserves an existing
   `launcher.toml` and `logs\` on updates, copies the complete tree (including `install.ps1`) and
   ensures `cfg\sensors` exists. It then locks the destination using locale-independent well-known
   SIDs: SYSTEM (`S-1-5-18`) and Administrators (`S-1-5-32-544`) get Full control, Users
   (`S-1-5-32-545`) gets Read + Execute, inherited ACEs are removed on the destination and every
   file/subfolder is reset to inherit only that locked-down ACL; Administrators is set as the owner,
   and the installer verifies owner/rules on every item. Finally it starts the installed
   `aster-launcher.exe` unless `-NoLaunch` was passed (never starting a second instance if one is
   already running).
3. The launcher starts `aster-sysinfo`, `asterctl`, and `hwbridge` as hidden background processes
   — no console windows, no manually starting 3 separate tools. Windows shows a single
   Administrator prompt (hwbridge needs it to read hardware sensors, and the other 2 inherit the
   same elevated process). A tray icon appears once running. **Left-click the tray icon** to
   open/focus the control window; the **right-click tray menu contains only Quit**. Closing the
   window hides it to the tray while the supervisor and children keep running. A second launch
   focuses the existing window via the Tauri single-instance plugin instead of starting another
   supervisor.

### Startup install guard

`aster-launcher.exe` runs `src/install_guard.rs` as the very first operation in `main()`, before
WebView2 detection, Tauri setup, logging or any config/file write. It refuses to start (native
message box titled **AOOSTAR LCD - unsafe installation folder**, exit code 1, no log/config
writes) when:

- the installation directory (determined from `current_exe()`) or any checked path/ancestor is a
  symlink, junction or other reparse point;
- the directory, required subdirectories (`bin`, `hwbridge`, `hwbridge\lib`, `cfg`, `fonts`) or
  key executables (`aster-launcher.exe`, `bin\aster-sysinfo.exe`, `bin\asterctl.exe`,
  `hwbridge\HwBridge.exe`) are missing (or not the expected directory/file type);
- an object's owner is not one of the trusted SIDs: Administrators (`S-1-5-32-544`),
  LocalSystem (`S-1-5-18`) or TrustedInstaller
  (`S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464`) — an owner can rewrite the
  DACL;
- a DACL is NULL, or any allow ACE grants write/delete/modify rights (FILE_WRITE_DATA,
  FILE_APPEND_DATA, FILE_WRITE_EA, FILE_WRITE_ATTRIBUTES, DELETE, FILE_DELETE_CHILD, WRITE_DAC,
  WRITE_OWNER, GENERIC_WRITE, GENERIC_ALL or ACCESS_SYSTEM_SECURITY) to a non-trusted SID.
  Object/callback allow ACEs are rejected fail-closed; deny/audit/label ACEs are ignored.

It checks `base_dir`, the required directories/executables, the running executable and every
existing file/subfolder recursively (so a per-file ACE on `hwbridge\lib\*.dll`, `launcher.toml`,
`HwBridge.exe.config`, etc. cannot slip through). If you copy `dist\` manually instead of using
`install.ps1`, it must still be in an administrator-only folder with a safe owner/DACL; running
`aster-launcher.exe` from Downloads/Desktop or a folder with inherited user-write permissions is
refused. The guard and `install.ps1` are the interim A1 mitigation; the planned remove-elevation
design is in [privilege-split.md](privilege-split.md).

The fixed 920×660 control window has three tabs ([screenshots](../../README.md#screenshots)):
**Home** (theme cards with preview thumbnails — Default, Cyberpunk, Interstellar, Cartoon;
selecting is preview only until **Save** — refresh interval 2/5/10/30 s, display mode, and
Save/Discard), **Logs** (child status for aster-sysinfo / asterctl / hwbridge, **Open logs
folder**, and the last 200 lines of `launcher.log` with auto-refresh while visible), and
**About** (authors, license/source links, and a confirmed **Quit application** button).
**Save** applies only changed settings: it writes them back to the install folder's
`launcher.toml` (comment-preserving) and restarts only the affected child
(`aster-sysinfo`/`hwbridge` for refresh time, `asterctl` for theme); errors are shown in the UI
and state is refreshed from the backend. **Discard changes** resets the draft to the applied
values.

Tray **Quit** and the window Quit button both run the shared shutdown: blank the LCD, wait for
`asterctl` to apply it, stop all children, and exit. If the tray icon cannot be created (for
example a broken session), the window is shown as a fallback instead of leaving an invisible
process.

Edit the install folder's `launcher.toml` (for example
`C:\Program Files\AOOSTAR LCD\launcher.toml`) to change the monitor config file name or the
sensor refresh interval, then restart `aster-launcher.exe` to apply hand edits (the file is
admin-only writable, so edit from an elevated editor). `refresh_time` sets the refresh interval in
seconds for *both* `aster-sysinfo` and `hwbridge`; allowed values are 2, 5, 10, or 30 (default 5).
The legacy per-process keys `sysinfo_refresh` / `hwbridge_refresh` still work when `refresh_time`
is not set. Choices changed in the control window are persisted automatically.

### LCD display control (on / off / follow screen state)

The control window's **Display** setting (and `display_mode` in `launcher.toml`) has three
mutually exclusive modes:

- **On** — the LCD stays on (default).
- **Off** — the LCD turns off; `asterctl` keeps the serial port open and simply stops drawing, so
  picking **On** again wakes it instantly with no restart.
- **Follow screen state** — the LCD mirrors the Windows display power state: it turns off when the
  monitor turns off (power button, idle timeout, screensaver, lid close) and back on when the monitor
  turns on. The display state is detected via the `GUID_CONSOLE_DISPLAY_STATE` power-setting
  notification, which also covers idle-blank transitions that never enter system sleep.

The choice is persisted as `display_mode = "on" | "off" | "follow"` in the install folder's
`launcher.toml` (survives restarts; the key is optional — when absent the LCD stays on).
Internally the launcher writes the mode to `<install>\cfg\display.state`, which
`asterctl --display-state` polls on every refresh.

**The LCD always turns off when the launcher stops.** The launcher's background state thread touches
`display.state` roughly every 2 seconds as a heartbeat (only its timestamp; the `on`/`off` content is
rewritten, atomically, only when the state changes); if `asterctl` sees the file go stale (~10s) —
the launcher was closed, killed in Task Manager, or crashed — it switches the display off and exits
to free the serial port. Quitting from the tray or window blanks the display the same way before the
child processes are stopped. If the launcher crashes or is killed, `aster-sysinfo` and `HwBridge.exe`
stop with it immediately (they run in a kill-on-close Job Object), so a relaunch never ends up with
two sets of sensor processes; `asterctl` is left out on purpose so it can blank the LCD first, then
it exits on its own.

Each process's own output goes to the install folder's `logs\aster-sysinfo.log`,
`logs\asterctl.log`, and `logs\hwbridge.log` (`dist\logs\` when running a portable `dist\`);
these are truncated at every launcher start, so a log always covers just the current run. A log
that grows past 5 MB is moved to `<name>.log.1` (replacing the previous `.1`) — `launcher.log` at
launcher start, a child's log whenever that child is (re)started — so the logs stay bounded on a
machine that runs for weeks. If a process crashes while the launcher is running, it is
automatically restarted and a marker line is appended to its log. The launcher's own problems
(e.g. it could not create the tray icon or WebView2 is missing) go to `logs\launcher.log` / the
startup message box.

Only one launcher can run at a time: the Tauri single-instance plugin (named mutex + activation
window) forwards a second launch to the running instance, which shows/focuses the control window
and exits the duplicate before starting any children. The old `dist\.launcher.lock` file is no
longer used.

## Sleep / resume behavior

When Windows goes to sleep, `aster-launcher` detects the power event and
blanks the LCD first (`asterctl` sends CloseTFT 0x0A), waits ~2s for it to
apply, then suspends all three child processes (they are force-stopped; the
watchers do not restart them while the machine is asleep). On wake it waits
~4s for the USB stack, then re-enumerates the AOOSTAR USB UART and restarts
the children with fresh serial handles, so the AOOSTAR display
re-initializes automatically: `asterctl` re-sends the OpenTFT (0x0B)
handshake, which is exactly how the panel is (re)initialized on the wire.

The USB re-enumeration is needed because on Modern Standby (S0) — the only
sleep state these AOOSTAR boards expose — the panel's MCU power-cycles on
wake (you see the AOOSTAR boot animation) while the host keeps a stale USB
link: the device is still enumerated and COM3 opens, but writes fail with
"The semaphore timeout period has expired". The launcher uses a remove +
rescan ladder that tears the stale link down so the panel enumerates fresh.
It deliberately avoids the old Device Manager "Disable → Enable" workaround
(leaves a "restart required" pending state that makes Windows demand a
reboot after repeated cycles) and a plain re-enumerate (looks successful
but does not clear the stale link). Recovery does not stop at wake:
`asterctl` writes `cfg/uart.stuck` on every display-communication failure
("The semaphore timeout period has expired" included), and a launcher
daemon re-enumerates the USB UART each time the marker appears (30s
cooldown, doubling up to 10 minutes while consecutive rescans do not bring
the panel back, e.g. while it is unplugged; back to 30s once the marker has
stayed away for 3 minutes) and lets the watcher respawn `asterctl` — so a
panel that wedges again minutes after wake (deep sleep) still recovers. Units whose panel
recovers from the soft re-init alone (fresh handle + OpenTFT, no USB
disturbance) can set `restart_uart_on_resume = false` in `launcher.toml`.

Recommended power settings (reduces the chance of a wedged USB port):
- untick "Allow the computer to turn off this device to save power" for the
  AOOSTAR USB device / hub in Device Manager,
- disable USB selective suspend for the current power plan
  (`powercfg /setacvalueindex scheme_current 2a737441-1930-4402-8d77-b2bebba308a3 48e6b7a6-50f5-4782-a5d4-53bb8f07e226 0`
  then `powercfg /setactive scheme_current`).
