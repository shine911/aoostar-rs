// SPDX-License-Identifier: MIT OR Apache-2.0

//! Windows launcher integration with the `aoostar-helper` service.
//!
//! All helper calls are best-effort and bounded: if the service is missing,
//! stopped, outdated or hung the launcher keeps running in basic mode
//! (`asterctl` + `aster-sysinfo`, no HwBridge sensor tiles, no elevated
//! prompt) and logs clear diagnostics.
//!
#![cfg_attr(not(windows), allow(dead_code))]

use aster_helper::{HelperResponse, HelperStatus, client};
use aster_launcher_core::logging;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::time::{Duration, Instant};

/// Steady-state reconcile poll interval (matches the existing ~2s launcher
/// heartbeat).
const SYNCED_POLL_INTERVAL: Duration = Duration::from_secs(2);

fn helper_error_with_hint(message: String) -> String {
    let lower = message.to_lowercase();
    if lower.contains("programdata") || lower.contains("log") {
        format!(
            "{message} (re-run install.ps1 from an elevated PowerShell or reinstall the helper service)"
        )
    } else {
        message
    }
}

fn status_summary(response: &HelperResponse) -> String {
    match response.status.as_ref() {
        Some(status) => format!(
            "hwbridge_running={} sensors_healthy={} refresh={:?}",
            status.hwbridge_running, status.sensors_healthy, status.sensors_refresh_secs
        ),
        None => "no status".to_string(),
    }
}

/// Exponential retry backoff for helper reconciliation: 2s, 4s, 8s, 16s,
/// 30s, 30s, ... (reset on success). Pure and unit-testable.
#[derive(Debug, Default)]
pub struct RetryBackoff {
    failures: u32,
}

impl RetryBackoff {
    pub const BASE_DELAY_SECS: u64 = 2;
    pub const MAX_DELAY_SECS: u64 = 30;

    pub fn on_failure(&mut self) -> Duration {
        let shift = self.failures.min(4);
        self.failures = self.failures.saturating_add(1);
        let secs = (Self::BASE_DELAY_SECS << shift).min(Self::MAX_DELAY_SECS);
        Duration::from_secs(secs)
    }

    pub fn reset(&mut self) {
        self.failures = 0;
    }

    #[cfg(test)]
    pub fn failures(&self) -> u32 {
        self.failures
    }
}

/// Pure reconcile decision: when the helper is reachable, only ask it to start
/// HwBridge when sensors are not requested, HwBridge is not running, or the
/// desired refresh differs. If all already match, do nothing (HwBridge itself
/// is supervised by the helper service).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconcileAction {
    Healthy,
    EnsureSensors,
}

pub fn next_reconcile_action(status: &HelperStatus, desired_refresh: u16) -> ReconcileAction {
    if status.sensors_requested
        && status.hwbridge_running
        && status.sensors_refresh_secs == Some(desired_refresh)
    {
        ReconcileAction::Healthy
    } else {
        ReconcileAction::EnsureSensors
    }
}

fn add_synced_poll_interval() -> Duration {
    SYNCED_POLL_INTERVAL
}

fn sleep_interruptible(quit: &AtomicBool, duration: Duration) {
    let deadline = Instant::now() + duration;
    loop {
        if quit.load(Ordering::SeqCst) {
            return;
        }
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        let slice = (deadline - now).min(Duration::from_millis(200));
        std::thread::sleep(slice);
    }
}

fn record_failure(
    log_path: &Path,
    last_error: &mut Option<String>,
    backoff: &mut RetryBackoff,
    message: String,
) -> Duration {
    if last_error.as_deref() != Some(message.as_str()) {
        logging::append_line(log_path, &message);
        *last_error = Some(message);
    }
    backoff.on_failure()
}

fn ping_log_message(response: &HelperResponse) -> String {
    let version = response
        .status
        .as_ref()
        .map(|s| format!("v{} (protocol {})", s.helper_version, s.protocol_version))
        .unwrap_or_else(|| "unknown version".to_string());
    format!("helper: Ping ok, helper service {version}")
}

