// SPDX-License-Identifier: MIT OR Apache-2.0

//! Windows uninstall engine for `<dest>\uninstall.exe`.

use crate::fsutil;
use crate::logging::LogSink;
use crate::manifest::{self, DestinationState};
use crate::paths::path_inside_or_equal;
use crate::preflight::{PreflightContext, PreflightRequest, evaluate_destination};
use crate::shortcuts;
use crate::win;

use aster_helper::guard;
use std::fs;
use std::path::{Path, PathBuf};

pub const UNINSTALL_WINDOW_TITLE: &str = "Uninstall AOOSTAR LCD";

#[derive(Debug, Clone)]
pub struct UninstallOptions {
    pub destination: PathBuf,
}

#[derive(Debug, Clone)]
pub struct UninstallProgress {
    pub step: String,
    pub percent: u8,
}

#[derive(Debug, Clone)]
pub struct UninstallSummary {
    pub destination: PathBuf,
    pub removed_files: usize,
    pub removed_dirs: usize,
    pub root_removed: bool,
    pub leftovers: usize,
    pub deferred_cleanup: bool,
    pub warnings: Vec<String>,
    pub log_path: String,
}

pub fn detect_install_dir() -> Result<PathBuf, String> {
    let exe = std::env::current_exe()
        .map_err(|err| format!("cannot determine uninstaller path: {err}"))?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "uninstaller path has no parent folder".to_string())
}

fn preflight_context() -> PreflightContext {
    let mut user_writable_roots = Vec::new();
    for var in [
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
        "PUBLIC",
    ] {
        if let Some(value) = std::env::var_os(var)
            && !value.is_empty()
        {
            user_writable_roots.push(PathBuf::from(value).display().to_string());
        }
    }
    PreflightContext {
        system_root: win::windows_dir()
            .ok()
            .map(|path| path.display().to_string()),
        program_files: win::known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_ProgramFiles)
            .ok()
            .map(|path| path.display().to_string()),
        program_files_x86: win::known_folder(
            &windows_sys::Win32::UI::Shell::FOLDERID_ProgramFilesX86,
        )
        .ok()
        .map(|path| path.display().to_string()),
        program_data: win::program_data_dir()
            .ok()
            .map(|path| path.display().to_string()),
        user_writable_roots,
        source_dir: None,
    }
}

pub fn preflight_uninstall_destination(raw_destination: &str) -> Result<PathBuf, String> {
    if raw_destination.trim().is_empty() {
        return Err("Install folder must not be empty.".to_string());
    }
    let full = win::full_path(raw_destination)?;
    let decision = evaluate_destination(
        &PreflightRequest {
            destination: full,
            for_uninstall: true,
        },
        &preflight_context(),
    )?;
    let destination = PathBuf::from(&decision.destination);
    guard::check_destination_path(&destination).map_err(|err| {
        format!(
            "Destination path preflight refused {}: {err}",
            destination.display()
        )
    })?;
    Ok(destination)
}

pub fn run_uninstall(
    options: &UninstallOptions,
    progress: &mut dyn FnMut(UninstallProgress),
    log: &mut LogSink,
) -> Result<UninstallSummary, String> {
    log.line(&format!(
        "--- AOOSTAR LCD uninstall started (destination={})",
        options.destination.display()
    ));
    let result = uninstall_inner(options, progress, log);
    match &result {
        Ok(summary) => {
            log.line(&format!(
                "Uninstall completed: removed_files={}, removed_dirs={}, root_removed={}, leftovers={}, deferred_cleanup={}",
                summary.removed_files,
                summary.removed_dirs,
                summary.root_removed,
                summary.leftovers,
                summary.deferred_cleanup
            ));
            Ok(summary.clone())
        }
        Err(err) => {
            log.error("uninstall failed", err);
            Err(format!(
                "{err}\n\nUninstall details were written to: {}",
                log.path_display()
            ))
        }
    }
}

fn report_step(
    progress: &mut dyn FnMut(UninstallProgress),
    log: &mut LogSink,
    step: &str,
    percent: u8,
) {
    log.line(step);
    progress(UninstallProgress {
        step: step.to_string(),
        percent,
    });
}

