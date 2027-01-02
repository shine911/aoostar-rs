// SPDX-License-Identifier: MIT OR Apache-2.0

//! Windows LocalSystem helper service implementation.
//!
//! All `unsafe` Win32 FFI is scoped to this module (`#![allow(unsafe_code)]`);
//! the crate root keeps `#![deny(unsafe_code)]` for everything else.
//!
//! The service:
//! - verifies its own admin-only install directory with [`crate::guard`] before
//!   `--install-service` and at service startup;
//! - creates the `Global\AOOSTAR_HW_STATS_SC` mapping with the explicit
//!   [`crate::HELPER_SHM_SDDL`] DACL before launching HwBridge;
//! - listens on `\\.\pipe\aoostar-helper` with [`crate::PIPE_SDDL`], validates
//!   each client (interactive session, executable is the canonical
//!   `<install_dir>\aster-launcher.exe`), enforces message-size/rate limits and
//!   serves only the fixed protocol actions;
//! - launches/supervises the fixed `<install_dir>\hwbridge\HwBridge.exe
//!   --shm-global <refresh>` child (absolute path, fixed cwd, sanitized env,
//!   redirected logs, kill-on-close job object) and performs fixed UART PnP
//!   recovery via `aster_launcher_core::device::restart_uart`.

#![allow(unsafe_code)]

use crate::{
    HELPER_SHM_SDDL, HELPER_VERSION, HWBRIDGE_STALE_AFTER_MS, HelperAction, HelperResponse,
    HelperStatus, PIPE_NAME, PIPE_SDDL, PROTOCOL_VERSION, RateLimiter, SERVICE_DISPLAY_NAME,
    SERVICE_NAME, decode_request, encode_response, guard, helper_log_path, hwbridge_log_path,
    slot0_status_fresh, validate_refresh_secs, validate_request,
};
use aster_hwstats::{HELPER_REGION_NAME, REGION_SIZE};
use aster_launcher_core::device;
use std::ffi::{OsStr, OsString};
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_MORE_DATA, ERROR_NO_DATA,
    ERROR_PIPE_CONNECTED, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST,
    ERROR_SERVICE_EXISTS, ERROR_SERVICE_EXISTS_AS_NON_PACKAGED_SERVICE, ERROR_SERVICE_NOT_ACTIVE,
    ERROR_SERVICE_SPECIFIC_ERROR, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows_sys::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_ELEVATION, TOKEN_QUERY,
    TokenElevation,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile,
    WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READWRITE,
    UnmapViewOfFile,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    PIPE_READMODE_MESSAGE, PIPE_TYPE_MESSAGE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
    CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
    RegisterServiceCtrlHandlerExW, SC_ACTION, SC_ACTION_RESTART, SC_HANDLE, SC_MANAGER_CONNECT,
    SC_MANAGER_CREATE_SERVICE, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP, SERVICE_ALL_ACCESS,
    SERVICE_AUTO_START, SERVICE_CONFIG_FAILURE_ACTIONS, SERVICE_CONTROL_SHUTDOWN,
    SERVICE_CONTROL_STOP, SERVICE_ERROR_NORMAL, SERVICE_FAILURE_ACTIONSW, SERVICE_QUERY_STATUS,
    SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_HANDLE, SERVICE_STOP,
    SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
    SetServiceStatus, StartServiceCtrlDispatcherW, StartServiceW,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateEventW, GetCurrentProcess, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, SetEvent,
    WaitForMultipleObjects, WaitForSingleObject,
};

const PIPE_BUFFER_SIZE: u32 = 8192;
const REQUEST_READ_TIMEOUT_MS: u32 = 5000;
const RESPONSE_WRITE_TIMEOUT_MS: u32 = 5000;
const CLIENT_CONNECT_TIMEOUT_MS: u32 = 1000;
const SERVICE_START_TIMEOUT_MS: u32 = 10_000;
const HWBRIDGE_RESTART_DELAY: Duration = Duration::from_secs(2);
const HWBRIDGE_FAILURE_RETRY_DELAY: Duration = Duration::from_secs(5);

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn wide_str(value: &str) -> Vec<u16> {
    wide(OsStr::new(value))
}

fn last_error() -> std::io::Error {
    std::io::Error::last_os_error()
}

pub(crate) fn log_line(message: &str) {
    crate::logging::append_line_best_effort(&helper_log_path(), message);
}

fn log_line_to(path: &Path, message: &str) {
    crate::logging::append_line_best_effort(path, message);
}

fn current_exe_path() -> Result<PathBuf, String> {
    std::env::current_exe()
        .map_err(|err| format!("cannot determine current executable path: {err}"))
}

// ---------------------------------------------------------------------------
// CLI / SCM installation
// ---------------------------------------------------------------------------

pub(crate) fn cli_main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--install-service") => match install_service() {
            Ok(()) => {
                println!(
                    "{SERVICE_NAME} installed and running (LocalSystem, auto-start, restart-on-failure)"
                );
                0
            }
            Err(err) => {
                log_line(&format!("--install-service failed: {err}"));
                eprintln!("aster-helper: {err}");
                2
            }
        },
        Some("--uninstall-service") => match uninstall_service() {
            Ok(()) => {
                println!("{SERVICE_NAME} stopped and removed");
                0
            }
            Err(err) => {
                log_line(&format!("--uninstall-service failed: {err}"));
                eprintln!("aster-helper: {err}");
                2
            }
        },
        Some("--check-destination") => {
            if args.len() != 2 || args[1].is_empty() {
                eprintln!("aster-helper: --check-destination requires exactly one path argument");
                print_usage();
                return 2;
            }
            // Read-only preflight: never initialize service/logs or write.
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
        Some("--version") => {
            println!("aster-helper {HELPER_VERSION} (protocol {PROTOCOL_VERSION})");
            0
        }
        Some("--help") | Some("-h") => {
            print_usage();
            0
        }
        Some(other) => {
            eprintln!("aster-helper: unknown argument '{other}'");
            print_usage();
            2
        }
        None => run_service_dispatcher(),
    }
}

