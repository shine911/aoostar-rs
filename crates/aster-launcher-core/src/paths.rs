// SPDX-License-Identifier: MIT OR Apache-2.0

use std::path::{Path, PathBuf};

/// All filesystem locations used by the launcher.  Linux follows the XDG
/// directory specification; environment overrides make the resolver useful
/// for tests and portable development builds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LauncherPaths {
    pub assets: PathBuf,
    pub binaries: PathBuf,
    pub config: PathBuf,
    pub state: PathBuf,
    pub runtime: PathBuf,
    pub logs: PathBuf,
    pub lock: PathBuf,
    pub display_state: PathBuf,
    pub stuck_file: PathBuf,
    pub sensors: PathBuf,
}

impl LauncherPaths {
    pub fn linux() -> Self {
        Self::from_lookup(|name| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
    }

    /// Resolve paths from a supplied environment lookup. Keeping lookup
    /// injectable makes fallback and XDG precedence tests deterministic
    /// without mutating the process environment (which is unsafe in 2024).
    pub fn from_lookup<F>(lookup: F) -> Self
    where
        F: Fn(&str) -> Option<PathBuf>,
    {
        let home = lookup("HOME")
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/tmp")));
        let assets =
            lookup("AOOSTAR_ASSET_DIR").unwrap_or_else(|| PathBuf::from("/usr/share/aoostar-rs"));
        let binaries =
            lookup("AOOSTAR_BIN_DIR").unwrap_or_else(|| PathBuf::from("/usr/lib/aoostar-rs"));
        let config = lookup("AOOSTAR_CONFIG_DIR")
            .or_else(|| lookup("XDG_CONFIG_HOME").map(|p| p.join("aoostar-rs")))
            .unwrap_or_else(|| home.join(".config/aoostar-rs"));
        let state = lookup("AOOSTAR_STATE_DIR")
            .or_else(|| lookup("XDG_STATE_HOME").map(|p| p.join("aoostar-rs")))
            .unwrap_or_else(|| home.join(".local/state/aoostar-rs"));
        let runtime = lookup("AOOSTAR_RUNTIME_DIR")
            .or_else(|| lookup("XDG_RUNTIME_DIR").map(|p| p.join("aoostar-rs")))
            .unwrap_or_else(|| state.join("runtime"));
        Self {
            logs: state.join("logs"),
            lock: runtime.join("launcher.lock"),
            display_state: runtime.join("display.state"),
            stuck_file: runtime.join("uart.stuck"),
            sensors: runtime.join("sensors"),
            assets,
            binaries,
            config,
            state,
            runtime,
        }
    }

    /// Windows layout: immutable assets/binaries stay in the install folder,
    /// while every writable file lives under `%LOCALAPPDATA%\aoostar-rs`.
    pub fn windows(install_dir: PathBuf, local_app_data: PathBuf) -> Self {
        let root = local_app_data.join("aoostar-rs");
        let runtime = root.join("runtime");
        Self {
            binaries: install_dir.join("bin"),
            logs: root.join("logs"),
            lock: runtime.join("launcher.lock"),
            display_state: runtime.join("display.state"),
            stuck_file: runtime.join("uart.stuck"),
            sensors: runtime.join("sensors"),
            config: root.clone(),
            state: root,
            runtime,
            assets: install_dir,
        }
    }

    /// Resolves the Windows layout from `LOCALAPPDATA` (falling back to
    /// `USERPROFILE\AppData\Local`, then a temp directory) so tests can
    /// inject an environment lookup without mutating process state.
    pub fn windows_from_lookup<F>(install_dir: PathBuf, lookup: F) -> Self
    where
        F: Fn(&str) -> Option<PathBuf>,
    {
        let local_app_data = lookup("LOCALAPPDATA")
            .or_else(|| lookup("USERPROFILE").map(|home| home.join("AppData").join("Local")))
            .unwrap_or_else(|| std::env::temp_dir().join("aoostar-rs-local"));
        Self::windows(install_dir, local_app_data)
    }

    pub fn assets_cfg(&self) -> PathBuf {
        self.assets.join("cfg")
    }
    pub fn fonts(&self) -> PathBuf {
        self.assets.join("fonts")
    }
    pub fn launcher_config(&self) -> PathBuf {
        self.config.join("launcher.toml")
    }
    pub fn launcher_log(&self) -> PathBuf {
        self.logs.join("launcher.log")
    }
    /// Per-user launcher UI state: `%LOCALAPPDATA%\aoostar-rs\ui-state.json`
    /// on Windows, `$XDG_STATE_HOME/aoostar-rs/ui-state.json` on Linux.
    /// On Windows `state` and `config` both point at the `aoostar-rs` root.
    pub fn ui_state_file(&self) -> PathBuf {
        self.state.join("ui-state.json")
    }
    pub fn monitor_config(&self, name: &str) -> PathBuf {
        let p = PathBuf::from(name);
        if p.is_absolute() {
            p
        } else {
            self.assets_cfg().join(p)
        }
    }
}

/// Result of first-run Windows config provisioning/migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigProvisionOutcome {
    /// The user config already existed; nothing was written.
    AlreadyPresent,
    /// A legacy `<install_dir>\launcher.toml` was copied to the user state
    /// directory (comments preserved).
    Migrated { from: PathBuf },
    /// No legacy config was found; the packaged default was copied.
    SeededDefault,
    /// Neither a legacy config nor the packaged default could be read.
    DefaultMissing { path: PathBuf },
    /// The target file could not be written.
    WriteFailed { error: String },
}

