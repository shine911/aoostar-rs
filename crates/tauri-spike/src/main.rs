// SPDX-License-Identifier: MIT OR Apache-2.0

//! P0 spike: validates Tauri v2 + tray (`linux-ksni` on Linux), window
//! hide-on-close lifecycle, single-instance focus, and a stub shutdown hook
//! that models hosting the existing launcher supervisor as managed state.
//!
//! Scope is deliberately isolated: nothing in `aster-launcher` is imported or
//! modified. Everything observed here is written to stderr and to the file
//! named by `ASTER_SPIKE_LOG` (default `/tmp/aster-tauri-spike.log`).

#![forbid(non_ascii_idents)]
#![allow(clippy::needless_return)]

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WindowEvent};

/// Mirrors the existing launcher's shared quit state. In the real integration
/// this struct would also own `specs: Arc<Mutex<Vec<ChildSpec>>>`,
/// `handles: Vec<ChildHandle>`, `display: Arc<DisplayControl>`, and the
/// watcher `JoinHandle`s (joined in the shutdown routine after `quit` is set).
struct LauncherState {
    quit: Arc<AtomicBool>,
    shutting_down: Arc<AtomicBool>,
    log_path: PathBuf,
    exit_grace: Duration,
}

impl LauncherState {
    fn log(&self, msg: &str) {
        log_line(&self.log_path, msg);
    }
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn log_line(path: &std::path::Path, msg: &str) {
    let line = format!("[{}] {msg}", now_ms());
    eprintln!("tauri-spike: {msg}");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

/// Shows, unminimizes and focuses the main window. Used both by the tray
/// left-click callback and by the single-instance callback.
fn show_main_window(app: &AppHandle, reason: &str) {
    if let Some(state) = app.try_state::<LauncherState>() {
        state.log(&format!("window: show/focus requested ({reason})"));
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    } else {
        if let Some(state) = app.try_state::<LauncherState>() {
            state.log("window: main window not found");
        }
    }
}

/// Stub of the real shutdown sequence. In `aster-launcher` this is the code
/// after `tray::run` returns: set `quit` + `shutting_down`, blank the LCD
/// (`display.force_off()`), sleep `QUIT_KILL_GRACE_SECS` so asterctl applies
/// the off state, `process::kill_all(&handles)`, join watcher threads, then
/// leave the process. Here it only flips the shared atomics and logs.
fn did_quit(app: &AppHandle, reason: &str) {
    if let Some(state) = app.try_state::<LauncherState>() {
        // Guard against double invocation (e.g. Quit clicked twice while the
        // grace sleep runs).
        if state.shutting_down.swap(true, Ordering::SeqCst) {
            state.log(&format!(
                "did_quit: already shutting down (ignoring {reason})"
            ));
            return;
        }
        state.quit.store(true, Ordering::SeqCst);
        state.log(&format!(
            "did_quit: start ({reason}); stub display.force_off + kill_all; grace={}ms",
            state.exit_grace.as_millis()
        ));
        std::thread::sleep(state.exit_grace);
        state.log("did_quit: complete; calling app.exit(0)");
    } else {
        log_line(
            &std::env::var_os("ASTER_SPIKE_LOG")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp/aster-tauri-spike.log")),
            &format!("did_quit: start ({reason}); no managed state found"),
        );
    }
    app.exit(0);
}

fn main() {
    let log_path = std::env::var_os("ASTER_SPIKE_LOG")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/aster-tauri-spike.log"));
    let grace_ms = std::env::var("ASTER_SPIKE_GRACE_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(300);

    let state = LauncherState {
        quit: Arc::new(AtomicBool::new(false)),
        shutting_down: Arc::new(AtomicBool::new(false)),
        log_path: log_path.clone(),
        exit_grace: Duration::from_millis(grace_ms),
    };

    // Single-instance plugin: must be registered before other plugins. On
    // Linux it claims a D-Bus name derived from the bundle identifier and
    // forwards secondary launches to this callback; on Windows it uses a
    // named window/mutex style mechanism. Callback runs on the first
    // instance's main thread, so show/focus is safe there.
    let single_instance = tauri_plugin_single_instance::init(|app, args, cwd| {
        if let Some(state) = app.try_state::<LauncherState>() {
            state.log(&format!(
                "single-instance: secondary launch args={args:?} cwd={cwd}; focusing existing window"
            ));
        }
        show_main_window(app, "single-instance");
    });

    let builder = tauri::Builder::default()
        .plugin(single_instance)
        .manage(state)
        .invoke_handler(tauri::generate_handler![])
        .setup(|app| {
            let state = app.state::<LauncherState>();
            state.log(&format!(
                "setup: pid={} session={:?} wayland={:?} display={:?}",
                std::process::id(),
                std::env::var("XDG_SESSION_TYPE").ok(),
                std::env::var("WAYLAND_DISPLAY").ok(),
                std::env::var("DISPLAY").ok(),
            ));

            // Tray menu: ONLY "Quit" per the approved design.
            let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&quit_item])?;

            let tray_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
            let _tray = TrayIconBuilder::with_id("main-tray")
                .icon(tray_icon)
                .tooltip("AOOSTAR LCD Launcher")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| {
                    if let Some(state) = app.try_state::<LauncherState>() {
                        state.log(&format!("tray: menu event id={}", event.id().as_ref()));
                    }
                    if event.id().as_ref() == "quit" {
                        did_quit(app, "tray menu Quit");
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    let app = tray.app_handle();
                    if let Some(state) = app.try_state::<LauncherState>() {
                        state.log(&format!("tray: event {event:?}"));
                    }
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state,
                        ..
                    } = event
                    {
                        if let Some(state) = app.try_state::<LauncherState>() {
                            state.log(&format!(
                                "tray: left click (state={button_state:?}) -> show/focus window"
                            ));
                        }
                        show_main_window(app, "tray left click");
                    }
                })
                .build(app)?;
            state.log("setup: tray icon built with linux-ksni backend (menu: Quit only)");

            // Start hidden: tauri.conf.json `visible: false`.
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.hide();
                state.log("setup: main window created hidden");
            } else {
                state.log("setup: ERROR main window missing");
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                // Hide to tray instead of destroying the window / exiting.
                api.prevent_close();
                let _ = window.hide();
                if let Some(state) = window.app_handle().try_state::<LauncherState>() {
                    state.log(
                        "window: CloseRequested -> prevent_close + hide (process stays alive)",
                    );
                }
            }
            WindowEvent::Focused(focused) => {
                if let Some(state) = window.app_handle().try_state::<LauncherState>() {
                    state.log(&format!("window: focused={focused}"));
                }
            }
            WindowEvent::Destroyed => {
                if let Some(state) = window.app_handle().try_state::<LauncherState>() {
                    state.log("window: Destroyed");
                }
            }
            _ => {}
        });

    let app = builder
        .build(tauri::generate_context!())
        .expect("failed to build tauri app");
    app.run(|app_handle, event| {
        if let tauri::RunEvent::ExitRequested { code, .. } = event {
            if let Some(state) = app_handle.try_state::<LauncherState>() {
                state.log(&format!(
                    "run: ExitRequested code={code:?} quit={} shutting_down={}",
                    state.quit.load(Ordering::SeqCst),
                    state.shutting_down.load(Ordering::SeqCst),
                ));
            }
        }
        if let tauri::RunEvent::Exit = event {
            if let Some(state) = app_handle.try_state::<LauncherState>() {
                state.log("run: Exit event");
            }
        }
    });
}
