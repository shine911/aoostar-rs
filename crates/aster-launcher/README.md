# aster-launcher (Tauri v2 shell + Svelte 5 UI)

`aster-launcher` is a Tauri v2 app (`tauri 2.13.x`, `tray-icon`, `image-png`,
`linux-ksni`) that owns the supervisor from `aster-launcher-core` and exposes
the control-panel window, tray icon and IPC surface. The P3 frontend is a
Svelte 5 + TypeScript + Vite app in `ui/`; the P2 static verification page was
replaced.

## Rust architecture / state ownership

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

Single-instance is owned solely by `tauri-plugin-single-instance` (Linux D-Bus
name `io.github.shine911.aoostar.SingleInstance`, Windows named mutex/window);
the old fs2/share-mode locks are gone. Activation shows/focuses the existing
window and a second launch exits before starting another supervisor.

Windows keeps the `requireAdministrator` manifest (`aster-launcher.manifest`)
and app icon (`aster-launcher.ico`) via `tauri-build`'s `WindowsAttributes`
(one resource file, no duplicate manifests). The manifest must keep the
`Microsoft.Windows.Common-Controls` version `6.0.0.0` dependency alongside
`requireAdministrator`: Tauri/muda imports `TaskDialogIndirect`, which only
exists in ComCtl32 v6 (`tauri-build`'s default manifest includes it; dropping
it causes "Entry Point Not Found: TaskDialogIndirect" at launch).

## Frontend (Svelte 5 + TypeScript + Vite)

```
ui/
  package.json / package-lock.json   Node engines >=20; scripts dev/build/check/verify:i18n
  vite.config.ts / svelte.config.js / tsconfig.json
  index.html                         Vite entry
  scripts/check-i18n.mjs             key parity + literal usage check (part of npm run check)
  src/main.ts                        mounts App, initializes locale/title
  src/App.svelte                     applied/draft state, save/reset/error logic, log timer
  src/app.css                        design tokens (dark + light prefers-color-scheme), layout
  src/lib/api.ts                     typed invoke/listen wrappers
  src/lib/types.ts                   StateDto / Draft / command result types
  src/lib/labels.ts                  localized theme/display label helpers + backend fallback
  src/lib/i18n/                      en.json, vi.json, index.ts (locale store + $t helper)
  src/lib/components/                Header, ThemesSection, RefreshSection, DisplaySection,
                                     DiagnosticsSection, Toast, ConfirmDialog
  src/assets/themes/theme_{0..3}.jpg 480x270 bundled theme thumbnails
  preview.png / preview-dark.png     rendered UI screenshots (light/dark) captured on WSLg X11 (900x640)
```

- **Window**: default 900x640, min 720x560, resizable (`tauri.conf.json`).
  `src/app.css` defines CSS variables for dark and light themes via
  `prefers-color-scheme` + `color-scheme`, system font stack, subtle
  transitions, and a `prefers-reduced-motion` override. No remote fonts or
  CDNs; all assets are bundled by Vite.
- **Draft / dirty behaviour**: `applied` comes from `get_state` and
  `state-changed`. `draft` tracks theme/refresh/display radio selections and
  only diverges on user edits. A clean draft follows incoming applied state; a
  dirty draft is preserved when `state-changed` arrives, while the applied
  baseline updates underneath (so Save only sends the remaining differences
  and Reset snaps to the latest applied state). **Save** issues only changed
  `set_theme` / `set_refresh_time` / `set_display_mode` calls; success updates
  applied+draft and shows a success toast; failure shows an error toast and
  calls `get_state` to reset the UI to backend reality (also handling a partial
  save). **Discard changes** resets draft to applied and is disabled when
  clean/saving. Closing/hiding the window does not block or destroy the
  webview, so an unsaved draft remains when the window is reopened from the
  tray; `state-changed` continues to update the applied baseline.
- **Diagnostics**: child health list, config path, `open_logs_dir` button, and
  a raw log viewer (`tail_log(200)`) with manual refresh and auto-refresh every
  4 s while `document.visibilityState` is visible (paused when hidden). Command
  errors are caught and surfaced as toasts or inline messages, never unhandled
  rejections.
- **Quit**: the footer Quit button opens a localized confirmation dialog and
  then invokes `quit_app` (tray Quit remains the primary path); both use the
  same idempotent backend shutdown.
