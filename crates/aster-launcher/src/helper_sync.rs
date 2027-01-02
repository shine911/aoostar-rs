// SPDX-License-Identifier: MIT OR Apache-2.0

//! Windows launcher integration with the `aoostar-helper` service.
//!
//! All helper calls are best-effort and bounded: if the service is missing,
//! stopped, outdated or hung the launcher keeps running in basic mode
//! (`asterctl` + `aster-sysinfo`, no HwBridge sensor tiles, no elevated
//! prompt) and logs clear diagnostics.

use aster_helper::client;
use aster_launcher_core::logging;
use std::path::Path;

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

fn status_summary(response: &aster_helper::HelperResponse) -> String {
    match response.status.as_ref() {
        Some(status) => format!(
            "hwbridge_running={} sensors_healthy={} refresh={:?}",
            status.hwbridge_running, status.sensors_healthy, status.sensors_refresh_secs
        ),
        None => "no status".to_string(),
    }
}

/// Startup handshake: in a background thread, Ping + EnsureSensors(refresh).
/// Never blocks launcher startup and logs either the success or the clear
/// basic-mode diagnostic.
pub fn startup_ensure(refresh_secs: u16, log_path: &Path) {
    let log_path = log_path.to_path_buf();
    let thread_log_path = log_path.clone();
    let spawned = std::thread::Builder::new()
        .name("helper-startup".into())
        .spawn(move || {
            let log = |message: &str| logging::append_line(&thread_log_path, message);
            match client::ping() {
                Ok(response) if response.ok => {
                    let version = response
                        .status
                        .as_ref()
                        .map(|s| {
                            format!(
                                "v{} (protocol {})",
                                s.helper_version, s.protocol_version
                            )
                        })
                        .unwrap_or_else(|| "unknown version".to_string());
                    log(&format!("helper: Ping ok, helper service {version}"));
                }
                Ok(response) => {
                    log(&format!(
                        "helper: Ping rejected ({}); running in basic mode (no HwBridge sensors, no UART PnP recovery)",
                        response
                            .error
                            .unwrap_or_else(|| "unknown helper error".to_string())
                    ));
                    return;
                }
                Err(err) => {
                    log(&format!(
                        "helper: service unavailable ({err}); running in basic mode (no HwBridge sensors, no UART PnP recovery)"
                    ));
                    return;
                }
            }
            match client::ensure_sensors(refresh_secs) {
                Ok(response) if response.ok => {
                    log(&format!(
                        "helper: EnsureSensors({refresh_secs}s) ok ({})",
                        status_summary(&response)
                    ));
                }
                Ok(response) => {
                    log(&format!(
                        "helper: EnsureSensors({refresh_secs}s) failed: {}",
                        helper_error_with_hint(
                            response
                                .error
                                .unwrap_or_else(|| "unknown helper error".to_string())
                        )
                    ));
                }
                Err(err) => {
                    log(&format!(
                        "helper: EnsureSensors({refresh_secs}s) request failed: {err}"
                    ));
                }
            }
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
