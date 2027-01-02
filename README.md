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

The launcher uses a fixed 920×660 control window with three tabs and follows
the system dark/light theme.

| Home (dark) | Logs |
| :---: | :---: |
| ![AOOSTAR LCD launcher Home tab in dark mode](docs/img/launcher-home-dark.png) | ![AOOSTAR LCD launcher Logs tab showing child status and the launcher log](docs/img/launcher-logs.png) |
| **Home** — four theme previews, refresh interval, display mode, and staged **Save changes** / **Discard changes**. | **Logs** — child process health, **Open logs folder**, and an auto-refreshing launcher log tail. |
| **About** | **Home (light)** |
| ![AOOSTAR LCD launcher About tab with authors, license and source links](docs/img/launcher-about.png) | ![AOOSTAR LCD launcher Home tab in light mode](docs/img/launcher-home-light.png) |
| **About** — authors and contributors, MIT OR Apache-2.0 license, source links, and confirmed **Quit application**. | The same **Home** tab in light mode; the palette follows the system preference. |

## Features

**Launcher and supervisor**

- **Tray-resident single-instance launcher** — starts hidden in the system
  tray; left-click shows/focuses the control window, the right-click tray menu
  contains only **Quit**, and closing the window hides it to the tray. A second
  launch focuses the running window instead of starting another supervisor.
- **Background supervisor** — runs `asterctl`, `aster-sysinfo` and (on Windows)
  `HwBridge.exe` (`hwbridge`), restarts failed children, and handles Windows
  sleep/resume UART re-enumeration. Quit blanks the LCD before stopping the
  child processes.

**Control window (fixed 920×660, not resizable)**

| Tab | What it does |
| --- | --- |
| **Home** | Four theme preview cards (Default, Cyberpunk, Interstellar, Cartoon; preview only until saved), refresh interval (2/5/10/30 s), and display mode (On / Off / Follow screen state; Linux applies Follow as On). Changes are staged and persisted to `launcher.toml` by **Save changes**; **Discard changes** reverts the draft. |
| **Logs** | Tiles for each supervised child (`Running` / `Unhealthy`), **Open logs folder**, and the launcher log tail (last 200 lines) with manual **Refresh** plus auto-refresh every 4 s while the window is visible. The log viewer scrolls internally and follows the newest entries. |
| **About** | Authors and contributors (zehnm, shine911, Modhack) with bundled GitHub avatars, dual license **MIT OR Apache-2.0**, links to the repository, issues, releases and license files (opened in the default browser), and **Quit application** with confirmation. |

**Header, theme and language**

- The header shows the child-status badge followed by the app version badge
  (`v0.7.1`; `dev-channel` when no version is available).
- The UI follows the system dark/light preference and is localized in English
  and Vietnamese from the system locale.

**Platforms and permissions**

- **Windows 10/11 x64** — installed with the elevated `install.ps1` into an
  administrator-only folder (`C:\Program Files\AOOSTAR LCD` by default).
  `aster-launcher.exe`, `asterctl.exe` and `aster-sysinfo.exe` run as the
  logged-in user (**no UAC at launch**); a LocalSystem helper service
  (`aoostar-helper`) owns the privileged `HwBridge.exe` (CPU/GPU/motherboard
  sensors via PawnIO) and USB UART recovery. Writable state lives in
  `%LOCALAPPDATA%\aoostar-rs`, and the WebView2 Evergreen runtime is
  required.
- **Linux** — KDE Plasma 5/6 tray application for X11 and Wayland (requires
  WebKitGTK 4.1 and GTK3) that runs as the desktop user, using a udev
  `uaccess` rule for the LCD UART; no root daemon or autostart service is
  installed.
- **Hardware** — the LCD protocol is reverse engineered (see the warning
  above); a failed display update may require a power cycle.

## Choose an installation method

| Platform | Download or install | Start command |
| --- | --- | --- |
| Windows 10/11 x64 | `*-windows-x64.zip` from Releases (run `install.ps1`) | `aster-launcher.exe` |
| Debian/Ubuntu | `.deb` from Releases | `aster-launcher` |
| Fedora/RHEL-family | `.rpm` from Releases | `aster-launcher` |
| Arch Linux | Build `linux/PKGBUILD` | `aster-launcher` |

On Linux, the launcher is a KDE Plasma 5/6 tray application with a Tauri v2
control window. It works on X11 and Wayland and does not install an autostart
service.

## Using the launcher

- **Show or hide the window** — the window starts hidden; left-click the tray
  icon to show or focus it. Closing the window hides it to the tray while the
  supervisor and child processes keep running (on Windows the launcher stays
  asInvoker; only the helper service is privileged). Launching
  `aster-launcher` a second time also focuses the existing window.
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
  `hwbridge.log`).