fn print_usage() {
    println!(
        "aster-helper {HELPER_VERSION} (protocol {PROTOCOL_VERSION})\n\
         AOOSTAR LCD Windows helper service\n\
         \n\
         Usage:\n\
           aster-helper --install-service     (elevated) register/update/start the service\n\
           aster-helper --uninstall-service   (elevated) stop and delete the service\n\
           aster-helper --check-destination <path>  read-only ACL/ancestor/reparse preflight\n\
           aster-helper --version\n\
           aster-helper                       (started by the Windows SCM)"
    );
}

fn require_elevated() -> Result<(), String> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: GetCurrentProcess/OpenProcessToken with a valid out pointer.
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if ok == 0 {
        return Err(format!("cannot query process token: {}", last_error()));
    }
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut returned = 0u32;
    // SAFETY: token is valid; buffer size matches TOKEN_ELEVATION.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut TOKEN_ELEVATION as *mut core::ffi::c_void,
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    };
    // SAFETY: token is owned by this function.
    unsafe {
        CloseHandle(token);
    }
    if ok == 0 {
        return Err(format!(
            "cannot read elevation token information: {}",
            last_error()
        ));
    }
    if elevation.TokenIsElevated == 0 {
        return Err(
            "administrator privileges are required; run this command from an elevated PowerShell \
             (right-click PowerShell -> Run as administrator)"
                .to_string(),
        );
    }
    Ok(())
}

pub(crate) enum ServiceQuery {
    NotInstalled,
    Stopped,
    Running,
    Pending(u32),
    Error(String),
}

/// Queries the SCM for the helper service status. Never panics.
pub(crate) fn query_service_state() -> ServiceQuery {
    let name_w = wide_str(SERVICE_NAME);
    // SAFETY: null machine/database names are allowed for the local SCM.
    let scm = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        return ServiceQuery::Error(format!("OpenSCManagerW failed: {}", last_error()));
    }
    // SAFETY: valid SCM handle and service name.
    let service = unsafe { OpenServiceW(scm, name_w.as_ptr(), SERVICE_QUERY_STATUS) };
    if service.is_null() {
        let err = last_error();
        // SAFETY: scm is valid.
        unsafe {
            CloseServiceHandle(scm);
        }
        if err.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) {
            return ServiceQuery::NotInstalled;
        }
        return ServiceQuery::Error(format!("OpenServiceW failed: {err}"));
    }
    // SAFETY: SERVICE_STATUS is a plain C struct; zero-initializing is valid.
    let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: valid service handle and out pointer.
    let ok = unsafe { QueryServiceStatus(service, &mut status) };
    let query_err = if ok == 0 {
        Some(last_error().to_string())
    } else {
        None
    };
    let state = status.dwCurrentState;
    // SAFETY: valid handles.
    unsafe {
        CloseServiceHandle(service);
        CloseServiceHandle(scm);
    }
    if let Some(err) = query_err {
        return ServiceQuery::Error(format!("QueryServiceStatus failed: {err}"));
    }
    match state {
        SERVICE_RUNNING => ServiceQuery::Running,
        SERVICE_STOPPED => ServiceQuery::Stopped,
        other => ServiceQuery::Pending(other),
    }
}

fn wait_for_service_state(service: SC_HANDLE, desired: u32, timeout_ms: u32) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
    loop {
        // SAFETY: zero-initialized C struct.
        let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
        // SAFETY: valid service handle + out pointer.
        if unsafe { QueryServiceStatus(service, &mut status) } == 0 {
            return Err(format!(
                "QueryServiceStatus failed while waiting for state {desired}: {}",
                last_error()
            ));
        }
        if status.dwCurrentState == desired {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timed out waiting for service state {desired} (current state {})",
                status.dwCurrentState
            ));
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn stop_service_if_running(service: SC_HANDLE) -> Result<(), String> {
    // SAFETY: zero-initialized C struct.
    let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: valid service handle + out pointer.
    if unsafe { QueryServiceStatus(service, &mut status) } == 0 {
        return Err(format!("QueryServiceStatus failed: {}", last_error()));
    }
    if status.dwCurrentState == SERVICE_STOPPED {
        return Ok(());
    }
    if status.dwCurrentState != SERVICE_STOP_PENDING {
        // SAFETY: valid service handle.
        let ok = unsafe { ControlService(service, SERVICE_CONTROL_STOP, &mut status) };
        if ok == 0 {
            let err = last_error();
            if err.raw_os_error() != Some(ERROR_SERVICE_NOT_ACTIVE as i32) {
                return Err(format!("cannot stop existing service: {err}"));
            }
        }
    }
    wait_for_service_state(service, SERVICE_STOPPED, SERVICE_START_TIMEOUT_MS)
}

