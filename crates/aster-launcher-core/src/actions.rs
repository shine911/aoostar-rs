// SPDX-License-Identifier: MIT OR Apache-2.0

//! Shared launcher actions used by both the existing tray binary and the
//! upcoming Tauri control panel.
//!
//! Each action persists the user's choice to `launcher.toml`, reloads the
//! config from disk (so sibling choices made since startup survive), rebuilds
//! the child specs via a caller-supplied platform layout closure, restarts
//! the affected child processes by killing them (their watchers respawn with
//! the new specs), and updates the atomic the UI uses for its checked state.
//! Failures are logged and leave the active state untouched; none of these
//! functions panic.

use crate::config::{self, DisplayMode, LauncherConfig};
use crate::display::DisplayControl;
use crate::logging;
use crate::process::{ChildHandle, ChildSpec, kill_named};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU16, Ordering};

/// Persists `refresh_time = secs`, reloads `launcher.toml`, rebuilds the
/// child specs with `build_specs` (Windows: `process::windows_child_specs`,
/// Linux: `process::linux_child_specs`), and restarts `aster-sysinfo` by
/// killing it; its watcher respawns with the updated arguments. On Windows
/// the launcher additionally asks the helper service to update HwBridge via
/// `EnsureSensors` (the service is not a launcher child). Updates `current`
/// only when the restart was requested.
///
/// Returns `true` when the new interval was persisted, the specs were
/// replaced, and the restart was requested.
pub fn apply_refresh<F>(
    secs: u16,
    config_path: &Path,
    log_path: &Path,
    specs: &Mutex<Vec<ChildSpec>>,
    handles: &[ChildHandle],
    current: &AtomicU16,
    build_specs: F,
) -> bool
where
    F: FnOnce(&LauncherConfig) -> Vec<ChildSpec>,
{
    // 1. persist the choice so it survives a launcher restart
    if let Err(err) = config::set_refresh_time_with_log(config_path, log_path, secs) {
        #[cfg(windows)]
        logging::append_line(
            log_path,
            &format!(
                "failed to write refresh_time={secs}s to {}: {err}",
                config_path.display()
            ),
        );
        #[cfg(not(windows))]
        logging::append_line(
            log_path,
            &format!("tray: failed to persist refresh_time={secs}: {err}"),
        );
        return false;
    }
    #[cfg(windows)]
    logging::append_line(
        log_path,
        &format!(
            "tray: refresh_time set to {secs}s; restarting aster-sysinfo (HwBridge refresh via helper service)"
        ),
    );

    // 2. rebuild the specs with the new shared interval; reload from disk so
    // the other menu choice (theme <-> refresh) survives in the rebuilt specs.
    let new_cfg = LauncherConfig::load_with_log(config_path, log_path);
    if new_cfg.refresh_time != Some(secs) {
        logging::append_line(
            log_path,
            &format!("tray: reload did not retain refresh_time={secs}; refusing restart"),
        );
        return false;
    }
    let mut guard = match specs.lock() {
        Ok(guard) => guard,
        Err(_err) => {
            #[cfg(windows)]
            logging::append_line(
                log_path,
                &format!("child specs mutex poisoned, refusing to restart children: {_err}"),
            );
            #[cfg(not(windows))]
            logging::append_line(
                log_path,
                "tray: child specs mutex poisoned; refusing refresh restart",
            );
            return false;
        }
    };
    *guard = build_specs(&new_cfg);
    drop(guard);

    // 3. kill the refresh-driven user-mode child; its watcher respawns it
    // with the updated arguments. HwBridge is supervised by `aoostar-helper`
    // on Windows and notified separately through the helper pipe.
    if let Err(err) = kill_named(handles, &["aster-sysinfo"]) {
        logging::append_line(log_path, &format!("tray: {err}"));
        return false;
    }

    current.store(secs, Ordering::SeqCst);
    #[cfg(not(windows))]
    logging::append_line(
        log_path,
        &format!("tray: refresh_time={secs} persisted and aster-sysinfo restart requested"),
    );
    true
}

