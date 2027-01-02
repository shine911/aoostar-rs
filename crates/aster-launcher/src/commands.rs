// SPDX-License-Identifier: MIT OR Apache-2.0

//! Tauri IPC commands exposed to the launcher webview.
//!
//! Commands return [`crate::state::StateDto`] (snake_case JSON, documented
//! in [`crate::state`]) after successful mutations and also emit the
//! `state-changed` event so open UIs update immediately. All validation and
//! core action failures are returned as `Err(String)` and logged to
//! `launcher.log`; none of the commands panic.

use crate::state::{
    LauncherState, STATE_EVENT, StateDto, build_state_dto, parse_display_mode, tail_log_file,
    validate_refresh, validate_theme,
};
use aster_launcher_core::actions;
use aster_launcher_core::logging;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, State};

fn log_ipc(state: &LauncherState, message: &str) {
    logging::append_line(&state.log_path, &format!("ipc: {message}"));
}

#[tauri::command]
pub fn get_state(state: State<'_, LauncherState>) -> StateDto {
    build_state_dto(state.inner())
}

#[tauri::command]
pub fn set_theme(
    app: AppHandle,
    state: State<'_, LauncherState>,
    theme: u16,
) -> Result<StateDto, String> {
    if let Err(err) = validate_theme(theme) {
        log_ipc(state.inner(), &err);
        return Err(err);
    }
    let layout = state.layout.clone();
    let ok = actions::apply_theme(
        theme,
        &state.config_path,
        &state.log_path,
        state.specs.as_ref(),
        &state.handles,
        state.current_theme.as_ref(),
        |cfg| layout.build_specs(cfg),
    );
    if !ok {
        let message = format!(
            "failed to apply theme {theme}; see {}",
            state.log_path.display()
        );
        log_ipc(state.inner(), &message);
        return Err(message);
    }
    log_ipc(state.inner(), &format!("theme set to {theme}"));
    let dto = build_state_dto(state.inner());
    let _ = app.emit(STATE_EVENT, &dto);
    Ok(dto)
}

#[tauri::command]
pub fn set_refresh_time(
    app: AppHandle,
    state: State<'_, LauncherState>,
    secs: u16,
) -> Result<StateDto, String> {
    if let Err(err) = validate_refresh(secs) {
        log_ipc(state.inner(), &err);
        return Err(err);
    }
    let layout = state.layout.clone();
    let ok = actions::apply_refresh(
        secs,
        &state.config_path,
        &state.log_path,
        state.specs.as_ref(),
        &state.handles,
        state.current_refresh.as_ref(),
        |cfg| layout.build_specs(cfg),
    );
    if !ok {
        let message = format!(
            "failed to apply refresh_time {secs}; see {}",
            state.log_path.display()
        );
        log_ipc(state.inner(), &message);
        return Err(message);
    }
    log_ipc(state.inner(), &format!("refresh_time set to {secs}s"));
    #[cfg(windows)]
    {
        state
            .hwbridge_refresh
            .store(secs, std::sync::atomic::Ordering::SeqCst);
        crate::helper_sync::ensure_sensors_on_refresh(secs, &state.log_path);
    }
    let dto = build_state_dto(state.inner());
    let _ = app.emit(STATE_EVENT, &dto);
    Ok(dto)
}

#[tauri::command]
pub fn set_display_mode(
    app: AppHandle,
    state: State<'_, LauncherState>,
    mode: String,
) -> Result<StateDto, String> {
    let parsed = match parse_display_mode(&mode) {
        Ok(mode) => mode,
        Err(err) => {
            log_ipc(state.inner(), &err);
            return Err(err);
        }
    };
    let ok =
        actions::apply_display_mode(parsed, &state.config_path, &state.log_path, &state.display);
    if !ok {
        let message = format!(
            "failed to apply display mode {mode:?}; see {}",
            state.log_path.display()
        );
        log_ipc(state.inner(), &message);
        return Err(message);
    }
    log_ipc(state.inner(), &format!("display mode applied: {mode}"));
    let dto = build_state_dto(state.inner());
    let _ = app.emit(STATE_EVENT, &dto);
    Ok(dto)
}

