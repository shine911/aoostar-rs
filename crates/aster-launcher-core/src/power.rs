// SPDX-License-Identifier: MIT OR Apache-2.0

//! Windows power-event monitoring (suspend/resume).
//!
//! The launcher suspends all child processes while the machine sleeps and
//! respawns them after wake. Two goals:
//! - no process holds the AOOSTAR LCD serial port across a sleep/resume
//!   cycle (a stale handle is the classic cause of "COM3 dead after wake");
//! - the periodic sensor/refresh loops stop running during sleep (saves
//!   battery on Modern Standby machines).
//!
//! The wake path re-enumerates the USB UART first (reset → remove+rescan,
//! see `device.rs`), because on Modern Standby the panel's MCU power-cycles
//! on wake (boot animation) while the host keeps a stale USB link, so
//! writes fail with "The semaphore timeout period has expired". Children
//! respawn after the re-enumeration with fresh serial handles and
//! `asterctl` re-sends the OpenTFT (0x0B) handshake, which is exactly how
//! the panel is (re)initialized on the wire (see the reverse-engineered
//! protocol in the `gem10-miniscreen` docs). A daemon then watches
//! `cfg/uart.stuck` — the marker asterctl writes on **every**
//! display-communication failure — and each time it appears, re-enumerates
//! the USB UART and lets the watcher respawn asterctl (cooldown 30s,
//! doubling up to 10 min while rescans keep failing, see
//! [`StuckBackoff`]), so a panel that wedges again minutes after wake (deep
//! sleep) still recovers. When `restart_uart_on_resume` is `false`, only
//! the soft re-init runs (and the stuck-marker daemon is not needed).
//!
//! On suspend the LCD is blanked first (CloseTFT 0x0A, via the
//! `cfg/display.state` file) and asterctl gets a short grace to apply it
//! before the children are killed — the same blank-then-kill sequence the
//! clean-quit path uses — so the panel enters sleep deterministically off
//! and wake re-initializes it cleanly with OpenTFT.
//!
//! Transport: `RegisterSuspendResumeNotification` — a windowless API that
//! works on Modern Standby (S0 low-power idle). The earlier hidden-window +
//! `WM_POWERBROADCAST` approach never delivered events on the AOOSTAR WTR
//! MAX (launcher.log stayed empty across real sleep/wake cycles), so it was
//! replaced. The system invokes our callback on a private thread; the
//! callback only records the event type and signals a Win32 event, and a
//! dedicated daemon thread does the actual work (kill children / wait /
//! UART restart).

// The crate root denies `unsafe_code`; this module is the narrow,
// deliberate exception — it is pure Win32 FFI glue. Scoped here so the
// crate-wide deny still guards every other module.
#![allow(unsafe_code)]

// Only used by the `#[cfg(windows)]` code below; gated so the module stays
// warning-free on non-Windows targets (Linux CI).
#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use std::sync::Mutex;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Classification of a suspend/resume notification type.
///
/// Platform-free so the logic is unit-testable everywhere; the raw values
/// match the Win32 constants from `windows-sys`:
/// suspend: `PBT_APMSUSPEND` (4), `PBT_APMSTANDBY` (5);
/// resume: `PBT_APMRESUMECRITICAL` (6), `PBT_APMRESUMESUSPEND` (7),
/// `PBT_APMRESUMESTANDBY` (8), `PBT_APMRESUMEAUTOMATIC` (18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PowerEvent {
    Suspend,
    Resume,
    Other,
}

pub(crate) fn classify_power_event(wparam: usize) -> PowerEvent {
    match wparam {
        // PBT_APMSUSPEND (4), PBT_APMSTANDBY (5)
        4 | 5 => PowerEvent::Suspend,
        // PBT_APMRESUMECRITICAL (6), PBT_APMRESUMESUSPEND (7),
        // PBT_APMRESUMESTANDBY (8), PBT_APMRESUMEAUTOMATIC (18)
        6 | 7 | 8 | 18 => PowerEvent::Resume,
        _ => PowerEvent::Other,
    }
}

/// Seconds to wait after wake before clearing the suspend flag: the USB
/// stack needs a moment to re-enumerate the LCD UART.
const RESUME_SETTLE_SECS: u64 = 4;

