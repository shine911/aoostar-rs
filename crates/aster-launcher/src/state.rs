// SPDX-License-Identifier: MIT OR Apache-2.0

//! Launcher managed state and IPC DTOs.
//!
//! # JSON shape
//!
//! All JSON (Tauri command arguments/results and `state-changed` event
//! payloads) uses **snake_case** field names (serde's default for Rust
//! fields), consistently for P3's Svelte UI:
//!
//! ```json
//! {
//!   "version": "0.7.1",
//!   "platform": "linux",
//!   "theme": {
//!     "current": 0,
//!     "options": [{ "index": 0, "label": "Default" }, ...]
//!   },
//!   "refresh": { "current": 5, "options": [2, 5, 10, 30] },
//!   "display": {
//!     "current": "on",
//!     "options": [{ "index": 0, "value": "on", "label": "On" }, ...]
//!   },
//!   "children": [{ "name": "asterctl", "healthy": true }, ...],
//!   "paths": { "config": "/path/launcher.toml", "logs": "/path/logs" },
//!   "config_exists": true
//! }
//! ```
//!
//! `display.current` is one of `"on"`, `"off"`, `"follow"`; the same values
//! are accepted by `set_display_mode`. On Linux `follow` is unsupported by
//! `aster-launcher-core` and is applied as `"on"` (matching the previous
//! Linux tray, which did not offer Follow).

use aster_launcher_core::config::{
    DISPLAY_OPTIONS, DisplayMode, LauncherConfig, REFRESH_OPTIONS, THEME_OPTIONS,
};
use aster_launcher_core::display::DisplayControl;
use aster_launcher_core::paths::LauncherPaths;
use aster_launcher_core::process::{ChildHandle, ChildSpec};
use serde::Serialize;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use tauri::{AppHandle, Emitter};

/// Static application version reported in [`StateDto::version`] and shown in
/// the launcher header (`v0.7.1`).
///
/// This is intentionally separate from the crate version (`0.1.0`) and is
/// bumped manually for releases; it currently matches the latest `v0.7.1`
/// release tag. The frontend displays `v<version>` and falls back to
/// `dev-channel` when this string is empty.
pub const APP_VERSION: &str = "0.7.1";

/// Event emitted every ~2s with a [`StateDto`] payload (also emitted right
/// after successful `set_*` commands).
pub const STATE_EVENT: &str = "state-changed";

/// Upper bound for `tail_log(lines)` regardless of the requested value.
pub const MAX_LOG_TAIL_LINES: u32 = 200;

/// Maximum number of bytes read from the end of the log for `tail_log`.
/// Keeps a huge/huge-line log from being read into memory in full.
const MAX_LOG_TAIL_BYTES: u64 = 512 * 1024;

/// Platform layout: both platforms use a [`LauncherPaths`] struct. Linux keeps
/// its XDG layout; Windows keeps immutable assets/binaries in the install
/// folder (`C:\Program Files\AOOSTAR LCD` by default) and all writable state
/// in `%LOCALAPPDATA%\aoostar-rs` (launcher.toml, logs\, runtime\).
#[derive(Clone)]
pub struct PlatformLayout {
    pub paths: LauncherPaths,
}

impl PlatformLayout {
    #[cfg(windows)]
    pub fn prepare() -> Self {
        let install_dir = std::env::current_exe()
            .expect("cannot resolve current exe path")
            .parent()
            .expect("exe has no parent directory")
            .to_path_buf();
        let paths = LauncherPaths::windows_from_lookup(install_dir, |key| {
            std::env::var_os(key)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        });
        for dir in [
            &paths.config,
            &paths.state,
            &paths.runtime,
            &paths.logs,
            &paths.sensors,
        ] {
            let _ = std::fs::create_dir_all(dir);
        }
        Self { paths }
    }

    #[cfg(target_os = "linux")]
    pub fn prepare() -> Self {
        let paths = LauncherPaths::linux();
        for dir in [
            &paths.config,
            &paths.state,
            &paths.runtime,
            &paths.logs,
            &paths.sensors,
        ] {
            let _ = std::fs::create_dir_all(dir);
        }
        Self { paths }
    }

    pub fn config_path(&self) -> PathBuf {
        self.paths.launcher_config()
    }

    pub fn log_path(&self) -> PathBuf {
        self.paths.launcher_log()
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.paths.logs.clone()
    }

