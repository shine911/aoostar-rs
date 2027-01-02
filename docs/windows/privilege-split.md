# Windows privilege split (A2 design memo)

Status: **implemented (A2 backend P8 + A2-2 onboarding P9 + P11 security
hotfix + P13 single-file installer/uninstaller)** — this memo remains the
design baseline. Implemented pieces:
`aster-launcher.exe` is `asInvoker`; writable state moved to
`%LOCALAPPDATA%\aoostar-rs`; `crates/aster-helper` (Rust `windows-sys`
LocalSystem service `aoostar-helper`) owns HwBridge lifecycle and fixed UART
PnP recovery; the pipe uses SDDL `PIPE_SDDL` with client session/executable
validation and the fixed JSON protocol; `Global\AOOSTAR_HW_STATS_SC` uses
`HELPER_SHM_SDDL` and `asterctl` opens it read-only; the guard (`guard.rs`)
checks `--install-service`/service startup, derives the install root once via
`install_root_from_exe` (fixing the `bin\bin` bug), requires
`HwBridge.exe.config` + `LibreHardwareMonitorLib.dll`, skips `INHERIT_ONLY_ACE`
entries, uses the narrow hijack mask for ancestors (trusted owner kept;
drive-root ancestors ignore DELETE), and uses the full mask for root/tree.
`install.ps1` calls `aster-helper --check-destination <path>` as the single
read-only path/ancestor ACL preflight; the launcher uses the same guard for
`installable` and repeats it before UAC (defense-in-depth; signed installer is
the real boundary, C deferred). `%ProgramData%\aoostar-rs` + `logs` are
created with restrictive ACL at creation time via `DirectorySecurity`; unsafe
existing entries are quarantined by rename (no in-place ACL fixes/recursive
delete); the helper verifies ProgramData/ancestors/log dirs/files before every
write/reopen/rotation and fails closed to debugger output, opening log files
with safe flags/handle checks (no reparse/hardlinks) and passing a verified
handle to HwBridge. Installer writes `.aoostar-lcd-manifest.json` listing every
placed entry; upgrades/uninstall delete only manifest entries (or conservative
known legacy A1 files), leave/report unknown files, remove root only if empty,
and refuse unrecognized non-empty destinations before stopping service or
touching files. Onboarding UI (P9/P10) consumes `get_setup_status` +
`install_helper_service`, persists `ui-state.json`, and shows untrusted-folder
guidance when `installable:false`.

