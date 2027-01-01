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
pub fn quit_app(app: AppHandle, state: State<'_, LauncherState>) {
    log_ipc(state.inner(), "quit_app requested");
    crate::shutdown::start_shutdown(&app);
}

/// Program used to open a directory in the desktop file manager.
fn directory_opener_program() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "explorer"
    }
    #[cfg(target_os = "macos")]
    {
        "open"
    }
    #[cfg(target_os = "linux")]
    {
        "xdg-open"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        ""
    }
}

/// Opens `path` in the OS file manager, creating it first if needed.
pub fn open_directory(path: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(path)
        .map_err(|err| format!("failed to create {}: {err}", path.display()))?;
    let program = directory_opener_program();
    if program.is_empty() {
        return Err("opening directories is not supported on this platform".to_string());
    }
    std::process::Command::new(program)
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("failed to launch {program} for {}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_opener_program_is_known() {
        let program = directory_opener_program();
        if cfg!(target_os = "linux") {
            assert_eq!(program, "xdg-open");
        } else if cfg!(windows) {
            assert_eq!(program, "explorer");
        } else if cfg!(target_os = "macos") {
            assert_eq!(program, "open");
        }
    }
}