/// Seconds to wait after writing "off" on suspend so asterctl can send
/// CloseTFT (0x0A) before it is killed. Covers asterctl's ~1s state-file
/// poll plus a mid-render margin (a full frame upload can take ~1.5s);
/// same value as the clean-quit grace (`QUIT_KILL_GRACE_SECS`).
#[cfg(windows)]
const SUSPEND_BLANK_GRACE_SECS: u64 = 2;

/// How often the stuck-marker watcher daemon polls `cfg/uart.stuck`.
#[cfg(windows)]
const STUCK_POLL_STEP_SECS: u64 = 2;

/// Minimum gap between USB re-enumerations triggered by the stuck-marker
/// watcher: asterctl reports every display-communication failure, so the
/// cooldown stops a permanently dead panel from being torn down in a tight
/// loop while still retrying on every failure. It is the *base* value: each
/// consecutive rescan that does not bring the panel back doubles it, up to
/// [`STUCK_RESCAN_MAX_COOLDOWN_SECS`] (see [`stuck_rescan_cooldown`]).
const STUCK_RESCAN_COOLDOWN_SECS: u64 = 30;

/// Upper bound of the stuck-rescan cooldown: an unplugged or dead panel is
/// still retried every 10 minutes (so replugging it recovers without a
/// launcher restart) instead of tearing the USB device down every 30s
/// forever.
const STUCK_RESCAN_MAX_COOLDOWN_SECS: u64 = 600;

/// How long the stuck marker must stay absent (machine awake) before the
/// panel counts as healthy again and the rescan cooldown resets to its base.
/// Deliberately much longer than one asterctl init cycle: a respawned
/// asterctl retries the display init in-process for ~30s+ (backoff 1, 2, 4,
/// 8, 16s plus serial timeouts) before it writes the marker again, so a
/// short marker-free window right after a rescan does not mean the panel
/// recovered. For the same reason asterctl's uptime is no health signal —
/// a dead panel keeps it alive well past the quick-exit threshold.
const STUCK_CLEAR_RESET_SECS: u64 = 180;

/// Cooldown before the next stuck-marker rescan, given how many rescans in
/// a row did not bring the panel back: the base 30s for the first retry,
/// then doubling (60s, 120s, ...) up to [`STUCK_RESCAN_MAX_COOLDOWN_SECS`].
#[cfg_attr(not(windows), allow(dead_code))]
fn stuck_rescan_cooldown(failed_rescans: u32) -> std::time::Duration {
    let shift = failed_rescans.saturating_sub(1).min(16);
    let secs = STUCK_RESCAN_COOLDOWN_SECS
        .saturating_mul(1u64 << shift)
        .min(STUCK_RESCAN_MAX_COOLDOWN_SECS);
    std::time::Duration::from_secs(secs)
}