/// Persists `theme = theme`, reloads `launcher.toml`, rebuilds the child
/// specs with `build_specs`, and restarts `asterctl` by killing it; its
/// watcher respawns it with the new `--theme` argument. Updates `current`
/// only when the restart was requested.
///
/// Returns `true` on success.
pub fn apply_theme<F>(
    theme: u16,
    config_path: &Path,
    log_path: &Path,
    specs: &Mutex<Vec<ChildSpec>>,
    handles: &[ChildHandle],
    current: &AtomicU16,
    build_specs: F,
) -> bool
where
    F: FnOnce(&LauncherConfig) -> Vec<ChildSpec>,
{
    // 1. persist the choice so it survives a launcher restart
    if let Err(err) = config::set_theme_with_log(config_path, log_path, theme) {
        #[cfg(windows)]
        logging::append_line(
            log_path,
            &format!(
                "failed to write theme={theme} to {}: {err}",
                config_path.display()
            ),
        );
        #[cfg(not(windows))]
        logging::append_line(
            log_path,
            &format!("tray: failed to persist theme={theme}: {err}"),
        );
        return false;
    }
    #[cfg(windows)]
    logging::append_line(
        log_path,
        &format!("tray: theme set to {theme}; restarting asterctl"),
    );

    // 2. rebuild the specs with the new theme; reload from disk so the other
    // menu choice (refresh <-> theme) survives in the rebuilt specs.
    let new_cfg = LauncherConfig::load_with_log(config_path, log_path);
    if new_cfg.theme != Some(theme) {
        logging::append_line(
            log_path,
            &format!("tray: reload did not retain theme={theme}; refusing restart"),
        );
        return false;
    }
    let mut guard = match specs.lock() {
        Ok(guard) => guard,
        Err(_err) => {
            #[cfg(windows)]
            logging::append_line(
                log_path,
                &format!("child specs mutex poisoned, refusing to restart children: {_err}"),
            );
            #[cfg(not(windows))]
            logging::append_line(
                log_path,
                "tray: child specs mutex poisoned; refusing theme restart",
            );
            return false;
        }
    };
    *guard = build_specs(&new_cfg);
    drop(guard);

    // 3. kill asterctl; its watcher respawns it with the updated --theme arg
    if let Err(err) = kill_named(handles, &["asterctl"]) {
        logging::append_line(log_path, &format!("tray: {err}"));
        return false;
    }

    current.store(theme, Ordering::SeqCst);
    #[cfg(not(windows))]
    logging::append_line(
        log_path,
        &format!("tray: theme={theme} persisted and asterctl restart requested"),
    );
    true
}

