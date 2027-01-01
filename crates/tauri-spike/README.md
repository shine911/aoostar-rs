# tauri-spike — P0 feasibility prototype

Throwaway Tauri v2 prototype validating the planned replacement of the
`tray-item` tray menu in `aster-launcher` with a Tauri v2 + Svelte/TS UI.

It is deliberately **not** a workspace member (`exclude`d in the root
`Cargo.toml`) so adding Tauri's webkit2gtk/gtk build dependencies does not
affect existing builds, packaging, or CI. Nothing in `aster-launcher` is
imported or changed.

## What it validates

- Tauri v2 stable (`tauri 2.13.1`, `tauri-plugin-single-instance 2.5.5`) with
  tray features `tray-icon`, `image-png`, and **`linux-ksni`** (ksni 0.3.9,
  D-Bus StatusNotifierItem backend).
- Main window created hidden at startup (`visible: false`).
- Tray icon with a menu containing **only "Quit"**.
- Left-click tray emits `TrayIconEvent::Click { button: MouseButton::Left,
  button_state: Up, .. }` and unminimizes/shows/focuses the main window.
- Right-click menu "Quit" runs a stub shutdown callback (`did_quit`) before
  `app.exit(0)`.
- Closing the window (`WindowEvent::CloseRequested`) calls
  `api.prevent_close()` + `window.hide()`; the process stays alive, and a
  later tray left-click shows the same window again.
- Relaunching the binary while the first instance is running focuses/shows
  the existing window via `tauri-plugin-single-instance`; the second process
  exits 0.
- Stub shutdown state (`LauncherState { quit: Arc<AtomicBool>,
  shutting_down: Arc<AtomicBool>, ... }`) is held as Tauri managed state,
  modelling how the real `aster-launcher` watcher/display state would be
  owned by the Tauri app.

Logging goes to stderr and to the file named by `ASTER_SPIKE_LOG` (default
`/tmp/aster-tauri-spike.log`). `ASTER_SPIKE_GRACE_MS` overrides the stub
shutdown grace delay (default 300 ms; the real launcher uses
`QUIT_KILL_GRACE_SECS = 2`).

## Build prerequisites (Linux)