fn run_reconcile_loop(hwbridge_refresh: &AtomicU16, quit: &AtomicBool, log_path: &Path) {
    let log = |message: &str| logging::append_line(log_path, message);
    let mut backoff = RetryBackoff::default();
    let mut ping_logged = false;
    let mut first_sync_pending = true;
    let mut last_error: Option<String> = None;

    while !quit.load(Ordering::SeqCst) {
        let desired_refresh = hwbridge_refresh.load(Ordering::SeqCst);
        let mut sleep_for = add_synced_poll_interval();

        if !ping_logged {
            match client::ping() {
                Ok(response) if response.ok => {
                    log(&ping_log_message(&response));
                    ping_logged = true;
                    last_error = None;
                }
                Ok(response) => {
                    let message = format!(
                        "helper: Ping rejected ({}); running in basic mode (no HwBridge sensors, no UART PnP recovery)",
                        response
                            .error
                            .unwrap_or_else(|| "unknown helper error".to_string())
                    );
                    sleep_for = record_failure(log_path, &mut last_error, &mut backoff, message);
                    sleep_interruptible(quit, sleep_for);
                    continue;
                }
                Err(err) => {
                    let message = format!(
                        "helper: service unavailable ({err}); running in basic mode (no HwBridge sensors, no UART PnP recovery)"
                    );
                    sleep_for = record_failure(log_path, &mut last_error, &mut backoff, message);
                    sleep_interruptible(quit, sleep_for);
                    continue;
                }
            }
        }

        if first_sync_pending {
            match client::ensure_sensors(desired_refresh) {
                Ok(response) if response.ok => {
                    log(&format!(
                        "helper: EnsureSensors({desired_refresh}s) ok ({})",
                        status_summary(&response)
                    ));
                    first_sync_pending = false;
                    last_error = None;
                    backoff.reset();
                    sleep_for = add_synced_poll_interval();
                }
                Ok(response) => {
                    let message = format!(
                        "helper: EnsureSensors({desired_refresh}s) failed: {}",
                        helper_error_with_hint(
                            response
                                .error
                                .unwrap_or_else(|| "unknown helper error".to_string())
                        )
                    );
                    sleep_for = record_failure(log_path, &mut last_error, &mut backoff, message);
                }
                Err(err) => {
                    let message =
                        format!("helper: EnsureSensors({desired_refresh}s) request failed: {err}");
                    sleep_for = record_failure(log_path, &mut last_error, &mut backoff, message);
                }
            }
            sleep_interruptible(quit, sleep_for);
            continue;
        }

        // Steady-state reconciliation: keep HwBridge requested across helper
        // service restarts and refresh changes without logging on every tick.
        match client::get_status() {
            Ok(response) if response.ok => match response.status.as_ref() {
                Some(status) => {
                    if last_error.take().is_some() {
                        log(&format!(
                            "helper: helper service reachable again ({})",
                            status_summary(&response)
                        ));
                    }
                    backoff.reset();
                    if next_reconcile_action(status, desired_refresh)
                        == ReconcileAction::EnsureSensors
                    {
                        match client::ensure_sensors(desired_refresh) {
                            Ok(ensure) if ensure.ok => {
                                log(&format!(
                                    "helper: EnsureSensors({desired_refresh}s) reconciled ok ({})",
                                    status_summary(&ensure)
                                ));
                                last_error = None;
                                backoff.reset();
                            }
                            Ok(ensure) => {
                                let message =
                                    format!(
                                        "helper: EnsureSensors({desired_refresh}s) failed: {}",
                                        helper_error_with_hint(ensure.error.unwrap_or_else(|| {
                                            "unknown helper error".to_string()
                                        }))
                                    );
                                sleep_for = record_failure(
                                    log_path,
                                    &mut last_error,
                                    &mut backoff,
                                    message,
                                );
                            }
                            Err(err) => {
                                let message = format!(
                                    "helper: EnsureSensors({desired_refresh}s) request failed: {err}"
                                );
                                sleep_for = record_failure(
                                    log_path,
                                    &mut last_error,
                                    &mut backoff,
                                    message,
                                );
                            }
                        }
                    }
                }
                None => {
                    let message = "helper: GetStatus returned no status".to_string();
                    sleep_for = record_failure(log_path, &mut last_error, &mut backoff, message);
                }
            },
            Ok(response) => {
                let message = format!(
                    "helper: GetStatus rejected ({}); retrying",
                    response
                        .error
                        .unwrap_or_else(|| "unknown helper error".to_string())
                );
                sleep_for = record_failure(log_path, &mut last_error, &mut backoff, message);
            }
            Err(err) => {
                let message = format!("helper: service unavailable ({err}); retrying");
                sleep_for = record_failure(log_path, &mut last_error, &mut backoff, message);
            }
        }

        sleep_interruptible(quit, sleep_for);
    }
}

/// Starts the background helper handshake + reconciliation thread. It first
/// performs Ping + EnsureSensors(refresh) like before, then retries with
/// exponential backoff when the helper is unreachable/EnsureSensors fails and
/// reconciles HwBridge state every ~2s once synced (so a transient startup
/// gap or helper service restart no longer strands the launcher in basic mode
/// until a manual refresh change).
pub fn startup_ensure(hwbridge_refresh: Arc<AtomicU16>, quit: Arc<AtomicBool>, log_path: &Path) {
    let log_path = log_path.to_path_buf();
    let thread_log_path = log_path.clone();
    let spawned = std::thread::Builder::new()
        .name("helper-startup".into())
        .spawn(move || {
            run_reconcile_loop(&hwbridge_refresh, &quit, &thread_log_path);
        });
    if let Err(err) = spawned {
        logging::append_line(
            &log_path,
            &format!("helper: failed to spawn startup helper thread: {err}"),
        );
    }
}

