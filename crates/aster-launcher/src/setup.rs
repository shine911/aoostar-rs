// SPDX-License-Identifier: MIT OR Apache-2.0

//! Setup/onboarding status DTO and the Windows helper-service installer
//! command backing `get_setup_status` / `install_helper_service`.
//!
//! `get_setup_status` is available on every platform: non-Windows reports
//! `helper_state: "unsupported"` and `pawnio_state: "not_applicable"`.
//! `install_helper_service` only does work on Windows (elevated
//! `ShellExecuteExW` verb `runas` on the fixed
//! `<install_dir>\\bin\\aster-helper.exe --install-service`), never elevates
//! the launcher itself and polls the refreshed status afterwards.

use aster_helper::{HelperProbe, HelperState};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Best-effort PawnIO detection state (Windows only; `unknown` on query
/// errors, `not_applicable` elsewhere).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PawnioState {
    /// `%SystemRoot%\\System32\\drivers\\PawnIO.sys` exists or the
    /// `HKLM\\SYSTEM\\CurrentControlSet\\Services\\PawnIO` service key exists.
    Detected,
    /// Both checks completed and neither was found.
    NotDetected,
    /// A check failed in an unexpected way (e.g. registry access error).
    Unknown,
    /// Non-Windows platform.
    NotApplicable,
}

/// Set-up/onboarding status for the A2-2 UI (`get_setup_status` /
/// `install_helper_service`). Snake_case JSON like [`crate::state::StateDto`]:
///
/// ```json
/// {
///   "platform": "windows",
///   "helper_state": "running",
///   "helper_available": true,
///   "helper_version": "0.1.0",
///   "protocol_version": 1,
///   "hwbridge_running": true,
///   "sensors_healthy": true,
///   "uart_recovery_available": true,
///   "pawnio_state": "detected",
///   "installable": true,
///   "service_name": "aoostar-helper",
///   "reasons": []
/// }
/// ```
///
/// Semantics of `helper_state`: `unsupported` (non-Windows), `not_installed`
/// (service absent), `stopped` (service registered but stopped), `installed`
/// (service registered in a transitional start/stop state), `running`
/// (service running and `GetStatus` handshake compatible -> `helper_available`
/// true), `outdated` (service reachable but protocol mismatch),
/// `unavailable` (service running but pipe unreachable/rejected), `error`
/// (SCM query failed). `hwbridge_running`/`sensors_healthy` are false unless
/// the helper answered `GetStatus`; `reasons` carries concise diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SetupStatusDto {
    pub platform: String,
    pub helper_state: HelperState,
    pub helper_available: bool,
    pub helper_version: Option<String>,
    pub protocol_version: Option<u32>,
    pub hwbridge_running: bool,
    pub sensors_healthy: bool,
    pub uart_recovery_available: bool,
    pub pawnio_state: PawnioState,
    pub installable: bool,
    pub service_name: Option<String>,
    pub reasons: Vec<String>,
}

/// Pure mapping for PawnIO detection signals (unit-testable cross-platform).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn pawnio_state_from_signals(
    driver_file_present: bool,
    service_key_present: bool,
    query_error: bool,
) -> PawnioState {
    if driver_file_present || service_key_present {
        PawnioState::Detected
    } else if query_error {
        PawnioState::Unknown
    } else {
        PawnioState::NotDetected
    }
}

pub fn pawnio_state() -> PawnioState {
    #[cfg(not(windows))]
    {
        PawnioState::NotApplicable
    }
    #[cfg(windows)]
    {
        detect_windows_pawnio()
    }
}

