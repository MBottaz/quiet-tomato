//! `quiet-clock-daemon` — the background timer (Phase 3).
//!
//! The daemon owns the state of the timer and its configuration. It loads
//! `state.json` on start (applying the reboot rule), then wakes once per second to
//! materialize time-driven transitions and persist them. Nothing is printed during
//! normal operation; only problems (rejected file, failed write) go to stderr, where
//! the systemd journal collects them.
//!
//! It links no GNOME, GLib or GJS code: the D-Bus service in Phase 4 and the Shell
//! extension are separate processes, so the same core can later drive hardware.
//!
//! SIGTERM/SIGINT stop the loop after the current tick (systemd's stop signal).

use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use quiet_clock_core::clock::BoottimeClock;
use quiet_clock_core::engine::Engine;
use quiet_clock_core::storage::StateStore;

/// Re-evaluation period. Time is derived from `CLOCK_BOOTTIME` on every read, so a
/// missed or late tick cannot drift the timer; the tick only makes transitions
/// durable promptly (and, in Phase 4, drives `StateChanged`).
const TICK: Duration = Duration::from_secs(1);

/// Set by the signal handler, polled by the main loop.
static TERMINATE: AtomicBool = AtomicBool::new(false);

extern "C" fn request_termination(_signal: libc::c_int) {
    // Only an atomic store: async-signal-safe, no allocation or locks.
    TERMINATE.store(true, Ordering::SeqCst);
}

/// Installs SIGTERM/SIGINT handlers; the default SIGTERM action would skip cleanup
/// (harmless here, since saves are atomic, but a clean exit keeps systemd happy).
fn install_signal_handlers() {
    let handler: extern "C" fn(libc::c_int) = request_termination;
    // SAFETY: `sigaction` is called with a fully initialized struct, a valid signal
    // number and a null old-action pointer; the handler only touches an atomic.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handler as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut());
        libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut());
    }
}

fn main() -> ExitCode {
    install_signal_handlers();

    let mut engine = Engine::open(StateStore::from_env(), BoottimeClock::new());
    report_notices(&mut engine);

    while !TERMINATE.load(Ordering::SeqCst) {
        std::thread::sleep(TICK);
        engine.advance();
        report_notices(&mut engine);
    }

    // One last evaluation so a phase that ended during the final tick is persisted.
    engine.advance();
    report_notices(&mut engine);
    ExitCode::SUCCESS
}

fn report_notices(engine: &mut Engine<BoottimeClock>) {
    for notice in engine.take_notices() {
        eprintln!("quiet-clock: {notice}");
    }
}
