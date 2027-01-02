// SPDX-License-Identifier: MIT OR Apache-2.0

//! Launcher-side client for the helper named pipe.
//!
//! Every request is wrapped in a thread with `recv_timeout` so a dead or hung
//! service can never block the launcher UI/quit path indefinitely. Windows
//! uses synchronous message-mode pipe I/O; other platforms return a clear
//! Windows-only error (the protocol helpers stay unit-testable on Linux).

#![allow(unsafe_code)]

use crate::{HelperAction, HelperRequest, HelperResponse, PROTOCOL_VERSION};
use std::time::Duration;

/// Default timeout for quick status/ensure/stop requests.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(1500);
/// Timeout for `EnsureSensors` (may spawn a process).
pub const ENSURE_TIMEOUT: Duration = Duration::from_millis(4000);
/// Timeout for `StopSensors` on shutdown/quit (kept short so quit is bounded).
pub const STOP_TIMEOUT: Duration = Duration::from_millis(1000);
/// Timeout for `RestartUart` (helper remove+rescan sleeps ~1.5s per step).
pub const RESTART_UART_TIMEOUT: Duration = Duration::from_millis(10_000);

/// Sends one request with a bounded timeout. Never panics.
pub fn request_with_timeout(
    request: HelperRequest,
    timeout: Duration,
) -> Result<HelperResponse, String> {
    #[cfg(not(windows))]
    {
        let _ = (request, timeout);
        Err("helper service is only available on Windows".to_string())
    }
    #[cfg(windows)]
    {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(imp::request_blocking(&request));
        });
        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(_) => Err(format!(
                "helper request timed out after {} ms",
                timeout.as_millis()
            )),
        }
    }
}

fn make_request(action: HelperAction) -> HelperRequest {
    HelperRequest {
        protocol_version: PROTOCOL_VERSION,
        action,
    }
}

pub fn ping() -> Result<HelperResponse, String> {
    request_with_timeout(make_request(HelperAction::Ping), DEFAULT_TIMEOUT)
}

pub fn get_status() -> Result<HelperResponse, String> {
    request_with_timeout(make_request(HelperAction::GetStatus), DEFAULT_TIMEOUT)
}

pub fn ensure_sensors(refresh_secs: u16) -> Result<HelperResponse, String> {
    request_with_timeout(
        make_request(HelperAction::EnsureSensors { refresh_secs }),
        ENSURE_TIMEOUT,
    )
}

pub fn stop_sensors() -> Result<HelperResponse, String> {
    request_with_timeout(make_request(HelperAction::StopSensors), STOP_TIMEOUT)
}

pub fn restart_uart() -> Result<HelperResponse, String> {
    request_with_timeout(
        make_request(HelperAction::RestartUart),
        RESTART_UART_TIMEOUT,
    )
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::{MAX_MESSAGE_BYTES, PIPE_NAME, decode_response, encode_request};
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PIPE_BUSY, GENERIC_READ,
        GENERIC_WRITE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, OPEN_EXISTING, ReadFile, WriteFile,
    };
    use windows_sys::Win32::System::Pipes::{
        PIPE_READMODE_MESSAGE, SetNamedPipeHandleState, WaitNamedPipeW,
    };

    fn wide(value: &OsStr) -> Vec<u16> {
        value.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn open_pipe() -> Result<windows_sys::Win32::Foundation::HANDLE, String> {
        let pipe_w = wide(OsStr::new(PIPE_NAME));
        let deadline = Instant::now() + Duration::from_millis(1200);
        loop {
            // SAFETY: `pipe_w` is a valid NUL-terminated UTF-16 name; no
            // security attributes or template handle are needed.
            let handle = unsafe {
                CreateFileW(
                    pipe_w.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE {
                return Ok(handle);
            }
            let err = std::io::Error::last_os_error();
            match err.raw_os_error() {
                Some(code) if code == ERROR_FILE_NOT_FOUND as i32 => {
                    return Err("helper service is not running (pipe not found)".to_string());
                }
                Some(code) if code == ERROR_PIPE_BUSY as i32 => {
                    if Instant::now() >= deadline {
                        return Err("helper pipe is busy (timed out waiting)".to_string());
                    }
                    let remaining = deadline
                        .saturating_duration_since(Instant::now())
                        .as_millis()
                        .min(200) as u32;
                    // SAFETY: valid pipe name; timeout in ms.
                    unsafe {
                        WaitNamedPipeW(pipe_w.as_ptr(), remaining.max(1));
                    }
                }
                _ => return Err(format!("cannot open helper pipe: {err}")),
            }
        }
    }

    pub(super) fn request_blocking(request: &HelperRequest) -> Result<HelperResponse, String> {
        let payload = encode_request(request)?;
        let handle = open_pipe()?;

        let result = (|| -> Result<HelperResponse, String> {
            let mode: u32 = PIPE_READMODE_MESSAGE;
            // SAFETY: `handle` is a valid pipe handle; mode pointer valid.
            let ok = unsafe {
                SetNamedPipeHandleState(
                    handle,
                    &mode as *const u32,
                    std::ptr::null(),
                    std::ptr::null(),
                )
            };
            if ok == 0 {
                return Err(format!(
                    "cannot set helper pipe message mode: {}",
                    std::io::Error::last_os_error()
                ));
            }

            let mut written: u32 = 0;
            // SAFETY: payload slice is valid for its length; sync pipe handle
            // uses null OVERLAPPED.
            let ok = unsafe {
                WriteFile(
                    handle,
                    payload.as_ptr(),
                    payload.len() as u32,
                    &mut written,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(format!(
                    "cannot write helper request: {}",
                    std::io::Error::last_os_error()
                ));
            }
            if written as usize != payload.len() {
                return Err(format!(
                    "short helper write: {written}/{} bytes",
                    payload.len()
                ));
            }

            let mut buffer = vec![0u8; MAX_MESSAGE_BYTES + 1024];
            let mut read: u32 = 0;
            // SAFETY: buffer is valid for its length; sync pipe handle uses
            // null OVERLAPPED.
            let ok = unsafe {
                ReadFile(
                    handle,
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    &mut read,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(ERROR_MORE_DATA as i32) {
                    return Err("helper response exceeds message limit".to_string());
                }
                return Err(format!("cannot read helper response: {err}"));
            }
            if read == 0 {
                return Err("helper closed the pipe without a response".to_string());
            }
            let response = decode_response(&buffer[..read as usize])?;
            Ok(response)
        })();

        // SAFETY: handle is owned by this function.
        unsafe {
            CloseHandle(handle);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_shapes_use_protocol_version_and_fixed_actions() {
        let ping = make_request(HelperAction::Ping);
        assert_eq!(ping.protocol_version, PROTOCOL_VERSION);
        assert_eq!(ping.action, HelperAction::Ping);
        let ensure = make_request(HelperAction::EnsureSensors { refresh_secs: 30 });
        assert_eq!(
            ensure.action,
            HelperAction::EnsureSensors { refresh_secs: 30 }
        );
        assert_eq!(STOP_TIMEOUT, Duration::from_millis(1000));
        assert!(RESTART_UART_TIMEOUT > Duration::from_secs(3));
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_client_returns_clear_error() {
        let err = request_with_timeout(make_request(HelperAction::Ping), Duration::from_millis(50))
            .unwrap_err();
        assert!(err.contains("only available on Windows"));
        assert!(ping().is_err());
        assert!(stop_sensors().is_err());
    }
}