- Rust >= **1.92** (Tauri 2.13's MSRV; tested with 1.101.0). Note the
  workspace is still at `rust-version = "1.88"`; adopting Tauri requires
  raising the workspace MSRV to >= 1.92.
- A C compiler/linker and `pkg-config`.
- Debian/Ubuntu packages:
  ```sh
  sudo apt-get install -y build-essential pkg-config \
      libwebkit2gtk-4.1-dev libgtk-3-dev
  ```
  `libwebkit2gtk-4.1-dev` transitively pulls the other dev packages needed
  by the Rust `-sys` crates (`libsoup-3.0-dev`,
  `libjavascriptcoregtk-4.1-dev`, `libglib2.0-dev`, `libcairo2-dev`,
  `libpango1.0-dev`, `libgdk-pixbuf-2.0-dev`, `libatk1.0-dev`,
  `libharfbuzz-dev`, etc.).
- **`libayatana-appindicator3-dev` is NOT needed** with `linux-ksni`:
  `tauri`'s `tray-icon` dependency still enables its `libappindicator`
  Cargo feature, so the Rust `libappindicator` crate compiles, but
  `tray-icon` selects its `ksni` platform module (`cfg(feature = "ksni")`),
  and `libappindicator-sys` loads `libayatana-appindicator3.so.1` with
  `dlopen` at runtime only. `readelf -d` on the resulting binary has no
  `libayatana-appindicator3` / `libappindicator3` `NEEDED` entry.
- `librsvg2-dev` is not needed for this minimal build (no crate probes it);
  Tauri's generic Debian docs include it for icon/bundle tooling.
- No Node/npm/`@tauri-apps/cli` is required for P0: the UI is a static
  `ui/index.html` embedded by `tauri-build`/`generate_context!`. The host had
  Node v24.22.1 and npm 11.19.1 available for the later Svelte phase.

## Build and run

```sh
cd crates/tauri-spike
cargo build --release
./target/release/tauri-spike
```

Requires a desktop session with a session D-Bus (ksni tray + single-instance
plugin use it). `cargo fmt --manifest-path crates/tauri-spike/Cargo.toml -- --check`
checks formatting of the excluded crate.

### Windows cross-check (type-check only, from WSL/Linux)

```sh
rustup target add x86_64-pc-windows-msvc
export PATH="$HOME/.cargo/bin:/usr/lib/llvm-19/bin:$PATH" # llvm-rc for tauri-winres
cargo check --manifest-path crates/tauri-spike/Cargo.toml --target x86_64-pc-windows-msvc
```

- `crates/tauri-spike/icons/icon.ico` is required by `tauri-build` for the
  Windows resource file (copied from `crates/aster-launcher/aster-launcher.ico`).
- `llvm-rc` must be on `PATH` (owner `tauri-winres`); on this host it is at
  `/usr/lib/llvm-19/bin/llvm-rc`.
- `cargo check` passes; no Windows linker or GUI run was attempted. The
  `linux-ksni` feature is safely ignored on Windows.

## WSL2 build/run environment used for verification

This dev host had no root/sudo and no system dev packages, so Debian 13
(trixie) packages were downloaded with `apt-get download` and extracted into
`/tmp/sysroot` (`dpkg-deb -x`), and cargo was run with:

```sh
export PKG_CONFIG_SYSROOT_DIR=/tmp/sysroot
export PKG_CONFIG_PATH=/tmp/sysroot/usr/lib/x86_64-linux-gnu/pkgconfig:/tmp/sysroot/usr/share/pkgconfig:/tmp/sysroot/usr/lib/pkgconfig
export RUSTFLAGS="-L /tmp/sysroot/usr/lib/x86_64-linux-gnu -C link-arg=-Wl,-rpath-link,/tmp/sysroot/usr/lib/x86_64-linux-gnu"
```

At run time the sysroot lib directory was bind-mounted over
`/usr/lib/x86_64-linux-gnu` inside an unprivileged user+mount namespace
(`unshare -Ur -m`), and the app was run under `dbus-run-session`.
WebKitGTK's helper processes are spawned from
`/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/`, so they must be reachable at
that path.

## Verification results on this host (WSL2 + WSLg, no KDE Plasma)

**Environment caveat:** this machine is WSL2 Debian 13 with WSLg 1.0.79
(Weston Wayland compositor + XWayland at `DISPLAY=:0`,
`WAYLAND_DISPLAY=wayland-0`, `XDG_SESSION_TYPE` unset). There is **no KDE
Plasma session** (`plasmashell`/`ksmserver` absent) and no
`org.kde.StatusNotifierWatcher` on the default session bus, so the visual
Plasma system tray and real mouse right-click could not be observed.
Instead, the full StatusNotifierItem/DBusMenu protocol was exercised against
a small mock `org.kde.StatusNotifierWatcher` on a private session bus:

| Check | Result |
| --- | --- |
| `linux-ksni` tray setup | `TrayIcon` built; app calls `RegisterStatusNotifierItem("org.kde.StatusNotifierItem-<pid>-1")` on `org.kde.StatusNotifierWatcher` |
| Left click tray | `busctl call <item> /StatusNotifierItem org.kde.StatusNotifierItem Activate ii 0 0` -> `TrayIconEvent::Click { button: Left, button_state: Up, .. }`; window `show`/`set_focus`; X11 `map_state=IsViewable`, `window: focused=true` |
| Right-click menu content | `com.canonical.dbusmenu.GetLayout(0, -1, [])` returns root with exactly one child: item id 1, `label="Quit"` |
| Menu Quit | `com.canonical.dbusmenu.Event(1, "clicked", variant 0, 0)` -> `menu event id=quit` -> `did_quit` start/complete -> `app.exit(0)` -> `RunEvent::ExitRequested`/`Exit`, exit code 0 |
| Close window | `WM_DELETE_WINDOW` -> `CloseRequested -> prevent_close + hide`; process alive, window `IsUnmapped` |
| Tray click after hide | same window becomes `IsViewable` again (`focused=true`) |
| Single instance | second launch while hidden exits 0; first instance logs `single-instance: secondary launch ...` and shows/focuses its existing window (`IsViewable`) |
| Native Wayland (`GDK_BACKEND=wayland`) | starts and handles Activate/show/focus; WebKitWebProcess + WebKitNetworkProcess healthy |
| X11/XWayland (`GDK_BACKEND=x11`) | all checks above |
| Windows check | `cargo check --target x86_64-pc-windows-msvc` passes (with `llvm-rc` on `PATH`); no GUI run |

Final dependency resolution: `tauri 2.13.1`, `tauri-plugin-single-instance
2.5.5`, `ksni 0.3.9`, `zbus 5.19.3`, locked in
`crates/tauri-spike/Cargo.lock`.

**Binary size:** `tauri-spike` release (workspace-equivalent profile: `lto =
"fat"`, `codegen-units = 1`, `strip = "symbols"`) is **9,444,952 bytes
(9.1 MiB)** stripped, ELF 64-bit PIE, dynamically linked against system
GTK 3 / WebKitGTK 4.1 / libsoup 3 / JavaScriptCoreGTK 4.1 (`readelf -d`
`NEEDED`; no appindicator/ayatana entry). Release build took ~2m03s on 8
vCPUs. The unstripped debug binary is ~250 MB and not representative.

Notes/quirks observed:

- Harmless warning on WSLg when no accessibility bus is running:
  `dbind-WARNING **: AT-SPI: Error retrieving accessibility bus address: ... org.a11y.Bus`.
- WebKitGTK 2.54.5 rendered/started both on X11 and Wayland here without
  `WEBKIT_DISABLE_COMPOSITING_MODE=1` or `WEBKIT_DISABLE_DMABUF_RENDERER=1`.
  On NVIDIA + Wayland setups where a blank window is reported, the usual
  WebKitGTK workarounds are `WEBKIT_DISABLE_DMABUF_RENDERER=1` /
  `WEBKIT_DISABLE_COMPOSITING_MODE=1` (not needed on this WSLg host).
- Without a session D-Bus, ksni tray creation fails and the `setup` hook
  error aborts the app (panic through `.expect`); real integration must
  preserve the existing never-panic behaviour and run shutdown before
  exiting if the tray cannot be created.
- Build environment gotcha: when this crate was temporarily a workspace
  member inheriting `rust-version = "1.88"`, Cargo's MSRV-aware resolver
  picked old `zbus 5.12.0` with new `zbus_macros 5.19.3`, which does not
  compile (`DispatchResult2` missing). Setting the spike's
  `rust-version = "1.92"` (or raising the workspace MSRV when integrating)
  resolves matching `zbus 5.19.3`; keep the lockfile consistent.

## Integration notes (P0 recommendation)

`did_quit()` is the stub of the existing post-`tray::run` shutdown sequence in
`crates/aster-launcher/src/main.rs`: set `quit` + `shutting_down`, call
`display.force_off()` (blank LCD), sleep `QUIT_KILL_GRACE_SECS` (2 s) so
`asterctl` applies the off state, `process::kill_all(&handles)`, join the
watcher threads, then exit. The Tauri spike shows the calls are hostable:

- Spawn watchers and keep `Arc<AtomicBool>` `quit`/`shutting_down`,
  `Arc<Mutex<Vec<ChildSpec>>>` `specs`, `DisplayControl`, child handles and
  `JoinHandle`s in Tauri managed state (`app.manage(...)`). `Arc<AtomicBool>`
  and `Arc<Mutex<_>>` are `Send + Sync`, so watcher threads and Tauri
  callbacks can share them exactly as today.
- Replace the blocking `tray::run` / `tray::run_linux` loops with Tauri's
  `TrayIconBuilder` + `on_menu_event` / `on_tray_icon_event`; the current
  2 s status-refresh/heartbeat loop must move to a background thread or Tauri
  timer (keep calling `display.heartbeat()`), since `tray::run` can no
  longer block the main thread — Tauri owns the GTK/Wayland event loop.
- Keep shutdown in Rust, not in JS settings commands: call the core shutdown
  function from the Quit menu callback (and signal handling), then
  `app.exit(0)`. Hide the window immediately if the 2 s grace sleep would
  freeze the UI (run the grace/kill/join on a worker thread and call
  `app.exit(0)` after). `app.exit(0)` emits `RunEvent::ExitRequested` then
  `Exit`; if other exit paths are added, gate them on
  `shutting_down`.
- `signal_hook` currently only sets `quit`, relying on the tray loop polling
  it. With Tauri's event loop nothing polls it: bridge SIGINT/SIGTERM to the
  same shutdown callback (e.g. a thread calling
  `app_handle.run_on_main_thread` / `exit`) and join watchers there.
- Single-instance: the existing `.launcher.lock` (Windows share-mode lock)
  and Linux `fs2` lock duplicate what `tauri-plugin-single-instance` does.
  Use the plugin's callback to show/focus the window, and remove or order
  the old lock consistently so a second launch reaches the plugin callback
  instead of exiting early. On Linux the plugin owns a D-Bus name derived
  from the bundle identifier (`io.github.shine911.aoostar.spike.SingleInstance`
  here) and requires a session bus. Do not register the plugin *after* a
  lock that rejects the second process.
- Privilege model is unchanged: Windows keeps the whole elevated exe
  (`requireAdministrator` manifest must also be embedded in the Tauri exe —
  Tauri build uses `icons/icon.ico`/Windows resources similarly to the
  existing `winresource` build step); Linux stays normal-user + udev
  `uaccess`, with ksni/session D-Bus working as the user.
- Keep `launcher.toml` parsing and comment-preserving writes in the Rust
  core (reuse `config.rs` or extract `aster-launcher-core` later); expose
  settings/state/log-tail over Tauri commands. No behavioral change is
  required for `launcher.toml`.
- `linux-ksni` limitation confirmed by Tauri docs/source: Linux ksni emits
  only `TrayIconEvent::Click` (Left/Middle, `button_state = Up`); right-click
  opens the D-Bus menu and is not emitted as a click event; no
  double-click/move/enter/leave events. That is exactly what the approved UI
  needs (left click opens window, right-click menu = Quit).
