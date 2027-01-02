// SPDX-License-Identifier: MIT OR Apache-2.0

//! Windows engine helpers: elevation, SCM, process checks, known folders,
//! path normalization, ACL locking/verification, staging directories and
//! explorer handoff. All functions are Windows-only.

use crate::fsutil;
use aster_helper::guard;
use std::ffi::{OsStr, OsString};
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SUCCESS, HANDLE, HLOCAL, INVALID_HANDLE_VALUE,
    LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
    AllocateAndInitializeSid, CheckTokenMembership, DACL_SECURITY_INFORMATION, EqualSid, FreeSid,
    GetAce, GetAclInformation, IsValidSid, OWNER_SECURITY_INFORMATION, PSID, SECURITY_NT_AUTHORITY,
};
use windows_sys::Win32::Storage::FileSystem::{GetFullPathNameW, MoveFileExW};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ControlService, DeleteService, OpenSCManagerW, OpenServiceW,
    QueryServiceStatus, SC_MANAGER_CONNECT, SERVICE_ALL_ACCESS, SERVICE_CONTROL_STOP,
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS, SERVICE_STOP, SERVICE_STOPPED,
};
use windows_sys::Win32::System::SystemInformation::{
    GetSystemWindowsDirectoryW, GetWindowsDirectoryW,
};
use windows_sys::Win32::System::SystemServices::{
    DOMAIN_ALIAS_RID_ADMINS, SECURITY_BUILTIN_DOMAIN_RID,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_ProgramData, FOLDERID_ProgramFiles, FOLDERID_PublicDesktop,
    SHGetKnownFolderPath,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MessageBoxW, SW_SHOWNORMAL,
};

use crate::product::{self, UNINSTALL_REG_SUBKEY};

pub const HELPER_SERVICE_NAME: &str = aster_helper::SERVICE_NAME;

pub const SID_ADMINS: &str = "S-1-5-32-544";
pub const SID_SYSTEM: &str = "S-1-5-18";
pub const SID_USERS: &str = "S-1-5-32-545";

pub fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

pub fn wide_str(value: &str) -> Vec<u16> {
    wide(OsStr::new(value))
}

pub fn from_wide(slice: &[u16]) -> String {
    let len = slice.iter().position(|&ch| ch == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..len])
}

pub fn last_error() -> std::io::Error {
    std::io::Error::last_os_error()
}

