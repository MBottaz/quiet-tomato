//! `quiet-clock-daemon` — the background timer and its D-Bus service.
//!
//! The daemon owns the timer state, the configuration for this session and the
//! `org.quietclock.Core` name on the session bus. It starts unconditionally in
//! Idle with the default configuration (focus 30, break 5), then wakes once per
//! second to materialize time-driven transitions and emit change-only
//! `StateChanged` signals. Nothing is printed during normal operation; only
//! problems (lost signal, missing bus) go to stderr, where the systemd journal
//! collects them.
//!
//! Nothing is persisted: every daemon start begins Idle with the defaults.
//!
//! It links no GNOME, GLib or GJS code: the Shell extension is a separate process
//! talking to this one over D-Bus, so the same core can later drive hardware.
//!
//! SIGTERM/SIGINT stop the service after the current tick (systemd's stop signal).

use std::process::ExitCode;

use quiet_clock_core::clock::BoottimeClock;
use quiet_clock_core::config::Config;
use quiet_clock_core::dbus;
use quiet_clock_core::state::Core;

#[tokio::main]
async fn main() -> ExitCode {
    let core = Core::new(Config::default(), BoottimeClock::new());

    match dbus::serve(core).await {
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