/// Persists `display_mode = mode`, reloads `launcher.toml` to verify it was
/// retained, and applies it immediately through `display` (writes
/// `cfg/display.state` for asterctl; no child restart needed).
///
/// On Linux "Follow screen state" is unsupported (the tray does not offer
/// it); it is logged and substituted with `On`, matching the previous Linux
/// tray behaviour.
///
/// Returns `true` when the mode was persisted and applied.
pub fn apply_display_mode(
    mode: DisplayMode,
    config_path: &Path,
    log_path: &Path,
    display: &DisplayControl,
) -> bool {
    #[cfg(target_os = "linux")]
    let mode = if mode == DisplayMode::Follow {
        logging::append_line(
            log_path,
            "tray: Follow screen state is unsupported on Linux; using On",
        );
        DisplayMode::On
    } else {
        mode
    };

    if let Err(err) = config::set_display_mode_with_log(config_path, log_path, mode) {
        #[cfg(windows)]
        logging::append_line(
            log_path,
            &format!(
                "failed to write display_mode={mode:?} to {}: {err}",
                config_path.display()
            ),
        );
        #[cfg(not(windows))]
        logging::append_line(log_path, &format!("failed to persist display mode: {err}"));
        return false;
    }

    let cfg = LauncherConfig::load_with_log(config_path, log_path);
    if cfg.display_mode != Some(mode) {
        logging::append_line(
            log_path,
            &format!("tray: reload did not retain display_mode={mode:?}"),
        );
        return false;
    }

    #[cfg(windows)]
    {
        logging::append_line(log_path, &format!("tray: display mode set to {mode:?}"));
        display.apply_mode(mode)
    }
    #[cfg(not(windows))]
    {
        if !display.apply_mode(mode) {
            return false;
        }
        logging::append_line(
            log_path,
            &format!("tray: display mode {mode:?} persisted and applied"),
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn dummy_spec(cfg: &LauncherConfig, name: &'static str) -> ChildSpec {
        ChildSpec {
            name,
            base_dir: PathBuf::from("/tmp"),
            exe_path: PathBuf::from("/tmp/exe"),
            args: vec![
                format!("refresh={}", cfg.sysinfo_refresh_effective()),
                format!("theme={:?}", cfg.theme),
            ],
            log_path: PathBuf::from("/tmp/child.log"),
        }
    }

    #[test]
    fn apply_refresh_persists_rebuilds_and_preserves_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("launcher.toml");
        let log_path = dir.path().join("launcher.log");
        std::fs::write(
            &config_path,
            "# keep\nmonitor_config = \"Monitor3.json\"\ntheme = 2\nrefresh_time = 5\n",
        )
        .unwrap();

        let specs = Mutex::new(vec![dummy_spec(&LauncherConfig::default(), "old")]);
        let current = AtomicU16::new(5);
        let ok = apply_refresh(30, &config_path, &log_path, &specs, &[], &current, |cfg| {
            vec![dummy_spec(cfg, "aster-sysinfo")]
        });
        assert!(ok);
        assert_eq!(current.load(Ordering::SeqCst), 30);

        let text = std::fs::read_to_string(&config_path).unwrap();
        assert!(text.contains("# keep"));
        assert!(text.contains("refresh_time = 30"));
        assert!(text.contains("theme = 2"));
        let guard = specs.lock().unwrap();
        assert_eq!(guard.len(), 1);
        assert_eq!(guard[0].name, "aster-sysinfo");
        assert_eq!(guard[0].args, vec!["refresh=30", "theme=Some(2)"]);
        drop(guard);

        let log = std::fs::read_to_string(&log_path).unwrap();
        assert!(log.contains("refresh_time=30"));
    }

    #[test]
    fn apply_theme_persists_rebuilds_and_preserves_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("launcher.toml");
        let log_path = dir.path().join("launcher.log");
        std::fs::write(
            &config_path,
            "monitor_config = \"Monitor3.json\"\nrefresh_time = 10\n",
        )
        .unwrap();

        let specs = Mutex::new(vec![dummy_spec(&LauncherConfig::default(), "old")]);
        let current = AtomicU16::new(0);
        let ok = apply_theme(3, &config_path, &log_path, &specs, &[], &current, |cfg| {
            let mut spec = dummy_spec(cfg, "asterctl");
            spec.args.push("--theme".into());
            spec.args.push(cfg.theme.unwrap_or(0).to_string());
            vec![spec]
        });
        assert!(ok);
        assert_eq!(current.load(Ordering::SeqCst), 3);

        let text = std::fs::read_to_string(&config_path).unwrap();
        assert!(text.contains("theme = 3"));
        assert!(text.contains("refresh_time = 10"));
        let guard = specs.lock().unwrap();
        assert_eq!(guard[0].name, "asterctl");
        assert_eq!(guard[0].args.last().map(String::as_str), Some("3"));
        assert_eq!(guard[0].args[1], "theme=Some(3)");
        drop(guard);

        let log = std::fs::read_to_string(&log_path).unwrap();
        assert!(log.contains("theme=3"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn apply_display_mode_persists_and_updates_display_state() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("launcher.toml");
        let log_path = dir.path().join("launcher.log");
        let state_file = dir.path().join("display.state");
        let display = DisplayControl::new(DisplayMode::On, state_file.clone(), log_path.clone());

        assert!(apply_display_mode(
            DisplayMode::Off,
            &config_path,
            &log_path,
            &display
        ));

        let text = std::fs::read_to_string(&config_path).unwrap();
        assert!(text.contains("display_mode = \"off\""));
        assert_eq!(
            display.mode.load(Ordering::SeqCst),
            DisplayMode::Off.index()
        );
        assert_eq!(std::fs::read_to_string(&state_file).unwrap(), "off\n");

        // Linux substitutes Follow with On instead of persisting "follow".
        assert!(apply_display_mode(
            DisplayMode::Follow,
            &config_path,
            &log_path,
            &display
        ));
        let text = std::fs::read_to_string(&config_path).unwrap();
        assert!(text.contains("display_mode = \"on\""));
        assert_eq!(display.mode.load(Ordering::SeqCst), DisplayMode::On.index());
        assert_eq!(std::fs::read_to_string(&state_file).unwrap(), "on\n");
    }

    #[test]
    fn failed_persist_leaves_current_and_specs_untouched() {
        let dir = tempfile::tempdir().unwrap();
        // A directory at the config path makes the atomic write fail.
        let config_path = dir.path().join("launcher.toml");
        std::fs::create_dir_all(&config_path).unwrap();
        let log_path = dir.path().join("launcher.log");

        let specs = Mutex::new(vec![dummy_spec(&LauncherConfig::default(), "old")]);
        let current = AtomicU16::new(5);
        let ok = apply_refresh(30, &config_path, &log_path, &specs, &[], &current, |_| {
            panic!("spec builder must not run after persist failure")
        });
        assert!(!ok);
        assert_eq!(current.load(Ordering::SeqCst), 5);
        assert_eq!(specs.lock().unwrap()[0].name, "old");
    }
}