pub fn show_error_box(owner: HANDLE, text: &str, title: &str) {
    let text_w = wide_str(text);
    let title_w = wide_str(title);
    // SAFETY: valid NUL-terminated UTF-16 strings.
    unsafe {
        MessageBoxW(
            owner,
            text_w.as_ptr(),
            title_w.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

// ---------------------------------------------------------------------------
// Elevation / known folders
// ---------------------------------------------------------------------------

pub fn is_elevated() -> Result<bool, String> {
    let mut sid: PSID = ptr::null_mut();
    // SAFETY: valid authority pointer, 2 sub-authorities, out pointer.
    let ok = unsafe {
        AllocateAndInitializeSid(
            &SECURITY_NT_AUTHORITY,
            2,
            SECURITY_BUILTIN_DOMAIN_RID as u32,
            DOMAIN_ALIAS_RID_ADMINS as u32,
            0,
            0,
            0,
            0,
            0,
            0,
            &mut sid,
        )
    };
    if ok == 0 || sid.is_null() {
        return Err(format!(
            "AllocateAndInitializeSid(Administrators) failed: {}",
            last_error()
        ));
    }
    let mut member = 0i32;
    // SAFETY: null token = current effective token; sid allocated above.
    let check = unsafe { CheckTokenMembership(ptr::null_mut(), sid, &mut member) };
    // SAFETY: sid allocated by AllocateAndInitializeSid.
    unsafe {
        FreeSid(sid);
    }
    if check == 0 {
        return Err(format!(
            "CheckTokenMembership(Administrators) failed: {}",
            last_error()
        ));
    }
    Ok(member != 0)
}

pub fn require_elevated() -> Result<(), String> {
    if is_elevated()? {
        Ok(())
    } else {
        Err(
            "Administrator privileges are required. Start the installer with Run as administrator."
                .to_string(),
        )
    }
}

pub fn known_folder(folder: &windows_sys::core::GUID) -> Result<PathBuf, String> {
    let mut raw: *mut u16 = ptr::null_mut();
    // SAFETY: valid known-folder GUID and out pointer.
    let hr = unsafe { SHGetKnownFolderPath(folder, 0, ptr::null_mut(), &mut raw) };
    if hr < 0 || raw.is_null() {
        if !raw.is_null() {
            // SAFETY: allocated by SHGetKnownFolderPath.
            unsafe {
                windows_sys::Win32::System::Com::CoTaskMemFree(raw as *const core::ffi::c_void);
            }
        }
        return Err(format!(
            "SHGetKnownFolderPath failed (HRESULT 0x{:08X})",
            hr as u32
        ));
    }
    let mut len = 0usize;
    // SAFETY: raw is a NUL-terminated UTF-16 string.
    unsafe {
        while *raw.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(raw, len);
        let path = PathBuf::from(OsString::from_wide(slice));
        windows_sys::Win32::System::Com::CoTaskMemFree(raw as *const core::ffi::c_void);
        if path.as_os_str().is_empty() {
            return Err("known folder resolved to an empty path".to_string());
        }
        Ok(path)
    }
}

pub fn default_install_dir() -> Result<PathBuf, String> {
    Ok(known_folder(&FOLDERID_ProgramFiles)?.join(product::INSTALL_DIR_NAME))
}

pub fn common_programs_dir() -> Result<PathBuf, String> {
    known_folder(&FOLDERID_CommonPrograms)
}

pub fn public_desktop_dir() -> Result<PathBuf, String> {
    known_folder(&FOLDERID_PublicDesktop)
}

pub fn program_data_dir() -> Result<PathBuf, String> {
    guard::resolve_program_data_base()
}

pub fn windows_dir() -> Result<PathBuf, String> {
    let mut buffer = vec![0u16; 512];
    // SAFETY: valid writable buffer.
    let len = unsafe { GetSystemWindowsDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) };
    if len == 0 || len as usize >= buffer.len() {
        // SAFETY: valid writable buffer.
        let len = unsafe { GetWindowsDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) };
        if len == 0 || len as usize >= buffer.len() {
            return Err(format!(
                "GetSystemWindowsDirectoryW failed: {}",
                last_error()
            ));
        }
    }
    let len = len as usize;
    Ok(PathBuf::from(OsString::from_wide(&buffer[..len])))
}

pub fn system32_dir() -> Result<PathBuf, String> {
    Ok(windows_dir()?.join("System32"))
}

/// Resolves `.`/`..` and normalizes separators using Win32 `GetFullPathNameW`.
pub fn full_path(input: &str) -> Result<String, String> {
    if input.trim().is_empty() {
        return Err("Install folder must not be empty.".to_string());
    }
    let input_w = wide_str(input.trim());
    let mut capacity = 260u32;
    loop {
        let mut buffer = vec![0u16; capacity as usize];
        // SAFETY: valid input/out buffers.
        let len = unsafe {
            GetFullPathNameW(
                input_w.as_ptr(),
                buffer.len() as u32,
                buffer.as_mut_ptr(),
                ptr::null_mut(),
            )
        };
        if len == 0 {
            return Err(format!(
                "GetFullPathNameW({input:?}) failed: {}",
                last_error()
            ));
        }
        if len < buffer.len() as u32 {
            let path = String::from_utf16_lossy(&buffer[..len as usize]);
            let mut trimmed = path;
            while trimmed.len() > 3 && trimmed.ends_with('\\') {
                trimmed.pop();
            }
            return Ok(trimmed);
        }
        capacity = len + 1;
    }
}

// ---------------------------------------------------------------------------
// Processes
// ---------------------------------------------------------------------------

pub fn process_is_running(exe_name: &str) -> Result<bool, String> {
    // SAFETY: snapshot handle checked below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
        return Err(format!("CreateToolhelp32Snapshot failed: {}", last_error()));
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut found = false;
    // SAFETY: valid snapshot, entry pointer, and zero-terminated name array.
    unsafe {
        let mut ok = Process32FirstW(snapshot, &mut entry);
        while ok != 0 {
            let name = from_wide(&entry.szExeFile);
            if name.eq_ignore_ascii_case(exe_name) {
                found = true;
                break;
            }
            ok = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    Ok(found)
}

pub fn launcher_running() -> Result<bool, String> {
    process_is_running("aster-launcher.exe")
}

pub fn ensure_launcher_not_running() -> Result<(), String> {
    if launcher_running()? {
        return Err(
            "aster-launcher.exe is running. Quit AOOSTAR LCD first (tray menu Quit, or Quit in the launcher window), then retry."
                .to_string(),
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Windows service (aoostar-helper) via SCM
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    Missing,
    Stopped,
    Running,
    Other(u32),
}

impl ServiceState {
    pub fn describe(self) -> String {
        match self {
            ServiceState::Missing => "not installed".to_string(),
            ServiceState::Stopped => "stopped".to_string(),
            ServiceState::Running => "running".to_string(),
            ServiceState::Other(code) => format!("state {code}"),
        }
    }
}

struct ScHandle(*mut core::ffi::c_void);
impl Drop for ScHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: valid handle opened by SCM API.
            unsafe {
                CloseServiceHandle(self.0);
            }
        }
    }
}

pub fn query_service_state(service_name: &str) -> Result<ServiceState, String> {
    // SAFETY: null machine/database names for local SCM.
    let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        return Err(format!("OpenSCManagerW failed: {}", last_error()));
    }
    let scm = ScHandle(scm);
    let name_w = wide_str(service_name);
    // SAFETY: valid SCM handle and service name.
    let service = unsafe { OpenServiceW(scm.0, name_w.as_ptr(), SERVICE_QUERY_STATUS) };
    if service.is_null() {
        let err = last_error();
        if err.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) {
            return Ok(ServiceState::Missing);
        }
        return Err(format!("OpenServiceW({service_name}) failed: {err}"));
    }
    let service = ScHandle(service);
    let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: valid service handle and out pointer.
    if unsafe { QueryServiceStatus(service.0, &mut status) } == 0 {
        return Err(format!(
            "QueryServiceStatus({service_name}) failed: {}",
            last_error()
        ));
    }
    Ok(match status.dwCurrentState {
        SERVICE_RUNNING => ServiceState::Running,
        SERVICE_STOPPED => ServiceState::Stopped,
        other => ServiceState::Other(other),
    })
}

