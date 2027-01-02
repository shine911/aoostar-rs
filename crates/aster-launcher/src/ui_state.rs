// SPDX-License-Identifier: MIT OR Apache-2.0

//! Persistent UI state (`ui-state.json`) backing the first-run onboarding
//! flow and its replay from About.
//!
//! Location (via [`aster_launcher_core::paths::LauncherPaths::ui_state_file`]):
//! Windows `%LOCALAPPDATA%\\aoostar-rs\\ui-state.json`; Linux
//! `$XDG_STATE_HOME/aoostar-rs/ui-state.json` (or `AOOSTAR_STATE_DIR`).
//! Format: `{"onboarding_version":1,"onboarding_completed":true}`.
//!
//! Missing files mean "onboarding not completed"; corrupt or unreadable
//! files are logged and treated the same way so a bad JSON file can never
//! strand the launcher or panic. Narrow commands in `commands.rs`
//! (`get_ui_state`, `complete_onboarding`) are the only access path; no
//! command accepts a file name or path from the webview.

use crate::state::LauncherState;
use aster_launcher_core::logging;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Current onboarding flow version. Bump to re-show onboarding after a
/// future major onboarding redesign (older completion records become
/// "not completed").
pub const ONBOARDING_VERSION: u32 = 1;

/// Snake-case JSON shape returned by `get_ui_state` / `complete_onboarding`:
///
/// ```json
/// { "onboarding_version": 1, "onboarding_completed": true }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct UiStateDto {
    pub onboarding_version: u32,
    pub onboarding_completed: bool,
}

#[derive(Debug, Deserialize)]
struct PersistedUiState {
    #[serde(default)]
    onboarding_version: u32,
    #[serde(default)]
    onboarding_completed: bool,
}

pub fn default_ui_state() -> UiStateDto {
    UiStateDto {
        onboarding_version: ONBOARDING_VERSION,
        onboarding_completed: false,
    }
}

/// Loads the persisted UI state. Missing, unreadable, corrupt or
/// version-mismatched files yield "not completed" (with a log line for
/// read/parse errors). Never panics.
pub fn load_ui_state(path: &Path, log_path: &Path) -> UiStateDto {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return default_ui_state(),
        Err(err) => {
            logging::append_line(
                log_path,
                &format!(
                    "ui-state: cannot read {}: {err}; treating onboarding as not completed",
                    path.display()
                ),
            );
            return default_ui_state();
        }
    };
    match serde_json::from_str::<PersistedUiState>(&text) {
        Ok(persisted) => {
            let completed = persisted.onboarding_version == ONBOARDING_VERSION
                && persisted.onboarding_completed;
            if persisted.onboarding_version != ONBOARDING_VERSION
                && persisted.onboarding_version != 0
            {
                logging::append_line(
                    log_path,
                    &format!(
                        "ui-state: onboarding_version {} does not match {}; showing onboarding again",
                        persisted.onboarding_version, ONBOARDING_VERSION
                    ),
                );
            }
            UiStateDto {
                onboarding_version: ONBOARDING_VERSION,
                onboarding_completed: completed,
            }
        }
        Err(err) => {
            logging::append_line(
                log_path,
                &format!(
                    "ui-state: corrupt {} ({err}); treating onboarding as not completed",
                    path.display()
                ),
            );
            default_ui_state()
        }
    }
}

/// Marks onboarding as completed (persisting the current
/// `onboarding_version`) and returns the new UI state.
pub fn save_onboarding_completed(path: &Path, log_path: &Path) -> Result<UiStateDto, String> {
    let dto = UiStateDto {
        onboarding_version: ONBOARDING_VERSION,
        onboarding_completed: true,
    };
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        let message = format!("ui-state: cannot create {}: {err}", parent.display());
        logging::append_line(log_path, &format!("{message}"));
        return Err(message);
    }
    let mut text = serde_json::to_string(&dto)
        .map_err(|err| format!("ui-state: cannot serialize state: {err}"))?;
    text.push('\n');
    if let Err(err) = std::fs::write(path, text) {
        let message = format!("ui-state: cannot write {}: {err}", path.display());
        logging::append_line(log_path, &format!("{message}"));
        return Err(message);
    }
    logging::append_line(
        log_path,
        &format!(
            "ui-state: onboarding completed (version {ONBOARDING_VERSION}) -> {}",
            path.display()
        ),
    );
    Ok(dto)
}

/// Convenience for startup window logic and commands.
pub fn load_for_state(state: &LauncherState) -> UiStateDto {
    load_ui_state(&state.layout.ui_state_file(), &state.log_path)
}

/// Convenience for the `complete_onboarding` command.
pub fn complete_for_state(state: &LauncherState) -> Result<UiStateDto, String> {
    save_onboarding_completed(&state.layout.ui_state_file(), &state.log_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_not_completed_without_logging() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("ui-state.json");
        let log = dir.path().join("logs").join("launcher.log");
        assert_eq!(load_ui_state(&state, &log), default_ui_state());
        assert!(!load_ui_state(&state, &log).onboarding_completed);
        assert!(!log.exists());
    }

    #[test]
    fn save_completed_persists_version_and_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("nested").join("ui-state.json");
        let log = dir.path().join("logs").join("launcher.log");
        let saved = save_onboarding_completed(&state, &log).unwrap();
        assert_eq!(saved.onboarding_version, ONBOARDING_VERSION);
        assert!(saved.onboarding_completed);
        let text = std::fs::read_to_string(&state).unwrap();
        assert_eq!(
            text,
            "{\"onboarding_version\":1,\"onboarding_completed\":true}\n"
        );
        assert_eq!(load_ui_state(&state, &log), saved);
        assert!(
            std::fs::read_to_string(&log)
                .unwrap()
                .contains("onboarding completed")
        );
    }

    #[test]
    fn corrupt_file_is_treated_as_not_completed_and_logged() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("ui-state.json");
        let log = dir.path().join("launcher.log");
        std::fs::write(&state, "{not valid json").unwrap();
        let loaded = load_ui_state(&state, &log);
        assert_eq!(loaded, default_ui_state());
        assert!(!loaded.onboarding_completed);
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("corrupt"));
        assert!(text.contains("ui-state.json"));
    }

    #[test]
    fn wrong_or_missing_version_does_not_count_as_completed() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("ui-state.json");
        let log = dir.path().join("launcher.log");
        std::fs::write(
            &state,
            "{\"onboarding_version\":99,\"onboarding_completed\":true}\n",
        )
        .unwrap();
        let loaded = load_ui_state(&state, &log);
        assert!(!loaded.onboarding_completed);
        assert!(
            std::fs::read_to_string(&log)
                .unwrap()
                .contains("does not match")
        );

        std::fs::write(&state, "{\"onboarding_completed\":true}\n").unwrap();
        let log2 = dir.path().join("launcher2.log");
        assert!(!load_ui_state(&state, &log2).onboarding_completed);
    }

    #[test]
    fn unreadable_path_is_treated_as_not_completed_and_logged() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("ui-state.json");
        std::fs::create_dir_all(&state).unwrap();
        let log = dir.path().join("launcher.log");
        let loaded = load_ui_state(&state, &log);
        assert!(!loaded.onboarding_completed);
        assert!(
            std::fs::read_to_string(&log)
                .unwrap()
                .contains("cannot read")
        );
    }
}
