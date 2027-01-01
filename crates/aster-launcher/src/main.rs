// SPDX-License-Identifier: MIT OR Apache-2.0

#![forbid(non_ascii_idents)]
#![deny(unsafe_code)]
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use aster_launcher_core::paths;
use aster_launcher_core::{config, display, logging, process};
#[cfg(windows)]
use aster_launcher_core::{job, power};
#[cfg(any(windows, target_os = "linux"))]
mod tray;

fn main() {
    #[cfg(windows)]
    windows_main();

    #[cfg(target_os = "linux")]
    linux_main();

    #[cfg(not(any(windows, target_os = "linux")))]
    std::process::exit(1);
}

/// `ERROR_SHARING_VIOLATION` / `ERROR_LOCK_VIOLATION`: what opening the lock
/// file fails with while another live instance holds it.
#[cfg(windows)]
const SHARING_VIOLATION_CODES: [i32; 2] = [32, 33];

/// Opens `path` as this process's single-instance lock. The returned handle
/// must be kept alive for as long as the lock should be held.
///
/// Uses a share mode of 0 (deny all sharing) rather than `create_new`:
/// `create_new` keys off the *existence* of the file, so a lock file left
/// behind by a crashed instance would lock out every future launch until
/// someone deleted it by hand. Denying sharing instead keys off the *open
/// handle*, which Windows releases automatically when the owning process
/// exits for any reason (clean exit, panic, kill, crash) — so a stale lock
/// file is reclaimed on the next launch, while a genuine second instance
/// fails with `ERROR_SHARING_VIOLATION`.
#[cfg(windows)]
fn acquire_instance_lock(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .share_mode(0)
        .open(path)?;

    // Best-effort diagnostics only; the lock is the handle, not the contents.
    let _ = write!(file, "{}", std::process::id());
    Ok(file)
}

#[cfg(windows)]
fn windows_main() {
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};

    let base_dir = std::env::current_exe()
        .expect("cannot resolve current exe path")
        .parent()
        .expect("exe has no parent directory")
        .to_path_buf();

    std::fs::create_dir_all(base_dir.join("logs")).ok();
    let launcher_log = base_dir.join("logs").join("launcher.log");

    // Single-instance guard: two launchers would fight over the same serial
    // port, the same sensor files and the same logs (an accidental
    // double-click is easy — nothing is visible for the first second or
    // two). The handle is held (via `_instance_lock`) for the rest of this
    // function, so the lock lives exactly as long as this process does.
    let _instance_lock = match acquire_instance_lock(&base_dir.join(".launcher.lock")) {
        Ok(file) => Some(file),
        Err(err) if SHARING_VIOLATION_CODES.contains(&err.raw_os_error().unwrap_or(0)) => {
            logging::append_line(
                &launcher_log,
                "another aster-launcher instance already holds .launcher.lock — exiting without starting children",
            );
            return;
        }
        // Anything else (odd ACL on base_dir, read-only media, ...) is not
        // evidence of a second instance, so don't refuse to start over it —
        // just note that this run is unguarded.
        Err(err) => {
            logging::append_line(
                &launcher_log,
                &format!(
                    "could not create .launcher.lock ({err}) — continuing without single-instance protection"
                ),
            );
            None
        }
    };

    // Rotate launcher.log (never truncated, the launcher runs 24/7) only
    // after the single-instance check, so an accidental second launch
    // cannot rotate the log out from under the running instance.
    logging::rotate_if_larger(&launcher_log, logging::MAX_LOG_BYTES);

    let cfg = config::LauncherConfig::load(&base_dir.join("launcher.toml"));
    let config_path = base_dir.join("launcher.toml");
    // Shared, mutable child specs: the tray's refresh menu rewrites them and
    // restarts the children, whose watchers re-read the specs on every spawn.
    let specs: Arc<Mutex<Vec<process::ChildSpec>>> =
        Arc::new(Mutex::new(process::child_specs(&base_dir, &cfg)));
    let current_refresh = Arc::new(AtomicU16::new(cfg.sysinfo_refresh_effective()));
    // Active theme for the tray "Themes" check mark; Default (0) is the
    // effective fallback when launcher.toml does not configure a theme.
    let current_theme = Arc::new(AtomicU16::new(cfg.theme.unwrap_or(0)));

    // LCD display control (tray "Display" sub-menu): writes
    // cfg/display.state for asterctl to poll, and starts the follow
    // screen-state watcher. Created before the children so asterctl reads
    // the persisted state (e.g. a manual "Off") on its very first poll.
    let display = display::DisplayControl::new(
        cfg.display_mode_effective(),
        base_dir.join("cfg").join("display.state"),
        launcher_log.clone(),
    );

    // Kill-on-close job for the sensor children, created before the first
    // spawn so a crashed or killed launcher takes aster-sysinfo and
    // HwBridge down with it instead of orphaning them (see job.rs).
    job::init(&launcher_log);

    let quit = Arc::new(AtomicBool::new(false));
    let suspended = Arc::new(AtomicBool::new(false));
    // Set once the shutdown sequence has started (display-state write +
    // grace): the child watchers wait for it before force-killing on quit,
    // so asterctl has time to blank the LCD (see process.rs).
    let shutting_down = Arc::new(AtomicBool::new(false));
    let mut handles: Vec<process::ChildHandle> = Vec::with_capacity(3);
    let mut watchers: Vec<std::thread::JoinHandle<()>> = Vec::with_capacity(3);
    for index in 0..3 {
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

    // Power monitor: blanks the LCD (CloseTFT) and kills children on
    // sleep, respawns them after wake. The thread is a daemon (see
    // `power::start`) and is never joined.
    let _power_thread = power::start(
        suspended.clone(),
        Arc::new(handles.clone()),
        display.clone(),
        cfg.restart_uart_on_resume,
        base_dir.join("cfg").join("uart.stuck"),
        quit.clone(),
        launcher_log.clone(),
    );

    tray::run(
        &handles,
        specs,
        current_refresh,
        current_theme,
        display.clone(),
        quit.clone(),
        &launcher_log,
        &config_path,
        &base_dir,
    );

    // tray::run returned because quit was set (Quit clicked) or because
    // the tray icon could not be created at all. Start the shutdown
    // sequence: first tell the watchers the sequence has begun and blank
    // the LCD (write "off" to the state file), then wait the grace period
    // so asterctl — which re-polls the state file every ~1s — applies the
    // display-off before any child is killed. After the grace, `kill_all`
    // stops the children immediately; the watchers then force-kill any
    // child that survived it (respawn race or a failed TerminateProcess),
    // so none of them can outlive the launcher.
    quit.store(true, Ordering::SeqCst);
    shutting_down.store(true, Ordering::SeqCst);
    display.force_off();
    std::thread::sleep(std::time::Duration::from_secs(
        process::QUIT_KILL_GRACE_SECS,
    ));
    process::kill_all(&handles, &launcher_log);

    // Then wait for each watcher thread to actually observe `quit` and exit.
    // Without this, `main` could return — tearing the process down — while a
    // watcher is mid-spawn, leaving a hidden elevated child orphaned. The
    // watcher loop breaks on `quit` at every step (including inside its
    // restart/backoff delays), so these joins return promptly.
    for watcher in watchers {
        let _ = watcher.join();
    }
}