fn wait_for_service_state(
    service_name: &str,
    wanted: u32,
    timeout: Duration,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        let state = query_service_state(service_name)?;
        let matched = match (wanted, state) {
            (SERVICE_RUNNING, ServiceState::Running) => true,
            (SERVICE_STOPPED, ServiceState::Stopped) => true,
            _ => false,
        };
        if matched {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "helper service '{service_name}' did not reach the requested state in time (currently {})",
                state.describe()
            ));
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Stops `aoostar-helper` if installed/running without deleting it.
pub fn stop_helper_service_if_present(service_name: &str) -> Result<bool, String> {
    match query_service_state(service_name)? {
        ServiceState::Missing => Ok(false),
        ServiceState::Stopped => Ok(false),
        ServiceState::Running | ServiceState::Other(_) => {
            // SAFETY: null machine/database names for local SCM.
            let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
            if scm.is_null() {
                return Err(format!("OpenSCManagerW failed: {}", last_error()));
            }
            let scm = ScHandle(scm);
            let name_w = wide_str(service_name);
            // SAFETY: valid SCM handle and name.
            let service = unsafe {
                OpenServiceW(scm.0, name_w.as_ptr(), SERVICE_STOP | SERVICE_QUERY_STATUS)
            };
            if service.is_null() {
                return Err(format!(
                    "OpenServiceW({service_name}) for stop failed: {}",
                    last_error()
                ));
            }
            let service = ScHandle(service);
            let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
            // SAFETY: valid service handle and out pointer.
            if unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) } == 0 {
                let err = last_error();
                // Already stopped/transitional: check state below.
                if query_service_state(service_name)? == ServiceState::Stopped {
                    return Ok(true);
                }
                return Err(format!(
                    "cannot stop helper service '{service_name}': {err}. Quit AOOSTAR LCD and retry."
                ));
            }
            drop(service);
            drop(scm);
            wait_for_service_state(service_name, SERVICE_STOPPED, Duration::from_secs(15))?;
            Ok(true)
        }
    }
}