- **Theme thumbnails**: `theme_0.jpg`..`theme_3.jpg` are 480x270 JPEGs
  (15-20 KB each) generated from the repo LCD assets
  `cfg/default_{1..4}_index.jpg` with a blurred background fill, e.g.:
  ```sh
  ffmpeg -i cfg/default_1_index.jpg -filter_complex \
    "[0:v]split[bg][fg];[bg]scale=480:270:force_original_aspect_ratio=increase,crop=480:270,boxblur=12:1[bg];[fg]scale=480:-1[fg];[bg][fg]overlay=(W-w)/2:(H-h)/2" \
    -frames:v 1 crates/aster-launcher/ui/src/assets/themes/theme_0.jpg
  ```
  Replace them later by overwriting the same four filenames with 16:9 images
  (keep each under ~150 KB to stay light). They are statically imported in
  `ThemesSection.svelte` and bundled/hash-named by Vite.

### i18n

- `src/lib/i18n/en.json` and `vi.json` are nested JSON with **identical key
  sets** (60 keys): `header.*`, `themes.0`..`themes.3`, `refresh.*`,
  `display.modes.{on,off,follow}.{name,description}`, `actions.*`,
  `diagnostics.*`, `footer.*`, `toast.*`, `errors.*`. All visible UI copy goes
  through `$t(key, params?)` except raw log lines, child process names and
  paths/brand version.
- Locale selection: `localStorage["aster-launcher.locale"]` (`en`/`vi`) if
  present, otherwise `navigator.language` starting with `vi` selects `vi`,
  else `en`. There is no language-switcher UI in the MVP; calling
  `setLocale('en' | 'vi')` from `lib/i18n` persists the choice and updates
  `<html lang>`. Interpolation supports `{name}`, `{seconds}`, `{error}` etc.;
  missing keys fall back to English then the key itself; theme labels fall back
  to the backend-provided label.
- `npm run verify:i18n` (also run first by `npm run check`) verifies en/vi key
  parity, non-empty strings, dynamic theme/display keys, and literal `$t` /
  `translate` usages in `src/`. It currently reports **60 keys** in both files
  with identical key sets.

### Build / check / dev

Prerequisites: Node **>=20** + npm (engines enforced in `package.json`; tested
with Node 24/npm 11), and Linux Tauri deps `libwebkit2gtk-4.1-dev`,
`libgtk-3-dev`, `librsvg2-dev`, `pkg-config`, `libudev-dev`, `libdbus-1-dev`,
C compiler. `libayatana-appindicator3-dev` is not needed with `linux-ksni`.
Windows cross-check from Linux needs `x86_64-pc-windows-msvc` and `llvm-rc`.

```sh
cd crates/aster-launcher/ui
npm ci
npm run check      # verify:i18n + svelte-check --tsconfig ./tsconfig.json
npm run build      # writes ui/dist (gitignored; not committed)
```

Plain `cargo` commands embed `ui/dist` through the default
`custom-protocol` feature in `crates/aster-launcher/Cargo.toml`, so the
frontend must be built first (clean checkout / CI):

```sh
# from crates/aster-launcher
npm --prefix ui ci && npm --prefix ui run check && npm --prefix ui run build
cargo build -p aster-launcher          # embeds ui/dist, no dev server needed
cargo test --workspace
cargo check -p aster-launcher --target x86_64-pc-windows-msvc
```

Optional live dev with Tauri CLI (`cargo install tauri-cli --version "^2"`):
`cargo tauri dev` from `crates/aster-launcher`. `tauri.conf.json` sets
`beforeDevCommand` (runs `npm run dev` in `ui/`, Vite on port 1420) with
`devUrl: "http://localhost:1420"`, and `beforeBuildCommand` (runs
`npm run build` in `ui/`); the Tauri CLI automatically strips the
`custom-protocol` feature in dev mode, while plain cargo builds keep it and
serve the bundled `ui/dist`. `ui/dist/` and `ui/node_modules/` are gitignored
(CI and the WSL helper build them via `npm ci && npm run build`).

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

Commands (typed wrappers in `ui/src/lib/api.ts`):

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
Capability `capabilities/default.json` grants `core:default` to the `main`
window (enough for invoke + `event.listen`), verified in P2/P3.

## Packaging notes (P4)

### Windows

