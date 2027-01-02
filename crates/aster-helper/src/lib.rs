// SPDX-License-Identifier: MIT OR Apache-2.0

//! AOOSTAR LCD Windows helper service library.
//!
//! `aster-helper` is a LocalSystem Windows service that owns the two
//! operations requiring administrator rights while the interactive
//! `aster-launcher.exe` runs `asInvoker`:
//!
//! - HwBridge lifecycle: it creates the service-owned global shared-memory
//!   region `Global\AOOSTAR_HW_STATS_SC` with an explicit DACL, launches the
//!   fixed admin-only `hwbridge\HwBridge.exe --shm-global <refresh>` child and
//!   supervises it;
//! - UART recovery: a fixed AOOSTAR USB UART PnP remove+rescan (reusing
//!   `aster_launcher_core::device::restart_uart`) with no device path from the
//!   caller.
//!
//! The crate compiles on every platform for workspace tests/builds: on
//! non-Windows targets the CLI is a stub returning a clear Windows-only error
//! and the protocol/guard/rate-limit/slot helpers are still unit-tested.
//!
//! # IPC protocol
//!
//! Named pipe `\\.\pipe\aoostar-helper`, message mode, fixed JSON messages
//! (one request message, one response message, max [`MAX_MESSAGE_BYTES`]
//! bytes). Pipe DACL: [`PIPE_SDDL`] (SYSTEM + Administrators generic-all,
//! Interactive Users generic-read+generic-write; no WRITE_DAC/WRITE_OWNER).
//! Every client is rejected unless its process runs in an interactive session
//! (not session 0) and its executable is the canonical
//! `<install_dir>\aster-launcher.exe` under the helper's own admin-only install
//! directory.
//!
//! Request JSON shape (`action` is one of `ping`, `get_status`,
//! `ensure_sensors`, `stop_sensors`, `restart_uart`):
//!
//! ```json
//! {"protocol_version":1,"action":"ping"}
//! {"protocol_version":1,"action":"get_status"}
//! {"protocol_version":1,"action":"ensure_sensors","refresh_secs":5}
//! {"protocol_version":1,"action":"stop_sensors"}
//! {"protocol_version":1,"action":"restart_uart"}
//! ```
//!
//! Response JSON shape:
//!
//! ```json
//! {
//!   "ok": true,
//!   "error": null,
//!   "status": {
//!     "protocol_version": 1,
//!     "helper_version": "0.1.0",
//!     "hwbridge_running": true,
//!     "sensors_healthy": true,
//!     "sensors_refresh_secs": 5,
//!     "sensors_requested": true,
//!     "uart_recovery_available": true,
//!     "last_error": null
//!   }
//! }
//! ```
//!
//! Unknown actions, protocol mismatches, invalid refresh intervals (only
//! 2/5/10/30 s) and oversized/malformed messages are rejected with
//! `ok:false` + `error`; no request can pass a path, URL or command line.

#![forbid(non_ascii_idents)]
#![deny(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub mod client;
pub mod guard;
pub mod logging;
pub mod pipe_policy;
pub mod probe;

#[cfg(windows)]
mod service;

/// Helper crate version reported in `HelperStatus.helper_version`.
pub const HELPER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Version of the helper pipe JSON protocol (bump on incompatible changes).
pub const PROTOCOL_VERSION: u32 = 1;

/// Windows service name registered with the SCM.
pub const SERVICE_NAME: &str = "aoostar-helper";

/// Windows service display name.
pub const SERVICE_DISPLAY_NAME: &str = "AOOSTAR LCD Helper";

/// Named pipe used by the launcher to talk to the helper service.
pub const PIPE_NAME: &str = r"\\.\pipe\aoostar-helper";

/// ProgramData directory used for helper/HwBridge logs.
pub const PROGRAM_DATA_SUBDIR: &str = "aoostar-rs";

/// Maximum accepted JSON message size on the pipe (both directions).
pub const MAX_MESSAGE_BYTES: usize = 4096;

/// SDDL for the helper named pipe: SYSTEM + Administrators full access,
/// Interactive Users read/write only (no WRITE_DAC/WRITE_OWNER).
pub const PIPE_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)";