#[cfg(target_os = "linux")]
fn linux_main() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    let paths = paths::LauncherPaths::linux();
    for dir in [
        &paths.config,
        &paths.state,
        &paths.runtime,
        &paths.logs,
        &paths.sensors,
    ] {
        let _ = std::fs::create_dir_all(dir);
    }
    let log = paths.launcher_log();
    let lock_file = match std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&paths.lock)
    {
        Ok(f) => f,
        Err(e) => {
            logging::append_line(&log, &format!("cannot open instance lock: {e}"));
            return;
        }
    };
    if fs2::FileExt::try_lock_exclusive(&lock_file).is_err() {
        logging::append_line(&log, "another aster-launcher instance is already running");
        return;
    }
    let _instance_lock = lock_file;
    // Rotate only once the instance lock is held (see windows_main).
    logging::rotate_if_larger(&log, logging::MAX_LOG_BYTES);
    let config_path = paths.launcher_config();
    if !config_path.exists() {
        let default = paths.assets.join("launcher.default.toml");
        match std::fs::read_to_string(&default) {
            Ok(text) => {
                if let Err(err) = std::fs::write(&config_path, text) {
                    logging::append_line(
                        &log,
                        &format!("cannot provision {}: {err}", config_path.display()),
                    );
                }
            }
            Err(err) => logging::append_line(
                &log,
                &format!("cannot read packaged defaults {}: {err}", default.display()),
            ),
        }
    }
    let cfg = config::LauncherConfig::load_with_log(&config_path, &log);
    let specs = Arc::new(Mutex::new(process::linux_child_specs(&paths, &cfg)));
    let quit = Arc::new(AtomicBool::new(false));
    let _ = signal_hook::flag::register(signal_hook::consts::SIGINT, quit.clone());
    let _ = signal_hook::flag::register(signal_hook::consts::SIGTERM, quit.clone());
    let shutting_down = Arc::new(AtomicBool::new(false));
    let suspended = Arc::new(AtomicBool::new(false));
    let display = display::DisplayControl::new(
        cfg.display_mode_effective(),
        paths.display_state.clone(),
        log.clone(),
    );
    let mut handles = Vec::new();
    let mut watchers = Vec::new();
    let child_count = specs.lock().map(|s| s.len()).unwrap_or(0);
    for i in 0..child_count {
        let (h, w) = process::spawn_and_watch(
            i,
            specs.clone(),
            quit.clone(),
            suspended.clone(),
            shutting_down.clone(),
        );
        handles.push(h);
        watchers.push(w);
    }
    tray::run_linux(
        &handles,
        specs,
        Arc::new(std::sync::atomic::AtomicU16::new(
            cfg.sysinfo_refresh_effective(),
        )),
        Arc::new(std::sync::atomic::AtomicU16::new(cfg.theme.unwrap_or(0))),
        display.clone(),
        quit.clone(),
        &log,
        &config_path,
        &paths,
    );
    quit.store(true, Ordering::SeqCst);
    shutting_down.store(true, Ordering::SeqCst);
    display.force_off();
    std::thread::sleep(std::time::Duration::from_secs(
        process::QUIT_KILL_GRACE_SECS,
    ));
    process::kill_all(&handles, &log);
    for w in watchers {
        let _ = w.join();
    }
}
