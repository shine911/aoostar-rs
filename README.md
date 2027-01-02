# AOOSTAR LCD setup guide

[![Git](https://img.shields.io/github/last-commit/shine911/aoostar-rs?label=git)](https://github.com/shine911/aoostar-rs/commits)
[![Build](https://github.com/shine911/aoostar-rs/actions/workflows/build.yml/badge.svg)](https://github.com/shine911/aoostar-rs/actions/workflows/build.yml)
[![Version](https://img.shields.io/github/v/release/shine911/aoostar-rs?label=version)](https://github.com/shine911/aoostar-rs/releases)

This project controls the secondary LCD in the AOOSTAR WTR MAX and GEM12+ PRO.
It is a fork of the original [zehnm/aoostar-rs](https://github.com/zehnm/aoostar-rs), with a
Tauri v2 + Svelte 5 desktop launcher for Windows and Linux.

> **Hardware warning:** this protocol is reverse engineered. Use it at your own
> risk; a failed display update may require a power cycle.

## Screenshots

The launcher uses a fixed 920×660 control window, follows the system
dark/light theme, and guides first-time users through a one-time welcome flow.
Windows shows four steps (Welcome → Setup → Quick tour → Ready); Linux/macOS
skips Setup and shows three. The welcome animation and Quick tour are shared.
The header and Welcome splash use the bundled red/white AOOSTAR LCD logo.

**First-run onboarding (Windows flow shown; Setup is skipped on Linux/macOS)**

| Welcome | Setup (Windows) |
| :---: | :---: |
| ![Onboarding welcome splash with the AOOSTAR LCD logo, title and tagline](docs/img/launcher-onboarding-welcome.png) | ![Onboarding Setup step showing ready features, optional helper service and a PawnIO warning](docs/img/launcher-onboarding-setup.png) |
| **Welcome** — ~1.4 s red AOOSTAR logo pop/ripple animation, reduced-motion aware; click or press any key to skip. | **Setup** — ready-to-use features, helper service chip and one-time UAC **Install helper service**, and PawnIO detection with a **Download PawnIO** link. |
| **Quick tour** | **Ready** |
| ![Onboarding Quick tour with three cards explaining tray, Home and Logs](docs/img/launcher-onboarding-tour.png) | ![Onboarding Ready summary showing active LCD and sensor rows and connected helper service](docs/img/launcher-onboarding-ready.png) |
| **Quick tour** — tray behavior, Home preview→Save and Logs/helper diagnostics; replayable from About. | **Ready** — live honest status summary (helper/PawnIO are never faked) and **Open AOOSTAR LCD**. |

**Control window**

| Home (dark) | Logs |
| :---: | :---: |
| ![AOOSTAR LCD launcher Home tab in dark mode](docs/img/launcher-home-dark.png) | ![AOOSTAR LCD launcher Logs tab showing child status, helper service card, PawnIO status and the launcher log](docs/img/launcher-logs.png) |
| **Home** — four theme previews, refresh interval, display mode, and staged **Save changes** / **Discard changes**. On Windows a compact banner appears while the helper service is missing ([example](docs/img/launcher-home-helper-banner.png)). | **Logs** — child process health, helper service diagnostics (status/version, HwBridge/sensors, PawnIO, **Install helper service**/**Re-check**; Linux shows a neutral no-helper note), **Open logs folder**, and an auto-refreshing launcher log tail. |
| **About** | **Home (light)** |
| ![AOOSTAR LCD launcher About tab with authors, license and source links plus Replay welcome & tour](docs/img/launcher-about.png) | ![AOOSTAR LCD launcher Home tab in light mode](docs/img/launcher-home-light.png) |
| **About** — authors and contributors, MIT OR Apache-2.0 license, source links, **Replay welcome & tour**, and confirmed **Quit application**. | The same **Home** tab in light mode; the palette follows the system preference. |

## Features

**Launcher and supervisor**

- **Tray-resident single-instance launcher** — on first run the control window
  is shown with the onboarding flow; once onboarding is complete it starts
  hidden in the system tray. Left-click shows/focuses the window, the
  right-click tray menu contains only **Quit**, and closing the window hides it
  to the tray. A second launch focuses the running window instead of starting
  another supervisor.
- **Background supervisor** — runs `asterctl` and `aster-sysinfo` as the normal
  user, restarts failed children, and handles Windows sleep/resume UART
  re-enumeration via the helper service. On Windows, `HwBridge.exe` (hardware
  sensors via PawnIO) and UART PnP recovery are owned by the optional
  LocalSystem `aoostar-helper` service. Quit blanks the LCD before stopping the
  launcher's child processes.
- **First-run onboarding** — persisted in `ui-state.json`
  (`%LOCALAPPDATA%\aoostar-rs\ui-state.json` on Windows,
  `$XDG_STATE_HOME/aoostar-rs/ui-state.json` on Linux;
  `{"onboarding_version":1,"onboarding_completed":true}`). Missing/corrupt state
  is treated as not completed and logged. The flow is a full-window Welcome
  animation → optional Windows Setup → Quick tour → Ready summary. Welcome and
  Quick tour run on every platform and respect `prefers-reduced-motion`; the
  Windows-only Setup step shows the two ready-to-use features plus the optional
  helper service (**Install helper service** triggers one UAC prompt, UAC
  cancel/errors are shown inline, and **Skip for now** stays available), a
  PawnIO callout (**Detected** / **Not detected** with a fixed **Download
  PawnIO** link / unknown), and clear status guidance when the helper binary is
  not installable. Ready summarizes live status honestly (never shows
  Connected if skipped). Top-right skip on Setup/Tour completes onboarding and
  opens Home; it can be replayed anytime from **About → Replay welcome & tour**.

**Control window (fixed 920×660, not resizable)**

| Tab | What it does |
| --- | --- |
| **Home** | Four theme preview cards (Default, Cyberpunk, Interstellar, Cartoon; preview only until saved), refresh interval (2/5/10/30 s), and display mode (On / Off / Follow screen state; Linux applies Follow as On). Changes are staged and persisted to `launcher.toml` by **Save changes**; **Discard changes** reverts the draft. On Windows, after onboarding, a compact non-blocking amber banner appears while the helper service is unavailable (missing/stopped/outdated/unreachable), with **Set up** jumping to Logs → Diagnostics; it hides once the helper is running. |
| **Logs** | Tiles for each supervised child (`Running` / `Unhealthy`), **Open logs folder**, and the launcher log tail (last 200 lines) with manual **Refresh** plus auto-refresh every 4 s while the window is visible. The log viewer scrolls internally and follows the newest entries. On Windows, **Diagnostics** also includes a compact **Helper service** card: localized state chip, version, helper availability/HwBridge/sensor status, PawnIO status (**Download PawnIO** link when missing/unknown), **Install helper service** when the helper is not running and `installable` (one UAC prompt, busy/inline error handling), and **Re-check**. Setup status refreshes every 3 s while Logs is visible (and after actions); failures show inline without blocking the tab. On Linux/macOS Logs shows a neutral **No helper service needed on this platform** note. |
| **About** | Authors and contributors (zehnm, shine911, Modhack) with bundled GitHub avatars, dual license **MIT OR Apache-2.0**, links to the repository, issues, releases and license files (opened in the default browser), **Replay welcome & tour** (reopens onboarding from Welcome), and **Quit application** with confirmation. |

**Header, theme and language**

- The header shows the AOOSTAR LCD brand logo, title/summary, then the
  child-status badge followed by the app version badge (`v0.7.1`;
  `dev-channel` when no version is available).
- The UI follows the system dark/light preference and is localized in English
  and Vietnamese from the system locale.

**Platforms and permissions**

- **Windows 10/11 x64** — primary install is the single-file
  `aoostar-rs-<ref>-windows-x64-setup.exe`: double-click, accept one UAC prompt
  (`requireAdministrator`), then use the native Win32 wizard (install folder
  default `C:\Program Files\AOOSTAR LCD`, optional helper service enabled by
  default, optional desktop shortcut default off, optional launch via
  `explorer.exe`). It creates a Start Menu shortcut and an Apps & Features
  entry; uninstall via **Settings → Apps → AOOSTAR LCD → Uninstall**
  (`<dest>\uninstall.exe`). The setup exe embeds the payload zip and is
  unsigned for now (SmartScreen may show "Unknown publisher"; signed installer
  is deferred C). The portable `*-windows-x64.zip` + elevated `install.ps1`
  remain as the advanced/fallback flow (same manifest format, so setup exe,
  `install.ps1` and `uninstall.exe` can upgrade/uninstall each other's
  installs).
  `aster-launcher.exe`, `asterctl.exe` and `aster-sysinfo.exe` run as the
  logged-in user (**no UAC at launch**); a LocalSystem helper service
  (`aoostar-helper`) owns the privileged `HwBridge.exe` (CPU/GPU/motherboard
  sensors via PawnIO) and USB UART recovery. The wizard installs the helper
  service unless unchecked; it can also be installed or repaired explicitly
  from onboarding Setup or Logs → Diagnostics (one UAC prompt per
  install/repair, never when just opening the app). Writable state lives in
  `%LOCALAPPDATA%\aoostar-rs`, and the WebView2 Evergreen runtime is required.
  Setup/Logs report PawnIO detection (`%SystemRoot%\System32\drivers\PawnIO.sys`
  / service key) and link to <https://pawnio.eu/>. Before prompting for UAC,
  the launcher and installer validate the folder with the shared read-only
  `aster-helper --check-destination` preflight: a portable extract under
  Downloads/Desktop reports `installable:false` with an untrusted-folder reason
  and refuses elevation instead of installing there.
- **Safe installer and logs (P11/P12/P13)** — the single-file `aster-setup.exe`
  and installed `<dest>\uninstall.exe` are Rust Win32 GUI binaries that reuse
  the same `aster-helper` guard, manifest schema, ACL policy and ProgramData
  preparation as `install.ps1` (no PowerShell/WebView dependency at runtime).
  The setup exe validates every embedded-zip entry before extraction (safe
  relative paths, no `..`/drive/absolute/symlinks, required files present, no
  mutable `launcher.toml`/logs/manifest), extracts to an admin-only staging
  folder under ProgramData and cleans it up, validates destination preflight
  before any stop/migrate/delete, stops `aoostar-helper` before replacing
  binaries, refuses while `aster-launcher.exe` runs, migrates legacy A1 config/
  logs, deletes only manifest/legacy files, writes the same install manifest,
  locks owner Administrators + DACL on root and every entry and verifies them,
  calls `ensure_program_data_logs()`, installs the helper service unless
  unchecked, and writes Start Menu/desktop shortcuts + the Apps & Features
  registry entry. `uninstall.exe` confirms first, removes service/shortcuts/
  registry, deletes only manifest/legacy app files (schedules its running
  self for deletion on next restart), preserves unknown files, and leaves
  `%LOCALAPPDATA%\aoostar-rs` and ProgramData logs intact. Setup logs are in
  `%LOCALAPPDATA%\aoostar-rs\logs\setup.log` (fallback `%TEMP%\aoostar-setup.log`)
  and uninstall logs in `uninstall.log`; errors show the log path. `install.ps1`
  preflights the destination
  and ancestor chain via `--check-destination` (no reparse points, trusted
  owner/DACL; default `C:\`/`C:\Program Files`/`C:\ProgramData` chains are
  accepted with inherit-only ACEs skipped and drive-root DELETE ignored), then
  recognizes only missing/empty folders, an existing
  `.aoostar-lcd-manifest.json`, or the legacy A1 layout. Unrelated non-empty
  folders are refused before stopping the service, migrating or deleting
  anything. Upgrades/uninstall delete only manifest-listed (or known legacy
  app) entries, leaving and reporting unknown files, and remove the root only
  when empty — never a recursive folder delete. `%ProgramData%\aoostar-rs`
  and `logs` are created with restrictive owner/DACL (SYSTEM + Administrators
  Full, Users Read+Execute, owner Administrators) applied at creation time by
  both `install.ps1` and the helper itself (`--install-service` and service
  startup call `ensure_program_data_logs()` using Known Folder
  `FOLDERID_ProgramData`), so a manual copy + in-app **Install helper service**
  works without `install.ps1`; unsafe existing ProgramData paths are
  quarantined by rename to `*.insecure-<timestamp>-<random>` (no in-place ACL
  fixes). The helper verifies ProgramData/ancestors/log dirs/files before
  writes/rotation, rejects reparse points/hardlinks/unsafe ACLs, fails closed
  to debugger output if unsafe, and passes a verified handle to HwBridge. The downloaded
  installer/zip is user-writable before elevation; **code signing (C) is
  deferred** and is the real distribution boundary — the guard and
  `--check-destination` are defense-in-depth against post-install hijacks.
- **Linux** — KDE Plasma 5/6 tray application for X11 and Wayland (requires
  WebKitGTK 4.1 and GTK3) that runs as the desktop user, using a udev
  `uaccess` rule for the LCD UART; no root daemon or autostart service is
  installed. The first-run welcome animation, three-step onboarding (Setup is
  skipped) and Quick tour are shared with Windows; Setup/Logs carry no helper
  or PawnIO references.
- **Hardware** — the LCD protocol is reverse engineered (see the warning
  above); a failed display update may require a power cycle.

## Choose an installation method

| Platform | Download or install | Start command |
| --- | --- | --- |
| Windows 10/11 x64 | `*-windows-x64-setup.exe` from Releases (primary); or `*-windows-x64.zip` + elevated `install.ps1` (fallback) | `aster-launcher.exe` (Start Menu / desktop shortcut) |
| Debian/Ubuntu | `.deb` from Releases | `aster-launcher` |
| Fedora/RHEL-family | `.rpm` from Releases | `aster-launcher` |
| Arch Linux | Build `linux/PKGBUILD` | `aster-launcher` |

On Linux, the launcher is a KDE Plasma 5/6 tray application with a Tauri v2
control window. It works on X11 and Wayland and does not install an autostart
service.

## Using the launcher

- **First run and onboarding** — on first launch (before
  `ui-state.json` records `onboarding_completed: true`) the window is shown
  and focused with the onboarding flow. Closing it hides to the tray without
  losing onboarding; reopening shows it again until onboarding is completed.
  After onboarding is completed the app starts hidden in the tray. **About →
  Replay welcome & tour** reopens onboarding in memory (completing again
  persists the marker; no separate "reset" file is needed).
- **Show or hide the window** — after onboarding the window starts hidden;
  left-click the tray icon to show or focus it. Closing the window hides it to
  the tray while the supervisor and child processes keep running (on Windows
  the launcher stays asInvoker; only the helper service is privileged).
  Launching `aster-launcher` a second time also focuses the existing window.
- **Apply settings** — on **Home**, selections stay staged until **Save
  changes** is clicked. Save writes only the changed values back to
  `launcher.toml` (comment-preserving; `%LOCALAPPDATA%\aoostar-rs\launcher.toml`
  on Windows) and restarts/updates the affected helper (`asterctl` for theme,
  `aster-sysinfo` for refresh time; on Windows the `aoostar-helper` service
  updates HwBridge via `EnsureSensors`). Failures show an error toast and
  resync the UI from backend state. **Discard changes** resets the draft to the
  applied values. Hand edits to `launcher.toml` take effect after restarting
  the launcher.
- **Logs and troubleshooting** — open **Logs** for child health, the launcher
  log tail, and **Open logs folder**. The viewer auto-refreshes every 4 s while
  the window is visible; `launcher.log` and the per-child logs live in the logs
  folder (`%LOCALAPPDATA%\aoostar-rs\logs\` on Windows,
  `$XDG_STATE_HOME/aoostar-rs/logs/` on Linux). Windows helper/HwBridge logs
  are in `%ProgramData%\aoostar-rs\logs\` (`aster-helper.log`,
  `hwbridge.log`). On Windows, **Diagnostics → Helper service** shows the live
  state/version/HwBridge/sensor/PawnIO summary, a **Re-check** button and
  **Install helper service** (UAC; repair/update uses the same fixed action)
  when the helper is missing/stopped/outdated/unreachable and installable;
  when `bin\aster-helper.exe` is missing it shows guidance to re-run the
  installer/setup (`aster-setup.exe`, or the fallback `install.ps1`) instead.
  **Download PawnIO** opens <https://pawnio.eu/> through the fixed
  `open_link("pawnio")` allowlist entry. Removing the app is done with
  **Settings → Apps → AOOSTAR LCD → Uninstall** (`uninstall.exe`), the fallback
  `install.ps1 -Uninstall`, or `aster-helper.exe --uninstall-service` from an
  elevated prompt.
- **Quit** — tray **Quit** and the About tab's **Quit application** button
  (with confirmation) run the same shared shutdown: blank the LCD, wait briefly
  for `asterctl` to apply it, stop the child processes, join their watchers and
  exit. If the tray icon cannot be created, the window is shown as a fallback
  instead of leaving an invisible process.

## Windows

### Primary: single-file setup wizard

1. Download the latest `aoostar-rs-<ref>-windows-x64-setup.exe` (and its
   `.sha256`) from [Releases](https://github.com/shine911/aoostar-rs/releases).
   The setup exe is currently **unsigned**: Windows SmartScreen may show
   "Windows protected your PC" / "Unknown publisher" — click **More info →
   Run anyway** only if you trust the download and its SHA-256 matches the
   release; a signed installer remains future work.
2. Double-click it and accept the single UAC prompt (`requireAdministrator`).
   The native wizard defaults to `C:\Program Files\AOOSTAR LCD` (changeable
   via the text box or **Browse...**; user-writable folders such as Downloads/
   Desktop/AppData and protected system folders are refused with a clear
   error). Options:
   - **Install helper service** (default on) — enables `aoostar-helper`
     (HwBridge hardware sensors via PawnIO + sleep/UART recovery); uncheck for
     basic mode (an old service is removed and a basic-mode note is shown).
   - **Create a desktop shortcut** (default off) — always creates the Start
     Menu shortcut under `%ProgramData%\Microsoft\Windows\Start Menu\Programs`.
   - **Launch AOOSTAR LCD when finished** (default on) — hands off through
     `explorer.exe` so the app starts as the normal user, never elevated.
3. The wizard preflights elevation, path/ancestors with the `aster-helper`
   guard, destination recognition (missing/empty, valid
   `.aoastar-lcd-manifest.json` for `aoostar-lcd`, or legacy A1 footprint;
   other non-empty folders are refused), payload zip entries and running
   `aster-launcher.exe` **before** stopping the service or deleting/copying
   files. It stops the old helper service, migrates old `<dest>\launcher.toml` +
   `logs\` to `%LOCALAPPDATA%\aoostar-rs` when absent, removes only old
   manifest/legacy entries (unknown files are preserved/reported), extracts
   the embedded payload to a protected staging folder under ProgramData,
   copies it without nesting, writes `cfg\sensors` and the same manifest as
   `install.ps1`, prepares ProgramData logs via
   `ensure_program_data_logs()`, sets owner Administrators + DACL (SYSTEM/
   Administrators Full, Users read+execute) on the root and every entry (and
   verifies it), installs/starts the helper service (unless unchecked),
   writes shortcuts and the Apps & Features uninstall entry, and cleans up
   staging. Setup log: `%LOCALAPPDATA%\aoostar-rs\logs\setup.log` (fallback
   `%TEMP%\aoostar-setup.log`); the error view shows the log path.
4. Uninstall through **Settings → Apps → Installed apps → AOOSTAR LCD →
   Uninstall** (`%ProgramFiles%\AOOSTAR LCD\uninstall.exe`). It confirms with a
   small native dialog, stops/removes `aoostar-helper`, removes the shortcuts
   and registry entry, deletes only manifest/legacy app files, preserves
   unknown files, and schedules the running `uninstall.exe` for deletion on
   the next restart (the folder is removed at reboot if otherwise empty).
   User state in `%LOCALAPPDATA%\aoostar-rs` and ProgramData logs in
   `%ProgramData%\aoostar-rs\logs` are kept. Uninstall log:
   `%LOCALAPPDATA%\aoostar-rs\logs\uninstall.log` (fallback
   `%TEMP%\aoostar-uninstall.log`).

### Fallback: portable zip + install.ps1

The portable `*-windows-x64.zip` and elevated `install.ps1` are kept as the
advanced/fallback path (for example scripted installs, `-NoService`, `-NoLaunch`,
or manual copy). Both flows write the same manifest schema, so an existing
`install.ps1` install can be updated by `aster-setup.exe` and removed by
`uninstall.exe` (and vice versa):

1. Download and extract `aoostar-rs-*-windows-x64.zip`.
2. Open an **elevated PowerShell** (Run as administrator) in the extracted
   folder and run `install.ps1`.

   It installs to `C:\Program Files\AOOSTAR LCD` by default and supports
   `-Destination <path>`, `-NoLaunch`, `-NoService` (skip the helper service,
   basic mode only) and `-Uninstall` (stop/remove the service, remove only
   manifest/legacy app files, keep `%LOCALAPPDATA%\aoostar-rs` and
   `%ProgramData%\aoostar-rs\logs`). It refuses unrecognized non-empty
   destinations (e.g. `-Destination D:\Programs`) before touching them,
   copies the immutable dist tree (no mutable `launcher.toml`/logs in Program
   Files), writes `.aoastar-lcd-manifest.json` listing every placed entry,
   locks the folder owner and ACL to Administrators/SYSTEM (full control) and
   Users (read + execute), creates/locks the ProgramData log directories
   safely (quarantining unsafe existing entries by rename), and
   registers/updates/starts the LocalSystem `aoostar-helper` service from
   `bin\aster-helper.exe`. Re-running it updates the installation; quit a
   running `aster-launcher.exe` first. `install.ps1` is also at the root of the
   zip.

### Runtime prerequisites and state

1. Install the **Microsoft Edge WebView2 Runtime** if it is missing. Windows 11
   and up-to-date Windows 10 normally include the Evergreen runtime
   automatically. If it is missing, `aster-launcher.exe` shows a message box
   with the download link
   (<https://developer.microsoft.com/microsoft-edge/webview2/>) and exits with
   code 1. The portable zip does not bundle the fixed-version runtime (~150 MB)
   to keep downloads small; the shared Evergreen runtime is updated by
   Microsoft and preinstalled on supported systems.
2. Download and install [PawnIO](https://pawnio.eu/) before starting if you
   need CPU/GPU/motherboard temperatures and GPU load. Basic LCD control and
   system sensors work without it. Onboarding Setup and Logs → Diagnostics
   report whether PawnIO is detected and link to the download page.
3. Both installers start `aster-launcher.exe` through an `explorer.exe` handoff
   (normal user, **no UAC prompt**). On first run the window opens with
   onboarding; Setup can install/repair the helper service with one UAC prompt
   (or **Skip for now** / **Skip setup**; the launcher runs in basic mode
   without hardware temperatures or UART PnP recovery and a compact **Set up**
   banner remains on Home). After onboarding the app starts hidden in the tray;
   left-click shows the control window, and the tray menu or About → **Quit
   application** quits. UAC is needed only for installing, repairing or
   uninstalling the helper service.

Writable state lives per user in `%LOCALAPPDATA%\aoostar-rs`
(`launcher.toml`, `ui-state.json`, `logs\`, `runtime\display.state`,
`runtime\uart.stuck`, `runtime\sensors\`); Program Files keeps only immutable
binaries/assets and `launcher.default.toml`. On first run the launcher migrates
an old A1 `<install_dir>\launcher.toml` (both installers also migrate it and
old logs to LocalAppData before replacing Program Files). If the helper service
is missing, stopped or outdated the app still runs in basic mode (LCD + system
sensors, no HwBridge sensors/UART PnP recovery) and logs clear diagnostics; the
privileged helper's startup guard refuses to run from a user-writable folder.

The portable `dist\` layout contains `aster-launcher.exe`, `install.ps1`,
`uninstall.exe`, `bin\aster-helper.exe`, `bin\aster-sysinfo.exe`,
`bin\asterctl.exe`, `hwbridge\` (including `HwBridge.exe`, config, native DLLs,
licenses), `cfg\`, `fonts\`, and `launcher.default.toml`. The Tauri frontend is
embedded in `aster-launcher.exe`, so no extra web assets are copied. `dist\`
contains no mutable `launcher.toml`/logs; `windows\package-dist.ps1` rebuilds it
cleanly. The single-file `aster-setup.exe` is built separately by
`windows\build-setup.ps1`, which embeds a zip of `dist\` (excluding
`aster-setup.exe`, mutable `launcher.toml`/logs and any manifest marker).

The UI writes theme, refresh time and display mode back to
`%LOCALAPPDATA%\aoostar-rs\launcher.toml` (comment-preserving), and hand edits
take effect after restarting `aster-launcher.exe`. Launcher/child logs are in
`%LOCALAPPDATA%\aoostar-rs\logs\` (`launcher.log`, `aster-sysinfo.log`,
`asterctl.log`, plus `setup.log`/`uninstall.log` from the setup exe and
uninstaller); helper/HwBridge logs are in `%ProgramData%\aoostar-rs\logs\`
(`aster-helper.log`, `hwbridge.log`). A single instance is enforced; a second
launch focuses the existing window.

<details>
<summary>Build the Windows distribution from source</summary>

Prerequisites: Rust **1.92+** with the MSVC toolchain, Visual Studio Build
Tools with **Desktop development with C++**, .NET Framework 4.x, and
**Node.js 20+ with npm** (for the Svelte/Vite UI in
`crates\aster-launcher\ui`). The UI is built first and embedded into
`aster-launcher.exe` by the default `custom-protocol` feature.

```powershell
git clone https://github.com/shine911/aoostar-rs.git
cd aoostar-rs

# Build the embedded frontend first (npm ci && npm run build)
Push-Location crates\aster-launcher\ui
npm ci
npm run build
Pop-Location

cargo build --release

.\hwbridge\build.ps1

.\windows\package-dist.ps1
```

`windows\package-dist.ps1` checks that `crates\aster-launcher\ui\dist\index.html`
exists and tells you if the frontend was not built. The complete portable
installation (including `install.ps1`, `uninstall.exe`, `bin\aster-helper.exe`
and `launcher.default.toml`) is written to `dist\`; quit a running
`aster-launcher.exe` first. Install it from an elevated PowerShell with
`.\dist\install.ps1`, or build the single-file wizard with
`cargo build --release --bins` then `windows\build-setup.ps1` (produces
`aoostar-rs-<ref>-windows-x64-setup.exe` + `.sha256`). The `asInvoker` manifest
(no UAC at launch) is embedded via `tauri-build` in `build.rs`; the setup exe
and installed `uninstall.exe` embed a `requireAdministrator` manifest + icon
via `winresource`; the helper service is what runs as LocalSystem.
</details>

## Debian and Ubuntu

Runtime requirements: a desktop with **WebKitGTK 4.1** and GTK3 (Debian 12+,
Ubuntu 22.04+; the release packages are built on Ubuntu 22.04 / glibc 2.35).
The package depends on `libwebkit2gtk-4.1-0` and `libgtk-3-0` (plus
auto-detected library dependencies); `libayatana-appindicator3` is **not**
needed thanks to the `linux-ksni` tray backend.

1. Download the latest `.deb` from
   [Releases](https://github.com/shine911/aoostar-rs/releases).
2. Install it:

   ```bash
   sudo apt install ./aoostar-rs-*.deb
   ```

3. Open **AOOSTAR LCD** from the application launcher, or run
   `aster-launcher`.

Remove it with `sudo apt remove aoostar-rs`.

<details>
<summary>Build the DEB from source</summary>

```bash
sudo apt update
sudo apt install -y build-essential pkg-config libudev-dev libdbus-1-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev dpkg-dev \
  desktop-file-utils curl
# Node.js >= 20 + npm (use your distribution or nodejs.org/nvm; Ubuntu 22.04's
# default nodejs is too old)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"

git clone https://github.com/shine911/aoostar-rs.git
cd aoostar-rs
cargo install cargo-deb --locked
./linux/package.sh deb   # builds ui/dist with npm ci && npm run build, then cargo + cargo-deb
sudo apt install ./dist-linux/*.deb
```
</details>

## Fedora and related distributions

Runtime requirements: **WebKitGTK 4.1** and GTK3, i.e. Fedora 40+ or a
distribution that ships `webkit2gtk4.1`. The RPM declares requires for
`webkit2gtk4.1`, `javascriptcoregtk4.1`, `libsoup3`, `gtk3`, `glib2` and
`dbus-libs` (`libayatana-appindicator` is not needed).

1. Download the latest `.rpm` from
   [Releases](https://github.com/shine911/aoostar-rs/releases).
2. Install it:

   ```bash
   sudo dnf install ./aoostar-rs-*.rpm
   ```

3. Open **AOOSTAR LCD** from the application launcher, or run
   `aster-launcher`.

Remove it with `sudo dnf remove aoostar-rs`.

<details>
<summary>Build the RPM from source</summary>

```bash
sudo dnf install -y gcc gcc-c++ pkgconf-pkg-config systemd-devel dbus-devel \
  webkit2gtk4.1-devel javascriptcoregtk4.1-devel libsoup3-devel gtk3-devel \
  librsvg2-devel rpm-build desktop-file-utils curl nodejs npm
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"

git clone https://github.com/shine911/aoostar-rs.git
cd aoostar-rs
cargo install cargo-generate-rpm --locked
./linux/package.sh rpm   # builds ui/dist with npm ci && npm run build, then cargo + cargo-generate-rpm
sudo dnf install ./dist-linux/*.rpm
```
</details>

## Arch Linux

No official Arch binary package is published. After installing with the
PKGBUILD below, open **AOOSTAR LCD** from KDE Plasma's application launcher
or run `aster-launcher`.

Remove it with `sudo pacman -Rns aoostar-rs`.

<details>
<summary>Build and install the Arch package</summary>

Build as a regular user (the PKGBUILD's `build()` runs `npm ci && npm run
build` in `crates/aster-launcher/ui` and requires WebKitGTK 4.1 / GTK3):

```bash
sudo pacman -S --needed base-devel rust cargo pkgconf systemd dbus \
  webkit2gtk-4.1 gtk3 libsoup3 nodejs npm
git clone https://github.com/shine911/aoostar-rs.git
cd aoostar-rs/linux
makepkg -si
```
</details>

## Linux configuration and troubleshooting

The launcher creates only per-user state:

- Configuration: `$XDG_CONFIG_HOME/aoostar-rs/launcher.toml`
- UI state: `$XDG_STATE_HOME/aoostar-rs/ui-state.json` (first-run onboarding
  completion; missing/corrupt files are treated as not completed and logged)
- Logs: `$XDG_STATE_HOME/aoostar-rs/logs/`
- Runtime files and sensor data: `$XDG_RUNTIME_DIR/aoostar-rs/`

The UI and tray work over the session D-Bus (single-instance activation and
the `linux-ksni` tray backend), so run the launcher inside a normal desktop
session, not from a bare console without D-Bus. A second launch focuses the
existing window; only one supervisor runs at a time.

If the LCD cannot be opened, confirm that the desktop session has a working
`uaccess` seat and inspect the permissions on its `/dev/tty*` device. If Plasma
hides the tray icon, mark **AOOSTAR LCD** as visible or always shown in System
Tray settings. If the window renders blank on an NVIDIA Wayland system, try
`WEBKIT_DISABLE_DMABUF_RENDERER=1 aster-launcher` (or
`WEBKIT_DISABLE_COMPOSITING_MODE=1`). See
[docs/linux/README.md](docs/linux/README.md) for package details.

<details>
<summary>Development builds and checks</summary>

For a Linux checkout, install the distribution's Rust (1.92+), C compiler,
`pkg-config`, libudev and D-Bus development files, the Tauri v2 WebKitGTK
stack (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `librsvg2-dev`; Linux only),
and **Node.js >= 20 with npm** for the Svelte 5 + TypeScript + Vite frontend
in `crates/aster-launcher/ui/`. Build the frontend before plain cargo builds
(the generated `ui/dist/` is not committed; the default `custom-protocol`
feature embeds it in the binary):

```bash
(cd crates/aster-launcher/ui && npm ci && npm run check && npm run build)
# optional pure-logic frontend tests (Node >=22.6; CI uses Node 24):
(cd crates/aster-launcher/ui && npm run test:logic)

cargo build --release
AOOSTAR_ASSET_DIR="$PWD" AOOSTAR_BIN_DIR="$PWD/target/release" \
  ./target/release/aster-launcher

cargo fmt --all -- --check
cargo test -p aster-launcher-core -p aster-launcher -p aster-sysinfo
```

Optional live frontend development with the Tauri CLI
(`cargo install tauri-cli --version "^2"`): `cargo tauri dev` from
`crates/aster-launcher` (starts Vite via `npm run dev`; the CLI strips the
`custom-protocol` feature automatically). See
[crates/aster-launcher/README.md](crates/aster-launcher/README.md) for the UI
architecture, i18n keys, thumbnail replacement and manual QA checklist.

From WSL, use the repository helper (builds the frontend on the host, then
runs cargo/package builds in the WSL container or Windows interop):

```bash
./build-from-wsl.sh test
./build-from-wsl.sh linux-packages
./build-from-wsl.sh windows-check
```
</details>

For panel formats, sensor mappings, and shell display controls, see the
[documentation](docs/README.md) and [Linux shell commands](docs/shell_commands.md).

## License

Licensed under either [Apache-2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT).