#[tauri::command]
pub fn tail_log(state: State<'_, LauncherState>, lines: u32) -> Result<Vec<String>, String> {
    tail_log_file(&state.log_path, lines).map_err(|err| {
        log_ipc(state.inner(), &format!("tail_log failed: {err}"));
        err
    })
}

#[tauri::command]
pub fn open_logs_dir(state: State<'_, LauncherState>) -> Result<(), String> {
    open_directory(&state.logs_dir).inspect_err(|err| {
        log_ipc(state.inner(), &format!("open_logs_dir failed: {err}"));
    })
}

#[tauri::command]
pub fn get_ui_state(state: State<'_, LauncherState>) -> crate::ui_state::UiStateDto {
    crate::ui_state::load_for_state(state.inner())
}

#[tauri::command]
pub fn complete_onboarding(
    state: State<'_, LauncherState>,
) -> Result<crate::ui_state::UiStateDto, String> {
    crate::ui_state::complete_for_state(state.inner()).inspect_err(|err| {
        log_ipc(state.inner(), &format!("complete_onboarding failed: {err}"));
    })
}

#[tauri::command]
pub fn get_setup_status(state: State<'_, LauncherState>) -> crate::setup::SetupStatusDto {
    crate::setup::build_setup_status(state.layout.assets_dir())
}

#[tauri::command]
pub fn install_helper_service(
    state: State<'_, LauncherState>,
) -> Result<crate::setup::SetupStatusDto, String> {
    crate::setup::install_helper_service(state.layout.assets_dir()).inspect_err(|err| {
        log_ipc(
            state.inner(),
            &format!("install_helper_service failed: {err}"),
        );
    })
}

#[tauri::command]
pub fn open_link(state: State<'_, LauncherState>, link: String) -> Result<(), String> {
    open_approved_link(&link).inspect_err(|err| {
        log_ipc(state.inner(), &format!("open_link failed: {err}"));
    })
}

#[tauri::command]
pub fn quit_app(app: AppHandle, state: State<'_, LauncherState>) {
    log_ipc(state.inner(), "quit_app requested");
    crate::shutdown::start_shutdown(&app);
}

/// Fixed allowlist of external links the UI may open.
///
/// The webview only sends one of these stable IDs; it can never pass an
/// arbitrary URL or path to the OS opener. Keep this set limited to the
/// project repository, its license files, the upstream repository, the
/// contributors' GitHub profiles and the PawnIO download site.
pub const LINK_TARGETS: [(&str, &str); 10] = [
    ("repo", "https://github.com/shine911/aoostar-rs"),
    ("issues", "https://github.com/shine911/aoostar-rs/issues"),
    (
        "releases",
        "https://github.com/shine911/aoostar-rs/releases",
    ),
    (
        "license_mit",
        "https://github.com/shine911/aoostar-rs/blob/main/LICENSE-MIT",
    ),
    (
        "license_apache",
        "https://github.com/shine911/aoostar-rs/blob/main/LICENSE-APACHE",
    ),
    ("upstream", "https://github.com/zehnm/aoostar-rs"),
    ("profile_shine911", "https://github.com/shine911"),
    ("profile_zehnm", "https://github.com/zehnm"),
    ("profile_modhack", "https://github.com/modhack"),
    ("pawnio", "https://pawnio.eu/"),
];

/// Resolves an About-tab link ID to its hardcoded URL.
pub fn resolve_link_target(link: &str) -> Result<&'static str, String> {
    LINK_TARGETS
        .iter()
        .find(|(id, _)| *id == link)
        .map(|(_, url)| *url)
        .ok_or_else(|| format!("unknown link id {link:?}; only fixed About links can be opened"))
}

/// Program used to hand folders and approved links to the desktop shell.
///
/// Windows uses the absolute `%SystemRoot%\explorer.exe` path (never a bare
/// `explorer`): the elevated launcher asks the existing desktop shell to open
/// folders and URLs so they are handled de-elevated. Linux/macOS resolve an
/// absolute opener path (`/usr/bin/xdg-open`, `/usr/bin/open`, ...) with a
/// careful absolute-PATH fallback for non-standard prefixes such as NixOS.
#[cfg(target_os = "windows")]
fn directory_opener_program() -> Result<PathBuf, String> {
    let windows_dir = system_windows_directory()?;
    let explorer = windows_dir.join("explorer.exe");
    if !explorer.is_file() {
        return Err(format!("cannot find {}", explorer.display()));
    }
    Ok(explorer)
}

