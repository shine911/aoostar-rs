# aster-launcher (Tauri v2 shell + Svelte 5 UI)

`aster-launcher` is a Tauri v2 app (`tauri 2.13.x`, `tray-icon`, `image-png`,
`linux-ksni`) that owns the supervisor from `aster-launcher-core` and exposes
the control-panel window, tray icon and IPC surface. The frontend is a
Svelte 5 + TypeScript + Vite app in `ui/` (P5: fixed 920x660 window with
accessible Home / Logs / About tabs; the P2 static verification page was
replaced).

## Rust architecture / state ownership

- `src/main.rs` — Tauri builder/event loop. Windows `asInvoker` launcher
  (no elevation, no install guard here); WebView2 check then Tauri builder.
  Starts the supervisor in `setup` (config provisioning/migration, child specs,
  `DisplayControl`, watcher threads, Windows power/job wiring + helper
  `RestartUart` callback), reads `ui-state.json` before building the tray and
  shows/focuses the main window on startup when onboarding is not completed
  (otherwise keeps hidden-to-tray; tray failure still shows the window as
  fallback), starts the background state-events thread, the Windows helper
  startup handshake (background thread: `Ping` + `EnsureSensors(refresh)`),
  Linux SIGINT/SIGTERM handler, single-instance plugin and tray.
- `src/state.rs` — `LauncherState` managed state (paths/layout, shared specs,
  child handles, watcher join handles, display control, `quit`/`shutting_down`,
  current theme/refresh atomics, tray availability), the serde `StateDto` plus
  validation/tail-log pure helpers, and `PlatformLayout` (Linux XDG paths
  unchanged; Windows install assets in Program Files + writable
  `%LOCALAPPDATA%\aoostar-rs` config/logs/runtime from
  `aster-launcher-core::paths::LauncherPaths::windows_from_lookup`). Windows
  provision/migrate: seed `%LOCALAPPDATA%\aoostar-rs\launcher.toml` from
  `<install>\launcher.default.toml`, or migrate a readable legacy
  `<install>\launcher.toml` once (comments preserved, logged). `PlatformLayout`
  also exposes `ui_state_file()` (Windows `%LOCALAPPDATA%\aoostar-rs\ui-state.json`;
  Linux `$XDG_STATE_HOME/aoostar-rs/ui-state.json`). `APP_VERSION`
  (`"0.7.1"`) is the single static app-version constant emitted as
  `StateDto.version`; bump it for releases (deliberately separate from the
  `0.1.0` crate version).
- `src/ui_state.rs` — narrow persistent UI state for onboarding:
  `UiStateDto` (`onboarding_version`, `onboarding_completed`), `load_ui_state`
  and `save_onboarding_completed`. File format
  `{"onboarding_version":1,"onboarding_completed":true}`; missing files mean
  not completed, corrupt/unreadable files are logged and treated as not
  completed (wrong version also counts as not completed), saves never panic
  and return a clear error. Unit tests cover missing/save/corrupt/version/
  unreadable cases.
- `src/commands.rs` — Tauri commands (`get_state`, `set_theme`,
  `set_refresh_time`, `set_display_mode`, `tail_log`, `open_logs_dir`,
  `open_link`, `get_setup_status`, `install_helper_service`, `get_ui_state`,
  `complete_onboarding`, `quit_app`).
  Mutations validate, call `aster-launcher-core::actions`, and log failures; on
  success they emit `state-changed` too. On Windows `set_refresh_time` also
  calls the helper's `EnsureSensors(new_refresh)` after a successful save.
  `open_link` accepts only fixed link IDs mapped to hardcoded
  repository/license/upstream/contributor URLs and the PawnIO download page
  (`repo`, `issues`, `releases`, `license_mit`, `license_apache`, `upstream`,
  `profile_shine911`, `profile_zehnm`, `profile_modhack`, `pawnio` ->
  `https://pawnio.eu/`); arbitrary URLs/IDs are rejected and logged. Openers
  are resolved by absolute path: Windows uses
  `GetSystemWindowsDirectoryW() + explorer.exe` for both folders and approved
  links (desktop-shell handoff, no `ShellExecuteW`), Linux/macOS resolve
  absolute `/usr/bin/xdg-open` / `/usr/bin/open` candidates with an
  absolute-PATH fallback; no bare opener is spawned.
- `src/setup.rs` — `SetupStatusDto`/`PawnioState` and
  `build_setup_status()` / `install_helper_service()`: probes the helper
  service (`aster_helper::probe::probe_helper`) + best-effort PawnIO detection
  (driver file `%SystemRoot%\System32\drivers\PawnIO.sys` and
  `HKLM\SYSTEM\CurrentControlSet\Services\PawnIO[.sys]` keys; never errors
  out). P11: `installable` = Windows + `bin\aster-helper.exe` exists + the
  install folder passes `aster_helper::guard::verify_install_dir_at` (root,
  ancestors, required tree including `HwBridge.exe.config` +
  `LibreHardwareMonitorLib.dll`, no reparse); failures add the clear
  `UNTRUSTED_INSTALL_REASON` (`Install folder is not protected from
  non-administrators — run install.ps1 ... C:\Program Files\AOOSTAR LCD`).
  `helper_install_precheck` is a pure pre-UAC decision; on Windows
  `install_helper_service_windows` repeats the guard **before**
  `ShellExecuteExW(verb="runas")`, verifies canonical
  `<install>\bin\aster-helper.exe` via `aster_helper::install_root_from_exe`,
  then runs the fixed helper `--install-service` (UAC cancel -> friendly error;
  waits for exit and polls refreshed status). The helper itself prepares
  `%ProgramData%\aoostar-rs\logs` safely during `--install-service` and
  service startup (`ensure_program_data_logs`, KnownFolder
  `FOLDERID_ProgramData`, creation-time SDDL ACL/quarantine-by-rename), so the
  in-app **Install helper service** button or a manual copy works without
  `install.ps1`; errors from `EnsureSensors` mention re-running `install.ps1`
  if the helper cannot prepare its logs. This is defense-in-depth only
  (signed installer/C is the real boundary). Non-Windows returns
  `helper_state: "unsupported"`, `pawnio_state: "not_applicable"` and a clear
  error from `install_helper_service`. The onboarding Setup, Logs Diagnostics
  card and Home helper banner consume this DTO/command (no UAC on app start).