/// SDDL for `Global\AOOSTAR_HW_STATS_SC`: SYSTEM + Administrators full
/// access, Interactive Users read-only (HwBridge runs as SYSTEM and writes;
/// user-mode `asterctl` only reads).
pub const HELPER_SHM_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;IU)";

/// Allowed sensor refresh intervals in seconds (mirrors `REFRESH_OPTIONS`).
pub const ALLOWED_REFRESH_SECS: [u16; 4] = [2, 5, 10, 30];

/// Default HwBridge refresh interval.
pub const DEFAULT_SENSOR_REFRESH_SECS: u16 = 5;

/// Rate limit: at most this many requests per connection/client per window.
pub const RATE_LIMIT_MAX_REQUESTS: u32 = 60;

/// Rate-limit window duration.
pub const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(10);

/// HwBridge shared-memory snapshots older than this are considered stale.
pub const HWBRIDGE_STALE_AFTER_MS: u64 = 60_000;

/// Helper state exposed to the launcher's `SetupStatusDto`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelperState {
    /// Not a Windows platform (helper service does not exist).
    Unsupported,
    /// Service not registered with the SCM.
    NotInstalled,
    /// Service registered but in a transitional state (start/stop pending).
    Installed,
    /// Service running and the pipe Ping/GetStatus handshake succeeded.
    Running,
    /// Service registered but stopped.
    Stopped,
    /// Service reachable but its protocol version differs from this app.
    Outdated,
    /// SCM query failed or returned an unexpected error.
    Error,
    /// Service running but the pipe is unreachable or rejected the request.
    Unavailable,
}

/// Request sent by the launcher to `\\.\pipe\aoostar-helper`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperRequest {
    /// Client protocol version (must equal [`PROTOCOL_VERSION`]).
    pub protocol_version: u32,
    #[serde(flatten)]
    pub action: HelperAction,
}

/// Fixed action enum accepted by the helper (no paths/URLs/command lines).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum HelperAction {
    /// Liveness + protocol check.
    Ping,
    /// Return the current helper/HwBridge status.
    GetStatus,
    /// Start HwBridge or change its refresh interval.
    EnsureSensors {
        /// Refresh interval in seconds; must be one of [`ALLOWED_REFRESH_SECS`].
        refresh_secs: u16,
    },
    /// Stop HwBridge and mark sensors stopped (until the next EnsureSensors).
    StopSensors,
    /// Perform the fixed AOOSTAR USB UART PnP remove+rescan.
    RestartUart,
}

/// Helper status returned in every response when available.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperStatus {
    /// Helper's pipe protocol version.
    pub protocol_version: u32,
    /// Helper crate version.
    pub helper_version: String,
    /// Whether the HwBridge child process is currently running.
    pub hwbridge_running: bool,
    /// Whether HwBridge is running and published a fresh shared-memory slot.
    pub sensors_healthy: bool,
    /// Active/requested refresh interval (seconds), if any.
    pub sensors_refresh_secs: Option<u16>,
    /// Whether sensors were requested via EnsureSensors (drives restarts).
    pub sensors_requested: bool,
    /// Whether the helper can perform fixed UART PnP recovery.
    pub uart_recovery_available: bool,
    /// Last helper/HwBridge error message, if any.
    pub last_error: Option<String>,
}

impl HelperStatus {
    /// Baseline status for a freshly started helper with no sensors requested.
    pub fn initial() -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            helper_version: HELPER_VERSION.to_string(),
            hwbridge_running: false,
            sensors_healthy: false,
            sensors_refresh_secs: None,
            sensors_requested: false,
            uart_recovery_available: true,
            last_error: None,
        }
    }
}

/// Response JSON sent over the helper pipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperResponse {
    /// True on success.
    pub ok: bool,
    /// Error text when `ok` is false.
    pub error: Option<String>,
    /// Current helper status when available.
    pub status: Option<HelperStatus>,
}

impl HelperResponse {
    pub fn ok(status: HelperStatus) -> Self {
        Self {
            ok: true,
            error: None,
            status: Some(status),
        }
    }

    pub fn error(message: impl Into<String>, status: Option<HelperStatus>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
            status,
        }
    }
}