/// Called after a successful `set_refresh_time` save/apply: asks the helper
/// to update HwBridge's refresh interval (or start it). Best-effort; logs the
/// outcome and never fails the UI save.
pub fn ensure_sensors_on_refresh(refresh_secs: u16, log_path: &Path) {
    match client::ensure_sensors(refresh_secs) {
        Ok(response) if response.ok => logging::append_line(
            log_path,
            &format!(
                "helper: EnsureSensors({refresh_secs}s) after refresh change ok ({})",
                status_summary(&response)
            ),
        ),
        Ok(response) => logging::append_line(
            log_path,
            &format!(
                "helper: EnsureSensors({refresh_secs}s) after refresh change failed: {} (app continues in basic mode)",
                helper_error_with_hint(
                    response
                        .error
                        .unwrap_or_else(|| "unknown helper error".to_string())
                )
            ),
        ),
        Err(err) => logging::append_line(
            log_path,
            &format!(
                "helper: EnsureSensors({refresh_secs}s) after refresh change skipped (helper unavailable: {err}); app continues in basic mode"
            ),
        ),
    }
}

/// Quit/shutdown: best-effort StopSensors with a short timeout so quitting is
/// never blocked by a dead/hung service (see [`client::STOP_TIMEOUT`]).
pub fn stop_sensors_best_effort(log_path: &Path) {
    match client::stop_sensors() {
        Ok(response) if response.ok => logging::append_line(log_path, "helper: StopSensors ok"),
        Ok(response) => logging::append_line(
            log_path,
            &format!(
                "helper: StopSensors failed: {}",
                response
                    .error
                    .unwrap_or_else(|| "unknown helper error".to_string())
            ),
        ),
        Err(err) => logging::append_line(
            log_path,
            &format!("helper: StopSensors skipped (helper unavailable: {err})"),
        ),
    }
}

/// Fixed UART PnP recovery requested by the power watcher/stuck-marker
/// daemon. Returns a short success message or a clear error for the core
/// power logger; when the helper is unavailable the core skips PnP and lets
/// `asterctl`'s soft OpenTFT re-init run.
pub fn request_restart_uart(log_path: &Path) -> Result<String, String> {
    match client::restart_uart() {
        Ok(response) if response.ok => Ok("helper RestartUart succeeded".to_string()),
        Ok(response) => {
            let message = response
                .error
                .unwrap_or_else(|| "helper RestartUart failed".to_string());
            logging::append_line(log_path, &format!("helper: RestartUart failed: {message}"));
            Err(message)
        }
        Err(err) => {
            logging::append_line(
                log_path,
                &format!("helper: RestartUart request failed: {err}"),
            );
            Err(format!("helper service unavailable: {err}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(
        sensors_requested: bool,
        hwbridge_running: bool,
        sensors_refresh_secs: Option<u16>,
    ) -> HelperStatus {
        let mut status = HelperStatus::initial();
        status.sensors_requested = sensors_requested;
        status.hwbridge_running = hwbridge_running;
        status.sensors_refresh_secs = sensors_refresh_secs;
        status
    }

    #[test]
    fn retry_backoff_grows_and_caps_then_resets() {
        let mut backoff = RetryBackoff::default();
        assert_eq!(backoff.on_failure(), Duration::from_secs(2));
        assert_eq!(backoff.on_failure(), Duration::from_secs(4));
        assert_eq!(backoff.on_failure(), Duration::from_secs(8));
        assert_eq!(backoff.on_failure(), Duration::from_secs(16));
        assert_eq!(backoff.on_failure(), Duration::from_secs(30));
        assert_eq!(backoff.on_failure(), Duration::from_secs(30));
        assert_eq!(backoff.failures(), 6);
        backoff.reset();
        assert_eq!(backoff.failures(), 0);
        assert_eq!(backoff.on_failure(), Duration::from_secs(2));
    }

    #[test]
    fn reconcile_action_requires_requested_running_and_matching_refresh() {
        assert_eq!(
            next_reconcile_action(&status(true, true, Some(5)), 5),
            ReconcileAction::Healthy
        );
        // Helper service restarted (lost request) or stopped sensors.
        assert_eq!(
            next_reconcile_action(&status(false, false, None), 5),
            ReconcileAction::EnsureSensors
        );
        // HwBridge not running even though requested.
        assert_eq!(
            next_reconcile_action(&status(true, false, Some(5)), 5),
            ReconcileAction::EnsureSensors
        );
        // Requested with a stale refresh interval.
        assert_eq!(
            next_reconcile_action(&status(true, true, Some(10)), 5),
            ReconcileAction::EnsureSensors
        );
    }

    #[test]
    fn ping_log_message_formats_version_and_protocol() {
        let mut value = HelperStatus::initial();
        value.helper_version = "0.1.0".to_string();
        let response = HelperResponse::ok(value);
        let text = ping_log_message(&response);
        assert!(text.contains("Ping ok"));
        assert!(text.contains("v0.1.0"));
        assert!(text.contains("protocol 1"));
    }
}
