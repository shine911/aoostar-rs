// SPDX-License-Identifier: MIT OR Apache-2.0

//! Read-only probe of the helper service used by the launcher's
//! `get_setup_status` command. Maps SCM service state + a `GetStatus` pipe
//! handshake to the `helper_state` / availability fields consumed by the
//! launcher DTO.

use crate::HelperProbe;
#[cfg(windows)]
use crate::HelperState;

/// Probes the helper service. Non-Windows returns [`HelperProbe::unsupported`];
/// Windows queries the SCM and (when running) sends `GetStatus` with a bounded
/// timeout. Never panics and never installs/starts anything.
pub fn probe_helper(install_dir: &std::path::Path) -> HelperProbe {
    #[cfg(not(windows))]
    {
        let _ = install_dir;
        HelperProbe::unsupported()
    }
    #[cfg(windows)]
    {
        probe_windows(install_dir)
    }
}

#[cfg(windows)]
fn probe_windows(_install_dir: &std::path::Path) -> HelperProbe {
    use crate::service::{ServiceQuery, query_service_state};
    use crate::{HelperAction, HelperRequest, PROTOCOL_VERSION, SERVICE_NAME, client};
    use std::time::Duration;

    match query_service_state() {
        ServiceQuery::NotInstalled => HelperProbe {
            helper_state: HelperState::NotInstalled,
            helper_available: false,
            helper_version: None,
            protocol_version: None,
            hwbridge_running: false,
            sensors_healthy: false,
            uart_recovery_available: false,
            reasons: vec![format!("helper service '{SERVICE_NAME}' is not installed")],
        },
        ServiceQuery::Stopped => HelperProbe {
            helper_state: HelperState::Stopped,
            helper_available: false,
            helper_version: None,
            protocol_version: None,
            hwbridge_running: false,
            sensors_healthy: false,
            uart_recovery_available: false,
            reasons: vec![format!("helper service '{SERVICE_NAME}' is stopped")],
        },
        ServiceQuery::Pending(state) => HelperProbe {
            helper_state: HelperState::Installed,
            helper_available: false,
            helper_version: None,
            protocol_version: None,
            hwbridge_running: false,
            sensors_healthy: false,
            uart_recovery_available: false,
            reasons: vec![format!(
                "helper service '{SERVICE_NAME}' is in transitional state {state}"
            )],
        },
        ServiceQuery::Error(err) => HelperProbe {
            helper_state: HelperState::Error,
            helper_available: false,
            helper_version: None,
            protocol_version: None,
            hwbridge_running: false,
            sensors_healthy: false,
            uart_recovery_available: false,
            reasons: vec![err],
        },
        ServiceQuery::Running => {
            let request = HelperRequest {
                protocol_version: PROTOCOL_VERSION,
                action: HelperAction::GetStatus,
            };
            match client::request_with_timeout(request, Duration::from_millis(2000)) {
                Ok(response) => {
                    let status = response.status.clone();
                    let helper_version = status.as_ref().map(|s| s.helper_version.clone());
                    let protocol_version = status.as_ref().map(|s| s.protocol_version);
                    let protocol_mismatch = status
                        .as_ref()
                        .is_some_and(|s| s.protocol_version != PROTOCOL_VERSION)
                        || response
                            .error
                            .as_deref()
                            .is_some_and(|e| e.contains("protocol"));
                    if response.ok
                        && !protocol_mismatch
                        && let Some(status) = status
                    {
                        return HelperProbe {
                            helper_state: HelperState::Running,
                            helper_available: true,
                            helper_version: Some(status.helper_version),
                            protocol_version: Some(status.protocol_version),
                            hwbridge_running: status.hwbridge_running,
                            sensors_healthy: status.sensors_healthy,
                            uart_recovery_available: status.uart_recovery_available,
                            reasons: Vec::new(),
                        };
                    }
                    if protocol_mismatch {
                        let detail = status
                            .as_ref()
                            .map(|s| format!("helper protocol {}, app protocol {PROTOCOL_VERSION}", s.protocol_version))
                            .unwrap_or_else(|| {
                                format!("helper protocol incompatible with app protocol {PROTOCOL_VERSION}")
                            });
                        return HelperProbe {
                            helper_state: HelperState::Outdated,
                            helper_available: false,
                            helper_version,
                            protocol_version,
                            hwbridge_running: false,
                            sensors_healthy: false,
                            uart_recovery_available: false,
                            reasons: vec![format!(
                                "helper service '{SERVICE_NAME}' is outdated: {detail}; update with install.ps1"
                            )],
                        };
                    }
                    let reason = response
                        .error
                        .unwrap_or_else(|| "helper returned no status".to_string());
                    HelperProbe {
                        helper_state: HelperState::Unavailable,
                        helper_available: false,
                        helper_version,
                        protocol_version,
                        hwbridge_running: false,
                        sensors_healthy: false,
                        uart_recovery_available: false,
                        reasons: vec![format!("helper pipe request failed: {reason}")],
                    }
                }
                Err(err) => {
                    let outdated = err.contains("invalid helper JSON")
                        || err.contains("unknown variant")
                        || err.contains("missing field");
                    if outdated {
                        HelperProbe {
                            helper_state: HelperState::Outdated,
                            helper_available: false,
                            helper_version: None,
                            protocol_version: None,
                            hwbridge_running: false,
                            sensors_healthy: false,
                            uart_recovery_available: false,
                            reasons: vec![format!(
                                "helper service '{SERVICE_NAME}' speaks an incompatible protocol ({err}); update with install.ps1"
                            )],
                        }
                    } else {
                        HelperProbe {
                            helper_state: HelperState::Unavailable,
                            helper_available: false,
                            helper_version: None,
                            protocol_version: None,
                            hwbridge_running: false,
                            sensors_healthy: false,
                            uart_recovery_available: false,
                            reasons: vec![format!(
                                "helper service '{SERVICE_NAME}' is running but IPC failed: {err}"
                            )],
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(not(windows))]
    #[test]
    fn non_windows_probe_is_unsupported_without_erroring() {
        let probe = super::probe_helper(std::path::Path::new("/usr/lib/aoostar-rs"));
        assert_eq!(probe.helper_state, crate::HelperState::Unsupported);
        assert!(!probe.helper_available);
        assert!(!probe.hwbridge_running);
        assert!(!probe.sensors_healthy);
        assert!(!probe.uart_recovery_available);
        assert_eq!(
            probe.reasons,
            vec!["helper service is Windows-only".to_string()]
        );
    }
}
