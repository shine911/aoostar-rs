// SPDX-License-Identifier: MIT OR Apache-2.0

//! Safe helper/HwBridge logging.
//!
//! The LocalSystem helper must never write through a path an unprivileged
//! user can control (`%ProgramData%\aoostar-rs\logs`). Every line/rotation is
//! therefore verified by [`crate::guard`] before opening the file; if the
//! path/ACL/reparse/hardlink checks fail, the write is refused and the text
//! is emitted to the Windows debugger instead (no file write at all).

use crate::guard;
use chrono::Local;
use std::path::Path;

/// Maximum size of helper/HwBridge logs before `.1` rotation.
pub const MAX_HELPER_LOG_BYTES: u64 = 5 * 1024 * 1024;

/// Formats one timestamped log line without a trailing newline.
pub fn format_line(message: &str) -> String {
    format!("[{}] {}", Local::now().format("%Y-%m-%d %H:%M:%S"), message)
}

/// Appends one timestamped line through the verified log path (Windows).
/// Returns an error without writing when verification fails.
pub fn append_line(path: &Path, message: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        let line = format_line(message);
        guard::append_verified_log_line(path, MAX_HELPER_LOG_BYTES, &line)
    }
    #[cfg(not(windows))]
    {
        let _ = (path, message);
        Err("helper log writes are only available on Windows".to_string())
    }
}

/// Best-effort safe append: refusals fall back to debugger/stderr output
/// (handled inside the guard) and never panic.
pub fn append_line_best_effort(path: &Path, message: &str) {
    let line = format_line(message);
    #[cfg(windows)]
    {
        guard::append_verified_log_line_best_effort(path, MAX_HELPER_LOG_BYTES, &line);
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        guard::debug_output_line(&line);
    }
}

/// Opens the verified HwBridge log handle for stdout/stderr redirection
/// (Windows only), rotating `.1` safely when needed.
pub fn open_hwbridge_log(path: &Path) -> Result<std::fs::File, String> {
    #[cfg(windows)]
    {
        // `guard` opens and rotates the verified file with safe flags.
        guard::open_verified_hwbridge_log(path, MAX_HELPER_LOG_BYTES)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("helper log writes are only available on Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_line_has_timestamp_prefix_and_message() {
        let line = format_line("hello");
        assert!(line.starts_with('['));
        assert!(line.ends_with("] hello"));
        assert_eq!(MAX_HELPER_LOG_BYTES, 5 * 1024 * 1024);
    }
}