- **WebView2 Runtime**: Tauri requires the Microsoft Edge WebView2 Runtime
  (Evergreen). Windows 11 and up-to-date Windows 10 preinstall it. At startup
  `src/webview2.rs` checks the per-machine/per-user EdgeUpdate client registry
  keys (`{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}` `pv` value); if missing it
  shows a native `MessageBoxW` with the download URL
  (<https://developer.microsoft.com/microsoft-edge/webview2/>) and the process
  exits with code 1 before Tauri starts. The fixed-version runtime is not
  bundled (~150 MB+ tradeoff); the shared Evergreen runtime is updated by
  Microsoft and smaller to distribute.
- `windows/package-dist.ps1` checks that `ui/dist/index.html` exists, keeps the
  portable layout (`aster-launcher.exe`, `bin\`, `hwbridge\`, `cfg\`, `fonts\`,
  `launcher.toml`) and preserves an existing `launcher.toml`/`logs\`. The Tauri
  frontend is embedded in `aster-launcher.exe`, so no web assets are copied.
  `requireAdministrator` remains embedded via `build.rs` (`tauri-build`
  `WindowsAttributes` with `aster-launcher.manifest` + `aster-launcher.ico`).
- `release-windows.yml` (and `build.yml`) set up Node 24, run `npm ci` /
  `npm run build` in `crates/aster-launcher/ui` before cargo; the Windows
  build/package scripts still need manual verification on real Windows (see
  QA checklist below).

### Linux

- Actual linked release-binary `DT_NEEDED` libraries: `libwebkit2gtk-4.1.so.0`,
  `libgtk-3.so.0`, `libsoup-3.0.so.0`, `libjavascriptcoregtk-4.1.so.0`,
  `libgdk-3`, `libgdk_pixbuf-2.0`, `libcairo`, `libgio/glib/gobject`,
  `libdbus-1`, `libgcc_s`, `libm`, `libc`. No appindicator/ayatana SONAME.
- **DEB** (`crates/aster-launcher/Cargo.toml`): `depends = "$auto,
  libwebkit2gtk-4.1-0, libgtk-3-0"`; `$auto` picks up the remaining sonames.
  Tested target: Debian 12+/Ubuntu 22.04+ (glibc >= 2.35 as built on the CI
  `ubuntu-22.04` image).
- **RPM** (Fedora 40+ / RHEL-family with WebKitGTK 4.1): explicit
  `[package.metadata.generate-rpm.requires]` for `webkit2gtk4.1`,
  `javascriptcoregtk4.1`, `libsoup3`, `gtk3`, `glib2`, `dbus-libs` (RPM family
  package names; `cargo-generate-rpm` does not auto-detect sonames).
- **Arch `linux/PKGBUILD`**: `depends = webkit2gtk-4.1, gtk3, libsoup3,
  libdbus-1.so, libgcc_s.so, libudev.so`; `makedepends` adds `nodejs`, `npm`;
  `build()` runs `npm ci && npm run build` in `ui/` before cargo.
- `linux/package.sh` runs `npm ci && npm run build` whenever npm is available
  (the WSL helper prebuilds the UI on the host and reuses `ui/dist` in the
  container which has no Node). `ui/dist` and `node_modules` remain
  gitignored; every binary-producing path builds the frontend first.
- `build-from-wsl.sh` builds/checks the frontend on the host before
  `cargo`/container work.

## Manual QA checklist (real desktop, not run in WSL2/WSLg CI)

The P3 behavior was verified on WSL2/WSLg X11 with a mock StatusNotifierWatcher
and a temporary debug eval harness (no KDE Plasma, no Windows). Before
releasing, verify manually:

**KDE Plasma (X11 and Wayland)**
- [ ] Tray icon appears in the system tray; left-click shows/focuses the
      control window (hidden at startup, start hidden again after close).
- [ ] Right-click tray menu contains only **Quit**; Quit blanks the LCD and
      stops all children cleanly; relaunch works.
- [ ] Closing the window hides it to tray; process and children stay alive;
      left-click/tray reopen shows the same window (unsaved draft preserved).
- [ ] Starting a second `aster-launcher` focuses the existing window and
      exits; only one supervisor/child set exists.
- [ ] Theme card selection is preview-only; **Save** persists `theme` and
      restarts `asterctl`; **Discard changes** reverts; refresh/display apply
      only changed fields; error toast + state refresh on failure.
- [ ] Display mode On/Off and Follow (logs unsupported and applies On).
- [ ] Child health status, log tail refresh, auto-refresh while visible,
      open-logs-folder, quit confirmation, English/Vietnamese locale (set
      `localStorage['aster-launcher.locale']='vi'` or Vietnamese system locale).
- [ ] Dark and light system themes render correctly; blank window workaround
      on NVIDIA Wayland if needed.

**Windows 10/11**
- [ ] Build/package with Node 20+ (`npm ci && npm run build` before
      `cargo build --release`, then `hwbridge\build.ps1`,
      `windows\package-dist.ps1`); verify dist layout, preserved
      `launcher.toml`/logs and manifest (UAC prompt).
- [ ] Missing-WebView2 dialog appears with download URL and exit code 1 on a
      machine/VM without the runtime; normal startup works when installed.
- [ ] Tray left-click shows/focuses, tray right-click only Quit, close hides,
      second launch focuses existing window, UI Save/Reset/errors/log tail/quit
      all work elevated.
- [ ] Sleep/resume blanks then re-enumerates the UART; HwBridge sensors show
      healthy status; Quit blanks LCD and leaves no orphaned children.
