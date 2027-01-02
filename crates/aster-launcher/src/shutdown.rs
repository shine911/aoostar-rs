// SPDX-License-Identifier: MIT OR Apache-2.0

//! Shared, idempotent shutdown path used by the tray Quit item, the UI
//! `quit_app` command, Linux SIGINT/SIGTERM and (when no tray exists) the
//! window close button.
//!
//! Sets `quit` + `shutting_down`, blanks the LCD (`display.force_off`),
//! waits [`aster_launcher_core::process::QUIT_KILL_GRACE_SECS`] for
//! asterctl to apply the off state, kills all children, joins the watcher
//! threads, then calls `app.exit(0)`. The grace sleep/cleanup runs on a
//! background thread so the Tauri event loop does not freeze; the
//! `shutting_down.swap(true)` guard guarantees cleanup runs exactly once.

use crate::state::LauncherState;
use aster_launcher_core::logging;
use aster_launcher_core::process;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Manager};

pub fn start_shutdown(app: &AppHandle) {
    let Some(state) = app.try_state::<LauncherState>() else {
        eprintln!("shutdown: requested before launcher state was initialized; exiting");
        app.exit(0);
        return;
    };
    if state.shutting_down.swap(true, Ordering::SeqCst) {
        logging::append_line(
            &state.log_path,
            "shutdown: already in progress; ignoring duplicate request",
        );
        return;
    }
    state.quit.store(true, Ordering::SeqCst);
    state.display.force_off();
    logging::append_line(
        &state.log_path,
        &format!(
            "shutdown: started (display off, grace {}s)",
            process::QUIT_KILL_GRACE_SECS
        ),
    );

    // Hide immediately so the user is not left with a frozen window during
    // the grace period. The window is optional (e.g. early signal).
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }

    let app_handle = app.clone();
    let log_path = state.log_path.clone();
    let spawned = std::thread::Builder::new()
        .name("launcher-shutdown".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(process::QUIT_KILL_GRACE_SECS));
            let state = app_handle.state::<LauncherState>();
            process::kill_all(&state.handles, &state.log_path);
            let watchers = {
                let mut guard = state
                    .watchers
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.take()
            };
            if let Some(watchers) = watchers {
                for watcher in watchers {
                    let _ = watcher.join();
                }
            }
            #[cfg(windows)]
            crate::helper_sync::stop_sensors_best_effort(&state.log_path);
            logging::append_line(&state.log_path, "shutdown: cleanup complete; exiting");
            app_handle.exit(0);
        });
    if let Err(err) = spawned {
        logging::append_line(
            &log_path,
            &format!("shutdown: failed to spawn cleanup thread: {err}; exiting immediately"),
        );
        app.exit(0);
    }
}