#[cfg(target_os = "macos")]
const OPENER_CANDIDATES: &[&str] = &["/usr/bin/open"];
#[cfg(target_os = "macos")]
const OPENER_FALLBACK_NAME: &str = "open";

#[cfg(target_os = "linux")]
const OPENER_CANDIDATES: &[&str] = &[
    "/usr/bin/xdg-open",
    "/usr/local/bin/xdg-open",
    "/bin/xdg-open",
];
#[cfg(target_os = "linux")]
const OPENER_FALLBACK_NAME: &str = "xdg-open";

#[cfg(not(target_os = "windows"))]
fn directory_opener_program() -> Result<PathBuf, String> {
    let path_env = std::env::var_os("PATH");
    resolve_program_from(
        OPENER_CANDIDATES,
        OPENER_FALLBACK_NAME,
        path_env.as_deref(),
    )
    .ok_or_else(|| {
        format!(
            "could not find {OPENER_FALLBACK_NAME} in {OPENER_CANDIDATES:?} or an absolute PATH directory"
        )
    })
}

/// Resolves an absolute opener: existing absolute candidates first, then
/// absolute entries of `PATH` (relative PATH entries are ignored).
#[cfg_attr(target_os = "windows", allow(dead_code))]
fn resolve_program_from(
    candidates: &[&str],
    fallback_name: &str,
    path_env: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    for candidate in candidates {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return Some(path);
        }
    }
    let path_env = path_env?;
    for dir in std::env::split_paths(path_env) {
        if !dir.is_absolute() {
            continue;
        }
        let candidate = dir.join(fallback_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn system_windows_directory() -> Result<PathBuf, String> {
    use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;

    let mut buffer = vec![0u16; 260];
    loop {
        // SAFETY: `buffer` is valid for writes of `buffer.len()` UTF-16 units.
        let len = unsafe { GetSystemWindowsDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) };
        if len == 0 {
            return Err("GetSystemWindowsDirectoryW failed".to_string());
        }
        let len = len as usize;
        if len < buffer.len() {
            let path = String::from_utf16_lossy(&buffer[..len]);
            if path.is_empty() {
                return Err("GetSystemWindowsDirectoryW returned an empty path".to_string());
            }
            return Ok(PathBuf::from(path));
        }
        buffer.resize(len + 1, 0);
    }
}

/// Opens `path` in the OS file manager, creating it first if needed.
pub fn open_directory(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path)
        .map_err(|err| format!("failed to create {}: {err}", path.display()))?;
    let program = directory_opener_program()?;
    std::process::Command::new(&program)
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|err| {
            format!(
                "failed to launch {} for {}: {err}",
                program.display(),
                path.display()
            )
        })
}