fn install_service() -> Result<(), String> {
    let exe = current_exe_path()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let install_dir = crate::install_root_from_exe(&exe)?;
    guard::verify_install_dir()
        .map_err(|reason| format!("refusing to install helper service: {reason}"))?;
    require_elevated()?;
    guard::ensure_program_data_logs()
        .map_err(|reason| format!("cannot prepare helper ProgramData logs: {reason}"))?;

    let binary_path = format!("\"{}\"", exe.display());
    let name_w = wide_str(SERVICE_NAME);
    let display_w = wide_str(SERVICE_DISPLAY_NAME);
    let binary_w = wide_str(&binary_path);

    // SAFETY: null machine/database names for local SCM.
    let scm = unsafe {
        OpenSCManagerW(
            std::ptr::null(),
            std::ptr::null(),
            SC_MANAGER_CREATE_SERVICE | SC_MANAGER_CONNECT,
        )
    };
    if scm.is_null() {
        return Err(format!("OpenSCManagerW failed: {}", last_error()));
    }

    // SAFETY: CreateServiceW with valid pointers/null optionals.
    let mut service = unsafe {
        CreateServiceW(
            scm,
            name_w.as_ptr(),
            display_w.as_ptr(),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            binary_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    let created = !service.is_null();
    if service.is_null() {
        let err = last_error();
        let exists = matches!(
            err.raw_os_error(),
            Some(code)
                if code == ERROR_SERVICE_EXISTS as i32
                    || code == ERROR_SERVICE_EXISTS_AS_NON_PACKAGED_SERVICE as i32
        );
        if !exists {
            // SAFETY: scm is valid.
            unsafe {
                CloseServiceHandle(scm);
            }
            return Err(format!("CreateServiceW failed: {err}"));
        }
        // Existing service: stop it, then update its config (idempotent update).
        // SAFETY: valid scm + name.
        service = unsafe { OpenServiceW(scm, name_w.as_ptr(), SERVICE_ALL_ACCESS) };
        if service.is_null() {
            let err = last_error();
            // SAFETY: scm is valid.
            unsafe {
                CloseServiceHandle(scm);
            }
            return Err(format!("OpenServiceW failed: {err}"));
        }
        if let Err(err) = stop_service_if_running(service) {
            // SAFETY: handles valid.
            unsafe {
                CloseServiceHandle(service);
                CloseServiceHandle(scm);
            }
            return Err(err);
        }
        // SAFETY: valid service handle and strings.
        let ok = unsafe {
            ChangeServiceConfigW(
                service,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_AUTO_START,
                SERVICE_ERROR_NORMAL,
                binary_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                display_w.as_ptr(),
            )
        };
        if ok == 0 {
            let err = last_error();
            // SAFETY: handles valid.
            unsafe {
                CloseServiceHandle(service);
                CloseServiceHandle(scm);
            }
            return Err(format!("ChangeServiceConfigW failed: {err}"));
        }
    }

    // Recovery actions: restart on failure (5s / 15s / 60s).
    let mut actions = [
        SC_ACTION {
            Type: SC_ACTION_RESTART,
            Delay: 5000,
        },
        SC_ACTION {
            Type: SC_ACTION_RESTART,
            Delay: 15000,
        },
        SC_ACTION {
            Type: SC_ACTION_RESTART,
            Delay: 60000,
        },
    ];
    let failure_actions = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 24 * 60 * 60,
        lpRebootMsg: std::ptr::null_mut(),
        lpCommand: std::ptr::null_mut(),
        cActions: actions.len() as u32,
        lpsaActions: actions.as_mut_ptr(),
    };
    // SAFETY: valid handle + properly sized struct.
    let ok = unsafe {
        ChangeServiceConfig2W(
            service,
            SERVICE_CONFIG_FAILURE_ACTIONS,
            &failure_actions as *const SERVICE_FAILURE_ACTIONSW as *const core::ffi::c_void,
        )
    };
    if ok == 0 {
        let err = last_error();
        // SAFETY: handles valid.
        unsafe {
            CloseServiceHandle(service);
            CloseServiceHandle(scm);
        }
        return Err(format!(
            "ChangeServiceConfig2W(failure actions) failed: {err}"
        ));
    }

    // SAFETY: valid service handle.
    let started = unsafe { StartServiceW(service, 0, std::ptr::null()) };
    if started == 0 {
        let err = last_error();
        if err.raw_os_error() != Some(ERROR_SERVICE_ALREADY_RUNNING as i32) {
            // SAFETY: handles valid.
            unsafe {
                CloseServiceHandle(service);
                CloseServiceHandle(scm);
            }
            return Err(format!("StartServiceW failed: {err}"));
        }
    }
    let wait_result = wait_for_service_state(service, SERVICE_RUNNING, SERVICE_START_TIMEOUT_MS);
    // SAFETY: handles valid.
    unsafe {
        CloseServiceHandle(service);
        CloseServiceHandle(scm);
    }
    wait_result?;
    log_line(&format!(
        "service installed/updated from {} (root {}, created={created}) and started",
        exe.display(),
        install_dir.display()
    ));
    Ok(())
}

fn uninstall_service() -> Result<(), String> {
    require_elevated()?;
    let name_w = wide_str(SERVICE_NAME);
    // SAFETY: null machine/database names for local SCM.
    let scm = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        return Err(format!("OpenSCManagerW failed: {}", last_error()));
    }
    // SAFETY: valid scm + name.
    let service = unsafe {
        OpenServiceW(
            scm,
            name_w.as_ptr(),
            SERVICE_STOP | SERVICE_QUERY_STATUS | DELETE,
        )
    };
    if service.is_null() {
        let err = last_error();
        // SAFETY: scm is valid.
        unsafe {
            CloseServiceHandle(scm);
        }
        if err.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) {
            return Ok(());
        }
        return Err(format!("OpenServiceW failed: {err}"));
    }
    if let Err(err) = stop_service_if_running(service) {
        // SAFETY: handles valid.
        unsafe {
            CloseServiceHandle(service);
            CloseServiceHandle(scm);
        }
        return Err(err);
    }
    // SAFETY: valid service handle.
    let deleted = unsafe { DeleteService(service) };
    let delete_err = if deleted == 0 {
        Some(last_error().to_string())
    } else {
        None
    };
    // SAFETY: handles valid.
    unsafe {
        CloseServiceHandle(service);
        CloseServiceHandle(scm);
    }
    if let Some(err) = delete_err {
        return Err(format!("DeleteService failed: {err}"));
    }
    log_line("service stopped and deleted");
    Ok(())
}

// ---------------------------------------------------------------------------
// Shared memory / job / HwBridge supervision
// ---------------------------------------------------------------------------

