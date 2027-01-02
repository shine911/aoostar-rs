// SPDX-License-Identifier: MIT OR Apache-2.0

#![forbid(non_ascii_idents)]
#![deny(unsafe_code)]
#![cfg_attr(windows, windows_subsystem = "windows")]

mod commands;
mod helper_sync;
mod setup;
mod shutdown;
mod state;
mod tray;
mod ui_state;
#[cfg(windows)]
mod webview2;

use aster_launcher_core::display;
use aster_launcher_core::logging;
use aster_launcher_core::process;
#[cfg(windows)]
use aster_launcher_core::{job, power};
use state::{LauncherState, PlatformLayout};
#[cfg(target_os = "linux")]
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{Manager, WindowEvent};

fn main() {
    #[cfg(windows)]
    if !webview2::ensure_available() {
        std::process::exit(1);
    }

    // Single-instance plugin: registered first so a second launch forwards
    // its args to the running app (which shows/focuses the window) and
    // exits before starting a second supervisor. On Linux it owns a D-Bus
    // name derived from the bundle identifier; on Windows a named mutex +
    // hidden window. This replaces the old fs2 / share-mode locks.
    let single_instance = tauri_plugin_single_instance::init(|app, args, cwd| {
        if let Some(state) = app.try_state::<LauncherState>() {
            logging::append_line(
                &state.log_path,
                &format!(
                    "single-instance: secondary launch args={args:?} cwd={cwd}; focusing existing window"
                ),
            );
        }
        tray::show_main_window(app);
    });

    let builder = tauri::Builder::default()
        .plugin(single_instance)
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::set_theme,
            commands::set_refresh_time,
            commands::set_display_mode,
            commands::tail_log,
            commands::open_logs_dir,
            commands::open_link,
            commands::get_setup_status,
            commands::install_helper_service,
            commands::get_ui_state,
            commands::complete_onboarding,
            commands::quit_app,
        ])
        .setup(|app| {
            if let Err(err) = setup_supervisor(app) {
                // Never leave an invisible elevated process behind: surface
                // setup errors to the log and exit.
                eprintln!("aster-launcher setup failed: {err}");
                return Err(err);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                if let Some(state) = app.try_state::<LauncherState>() {
                    if state.tray_available.load(Ordering::SeqCst) {
                        api.prevent_close();
                        let _ = window.hide();
                        logging::append_line(
                            &state.log_path,
                            "window: close requested -> hidden to tray (process stays alive)",
                        );
                    } else {
                        // Without a tray, hiding would strand the process with
                        // no visible surface; shut down through the shared
                        // path instead.
                        api.prevent_close();
                        logging::append_line(
                            &state.log_path,
                            "window: close requested without tray -> shutting down",
                        );
                        shutdown::start_shutdown(app);
                    }
                } else {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        });

    let app = builder
        .build(tauri::generate_context!())
        .expect("failed to build aster-launcher");
    app.run(|app_handle, event| match event {
        tauri::RunEvent::ExitRequested { api, code, .. } => {
            let shutting_down = app_handle
                .try_state::<LauncherState>()
                .map(|state| state.shutting_down.load(Ordering::SeqCst))
                .unwrap_or(true);
            if code.is_none() && !shutting_down {
                // An exit requested from outside the shared shutdown path
                // (e.g. OS close request) still runs the full cleanup.
                api.prevent_exit();
                shutdown::start_shutdown(app_handle);
            }
        }
        tauri::RunEvent::Exit => {
            if let Some(state) = app_handle.try_state::<LauncherState>() {
                logging::append_line(&state.log_path, "app: exit event");
            }
        }
        _ => {}
    });
}

fn setup_supervisor(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let layout = PlatformLayout::prepare();
    let config_path = layout.config_path();
    let log_path = layout.log_path();
    let logs_dir = layout.logs_dir();
    let _ = std::fs::create_dir_all(&logs_dir);

    // Rotate once per launch before any supervisor activity (same as before;
    // the single-instance plugin has already claimed the instance lock).
    logging::rotate_if_larger(&log_path, logging::MAX_LOG_BYTES);
    layout.provision_config(&log_path);
    let onboarding_completed =
        crate::ui_state::load_ui_state(&layout.ui_state_file(), &log_path).onboarding_completed;
    let cfg = layout.load_config(&config_path, &log_path);

    let specs: Arc<Mutex<Vec<process::ChildSpec>>> = Arc::new(Mutex::new(layout.build_specs(&cfg)));
    let current_refresh = Arc::new(AtomicU16::new(cfg.sysinfo_refresh_effective()));
    let current_theme = Arc::new(AtomicU16::new(cfg.theme.unwrap_or(0)));
    #[cfg(windows)]
    let initial_hwbridge_refresh = cfg.hwbridge_refresh_effective();
    #[cfg(windows)]
    let helper_hwbridge_refresh = Arc::new(AtomicU16::new(initial_hwbridge_refresh));

    let display = display::DisplayControl::new(
        cfg.display_mode_effective(),
        layout.display_state_file(),
        log_path.clone(),
    );

    // Kill-on-close job for the sensor children on Windows (no-op elsewhere
    // in the binary; Linux uses PR_SET_PDEATHSIG from core's spawn path).
    #[cfg(windows)]
    job::init(&log_path);

    let quit = Arc::new(AtomicBool::new(false));
    #[cfg(windows)]
    let helper_quit = quit.clone();
    let suspended = Arc::new(AtomicBool::new(false));
    let shutting_down = Arc::new(AtomicBool::new(false));

    let child_count = specs.lock().map(|specs| specs.len()).unwrap_or(0);
    let mut handles = Vec::with_capacity(child_count);
    let mut watchers = Vec::with_capacity(child_count);
    for index in 0..child_count {
        let (handle, watcher) = process::spawn_and_watch(
            index,
            specs.clone(),
            quit.clone(),
            suspended.clone(),
            shutting_down.clone(),
        );
        handles.push(handle);
        watchers.push(watcher);
    }

    // Power monitor on Windows: blanks the LCD and kills children on sleep,
    // asks the helper service to re-enumerate the UART and respawns after
    // wake. Daemon thread.
    #[cfg(windows)]
    let _power_thread = {
        let restart_log = log_path.clone();
        let restart_uart: power::UartRestartFn =
            Arc::new(move || crate::helper_sync::request_restart_uart(&restart_log));
        power::start(
            suspended.clone(),
            Arc::new(handles.clone()),
            display.clone(),
            cfg.restart_uart_on_resume,
            layout.stuck_file(),
            quit.clone(),
            log_path.clone(),
            restart_uart,
        )
    };

    logging::append_line(
        &log_path,
        &format!(
            "launcher: supervisor started on {} (children={child_count})",
            std::env::consts::OS
        ),
    );

    app.manage(LauncherState {
        layout,
        config_path,
        log_path: log_path.clone(),
        logs_dir,
        specs,
        handles,
        watchers: Mutex::new(Some(watchers)),
        display,
        quit,
        shutting_down,
        current_refresh,
        current_theme,
        #[cfg(windows)]
        hwbridge_refresh: helper_hwbridge_refresh.clone(),
        tray_available: AtomicBool::new(false),
    });

    #[cfg(windows)]
    crate::helper_sync::startup_ensure(helper_hwbridge_refresh, helper_quit, &log_path);

    #[cfg(target_os = "linux")]
    start_signal_handler(app.handle().clone(), log_path.clone());

    let tray_ok = match tray::build_tray(app) {
        Ok(()) => {
            app.state::<LauncherState>()
                .tray_available
                .store(true, Ordering::SeqCst);
            logging::append_line(
                &log_path,
                "tray: icon created (Quit menu only; left click shows window)",
            );
            true
        }
        Err(err) => {
            logging::append_line(
                &log_path,
                &format!("tray: failed to create tray icon: {err}; showing window as fallback"),
            );
            tray::show_main_window(app.handle());
            false
        }
    };

    if tray_ok {
        if onboarding_completed {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.hide();
                logging::append_line(&log_path, "window: created hidden");
            }
        } else {
            tray::show_main_window(app.handle());
            logging::append_line(
                &log_path,
                "window: shown and focused for first-run onboarding",
            );
        }
    } else if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
        logging::append_line(&log_path, "window: shown as tray-less fallback");
    }

    // Background heartbeat + state broadcast: replaces the old blocking tray
    // poll loop. Refreshes cfg/display.state (asterctl's launcher-death
    // watchdog) and emits the StateDto every ~2s without blocking Tauri's
    // event loop.
    let event_handle = app.handle().clone();
    let event_log_path = log_path.clone();
    match std::thread::Builder::new()
        .name("state-events".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(2));
                let Some(state) = event_handle.try_state::<LauncherState>() else {
                    break;
                };
                if state.quit.load(Ordering::SeqCst) {
                    break;
                }
                state.display.heartbeat();
                state::emit_state(&event_handle, state.inner());
            }
        }) {
        Ok(_) => {}
        Err(err) => logging::append_line(
            &event_log_path,
            &format!("state-events: failed to start background thread: {err}"),
        ),
    }

    Ok(())
}

#[cfg(target_os = "linux")]
fn start_signal_handler(app: tauri::AppHandle, log_path: PathBuf) {
    let spawn_log_path = log_path.clone();
    let spawn = std::thread::Builder::new()
        .name("signal-handler".into())
        .spawn(move || {
            match signal_hook::iterator::Signals::new([
                signal_hook::consts::SIGINT,
                signal_hook::consts::SIGTERM,
            ]) {
                Ok(mut signals) => {
                    for signal in signals.forever() {
                        logging::append_line(
                            &log_path,
                            &format!("signal: received signal {signal}; shutting down"),
                        );
                        shutdown::start_shutdown(&app);
                    }
                }
                Err(err) => logging::append_line(
                    &log_path,
                    &format!("signal: failed to install SIGINT/SIGTERM handler: {err}"),
                ),
            }
        });
    if let Err(err) = spawn {
        logging::append_line(
            &spawn_log_path,
            &format!("signal: failed to start signal handler thread: {err}"),
        );
    }
}