Deviations/remaining: installer migration also copies old A1 `logs\` to
LocalAppData; helper/HwBridge logs live in `%ProgramData%\aoostar-rs\logs\`;
the helper IPC/client live in `aster-helper`; onboarding state is a small
`ui-state.json`; code signing/workflow hardening (C) is deferred — the
extracted installer/zip is user-writable before elevation and the real
distribution boundary is a signed installer, not `--check-destination`/guard.
P13 adds `crates/aster-setup`: native Win32 GUI binaries `aster-setup.exe`
(single-file installer with an embedded payload zip built by
`windows/build-setup.ps1`) and `aster-uninstall.exe` (installed as
`<dest>\uninstall.exe`), both with a `requireAdministrator` +
Common-Controls v6 + PerMonitorV2 manifest and the app icon/version resources.
They do not weaken the A2/P11/P12 guards: the setup/uninstall engine reuses
`aster-helper::guard` (`check_destination_path`, `verify_install_dir_at`,
`ensure_program_data_logs`, `create_protected_directory`, strict restrictive
ACL verification, quarantine-by-rename), preflights elevation/destination/
manifest-or-legacy recognition/payload zip entries/running launcher before any
service stop or file mutation, stages extraction in an admin-only ProgramData
directory with cleanup, stops `aoostar-helper` before replacing binaries,
writes the identical `.aoastar-lcd-manifest.json` schema for cross-tool
upgrade/uninstall with `install.ps1`, deletes only manifest/legacy files,
installs/removes the LocalSystem helper service via the installed helper's
`--install-service`/`--uninstall-service`, and creates Start Menu/optional
public desktop shortcuts plus the Apps & Features registry entry. Uninstall
preserves `%LOCALAPPDATA%\aoostar-rs` and `%ProgramData%\aoostar-rs\logs` and
schedules its running self for deletion on next restart. The setup exe and
uninstaller are unsigned for now (SmartScreen "Unknown publisher" caveat);
code signing remains deferred C and is still the real distribution boundary.
Real Windows manual QA is still required for PawnIO/session 0,
shared-memory visibility, service install/update, UAC flows, ProgramData
quarantine/creation ACL, manifest upgrade/uninstall, helper safe logs,
single-file setup/uninstall GUI/shortcut/registry flows and drive-root/ancestor
checks (see `docs/windows/README.md`).

## Problem statement (pre-A2 / A1 baseline)

Before A2, `aster-launcher.exe` was linked with a `requireAdministrator` manifest
and ran the Tauri/WebView2 UI, config/state handling and its child supervisor
(`asterctl.exe`, `aster-sysinfo.exe`, `HwBridge.exe`) in one elevated process
tree. That was needed for three things:

1. **HwBridge** — `HwBridge.exe` loads LibreHardwareMonitorLib and talks to the
   PawnIO kernel driver to read CPU/GPU/motherboard sensors.
2. **USB UART recovery** — removing/rescanning/re-enumerating the AOOSTAR USB
   UART (`CM_Query_And_Remove_SubTree` / `CM_Reenumerate_DevNode`) after sleep
   or a stalled `uart.stuck` marker needs administrator device-install rights.
3. **Installation under Program Files** — writing `launcher.toml`, `logs\` and
   `cfg\display.state` next to the binaries.

`asterctl.exe` (serial port + rendering) and `aster-sysinfo.exe` (sysinfo
crate) do **not** need administrator rights once the UART is accessible to the
user and state lives in a user-writable directory. The A1 guard hardens the
elevated model but does not create a boundary between the webview/UI (large
attack surface) and administrator privileges. A2 should remove elevation from
the launcher entirely.

## Option 1: hash pinning (not recommended as the boundary)

Hash pinning means storing SHA-256 digests of `HwBridge.exe` and its files in
the launcher (or checking them before every `CreateProcess`) and refusing to
start `HwBridge` if they differ.

**What it can help with:** detecting accidental or post-install modification of
`HwBridge.exe` when the launcher itself is intact, as a cheap tripwire or
release-integrity check.

**Why it is not a security boundary:**

- **TOCTOU race** — the check and the launch operate on a path, not one pinned
  file object. An attacker who can write the install directory can replace
  `HwBridge.exe` (or a DLL/config) after the hash check and before
  `CreateProcess` opens it. Windows `CreateProcess` does not accept an
  already-verified file handle; holding an open handle does not prevent
  replacement unless the directory is also locked down.
- **All loaded artifacts matter** — verifying only `HwBridge.exe` is
  insufficient: `HwBridge.exe.config` controls .NET assembly probing (the
  `lib\` private path), every DLL in `hwbridge\lib\*.dll` is loaded code, and
  DLL search-order/working-directory config can redirect loads. Pinning only the
  exe would be security theater.
- **A writable install directory defeats any in-process check** — if a
  non-admin can write the folder, they can replace `aster-launcher.exe` (which
  skips the check) or `aster-launcher-core` behavior, not just `HwBridge`.
  A1's admin-only directory is therefore the prerequisite; once that exists,
  non-admins can no longer swap `HwBridge` anyway.
- **Maintenance burden** — hashes change on every build. The current `csc.exe`
  build of `HwBridge.cs` is not set up for reproducible builds, so the release
  workflow would have to regenerate and embed a hash table on every release and
  local/dev builds would differ. It adds a release-pipeline dependency without
  fixing the privilege boundary.
- **Race-free variants** — copy verified bytes into an admin-only staging
  directory with a deny-write DACL and launch only from there (or have a
  privileged service launch from its own admin-only directory), or use
  Authenticode-signed binaries and verify signatures at install/startup. Both
  are stronger than hashing but still leave `HwBridge` running with admin
  privileges under a service/launcher process; signing is still desirable for
  distribution and defense-in-depth.

**Recommendation for hashing:** if kept at all, verify hashes once in
`install.ps1`/the service installer for the files it copies into Program Files
(or verify the Authenticode signature in the helper service at startup). Do
not treat a hash check in the elevated UI process as a security boundary.

## Option 2: privilege split (recommended)

### Target model

- **User mode (asInvoker, no UAC at launch):**
  `aster-launcher.exe` (Tauri/WebView2/supervisor), `asterctl.exe`,
  `aster-sysinfo.exe`. They run as the logged-in desktop user.
- **Privileged helper (one LocalSystem service):** owns only the two
  administrator-requiring operations:
  1. lifecycle of `HwBridge.exe` and collection/writing of its sensor data;
  2. fixed UART recovery action (remove + rescan the AOOSTAR USB UART) for
     sleep/resume and `cfg\uart.stuck` escalation.
- **Installer:** elevated only when installing/updating/uninstalling the helper
  service and immutable binaries under `C:\Program Files\AOOSTAR LCD`;
  normal app use never prompts for UAC.

### What needs admin, confirmed

- `HwBridge.exe` via PawnIO/LibreHardwareMonitorLib: **yes**. Running it as
  LocalSystem in session 0 should have the same kernel/driver access, but this
  must be verified on real Windows with PawnIO installed (including
  motherboard/EC/GPU sensor coverage).
- UART `CM_*` remove/rescan/re-enumerate (`aster-launcher-core::device` /
  `power`): **yes**, device-install privileges.
- `asterctl` COM/serial access, `aster-sysinfo`, tray/WebView2, `launcher.toml`
  and log writing: **no**, once state is moved out of Program Files.
- `display.state` heartbeat / LCD blanking: **no**; stays in user mode
  (`asterctl` applies it, launcher writes it).

### State location

Move writable state from the install directory to the user profile, e.g.:

- `%LOCALAPPDATA%\aoostar-rs\launcher.toml` (per-user config)
- `%LOCALAPPDATA%\aoostar-rs\logs\`
- `%LOCALAPPDATA%\aoostar-rs\runtime\` (`display.state`, `uart.stuck`, sensors)

Program Files remains immutable, admin-only binaries/config defaults. A1's
guard is then only needed on the elevated installer/service binaries, not on a
user-writable launcher state directory. (A per-machine default config can be
copied from Program Files on first run.)

### One service vs two services

- **One helper service is the best first implementation.** HwBridge lifecycle
  and UART reset are both small, fixed operations with the same trust domain
  (LocalSystem). One service means one installer entry, one pipe endpoint and
  one update/uninstall path.
- Splitting into two services (a "sensor service" that owns HwBridge and a
  "UART service" that owns PnP operations) gives marginal isolation: both still
  run as LocalSystem, and a compromise of one can likely reach the other's
  resources unless each is separately hardened. It doubles deployment and IPC
  surface. Start with one service whose IPC exposes only fixed actions; split
  later only if a concrete threat model requires independent service SIDs.
  If split later, HwBridge could run as a dedicated low-privilege service SID
  with only the PawnIO device ACL, and the UART operation under LocalSystem.

### IPC design (named pipe)

- Service creates `\\.\pipe\aoostar-helper` in message mode. DACL via
  `ConvertStringSecurityDescriptorToSecurityDescriptorW`: SYSTEM and
  Administrators `GA` (generic all), interactive users only read/write (`GRGW`
  for `IU`/Interactive Users, or `Authenticated Users` if `IU` is impractical).
  Do not grant WRITE_DAC/WRITE_OWNER or FILE_ALL_ACCESS to users.
- Service validates each client: `GetNamedPipeClientProcessId`, open client
  token/process, ensure it is in an interactive session (not session 0), check
  executable path is the installed `aster-launcher.exe` under the admin-only
  Program Files directory (optionally verify its Authenticode signature), and
  enforce message size/framing limits and rate limiting.
- Protocol is a small versioned enum with **no paths, command lines, URLs or
  free-form strings**:
  - `Ping { protocol_version }`
  - `EnsureSensors { refresh_secs: 2 | 5 | 10 | 30 }` (service starts
    `HwBridge.exe --shm` from its fixed admin-only path if needed, with the
    validated refresh interval)
  - `StopSensors`
  - `RestartUart` (service performs the existing fixed VID/PID PnP remove +
    rescan; no device path from the client)
  - Optional `GetStatus` for diagnostics.
- The service never reads a config file, executable path or working directory
  from a user-writable location. Its command line is absolute
  `C:\Program Files\AOOSTAR LCD\hwbridge\HwBridge.exe`; use
  `CreateProcessW` with no shell, sanitized environment, working directory set
  to the admin-only `hwbridge` folder and, where practical, hardened DLL search
  (`SetDefaultDllDirectories` / known-folder flags) to avoid CWD/PATH hijack.
- **Session 0 and shared memory:** today `HwBridge.exe` publishes sensors in
  the named shared-memory region `AOOSTAR_HW_STATS` (`aster-hwstats`) and
  `asterctl` maps it. A LocalSystem service runs in session 0, so its
  `CreateFileMapping` name is not visible to the interactive session unless it
  is created in the global namespace (`Global\AOOSTAR_HW_STATS`) with an
  explicit security descriptor allowing interactive users read access (or the
  service relays sensor frames over the pipe / a second user-accessible shared
  mapping owned by the service). Plan for updating `aster-hwstats` and
  `HwBridge`/`asterctl` together with a protocol version. Session 0 has no
  desktop, so HwBridge must stay console/headless and log to
  `%ProgramData%\aoostar-rs\logs\` or service logs (not user state).
- If `HwBridge` needs the user's session for any sensor API, that is a risk to
  test early; the fallback is to have the service create a restricted child in
  the active session or expose an RPC endpoint that performs only sensor reads
  (more complexity, not preferred).

### Installation, update, degradation, uninstall

- `install.ps1` (elevated) copies immutable binaries to Program Files, sets
  the admin-only ACL/owner (as A1/install.ps1 already does), registers the
  service with `sc.exe create`/`New-Service` pointing at the absolute service
  binary (LocalSystem, auto-start so a standard user launcher can rely on it
  without service-start rights), sets recovery actions, and starts it. It
  should keep preserving `%LOCALAPPDATA%` user state and never put user config
  in Program Files. Service install/uninstall requires admin, as expected.
- **Update:** installer stops the service, replaces binaries, keeps user state,
  restarts the service; service and launcher negotiate protocol version and
  degrade clearly if mismatched. Existing A1 refusal to update while
  `aster-launcher.exe` is running remains appropriate.
- **Degradation when the service is missing/stopped:** launcher still runs
  asInvoker with `asterctl` + `aster-sysinfo` (LCD themes, system sensors,
  display mode). Logs shows a clear diagnostic (e.g. helper service not
  installed/unavailable); HwBridge data is omitted and UART PnP recovery is
  skipped with a log message. No silent elevation prompt. `install.ps1` is the
  documented way to restore full functionality.
- **Uninstall:** stop/delete service, remove Program Files; optionally remove
  user state under `%LOCALAPPDATA%`. Uninstall must not leave an auto-starting
  service behind.

### Implementation options in this repo

- **Rust helper binary** (`crates/aster-helper`, new workspace bin) using
  `windows-service` or direct `windows-sys` SCM APIs; shares `aster-launcher-core`
  device/power logic (factor UART reset into a shared module) and manages
  HwBridge + pipe IPC. Pros: one toolchain/CI (Rust/cargo), unit-testable
  action parser, no new .NET SDK requirement. Cons: Windows service boilerplate
  and async/threading care, needs `windows-service` dependency or unsafe SCM
  bindings.
- **C# Windows service** wrapping `HwBridge.exe` (ServiceBase, old .NET
  Framework csc compatible) or a small C# service using `ServiceBase`; pros:
  close to existing HwBridge tooling and .NET Framework available; cons:
  second build/runtime stack, still needs Rust/Windows IPC client changes,
  harder shared code with `aster-launcher-core` device logic.
- **Recommendation:** Rust `aster-helper` (new workspace crate) with a small,
  strict pipe protocol and synchronous action handler; keep HwBridge.cs
  unchanged except for the global shared-memory name/DACL and logging/config
  path support.

### Code-signing implications

- Sign all distributed binaries (`aster-launcher.exe`, `asterctl.exe`,
  `aster-sysinfo.exe`, `aster-helper.exe`, `HwBridge.exe`) with Authenticode in
  the release workflow (separate CI/signing phase C). Service binaries should
  be signed for SmartScreen/AV trust and so the launcher/service can verify
  each other's identity if desired. Hashing alone cannot replace signing for
  distribution; signing plus admin-only install directory gives layered
  integrity. Certificate/key management and timestamping are release-ops work;
  the service install path should be pinned/verified by the installer.

### Recommended architecture (summary) and effort

**Adopt the privilege split:** launcher/asterctl/aster-sysinfo asInvoker; one
LocalSystem Rust `aster-helper` service owning HwBridge and fixed UART
recovery; user state under `%LOCALAPPDATA%\aoostar-rs`; pipe IPC with fixed
enum actions and caller checks; `install.ps1` installs the service and locks the
Program Files ACL; graceful degradation and clear diagnostics when the service
is absent; sign all binaries in release CI.

Rough effort (after this B/A1 phase): **~7–12 engineering days** plus Windows
manual QA — ~2–3 days service/IPC skeleton and pipe security, ~2 days moving
state and making launcher/children asInvoker + installer/service lifecycle, ~2
days HwBridge session-0 shared-memory/DACL and UART action + sleep/resume
integration, ~1–2 days fallback/UI/log diagnostics and tests, ~1–2 days
signing/CI and documentation. Main risks: PawnIO/LibreHardwareMonitor behavior
in session 0, global shared-memory namespace/DACL changes across
`aster-hwstats`/`HwBridge`/`asterctl`, service installation/update on Windows
11 with UAC/Defender, and mixed service/launcher versions. Real Windows manual
QA is required before replacing A1.

## Implemented position (A2 backend)

The A2 privilege split plus P11/P12 hardening is now implemented: launcher/
`asterctl`/`aster-sysinfo` run `asInvoker`; the single LocalSystem
`aster-helper` service owns HwBridge and fixed UART PnP recovery; state lives
in `%LOCALAPPDATA%\aoostar-rs`; the install guard (`install_root_from_exe`,
ancestor narrow mask/drive-root DELETE exception/inherit-only skipping,
required config/LLM DLL) protects `--install-service` and service startup;
`--check-destination` is the read-only preflight for installer/launcher;
ProgramData logs use creation-time ACLs and quarantine-by-rename in the
installer, and `aster-helper --install-service`/service startup also call
`ensure_program_data_logs()` (Known Folder `FOLDERID_ProgramData`,
`CreateDirectoryW` + `PROGRAM_DATA_LOGS_SDDL`, keep/quarantine/create/verify)
so manual copy/in-app helper installs work without `install.ps1`; runtime
logging verifies dirs/files and uses a safe verified HwBridge handle/fails
closed to debugger output; installer manifest
`.aoostar-lcd-manifest.json` enables selective upgrade/uninstall without
recursive folder deletion and destination recognition refuses unrelated
folders. Pipe/global-shm DACLs and fixed-action protocol remain documented in
`docs/windows/README.md` and `crates/aster-launcher/README.md`. Hash pinning
remains unnecessary as a boundary; **code signing (C) is still deferred and is
the real boundary for the user-writable downloaded installer/zip**. The A2-2
onboarding UI (P9/P10) remains implemented; real Windows runtime/UAC/session-0/
ACL/manifest/log quarantine verification remains manual QA.