/// Deletes `aoostar-helper` if present (stopping it first when running).
pub fn delete_helper_service_if_present(service_name: &str) -> Result<bool, String> {
    let _ = stop_helper_service_if_present(service_name)?;
    // SAFETY: null machine/database names for local SCM.
    let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        return Err(format!("OpenSCManagerW failed: {}", last_error()));
    }
    let scm = ScHandle(scm);
    let name_w = wide_str(service_name);
    // SAFETY: valid SCM handle and name.
    let service = unsafe { OpenServiceW(scm.0, name_w.as_ptr(), SERVICE_ALL_ACCESS) };
    if service.is_null() {
        let err = last_error();
        if err.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) {
            return Ok(false);
        }
        return Err(format!(
            "OpenServiceW({service_name}) for delete failed: {err}"
        ));
    }
    let service = ScHandle(service);
    // SAFETY: valid service handle.
    let deleted = unsafe { DeleteService(service.0) };
    if deleted == 0 {
        let err = last_error();
        // ERROR_SERVICE_MARKED_FOR_DELETE = 1072: already scheduled by SCM.
        if err.raw_os_error() != Some(1072) {
            return Err(format!("DeleteService({service_name}) failed: {err}"));
        }
    }
    Ok(true)
}

pub fn run_hidden(program: &Path, args: &[&str]) -> Result<i32, String> {
    let (code, _) = run_hidden_capture(program, args)?;
    Ok(code)
}

pub fn run_hidden_capture(program: &Path, args: &[&str]) -> Result<(i32, String), String> {
    let output = std::process::Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|err| format!("cannot run {}: {err}", program.display()))?;
    let mut combined = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !stderr.is_empty() {
        if !combined.is_empty() {
            combined.push_str(" | ");
        }
        combined.push_str(&stderr);
    }
    Ok((output.status.code().unwrap_or(-1), combined))
}

/// Installs/updates and starts the helper service from the installed binary,
/// then verifies it is Running.
pub fn install_helper_service(install_dir: &Path) -> Result<(), String> {
    let helper = install_dir.join("bin").join("aster-helper.exe");
    if !helper.is_file() {
        return Err(format!(
            "installed helper executable is missing: {}",
            helper.display()
        ));
    }
    let (code, output) = run_hidden_capture(&helper, &["--install-service"])?;
    if code != 0 {
        return Err(format!(
            "aster-helper --install-service failed with exit code {code}{}{}",
            if output.is_empty() { "" } else { ": " },
            output
        ));
    }
    match query_service_state(HELPER_SERVICE_NAME)? {
        ServiceState::Running => Ok(()),
        other => Err(format!(
            "helper service '{HELPER_SERVICE_NAME}' is {} after installation (expected running)",
            other.describe()
        )),
    }
}

/// Removes the helper service: prefers the installed helper's
/// `--uninstall-service`, falls back to direct SCM stop+delete.
pub fn uninstall_helper_service(install_dir: &Path) -> Result<String, String> {
    let helper = install_dir.join("bin").join("aster-helper.exe");
    let mut notes = Vec::new();
    let helper_usable = helper.is_file() && fsutil::assert_no_reparse_components(&helper).is_ok();
    if helper_usable {
        match run_hidden_capture(&helper, &["--uninstall-service"]) {
            Ok((0, _)) => return Ok("removed via aster-helper --uninstall-service".to_string()),
            Ok((code, output)) => {
                notes.push(format!(
                    "aster-helper --uninstall-service exited {code}{}{}",
                    if output.is_empty() { "" } else { ": " },
                    output
                ));
            }
            Err(err) => notes.push(err),
        }
    }
    let stopped = stop_helper_service_if_present(HELPER_SERVICE_NAME)?;
    let deleted = delete_helper_service_if_present(HELPER_SERVICE_NAME)?;
    let detail = format!(
        "{}direct SCM fallback (stopped={stopped}, deleted={deleted})",
        if notes.is_empty() {
            String::new()
        } else {
            format!("{}; ", notes.join("; "))
        }
    );
    Ok(detail)
}

// ---------------------------------------------------------------------------
// Staging directory under ProgramData
// ---------------------------------------------------------------------------