struct GlobalMapping {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

impl GlobalMapping {
    fn create() -> Result<Self, String> {
        let sddl_w = wide_str(HELPER_SHM_SDDL);
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let mut descriptor_size = 0u32;
        // SAFETY: valid SDDL string and out pointers.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_w.as_ptr(),
                1, // SDDL_REVISION_1
                &mut descriptor,
                &mut descriptor_size,
            )
        };
        if ok == 0 {
            return Err(format!(
                "cannot build helper shared-memory DACL: {}",
                last_error()
            ));
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let name_w = wide_str(HELPER_REGION_NAME);
        let high = ((REGION_SIZE as u64) >> 32) as u32;
        let low = (REGION_SIZE as u64) as u32;
        // SAFETY: valid SA/SDDL and NUL-terminated name.
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                &sa,
                PAGE_READWRITE,
                high,
                low,
                name_w.as_ptr(),
            )
        };
        // SAFETY: descriptor from ConvertStringSecurityDescriptor... owned here.
        unsafe {
            LocalFree(descriptor as HLOCAL);
        }
        if handle.is_null() {
            return Err(format!(
                "CreateFileMappingW({HELPER_REGION_NAME}) failed: {}",
                last_error()
            ));
        }
        // SAFETY: valid mapping handle.
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, REGION_SIZE) };
        if view.Value.is_null() {
            let err = last_error();
            // SAFETY: handle valid.
            unsafe {
                CloseHandle(handle);
            }
            return Err(format!("MapViewOfFile({HELPER_REGION_NAME}) failed: {err}"));
        }
        Ok(Self { handle, view })
    }

    fn slot0_fresh(&self, now_ms: u64) -> bool {
        // SAFETY: view maps REGION_SIZE readable bytes owned by self.
        let bytes =
            unsafe { std::slice::from_raw_parts(self.view.Value as *const u8, REGION_SIZE) };
        slot0_status_fresh(bytes, now_ms, HWBRIDGE_STALE_AFTER_MS)
    }
}

impl Drop for GlobalMapping {
    fn drop(&mut self) {
        // SAFETY: both handles/pointer were created by this struct.
        unsafe {
            UnmapViewOfFile(self.view);
            CloseHandle(self.handle);
        }
    }
}

fn create_kill_on_close_job() -> Result<HANDLE, String> {
    // SAFETY: null attributes/name create an unnamed private job.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(format!("CreateJobObjectW failed: {}", last_error()));
    }
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: valid job handle and correctly sized struct.
    let ok = unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION as *const core::ffi::c_void,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ok == 0 {
        let err = last_error();
        // SAFETY: job handle valid.
        unsafe {
            CloseHandle(job);
        }
        return Err(format!("SetInformationJobObject failed: {err}"));
    }
    Ok(job)
}

struct HelperRuntime {
    install_dir: PathBuf,
    hwbridge_exe: PathBuf,
    hwbridge_dir: PathBuf,
    job: Option<HANDLE>,
    mapping: Option<GlobalMapping>,
    child: Option<Child>,
    sensors_requested: bool,
    refresh_secs: Option<u16>,
    next_restart_at: Option<Instant>,
    last_error: Option<String>,
    log_path: PathBuf,
    hwbridge_log_path: PathBuf,
}

impl HelperRuntime {
    fn new(install_dir: PathBuf, mapping: GlobalMapping) -> Self {
        let hwbridge_dir = install_dir.join("hwbridge");
        let hwbridge_exe = hwbridge_dir.join("HwBridge.exe");
        let hwbridge_log_path = hwbridge_log_path();
        let log_path = helper_log_path();
        let job = match create_kill_on_close_job() {
            Ok(job) => Some(job),
            Err(err) => {
                log_line_to(
                    &log_path,
                    &format!("service: job object unavailable: {err}"),
                );
                None
            }
        };
        Self {
            install_dir,
            hwbridge_exe,
            hwbridge_dir,
            job,
            mapping: Some(mapping),
            child: None,
            sensors_requested: false,
            refresh_secs: None,
            next_restart_at: None,
            last_error: None,
            log_path,
            hwbridge_log_path,
        }
    }

    fn log(&self, message: &str) {
        log_line_to(&self.log_path, message);
    }

    fn status(&mut self) -> HelperStatus {
        self.supervise();
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let fresh = self.child.is_some()
            && self
                .mapping
                .as_ref()
                .is_some_and(|mapping| mapping.slot0_fresh(now_ms));
        HelperStatus {
            protocol_version: PROTOCOL_VERSION,
            helper_version: HELPER_VERSION.to_string(),
            hwbridge_running: self.child.is_some(),
            sensors_healthy: fresh,
            sensors_refresh_secs: self.refresh_secs,
            sensors_requested: self.sensors_requested,
            uart_recovery_available: true,
            last_error: self.last_error.clone(),
        }
    }