fn uninstall_inner(
    options: &UninstallOptions,
    progress: &mut dyn FnMut(UninstallProgress),
    log: &mut LogSink,
) -> Result<UninstallSummary, String> {
    let mut warnings: Vec<String> = Vec::new();
    report_step(
        progress,
        log,
        "Checking administrator privileges and install folder...",
        5,
    );
    win::require_elevated()?;
    let destination = preflight_uninstall_destination(&options.destination.display().to_string())?;
    guard::check_destination_path(&destination).map_err(|err| {
        format!(
            "Destination path preflight refused {}: {err}",
            destination.display()
        )
    })?;
    let state = manifest::recognize_destination(&destination, "uninstall from")?;
    log.line(&format!(
        "Destination {} recognized as {}",
        destination.display(),
        state.label()
    ));
    if matches!(
        state,
        DestinationState::Manifest(_) | DestinationState::Legacy
    ) {
        fsutil::inspect_tree(&destination)?;
    }
    win::ensure_launcher_not_running()?;

    report_step(
        progress,
        log,
        "Stopping and removing the helper service...",
        18,
    );
    let service_detail = win::uninstall_helper_service(&destination)?;
    log.line(&format!("Helper service removal: {service_detail}"));

    report_step(progress, log, "Removing application files...", 35);
    let mut removed_files = 0usize;
    let mut removed_dirs = 0usize;
    let self_exe = std::env::current_exe().ok();
    match &state {
        DestinationState::Manifest(entries) => {
            let report =
                fsutil::remove_manifest_entries(&destination, entries, self_exe.as_deref());
            removed_files += report.removed_files;
            removed_dirs += report.removed_dirs;
            warnings.extend(report.warnings);
        }
        DestinationState::Legacy => {
            let report = fsutil::remove_legacy_known_files(&destination);
            removed_files += report.removed_files;
            removed_dirs += report.removed_dirs;
            warnings.extend(report.warnings);
        }
        DestinationState::New | DestinationState::Empty => {}
    }
    log.line(&format!(
        "Removed {} files and {} directories from {}",
        removed_files,
        removed_dirs,
        destination.display()
    ));

    report_step(
        progress,
        log,
        "Removing shortcuts and Apps & Features entry...",
        55,
    );
    match win::start_menu_shortcut_path() {
        Ok(path) => match shortcuts::remove_shortcut(&path) {
            Ok(true) => log.line(&format!("Removed Start Menu shortcut {}", path.display())),
            Ok(false) => {}
            Err(err) => {
                let msg = format!("Could not remove Start Menu shortcut: {err}");
                log.line(&format!("WARNING: {msg}"));
                warnings.push(msg);
            }
        },
        Err(err) => {
            let msg = format!("Could not resolve Start Menu folder: {err}");
            log.line(&format!("WARNING: {msg}"));
            warnings.push(msg);
        }
    }
    match win::public_desktop_shortcut_path() {
        Ok(path) => match shortcuts::remove_shortcut(&path) {
            Ok(true) => log.line(&format!("Removed desktop shortcut {}", path.display())),
            Ok(false) => {}
            Err(err) => {
                let msg = format!("Could not remove desktop shortcut: {err}");
                log.line(&format!("WARNING: {msg}"));
                warnings.push(msg);
            }
        },
        Err(err) => {
            let msg = format!("Could not resolve Public Desktop folder: {err}");
            log.line(&format!("WARNING: {msg}"));
            warnings.push(msg);
        }
    }
    if let Err(err) = win::remove_uninstall_registry() {
        let msg = format!("Could not remove Apps & Features registry entry: {err}");
        log.line(&format!("WARNING: {msg}"));
        warnings.push(msg);
    } else {
        log.line("Removed Apps & Features registry entry");
    }

    report_step(progress, log, "Cleaning up install folder...", 75);
    let mut root_removed = false;
    let mut deferred_cleanup = false;
    let program_files_like = path_inside_or_equal(
        &destination.display().to_string(),
        &win::known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_ProgramFiles)
            .map(|path| path.display().to_string())
            .unwrap_or_default(),
    );
    let _ = program_files_like;
    // Determine remaining entries (excluding the running uninstaller).
    let mut leftovers = 0usize;
    let mut self_still_present = false;
    let self_path = self_exe
        .as_deref()
        .filter(|exe| {
            exe.parent()
                .map(|parent| {
                    path_inside_or_equal(
                        &exe.display().to_string(),
                        &destination.display().to_string(),
                    ) && parent.exists()
                })
                .unwrap_or(false)
        })
        .map(Path::to_path_buf);
    if destination.is_dir() {
        match fsutil::inspect_tree(&destination) {
            Ok(items) => {
                for item in items.iter().skip(1) {
                    if item.path == destination.join("uninstall.exe") {
                        if self_path.is_some() && item.path.exists() {
                            self_still_present = true;
                        }
                        continue;
                    }
                    if let Some(exe) = self_path.as_deref()
                        && paths_equal(&item.path, exe)
                    {
                        self_still_present = true;
                        continue;
                    }
                    leftovers += 1;
                }
            }
            Err(err) => {
                warnings.push(format!(
                    "Could not inspect remaining files in {}: {err}",
                    destination.display()
                ));
            }
        }
        if let Some(exe) = self_path.as_deref()
            && exe.exists()
            && fs::symlink_metadata(exe).is_ok()
        {
            match win::schedule_delete_on_reboot(exe) {
                Ok(()) => {
                    deferred_cleanup = true;
                    log.line(&format!(
                        "Running uninstaller {} will be removed on next restart",
                        exe.display()
                    ));
                }
                Err(err) => {
                    let msg = format!(
                        "Could not schedule deletion of running uninstaller {}: {err}",
                        exe.display()
                    );
                    log.line(&format!("WARNING: {msg}"));
                    warnings.push(msg);
                }
            }
        }
        if leftovers == 0 && !self_still_present {
            match fsutil::remove_dir_if_empty(&destination) {
                Ok(true) => root_removed = true,
                Ok(false) => {}
                Err(err) => warnings.push(err),
            }
        } else if leftovers == 0 && self_still_present && deferred_cleanup {
            // Schedule the now-empty folder for deletion after the running
            // uninstaller is removed at reboot.
            if let Err(err) = win::schedule_delete_on_reboot(&destination) {
                log.line(&format!(
                    "Note: could not schedule folder cleanup for {}: {err}",
                    destination.display()
                ));
            }
        } else if leftovers > 0 {
            let msg = format!(
                "Uninstall left {} unrecognized entries in {} (only manifest/known legacy files were removed).",
                leftovers,
                destination.display()
            );
            log.line(&format!("WARNING: {msg}"));
            warnings.push(msg);
        }
    } else {
        root_removed = true;
    }

    report_step(progress, log, "Finishing...", 97);
    progress(UninstallProgress {
        step: "Uninstall complete.".to_string(),
        percent: 100,
    });
    Ok(UninstallSummary {
        destination,
        removed_files,
        removed_dirs,
        root_removed,
        leftovers,
        deferred_cleanup,
        warnings,
        log_path: log.path_display(),
    })
}

fn paths_equal(left: &Path, right: &Path) -> bool {
    let left_text = left.to_string_lossy().replace('/', "\\");
    let right_text = right.to_string_lossy().replace('/', "\\");
    left_text.eq_ignore_ascii_case(&right_text)
}