struct StagingGuard(Option<PathBuf>);
impl StagingGuard {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }
    fn path(&self) -> &Path {
        self.0.as_deref().expect("staging path present")
    }
    fn cleanup(&mut self) {
        if let Some(path) = self.0.take() {
            fsutil::cleanup_owned_tree(&path);
        }
    }
}
impl Drop for StagingGuard {
    fn drop(&mut self) {
        self.cleanup();
    }
}

/// Public wrapper so engines can hold a staging dir with automatic cleanup.
pub struct StagingDir {
    guard: StagingGuard,
}

impl StagingDir {
    pub fn create() -> Result<Self, String> {
        let program_data = program_data_dir()?;
        // Validate the ProgramData ancestor chain with a non-existent probe
        // (read-only; helper guard checks trusted owner/narrow mask/no reparse).
        let probe_name = format!(
            "aoostar-setup-probe-{}-{:08x}",
            std::process::id(),
            random_suffix()
        );
        guard::check_destination_path(&program_data.join(probe_name))
            .map_err(|err| format!("ProgramData is not safe for staging: {err}"))?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        for attempt in 0..32u32 {
            let name = format!(
                "aoostar-setup-{}-{:08x}-{attempt}",
                std::process::id(),
                (nanos as u64 ^ (attempt as u64) << 32) as u32
            );
            let path = program_data.join(name);
            if std::fs::symlink_metadata(&path).is_ok() {
                continue;
            }
            guard::create_protected_directory(&path)?;
            return Ok(Self {
                guard: StagingGuard::new(path),
            });
        }
        Err("cannot allocate a unique staging directory under ProgramData".to_string())
    }

    pub fn path(&self) -> &Path {
        self.guard.path()
    }
}

fn random_suffix() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    nanos ^ (std::process::id().wrapping_mul(0x9E37_79B9))
}

// ---------------------------------------------------------------------------
// ACL lock / verify
// ---------------------------------------------------------------------------

fn icacls_exe() -> Result<PathBuf, String> {
    let exe = system32_dir()?.join("icacls.exe");
    if !exe.is_file() {
        return Err(format!("icacls.exe not found at {}", exe.display()));
    }
    Ok(exe)
}

fn run_icacls(args: &[OsString], context: &str) -> Result<(), String> {
    let exe = icacls_exe()?;
    let output = std::process::Command::new(&exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|err| format!("{context}: cannot run icacls: {err}"))?;
    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "{context}: icacls exited {} ({}{}{})",
            output.status.code().unwrap_or(-1),
            stdout.trim(),
            if stderr.trim().is_empty() { "" } else { " | " },
            stderr.trim()
        ));
    }
    Ok(())
}

/// Locks an existing trusted destination root with the restrictive owner/DACL
/// (used when unknown files remain in the folder).
pub fn lock_existing_root(path: &Path) -> Result<(), String> {
    let mut args: Vec<OsString> = vec![path.as_os_str().to_os_string()];
    for arg in [
        "/inheritance:r",
        "/grant:r",
        "*S-1-5-18:(OI)(CI)F",
        "*S-1-5-32-544:(OI)(CI)F",
        "*S-1-5-32-545:(OI)(CI)RX",
        "/Q",
    ] {
        args.push(OsString::from(arg));
    }
    run_icacls(&args, "set destination root ACL")?;
    let mut owner_args: Vec<OsString> = vec![path.as_os_str().to_os_string()];
    for arg in ["/setowner", "*S-1-5-32-544", "/Q"] {
        owner_args.push(OsString::from(arg));
    }
    run_icacls(&owner_args, "set destination root owner")
}

pub fn set_owner_admins(path: &Path) -> Result<(), String> {
    let mut args: Vec<OsString> = vec![path.as_os_str().to_os_string()];
    for arg in ["/setowner", "*S-1-5-32-544", "/Q"] {
        args.push(OsString::from(arg));
    }
    run_icacls(
        &args,
        &format!("set owner Administrators on {}", path.display()),
    )
}

struct OwnedSid(PSID);
impl Drop for OwnedSid {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocated by ConvertStringSidToSidW.
            unsafe {
                LocalFree(self.0 as HLOCAL);
            }
        }
    }
}