    fn refresh_child_state(&mut self) {
        let exit = match self.child.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => Some(Ok(status)),
                Ok(None) => None,
                Err(err) => Some(Err(err.to_string())),
            },
            None => None,
        };
        match exit {
            Some(Ok(status)) => {
                self.child = None;
                let message = format!("HwBridge exited ({status})");
                self.log(&message);
                self.last_error = Some(message);
                self.next_restart_at = if self.sensors_requested {
                    Some(Instant::now() + HWBRIDGE_RESTART_DELAY)
                } else {
                    None
                };
            }
            Some(Err(err)) => {
                self.child = None;
                let message = format!("HwBridge wait failed: {err}");
                self.log(&message);
                self.last_error = Some(message);
                self.next_restart_at = if self.sensors_requested {
                    Some(Instant::now() + HWBRIDGE_RESTART_DELAY)
                } else {
                    None
                };
            }
            None => {}
        }
    }

    fn supervise(&mut self) {
        self.refresh_child_state();
        if self.child.is_none() && self.sensors_requested {
            let due = self.next_restart_at.is_none_or(|at| Instant::now() >= at);
            if due {
                if let Err(err) = self.spawn_hwbridge() {
                    self.log(&format!("HwBridge restart failed: {err}"));
                    self.last_error = Some(err);
                    self.next_restart_at = Some(Instant::now() + HWBRIDGE_FAILURE_RETRY_DELAY);
                }
            }
        }
    }

    fn stop_hwbridge(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
            self.log("HwBridge stopped");
        }
    }

    fn spawn_hwbridge(&mut self) -> Result<(), String> {
        let refresh = self
            .refresh_secs
            .ok_or_else(|| "no refresh interval selected".to_string())?;
        validate_refresh_secs(refresh)?;
        if !self.hwbridge_exe.is_file() {
            return Err(format!(
                "fixed HwBridge path {} does not exist",
                self.hwbridge_exe.display()
            ));
        }
        // Verify the ProgramData log directory/file (owner/DACL/reparse/
        // hardlink) and open a safe append handle; rotation happens inside
        // the verified path. If unsafe, refuse to spawn rather than write to
        // an attacker-controlled location.
        let log_file = crate::logging::open_hwbridge_log(&self.hwbridge_log_path)?;
        let log_file_err = log_file
            .try_clone()
            .map_err(|err| format!("cannot clone hwbridge log handle: {err}"))?;

        let system_root = std::env::var_os("SystemRoot")
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| OsString::from(r"C:\Windows"));
        let system_root_str = system_root.to_string_lossy().into_owned();
        let path_env = format!(r"{system_root_str}\System32;{system_root_str}");

        // std::process::Command spawns via CreateProcessW (never a shell);
        // fixed absolute exe path, fixed admin-only working directory and a
        // sanitized environment (only SystemRoot/windir/PATH).
        let mut command = Command::new(&self.hwbridge_exe);
        command
            .arg("--shm-global")
            .arg(refresh.to_string())
            .current_dir(&self.hwbridge_dir)
            .env_clear()
            .env("SystemRoot", &system_root)
            .env("windir", &system_root)
            .env("PATH", &path_env)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log_file))
            .stderr(Stdio::from(log_file_err))
            .creation_flags(CREATE_NO_WINDOW);
        let child = command
            .spawn()
            .map_err(|err| format!("failed to start {}: {err}", self.hwbridge_exe.display()))?;
        if let Some(job) = self.job {
            // SAFETY: valid job handle + child process handle.
            let ok = unsafe { AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) };
            if ok == 0 {
                self.log(&format!(
                    "job: AssignProcessToJobObject(HwBridge) failed: {}",
                    last_error()
                ));
            }
        }
        self.log(&format!(
            "HwBridge started from {} (refresh={refresh}s, pid={})",
            self.hwbridge_exe.display(),
            child.id()
        ));
        self.child = Some(child);
        self.last_error = None;
        self.next_restart_at = None;
        Ok(())
    }

    fn ensure_sensors(&mut self, refresh_secs: u16) -> Result<(), String> {
        validate_refresh_secs(refresh_secs)?;
        self.refresh_child_state();
        self.sensors_requested = true;
        if self.child.is_some() && self.refresh_secs == Some(refresh_secs) {
            return Ok(());
        }
        self.stop_hwbridge();
        self.refresh_secs = Some(refresh_secs);
        self.next_restart_at = None;
        if let Err(err) = self.spawn_hwbridge() {
            self.last_error = Some(err.clone());
            self.next_restart_at = Some(Instant::now() + HWBRIDGE_FAILURE_RETRY_DELAY);
            self.log(&format!("EnsureSensors({refresh_secs}s) failed: {err}"));
            return Err(err);
        }
        self.log(&format!("EnsureSensors(refresh={refresh_secs}s) ok"));
        Ok(())
    }

    fn stop_sensors(&mut self) {
        self.sensors_requested = false;
        self.refresh_secs = None;
        self.next_restart_at = None;
        self.stop_hwbridge();
        self.last_error = None;
        self.log("EnsureSensors stopped by StopSensors");
    }

    fn restart_uart(&mut self) -> Result<String, String> {
        self.log("RestartUart requested");
        match device::restart_uart(device::AOOSTAR_UART_VID, device::AOOSTAR_UART_PID) {
            Ok(device::RestartMethod::Reset) => {
                let message = "USB UART reset (CM_Reset_Device) succeeded".to_string();
                self.log(&message);
                Ok(message)
            }
            Ok(device::RestartMethod::RemoveRescan) => {
                let message = "USB UART re-enumerated (remove + rescan) succeeded".to_string();
                self.log(&message);
                Ok(message)
            }
            Err(failure) => {
                let message = format!("USB UART restart failed: {failure:?}");
                self.log(&message);
                Err(message)
            }
        }
    }

    fn handle_action(&mut self, action: HelperAction) -> HelperResponse {
        match action {
            HelperAction::Ping | HelperAction::GetStatus => {
                let status = self.status();
                HelperResponse::ok(status)
            }
            HelperAction::EnsureSensors { refresh_secs } => match self.ensure_sensors(refresh_secs)
            {
                Ok(()) => {
                    let status = self.status();
                    HelperResponse::ok(status)
                }
                Err(err) => {
                    let status = self.status();
                    HelperResponse::error(err, Some(status))
                }
            },
            HelperAction::StopSensors => {
                self.stop_sensors();
                let status = self.status();
                HelperResponse::ok(status)
            }
            HelperAction::RestartUart => match self.restart_uart() {
                Ok(_) => {
                    let status = self.status();
                    HelperResponse::ok(status)
                }
                Err(err) => {
                    let status = self.status();
                    HelperResponse::error(err, Some(status))
                }
            },
        }
    }
}