- `src/helper_sync.rs` (Windows) — best-effort helper calls: startup `Ping` +
  `EnsureSensors`, refresh-save `EnsureSensors`, bounded shutdown
  `StopSensors`, and the power/stuck-watcher `RestartUart` callback. Missing/
  stopped/outdated helper logs a clear diagnostic and the app keeps running in
  basic mode (no auto-install, no admin prompt).
- Windows primary installer/uninstaller (`crates/aster-setup`): the
  single-file `aster-setup.exe` (native Win32 GUI, embedded payload zip,
  `requireAdministrator`) and installed `<dest>\uninstall.exe` reuse the same
  `aster-helper::guard` destination/ACL/ProgramData helpers and the same
  `.aoastar-lcd-manifest.json` schema as the fallback `windows/install.ps1`;
  installs default `C:\Program Files\AOOSTAR LCD`, optional helper service
  (default on), optional public desktop shortcut (default off), Start Menu
  shortcut + Apps & Features entry, and launches via `explorer.exe` handoff.
  The launcher's in-app unresolved/error guidance still mentions the fallback
  `install.ps1`; both flows are interchangeable for upgrades/uninstall. The
  setup exe/uninstaller are unsigned for now (SmartScreen caveat).
- `src/install_guard.rs` moved to **`crates/aster-helper/src/guard.rs`** —
  the elevated helper (`--install-service` and service startup) verifies its
  own admin-only install directory (reparse points/ancestors, trusted owner
  SIDs Administrators/LocalSystem/TrustedInstaller, write/delete/ACL/owner/
  generic-rights ACEs to non-trusted SIDs, missing required dirs/files,
  recursive per-file checks including `hwbridge\lib\*.dll`). The launcher is
  `asInvoker` and no longer calls it. See `docs/windows/privilege-split.md`
  for the A2 design memo.
- `src/shutdown.rs` — one idempotent `start_shutdown`: `shutting_down.swap`
  guard, `quit = true`, `display.force_off()`, 2 s `QUIT_KILL_GRACE_SECS` grace,
  `kill_all`, join watcher threads, best-effort bound helper `StopSensors`
  (Windows), `app.exit(0)`. Runs on a background thread so the event loop is
  not frozen. Used by tray Quit, `quit_app`, Linux SIGINT/SIGTERM and the
  tray-less window-close fallback.
- `src/tray.rs` — Tauri tray icon; menu has only **Quit**; left click
  (`TrayIconEvent::Click` left button, `linux-ksni` on Linux) shows + focuses
  the hidden window. If tray creation fails the error is logged and the window
  is shown as fallback (closing it then runs shutdown).

Single-instance is owned solely by `tauri-plugin-single-instance` (Linux D-Bus
name `io.github.shine911.aoostar.SingleInstance`, Windows named mutex/window);
the old fs2/share-mode locks are gone. Activation shows/focuses the existing
window and a second launch exits before starting another supervisor.