/// Provisions `<target>` (Windows `%LOCALAPPDATA%\aoostar-rs\launcher.toml`):
/// if a readable legacy `<install_dir>\launcher.toml` exists (upgrading from
/// the old elevated A1 layout), migrate it verbatim once; otherwise seed from
/// the packaged `launcher.default.toml`. Logs migration/errors to `log_path`
/// and never panics.
pub fn provision_user_config(
    target: &Path,
    default_file: &Path,
    legacy_file: Option<&Path>,
    log_path: &Path,
) -> ConfigProvisionOutcome {
    if target.exists() {
        return ConfigProvisionOutcome::AlreadyPresent;
    }
    if let Some(legacy) = legacy_file
        && legacy.is_file()
    {
        match std::fs::read_to_string(legacy) {
            Ok(text) => {
                return write_provisioned_config(
                    target,
                    &text,
                    log_path,
                    ConfigProvisionOutcome::Migrated {
                        from: legacy.to_path_buf(),
                    },
                    &format!(
                        "config: migrated launcher.toml from {} to {}",
                        legacy.display(),
                        target.display()
                    ),
                );
            }
            Err(err) => crate::logging::append_line(
                log_path,
                &format!(
                    "config: cannot read legacy {}: {err}; trying packaged default",
                    legacy.display()
                ),
            ),
        }
    }
    match std::fs::read_to_string(default_file) {
        Ok(text) => write_provisioned_config(
            target,
            &text,
            log_path,
            ConfigProvisionOutcome::SeededDefault,
            &format!(
                "config: seeded {} from packaged default {}",
                target.display(),
                default_file.display()
            ),
        ),
        Err(err) => {
            crate::logging::append_line(
                log_path,
                &format!(
                    "config: cannot read packaged defaults {}: {err}",
                    default_file.display()
                ),
            );
            ConfigProvisionOutcome::DefaultMissing {
                path: default_file.to_path_buf(),
            }
        }
    }
}