impl Drop for HelperRuntime {
    fn drop(&mut self) {
        self.stop_hwbridge();
        if let Some(job) = self.job.take() {
            // SAFETY: job handle owned by this struct.
            unsafe {
                CloseHandle(job);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Named pipe server
// ---------------------------------------------------------------------------

enum WaitOutcome {
    Complete(u32),
    Stopped,
    Timeout,
}

// SAFETY: caller provides valid handles and an initialized OVERLAPPED whose
// hEvent is a valid manual-reset event handle.
unsafe fn wait_overlapped(
    handle: HANDLE,
    ov: *mut OVERLAPPED,
    event: HANDLE,
    stop_event: HANDLE,
    timeout_ms: u32,
) -> Result<WaitOutcome, String> {
    let handles = [stop_event, event];
    let use_stop = !stop_event.is_null();
    let (count, ptr) = if use_stop {
        (2u32, handles.as_ptr())
    } else {
        (1u32, handles[1..].as_ptr())
    };
    let result = unsafe { WaitForMultipleObjects(count, ptr, 0, timeout_ms) };
    if use_stop && result == WAIT_OBJECT_0 {
        return Ok(WaitOutcome::Stopped);
    }
    let event_result = if use_stop {
        WAIT_OBJECT_0 + 1
    } else {
        WAIT_OBJECT_0
    };
    if result == event_result {
        let mut transferred = 0u32;
        // SAFETY: valid handle/overlapped/out pointer.
        let ok = unsafe { GetOverlappedResult(handle, ov, &mut transferred, 0) };
        if ok == 0 {
            return Err(format!("overlapped I/O failed: {}", last_error()));
        }
        return Ok(WaitOutcome::Complete(transferred));
    }
    if result == WAIT_TIMEOUT {
        return Ok(WaitOutcome::Timeout);
    }
    Err(format!("WaitForMultipleObjects failed: {}", last_error()))
}

fn io_error_is_disconnect(err: &std::io::Error) -> bool {
    matches!(
        err.raw_os_error(),
        Some(code) if code == ERROR_BROKEN_PIPE as i32 || code == ERROR_NO_DATA as i32
    )
}

// SAFETY: `pipe` is a valid overlapped named-pipe handle.
unsafe fn read_message(
    pipe: HANDLE,
    stop_event: HANDLE,
    timeout_ms: u32,
) -> Result<Option<Vec<u8>>, String> {
    // SAFETY: zero-initialized C struct is valid.
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if event.is_null() {
        return Err(format!("CreateEventW failed: {}", last_error()));
    }
    ov.hEvent = event;
    let mut buffer = vec![0u8; PIPE_BUFFER_SIZE as usize];
    let mut read = 0u32;
    // SAFETY: valid pipe handle, buffer, and overlapped struct.
    let ok = unsafe {
        ReadFile(
            pipe,
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            &mut read,
            &mut ov,
        )
    };
    let bytes = if ok != 0 {
        read
    } else {
        let err = last_error();
        match err.raw_os_error() {
            Some(code) if code == ERROR_IO_PENDING as i32 => {
                match unsafe { wait_overlapped(pipe, &mut ov, event, stop_event, timeout_ms) }? {
                    WaitOutcome::Complete(n) => n,
                    WaitOutcome::Stopped => {
                        // SAFETY: cancel pending I/O and close event.
                        unsafe {
                            CancelIoEx(pipe, &ov);
                            CloseHandle(event);
                        }
                        return Ok(None);
                    }
                    WaitOutcome::Timeout => {
                        // SAFETY: cancel pending I/O and close event.
                        unsafe {
                            CancelIoEx(pipe, &ov);
                            CloseHandle(event);
                        }
                        return Err("timed out waiting for helper request".to_string());
                    }
                }
            }
            Some(code) if code == ERROR_MORE_DATA as i32 => {
                // SAFETY: event owned here.
                unsafe {
                    CloseHandle(event);
                }
                return Err("helper request message too large".to_string());
            }
            _ if io_error_is_disconnect(&err) => {
                // SAFETY: event owned here.
                unsafe {
                    CloseHandle(event);
                }
                return Ok(None);
            }
            _ => {
                // SAFETY: event owned here.
                unsafe {
                    CloseHandle(event);
                }
                return Err(format!("pipe read failed: {err}"));
            }
        }
    };
    // SAFETY: event owned here.
    unsafe {
        CloseHandle(event);
    }
    if bytes == 0 {
        return Ok(None);
    }
    Ok(Some(buffer[..bytes as usize].to_vec()))
}

// SAFETY: `pipe` is a valid overlapped named-pipe handle.
unsafe fn write_message(
    pipe: HANDLE,
    bytes: &[u8],
    stop_event: HANDLE,
    timeout_ms: u32,
) -> Result<(), String> {
    if bytes.is_empty() || bytes.len() > PIPE_BUFFER_SIZE as usize {
        return Err("helper response message has invalid size".to_string());
    }
    // SAFETY: zero-initialized C struct is valid.
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if event.is_null() {
        return Err(format!("CreateEventW failed: {}", last_error()));
    }
    ov.hEvent = event;
    let mut written = 0u32;
    // SAFETY: valid pipe handle, buffer, and overlapped struct.
    let ok = unsafe {
        WriteFile(
            pipe,
            bytes.as_ptr(),
            bytes.len() as u32,
            &mut written,
            &mut ov,
        )
    };
    let result = if ok != 0 {
        Ok(written)
    } else {
        let err = last_error();
        if err.raw_os_error() == Some(ERROR_IO_PENDING as i32) {
            match unsafe { wait_overlapped(pipe, &mut ov, event, stop_event, timeout_ms) }? {
                WaitOutcome::Complete(n) => Ok(n),
                WaitOutcome::Stopped => {
                    // SAFETY: cancel pending I/O.
                    unsafe {
                        CancelIoEx(pipe, &ov);
                    }
                    Err("stopped while writing helper response".to_string())
                }
                WaitOutcome::Timeout => {
                    // SAFETY: cancel pending I/O.
                    unsafe {
                        CancelIoEx(pipe, &ov);
                    }
                    Err("timed out writing helper response".to_string())
                }
            }
        } else {
            Err(format!("pipe write failed: {err}"))
        }
    };
    // SAFETY: event owned here.
    unsafe {
        CloseHandle(event);
    }
    let written = result?;
    if written as usize != bytes.len() {
        return Err(format!(
            "short helper write: {written}/{} bytes",
            bytes.len()
        ));
    }
    Ok(())
}

// SAFETY: `pipe` is a valid named-pipe handle.
unsafe fn validate_client(pipe: HANDLE, install_dir: &Path) -> Result<(), String> {
    let mut pid = 0u32;
    // SAFETY: valid pipe handle and out pointer.
    if unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) } == 0 {
        return Err(format!(
            "GetNamedPipeClientProcessId failed: {}",
            last_error()
        ));
    }
    let mut session = 0u32;
    // SAFETY: valid pid + out pointer.
    if unsafe { ProcessIdToSessionId(pid, &mut session) } == 0 {
        return Err(format!("ProcessIdToSessionId failed: {}", last_error()));
    }
    if session == 0 {
        return Err(format!(
            "client pid {pid} is in session 0 (non-interactive)"
        ));
    }
    // SAFETY: pid from server, query-limited-information access.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err(format!(
            "cannot open client process {pid}: {}",
            last_error()
        ));
    }
    let mut buffer = vec![0u16; 1024];
    let mut size = buffer.len() as u32;
    // SAFETY: valid process handle and writable buffer.
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) };
    // SAFETY: process handle owned here.
    unsafe {
        CloseHandle(process);
    }
    if ok == 0 {
        return Err(format!(
            "QueryFullProcessImageNameW failed for pid {pid}: {}",
            last_error()
        ));
    }
    let client_path = PathBuf::from(OsString::from_wide(&buffer[..size as usize]));
    let expected = install_dir.join("aster-launcher.exe");
    let expected_canon = std::fs::canonicalize(&expected)
        .map_err(|err| format!("cannot canonicalize {}: {err}", expected.display()))?;
    let client_canon = std::fs::canonicalize(&client_path)
        .map_err(|err| format!("cannot canonicalize {}: {err}", client_path.display()))?;
    if !expected_canon
        .to_string_lossy()
        .eq_ignore_ascii_case(&client_canon.to_string_lossy())
    {
        return Err(format!(
            "client executable {} is not the installed launcher {}",
            client_canon.display(),
            expected_canon.display()
        ));
    }
    Ok(())
}

