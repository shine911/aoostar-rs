# AOOSTAR LCD setup guide

[![Git](https://img.shields.io/github/last-commit/shine911/aoostar-rs?label=git)](https://github.com/shine911/aoostar-rs/commits)
[![Build](https://github.com/shine911/aoostar-rs/actions/workflows/build.yml/badge.svg)](https://github.com/shine911/aoostar-rs/actions/workflows/build.yml)
[![Version](https://img.shields.io/github/v/release/shine911/aoostar-rs?label=version)](https://github.com/shine911/aoostar-rs/releases)

This project controls the secondary LCD in the AOOSTAR WTR MAX and GEM12+ PRO.
It is a fork of the original [zehnm/aoostar-rs](https://github.com/zehnm/aoostar-rs).

> **Hardware warning:** this protocol is reverse engineered. Use it at your own
> risk; a failed display update may require a power cycle.

## Choose an installation method

| Platform | Download or install | Start command |
| --- | --- | --- |
| Windows 10/11 x64 | `*-windows-x64.zip` from Releases | `aster-launcher.exe` |
| Debian/Ubuntu | `.deb` from Releases | `aster-launcher` |
| Fedora/RHEL-family | `.rpm` from Releases | `aster-launcher` |
| Arch Linux | Build `linux/PKGBUILD` | `aster-launcher` |

On Linux, the launcher is a KDE Plasma 5/6 tray application with a Tauri v2
control window. It works on X11 and Wayland and does not install an autostart
service.

## Using the launcher

`aster-launcher` keeps a tray icon and a control window:

- **Left-click the tray icon** to show/focus the AOOSTAR LCD window (the window
  is hidden at startup; launching the app a second time also focuses the
  existing window instead of starting a second supervisor).
- **Right-click the tray icon** opens a menu containing only **Quit**.
- **Closing the window** hides it to the tray; the supervisor and child
  processes keep running. On Windows the app stays elevated the whole time.
- The control window is a fixed 920×660 non-resizable window with three tabs
  (header and tab bar stay visible; only the Logs viewer scrolls internally):
  - **Home** — **Themes** (four preview cards: Default, Cyberpunk, Interstellar,
    Cartoon; selecting a card is a preview only until you click **Save**),
    **Refresh interval** (2/5/10/30 seconds), **Display** (On / Off / Follow
    screen state; Follow mirrors the main screen's power state on Windows; on
    Linux it is accepted but treated as On), and the bottom **Discard changes**
    / **Save changes** bar. Save applies only the changed settings (persisting
    them to `launcher.toml` and restarting the affected child), with
    success/error feedback; errors refresh the UI from real backend state.
  - **Logs** — child process health tiles (name + Running/Unhealthy, whatever
    children the backend reports) with **Open logs folder**, and the
    **Launcher log** tail (last 200 lines, auto-refreshed while the window is
    visible, scrolling internally and following the newest lines).
  - **About** — authors and contributors (zehnm, shine911, Modhack) with
    bundled GitHub avatars, dual license **MIT OR Apache-2.0**, source code
    links that open in the default browser, and a confirmed **Quit
    application** button.
  - The header shows the child-status pill followed by the app version badge
    (`v0.7.1`, or `dev-channel` when no version is reported).
  - Dark/light theme following the system preference, localized in English
    and Vietnamese (chosen from the system locale; see
    [crates/aster-launcher/README.md](crates/aster-launcher/README.md)).

Tray **Quit** and the About tab's **Quit application** button run the same
shutdown: blank the LCD, wait briefly for `asterctl` to apply it, stop the
child processes, join their watchers and exit. If the tray icon cannot be
created, the window is shown as a fallback instead of leaving an invisible
process.

## Windows

1. Download the latest `aoostar-rs-*-windows-x64.zip` from
   [Releases](https://github.com/shine911/aoostar-rs/releases) and extract it.
2. Move the extracted files to an Administrator-writable directory such as
   `C:\Program Files\AOOSTAR LCD`. Do not run it from a user-writable folder:
   the launcher and its children run elevated.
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
5. Start `aster-launcher.exe` and approve the Administrator prompt. Left-click
   the tray icon to open the control window; use the tray menu or window
   button to quit.

The portable `dist\` layout is unchanged: `aster-launcher.exe` at the root,
`bin\aster-sysinfo.exe`, `bin\asterctl.exe`, `hwbridge\` (including
`HwBridge.exe`, config, native DLLs, licenses), `cfg\`, `fonts\`, and
`launcher.toml`. The Tauri frontend is embedded in `aster-launcher.exe`, so no
extra web assets are copied. Re-running `windows\package-dist.ps1` preserves
an existing `dist\launcher.toml` and `dist\logs\`.

The UI writes theme, refresh time and display mode back to `dist\launcher.toml`
(comment-preserving), and hand edits take effect after restarting
`aster-launcher.exe`. Logs are in `logs\` (`launcher.log`, `aster-sysinfo.log`,
`asterctl.log`, `hwbridge.log`). A single elevated instance is enforced; a
second launch focuses the existing window.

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
installation is written to `dist\`; quit a running `aster-launcher.exe` first.
The `requireAdministrator` manifest is embedded via `tauri-build` in
`build.rs`.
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