fn write_provisioned_config(
    target: &Path,
    contents: &str,
    log_path: &Path,
    outcome: ConfigProvisionOutcome,
    log_message: &str,
) -> ConfigProvisionOutcome {
    if let Some(parent) = target.parent() {
        if let Err(err) = std::fs::create_dir_all(parent) {
            let error = err.to_string();
            crate::logging::append_line(
                log_path,
                &format!("config: cannot create {}: {err}", parent.display()),
            );
            return ConfigProvisionOutcome::WriteFailed { error };
        }
    }
    match std::fs::write(target, contents) {
        Ok(()) => {
            crate::logging::append_line(log_path, log_message);
            outcome
        }
        Err(err) => {
            let error = err.to_string();
            crate::logging::append_line(
                log_path,
                &format!("config: cannot write {}: {err}", target.display()),
            );
            ConfigProvisionOutcome::WriteFailed { error }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_are_user_writable_and_absolute_by_default() {
        let p = LauncherPaths::from_lookup(|_| None);
        assert!(p.config.ends_with("aoostar-rs"));
        assert!(p.runtime.ends_with("aoostar-rs") || p.runtime.ends_with("runtime"));
        assert!(p.sensors.starts_with(&p.runtime));
        assert!(p.config.is_absolute());
        assert!(p.runtime.is_absolute());
    }

    #[test]
    fn xdg_and_aoostar_overrides_have_expected_precedence() {
        let mut vars = std::collections::HashMap::new();
        vars.insert("HOME", PathBuf::from("/home/tester"));
        vars.insert("XDG_CONFIG_HOME", PathBuf::from("/tmp/config"));
        vars.insert("XDG_STATE_HOME", PathBuf::from("/tmp/state"));
        vars.insert("XDG_RUNTIME_DIR", PathBuf::from("/run/user/42"));
        vars.insert("AOOSTAR_CONFIG_DIR", PathBuf::from("/tmp/custom-config"));
        let p = LauncherPaths::from_lookup(|name| vars.get(name).cloned());
        assert_eq!(p.config, PathBuf::from("/tmp/custom-config"));
        assert_eq!(p.logs, PathBuf::from("/tmp/state/aoostar-rs/logs"));
        assert_eq!(p.runtime, PathBuf::from("/run/user/42/aoostar-rs"));
        assert_eq!(
            p.ui_state_file(),
            PathBuf::from("/tmp/state/aoostar-rs/ui-state.json")
        );
    }
    #[test]
    fn monitor_absolute_path_is_preserved() {
        let p = LauncherPaths::linux();
        let absolute = if cfg!(windows) {
            PathBuf::from(r"C:\monitor.json")
        } else {
            PathBuf::from("/tmp/monitor.json")
        };
        assert_eq!(p.monitor_config(absolute.to_str().unwrap()), absolute);
    }

    #[test]
    fn windows_layout_keeps_assets_in_install_dir_and_state_in_local_app_data() {
        let install = PathBuf::from("/Program Files/AOOSTAR LCD");
        let local = PathBuf::from("/Users/tester/AppData/Local");
        let p = LauncherPaths::windows(install.clone(), local.clone());
        let root = local.join("aoostar-rs");
        assert_eq!(p.assets, install);
        assert_eq!(p.binaries, install.join("bin"));
        assert_eq!(p.launcher_config(), root.join("launcher.toml"));
        assert_eq!(p.logs, root.join("logs"));
        assert_eq!(p.logs, root.join("logs"));
        assert_eq!(p.launcher_log(), root.join("logs").join("launcher.log"));
        assert_eq!(p.runtime, root.join("runtime"));
        assert_eq!(p.display_state, root.join("runtime").join("display.state"));
        assert_eq!(p.stuck_file, root.join("runtime").join("uart.stuck"));
        assert_eq!(p.sensors, root.join("runtime").join("sensors"));
        assert_eq!(p.ui_state_file(), root.join("ui-state.json"));
        assert_eq!(p.assets_cfg(), install.join("cfg"));
        assert_eq!(p.fonts(), install.join("fonts"));
        assert_eq!(
            p.monitor_config("Monitor3.json"),
            install.join("cfg").join("Monitor3.json")
        );
    }

    #[test]
    fn windows_layout_lookup_prefers_localappdata_then_userprofile() {
        let mut vars = std::collections::HashMap::new();
        vars.insert("LOCALAPPDATA", PathBuf::from("/custom/local"));
        let p = LauncherPaths::windows_from_lookup(PathBuf::from("/install"), |name| {
            vars.get(name).cloned()
        });
        assert_eq!(p.config, PathBuf::from("/custom/local/aoostar-rs"));

        let mut vars = std::collections::HashMap::new();
        vars.insert("USERPROFILE", PathBuf::from("/home/tester"));
        let p = LauncherPaths::windows_from_lookup(PathBuf::from("/install"), |name| {
            vars.get(name).cloned()
        });
        assert_eq!(
            p.config,
            PathBuf::from("/home/tester/AppData/Local/aoostar-rs")
        );
    }

    #[test]
    fn provision_config_seeds_packaged_default_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("state").join("launcher.toml");
        let default = dir.path().join("launcher.default.toml");
        let log = dir.path().join("logs").join("launcher.log");
        std::fs::write(&default, "# default\nrefresh_time = 5\n").unwrap();

        assert_eq!(
            provision_user_config(&target, &default, None, &log),
            ConfigProvisionOutcome::SeededDefault
        );
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "# default\nrefresh_time = 5\n"
        );
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("seeded"));

        std::fs::write(&target, "theme = 3\n").unwrap();
        assert_eq!(
            provision_user_config(&target, &default, None, &log),
            ConfigProvisionOutcome::AlreadyPresent
        );
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "theme = 3\n");
    }

    #[test]
    fn provision_config_migrates_legacy_comments_once() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("install");
        std::fs::create_dir_all(&install).unwrap();
        let legacy = install.join("launcher.toml");
        let default = install.join("launcher.default.toml");
        let target = dir
            .path()
            .join("local")
            .join("aoostar-rs")
            .join("launcher.toml");
        let log = dir.path().join("logs").join("launcher.log");
        std::fs::write(&legacy, "# user comment\nrefresh_time = 10\ntheme = 3\n").unwrap();
        std::fs::write(&default, "refresh_time = 5\n").unwrap();

        assert_eq!(
            provision_user_config(&target, &default, Some(&legacy), &log),
            ConfigProvisionOutcome::Migrated {
                from: legacy.clone()
            }
        );
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "# user comment\nrefresh_time = 10\ntheme = 3\n"
        );
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("migrated launcher.toml"));
        // The legacy file itself is left untouched.
        assert!(legacy.exists());

        // A second run never overwrites the user's state.
        std::fs::write(&target, "theme = 1\n").unwrap();
        assert_eq!(
            provision_user_config(&target, &default, Some(&legacy), &log),
            ConfigProvisionOutcome::AlreadyPresent
        );
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "theme = 1\n");
    }

    #[test]
    fn provision_config_reports_missing_default() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("state").join("launcher.toml");
        let default = dir.path().join("missing.toml");
        let log = dir.path().join("logs").join("launcher.log");
        assert_eq!(
            provision_user_config(&target, &default, None, &log),
            ConfigProvisionOutcome::DefaultMissing { path: default }
        );
        assert!(!target.exists());
        assert!(
            std::fs::read_to_string(&log)
                .unwrap()
                .contains("cannot read packaged defaults")
        );
    }
}