/// Probe result returned by [`probe::probe_helper`] and mapped into the
/// launcher's `SetupStatusDto`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperProbe {
    pub helper_state: HelperState,
    pub helper_available: bool,
    pub helper_version: Option<String>,
    pub protocol_version: Option<u32>,
    pub hwbridge_running: bool,
    pub sensors_healthy: bool,
    pub uart_recovery_available: bool,
    pub reasons: Vec<String>,
}

impl HelperProbe {
    pub fn unsupported() -> Self {
        Self {
            helper_state: HelperState::Unsupported,
            helper_available: false,
            helper_version: None,
            protocol_version: None,
            hwbridge_running: false,
            sensors_healthy: false,
            uart_recovery_available: false,
            reasons: vec!["helper service is Windows-only".to_string()],
        }
    }
}

/// Returns the expected helper executable path inside `install_dir`.
pub fn helper_executable_path(install_dir: &Path) -> PathBuf {
    install_dir.join("bin").join("aster-helper.exe")
}

/// Derives the installation root from an `aster-helper.exe` path:
/// `<root>\bin\aster-helper.exe` (file and `bin` matched case-insensitively)
/// -> `<root>`. Any other layout is rejected. Shared by the guard, service
/// startup and install flow so `<root>` is computed exactly once.
pub fn install_root_from_exe(exe: &Path) -> Result<PathBuf, String> {
    let file_name = exe
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{} has no valid executable file name", exe.display()))?;
    if !file_name.eq_ignore_ascii_case("aster-helper.exe") {
        return Err(format!(
            r"{} is not aster-helper.exe; the helper must be <install>\bin\aster-helper.exe",
            exe.display()
        ));
    }
    let bin_dir = exe
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", exe.display()))?;
    let bin_name = bin_dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{} is not a 'bin' directory", bin_dir.display()))?;
    if !bin_name.eq_ignore_ascii_case("bin") {
        return Err(format!(
            r"{} is not the helper's bin directory; expected <install>\bin\aster-helper.exe",
            bin_dir.display()
        ));
    }
    let root = bin_dir
        .parent()
        .ok_or_else(|| format!("{} has no installation root", bin_dir.display()))?;
    if root.as_os_str().is_empty() {
        return Err(format!(
            "{} has no installation root above bin",
            exe.display()
        ));
    }
    Ok(root.to_path_buf())
}