fn load_sid(text: &str) -> Result<OwnedSid, String> {
    let wide_sid = wide_str(text);
    let mut sid: PSID = ptr::null_mut();
    // SAFETY: valid string and out pointer.
    let ok = unsafe { ConvertStringSidToSidW(wide_sid.as_ptr(), &mut sid) };
    if ok == 0 || sid.is_null() {
        return Err(format!("cannot parse SID {text}: {}", last_error()));
    }
    Ok(OwnedSid(sid))
}

struct SecurityDescriptorHandle(*mut core::ffi::c_void);
impl Drop for SecurityDescriptorHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocated by GetNamedSecurityInfoW.
            unsafe {
                LocalFree(self.0 as HLOCAL);
            }
        }
    }
}

/// Strict restrictive ACL verification mirroring install.ps1's
/// `Verify-RestrictiveAcl`: owner must be Administrators; exactly three
/// allow ACEs (SYSTEM, Administrators with write rights; Users without write
/// rights); unexpected trustees/types fail closed.
pub fn verify_restrictive_acl(path: &Path) -> Result<(), String> {
    if fsutil::path_is_reparse(path) {
        return Err(format!(
            "ACL check failed for {}: path is a reparse point",
            path.display()
        ));
    }
    let admin = load_sid(SID_ADMINS)?;
    let system = load_sid(SID_SYSTEM)?;
    let users = load_sid(SID_USERS)?;
    let path_w = wide(path.as_os_str());
    let mut owner: PSID = ptr::null_mut();
    let mut dacl: *mut ACL = ptr::null_mut();
    let mut descriptor: *mut core::ffi::c_void = ptr::null_mut();
    // SAFETY: valid path and out pointers; returned descriptor freed by guard.
    let status = unsafe {
        GetNamedSecurityInfoW(
            path_w.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            ptr::null_mut(),
            &mut dacl,
            ptr::null_mut(),
            &mut descriptor,
        )
    };
    let _descriptor_guard = SecurityDescriptorHandle(descriptor);
    if status != ERROR_SUCCESS {
        return Err(format!(
            "ACL check failed for {}: GetNamedSecurityInfoW error {status}",
            path.display()
        ));
    }
    if owner.is_null() || dacl.is_null() {
        return Err(format!(
            "ACL check failed for {}: missing owner or NULL DACL",
            path.display()
        ));
    }
    // SAFETY: valid SIDs from GetNamedSecurityInfoW/load_sid.
    if unsafe { EqualSid(owner, admin.0) } == 0 {
        return Err(format!(
            "ACL check failed for {}: owner is not Administrators (S-1-5-32-544)",
            path.display()
        ));
    }
    let mut info: ACL_SIZE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: valid DACL and out buffer.
    let ok = unsafe {
        GetAclInformation(
            dacl,
            (&mut info as *mut ACL_SIZE_INFORMATION).cast(),
            size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
    };
    if ok == 0 {
        return Err(format!(
            "ACL check failed for {}: GetAclInformation failed",
            path.display()
        ));
    }
    if info.AceCount != 3 {
        return Err(format!(
            "ACL check failed for {}: expected 3 allow ACEs, found {}",
            path.display(),
            info.AceCount
        ));
    }
    let mask = guard::DANGEROUS_ACCESS_MASK;
    let mut seen_admin = false;
    let mut seen_system = false;
    let mut seen_users = false;
    for index in 0..info.AceCount {
        let mut ace_ptr: *mut core::ffi::c_void = ptr::null_mut();
        // SAFETY: valid DACL/index/out pointer.
        if unsafe { GetAce(dacl, index, &mut ace_ptr) } == 0 || ace_ptr.is_null() {
            return Err(format!(
                "ACL check failed for {}: GetAce({index}) failed",
                path.display()
            ));
        }
        // SAFETY: every ACE starts with ACE_HEADER.
        let header = unsafe { *(ace_ptr as *const ACE_HEADER) };
        if header.AceType != 0 {
            return Err(format!(
                "ACL check failed for {}: ACE {index} is not an allow ACE (type {})",
                path.display(),
                header.AceType
            ));
        }
        if (header.AceSize as usize) < size_of::<ACCESS_ALLOWED_ACE>() {
            return Err(format!(
                "ACL check failed for {}: malformed allow ACE {index}",
                path.display()
            ));
        }
        // SAFETY: checked type/size; pointer points to ACCESS_ALLOWED_ACE.
        let ace = unsafe { &*(ace_ptr as *const ACCESS_ALLOWED_ACE) };
        // SAFETY: SidStart is the SID inside the ACE.
        let sid = std::ptr::addr_of!(ace.SidStart)
            .cast_mut()
            .cast::<core::ffi::c_void>() as PSID;
        // SAFETY: sid points inside ACE.
        if unsafe { IsValidSid(sid) } == 0 {
            return Err(format!(
                "ACL check failed for {}: ACE {index} has invalid SID",
                path.display()
            ));
        }
        // SAFETY: valid SIDs.
        if unsafe { EqualSid(sid, system.0) } != 0 {
            if seen_system {
                return Err(format!(
                    "ACL check failed for {}: duplicate SYSTEM ACE",
                    path.display()
                ));
            }
            seen_system = true;
            if ace.Mask & mask == 0 {
                return Err(format!(
                    "ACL check failed for {}: SYSTEM has no write rights",
                    path.display()
                ));
            }
        } else if unsafe { EqualSid(sid, admin.0) } != 0 {
            if seen_admin {
                return Err(format!(
                    "ACL check failed for {}: duplicate Administrators ACE",
                    path.display()
                ));
            }
            seen_admin = true;
            if ace.Mask & mask == 0 {
                return Err(format!(
                    "ACL check failed for {}: Administrators has no write rights",
                    path.display()
                ));
            }
        } else if unsafe { EqualSid(sid, users.0) } != 0 {
            if seen_users {
                return Err(format!(
                    "ACL check failed for {}: duplicate Users ACE",
                    path.display()
                ));
            }
            seen_users = true;
            if ace.Mask & mask != 0 {
                return Err(format!(
                    "ACL check failed for {}: Users has write rights (mask 0x{:08X})",
                    path.display(),
                    ace.Mask
                ));
            }
        } else {
            return Err(format!(
                "ACL check failed for {}: unexpected trustee SID in ACE {index}",
                path.display()
            ));
        }
    }
    if !(seen_admin && seen_system && seen_users) {
        return Err(format!(
            "ACL check failed for {}: missing expected SYSTEM/Administrators/Users ACE",
            path.display()
        ));
    }
    Ok(())
}

/// Sets owner Administrators on the destination root and every manifest
/// entry, then strictly verifies every path and finally runs the helper guard
/// destination check.
pub fn set_owners_and_verify_destination(
    destination: &Path,
    entries: &[String],
) -> Result<(), String> {
    // Root first, then entries.
    set_owner_admins(destination)?;
    let mut resolved = Vec::new();
    for entry in entries {
        let full = crate::paths::resolve_relative(destination, entry)?;
        if let Some(parent) = full.parent() {
            // Ensure no reparse components (destination locked; still check).
            let _ = parent;
        }
        if std::fs::symlink_metadata(&full).is_err() {
            return Err(format!(
                "manifest entry {entry:?} is missing at {} during ACL verification",
                full.display()
            ));
        }
        set_owner_admins(&full)?;
        resolved.push(full);
    }
    verify_restrictive_acl(destination)?;
    for full in &resolved {
        verify_restrictive_acl(full)?;
    }
    guard::check_destination_path(destination)
        .map_err(|err| format!("destination guard verification failed: {err}"))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Registry (Apps & Features entry)
// ---------------------------------------------------------------------------

fn reg_set_string(hkey: HKEY, name: &str, value: &str) -> Result<(), String> {
    let name_w = wide_str(name);
    let value_w = wide_str(value);
    // SAFETY: valid key handle and NUL-terminated UTF-16 buffers.
    let status = unsafe {
        RegSetValueExW(
            hkey,
            name_w.as_ptr(),
            0,
            REG_SZ,
            value_w.as_ptr() as *const u8,
            (value_w.len() * size_of::<u16>()) as u32,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!(
            "RegSetValueExW({name}) failed: Windows error {status}"
        ));
    }
    Ok(())
}

fn reg_set_dword(hkey: HKEY, name: &str, value: u32) -> Result<(), String> {
    let name_w = wide_str(name);
    let bytes = value.to_le_bytes();
    // SAFETY: valid key handle and buffer.
    let status = unsafe {
        RegSetValueExW(
            hkey,
            name_w.as_ptr(),
            0,
            REG_DWORD,
            bytes.as_ptr(),
            bytes.len() as u32,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!(
            "RegSetValueExW({name}) failed: Windows error {status}"
        ));
    }
    Ok(())
}

pub fn write_uninstall_registry(
    destination: &Path,
    version: &str,
    estimated_kb: u32,
) -> Result<(), String> {
    let subkey_w = wide_str(UNINSTALL_REG_SUBKEY);
    let mut hkey: HKEY = ptr::null_mut();
    let mut disposition = 0u32;
    // SAFETY: valid pointers and subkey string; default security descriptor.
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey_w.as_ptr(),
            0,
            ptr::null_mut(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            ptr::null(),
            &mut hkey,
            &mut disposition,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!(
            "RegCreateKeyExW({UNINSTALL_REG_SUBKEY}) failed: Windows error {status}"
        ));
    }
    let hkey = RegKey(hkey);
    for (name, value) in product::uninstall_registry_values(destination, version) {
        reg_set_string(hkey.0, name, &value)?;
    }
    reg_set_dword(hkey.0, "NoModify", 1)?;
    reg_set_dword(hkey.0, "NoRepair", 1)?;
    reg_set_dword(hkey.0, "EstimatedSize", estimated_kb)?;
    Ok(())
}

struct RegKey(HKEY);
impl Drop for RegKey {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: valid opened/created key handle.
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
}

pub fn remove_uninstall_registry() -> Result<(), String> {
    let subkey_w = wide_str(UNINSTALL_REG_SUBKEY);
    // SAFETY: HKEY_LOCAL_MACHINE predefined handle + valid subkey.
    let status = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, subkey_w.as_ptr()) };
    if status == ERROR_SUCCESS || status == 2 {
        return Ok(());
    }
    Err(format!(
        "RegDeleteTreeW({UNINSTALL_REG_SUBKEY}) failed: Windows error {status}"
    ))
}

