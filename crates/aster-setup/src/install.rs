// SPDX-License-Identifier: MIT OR Apache-2.0

//! Windows install/update engine for `aster-setup.exe`.

use crate::fsutil;
use crate::logging::LogSink;
use crate::manifest::{self, DestinationState};
use crate::paths::{resolve_relative, validate_relative_entry};
use crate::payload::PayloadSource;
use crate::preflight::{PreflightContext, PreflightRequest, evaluate_destination};
use crate::shortcuts;
use crate::win;

use aster_helper::guard;
use std::fs;
use std::path::{Path, PathBuf};

pub const APP_VERSION: &str = crate::product::APP_VERSION;
pub const PRODUCT_TITLE: &str = crate::product::PRODUCT_NAME;
pub const WINDOW_TITLE: &str = "AOOSTAR LCD Setup";

#[derive(Debug, Clone)]
pub struct InstallOptions {
    pub destination: PathBuf,
    pub install_helper: bool,
    pub desktop_shortcut: bool,
    pub launch: bool,
    pub installer_exe_dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct InstallProgress {
    pub step: String,
    pub percent: u8,
}

#[derive(Debug, Clone)]
pub struct InstallSummary {
    pub destination: PathBuf,
    pub helper_installed: bool,
    pub service_note: String,
    pub desktop_shortcut: bool,
    pub launched: bool,
    pub unknown_files_left: usize,
    pub warnings: Vec<String>,
    pub log_path: String,
}

pub fn default_installer_exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn default_install_options() -> Option<InstallOptions> {
    let dest = win::default_install_dir().ok()?;
    Some(InstallOptions {
        destination: dest,
        install_helper: true,
        desktop_shortcut: false,
        launch: true,
        installer_exe_dir: default_installer_exe_dir(),
    })
}

fn env_path(name: &str) -> Option<String> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(|value| PathBuf::from(value).display().to_string())
}

