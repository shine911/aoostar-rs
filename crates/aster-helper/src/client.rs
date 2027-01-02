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

#[cfg(any(windows, test))]
fn pipe_open_timeout_error(last_code: Option<i32>) -> String {
    if last_code == Some(231) {
        "helper pipe is busy (timed out waiting)".to_string()
    } else {
        "helper service is not running (pipe not found)".to_string()
    }
}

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
            let _ = tx.send(imp::request_blocking(&request, timeout));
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
    use crate::pipe_policy;
    use crate::{MAX_MESSAGE_BYTES, PIPE_NAME, decode_response, encode_request};
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_MORE_DATA, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, OPEN_EXISTING, ReadFile, WriteFile,
    };
    use windows_sys::Win32::System::Pipes::{PIPE_READMODE_MESSAGE, SetNamedPipeHandleState};

    fn wide(value: &OsStr) -> Vec<u16> {
        value.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn open_pipe(timeout: Duration) -> Result<windows_sys::Win32::Foundation::HANDLE, String> {
        let pipe_w = wide(OsStr::new(PIPE_NAME));
        // Retry briefly for brief gaps between server pipe instances (and for
        // all instances being busy), while staying inside the request timeout.
        let budget_ms = pipe_policy::PIPE_OPEN_RETRY_BUDGET_MS.min(
            timeout
                .saturating_sub(Duration::from_millis(100))
                .as_millis() as u64,
        );
        let deadline = Instant::now() + Duration::from_millis(budget_ms);
        let mut attempt = 0u32;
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
            let code = err.raw_os_error();
            if pipe_policy::is_pipe_open_transient(code) {
                let now = Instant::now();
                if now >= deadline {
                    return Err(pipe_open_timeout_error(code));
                }
                let delay = Duration::from_millis(pipe_policy::pipe_open_retry_delay_ms(attempt));
                attempt = attempt.saturating_add(1);
                let remaining = deadline.saturating_duration_since(now);
                let sleep = delay.min(remaining);
                if sleep.is_zero() {
                    return Err(pipe_open_timeout_error(code));
                }
                std::thread::sleep(sleep);
                continue;
            }
            return Err(format!("cannot open helper pipe: {err}"));
        }
    }

    pub(super) fn request_blocking(
        request: &HelperRequest,
        timeout: Duration,
    ) -> Result<HelperResponse, String> {
        let payload = encode_request(request)?;
        let handle = open_pipe(timeout)?;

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

    #[test]
    fn pipe_open_timeout_messages_distinguish_missing_and_busy() {
        assert!(
            pipe_open_timeout_error(Some(2)).contains("pipe not found"),
            "missing pipe message"
        );
        assert!(
            pipe_open_timeout_error(Some(231)).contains("busy"),
            "busy pipe message"
        );
        assert!(pipe_open_timeout_error(None).contains("pipe not found"));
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