// SAFETY: `pipe` is a valid overlapped named-pipe handle.
unsafe fn handle_client(
    pipe: HANDLE,
    runtime: &mut HelperRuntime,
    limiter: &mut RateLimiter,
    stop_event: HANDLE,
) {
    if let Err(err) = unsafe { validate_client(pipe, &runtime.install_dir) } {
        runtime.log(&format!("pipe: rejected client: {err}"));
        return;
    }
    for _ in 0..32 {
        if !stop_event.is_null() && unsafe { WaitForSingleObject(stop_event, 0) } == WAIT_OBJECT_0 {
            break;
        }
        let message = match unsafe { read_message(pipe, stop_event, REQUEST_READ_TIMEOUT_MS) } {
            Ok(Some(bytes)) => bytes,
            Ok(None) => break,
            Err(err) => {
                if !err.contains("timed out") {
                    runtime.log(&format!("pipe: read failed: {err}"));
                }
                break;
            }
        };
        if !limiter.allow(Instant::now()) {
            runtime.log("pipe: rate limit exceeded");
            let response = HelperResponse::error("rate limit exceeded", Some(runtime.status()));
            if let Ok(data) = encode_response(&response) {
                let _ =
                    unsafe { write_message(pipe, &data, stop_event, RESPONSE_WRITE_TIMEOUT_MS) };
            }
            break;
        }
        let response = match decode_request(&message) {
            Ok(request) => match validate_request(&request) {
                Ok(action) => runtime.handle_action(action),
                Err(err) => {
                    runtime.log(&format!("pipe: rejected request: {err}"));
                    HelperResponse::error(err, Some(runtime.status()))
                }
            },
            Err(err) => {
                runtime.log(&format!("pipe: bad request: {err}"));
                HelperResponse::error(err, Some(runtime.status()))
            }
        };
        let data = match encode_response(&response) {
            Ok(data) => data,
            Err(err) => {
                runtime.log(&format!("pipe: response encode failed: {err}"));
                break;
            }
        };
        if let Err(err) =
            unsafe { write_message(pipe, &data, stop_event, RESPONSE_WRITE_TIMEOUT_MS) }
        {
            if !err.contains("stopped") {
                runtime.log(&format!("pipe: write failed: {err}"));
            }
            break;
        }
    }
}

// SAFETY: pipe name is a valid fixed constant.
unsafe fn create_pipe_instance() -> Result<HANDLE, String> {
    let sddl_w = wide_str(PIPE_SDDL);
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let mut descriptor_size = 0u32;
    // SAFETY: valid SDDL and out pointers.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl_w.as_ptr(),
            1,
            &mut descriptor,
            &mut descriptor_size,
        )
    };
    if ok == 0 {
        return Err(format!("cannot build helper pipe DACL: {}", last_error()));
    }
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let name_w = wide_str(PIPE_NAME);
    // SAFETY: valid name/SDDL pointers.
    let pipe = unsafe {
        CreateNamedPipeW(
            name_w.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            PIPE_BUFFER_SIZE,
            PIPE_BUFFER_SIZE,
            0,
            &sa,
        )
    };
    // SAFETY: descriptor owned here.
    unsafe {
        LocalFree(descriptor as HLOCAL);
    }
    if pipe == INVALID_HANDLE_VALUE {
        return Err(format!(
            "CreateNamedPipeW({PIPE_NAME}) failed: {}",
            last_error()
        ));
    }
    Ok(pipe)
}