#[cfg(windows)]
fn detect_windows_pawnio() -> PawnioState {
    let system_root = std::env::var_os("SystemRoot")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
    let driver_present = system_root
        .join("System32")
        .join("drivers")
        .join("PawnIO.sys")
        .is_file();
    let mut service_key_present = false;
    let mut query_error = false;
    for subkey in [
        r"SYSTEM\CurrentControlSet\Services\PawnIO",
        r"SYSTEM\CurrentControlSet\Services\PawnIO.sys",
    ] {
        match registry_key_exists(subkey) {
            Ok(true) => service_key_present = true,
            Ok(false) => {}
            Err(_) => query_error = true,
        }
    }
    pawnio_state_from_signals(driver_present, service_key_present, query_error)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn registry_key_exists(subkey: &str) -> Result<bool, String> {
    use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };

    let wide: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: valid NUL-terminated UTF-16 subkey and valid out pointer.
    let status = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, wide.as_ptr(), 0, KEY_READ, &mut key) };
    if status == 0 {
        // SAFETY: key was opened above.
        unsafe {
            RegCloseKey(key);
        }
        Ok(true)
    } else if status == ERROR_FILE_NOT_FOUND {
        Ok(false)
    } else {
        Err(format!("RegOpenKeyExW failed with error {status}"))
    }
}

/// User-facing reason when the install folder is user-writable/untrusted.
/// The launcher UI matches the "not protected from non-administrators" prefix
/// to show untrusted-folder guidance instead of a missing-binary message.
pub const UNTRUSTED_INSTALL_REASON: &str = "Install folder is not protected from non-administrators — run install.ps1 from an elevated PowerShell to install into C:\\Program Files\\AOOSTAR LCD";

/// Pure installability decision used by [`build_setup_status`]: Windows AND
/// helper executable present AND the install guard accepted the folder tree
/// (root + ancestors + required files). Portable extracts in Downloads/Desktop
/// fail the guard and report `installable: false`.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn installable_from_signals(
    is_windows: bool,
    helper_exe_present: bool,
    guard_ok: bool,
) -> bool {
    is_windows && helper_exe_present && guard_ok
}

/// Pure pre-UAC decision for `install_helper_service`: missing binary or an
/// untrusted/unprotected install folder refuses before requesting elevation
/// (no UAC prompt). Defense-in-depth only — the real boundary is a signed
/// installer.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn helper_install_precheck(
    helper_exe_present: bool,
    guard_result: Result<(), String>,
) -> Result<(), String> {
    if !helper_exe_present {
        return Err(
            "Helper executable not found. Reinstall AOOSTAR LCD with install.ps1 from an \
             elevated PowerShell (the portable/portable-only copy has no bin\\aster-helper.exe)."
                .to_string(),
        );
    }
    if let Err(reason) = guard_result {
        return Err(format!(
            "Refusing to request Administrator rights: {UNTRUSTED_INSTALL_REASON}. \
             The install folder guard rejected the folder: {reason}"
        ));
    }
    Ok(())
}

/// Builds the setup status by probing the helper service and (on Windows)
/// best-effort PawnIO presence and install-folder trust. Never panics.
pub fn build_setup_status(install_dir: &Path) -> SetupStatusDto {
    let probe: HelperProbe = aster_helper::probe::probe_helper(install_dir);
    let helper_exe_present = aster_helper::helper_executable_path(install_dir).is_file();
    let platform = std::env::consts::OS.to_string();
    let service_name = if platform == "windows" {
        Some(aster_helper::SERVICE_NAME.to_string())
    } else {
        None
    };
    let is_windows = platform == "windows";
    let guard_result = if is_windows && helper_exe_present {
        aster_helper::guard::verify_install_dir_at(install_dir)
    } else {
        Ok(())
    };
    let mut reasons = probe.reasons;
    if is_windows && !helper_exe_present {
        reasons.push(
            "bin\\aster-helper.exe is missing from the install folder; reinstall with install.ps1"
                .to_string(),
        );
    }
    if is_windows && helper_exe_present {
        if let Err(reason) = &guard_result {
            reasons.push(format!("{UNTRUSTED_INSTALL_REASON} ({reason})"));
        }
    }
    SetupStatusDto {
        platform,
        helper_state: probe.helper_state,
        helper_available: probe.helper_available,
        helper_version: probe.helper_version,
        protocol_version: probe.protocol_version,
        hwbridge_running: probe.hwbridge_running,
        sensors_healthy: probe.sensors_healthy,
        uart_recovery_available: probe.uart_recovery_available,
        pawnio_state: pawnio_state(),
        installable: installable_from_signals(is_windows, helper_exe_present, guard_result.is_ok()),
        service_name,
        reasons,
    }
}

