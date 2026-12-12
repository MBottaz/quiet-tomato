//! `quiet-clock-daemon` — the background timer (Phase 3) and its D-Bus service
//! (Phase 4).
//!
//! The daemon owns the state of the timer, the configuration and the
//! `org.quietclock.Core` name on the session bus. It loads `state.json` on start
//! (applying the reboot rule), then wakes once per second to materialize
//! time-driven transitions, persist them and emit change-only `StateChanged`
//! signals. Nothing is printed during normal operation; only problems (rejected
//! file, failed write, lost signal, missing bus) go to stderr, where the systemd
//! journal collects them.
//!
//! It links no GNOME, GLib or GJS code: the Shell extension is a separate process
//! talking to this one over D-Bus, so the same core can later drive hardware.
//!
//! SIGTERM/SIGINT stop the service after the current tick (systemd's stop signal).

use std::process::ExitCode;

use quiet_clock_core::clock::BoottimeClock;
use quiet_clock_core::dbus;
use quiet_clock_core::engine::Engine;
use quiet_clock_core::storage::StateStore;

#[tokio::main]
async fn main() -> ExitCode {
    let engine = Engine::open(StateStore::from_env(), BoottimeClock::new());

    match dbus::serve(engine).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            // Missing session bus or another instance already owning the name:
            // report once and let systemd's Restart=on-failure decide what next.
            eprintln!(
                "quiet-clock: cannot serve {org} on the session bus: {err}",
                org = quiet_clock_core::DBUS_SERVICE_NAME
            );
            ExitCode::FAILURE
        }
    }
}