fn preflight_context(source_dir: &Path) -> PreflightContext {
    let mut user_writable_roots = Vec::new();
    for var in [
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
        "PUBLIC",
    ] {
        if let Some(value) = env_path(var) {
            user_writable_roots.push(value);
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
        source_dir: Some(source_dir.display().to_string()),
    }
}

/// Full-path normalization + pure rules + helper guard ancestor/destination
/// check. Does not modify anything.
pub fn preflight_install_destination(
    raw_destination: &str,
    installer_exe_dir: &Path,
) -> Result<PathBuf, String> {
    if raw_destination.trim().is_empty() {
        return Err("Install folder must not be empty.".to_string());
    }
    let full = win::full_path(raw_destination)?;
    let context = preflight_context(installer_exe_dir);
    let decision = evaluate_destination(
        &PreflightRequest {
            destination: full,
            for_uninstall: false,
        },
        &context,
    )?;
    let destination = PathBuf::from(&decision.destination);
    guard::check_destination_path(&destination).map_err(|err| {
        format!(
            "Destination path preflight refused {}: {err}. Choose an administrator-only folder such as C:\\Program Files\\AOOSTAR LCD.",
            destination.display()
        )
    })?;
    Ok(destination)
}

fn migrate_legacy_state(destination: &Path, log: &mut LogSink) -> Result<(), String> {
    let Some(local_app_data) = std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
    else {
        return Ok(());
    };
    let user_state_root = local_app_data.join("aoostar-rs");
    if !destination.is_dir() {
        return Ok(());
    }
    let legacy_toml = destination.join("launcher.toml");
    if legacy_toml.is_file() {
        fsutil::assert_no_reparse_components(&legacy_toml)?;
        fs::create_dir_all(&user_state_root)
            .map_err(|err| format!("cannot create {}: {err}", user_state_root.display()))?;
        let user_toml = user_state_root.join("launcher.toml");
        if user_toml.is_file() {
            log.line(&format!(
                "Keeping existing user launcher.toml at {} (old install copy not migrated)",
                user_toml.display()
            ));
        } else {
            if fsutil::path_is_reparse(&user_toml) {
                return Err(format!(
                    "refusing to write user config through reparse point {}",
                    user_toml.display()
                ));
            }
            fs::copy(&legacy_toml, &user_toml).map_err(|err| {
                format!(
                    "cannot migrate {} to {}: {err}",
                    legacy_toml.display(),
                    user_toml.display()
                )
            })?;
            log.line(&format!(
                "Migrated old launcher.toml to {}",
                user_toml.display()
            ));
        }
    }
    let legacy_logs = destination.join("logs");
    if legacy_logs.is_dir() {
        fsutil::assert_no_reparse_components(&legacy_logs)?;
        let user_logs = user_state_root.join("logs");
        fs::create_dir_all(&user_logs)
            .map_err(|err| format!("cannot create {}: {err}", user_logs.display()))?;
        let items = fsutil::inspect_tree(&legacy_logs)?;
        let mut copied = 0usize;
        for item in items.iter().skip(1) {
            if item.is_dir {
                continue;
            }
            let target = resolve_relative(&user_logs, &item.rel)?;
            if target.is_file() {
                continue;
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
            }
            if fsutil::path_is_reparse(&target) {
                return Err(format!(
                    "refusing to write user log through reparse point {}",
                    target.display()
                ));
            }
            fs::copy(&item.path, &target)
                .map_err(|err| format!("cannot migrate old log {}: {err}", item.path.display()))?;
            copied += 1;
        }
        log.line(&format!(
            "Migrated old logs to {} ({copied} files)",
            user_logs.display()
        ));
    }
    Ok(())
}

pub fn run_install(
    options: &InstallOptions,
    progress: &mut dyn FnMut(InstallProgress),
    log: &mut LogSink,
) -> Result<InstallSummary, String> {
    let dest_display = options.destination.display().to_string();
    log.line(&format!(
        "--- AOOSTAR LCD setup {APP_VERSION} started (destination={dest_display}, helper={}, desktop={}, launch={})",
        options.install_helper, options.desktop_shortcut, options.launch
    ));
    let result = install_inner(options, progress, log);
    match &result {
        Ok(summary) => {
            log.line(&format!(
                "Setup completed successfully: destination={}, helper_installed={}, launched={}, warnings={}",
                summary.destination.display(),
                summary.helper_installed,
                summary.launched,
                summary.warnings.len()
            ));
            Ok(summary.clone())
        }
        Err(err) => {
            log.error("setup failed", err);
            Err(format!(
                "{err}\n\nSetup details were written to: {}",
                log.path_display()
            ))
        }
    }
}

fn report_step(
    progress: &mut dyn FnMut(InstallProgress),
    log: &mut LogSink,
    step: &str,
    percent: u8,
) {
    log.line(step);
    progress(InstallProgress {
        step: step.to_string(),
        percent,
    });
}

fn install_inner(
    options: &InstallOptions,
    progress: &mut dyn FnMut(InstallProgress),
    log: &mut LogSink,
) -> Result<InstallSummary, String> {
    let mut warnings: Vec<String> = Vec::new();

    report_step(
        progress,
        log,
        "Checking administrator privileges and destination...",
        5,
    );
    win::require_elevated()?;
    if options.installer_exe_dir.as_os_str().is_empty() {
        return Err("installer source folder is unknown".to_string());
    }
    let destination = preflight_install_destination(
        &options.destination.display().to_string(),
        &options.installer_exe_dir,
    )?;
    guard::check_destination_path(&destination).map_err(|err| {
        format!(
            "Destination path preflight refused {}: {err}",
            destination.display()
        )
    })?;
    let state = manifest::recognize_destination(&destination, "modify")?;
    log.line(&format!(
        "Destination {} recognized as {}",
        destination.display(),
        state.label()
    ));
    if !matches!(state, DestinationState::New) {
        fsutil::inspect_tree(&destination)?;
    }
    // Validate the payload (embedded or adjacent fallback) before stopping
    // services, migrating or deleting anything.
    let payload = PayloadSource::load(&options.installer_exe_dir)?;
    let payload_info = payload.validate()?;
    log.line(&format!(
        "Payload validated: {} files, {} bytes uncompressed",
        payload_info.file_count(),
        payload_info.total_uncompressed
    ));

    win::ensure_launcher_not_running()?;
    win::stop_helper_service_if_present(win::HELPER_SERVICE_NAME)?;

    report_step(progress, log, "Migrating old settings and logs...", 12);
    migrate_legacy_state(&destination, log)?;

    report_step(progress, log, "Removing previous application files...", 20);
    match &state {
        DestinationState::Manifest(entries) => {
            let report = fsutil::remove_manifest_entries(&destination, entries, None);
            log.line(&format!(
                "Removed previous install entries: {} files, {} directories",
                report.removed_files, report.removed_dirs
            ));
            warnings.extend(report.warnings);
        }
        DestinationState::Legacy => {
            let report = fsutil::remove_legacy_known_files(&destination);
            log.line(&format!(
                "Removed legacy install files: {} files, {} directories",
                report.removed_files, report.removed_dirs
            ));
            warnings.extend(report.warnings);
        }
        DestinationState::New | DestinationState::Empty => {}
    }
    if destination.is_dir() {
        fsutil::remove_dir_if_empty(&destination)?;
    }
    let mut unknown_files_left = 0usize;
    if destination.is_dir() {
        if let Ok(items) = fsutil::inspect_tree(&destination) {
            unknown_files_left = items.len().saturating_sub(1);
        }
        if unknown_files_left > 0 {
            let msg = format!(
                "Unknown files remain in {} ({} entries); leaving them in place.",
                destination.display(),
                unknown_files_left
            );
            log.line(&format!("WARNING: {msg}"));
            warnings.push(msg);
        }
    }

    report_step(progress, log, "Extracting installed files...", 30);
    let staging = win::StagingDir::create()?;
    payload.extract_into(staging.path())?;
    let mut staged_entries = crate::payload::list_staged_entries(staging.path())?;
    let sensors_rel = "cfg/sensors".to_string();
    let staging_sensors = resolve_relative(staging.path(), &sensors_rel)?;
    if !staging_sensors.is_dir() {
        fs::create_dir(&staging_sensors).map_err(|err| {
            format!(
                "cannot create staging sensor folder {}: {err}",
                staging_sensors.display()
            )
        })?;
    }
    if !staged_entries.contains(&sensors_rel) {
        staged_entries.push(sensors_rel.clone());
        staged_entries.sort();
    }
    log.line(&format!(
        "Extracted {} entries into protected staging directory",
        staged_entries.len()
    ));

    report_step(progress, log, "Installing AOOSTAR LCD files...", 45);
    if destination.is_dir() {
        win::lock_existing_root(&destination)?;
    } else {
        guard::create_protected_directory(&destination).map_err(|err| {
            format!(
                "Cannot create destination {}: {err}. The parent folder must exist and be administrator-only (e.g. C:\\Program Files).",
                destination.display()
            )
        })?;
    }
    let mut copied_entries = fsutil::copy_tree_entries(staging.path(), &destination, &[])?;
    // Ensure cfg\sensors exists in the destination and is listed.
    let dest_sensors = resolve_relative(&destination, &sensors_rel)?;
    if !dest_sensors.is_dir() {
        fs::create_dir(&dest_sensors).map_err(|err| {
            format!(
                "cannot create sensor folder {}: {err}",
                dest_sensors.display()
            )
        })?;
    }
    if !copied_entries.contains(&sensors_rel) {
        copied_entries.push(sensors_rel.clone());
    }
    for entry in &copied_entries {
        validate_relative_entry(entry)?;
    }
    copied_entries.sort();
    copied_entries.dedup();
    log.line(&format!(
        "Copied {} entries to {}",
        copied_entries.len(),
        destination.display()
    ));

    report_step(progress, log, "Writing install manifest...", 58);
    let all_entries = manifest::write_manifest(&destination, &copied_entries)?;
    log.line(&format!(
        "Wrote {} with {} entries",
        manifest::MANIFEST_FILE_NAME,
        all_entries.len()
    ));

    report_step(progress, log, "Preparing protected ProgramData logs...", 66);
    guard::ensure_program_data_logs()?;
    log.line("ProgramData logs are verified/ready");

    report_step(
        progress,
        log,
        "Locking folder permissions and verifying ACLs...",
        74,
    );
    win::set_owners_and_verify_destination(&destination, &all_entries)?;
    log.line("Owner/DACL verification passed for destination root and every manifest entry");

    report_step(progress, log, "Configuring helper service...", 84);
    let (helper_installed, service_note) = if options.install_helper {
        win::install_helper_service(&destination)?;
        log.line(&format!(
            "Helper service '{}' is installed and running",
            win::HELPER_SERVICE_NAME
        ));
        (
            true,
            format!(
                "Helper service '{}' is installed and running (hardware sensors and sleep recovery).",
                win::HELPER_SERVICE_NAME
            ),
        )
    } else {
        let detail = win::uninstall_helper_service(&destination)?;
        log.line(&format!(
            "Helper service not installed (basic mode; {detail})"
        ));
        (
            false,
            "Basic mode: the helper service is not installed, so hardware sensors (HwBridge) and sleep/UART recovery are unavailable. You can install it later from the app's Logs > Diagnostics."
                .to_string(),
        )
    };

    report_step(
        progress,
        log,
        "Creating shortcuts and uninstall entry...",
        91,
    );
    let installed_exe = destination.join("aster-launcher.exe");
    let start_menu_lnk = win::start_menu_shortcut_path()?;
    shortcuts::create_shortcut(
        &start_menu_lnk,
        &installed_exe,
        &destination,
        "AOOSTAR LCD",
        Some(&installed_exe),
    )
    .map_err(|err| format!("cannot create Start Menu shortcut: {err}"))?;
    log.line(&format!(
        "Created Start Menu shortcut {}",
        start_menu_lnk.display()
    ));
    let desktop_lnk = win::public_desktop_shortcut_path()?;
    if options.desktop_shortcut {
        shortcuts::create_shortcut(
            &desktop_lnk,
            &installed_exe,
            &destination,
            "AOOSTAR LCD",
            Some(&installed_exe),
        )
        .map_err(|err| format!("cannot create desktop shortcut: {err}"))?;
        log.line(&format!(
            "Created desktop shortcut {}",
            desktop_lnk.display()
        ));
    } else {
        match shortcuts::remove_shortcut(&desktop_lnk) {
            Ok(true) => log.line(&format!(
                "Removed existing desktop shortcut {} (desktop shortcut unchecked)",
                desktop_lnk.display()
            )),
            Ok(false) => {}
            Err(err) => {
                let msg = format!("Could not remove old desktop shortcut: {err}");
                log.line(&format!("WARNING: {msg}"));
                warnings.push(msg);
            }
        }
    }
    let estimated_kb = estimate_size_kb(&destination);
    win::write_uninstall_registry(&destination, APP_VERSION, estimated_kb)?;
    log.line(&format!(
        "Wrote Apps & Features uninstall entry for {PRODUCT_TITLE} {APP_VERSION}"
    ));

    report_step(progress, log, "Finishing...", 97);
    let mut launched = false;
    if options.launch {
        match win::launch_via_explorer(&installed_exe) {
            Ok(()) => {
                launched = true;
                log.line("Launched AOOSTAR LCD through explorer.exe (as the logged-in user)");
            }
            Err(err) => {
                let msg = format!("Could not launch AOOSTAR LCD automatically: {err}");
                log.line(&format!("WARNING: {msg}"));
                warnings.push(msg);
            }
        }
    }
    // Explicitly drop staging before reporting completion so cleanup errors
    // (best-effort) happen before the summary.
    drop(staging);
    progress(InstallProgress {
        step: "Installation complete.".to_string(),
        percent: 100,
    });
    Ok(InstallSummary {
        destination,
        helper_installed,
        service_note,
        desktop_shortcut: options.desktop_shortcut,
        launched,
        unknown_files_left,
        warnings,
        log_path: log.path_display(),
    })
}

fn estimate_size_kb(destination: &Path) -> u32 {
    let Ok(items) = fsutil::inspect_tree(destination) else {
        return 1;
    };
    let mut total: u64 = 0;
    for item in items.iter().filter(|item| !item.is_dir) {
        if let Ok(meta) = fs::metadata(&item.path) {
            total = total.saturating_add(meta.len());
        }
    }
    crate::product::estimated_size_kb(total)
}