- **Quit** — tray **Quit** and the About tab's **Quit application** button
  (with confirmation) run the same shared shutdown: blank the LCD, wait briefly
  for `asterctl` to apply it, stop the child processes, join their watchers and
  exit. If the tray icon cannot be created, the window is shown as a fallback
  instead of leaving an invisible process.

## Windows

1. Download the latest `aoostar-rs-*-windows-x64.zip` from
   [Releases](https://github.com/shine911/aoostar-rs/releases) and extract it.
2. Open an **elevated PowerShell** (Run as administrator) in the extracted
   folder and run the installer:

   ```powershell
   .\install.ps1
   ```

   It installs to `C:\Program Files\AOOSTAR LCD` by default and supports
   `-Destination <path>`, `-NoLaunch`, `-NoService` (skip the helper service,
   basic mode only) and `-Uninstall` (remove the service and Program Files,
   keeping `%LOCALAPPDATA%\aoostar-rs`). It copies the immutable dist tree
   (no mutable `launcher.toml`/logs in Program Files), locks the folder owner
   and ACL to Administrators/SYSTEM (full control) and Users (read + execute),
   and registers/updates/starts the LocalSystem `aoostar-helper` service from
   `bin\aster-helper.exe`. Re-running it updates the installation; quit a
   running `aster-launcher.exe` first. `install.ps1` is also at the root of the
   zip.
3. Install the **Microsoft Edge WebView2 Runtime** if it is missing. Windows 11
   and up-to-date Windows 10 normally include the Evergreen runtime
   automatically. If it is missing, `aster-launcher.exe` shows a message box
   with the download link
   (<https://developer.microsoft.com/microsoft-edge/webview2/>) and exits with
   code 1. The portable zip does not bundle the fixed-version runtime (~150 MB)
   to keep downloads small; the shared Evergreen runtime is updated by
   Microsoft and preinstalled on supported systems.
4. Download and install [PawnIO](https://pawnio.eu/) before starting if you
   need CPU/GPU/motherboard temperatures and GPU load. Basic LCD control and
   system sensors work without it.
5. The installer starts `aster-launcher.exe` through an `explorer.exe` handoff
   (normal user, **no UAC prompt**; pass `-NoLaunch` to skip). Left-click the
   tray icon to open the control window; use the tray menu or the About tab's
   **Quit application** button to quit. UAC is needed only for installing,
   repairing or uninstalling the helper service.

Writable state lives per user in `%LOCALAPPDATA%\aoostar-rs`
(`launcher.toml`, `logs\`, `runtime\display.state`, `runtime\uart.stuck`,
`runtime\sensors\`); Program Files keeps only immutable binaries/assets and
`launcher.default.toml`. On first run the launcher migrates an old A1
`<install_dir>\launcher.toml` (or `install.ps1` migrates it and old logs to
LocalAppData before replacing Program Files). If the helper service is missing,
stopped or outdated the app still runs in basic mode (LCD + system sensors,
no HwBridge sensors/UART PnP recovery) and logs clear diagnostics; the
privileged helper's startup guard refuses to run from a user-writable folder.

The portable `dist\` layout contains `aster-launcher.exe`, `install.ps1`,
`bin\aster-helper.exe`, `bin\aster-sysinfo.exe`, `bin\asterctl.exe`,
`hwbridge\` (including `HwBridge.exe`, config, native DLLs, licenses),
`cfg\`, `fonts\`, and `launcher.default.toml`. The Tauri frontend is embedded
in `aster-launcher.exe`, so no extra web assets are copied. `dist\` contains no
mutable `launcher.toml`/logs; `windows\package-dist.ps1` rebuilds it cleanly.

The UI writes theme, refresh time and display mode back to
`%LOCALAPPDATA%\aoostar-rs\launcher.toml` (comment-preserving), and hand edits
take effect after restarting `aster-launcher.exe`. Launcher/child logs are in
`%LOCALAPPDATA%\aoostar-rs\logs\` (`launcher.log`, `aster-sysinfo.log`,
`asterctl.log`); helper/HwBridge logs are in `%ProgramData%\aoostar-rs\logs\`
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
installation (including `install.ps1`, `bin\aster-helper.exe` and
`launcher.default.toml`) is written to `dist\`; quit a running
`aster-launcher.exe` first. Install it from an elevated PowerShell with
`.\dist\install.ps1`. The `asInvoker` manifest (no UAC at launch) is embedded
via `tauri-build` in `build.rs`; the helper service is what runs as LocalSystem.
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
