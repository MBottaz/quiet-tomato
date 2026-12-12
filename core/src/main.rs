//! `quiet-clock-daemon` — placeholder binary until Phase 3.
//!
//! Phase 3 turns this into the real background daemon (loads state, owns the
//! D-Bus name via Phase 4). For now it only proves that the pure Phase 2 core
//! builds, links and runs headless without GNOME libraries.

use std::process::ExitCode;

use quiet_clock_core::clock::BoottimeClock;
use quiet_clock_core::persist::Config;
use quiet_clock_core::state::Core;
use quiet_clock_core::{DBUS_INTERFACE_NAME, DBUS_OBJECT_PATH, DBUS_SERVICE_NAME};

fn main() -> ExitCode {
    let config = Config::default();
    let view = Core::new(config, BoottimeClock::new()).view();
    eprintln!(
        "quiet-clock-daemon {} (Phase 2 core, no service or storage yet)\n\
         would own {} at {} (interface {}), \
         idle state {} shows {:?} with blink {} Hz, defaults {} min focus / {} min break",
        env!("CARGO_PKG_VERSION"),
        DBUS_SERVICE_NAME,
        DBUS_OBJECT_PATH,
        DBUS_INTERFACE_NAME,
        view.state,
        view.display,
        view.blink_hz,
        config.focus_minutes,
        config.break_minutes,
    );
    ExitCode::SUCCESS
}