/// ProgramData base directory. On Windows resolves the Win32 Known Folder
/// (`FOLDERID_ProgramData`) instead of trusting a user-overridable env var
/// (falling back to `C:\ProgramData` only if the API fails while building
/// paths; `guard::ensure_program_data_logs()` fails closed on API errors).
pub fn program_data_base() -> PathBuf {
    #[cfg(windows)]
    {
        crate::guard::resolve_program_data_base()
            .unwrap_or_else(|_| PathBuf::from(r"C:\ProgramData"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("ProgramData")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
    }
}

/// ProgramData logs directory (`%ProgramData%\aoostar-rs\logs`).
pub fn program_data_logs_dir() -> PathBuf {
    program_data_base().join(PROGRAM_DATA_SUBDIR).join("logs")
}

/// Helper service log file (`%ProgramData%\aoostar-rs\logs\aster-helper.log`).
pub fn helper_log_path() -> PathBuf {
    program_data_logs_dir().join("aster-helper.log")
}

/// HwBridge child log file (`%ProgramData%\aoostar-rs\logs\hwbridge.log`).
pub fn hwbridge_log_path() -> PathBuf {
    program_data_logs_dir().join("hwbridge.log")
}

/// Validates a refresh interval from the fixed allowlist.
pub fn validate_refresh_secs(refresh_secs: u16) -> Result<(), String> {
    if ALLOWED_REFRESH_SECS.contains(&refresh_secs) {
        Ok(())
    } else {
        Err(format!(
            "invalid refresh_secs {refresh_secs}; expected one of {ALLOWED_REFRESH_SECS:?}"
        ))
    }
}

/// Validates the protocol version and action payload of a request, returning
/// the action to execute. Pure function used by the service and tests.
pub fn validate_request(request: &HelperRequest) -> Result<HelperAction, String> {
    if request.protocol_version != PROTOCOL_VERSION {
        return Err(format!(
            "protocol version mismatch: helper supports {PROTOCOL_VERSION}, client sent {}",
            request.protocol_version
        ));
    }
    if let HelperAction::EnsureSensors { refresh_secs } = &request.action {
        validate_refresh_secs(*refresh_secs)?;
    }
    Ok(request.action.clone())
}

fn encode_json<T: Serialize>(value: &T) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec(value).map_err(|err| format!("JSON encode failed: {err}"))?;
    if bytes.is_empty() || bytes.len() > MAX_MESSAGE_BYTES {
        return Err(format!(
            "message size {} is not within 1..={MAX_MESSAGE_BYTES} bytes",
            bytes.len()
        ));
    }
    Ok(bytes)
}

fn decode_json<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, String> {
    if bytes.is_empty() || bytes.len() > MAX_MESSAGE_BYTES {
        return Err(format!(
            "message size {} is not within 1..={MAX_MESSAGE_BYTES} bytes",
            bytes.len()
        ));
    }
    serde_json::from_slice(bytes).map_err(|err| format!("invalid helper JSON message: {err}"))
}

/// Encodes a request as one bounded JSON pipe message.
pub fn encode_request(request: &HelperRequest) -> Result<Vec<u8>, String> {
    encode_json(request)
}

/// Decodes and structurally parses a request JSON pipe message.
pub fn decode_request(bytes: &[u8]) -> Result<HelperRequest, String> {
    decode_json(bytes)
}

/// Encodes a response as one bounded JSON pipe message.
pub fn encode_response(response: &HelperResponse) -> Result<Vec<u8>, String> {
    encode_json(response)
}

/// Decodes and structurally parses a response JSON pipe message.
pub fn decode_response(bytes: &[u8]) -> Result<HelperResponse, String> {
    decode_json(bytes)
}

/// Permits a request if the current window still has budget; resets the
/// window after [`RATE_LIMIT_WINDOW`]. Pure logic, testable with synthetic
/// `Instant`s.
#[derive(Debug, Default)]
pub struct RateLimiter {
    window_start: Option<Instant>,
    count: u32,
}

impl RateLimiter {
    /// Returns true when the request is allowed; increments the window count.
    pub fn allow(&mut self, now: Instant) -> bool {
        let window_expired = self
            .window_start
            .is_none_or(|start| now.saturating_duration_since(start) >= RATE_LIMIT_WINDOW);
        if window_expired {
            self.window_start = Some(now);
            self.count = 0;
        }
        if self.count >= RATE_LIMIT_MAX_REQUESTS {
            return false;
        }
        self.count = self.count.saturating_add(1);
        true
    }
}

/// Pure check whether slot 0 of a mapped shared-memory region contains a
/// fresh HwBridge snapshot (used for `sensors_healthy` in the helper status).
pub fn slot0_status_fresh(bytes: &[u8], now_ms: u64, max_age_ms: u64) -> bool {
    let header = aster_hwstats::HEADER_SIZE;
    if bytes.len() < header {
        return false;
    }
    let read_u32 = |off: usize| u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
    let read_u64 = |off: usize| u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
    if read_u32(aster_hwstats::MAGIC_OFFSET) != aster_hwstats::MAGIC
        || read_u32(aster_hwstats::VERSION_OFFSET) != aster_hwstats::VERSION
    {
        return false;
    }
    let sequence = read_u64(aster_hwstats::SEQUENCE_OFFSET);
    if sequence == 0 || sequence % 2 != 0 {
        return false;
    }
    let timestamp_ms = read_u64(aster_hwstats::TIMESTAMP_OFFSET);
    if timestamp_ms == 0 || timestamp_ms > now_ms {
        return false;
    }
    now_ms - timestamp_ms <= max_age_ms
}

/// Cross-platform CLI entry point called by `main`. On Linux/macOS this is a
/// stub that reports Windows-only errors; on Windows it dispatches the
/// service installer/SCM service.
pub fn cli_main() -> i32 {
    #[cfg(windows)]
    {
        service::cli_main()
    }
    #[cfg(not(windows))]
    {
        non_windows_cli_main()
    }
}

#[cfg(not(windows))]
fn non_windows_cli_main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") => {
            println!("aster-helper {HELPER_VERSION} (protocol {PROTOCOL_VERSION})");
            0
        }
        Some("--install-service") => {
            eprintln!("aster-helper: installing the helper service is only supported on Windows");
            1
        }
        Some("--uninstall-service") => {
            eprintln!("aster-helper: uninstalling the helper service is only supported on Windows");
            1
        }
        Some("--check-destination") => {
            if args.len() != 2 || args[1].is_empty() {
                eprintln!("aster-helper: --check-destination requires exactly one path argument");
                2
            } else {
                match guard::check_destination_path(Path::new(&args[1])) {
                    Ok(()) => {
                        println!("destination path is safe: {}", args[1]);
                        0
                    }
                    Err(err) => {
                        eprintln!("aster-helper: unsafe destination {}: {err}", args[1]);
                        1
                    }
                }
            }
        }
        _ => {
            eprintln!(
                "aster-helper: Windows-only LocalSystem helper service for AOOSTAR LCD \
                 (not supported on this platform)"
            );
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_version_and_fixed_limits_are_documented_values() {
        assert_eq!(PROTOCOL_VERSION, 1);
        assert_eq!(ALLOWED_REFRESH_SECS, [2, 5, 10, 30]);
        assert_eq!(DEFAULT_SENSOR_REFRESH_SECS, 5);
        assert!(
            PIPE_SDDL.contains(";;;SY")
                && PIPE_SDDL.contains(";;;BA")
                && PIPE_SDDL.contains(";;;IU")
        );
        assert!(!PIPE_SDDL.contains("WD") && !PIPE_SDDL.contains("WO"));
        assert!(
            HELPER_SHM_SDDL.contains(";;;SY")
                && HELPER_SHM_SDDL.contains(";;;BA")
                && HELPER_SHM_SDDL.contains(";;;IU")
        );
        assert_eq!(
            helper_executable_path(Path::new("/install")),
            Path::new("/install/bin/aster-helper.exe")
        );
    }

    #[test]
    fn request_roundtrips_for_every_action_and_shape() {
        let cases = [
            (
                HelperAction::Ping,
                r#"{"protocol_version":1,"action":"ping"}"#,
            ),
            (
                HelperAction::GetStatus,
                r#"{"protocol_version":1,"action":"get_status"}"#,
            ),
            (
                HelperAction::EnsureSensors { refresh_secs: 5 },
                r#"{"protocol_version":1,"action":"ensure_sensors","refresh_secs":5}"#,
            ),
            (
                HelperAction::StopSensors,
                r#"{"protocol_version":1,"action":"stop_sensors"}"#,
            ),
            (
                HelperAction::RestartUart,
                r#"{"protocol_version":1,"action":"restart_uart"}"#,
            ),
        ];
        for (action, expected_json) in cases {
            let request = HelperRequest {
                protocol_version: PROTOCOL_VERSION,
                action,
            };
            let bytes = encode_request(&request).unwrap();
            assert_eq!(String::from_utf8(bytes.clone()).unwrap(), expected_json);
            assert_eq!(decode_request(&bytes).unwrap(), request);
        }
    }

    #[test]
    fn request_validation_enforces_protocol_and_refresh_allowlist() {
        for refresh in [2, 5, 10, 30] {
            let req = HelperRequest {
                protocol_version: PROTOCOL_VERSION,
                action: HelperAction::EnsureSensors {
                    refresh_secs: refresh,
                },
            };
            assert!(validate_request(&req).is_ok());
        }
        for refresh in [0, 1, 3, 4, 7, 60, u16::MAX] {
            let req = HelperRequest {
                protocol_version: PROTOCOL_VERSION,
                action: HelperAction::EnsureSensors {
                    refresh_secs: refresh,
                },
            };
            let err = validate_request(&req).unwrap_err();
            assert!(err.contains("invalid refresh_secs"));
        }
        for version in [0, 2, 99] {
            let req = HelperRequest {
                protocol_version: version,
                action: HelperAction::Ping,
            };
            let err = validate_request(&req).unwrap_err();
            assert!(err.contains("protocol version mismatch"));
            let resp = HelperResponse::error(err, Some(HelperStatus::initial()));
            let bytes = encode_response(&resp).unwrap();
            let decoded = decode_response(&bytes).unwrap();
            assert!(!decoded.ok);
            assert_eq!(decoded.status.unwrap().protocol_version, PROTOCOL_VERSION);
        }
    }

    #[test]
    fn decode_rejects_bad_json_unknown_actions_and_oversized_or_empty_messages() {
        assert!(decode_request(b"").is_err());
        assert!(decode_request(b"not json").is_err());
        assert!(decode_request(br#"{"protocol_version":1,"action":"open_shell"}"#).is_err());
        assert!(decode_request(br#"{"protocol_version":1,"action":"ping"} trailing"#).is_err());
        assert!(
            decode_request(br#"{"protocol_version":1,"action":"ensure_sensors","refresh_secs":7}"#)
                .is_ok()
        );

        let huge = vec![b' '; MAX_MESSAGE_BYTES + 1];
        assert!(decode_request(&huge).is_err());
        let req = HelperRequest {
            protocol_version: PROTOCOL_VERSION,
            action: HelperAction::Ping,
        };
        let bytes = encode_request(&req).unwrap();
        assert_eq!(decode_request(&bytes).unwrap(), req);
    }

    #[test]
    fn response_roundtrip_and_helpers() {
        let response = HelperResponse::ok(HelperStatus::initial());
        let bytes = encode_response(&response).unwrap();
        let decoded = decode_response(&bytes).unwrap();
        assert_eq!(decoded, response);
        let error = HelperResponse::error("boom", None);
        assert!(!error.ok);
        assert_eq!(error.error.as_deref(), Some("boom"));
    }

    #[test]
    fn rate_limiter_allows_burst_then_resets_after_window() {
        let mut limiter = RateLimiter::default();
        let t0 = Instant::now();
        for i in 0..RATE_LIMIT_MAX_REQUESTS {
            assert!(
                limiter.allow(t0 + Duration::from_millis(i as u64)),
                "request {i}"
            );
        }
        assert!(!limiter.allow(t0 + Duration::from_millis(500)));
        // A new window starts at t0 + window and gets a fresh budget.
        for i in 0..RATE_LIMIT_MAX_REQUESTS {
            assert!(
                limiter.allow(t0 + RATE_LIMIT_WINDOW + Duration::from_millis(i as u64)),
                "new-window request {i}"
            );
        }
        assert!(!limiter.allow(t0 + RATE_LIMIT_WINDOW + Duration::from_millis(500)));
    }

    #[test]
    fn slot0_freshness_checks_header_magic_version_sequence_and_staleness() {
        let mut bytes = vec![0u8; aster_hwstats::HEADER_SIZE];
        let check = |bytes: &[u8], now: u64| slot0_status_fresh(bytes, now, 60_000);
        assert!(!check(&bytes, 10_000));
        bytes[0..4].copy_from_slice(&aster_hwstats::MAGIC.to_le_bytes());
        bytes[4..8].copy_from_slice(&aster_hwstats::VERSION.to_le_bytes());
        bytes[8..16].copy_from_slice(&2u64.to_le_bytes());
        bytes[16..24].copy_from_slice(&5_000u64.to_le_bytes());
        assert!(check(&bytes, 10_000));
        assert!(!check(&bytes, 65_001)); // stale
        assert!(!check(&bytes, 4_999)); // future timestamp
        bytes[8..16].copy_from_slice(&3u64.to_le_bytes()); // odd/in-progress
        assert!(!check(&bytes, 10_000));
        bytes[8..16].copy_from_slice(&2u64.to_le_bytes());
        bytes[4..8].copy_from_slice(&99u32.to_le_bytes()); // version mismatch
        assert!(!check(&bytes, 10_000));
        assert!(!slot0_status_fresh(&bytes[..10], 10_000, 60_000));
    }

    #[test]
    fn helper_status_initial_and_unsupported_probe_are_clear() {
        let status = HelperStatus::initial();
        assert!(status.uart_recovery_available);
        assert!(!status.hwbridge_running);
        assert!(!status.sensors_healthy);
        assert_eq!(status.protocol_version, PROTOCOL_VERSION);
        assert_eq!(status.helper_version, HELPER_VERSION);

        let probe = HelperProbe::unsupported();
        assert_eq!(probe.helper_state, HelperState::Unsupported);
        assert!(!probe.helper_available);
        assert!(!probe.uart_recovery_available);
        assert_eq!(
            serde_json::to_string(&HelperState::NotInstalled).unwrap(),
            "\"not_installed\""
        );
    }
}
