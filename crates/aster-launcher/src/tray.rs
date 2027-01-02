// SPDX-License-Identifier: MIT OR Apache-2.0

//! Tauri tray icon: a single "Quit" menu item; left-click shows/focuses the
//! hidden control window. Uses the `linux-ksni` backend on Linux (validated
//! in the P0 spike), where left click emits `TrayIconEvent::Click` with the
//! left button and right click opens the D-Bus menu.

use crate::state::LauncherState;
use aster_launcher_core::logging;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

/// Builds the tray icon with a menu containing only "Quit".
pub fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&quit_item])?;
    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
    let _tray = TrayIconBuilder::with_id("main-tray")
        .icon(icon)
        .tooltip("AOOSTAR LCD")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            if event.id().as_ref() == "quit" {
                if let Some(state) = app.try_state::<LauncherState>() {
                    logging::append_line(&state.log_path, "tray: Quit menu clicked");
                }
                crate::shutdown::start_shutdown(app);
            }
        })
        .on_tray_icon_event(|tray, event| {
            let app = tray.app_handle();
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    ..
                }
            ) {
                if let Some(state) = app.try_state::<LauncherState>() {
                    logging::append_line(&state.log_path, "tray: left click -> show/focus window");
                }
                show_main_window(app);
            }
        })
        .build(app)?;
    Ok(())
}

/// Shows, unminimizes and focuses the main window (shared by tray left
/// click, single-instance activation and tray-failure fallback).
pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
