// SPDX-License-Identifier: MIT OR Apache-2.0

//! Pure named-pipe pool and error-classification policy shared by the helper
//! service (`service.rs`) and launcher client (`client.rs`).
//!
//! Kept free of Win32 imports so the decisions are unit-testable on every
//! platform. Error code values match `Win32::Foundation`:
//! - `ERROR_FILE_NOT_FOUND` = 2
//! - `ERROR_BROKEN_PIPE` = 109
//! - `ERROR_PIPE_BUSY` = 231
//! - `ERROR_NO_DATA` = 232
//! - `ERROR_PIPE_NOT_CONNECTED` = 233
//! - `ERROR_OPERATION_ABORTED` = 995

/// Number of concurrent named-pipe instances served (within the 4..=8 pool
/// target). The first instance is created with `FILE_FLAG_FIRST_PIPE_INSTANCE`
/// as the anti-squatting check; the rest are additional instances of the same
/// `\\.\pipe\aoostar-helper` name/security descriptor.
pub const PIPE_POOL_SIZE: usize = 6;

/// How long a worker waits for a pending client connect before re-checking the
/// stop event (the stop event also wakes `WaitForMultipleObjects` immediately).
pub const PIPE_CONNECT_POLL_MS: u32 = 1000;

/// How long the main supervisor loop waits between HwBridge supervision ticks.
/// The stop event wakes the wait immediately on service stop.
pub const PIPE_SUPERVISOR_POLL_MS: u32 = 1000;

/// Bounded budget for retrying a transiently unavailable pipe name in the
/// launcher client (`CreateFileW` returns `ERROR_FILE_NOT_FOUND`/`PIPE_BUSY`).
pub const PIPE_OPEN_RETRY_BUDGET_MS: u64 = 1200;

/// Maximum delay between open attempts while retrying inside that budget.
pub const PIPE_OPEN_RETRY_MAX_DELAY_MS: u64 = 150;

/// True for open errors that can be caused by a brief gap between pipe
/// instances and should be retried until the client deadline.
pub fn is_pipe_open_transient(os_code: Option<i32>) -> bool {
    matches!(os_code, Some(2 | 231))
}

/// True for errors meaning the client closed/disconnected the pipe. These are
/// normal connection lifecycle events, not server errors.
pub fn is_pipe_disconnect(os_code: Option<i32>) -> bool {
    matches!(os_code, Some(109 | 232 | 233))
}

/// True when an overlapped operation was cancelled/aborted (for example by
/// `CancelIoEx` when the service is stopping).
pub fn is_pipe_aborted(os_code: Option<i32>) -> bool {
    matches!(os_code, Some(995))
}

/// Backoff delay for open retry number `attempt` (0-based): 25, 50, 100, 150,
/// 150... ms, capped at [`PIPE_OPEN_RETRY_MAX_DELAY_MS`].
pub fn pipe_open_retry_delay_ms(attempt: u32) -> u64 {
    let shift = attempt.min(3);
    (25u64 << shift).min(PIPE_OPEN_RETRY_MAX_DELAY_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_and_poll_config_stay_within_designed_bounds() {
        assert!(
            (4..=8).contains(&PIPE_POOL_SIZE),
            "pool {PIPE_POOL_SIZE} outside 4..=8"
        );
        assert!(PIPE_CONNECT_POLL_MS > 0 && PIPE_CONNECT_POLL_MS <= 2000);
        assert!(PIPE_SUPERVISOR_POLL_MS > 0 && PIPE_SUPERVISOR_POLL_MS <= 2000);
        assert!(PIPE_OPEN_RETRY_BUDGET_MS >= 500 && PIPE_OPEN_RETRY_BUDGET_MS <= 2000);
    }

    #[test]
    fn classifies_open_disconnect_and_abort_error_codes() {
        for transient in [Some(2), Some(231)] {
            assert!(is_pipe_open_transient(transient));
            assert!(!is_pipe_disconnect(transient));
        }
        for disconnect in [Some(109), Some(232), Some(233)] {
            assert!(is_pipe_disconnect(disconnect));
            assert!(!is_pipe_open_transient(disconnect));
            assert!(!is_pipe_aborted(disconnect));
        }
        assert!(is_pipe_aborted(Some(995)));
        for other in [None, Some(0), Some(5), Some(87), Some(1234)] {
            assert!(!is_pipe_open_transient(other));
            assert!(!is_pipe_disconnect(other));
            assert!(!is_pipe_aborted(other));
        }
    }

    #[test]
    fn open_retry_delay_backs_off_and_is_capped() {
        assert_eq!(pipe_open_retry_delay_ms(0), 25);
        assert_eq!(pipe_open_retry_delay_ms(1), 50);
        assert_eq!(pipe_open_retry_delay_ms(2), 100);
        assert_eq!(pipe_open_retry_delay_ms(3), 150);
        assert_eq!(pipe_open_retry_delay_ms(4), 150);
        assert_eq!(pipe_open_retry_delay_ms(100), 150);
    }
}
