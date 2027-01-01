# aster-launcher (P2 Tauri v2 shell)

`aster-launcher` is now a Tauri v2 app (`tauri 2.13.x`, `tray-icon`, `image-png`,
`linux-ksni`) that owns the supervisor from `aster-launcher-core` and exposes
the control-panel window, tray icon and IPC surface.

## Architecture / state ownership

- `src/main.rs` — Tauri builder/event loop. Starts the supervisor in `setup`
  (config load/provision, child specs, `DisplayControl`, watcher threads,
  Windows power/job wiring), starts the background state-events thread,
  Linux SIGINT/SIGTERM handler, single-instance plugin and tray.
- `src/state.rs` — `LauncherState` managed state (paths/layout, shared specs,
  child handles, watcher join handles, display control, `quit`/`shutting_down`,
  current theme/refresh atomics, tray availability) and the serde `StateDto`
  plus validation/tail-log pure helpers.
- `src/commands.rs` — Tauri commands (`get_state`, `set_theme`,
  `set_refresh_time`, `set_display_mode`, `tail_log`, `open_logs_dir`,
  `quit_app`). Mutations validate, call `aster-launcher-core::actions`, and log
  failures; on success they emit `state-changed` too.
- `src/shutdown.rs` — one idempotent `start_shutdown`: `shutting_down.swap`
  guard, `quit = true`, `display.force_off()`, 2 s `QUIT_KILL_GRACE_SECS` grace,
  `kill_all`, join watcher threads, `app.exit(0)`. Runs on a background thread
  so the event loop is not frozen. Used by tray Quit, `quit_app`, Linux
  SIGINT/SIGTERM and the tray-less window-close fallback.
- `src/tray.rs` — Tauri tray icon; menu has only **Quit**; left click
  (`TrayIconEvent::Click` left button, `linux-ksni` on Linux) shows + focuses
  the hidden window. If tray creation fails the error is logged and the window
  is shown as fallback (closing it then runs shutdown).
- `ui/index.html` — tiny static verification page (P2): shows state via
  `get_state` + `state-changed`, buttons for theme/refresh/display, log tail,
  open logs folder, quit. P3 replaces it with the Svelte/Vite app and updates
  `frontendDist`.

Single-instance is owned solely by `tauri-plugin-single-instance` (Linux D-Bus
name `io.github.shine911.aoostar.SingleInstance`, Windows named mutex/window);
the old fs2/share-mode locks are gone. Activation shows/focuses the existing
window and a second launch exits before starting another supervisor.

Windows keeps the `requireAdministrator` manifest (`aster-launcher.manifest`)
and app icon (`aster-launcher.ico`) via `tauri-build`'s `WindowsAttributes`
(one resource file, no duplicate manifests).

## IPC JSON shape (snake_case, used by `get_state`, `set_*` and `state-changed`)

```json
{
  "version": "0.1.0",
  "platform": "linux",
  "theme": {
    "current": 0,
    "options": [
      { "index": 0, "label": "Default" },
      { "index": 1, "label": "Cyberpunk" },
      { "index": 2, "label": "Interstellar" },
      { "index": 3, "label": "Cartoon" }
    ]
  },
  "refresh": { "current": 5, "options": [2, 5, 10, 30] },
  "display": {
    "current": "on",
    "options": [
      { "index": 0, "value": "on", "label": "On" },
      { "index": 1, "value": "off", "label": "Off" },
      { "index": 2, "value": "follow", "label": "Follow screen state" }
    ]
  },
  "children": [
    { "name": "aster-sysinfo", "healthy": true },
    { "name": "asterctl", "healthy": true }
  ],
  "paths": { "config": "/home/user/.config/aoostar-rs/launcher.toml", "logs": "/home/user/.local/state/aoostar-rs/logs" },
  "config_exists": true
}
```

Commands:

| Command | Args | Result |
| --- | --- | --- |
| `get_state` | — | `StateDto` |
| `set_theme` | `{ theme: u16 }` | `StateDto` or error string |
| `set_refresh_time` | `{ secs: u16 }` | `StateDto` or error string |
| `set_display_mode` | `{ mode: "on" \| "off" \| "follow" }` | `StateDto` or error string |
| `tail_log` | `{ lines: u32 }` | `string[]` (max 200 lines, last 512 KiB scanned) |
| `open_logs_dir` | — | `null` or error string |
| `quit_app` | — | `null` (starts shared shutdown) |

Event: `state-changed` with the same `StateDto` payload, emitted every ~2s by
the background thread (which also refreshes `display.state` heartbeat) and
after successful `set_*` commands. On Linux `set_display_mode("follow")` is
accepted but normalized to `"on"` by core (matching prior tray behavior).

## Build (P2)

No Node/npm is required for the checked-in static page. Linux needs
`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `librsvg2-dev`, `pkg-config`,
`libudev-dev`, `libdbus-1-dev` (and a C compiler); `libayatana-appindicator3-dev`
is not needed with `linux-ksni`. Windows cross-check from Linux needs
`x86_64-pc-windows-msvc` target and `llvm-rc` on `PATH`.

```sh
cargo build -p aster-launcher
cargo test --workspace
cargo check -p aster-launcher --target x86_64-pc-windows-msvc
```