// SAFETY: `pipe` is a valid overlapped named-pipe handle.
unsafe fn serve_loop(stop_event: HANDLE, mark_running: impl FnOnce()) -> Result<(), String> {
    let exe = current_exe_path()?;
    let install_dir = crate::install_root_from_exe(&exe)?;
    guard::verify_install_dir()
        .map_err(|reason| format!("install directory guard refused service startup: {reason}"))?;
    guard::ensure_program_data_logs().map_err(|reason| {
        format!("ProgramData logs preparation failed at service startup: {reason}")
    })?;

    let mapping = GlobalMapping::create()?;
    let mut runtime = HelperRuntime::new(install_dir, mapping);
    let mut limiter = RateLimiter::default();
    runtime.log("service started (install dir verified, global shm ready)");
    mark_running();

    while unsafe { WaitForSingleObject(stop_event, 0) } != WAIT_OBJECT_0 {
        let pipe = match unsafe { create_pipe_instance() } {
            Ok(pipe) => pipe,
            Err(err) => {
                runtime.log(&format!("pipe: {err}"));
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        // SAFETY: zero-initialized C struct.
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if event.is_null() {
            runtime.log(&format!("CreateEventW failed: {}", last_error()));
            // SAFETY: pipe handle owned here.
            unsafe {
                CloseHandle(pipe);
            }
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        ov.hEvent = event;
        // SAFETY: valid pipe handle + overlapped struct.
        let connect = unsafe { ConnectNamedPipe(pipe, &mut ov) };
        let mut connected = false;
        let mut stop = false;
        if connect != 0 {
            connected = true;
        } else {
            let err = last_error();
            match err.raw_os_error() {
                Some(code) if code == ERROR_PIPE_CONNECTED as i32 => connected = true,
                Some(code) if code == ERROR_IO_PENDING as i32 => {
                    loop {
                        match unsafe {
                            wait_overlapped(
                                pipe,
                                &mut ov,
                                event,
                                stop_event,
                                CLIENT_CONNECT_TIMEOUT_MS,
                            )
                        } {
                            Ok(WaitOutcome::Complete(_)) => {
                                connected = true;
                                break;
                            }
                            Ok(WaitOutcome::Stopped) => {
                                // SAFETY: cancel pending connect.
                                unsafe {
                                    CancelIoEx(pipe, &ov);
                                }
                                stop = true;
                                break;
                            }
                            Ok(WaitOutcome::Timeout) => {
                                runtime.supervise();
                                continue;
                            }
                            Err(io_err) => {
                                runtime.log(&format!("pipe: connect wait failed: {io_err}"));
                                break;
                            }
                        }
                    }
                }
                _ => {
                    runtime.log(&format!("ConnectNamedPipe failed: {err}"));
                }
            }
        }
        // SAFETY: event owned here.
        unsafe {
            CloseHandle(event);
        }
        if connected {
            unsafe {
                handle_client(pipe, &mut runtime, &mut limiter, stop_event);
                DisconnectNamedPipe(pipe);
            }
        }
        // SAFETY: pipe handle owned here.
        unsafe {
            CloseHandle(pipe);
        }
        if stop {
            break;
        }
        runtime.supervise();
    }
    runtime.stop_hwbridge();
    runtime.log("service stopped");
    Ok(())
}

// ---------------------------------------------------------------------------
// Service dispatcher
// ---------------------------------------------------------------------------

unsafe fn set_service_status(
    handle: SERVICE_STATUS_HANDLE,
    state: u32,
    win32_exit_code: u32,
    service_exit_code: u32,
    wait_hint: u32,
) {
    let controls = if state == SERVICE_RUNNING {
        SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
    } else {
        0
    };
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: controls,
        dwWin32ExitCode: win32_exit_code,
        dwServiceSpecificExitCode: service_exit_code,
        dwCheckPoint: 0,
        dwWaitHint: wait_hint,
    };
    // SAFETY: handle from RegisterServiceCtrlHandlerExW.
    unsafe {
        SetServiceStatus(handle, &status);
    }
}

unsafe extern "system" fn service_ctrl_handler(
    control: u32,
    _event_type: u32,
    _event_data: *mut core::ffi::c_void,
    context: *mut core::ffi::c_void,
) -> u32 {
    if control == SERVICE_CONTROL_STOP || control == SERVICE_CONTROL_SHUTDOWN {
        let stop_event = context as HANDLE;
        if !stop_event.is_null() {
            // SAFETY: stop_event handle created in service_main.
            unsafe {
                SetEvent(stop_event);
            }
        }
    }
    0
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut windows_sys::core::PWSTR) {
    let name_w = wide_str(SERVICE_NAME);
    // SAFETY: manual-reset stop event with no name.
    let stop_event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if stop_event.is_null() {
        return;
    }
    // SAFETY: valid service name, handler and context handle.
    let status_handle = unsafe {
        RegisterServiceCtrlHandlerExW(
            name_w.as_ptr(),
            Some(service_ctrl_handler),
            stop_event as *const core::ffi::c_void,
        )
    };
    if status_handle.is_null() {
        // SAFETY: event owned here.
        unsafe {
            CloseHandle(stop_event);
        }
        return;
    }
    unsafe {
        set_service_status(status_handle, SERVICE_START_PENDING, 0, 0, 3000);
    }
    let result = unsafe {
        serve_loop(stop_event, || {
            set_service_status(status_handle, SERVICE_RUNNING, 0, 0, 0);
        })
    };
    match result {
        Ok(()) => unsafe {
            set_service_status(status_handle, SERVICE_STOPPED, 0, 0, 0);
        },
        Err(err) => {
            crate::guard::debug_output_line(&format!("aster-helper service failed: {err}"));
            log_line(&format!("service failed: {err}"));
            unsafe {
                set_service_status(
                    status_handle,
                    SERVICE_STOPPED,
                    ERROR_SERVICE_SPECIFIC_ERROR,
                    1,
                    0,
                );
            }
        }
    }
    // SAFETY: event owned here.
    unsafe {
        CloseHandle(stop_event);
    }
}

fn run_service_dispatcher() -> i32 {
    let name_w = wide_str(SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name_w.as_ptr() as *mut u16,
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: std::ptr::null_mut(),
            lpServiceProc: None,
        },
    ];
    // SAFETY: valid service table with null terminator.
    let ok = unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
    if ok == 0 {
        let err = last_error();
        eprintln!(
            "aster-helper: failed to connect to the Windows service control manager ({err}). \
             This binary is the AOOSTAR LCD helper service; install/start it with install.ps1 \
             or 'aster-helper --install-service' from an elevated PowerShell."
        );
        return 1;
    }
    0
}
