// SPDX-License-Identifier: MIT OR Apache-2.0

//! Concise setup/uninstall log under `%LOCALAPPDATA%\aoostar-rs\logs\` with a
//! temp-file fallback when that location is unavailable or unsafe.

use crate::fsutil;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const SETUP_LOG_FILE: &str = "setup.log";
pub const UNINSTALL_LOG_FILE: &str = "uninstall.log";
pub const FALLBACK_SETUP_LOG: &str = "aoostar-setup.log";
pub const FALLBACK_UNINSTALL_LOG: &str = "aoostar-uninstall.log";
const MAX_LOG_BYTES: u64 = 512 * 1024;

/// Picks the preferred vs fallback log path from injected environment roots.
pub fn choose_log_candidates(
    local_app_data: Option<&Path>,
    temp_dir: Option<&Path>,
    filename: &str,
    fallback_name: &str,
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(base) = local_app_data
        && !base.as_os_str().is_empty()
    {
        candidates.push(base.join("aoostar-rs").join("logs").join(filename));
    }
    if let Some(temp) = temp_dir
        && !temp.as_os_str().is_empty()
    {
        candidates.push(temp.join(fallback_name));
    }
    candidates
}

pub struct LogSink {
    path: Option<PathBuf>,
    failed: bool,
}

impl LogSink {
    pub fn open_preferred(filename: &str, fallback_name: &str) -> Self {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let temp = std::env::var_os("TEMP")
            .or_else(|| std::env::var_os("TMP"))
            .map(PathBuf::from)
            .or_else(|| Some(std::env::temp_dir()));
        let candidates =
            choose_log_candidates(local.as_deref(), temp.as_deref(), filename, fallback_name);
        for candidate in candidates {
            if open_candidate(&candidate).is_ok() {
                let sink = Self {
                    path: Some(candidate),
                    failed: false,
                };
                return sink;
            }
        }
        Self {
            path: None,
            failed: true,
        }
    }

    pub fn for_setup() -> Self {
        Self::open_preferred(SETUP_LOG_FILE, FALLBACK_SETUP_LOG)
    }

    pub fn for_uninstall() -> Self {
        Self::open_preferred(UNINSTALL_LOG_FILE, FALLBACK_UNINSTALL_LOG)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn path_display(&self) -> String {
        self.path
            .as_deref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "unavailable".to_string())
    }

    pub fn line(&mut self, message: &str) {
        let Some(path) = self.path.as_ref() else {
            return;
        };
        let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let available = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
        let append = available <= MAX_LOG_BYTES;
        let mut options = fs::OpenOptions::new();
        options.create(true).write(true);
        if append {
            options.append(true);
        } else {
            options.truncate(true);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
        }
        match options.open(path) {
            Ok(mut file) => {
                if let Ok(meta) = file.metadata()
                    && (fsutil::metadata_is_reparse(&meta) || meta.is_dir())
                {
                    self.failed = true;
                    return;
                }
                let line = format!("[{stamp}] {message}\n");
                if file.write_all(line.as_bytes()).is_err() {
                    self.failed = true;
                }
            }
            Err(_) => self.failed = true,
        }
    }

    pub fn error(&mut self, context: &str, error: &str) {
        self.line(&format!("ERROR: {context}: {error}"));
    }
}

fn ensure_safe_directory(dir: &Path) -> Result<(), String> {
    use std::path::Component;
    let mut current = std::path::PathBuf::new();
    for component in dir.components() {
        current.push(component);
        if matches!(component, Component::Prefix(_) | Component::RootDir) {
            continue;
        }
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if fsutil::metadata_is_reparse(&meta) || !meta.is_dir() {
                    return Err(format!(
                        "{} is not a safe regular directory",
                        current.display()
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(&current).map_err(|create_err| {
                    format!(
                        "cannot create log directory {}: {create_err}",
                        current.display()
                    )
                })?;
                let meta = fs::symlink_metadata(&current).map_err(|inspect_err| {
                    format!("{}: cannot inspect: {inspect_err}", current.display())
                })?;
                if fsutil::metadata_is_reparse(&meta) || !meta.is_dir() {
                    return Err(format!(
                        "{} is not a safe regular directory",
                        current.display()
                    ));
                }
            }
            Err(err) => {
                return Err(format!("{}: cannot inspect: {err}", current.display()));
            }
        }
    }
    Ok(())
}

fn open_candidate(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        ensure_safe_directory(parent)?;
    }
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => Some(meta),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => {
            return Err(format!(
                "{}: cannot inspect log file: {err}",
                path.display()
            ));
        }
    };
    if let Some(meta) = meta {
        if fsutil::metadata_is_reparse(&meta) || meta.is_dir() {
            return Err(format!("{} is not a regular log file", path.display()));
        }
    }
    let mut options = fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000);
    }
    let mut file = options
        .open(path)
        .map_err(|err| format!("cannot open log {}: {err}", path.display()))?;
    if let Ok(meta) = file.metadata()
        && (fsutil::metadata_is_reparse(&meta) || meta.is_dir())
    {
        return Err(format!("{} is not a regular log file", path.display()));
    }
    file.write_all(b"")
        .map_err(|err| format!("cannot write log {}: {err}", path.display()))?;
    Ok(())
}

/// A tiny helper used by engines to append to a log sink while borrowing it.
pub fn log_line(sink: &mut LogSink, message: &str) {
    sink.line(message);
}

#[allow(dead_code)]
fn _unused(_: io::Error) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_localappdata_then_temp_fallback() {
        let local = Path::new("/base/LocalAppData");
        let temp = Path::new("/base/Temp");
        let candidates =
            choose_log_candidates(Some(local), Some(temp), SETUP_LOG_FILE, FALLBACK_SETUP_LOG);
        assert_eq!(
            candidates,
            vec![
                local.join("aoostar-rs").join("logs").join("setup.log"),
                temp.join("aoostar-setup.log"),
            ]
        );
        let only_temp =
            choose_log_candidates(None, Some(temp), UNINSTALL_LOG_FILE, FALLBACK_UNINSTALL_LOG);
        assert_eq!(only_temp, vec![temp.join("aoostar-uninstall.log")]);
        assert!(choose_log_candidates(None, None, SETUP_LOG_FILE, FALLBACK_SETUP_LOG).is_empty());
    }

    #[test]
    fn writes_log_lines() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("logs").join("setup.log");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut sink = LogSink {
            path: Some(path.clone()),
            failed: false,
        };
        sink.line("hello");
        sink.error("step", "boom");
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("hello"));
        assert!(raw.contains("ERROR: step: boom"));
    }
}