/// Opens an allowlisted About-tab link in the default browser.
pub fn open_approved_link(link: &str) -> Result<(), String> {
    let target = resolve_link_target(link)?;
    let program = directory_opener_program()?;
    std::process::Command::new(&program)
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|err| {
            format!(
                "failed to launch {} for link {link:?}: {err}",
                program.display()
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn link_targets_are_the_fixed_about_allowlist() {
        assert_eq!(
            LINK_TARGETS,
            [
                ("repo", "https://github.com/shine911/aoostar-rs"),
                ("issues", "https://github.com/shine911/aoostar-rs/issues"),
                (
                    "releases",
                    "https://github.com/shine911/aoostar-rs/releases"
                ),
                (
                    "license_mit",
                    "https://github.com/shine911/aoostar-rs/blob/main/LICENSE-MIT"
                ),
                (
                    "license_apache",
                    "https://github.com/shine911/aoostar-rs/blob/main/LICENSE-APACHE"
                ),
                ("upstream", "https://github.com/zehnm/aoostar-rs"),
                ("profile_shine911", "https://github.com/shine911"),
                ("profile_zehnm", "https://github.com/zehnm"),
                ("profile_modhack", "https://github.com/modhack"),
                ("pawnio", "https://pawnio.eu/"),
            ]
        );
        for (id, url) in LINK_TARGETS {
            if id == "pawnio" {
                assert_eq!(url, "https://pawnio.eu/");
            } else {
                assert!(url.starts_with("https://github.com/"));
            }
            assert!(!url.chars().any(|c| c.is_whitespace() || c.is_control()));
        }
    }

    #[test]
    fn resolve_link_target_accepts_allowlist_and_rejects_everything_else() {
        for (id, expected) in LINK_TARGETS {
            assert_eq!(resolve_link_target(id).unwrap(), expected);
        }
        for bad in [
            "",
            " ",
            "repo ",
            " repo",
            "REPO",
            "Repo",
            "profile",
            "profile_other",
            "license",
            "https://github.com/shine911/aoostar-rs",
            "javascript:alert(1)",
            "file:///C:/Windows/System32/cmd.exe",
            "../repo",
            "repo/../../etc",
            "open_url",
        ] {
            let err = resolve_link_target(bad).unwrap_err();
            assert!(
                err.contains("only fixed About links can be opened"),
                "unexpected error for {bad:?}: {err}"
            );
        }
    }

    #[test]
    fn open_approved_link_rejects_unknown_ids_before_launching() {
        for bad in [
            "",
            "https://github.com/shine911/aoostar-rs",
            "file:///C:/Windows/System32/cmd.exe",
            "profile_other",
        ] {
            let err = open_approved_link(bad).unwrap_err();
            assert!(
                err.contains("only fixed About links can be opened"),
                "unexpected error for {bad:?}: {err}"
            );
        }
    }

    #[test]
    fn resolver_prefers_existing_absolute_candidates() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("opener-one");
        let second = dir.path().join("opener-two");
        std::fs::write(&first, b"").unwrap();
        std::fs::write(&second, b"").unwrap();
        let first_s = first.to_str().unwrap();
        let second_s = second.to_str().unwrap();
        let resolved = resolve_program_from(
            &["/definitely/missing/opener", first_s, second_s],
            "fallback",
            None,
        );
        assert_eq!(resolved, Some(first));
    }

    #[test]
    fn resolver_falls_back_to_absolute_path_directories_only() {
        let dir = tempfile::tempdir().unwrap();
        let fallback = dir.path().join("fallback-opener");
        std::fs::write(&fallback, b"").unwrap();
        let path_env = std::env::join_paths([Path::new("relative-dir"), dir.path()]).unwrap();
        assert_eq!(
            resolve_program_from(&[], "fallback-opener", Some(path_env.as_os_str())),
            Some(fallback)
        );

        let relative_only = OsString::from("relative-dir");
        assert_eq!(
            resolve_program_from(&[], "fallback-opener", Some(relative_only.as_os_str())),
            None
        );
        assert_eq!(resolve_program_from(&[], "missing-opener", None), None);
    }

    #[test]
    fn directory_opener_program_is_absolute_and_never_a_bare_name() {
        match directory_opener_program() {
            Ok(program) => {
                assert!(program.is_absolute(), "{program:?} must be absolute");
                assert!(program.is_file(), "{program:?} must exist");
                if cfg!(target_os = "linux") {
                    assert_eq!(program.file_name().unwrap(), "xdg-open");
                } else if cfg!(target_os = "macos") {
                    assert_eq!(program.file_name().unwrap(), "open");
                } else if cfg!(target_os = "windows") {
                    assert_eq!(program.file_name().unwrap(), "explorer.exe");
                    assert!(program.parent().unwrap().is_absolute());
                }
                assert_ne!(program, PathBuf::from("explorer"));
                assert_ne!(program, PathBuf::from("xdg-open"));
                assert_ne!(program, PathBuf::from("open"));
            }
            Err(err) => {
                // Only acceptable on platforms without an installed opener;
                // never silently fall back to a bare program name.
                assert!(cfg!(not(target_os = "windows")), "unexpected error: {err}");
                assert!(err.contains("could not find"), "unexpected error: {err}");
            }
        }
    }
}