/// Rescan bookkeeping of the stuck-marker watcher, kept free of I/O so the
/// backoff is unit-testable with synthetic instants.
///
/// - `last_rescan`: `None` until the first rescan, so the first marker acts
///   immediately (no `Instant` arithmetic that could underflow right after
///   boot — `Instant::now() - 30s` panics on Windows when the monotonic
///   clock is younger than that);
/// - `failed_rescans`: rescans since the panel was last seen healthy;
///   drives [`stuck_rescan_cooldown`];
/// - `clear_since`: start of the current marker-free, awake window; once it
///   lasts [`STUCK_CLEAR_RESET_SECS`] the panel counts as healthy and
///   `failed_rescans` resets.
#[derive(Debug, Default)]
#[cfg_attr(not(windows), allow(dead_code))]
struct StuckBackoff {
    last_rescan: Option<std::time::Instant>,
    failed_rescans: u32,
    clear_since: Option<std::time::Instant>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl StuckBackoff {
    /// Records one poll while the machine is awake. Returns `true` when this
    /// observation reset the backoff (panel healthy again).
    fn observe(&mut self, now: std::time::Instant, marker_present: bool) -> bool {
        if marker_present {
            self.clear_since = None;
            return false;
        }
        let since = *self.clear_since.get_or_insert(now);
        if self.failed_rescans > 0
            && now.saturating_duration_since(since)
                >= std::time::Duration::from_secs(STUCK_CLEAR_RESET_SECS)
        {
            self.failed_rescans = 0;
            return true;
        }
        false
    }

    /// Records a poll while the children are suspended (sleep, or a rescan
    /// in progress): asterctl is not running, so a missing marker proves
    /// nothing about the panel.
    fn observe_suspended(&mut self) {
        self.clear_since = None;
    }

    /// True once the cooldown for the current failure streak has passed
    /// (always true before the first rescan).
    fn cooldown_elapsed(&self, now: std::time::Instant) -> bool {
        self.last_rescan.is_none_or(|last| {
            now.saturating_duration_since(last) >= stuck_rescan_cooldown(self.failed_rescans)
        })
    }

    /// Records a rescan at `now`; returns the cooldown before the next one.
    fn record_rescan(&mut self, now: std::time::Instant) -> std::time::Duration {
        self.last_rescan = Some(now);
        self.failed_rescans = self.failed_rescans.saturating_add(1);
        self.clear_since = None;
        stuck_rescan_cooldown(self.failed_rescans)
    }
}

#[cfg(windows)]
use crate::process::ChildHandle;

/// Callback that asks the privileged helper service to run the fixed
/// AOOSTAR UART PnP re-enumeration. Returning `Err` means the helper is
/// unavailable: the launcher logs it and skips the PnP step (`asterctl`'s
/// soft OpenTFT re-init still runs). `Arc` because both the power daemon and
/// the stuck-marker watcher share it.
#[cfg(windows)]
pub type UartRestartFn = Arc<dyn Fn() -> Result<String, String> + Send + Sync>;

#[cfg(windows)]
struct PowerState {
    suspended: Arc<AtomicBool>,
    handles: Arc<Vec<ChildHandle>>,
    /// LCD display control: `suspend()`/`resume()` blank the display
    /// (CloseTFT) before the children are killed and re-arm it on wake.
    display: Arc<crate::display::DisplayControl>,
    restart_uart_on_resume: bool,
    /// `cfg/uart.stuck`: asterctl writes it on any display-communication
    /// failure (init or mid-session); the stuck-marker watcher daemon uses
    /// it to decide when to re-enumerate the USB UART and respawn asterctl.
    stuck_file: PathBuf,
    /// Asks the helper service to perform the fixed UART PnP recovery.
    restart_uart: UartRestartFn,
    /// Serializes USB-UART re-enumeration and the `suspended` flag between
    /// the power daemon (suspend/resume handling, including the CloseTFT
    /// grace) and the stuck-marker watcher daemon. Without it, the watcher
    /// could fire mid-grace (killing asterctl before it blanks the LCD) or
    /// its trailing `store(false)` could clear the daemon's suspend state
    /// while the machine is asleep, letting children respawn into sleep.
    uart_lock: Arc<Mutex<()>>,
    log_path: PathBuf,
    /// True once a Resume has been acted on for the current sleep cycle.
    /// Daemon-thread-only (a plain bool): Windows can send several Resume
    /// notifications for one wake (e.g. 7 then 18) and only the first may
    /// act. Reset by the next Suspend; starts true so a Resume with no
    /// preceding Suspend is ignored (same as the previous `swap(false)`
    /// guard on `suspended`).
    resume_handled: bool,
}

/// State shared between the power callback (invoked by the system on a
/// private thread) and the daemon thread. The callback only touches
/// `pending_event` and `wake`; `power` is owned by the daemon thread.
#[cfg(windows)]
#[repr(C)]
struct Shared {
    pending_event: AtomicU32,
    wake: windows_sys::Win32::Foundation::HANDLE,
    power: PowerState,
}

/// Callback invoked by `RegisterSuspendResumeNotification` on a system
/// thread. Must not block: it only records the event type and signals the
/// daemon thread, which does the actual work.
#[cfg(windows)]
unsafe extern "system" fn on_power_event(
    context: *const core::ffi::c_void,
    r#type: u32,
    _setting: *const core::ffi::c_void,
) -> u32 {
    use windows_sys::Win32::System::Threading::SetEvent;

    if let Some(shared) = unsafe { (context as *const Shared).as_ref() } {
        shared.pending_event.store(r#type, Ordering::SeqCst);
        // SAFETY: `wake` is a valid event handle created in `start`; the
        // module carries the scoped `#![allow(unsafe_code)]`.
        unsafe { SetEvent(shared.wake) };
    }
    0 // NO_ERROR
}

/// Starts the power-monitor thread and the stuck-marker watcher daemon.
/// Both are daemons: they run for the process lifetime and need no shutdown
/// coordination (they only write to the launcher log and manipulate child
/// handles, never spawn). They share [`PowerState::uart_lock`] so the
/// `suspended` flag and USB re-enumerations are serialized between them.
#[cfg(windows)]
pub fn start(
    suspended: Arc<AtomicBool>,
    handles: Arc<Vec<ChildHandle>>,
    display: Arc<crate::display::DisplayControl>,
    restart_uart_on_resume: bool,
    stuck_file: PathBuf,
    quit: Arc<AtomicBool>,
    log_path: PathBuf,
    restart_uart: UartRestartFn,
) -> std::thread::JoinHandle<()> {
    // Shared lock: serializes USB-UART re-enumeration and `suspended`
    // writes between this daemon and the stuck-marker watcher below.
    let uart_lock = Arc::new(Mutex::new(()));

    // Stuck-marker watcher daemon: re-enumerates the USB UART whenever
    // asterctl reports a display-communication failure (any time, not just
    // in the wake window), so every failure gets a fresh remove+rescan
    // attempt.
    let _watcher = start_stuck_watcher(
        suspended.clone(),
        handles.clone(),
        restart_uart_on_resume,
        stuck_file.clone(),
        quit.clone(),
        uart_lock.clone(),
        log_path.clone(),
        restart_uart.clone(),
    );

    std::thread::spawn(move || {
        use windows_sys::Win32::Foundation::{WAIT_FAILED, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Power::{
            DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, RegisterSuspendResumeNotification,
        };
        use windows_sys::Win32::System::Threading::{
            CreateEventW, INFINITE, ResetEvent, WaitForSingleObject,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_CALLBACK;

        unsafe {
            let wake = CreateEventW(
                std::ptr::null(),
                1, /* manual reset */
                0,
                std::ptr::null(),
            );
            if wake.is_null() {
                crate::logging::append_line(
                    &log_path,
                    "power: CreateEventW failed; power handling disabled",
                );
                return;
            }

            let mut shared = Shared {
                pending_event: AtomicU32::new(0),
                wake,
                power: PowerState {
                    suspended,
                    handles,
                    display,
                    restart_uart_on_resume,
                    stuck_file,
                    restart_uart,
                    uart_lock,
                    log_path,
                    resume_handled: true,
                },
            };

            let params = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
                Callback: Some(on_power_event),
                Context: &shared as *const Shared as *mut core::ffi::c_void,
            };
            let registration = RegisterSuspendResumeNotification(
                &params as *const DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS as *mut core::ffi::c_void,
                DEVICE_NOTIFY_CALLBACK,
            );
            if registration == 0 {
                crate::logging::append_line(
                    &shared.power.log_path,
                    "power: RegisterSuspendResumeNotification failed; power handling disabled",
                );
                return;
            }

            // Daemon loop: block until the callback signals a power event.
            loop {
                let ret = WaitForSingleObject(shared.wake, INFINITE);
                if ret == WAIT_FAILED {
                    crate::logging::append_line(
                        &shared.power.log_path,
                        "power: WaitForSingleObject failed; power handling disabled",
                    );
                    return;
                }
                if ret == WAIT_OBJECT_0 {
                    ResetEvent(shared.wake);
                }
                let event_type = shared.pending_event.swap(0, Ordering::SeqCst);
                if event_type != 0 {
                    handle_power_event(&mut shared.power, event_type as usize);
                }
            }
        }
    })
}

/// Daemon thread watching `cfg/uart.stuck` — the marker `asterctl` writes
/// on every display-communication failure (init or mid-session, e.g. "The
/// semaphore timeout period has expired"). Each time the marker appears —
/// spaced by the [`StuckBackoff`] cooldown (30s, doubling up to 10 min while
/// rescans keep failing) — the launcher re-enumerates
/// the USB UART (remove+rescan) and lets the watcher respawn asterctl, so
/// every failure gets one fresh hardware-level retry instead of asterctl's
/// soft reconnect loop spinning against a panel that needs a USB reset.
///
/// Unlike the old wake-window escalation, this runs for the process
/// lifetime: a panel that wedges again minutes after wake (deep sleep
/// case) still recovers. Never joined (daemon thread, like `start`).
/// With `restart_uart_on_resume = false` it can never act, so the thread
/// exits right away instead of polling every 2s for nothing.
#[cfg(windows)]
fn start_stuck_watcher(
    suspended: Arc<AtomicBool>,
    handles: Arc<Vec<ChildHandle>>,
    restart_uart_on_resume: bool,
    stuck_file: PathBuf,
    quit: Arc<AtomicBool>,
    uart_lock: Arc<Mutex<()>>,
    log_path: PathBuf,
    restart_uart: UartRestartFn,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        // A stale marker from a previous session must not trigger an
        // immediate rescan before the children even spawn.
        let _ = std::fs::remove_file(&stuck_file);
        if !restart_uart_on_resume {
            // Soft-only mode: `stuck_watcher_should_act` can never be true,
            // so don't keep a thread waking every 2s for the process
            // lifetime.
            crate::logging::append_line(
                &log_path,
                "power: restart_uart_on_resume = false, stuck-marker USB rescans disabled",
            );
            return;
        }
        let mut backoff = StuckBackoff::default();

        loop {
            std::thread::sleep(std::time::Duration::from_secs(STUCK_POLL_STEP_SECS));
            if quit.load(Ordering::SeqCst) {
                continue;
            }
            let now = std::time::Instant::now();
            let asleep = suspended.load(Ordering::SeqCst);
            let marker = stuck_file.exists();
            if asleep {
                backoff.observe_suspended();
            } else if backoff.observe(now, marker) {
                crate::logging::append_line(
                    &log_path,
                    "power: LCD healthy again, stuck-marker rescan cooldown reset",
                );
            }
            if !stuck_watcher_should_act(
                restart_uart_on_resume,
                asleep,
                marker,
                backoff.cooldown_elapsed(now),
            ) {
                // Machine asleep (the wake flow handles that), no marker,
                // or still on cooldown.
                continue;
            }

            // Take the shared lock for the whole escalation round. With the
            // power daemon holding the same lock through suspend/resume
            // handling (CloseTFT grace included), `suspended` is stable
            // here: it cannot flip to true mid-round from a real suspend,
            // and the trailing store(false) below can never clear a suspend
            // state the daemon set.
            let _guard = match uart_lock.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            // Re-check the conditions under the lock: the daemon may have
            // started handling a suspend (or respawned children) while we
            // waited.
            let now = std::time::Instant::now();
            if !stuck_watcher_should_act(
                restart_uart_on_resume,
                suspended.load(Ordering::SeqCst),
                stuck_file.exists(),
                backoff.cooldown_elapsed(now),
            ) {
                continue;
            }
            let next_cooldown = backoff.record_rescan(now);
            crate::logging::append_line(
                &log_path,
                &format!(
                    "power: LCD unresponsive (stuck marker), re-enumerating USB UART \
                     (rescan {} since the panel was last healthy; next one no sooner \
                     than {}s)",
                    backoff.failed_rescans,
                    next_cooldown.as_secs()
                ),
            );
            // Pause the watchers so asterctl is not respawned while the
            // device node is being torn down, then re-enumerate and let it
            // retry.
            suspended.store(true, Ordering::SeqCst);
            crate::process::kill_all(&handles, &log_path);
            let _ = std::fs::remove_file(&stuck_file);
            match restart_uart() {
                Ok(message) => crate::logging::append_line(
                    &log_path,
                    &format!("power: USB UART recovery via helper: {message}"),
                ),
                Err(e) => crate::logging::append_line(
                    &log_path,
                    &format!(
                        "power: USB UART restart skipped (helper unavailable): {e}; \
                         asterctl soft re-init still runs"
                    ),
                ),
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
            suspended.store(false, Ordering::SeqCst);
        }
    })
}

/// Pure decision for the stuck-marker watcher: act only when the
/// re-enumeration is enabled, the machine is awake, a marker is present,
/// and the cooldown has elapsed. Extracted so the interplay is
/// unit-testable on every platform.
#[cfg_attr(not(windows), allow(dead_code))]
fn stuck_watcher_should_act(
    restart_uart_on_resume: bool,
    suspended: bool,
    marker_present: bool,
    cooldown_elapsed: bool,
) -> bool {
    restart_uart_on_resume && !suspended && marker_present && cooldown_elapsed
}

#[cfg(windows)]
fn handle_power_event(state: &mut PowerState, event_type: usize) {
    match classify_power_event(event_type) {
        PowerEvent::Suspend => {
            crate::logging::append_line(
                &state.log_path,
                "power: sleep detected, suspending children",
            );
            // Arm the Resume handler for the next wake.
            state.resume_handled = false;
            // Take the shared lock for the whole suspend sequence (CloseTFT
            // grace included): the stuck-marker watcher must not fire
            // mid-grace and kill asterctl before it blanks the LCD, nor run
            // a USB teardown while we are entering sleep.
            let _guard = match state.uart_lock.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            // Blank the LCD before killing asterctl: write "off" (asterctl
            // sends CloseTFT 0x0A) and give it the grace to apply it —
            // mirroring the clean-quit sequence. `suspended` must stay
            // false during the grace, or the watchers would force-kill
            // asterctl before it can blank the display.
            state.display.suspend();
            std::thread::sleep(std::time::Duration::from_secs(SUSPEND_BLANK_GRACE_SECS));
            state.suspended.store(true, Ordering::SeqCst);
            crate::process::kill_all(&state.handles, &state.log_path);
        }
        PowerEvent::Resume => {
            // Only the first Resume after a Suspend may act: Windows can
            // send several Resume notifications for one wake (e.g. 7 then
            // 18), and a second pass would re-restart the UART while a
            // child already has the COM port open again.
            if state.resume_handled {
                crate::logging::append_line(
                    &state.log_path,
                    "power: resume already handled, ignoring",
                );
                return;
            }
            state.resume_handled = true;
            // Serialize with the stuck-marker watcher: no rescan may run
            // while the wake flow owns the USB UART (settle, ladder,
            // respawn).
            let _guard = match state.uart_lock.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            crate::logging::append_line(
                &state.log_path,
                "power: wake detected, waiting for USB stack",
            );
            std::thread::sleep(std::time::Duration::from_secs(RESUME_SETTLE_SECS));
            if state.restart_uart_on_resume {
                // Re-enumeration ladder (reset → remove+rescan): re-tears
                // down the stale USB link. Deliberately NOT disable/enable,
                // which leaves a "restart required" pending state that
                // makes Windows demand a reboot after repeated cycles.
                crate::logging::append_line(
                    &state.log_path,
                    "power: resetting AOOSTAR USB UART via helper",
                );
                match (state.restart_uart)() {
                    Ok(message) => crate::logging::append_line(
                        &state.log_path,
                        &format!("power: USB UART recovery via helper: {message}"),
                    ),
                    Err(e) => crate::logging::append_line(
                        &state.log_path,
                        &format!(
                            "power: USB UART restart skipped (helper unavailable): {e}; \
                             asterctl soft re-init still runs"
                        ),
                    ),
                }
            }
            // Re-arm the display control for the new wake: clear the
            // suspend override and rewrite the current mode's state, so a
            // respawned asterctl sees "on" on its first poll (no waiting
            // for the next ~2s heartbeat).
            state.display.resume();
            // Drop any stuck marker left over from a previous session: only
            // a marker written by the asterctl we are about to respawn
            // counts for this wake's escalation.
            let _ = std::fs::remove_file(&state.stuck_file);
            // With `restart_uart_on_resume` the children must NOT respawn
            // before the re-enumeration completes: asterctl reopening COM3
            // while the device node is being re-enumerated (or removed for
            // the remove+rescan fallback) races the PnP operation and can
            // leave the port wedged. Keep `suspended` set (watchers keep
            // sleeping) until the re-enumeration is done, then clear it so
            // the children start with fresh serial handles. With the switch
            // off, the settle wait above is all that stands between wake
            // and the children's soft OpenTFT re-init.
            crate::logging::append_line(&state.log_path, "power: resuming children");
            state.suspended.store(false, Ordering::SeqCst);
        }
        PowerEvent::Other => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_suspend_and_resume_wparams() {
        assert_eq!(classify_power_event(4), PowerEvent::Suspend); // PBT_APMSUSPEND
        assert_eq!(classify_power_event(5), PowerEvent::Suspend); // PBT_APMSTANDBY
        assert_eq!(classify_power_event(6), PowerEvent::Resume); // PBT_APMRESUMECRITICAL
        assert_eq!(classify_power_event(7), PowerEvent::Resume); // PBT_APMRESUMESUSPEND
        assert_eq!(classify_power_event(8), PowerEvent::Resume); // PBT_APMRESUMESTANDBY
        assert_eq!(classify_power_event(18), PowerEvent::Resume); // PBT_APMRESUMEAUTOMATIC
    }

    #[test]
    fn classifies_unrelated_messages_as_other() {
        assert_eq!(classify_power_event(0), PowerEvent::Other);
        assert_eq!(classify_power_event(12345), PowerEvent::Other);
    }

    #[test]
    fn stuck_rescan_cooldown_doubles_from_30s_and_caps_at_10_minutes() {
        let secs: Vec<u64> = (0..=8)
            .map(|n| stuck_rescan_cooldown(n).as_secs())
            .collect();
        assert_eq!(secs, vec![30, 30, 60, 120, 240, 480, 600, 600, 600]);
        // No overflow for absurd streaks.
        assert_eq!(stuck_rescan_cooldown(u32::MAX).as_secs(), 600);
    }

    #[test]
    fn first_stuck_marker_acts_immediately_without_instant_underflow() {
        // `Instant::now() - 30s` used to seed `last_rescan`, which panics
        // on Windows shortly after boot; a fresh backoff needs no history.
        let backoff = StuckBackoff::default();
        assert!(backoff.cooldown_elapsed(std::time::Instant::now()));
    }

    #[test]
    fn stuck_backoff_grows_while_rescans_do_not_help() {
        use std::time::Duration;
        let t0 = std::time::Instant::now();
        let mut backoff = StuckBackoff::default();

        // Dead panel: every rescan is followed by a fresh marker once the
        // respawned asterctl's ~30s init retries give up.
        let mut now = t0;
        let mut cooldowns = Vec::new();
        for _ in 0..7 {
            assert!(backoff.cooldown_elapsed(now));
            let cooldown = backoff.record_rescan(now);
            cooldowns.push(cooldown.as_secs());
            // marker absent for 40s (asterctl retrying init), then back
            backoff.observe(now + Duration::from_secs(2), false);
            backoff.observe(now + Duration::from_secs(40), false);
            backoff.observe(now + Duration::from_secs(42), true);
            assert!(!backoff.cooldown_elapsed(now + cooldown - Duration::from_secs(1)));
            now += cooldown.max(Duration::from_secs(42));
        }
        assert_eq!(cooldowns, vec![30, 60, 120, 240, 480, 600, 600]);
    }

    #[test]
    fn stuck_backoff_resets_after_a_long_marker_free_window() {
        use std::time::Duration;
        let t0 = std::time::Instant::now();
        let mut backoff = StuckBackoff::default();
        backoff.record_rescan(t0);
        backoff.record_rescan(t0 + Duration::from_secs(30));
        assert_eq!(backoff.failed_rescans, 2);

        // Marker-free but not yet long enough: no reset.
        let clear = t0 + Duration::from_secs(31);
        assert!(!backoff.observe(clear, false));
        assert!(!backoff.observe(
            clear + Duration::from_secs(STUCK_CLEAR_RESET_SECS - 1),
            false
        ));
        assert_eq!(backoff.failed_rescans, 2);
        // Window long enough: panel healthy, cooldown back to base.
        assert!(backoff.observe(clear + Duration::from_secs(STUCK_CLEAR_RESET_SECS), false));
        assert_eq!(backoff.failed_rescans, 0);
        assert_eq!(stuck_rescan_cooldown(backoff.failed_rescans).as_secs(), 30);
    }

    #[test]
    fn stuck_backoff_marker_or_suspend_restarts_the_healthy_window() {
        use std::time::Duration;
        let t0 = std::time::Instant::now();
        let mut backoff = StuckBackoff::default();
        backoff.record_rescan(t0);

        backoff.observe(t0 + Duration::from_secs(10), false);
        // A marker in between breaks the window...
        backoff.observe(t0 + Duration::from_secs(100), true);
        assert!(!backoff.observe(t0 + Duration::from_secs(200), false));
        // ...and so does a suspend (asterctl not running proves nothing).
        backoff.observe_suspended();
        assert!(!backoff.observe(t0 + Duration::from_secs(300), false));
        assert_eq!(backoff.failed_rescans, 1);
        assert!(backoff.observe(
            t0 + Duration::from_secs(300 + STUCK_CLEAR_RESET_SECS),
            false
        ));
    }

    #[test]
    fn stuck_watcher_acts_only_when_armed_awake_marked_and_off_cooldown() {
        // All conditions met → act.
        assert!(stuck_watcher_should_act(true, false, true, true));
        // Each condition alone blocks the escalation.
        assert!(!stuck_watcher_should_act(false, false, true, true)); // soft-only
        assert!(!stuck_watcher_should_act(true, true, true, true)); // asleep
        assert!(!stuck_watcher_should_act(true, false, false, true)); // no marker
        assert!(!stuck_watcher_should_act(true, false, true, false)); // cooldown
    }
}
