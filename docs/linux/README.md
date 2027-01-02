# AOOSTAR LCD on KDE Plasma

The Linux launcher supports KDE Plasma 5 and 6 on both X11 and Wayland. It
starts `aster-sysinfo` and `asterctl` as a per-user tray application with a
Tauri v2 control window; it does not install or enable an autostart service.
Install the DEB or RPM, then launch “AOOSTAR LCD” from the KDE application
launcher (or run `/usr/bin/aster-launcher`). No root shell is required.

Runtime requirements are a desktop with **WebKitGTK 4.1** and GTK3 (Debian 12+,
Ubuntu 22.04+, Fedora 40+, Arch with `webkit2gtk-4.1`). The tray uses
`linux-ksni` over the session D-Bus, so `libayatana-appindicator` is not
required. Run the launcher inside a normal desktop session (with
`DBUS_SESSION_BUS_ADDRESS`), not from a bare console.

## Build and install

On a Debian-like development system, install Rust (1.92+), **Node.js 20+ and
npm**, `pkg-config`, `libudev-dev`, `libdbus-1-dev`, `libwebkit2gtk-4.1-dev`,
`libgtk-3-dev`, `librsvg2-dev`, `dpkg-dev`, `desktop-file-utils`,
`cargo-deb`, and `cargo-generate-rpm`. Then run `./linux/package.sh all`:
the script builds the Svelte/Vite UI (`npm ci && npm run build` in
`crates/aster-launcher/ui`) and then builds the release binaries and both
packages into `dist-linux/`. The WSL helper can build both packages in its
Debian container with `./build-from-wsl.sh linux-packages` (it builds the
frontend on the host first). GitHub releases publish both versioned packages
directly; the Linux tarball is no longer produced.

The produced packages declare their runtime dependencies:

- **DEB**: `$auto` (library sonames detected by `dpkg-shlibdeps`) plus
  `libwebkit2gtk-4.1-0` and `libgtk-3-0`.
- **RPM** (Fedora 40+ / RHEL-family with WebKitGTK 4.1): `webkit2gtk4.1`,
  `javascriptcoregtk4.1`, `libsoup3`, `gtk3`, `glib2`, `dbus-libs`.
- **Arch PKGBUILD**: `webkit2gtk-4.1`, `gtk3`, `libsoup3`, plus the existing
  `libdbus-1.so`, `libgcc_s.so`, `libudev.so`; makedepends include `nodejs`
  and `npm` (the build runs `npm ci && npm run build`).

The package installs immutable assets in `/usr/share/aoostar-rs`, child
executables in `/usr/lib/aoostar-rs`, the launcher at `/usr/bin/aster-launcher`,
and a KDE/freedesktop desktop entry and hicolor icon. The Tauri frontend is
embedded in `aster-launcher`, so no separate web asset directory is installed.
It also installs a udev rule for USB ID `0416:90a1`; unplug and reconnect the
LCD after installation so the rule applies. If access is still denied, check
that the session has a working `uaccess` seat and inspect `/dev/tty*`
permissions.

## Tray and control window

- **First run** shows the control window with a three-step onboarding flow
  (Welcome animation → Quick tour → Ready; Windows-only Setup is skipped and
  there are no helper-service/PawnIO references). Completion is persisted in
  `$XDG_STATE_HOME/aoostar-rs/ui-state.json`
  (`{"onboarding_version":1,"onboarding_completed":true}`); after that the
  window starts hidden.
- **Left-click the tray icon** shows/focuses the AOOSTAR LCD control window
  (hidden at startup once onboarding is completed). A second launch of
  `aster-launcher` also focuses the existing window via the Tauri
  single-instance D-Bus activation instead of starting another supervisor.
  Closing the window during onboarding hides it to the tray without losing
  onboarding; reopening shows it again until completed.
- **Right-click the tray icon** shows a menu with only **Quit**.
- **Closing the window** hides it to the tray; the supervisor, heartbeat and
  child processes keep running. Tray Quit, the window's confirmed Quit button
  and SIGINT/SIGTERM all use the same shutdown path (blank the LCD, grace
  period, kill children, join watchers, exit).

The fixed 920×660 control window shows the first-run onboarding when
applicable and otherwise has three tabs
([screenshots](../../README.md#screenshots)): **Home** (four theme preview
cards — selection is preview only until **Save** — refresh interval 2/5/10/30 s,
display mode, and staged Save/Discard changes), **Logs** (child status tiles,
**Open logs folder**, a neutral **No helper service needed on this platform**
note in Diagnostics, and an internally scrolling launcher log tail
auto-refreshed while visible), and **About** (authors, license/source links,
**Replay welcome & tour** to reopen onboarding, and a confirmed **Quit
application** button). Changes are persisted to `launcher.toml` and applied by
restarting the affected child as needed. “Follow
screen state” is only meaningful on Windows; on Linux selecting it is logged
and applied as **On** (the previous tray did not offer Follow). If Plasma hides
the tray icon, open the system tray settings and move AOOSTAR LCD to the
visible or expanded area.

Monitor3's CPU, memory, and GPU temperatures plus network speed/address use
stable Linux aliases selected from the active local interface. CPU and RAM
percentages are mapped to the corresponding `aster-sysinfo` usage labels. The
temperature aliases are value-only so Monitor3's own degree symbols are not
duplicated; generic `temperature_*#unit` sensors remain available. GPU
utilization is shown when the kernel exposes a DRM `gpu_busy_percent` attribute
and is otherwise omitted without inventing a value.

Per-user paths follow XDG (with safe fallbacks): configuration is in
`$XDG_CONFIG_HOME/aoostar-rs/launcher.toml` (provisioned from
`/usr/share/aoostar-rs/launcher.default.toml` on first run), onboarding state
in `$XDG_STATE_HOME/aoostar-rs/ui-state.json` (missing/corrupt state means
onboarding not completed; parse errors are logged), logs in
`$XDG_STATE_HOME/aoostar-rs/logs/`, and the heartbeat/display state, UART
marker, and sensor directory in `$XDG_RUNTIME_DIR/aoostar-rs/`. `AOOSTAR_*_DIR`
environment overrides are available for development and tests. The launcher
creates all writable directories and never writes under `/usr`.

## Troubleshooting and uninstall

Read `launcher.log`, `asterctl.log`, and `aster-sysinfo.log` in the state logs
directory (a log past 5 MB is moved to `<name>.log.1`). If the launcher dies,
`aster-sysinfo` receives SIGTERM with it, while `asterctl` blanks the LCD and
exits on its own once the heartbeat goes stale. A second launch is harmless: it
focuses the existing control window without starting duplicate children. Quit
from the tray or window before replacing binaries. To remove, use the package
manager (`sudo apt remove aoostar-rs` or `sudo rpm -e aoostar-rs`), then
optionally remove the user directories above. Replug the LCD after uninstall if
another driver should claim its UART.

If the control window renders blank on NVIDIA/Wayland, try
`WEBKIT_DISABLE_DMABUF_RENDERER=1 aster-launcher` (or
`WEBKIT_DISABLE_COMPOSITING_MODE=1`). A missing session D-Bus prevents both
the ksni tray and single-instance activation; run from a normal Plasma
session.