    pub fn display_state_file(&self) -> PathBuf {
        self.paths.display_state.clone()
    }

    pub fn ui_state_file(&self) -> PathBuf {
        self.paths.ui_state_file()
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn stuck_file(&self) -> PathBuf {
        self.paths.stuck_file.clone()
    }

    /// Asset/install directory (`assets` on Linux, the install directory on
    /// Windows). Used by the helper service integration.
    pub fn assets_dir(&self) -> &Path {
        &self.paths.assets
    }

    pub fn load_config(&self, config_path: &Path, log_path: &Path) -> LauncherConfig {
        LauncherConfig::load_with_log(config_path, log_path)
    }

    /// Provisions `launcher.toml` on first run.
    ///
    /// Windows: `%LOCALAPPDATA%\aoostar-rs\launcher.toml` is seeded from the
    /// packaged `<install_dir>\launcher.default.toml`, or migrated once from
    /// an old A1 `<install_dir>\launcher.toml` if readable (comments preserved;
    /// logged). Linux keeps its existing XDG behavior.
    pub fn provision_config(&self, log_path: &Path) {
        #[cfg(windows)]
        {
            let default = self.paths.assets.join("launcher.default.toml");
            let legacy = self.paths.assets.join("launcher.toml");
            let _ = aster_launcher_core::paths::provision_user_config(
                &self.paths.launcher_config(),
                &default,
                Some(&legacy),
                log_path,
            );
        }
        #[cfg(target_os = "linux")]
        {
            let config_path = self.paths.launcher_config();
            if config_path.exists() {
                return;
            }
            let default = self.paths.assets.join("launcher.default.toml");
            match std::fs::read_to_string(&default) {
                Ok(text) => {
                    if let Err(err) = std::fs::write(&config_path, text) {
                        aster_launcher_core::logging::append_line(
                            log_path,
                            &format!("cannot provision {}: {err}", config_path.display()),
                        );
                    }
                }
                Err(err) => aster_launcher_core::logging::append_line(
                    log_path,
                    &format!("cannot read packaged defaults {}: {err}", default.display()),
                ),
            }
        }
    }

    pub fn build_specs(&self, cfg: &LauncherConfig) -> Vec<ChildSpec> {
        #[cfg(windows)]
        {
            aster_launcher_core::process::windows_child_specs(&self.paths, cfg)
        }
        #[cfg(target_os = "linux")]
        {
            aster_launcher_core::process::linux_child_specs(&self.paths, cfg)
        }
    }
}

/// Supervisor state owned by Tauri managed state and shared with commands,
/// the state-events thread and the shutdown path.
pub struct LauncherState {
    pub layout: PlatformLayout,
    pub config_path: PathBuf,
    pub log_path: PathBuf,
    pub logs_dir: PathBuf,
    pub specs: Arc<Mutex<Vec<ChildSpec>>>,
    pub handles: Vec<ChildHandle>,
    /// Watcher thread handles; taken once by [`crate::shutdown::start_shutdown`]
    /// so it can join them after killing the children.
    pub watchers: Mutex<Option<Vec<JoinHandle<()>>>>,
    pub display: Arc<DisplayControl>,
    pub quit: Arc<AtomicBool>,
    pub shutting_down: Arc<AtomicBool>,
    pub current_refresh: Arc<AtomicU16>,
    pub current_theme: Arc<AtomicU16>,
    /// Desired HwBridge refresh interval shared with the helper reconcile
    /// thread; updated whenever `set_refresh_time` succeeds.
    #[cfg(windows)]
    pub hwbridge_refresh: Arc<AtomicU16>,
    /// Set once the tray icon was built; when false, closing the window
    /// shuts down instead of hiding into a nonexistent tray.
    pub tray_available: AtomicBool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct StateDto {
    pub version: String,
    pub platform: String,
    pub theme: ThemeState,
    pub refresh: RefreshState,
    pub display: DisplayState,
    pub children: Vec<ChildStatus>,
    pub paths: PathsState,
    pub config_exists: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct ThemeState {
    pub current: u16,
    pub options: Vec<ThemeOption>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct ThemeOption {
    pub index: u16,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct RefreshState {
    pub current: u16,
    pub options: Vec<u16>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct DisplayState {
    pub current: String,
    pub options: Vec<DisplayOption>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct DisplayOption {
    pub index: u16,
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct ChildStatus {
    pub name: String,
    pub healthy: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct PathsState {
    pub config: String,
    pub logs: String,
}

pub fn display_mode_key(mode: DisplayMode) -> &'static str {
    match mode {
        DisplayMode::On => "on",
        DisplayMode::Off => "off",
        DisplayMode::Follow => "follow",
    }
}

pub fn build_state_dto(state: &LauncherState) -> StateDto {
    let current_display = DisplayMode::from_index(state.display.mode.load(Ordering::SeqCst));
    StateDto {
        version: APP_VERSION.to_string(),
        platform: std::env::consts::OS.to_string(),
        theme: ThemeState {
            current: state.current_theme.load(Ordering::SeqCst),
            options: THEME_OPTIONS
                .iter()
                .map(|(index, label)| ThemeOption {
                    index: *index,
                    label: (*label).to_string(),
                })
                .collect(),
        },
        refresh: RefreshState {
            current: state.current_refresh.load(Ordering::SeqCst),
            options: REFRESH_OPTIONS.to_vec(),
        },
        display: DisplayState {
            current: display_mode_key(current_display).to_string(),
            options: DISPLAY_OPTIONS
                .iter()
                .map(|(mode, label)| DisplayOption {
                    index: mode.index(),
                    value: display_mode_key(*mode).to_string(),
                    label: (*label).to_string(),
                })
                .collect(),
        },
        children: state
            .handles
            .iter()
            .map(|handle| ChildStatus {
                name: handle.name.to_string(),
                healthy: handle.healthy.load(Ordering::SeqCst),
            })
            .collect(),
        paths: PathsState {
            config: state.config_path.display().to_string(),
            logs: state.logs_dir.display().to_string(),
        },
        config_exists: state.config_path.exists(),
    }
}

/// Emits the current [`StateDto`] on the `state-changed` event. Errors are
/// ignored (best effort: the window may be hidden/not yet listening).
pub fn emit_state(app: &AppHandle, state: &LauncherState) {
    let _ = app.emit(STATE_EVENT, build_state_dto(state));
}

pub fn validate_theme(theme: u16) -> Result<(), String> {
    if THEME_OPTIONS.iter().any(|(index, _)| *index == theme) {
        return Ok(());
    }
    let allowed: Vec<u16> = THEME_OPTIONS.iter().map(|(index, _)| *index).collect();
    Err(format!(
        "invalid theme {theme}; expected one of {allowed:?}"
    ))
}

pub fn validate_refresh(secs: u16) -> Result<(), String> {
    if REFRESH_OPTIONS.contains(&secs) {
        return Ok(());
    }
    Err(format!(
        "invalid refresh_time {secs}; expected one of {REFRESH_OPTIONS:?}"
    ))
}

pub fn parse_display_mode(value: &str) -> Result<DisplayMode, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "on" => Ok(DisplayMode::On),
        "off" => Ok(DisplayMode::Off),
        "follow" => Ok(DisplayMode::Follow),
        _ => Err(format!(
            "invalid display mode {value:?}; expected \"on\", \"off\" or \"follow\""
        )),
    }
}

/// Reads at most [`MAX_LOG_TAIL_LINES`] lines from the end of `path`.
/// Missing files return an empty list (log rotation / first start); huge
/// files are read only from the last [`MAX_LOG_TAIL_BYTES`] bytes.
pub fn tail_log_file(path: &Path, lines: u32) -> Result<Vec<String>, String> {
    let want = (lines as usize).min(MAX_LOG_TAIL_LINES as usize);
    if want == 0 {
        return Ok(Vec::new());
    }
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(format!("failed to open {}: {err}", path.display())),
    };
    let len = file
        .metadata()
        .map_err(|err| format!("failed to stat {}: {err}", path.display()))?
        .len();
    let read_start = len.saturating_sub(MAX_LOG_TAIL_BYTES);
    let partial_first = if read_start > 0 {
        file.seek(SeekFrom::Start(read_start - 1))
            .map_err(|err| format!("failed to seek {}: {err}", path.display()))?;
        let mut previous = [0u8; 1];
        file.read_exact(&mut previous)
            .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
        previous[0] != b'\n'
    } else {
        false
    };
    file.seek(SeekFrom::Start(read_start))
        .map_err(|err| format!("failed to seek {}: {err}", path.display()))?;
    let mut bytes = Vec::with_capacity((len - read_start) as usize);
    file.read_to_end(&mut bytes)
        .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    Ok(tail_lines_from_bytes(&bytes, want, partial_first))
}

/// Pure tail helper: returns the last `max_lines` lines of `bytes`,
/// dropping a leading partial line when `partial_first` is true (the
/// buffer started in the middle of a line).
pub fn tail_lines_from_bytes(bytes: &[u8], max_lines: usize, partial_first: bool) -> Vec<String> {
    if max_lines == 0 {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(bytes);
    let mut lines: Vec<String> = text.lines().map(ToOwned::to_owned).collect();
    if partial_first && !lines.is_empty() {
        lines.remove(0);
    }
    if lines.len() > max_lines {
        lines.drain(..lines.len() - max_lines);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_dto() -> StateDto {
        StateDto {
            version: APP_VERSION.to_string(),
            platform: "linux".to_string(),
            theme: ThemeState {
                current: 1,
                options: vec![ThemeOption {
                    index: 1,
                    label: "Cyberpunk".to_string(),
                }],
            },
            refresh: RefreshState {
                current: 10,
                options: vec![2, 5, 10, 30],
            },
            display: DisplayState {
                current: "off".to_string(),
                options: vec![DisplayOption {
                    index: 1,
                    value: "off".to_string(),
                    label: "Off".to_string(),
                }],
            },
            children: vec![ChildStatus {
                name: "asterctl".to_string(),
                healthy: true,
            }],
            paths: PathsState {
                config: "/tmp/launcher.toml".to_string(),
                logs: "/tmp/logs".to_string(),
            },
            config_exists: true,
        }
    }

    #[test]
    fn state_dto_serializes_with_snake_case_fields() {
        let value = serde_json::to_value(sample_dto()).unwrap();
        assert_eq!(value["version"], APP_VERSION);
        assert_eq!(APP_VERSION, "0.7.1");
        assert_eq!(value["theme"]["current"], 1);
        assert_eq!(value["theme"]["options"][0]["label"], "Cyberpunk");
        assert_eq!(
            value["refresh"]["options"],
            serde_json::json!([2, 5, 10, 30])
        );
        assert_eq!(value["display"]["current"], "off");
        assert_eq!(value["display"]["options"][0]["value"], "off");
        assert_eq!(value["children"][0]["name"], "asterctl");
        assert_eq!(value["children"][0]["healthy"], true);
        assert_eq!(value["paths"]["config"], "/tmp/launcher.toml");
        assert_eq!(value["paths"]["logs"], "/tmp/logs");
        assert_eq!(value["config_exists"], true);
        assert!(value.get("configExists").is_none());
    }

    #[test]
    fn validates_theme_and_refresh_options() {
        for (index, _) in THEME_OPTIONS {
            assert!(validate_theme(index).is_ok());
        }
        assert!(validate_theme(99).is_err());
        for secs in REFRESH_OPTIONS {
            assert!(validate_refresh(secs).is_ok());
        }
        assert!(validate_refresh(7).is_err());
    }

    #[test]
    fn parses_display_modes_and_rejects_unknown_values() {
        assert_eq!(parse_display_mode("on").unwrap(), DisplayMode::On);
        assert_eq!(parse_display_mode("off").unwrap(), DisplayMode::Off);
        assert_eq!(parse_display_mode(" FOLLOW ").unwrap(), DisplayMode::Follow);
        assert!(parse_display_mode("dimmer").is_err());
        assert!(parse_display_mode("").is_err());
    }

    #[test]
    fn tail_lines_returns_last_lines_and_drops_partial_first_line() {
        assert_eq!(
            tail_lines_from_bytes(b"one\ntwo\nthree\n", 2, false),
            vec!["two".to_string(), "three".to_string()]
        );
        assert_eq!(
            tail_lines_from_bytes(b"artial\ntwo\nthree\n", 2, true),
            vec!["two".to_string(), "three".to_string()]
        );
        assert_eq!(
            tail_lines_from_bytes(b"artial\ntwo\n", 5, true),
            vec!["two".to_string()]
        );
        assert_eq!(tail_lines_from_bytes(b"", 5, false), Vec::<String>::new());
        assert_eq!(
            tail_lines_from_bytes(b"one\n", 0, false),
            Vec::<String>::new()
        );
        assert_eq!(
            tail_lines_from_bytes(b"no trailing newline", 5, false),
            vec!["no trailing newline".to_string()]
        );
        // With a leading newline the previous line's terminator is the
        // first (empty) piece and is dropped with the partial line.
        assert_eq!(
            tail_lines_from_bytes(b"\ntwo\nthree\n", 2, true),
            vec!["two".to_string(), "three".to_string()]
        );
    }

    #[test]
    fn tail_log_file_reads_missing_small_and_capped_logs() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.log");
        assert!(tail_log_file(&missing, 10).unwrap().is_empty());

        let path = dir.path().join("launcher.log");
        std::fs::write(&path, "a\nb\nc\n").unwrap();
        assert_eq!(tail_log_file(&path, 2).unwrap(), vec!["b", "c"]);
        assert!(tail_log_file(&path, 0).unwrap().is_empty());

        let many = (0..250).map(|i| format!("line {i}")).collect::<Vec<_>>();
        std::fs::write(&path, many.join("\n") + "\n").unwrap();
        let tail = tail_log_file(&path, 1000).unwrap();
        assert_eq!(tail.len(), MAX_LOG_TAIL_LINES as usize);
        assert_eq!(tail.first().unwrap(), "line 50");
        assert_eq!(tail.last().unwrap(), "line 249");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn build_state_dto_reflects_state_and_core_options() {
        use aster_launcher_core::process::ChildHandle;
        use std::sync::atomic::AtomicBool;

        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths {
            assets: dir.path().join("assets"),
            binaries: dir.path().join("bin"),
            config: dir.path().join("config"),
            state: dir.path().join("state"),
            runtime: dir.path().join("runtime"),
            logs: dir.path().join("logs"),
            lock: dir.path().join("runtime/launcher.lock"),
            display_state: dir.path().join("runtime/display.state"),
            stuck_file: dir.path().join("runtime/uart.stuck"),
            sensors: dir.path().join("runtime/sensors"),
        };
        std::fs::create_dir_all(&paths.config).unwrap();
        std::fs::create_dir_all(&paths.logs).unwrap();
        let config_path = paths.launcher_config();
        std::fs::write(&config_path, "refresh_time = 10\n").unwrap();
        let log_path = paths.launcher_log();
        let display = DisplayControl::new(
            DisplayMode::On,
            paths.display_state.clone(),
            log_path.clone(),
        );
        let state = LauncherState {
            layout: PlatformLayout {
                paths: paths.clone(),
            },
            config_path: config_path.clone(),
            log_path,
            logs_dir: paths.logs.clone(),
            specs: Arc::new(Mutex::new(Vec::new())),
            handles: vec![ChildHandle {
                name: "asterctl",
                healthy: Arc::new(AtomicBool::new(true)),
                current_child: Arc::new(Mutex::new(None)),
                killed_on_purpose: Arc::new(AtomicBool::new(false)),
            }],
            watchers: Mutex::new(None),
            display,
            quit: Arc::new(AtomicBool::new(false)),
            shutting_down: Arc::new(AtomicBool::new(false)),
            current_refresh: Arc::new(AtomicU16::new(10)),
            current_theme: Arc::new(AtomicU16::new(2)),
            tray_available: AtomicBool::new(true),
        };

        let dto = build_state_dto(&state);
        assert_eq!(dto.version, APP_VERSION);
        assert_eq!(dto.version, "0.7.1");
        assert_eq!(dto.platform, std::env::consts::OS);
        assert_eq!(dto.theme.current, 2);
        assert_eq!(dto.theme.options.len(), THEME_OPTIONS.len());
        assert_eq!(dto.refresh.current, 10);
        assert_eq!(dto.refresh.options, REFRESH_OPTIONS.to_vec());
        assert_eq!(dto.display.current, "on");
        assert_eq!(dto.display.options.len(), DISPLAY_OPTIONS.len());
        assert_eq!(dto.children.len(), 1);
        assert_eq!(dto.children[0].name, "asterctl");
        assert!(dto.children[0].healthy);
        assert_eq!(dto.paths.config, config_path.display().to_string());
        assert_eq!(dto.paths.logs, paths.logs.display().to_string());
        assert!(dto.config_exists);
    }
}