Windows keeps the **`asInvoker`** manifest (`aster-launcher.manifest`, no UAC
at launch) and app icon (`aster-launcher.ico`) via `tauri-build`'s
`WindowsAttributes` (one resource file, no duplicate manifests). The manifest
must keep the `Microsoft.Windows.Common-Controls` version `6.0.0.0` dependency:
Tauri/muda imports `TaskDialogIndirect`, which only exists in ComCtl32 v6
(`tauri-build`'s default manifest includes it; dropping it causes "Entry Point
Not Found: TaskDialogIndirect" at launch). The elevated service lives in
`crates/aster-helper` (`aoostar-helper`, LocalSystem).

## Frontend (Svelte 5 + TypeScript + Vite)

```
ui/
  package.json / package-lock.json   Node engines >=20; scripts dev/build/check/verify:i18n/test:logic
  vite.config.ts / svelte.config.js / tsconfig.json
  index.html                         Vite entry
  scripts/check-i18n.mjs             key parity + literal usage check (part of npm run check)
  scripts/onboarding.test.ts         pure-logic Node tests for onboarding/helper mapping (`npm run test:logic`)
  src/main.ts                        mounts App, initializes locale/title
  src/App.svelte                     applied/draft state, save/reset/error logic, timers, onboarding/UI-state/setup polling
  src/app.css                        design tokens (dark + light prefers-color-scheme), layout, tags/banner/helper card
  src/lib/api.ts                     typed invoke/listen wrappers (incl. openLink, getSetupStatus, installHelperService, getUiState, completeOnboarding)
  src/lib/types.ts                   StateDto / Draft / TabId / SetupStatusDto / UiStateDto / OnboardingStep / command result types
  src/lib/onboarding.ts              pure step lists + helper/PawnIO status mapping (tested)
  src/lib/labels.ts                  localized theme/display label helpers + backend fallback
  src/lib/version.ts                 formatAppVersion() — `v<version>` or `dev-channel` fallback
  src/lib/i18n/                      en.json, vi.json, index.ts (locale store + $t helper)
  src/lib/components/                Header, TabBar, ThemesSection, RefreshSection, DisplaySection,
                                     LogsPanel, AboutPanel, Onboarding, Toast, ConfirmDialog
  src/assets/themes/theme_{0..3}.jpg 480x270 bundled theme thumbnails
  src/assets/avatars/                bundled author avatars (zehnm.png, shine911.jpg, modhack.jpg)
  src/assets/aoostar-logo.png        256x256 AOOSTAR LCD brand logo (copy of icons/icon.png; header 40px + Welcome 86px)
  preview.png / preview-dark.png     dark Home screenshot (920x660, captured on WSLg X11)
  preview-light.png                  light Home screenshot
  preview-logs.png / preview-about.png  dark Logs (Windows helper card) / About (Replay button) screenshots
  preview-onboarding-{welcome,setup,tour,ready}.png  Windows-flow onboarding screenshots (920x660)
  preview-home-banner.png            Home with the Windows helper-missing banner
  (root README reuses copies as docs/img/launcher-{home-dark,home-light,logs,about,home-helper-banner,onboarding-*}.png)
```

- **Window / layout**: fixed 920x660, `resizable: false`, `maximizable: false`
  (`tauri.conf.json`; no min-size override). The webview viewport is filled
  exactly: `html`/`body`/`#app`/`.app-shell` hide page overflow, panels are
  flex columns with `min-height: 0`, and only the monospace `.log-view` in the
  Logs tab scrolls internally (`overflow-y: auto`, following the newest entries
  unless the user scrolls up). `src/app.css` defines the palette CSS variables
  for dark and light themes via `prefers-color-scheme` + `color-scheme`, the
  system font stack, subtle transitions, and a `prefers-reduced-motion`
  override. No remote fonts or CDNs; all assets are bundled by Vite.
- **Header / tabs / version**: the persistent header shows the red/white
  AOOSTAR LCD logo (`<img src={aoostarLogo} alt="">`, imported/bundled by Vite
  from `src/assets/aoostar-logo.png`, 40px, decorative), "AOOSTAR LCD", summary,
  then the child-status badge followed by the version badge (no footer
  version). `App.svelte` drives the accessible Home / Logs / About tabs
  (`role="tablist"`, `role="tab"` with `aria-selected`/`aria-controls`,
  `role="tabpanel"`, ArrowLeft/ArrowRight/Home/End keyboard navigation) and
  renders only the active panel. Home owns the action bar; Logs and About do
  not show it. `formatAppVersion()` in `lib/version.ts` renders
  `StateDto.version` (from the Rust `APP_VERSION` constant) as `v0.7.1` and
  falls back to `dev-channel` (no `v`) when the version is empty/missing. The
  About tab shows no version.
- **Draft / dirty behaviour**: `applied` comes from `get_state` and
  `state-changed`. `draft` tracks theme/refresh/display radio selections and
  only diverges on user edits. A clean draft follows incoming applied state; a
  dirty draft is preserved when `state-changed` arrives, while the applied
  baseline updates underneath (so Save only sends the remaining differences
  and Reset snaps to the latest applied state). The Home action bar shows
  `No unsaved changes` or `Unsaved changes (N)`. **Save** issues only changed
  `set_theme` / `set_refresh_time` / `set_display_mode` calls; success updates
  applied+draft and shows a success toast; failure shows an error toast and
  calls `get_state` to reset the UI to backend reality (also handling a partial
  save). **Discard changes** resets draft to applied and is disabled when
  clean/saving. Closing/hiding the window does not block or destroy the
  webview, so an unsaved draft remains when the window is reopened from the
  tray; `state-changed` continues to update the applied baseline.
- **Onboarding (A2-2)**: on load `App.svelte` calls `get_state`,
  `get_ui_state` and `get_setup_status` (UI-state/setup failures are tolerated
  non-blockingly; setup failures show inline). While onboarding is active the
  full 920x660 window is replaced by `Onboarding.svelte` (no header/tabs),
  using `onboardingSteps(isWindows)` from `lib/onboarding.ts`: Windows =
  `welcome → setup → tour → ready` (4 steps), Linux/macOS = `welcome → tour →
  ready` (3 steps, Setup skipped). Platform comes from
  `SetupStatusDto.platform` (fallback `StateDto.platform`). **Welcome** is a
  CSS/Svelte splash (~1.4 s logo pop, ripple rings, title/tagline, loading
  dots); the center mark is the same bundled red/white AOOSTAR LCD logo
  (`aoostar-logo.png`, 86px) and the ripple/glow/loading dots use the subtle
  red `--brand-*` tokens in `app.css` (dark/light aware); click anywhere or any
  key/Esc skips to the next step, timers are cleaned on destroy/step change,
  and `prefers-reduced-motion` disables animations and advances promptly
  (~550 ms). Generic UI icons (tabs, buttons, row feature icons, check marks,
  status dots) are unchanged inline SVGs. **Setup** (Windows only) shows
  Ready rows for `asterctl`/`aster-sysinfo`, the helper card with localized
  chip (`helperChip`), Re-check, UAC **Install helper service** / **Continue**
  (busy state, double-click guard, localized cancel/error messages, retry,
  `installable:false` guidance), and PawnIO callout (`pawnioPresentation`;
  `not_detected` amber + **Download PawnIO** via `open_link('pawnio')`,
  `detected` subtle success, `unknown` neutral/link; never blocks). Top-right
  **Skip setup** completes onboarding; footer **Skip for now** advances to
  Quick tour. **Quick tour** has three cards (tray behavior, Home preview→Save,
  Logs/helper status) + normal-user/admin note (Linux variant has no helper
  references); footer **Skip tour** advances to Ready, **Next** also goes to
  Ready, **Back** returns to Setup (Windows) / Welcome (Linux). **Ready** shows
  honest live rows from `helperReady`/`helperReadyDescriptionKey`: helper is
  Connected only when running with `sensors_healthy`, otherwise a localized
  basic-mode warning; PawnIO subtle note when relevant; Linux shows no helper
  row plus "No extra services needed". **Open AOOSTAR LCD** calls
  `complete_onboarding`, returns to the main UI on Home; top-right skip on
  Tour completes immediately. `About → Replay welcome & tour` sets
  `onboardingActive` again (remounting Welcome; no ui-state deletion) and
  completing persists again. Setup status is polled every ~3 s while
  onboarding is active or Logs is visible (paused when hidden, plus after
  actions). All controls are native buttons with focus moved to the step
  container (never trapped), `role=status`/`alert`/`note` and
  `aria-labelledby` labels.
- **Home helper banner**: after onboarding completes on Windows, when
  `shouldShowHelperBanner` is true (`helper_available == false`, helper state
  not `unsupported`), Home shows a compact amber one-line banner
  "Helper service: {state} — hardware sensors & sleep recovery unavailable"
  with **Set up** jumping to Logs (triggering refresh). It hides reactively
  once the helper is running; Linux never shows it. Layout keeps 920x660 with
  no page scroll in en/vi.
- **Logs**: child tiles are rendered from `state.children` (name + localized
  Running/Unhealthy; the backend only exposes `name` and `healthy`, so no PIDs
  are shown), plus the `open_logs_dir` button and the **Launcher log** card
  (`tail_log(200)`) with a manual Refresh button, auto-refresh every 4 s while
  `document.visibilityState` is visible (paused when hidden), a monospace
  internally scrolling viewer, and a footer with `launcher.log` + last refresh
  time. On Windows a compact **Helper service** Diagnostics card between
  Diagnostics and the log shows the state chip, helper version, localized
  HwBridge/sensors meta on running, PawnIO status + inline **Download PawnIO**
  when missing/unknown, **Install helper service** (when `canOfferHelperInstall`:
  Windows + `installable` + not running, one UAC prompt, busy/error handling)
  or **Re-check**, missing-binary guidance (`installable:false`), inline
  localized errors and setup-check failures. Setup status is polled every ~3 s
  while Logs is visible (and after opening Logs/actions); on Linux/macOS
  Diagnostics shows the neutral "No helper service needed on this platform"
  note instead of the card. Command errors are caught and surfaced as toasts or
  inline messages, never unhandled rejections.
- **About**: static data in `AboutPanel.svelte` (authors in order zehnm,
  shine911, Modhack with bundled avatars from GitHub; dual license MIT OR
  Apache-2.0; source `github.com/shine911/aoostar-rs`; tech chips; thanks and
  third-party notices). External link clicks send fixed `LinkId` values to
  `open_link` (never raw URLs) so they open in the default browser via the
  allowlisted mapping instead of navigating the webview. The footer has
  **Replay welcome & tour** (reopens onboarding) next to **Quit application**.
  The About tab has no hero card, no Author/Upstream badges, and no version.
- **Quit**: the **Quit application** button on the About tab opens the existing
  localized confirmation dialog (Cancel / Quit, Escape cancels) and then
  invokes `quit_app` (tray Quit remains the primary path); both use the same
  idempotent backend shutdown.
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
  sets** (211 keys): existing `header.*`, `tabs.*`, `themes.0`..`themes.3`,
  `refresh.*`, `display.*`, `actions.*`, `logs.*` (plus `logs.helper.*` helper
  card/PawnIO/untrusted-folder strings), `about.*` (incl. `about.roles.*` and
  `about.replay`), `quit.*`, `toast.*`, `errors.*`, plus new `onboarding.*`
  (steps, welcome, setup incl. untrusted-folder guidance, PawnIO, tour, ready,
  skip/back labels), `helper.*` (`states.*`, `ready.*`, `errors.*`) and
  `home.*` (helper banner). All visible UI copy goes through `$t(key,
  params?)`; only proper names, URLs/handles, license/tech names, raw log lines
  and paths stay literal.
- Locale selection: `localStorage["aster-launcher.locale"]` (`en`/`vi`) if
  present, otherwise `navigator.language` starting with `vi` selects `vi`,
  else `en`. There is no language-switcher UI in the MVP; calling
  `setLocale('en' | 'vi')` from `lib/i18n` persists the choice and updates
  `<html lang>`. Interpolation supports `{name}`, `{seconds}`, `{error}` etc.;
  missing keys fall back to English then the key itself; theme labels fall back
  to the backend-provided label.
- `npm run verify:i18n` (also run first by `npm run check`) verifies en/vi key
  parity, non-empty strings, dynamic theme/display/about-role/onboarding/helper
  mapping keys, and literal `$t` / `translate` usages in `src/`. It currently
  reports **211 keys** in both files with identical key sets.
- `npm run test:logic` runs `scripts/onboarding.test.ts` with Node's built-in
  test runner (Node >=22.6 type stripping; CI uses Node 24) covering step lists,
  helper chip/Ready mapping, banner/install gating, UAC-cancel classification,
  Logs descriptions and PawnIO presentation.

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
npm run test:logic # pure onboarding/helper mapping tests (Node >=22.6)
npm run build      # writes ui/dist (gitignored; not committed)
```

Plain `cargo` commands embed `ui/dist` through the default
`custom-protocol` feature in `crates/aster-launcher/Cargo.toml`, so the
frontend must be built first (clean checkout / CI):

```sh
# from crates/aster-launcher
npm --prefix ui ci && npm --prefix ui run check && npm --prefix ui run test:logic && npm --prefix ui run build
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
  "version": "0.7.1",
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

On Windows the same DTO reports `paths.config` as
`%LOCALAPPDATA%\\aoostar-rs\\launcher.toml` and `paths.logs` as
`%LOCALAPPDATA%\\aoostar-rs\\logs`; `children` contains only the two
launcher-supervised processes (`aster-sysinfo`, `asterctl`) — helper/HwBridge
state is exposed by `get_setup_status` instead of a synthetic child entry.

Commands (typed wrappers in `ui/src/lib/api.ts`):

| Command | Args | Result |
| --- | --- | --- |
| `get_state` | — | `StateDto` |
| `set_theme` | `{ theme: u16 }` | `StateDto` or error string |
| `set_refresh_time` | `{ secs: u16 }` | `StateDto` or error string |
| `set_display_mode` | `{ mode: "on" \| "off" \| "follow" }` | `StateDto` or error string |
| `tail_log` | `{ lines: u32 }` | `string[]` (max 200 lines, last 512 KiB scanned) |
| `open_logs_dir` | — | `null` or error string |
| `open_link` | `{ link: "repo" \| "issues" \| "releases" \| "license_mit" \| "license_apache" \| "upstream" \| "profile_shine911" \| "profile_zehnm" \| "profile_modhack" \| "pawnio" }` | `null` or error string (unknown IDs reject; URLs are hardcoded in Rust; `pawnio` = `https://pawnio.eu/`) |
| `get_setup_status` | — | `SetupStatusDto` (below; cross-platform) |
| `install_helper_service` | — | `SetupStatusDto` or error string (Windows only; elevated helper `--install-service` via UAC, Linux returns a clear unsupported error) |
| `get_ui_state` | — | `UiStateDto` (below; tolerates missing/corrupt file as not completed + log) |
| `complete_onboarding` | — | `UiStateDto` or error string (persists `onboarding_completed: true` for `onboarding_version: 1`) |
| `quit_app` | — | `null` (starts shared shutdown) |

Event: `state-changed` with the same `StateDto` payload, emitted every ~2s by
the background thread (which also refreshes `display.state` heartbeat) and
after successful `set_*` commands. On Linux `set_display_mode("follow")` is
accepted but normalized to `"on"` by core (matching prior tray behavior).
Capability `capabilities/default.json` grants `core:default` to the `main`
window (enough for invoke + `event.listen`), verified in P2/P3; app-local
commands such as `open_link` need no additional capability.

### `UiStateDto` (snake_case JSON, commands `get_ui_state` / `complete_onboarding`)

```json
{ "onboarding_version": 1, "onboarding_completed": true }
```

`get_ui_state` loads `ui-state.json` from the platform state directory
(Windows `%LOCALAPPDATA%\aoostar-rs\ui-state.json`, Linux
`$XDG_STATE_HOME/aoostar-rs/ui-state.json`): missing file or unreadable path ->
not completed (read errors logged), corrupt JSON -> not completed and logged,
`onboarding_version` other than 1 -> not completed (mismatch logged for
nonzero versions). `complete_onboarding` writes the exact JSON above (creating
parent dirs) and logs completion; no command accepts a path or file name from
the webview. The launcher also reads this state at startup to decide whether
to show the window for first-run onboarding or start hidden in the tray.

## Windows helper service (A2) and onboarding IPC

`crates/aster-helper` (lib `aster_helper` + bin `aster-helper.exe`) is a
LocalSystem Windows service (service name `aoostar-helper`, display name
`AOOSTAR LCD Helper`, auto-start, recovery restart 5s/15s/60s, binary path
`<install>\bin\aster-helper.exe`, log
`%ProgramData%\aoostar-rs\logs\aster-helper.log`). It owns:
HwBridge lifecycle (fixed absolute
`<install>\hwbridge\HwBridge.exe --shm-global <refresh>`, cwd = admin-only
`hwbridge\`, sanitized env `SystemRoot`/`windir`/`PATH`, `CreateProcessW` via
std no shell, kill-on-close job object, supervised restarts, log
`%ProgramData%\aoostar-rs\logs\hwbridge.log`) and fixed AOOSTAR USB UART PnP
recovery (reuses `aster_launcher_core::device::restart_uart`).

- CLI: `aster-helper --install-service` (elevated; runs the helper guard,
  idempotent stop/reconfigure/start, sets failure actions),
  `aster-helper --uninstall-service` (elevated idempotent stop/delete),
  otherwise the SCM dispatcher entrypoint. Linux builds a stub CLI returning a
  clear Windows-only error (tests still run protocol/guard helpers).
- Shared memory: the service creates `Global\AOOSTAR_HW_STATS_SC` (128 KiB,
  two-slot layout) with SDDL `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;IU)`
  (`aster_helper::HELPER_SHM_SDDL`: SYSTEM/Administrators full, Interactive
  Users read-only) before spawning HwBridge. HwBridge writes slot 0 via
  `--shm-global`; `asterctl --shm` opens that global mapping read-only
  (`SharedMemoryProvider` on Windows) and still opens the per-session
  `AOOSTAR_HW_STATS` region for `aster-sysinfo` slot 1. Linux is unchanged
  (single POSIX region).
- Pipe `\\.\pipe\aoostar-helper`, message mode, async (overlapped) server,
  SDDL `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)` (`PIPE_SDDL`: SYSTEM/
  Administrators full, Interactive Users read+write; no WRITE_DAC/WRITE_OWNER).
  Each client is validated: `GetNamedPipeClientProcessId` +
  `ProcessIdToSessionId` rejects session 0/non-interactive clients;
  `QueryFullProcessImageNameW` + canonical path comparison requires the
  installed `<install>\aster-launcher.exe`. Requests are single JSON messages
  <= 4096 bytes, validated (`protocol_version == 1`, fixed action enum,
  refresh allowlist), rate-limited to 60 requests/10 s; malformed/oversized/
  unknown actions are rejected. No path/URL/command line/extra argument is
  accepted.

### Helper pipe JSON protocol (A2-2 uses the DTO/commands below; direct pipe is internal)

Request (`protocol_version` must be 1; `action` is snake_case):

```json
{"protocol_version":1,"action":"ping"}
{"protocol_version":1,"action":"get_status"}
{"protocol_version":1,"action":"ensure_sensors","refresh_secs":5}
{"protocol_version":1,"action":"stop_sensors"}
{"protocol_version":1,"action":"restart_uart"}
```

`ensure_sensors.refresh_secs` accepts only `2`, `5`, `10`, `30`. Response:

```json
{
  "ok": true,
  "error": null,
  "status": {
    "protocol_version": 1,
    "helper_version": "0.1.0",
    "hwbridge_running": true,
    "sensors_healthy": true,
    "sensors_refresh_secs": 5,
    "sensors_requested": true,
    "uart_recovery_available": true,
    "last_error": null
  }
}
```

- `ping` / `get_status` return the current status.
- `ensure_sensors`: starts HwBridge if not running, restarts it if
  `refresh_secs` changed, otherwise leaves it running; `sensors_requested` is
  set true and unexpected HwBridge exits are restarted after 2 s (5 s after a
  failed start). Invalid refresh -> `ok:false`.
- `stop_sensors`: stops/kills HwBridge, clears `sensors_requested`/refresh.
- `restart_uart`: runs the fixed VID/PID PnP reset/remove+rescan ladder;
  `ok:false` on failure with `error`.
- `sensors_healthy` = HwBridge process running AND slot 0 has a fresh
  `HWS1` v1 header (even nonzero sequence, timestamp within 60 s).
- `uart_recovery_available` = true on the Windows helper.

### `SetupStatusDto` (snake_case JSON, commands `get_setup_status` / `install_helper_service`)

```json
{
  "platform": "windows",
  "helper_state": "running",
  "helper_available": true,
  "helper_version": "0.1.0",
  "protocol_version": 1,
  "hwbridge_running": true,
  "sensors_healthy": true,
  "uart_recovery_available": true,
  "pawnio_state": "detected",
  "installable": true,
  "service_name": "aoostar-helper",
  "reasons": []
}
```

Field semantics:
- `platform`: `windows` / `linux` / `macos` (`std::env::consts::OS`).
- `helper_state`: `unsupported` (non-Windows), `not_installed` (SCM service
  absent), `stopped` (service registered + stopped), `installed` (service
  registered in a transitional start/stop-pending state), `running` (service
  running + compatible `GetStatus` handshake; `helper_available: true`),
  `outdated` (service reachable but protocol/version mismatch; update via
  `install.ps1`), `unavailable` (service running but pipe unreachable/rejected
  or invalid response), `error` (SCM query failed).
- `helper_available`: true only for `running` with compatible protocol.
  `helper_version`/`protocol_version`: from the helper status when reachable
  (null otherwise).
- `hwbridge_running` / `sensors_healthy`: from helper status; false when
  unavailable/unsupported.
- `uart_recovery_available`: helper status capability; false when unavailable/
  unsupported.
- `pawnio_state`: `detected` | `not_detected` | `unknown` |
  `not_applicable` (best-effort driver-file + service-registry-key check; never
  errors out).
- `installable`: Windows and `<install>\bin\aster-helper.exe` exists.
- `service_name`: `"aoostar-helper"` on Windows, null elsewhere.
- `reasons`: concise diagnostics for non-running/outdated/unavailable states.

`install_helper_service` (Windows): locates `bin\aster-helper.exe` (missing ->
error guiding to run `install.ps1`), repeats the install-folder guard and
canonical helper-path check **before** `ShellExecuteExW`/`runas` (untrusted or
user-writable folder refuses with no UAC prompt), then runs it elevated with
verb `runas`, parameters `--install-service`, `lpDirectory` install dir,
`SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI`, hidden window; UAC cancel
(1223) -> friendly error; nonzero exit -> error; success waits up to 10 s for
`helper_available` and returns the refreshed `SetupStatusDto` (or a clear
error). The launcher itself stays `asInvoker`. On Linux/macOS the command
returns a clear Windows-only error. The Svelte UI uses these in onboarding
Setup, the Logs Diagnostics helper card and the Home helper banner; when
`installable:false` and `reasons` indicate an untrusted folder, the guidance
uses `onboarding.setup.untrustedFolder`/`logs.helper.untrustedFolder` (en/vi)
instead of the missing-binary text. TS types/wrappers are exported in
`types.ts`/`api.ts` (`SetupStatusDto`, `PawnioState`, `UiStateDto`,
`getSetupStatus`, `installHelperService`, `getUiState`,
`completeOnboarding`).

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
- `windows/install.ps1` (elevated) installs/updates/uninstalls AOOSTAR LCD:
  copies the immutable tree under `C:\Program Files\AOOSTAR LCD` by default
  (no mutable `launcher.toml`/logs in Program Files; ships
  `launcher.default.toml`), stops an existing `aoostar-helper`, refuses while
  `aster-launcher.exe` is running, migrates old A1 `<Destination>\launcher.toml`
  and `logs\` to the invoking user's `%LOCALAPPDATA%\aoostar-rs`, locks the
  ACL/owner using well-known SIDs (SYSTEM/Administrators full control, Users
  read+execute) with `icacls`, resets children to inherit and verifies every
  item, then runs `bin\aster-helper.exe --install-service` and verifies the
  service is running unless `-NoService`. `-NoLaunch` skips starting the app;
  launching uses `explorer.exe "<path>"` handoff (normal user, no extra UAC).
  `-Uninstall` stops/deletes the service and removes Program Files while
  keeping `%LOCALAPPDATA%\aoostar-rs`.
- `windows/package-dist.ps1` checks that `ui/dist/index.html` exists and
  assembles `dist\` with `aster-launcher.exe`, `install.ps1`,
  `bin\aster-helper.exe`, `bin\aster-sysinfo.exe`, `bin\asterctl.exe`,
  `hwbridge\`, `cfg\`, `fonts\`, `launcher.default.toml` — no mutable
  `launcher.toml`/`logs\`. The Tauri frontend is embedded in
  `aster-launcher.exe`, so no web assets are copied; the **`asInvoker`**
  manifest is embedded via `build.rs` (`aster-launcher.ico`). The privileged
  helper service is what runs as LocalSystem; its `guard.rs` runs before
  `--install-service`/service startup.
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

The P3/P5 behavior was verified on WSL2/WSLg X11 with a mock
StatusNotifierWatcher and a temporary debug eval harness (no KDE Plasma, no
Windows): fixed 920x660 viewport with no page scroll on all three tabs in
English/Vietnamese and dark/light, tab keyboard navigation, Home
draft/save/discard/error/external state-changed handling, Logs child tiles and
refresh/auto-follow/internal scroll, About avatars/links/quit dialog,
`v0.7.1` and `dev-channel` version display, and shared shutdown. P9/A2-2
onboarding was likewise verified in Linux WebKitGTK on WSL2/WSLg X11: real
Linux flow (3 steps) and Windows-specific Setup/Ready/Logs/banner states
through a temporary mock `get_setup_status`/`install_helper_service` harness
(no real Windows webview/UAC), including UAC cancel, busy/retry, installable
false, all helper states, PawnIO states/download link, i18n en/vi, dark/light,
no page scroll per screen, replay, first-run window shown vs completed hidden
with a mock StatusNotifierWatcher. Before releasing, verify manually:

**KDE Plasma (X11 and Wayland)**
- [ ] Tray icon appears in the system tray; left-click shows/focuses the
      control window (hidden at startup, start hidden again after close).
- [ ] Right-click tray menu contains only **Quit**; Quit blanks the LCD and
      stops all children cleanly; relaunch works.
- [ ] Closing the window hides it to tray; process and children stay alive;
      left-click/tray reopen shows the same window (unsaved draft preserved).
- [ ] First run with no `ui-state.json`: window is shown/focused on startup
      with onboarding; closing during onboarding hides to tray and reopening
      shows onboarding again; completing onboarding (or Skip setup/Skip
      onboarding) persists `ui-state.json` and later launches start hidden in
      the tray. Corrupt ui-state logs and re-shows onboarding.
- [ ] Onboarding on Linux: Welcome animation/skip/reduced motion → Quick tour
      (no Setup, Step n of 3, no helper/PawnIO wording) → Ready (LCD/sensors
      Active + "No extra services needed on this platform") → Open AOOSTAR LCD
      enters Home; About → Replay welcome & tour replays from Welcome and
      returns to Home; Logs shows the neutral no-helper note. No page scroll in
      en/vi, dark/light.
- [ ] Starting a second `aster-launcher` focuses the existing window and
      exits; only one supervisor/child set exists.
- [ ] Window is fixed 920x660, non-resizable/non-maximizable; no page scroll
      appears on Home / Logs / About in dark and light, English and Vietnamese.
- [ ] Header shows status badge then version badge (`v0.7.1`); no footer or
      About version; tabs support mouse and ArrowLeft/ArrowRight/Home/End
      keyboard navigation; action bar appears only on Home.
- [ ] Theme card selection is preview-only; **Save** persists `theme` and
      restarts `asterctl`; **Discard changes** reverts; refresh/display apply
      only changed fields; dirty count and error toast + state refresh on
      failure work.
- [ ] Display mode On/Off and Follow (logs unsupported and applies On).
- [ ] Logs tab shows child health tiles (no fake PIDs), log tail refresh,
      auto-refresh while visible, internal log scroll/auto-follow, and
      open-logs-folder.
- [ ] About tab shows authors in order zehnm, shine911, Modhack with avatars;
      LICENSE-MIT/LICENSE-APACHE and Repository/Issues/Releases/person links
      open in the default browser; no hero card or Author/Upstream badges; quit
      confirmation works.
- [ ] Dark and light system themes render correctly; blank window workaround
      on NVIDIA Wayland if needed.

**Windows 10/11 (A2 privilege split — see `docs/windows/README.md` for the full checklist)**
- [ ] Build/package with Node 20+ (`npm ci && npm run build` before
      `cargo build --release --bins` which now includes `aster-helper.exe`,
      then `hwbridge\build.ps1`, `windows\package-dist.ps1`); verify `dist\`
      includes `install.ps1`, `bin\aster-helper.exe` and
      `launcher.default.toml`, no `launcher.toml`/`logs`, and the manifest is
      `asInvoker` (no UAC at launch).
- [ ] Run `dist\install.ps1` elevated on real Windows: refuses non-elevated
      and while the launcher is running; stops existing service; copies to
      Program Files (no user state), migrates old A1 launcher.toml/logs to
      LocalAppData; ACL/owner verification passes; `-NoService`, `-NoLaunch`,
      `-Uninstall` work; then runs `bin\aster-helper.exe --install-service`
      and `Get-Service aoostar-helper` is Running.
- [ ] Helper startup guard on real Windows: `--install-service`/service
      startup pass in Program Files; refuse (nonzero/error log) in a
      user-writable folder or with unsafe owner/DACL/reparse point/missing
      required files.
- [ ] Launcher runs as normal user (no UAC; not elevated): tray, close-to-tray,
      second launch, UI tabs/Save/Reset/errors/log tail. State is in
      `%LOCALAPPDATA%\aoostar-rs` (`launcher.toml`, `logs\`, `runtime\`);
      fresh default seeding and old A1 config migration log correctly.
- [ ] Helper pipe/global shm: `\\.\pipe\aoostar-helper` DACL + session/
      executable validation; `Global\AOOSTAR_HW_STATS_SC` SYSTEM/Admins full +
      Interactive Users read-only; HwBridge runs as LocalSystem child of the
      helper with `--shm-global`, sensors visible to asterctl; startup
      Ping+EnsureSensors, refresh-save EnsureSensors, Quit StopSensors bounded;
      helper absent/stopped/outdated -> basic mode runs and logs diagnostics.
- [ ] `get_setup_status` DTO fields/`helper_state` semantics and
      `install_helper_service` elevated UAC flow (cancel friendly error,
      success returns running status, missing helper exe guidance); PawnIO
      detection states.
- [ ] Publishing onboarding on Windows: first run shows window with Welcome
      splash (~1.4 s; click/key skip; reduced motion); Setup shows Ready rows,
      helper chip, **Install helper service** (one UAC prompt, busy/disable
      double-click, localized cancel/error + retry, Skip for now, guidance when
      `installable:false`), PawnIO callout (Detected/Not detected/Unknown +
      **Download PawnIO** opening `https://pawnio.eu/`); Skip setup completes
      to Home. Quick tour (Back/Skip tour/Next) and Ready honest status
      (Connected only when helper running + sensors healthy; skipped shows
      basic mode + PawnIO note; Linux copy not shown on Windows). Top-right
      Skip onboarding persists/enters Home. No page scroll en/vi dark/light.
- [ ] Logs Diagnostics helper card on Windows: chip/version/HwBridge/sensors/
      PawnIO states, Install helper service when not running + installable
      (UAC cancel/error inline; success updates card/toast), Re-check, missing
      helper binary guidance, ~3 s refresh while visible/paused hidden. Home
      amber helper banner appears after onboarding while helper unavailable and
      hides when running; **Set up** opens Logs. About → Replay welcome & tour
      replays and persists again; existing Save/Discard/log viewer/links/quit
      still work. Install helper service from onboarding/Logs on real Windows
      is still required (mock harness only exercised UI states on Linux).
- [ ] About external links open in the default browser via absolute
      `explorer.exe` handoff; `open_link` unknown IDs rejected; `open_logs_dir`
      opens LocalAppData logs dir.
- [ ] Missing-WebView2 dialog appears with download URL and exit code 1 on a
      machine/VM without the runtime; normal startup works when installed.
- [ ] Sleep/resume blanks LCD, helper `RestartUart` re-enumerates the UART and
      children respawn; helper unavailable skips PnP with clear log while soft
      re-init still runs; `uart.stuck` escalation goes via helper; HwBridge
      sensors show healthy status; Quit blanks LCD and leaves no orphaned
      launcher children/HwBridge.