/// Installs/updates the Windows helper service via an elevated
/// `ShellExecuteExW(..., "runas")` invocation of the fixed
/// `<install_dir>\\bin\\aster-helper.exe --install-service`, waits for the
/// helper process to exit, then polls [`build_setup_status`] for the service
/// to become reachable. The launcher itself stays `asInvoker`.
pub fn install_helper_service(install_dir: &Path) -> Result<SetupStatusDto, String> {
    #[cfg(not(windows))]
    {
        let _ = install_dir;
        Err(
            "Installing the Windows helper service is only supported on Windows. \
             The launcher works in basic mode here without it."
                .to_string(),
        )
    }
    #[cfg(windows)]
    {
        install_helper_service_windows(install_dir)
    }
}

#[cfg(windows)]
fn install_helper_service_windows(install_dir: &Path) -> Result<SetupStatusDto, String> {
    let helper = aster_helper::helper_executable_path(install_dir);
    let helper_exe_present = helper.is_file();
    let guard_result = if helper_exe_present {
        aster_helper::guard::verify_install_dir_at(install_dir)
    } else {
        Ok(())
    };
    // Repeat the trusted-folder check BEFORE ShellExecuteExW/runas: an
    // untrusted/user-writable folder must never trigger a UAC prompt.
    helper_install_precheck(helper_exe_present, guard_result)?;

    let canonical_install = std::fs::canonicalize(install_dir).map_err(|err| {
        format!(
            "cannot canonicalize install folder {}: {err}",
            install_dir.display()
        )
    })?;
    let canonical_helper = std::fs::canonicalize(&helper)
        .map_err(|err| format!("cannot canonicalize helper {}: {err}", helper.display()))?;
    let expected_helper = aster_helper::helper_executable_path(&canonical_install);
    if !canonical_helper
        .to_string_lossy()
        .eq_ignore_ascii_case(&expected_helper.to_string_lossy())
    {
        return Err(format!(
            "Refusing to start the helper installer: {} resolves to {}, expected {}",
            helper.display(),
            canonical_helper.display(),
            expected_helper.display()
        ));
    }
    let derived_root = aster_helper::install_root_from_exe(&canonical_helper)?;
    if !derived_root
        .to_string_lossy()
        .eq_ignore_ascii_case(&canonical_install.to_string_lossy())
    {
        return Err(format!(
            "Refusing to start the helper installer: {} is not under {}",
            canonical_helper.display(),
            canonical_install.display()
        ));
    }
    let exit_code = shell_execute_runas(&canonical_helper, "--install-service")?;
    if exit_code != 0 {
        return Err(format!(
            "Helper service installation failed (exit code {exit_code}). Run install.ps1 from an \
             elevated PowerShell to see the full error."
        ));
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut status = build_setup_status(install_dir);
    loop {
        if status.helper_available {
            return Ok(status);
        }
        if std::time::Instant::now() >= deadline {
            let reasons = if status.reasons.is_empty() {
                "no further details".to_string()
            } else {
                status.reasons.join("; ")
            };
            return Err(format!(
                "Helper service installer finished, but the service is not reachable yet \
                 (state: {:?}): {reasons}",
                status.helper_state
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
        status = build_setup_status(install_dir);
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn shell_execute_runas(program: &Path, parameters: &str) -> Result<u32, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_CANCELLED, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let wide = |value: &std::ffi::OsStr| -> Vec<u16> {
        value.encode_wide().chain(std::iter::once(0)).collect()
    };
    let verb_w = wide(std::ffi::OsStr::new("runas"));
    let file_w = wide(program.as_os_str());
    let params_w = wide(std::ffi::OsStr::new(parameters));
    let dir_w = program
        .parent()
        .map(|dir| wide(dir.as_os_str()))
        .unwrap_or_else(|| wide(std::ffi::OsStr::new("")));

    // SAFETY: SHELLEXECUTEINFOW is a plain C struct; zeroing is valid.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI;
    info.hwnd = std::ptr::null_mut();
    info.lpVerb = verb_w.as_ptr();
    info.lpFile = file_w.as_ptr();
    info.lpParameters = params_w.as_ptr();
    info.lpDirectory = dir_w.as_ptr();
    info.nShow = SW_HIDE;

    // SAFETY: all pointers in `info` point to live NUL-terminated UTF-16
    // buffers for the duration of the call.
    let ok = unsafe { ShellExecuteExW(&mut info) };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_CANCELLED as i32) {
            return Err(
                "UAC prompt was cancelled; the helper service was not installed.".to_string(),
            );
        }
        return Err(format!("failed to start elevated helper installer: {err}"));
    }
    if info.hProcess.is_null() {
        return Err("ShellExecuteExW returned no process handle".to_string());
    }

    // Wait up to 30 s for the helper installer process to exit.
    let timeout_ms = 30_000u32;
    // SAFETY: hProcess is a valid process handle from ShellExecuteExW.
    let wait = unsafe { WaitForSingleObject(info.hProcess, timeout_ms) };
    if wait == WAIT_TIMEOUT {
        // SAFETY: hProcess owned here.
        unsafe {
            CloseHandle(info.hProcess);
        }
        return Err("helper service installation timed out after 30 seconds".to_string());
    }
    if wait != WAIT_OBJECT_0 {
        let err = std::io::Error::last_os_error();
        // SAFETY: hProcess owned here.
        unsafe {
            CloseHandle(info.hProcess);
        }
        return Err(format!("waiting for helper installer failed: {err}"));
    }
    let mut exit_code = 0u32;
    // SAFETY: hProcess is a valid handle and exit_code is a valid out pointer.
    let ok = unsafe { GetExitCodeProcess(info.hProcess, &mut exit_code) };
    // SAFETY: hProcess owned here.
    unsafe {
        CloseHandle(info.hProcess);
    }
    if ok == 0 {
        return Err(format!(
            "GetExitCodeProcess failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(exit_code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pawnio_signal_mapping_is_conservative() {
        assert_eq!(
            pawnio_state_from_signals(true, false, false),
            PawnioState::Detected
        );
        assert_eq!(
            pawnio_state_from_signals(false, true, false),
            PawnioState::Detected
        );
        assert_eq!(
            pawnio_state_from_signals(false, false, false),
            PawnioState::NotDetected
        );
        assert_eq!(
            pawnio_state_from_signals(false, false, true),
            PawnioState::Unknown
        );
        // Presence wins over a secondary registry query error.
        assert_eq!(
            pawnio_state_from_signals(true, false, true),
            PawnioState::Detected
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn setup_status_on_linux_is_unsupported_and_not_applicable() {
        let dir = tempfile::tempdir().unwrap();
        let status = build_setup_status(dir.path());
        assert_eq!(status.platform, std::env::consts::OS);
        assert_eq!(status.helper_state, HelperState::Unsupported);
        assert!(!status.helper_available);
        assert_eq!(status.helper_version, None);
        assert_eq!(status.protocol_version, None);
        assert!(!status.hwbridge_running);
        assert!(!status.sensors_healthy);
        assert!(!status.uart_recovery_available);
        assert_eq!(status.pawnio_state, PawnioState::NotApplicable);
        assert!(!status.installable);
        assert_eq!(status.service_name, None);
        assert!(!status.reasons.is_empty());
    }

    #[cfg(not(windows))]
    #[test]
    fn install_helper_service_returns_clear_error_on_linux() {
        let dir = tempfile::tempdir().unwrap();
        let err = install_helper_service(dir.path()).unwrap_err();
        assert!(err.contains("only supported on Windows"));
        assert!(err.contains("basic mode"));
    }

    #[test]
    fn setup_status_dto_serializes_snake_case_and_expected_strings() {
        let dto = SetupStatusDto {
            platform: "windows".to_string(),
            helper_state: HelperState::NotInstalled,
            helper_available: false,
            helper_version: None,
            protocol_version: None,
            hwbridge_running: false,
            sensors_healthy: false,
            uart_recovery_available: false,
            pawnio_state: PawnioState::Unknown,
            installable: false,
            service_name: Some("aoostar-helper".to_string()),
            reasons: vec!["helper service 'aoostar-helper' is not installed".to_string()],
        };
        let value = serde_json::to_value(&dto).unwrap();
        assert_eq!(value["platform"], "windows");
        assert_eq!(value["helper_state"], "not_installed");
        assert_eq!(value["helper_available"], false);
        assert_eq!(value["helper_version"], serde_json::Value::Null);
        assert_eq!(value["protocol_version"], serde_json::Value::Null);
        assert_eq!(value["hwbridge_running"], false);
        assert_eq!(value["sensors_healthy"], false);
        assert_eq!(value["uart_recovery_available"], false);
        assert_eq!(value["pawnio_state"], "unknown");
        assert_eq!(value["installable"], false);
        assert_eq!(value["service_name"], "aoostar-helper");
        assert_eq!(
            value["reasons"][0],
            "helper service 'aoostar-helper' is not installed"
        );
        assert!(value.get("helperState").is_none());
    }

    #[test]
    fn installable_requires_windows_helper_binary_and_trusted_folder() {
        assert!(installable_from_signals(true, true, true));
        assert!(!installable_from_signals(false, true, true));
        assert!(!installable_from_signals(true, false, true));
        assert!(!installable_from_signals(true, true, false));
        assert!(!UNTRUSTED_INSTALL_REASON.is_empty());
        assert!(UNTRUSTED_INSTALL_REASON.contains("not protected from non-administrators"));
        assert!(UNTRUSTED_INSTALL_REASON.contains("C:\\Program Files\\AOOSTAR LCD"));
        assert_eq!(installable_from_signals(false, false, false), false);
    }

    #[test]
    fn helper_install_precheck_refuses_missing_or_untrusted_before_uac() {
        assert!(helper_install_precheck(true, Ok(())).is_ok());
        let missing = helper_install_precheck(false, Ok(())).unwrap_err();
        assert!(missing.contains("Helper executable not found"));
        let untrusted =
            helper_install_precheck(true, Err("user-writable".to_string())).unwrap_err();
        assert!(untrusted.contains("Refusing to request Administrator rights"));
        assert!(untrusted.contains("not protected from non-administrators"));
        assert!(untrusted.contains("user-writable"));
        // Missing binary wins even if the guard also failed.
        let both = helper_install_precheck(false, Err("user-writable".to_string())).unwrap_err();
        assert!(both.contains("Helper executable not found"));
    }

    #[test]
    fn helper_state_serialization_matches_ui_union() {
        let pairs = [
            (HelperState::Unsupported, "\"unsupported\""),
            (HelperState::NotInstalled, "\"not_installed\""),
            (HelperState::Installed, "\"installed\""),
            (HelperState::Running, "\"running\""),
            (HelperState::Stopped, "\"stopped\""),
            (HelperState::Outdated, "\"outdated\""),
            (HelperState::Error, "\"error\""),
            (HelperState::Unavailable, "\"unavailable\""),
        ];
        for (state, expected) in pairs {
            assert_eq!(serde_json::to_string(&state).unwrap(), expected);
        }
    }
}