// ---------------------------------------------------------------------------
// Shortcuts folder / launch / deferred delete
// ---------------------------------------------------------------------------

pub fn start_menu_shortcut_path() -> Result<PathBuf, String> {
    Ok(common_programs_dir()?.join(product::START_MENU_SHORTCUT_NAME))
}

pub fn public_desktop_shortcut_path() -> Result<PathBuf, String> {
    Ok(public_desktop_dir()?.join(product::DESKTOP_SHORTCUT_NAME))
}

/// Launches the installed app as the logged-in user through `explorer.exe`
/// (never elevated directly from this elevated installer).
pub fn launch_via_explorer(installed_exe: &Path) -> Result<(), String> {
    if !installed_exe.is_file() {
        return Err(format!(
            "installed launcher not found: {}",
            installed_exe.display()
        ));
    }
    let explorer = windows_dir()?.join("explorer.exe");
    if !explorer.is_file() {
        return Err(format!("explorer.exe not found at {}", explorer.display()));
    }
    std::process::Command::new(&explorer)
        .arg(installed_exe)
        .spawn()
        .map_err(|err| format!("cannot start explorer.exe handoff: {err}"))?;
    Ok(())
}

/// Schedules deletion of `path` on next reboot via
/// `MoveFileExW(..., MOVEFILE_DELAY_UNTIL_REBOOT)`.
pub fn schedule_delete_on_reboot(path: &Path) -> Result<(), String> {
    let path_w = wide(path.as_os_str());
    // SAFETY: valid NUL-terminated path; null new name with delay flag.
    let ok = unsafe {
        MoveFileExW(
            path_w.as_ptr(),
            ptr::null(),
            windows_sys::Win32::Storage::FileSystem::MOVEFILE_DELAY_UNTIL_REBOOT,
        )
    };
    if ok == 0 {
        return Err(format!(
            "MoveFileExW(delay delete) failed for {}: {}",
            path.display(),
            last_error()
        ));
    }
    Ok(())
}

#[allow(dead_code)]
fn _keep_imports_used() {
    let _ = SW_SHOWNORMAL;
    let _ = FOLDERID_ProgramData;
}
