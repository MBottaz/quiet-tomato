//! `quiet-clock-daemon` — placeholder binary for Phase 1.
//!
//! Phase 3 turns this into the real background daemon (loads state, owns the
//! D-Bus name via Phase 4). For now it only proves the crate builds and links
//! without GNOME libraries.

use std::process::ExitCode;

use quiet_clock_core::{persist::Config, DBUS_INTERFACE_NAME, DBUS_OBJECT_PATH, DBUS_SERVICE_NAME};

fn main() -> ExitCode {
    let config = Config::default();
    eprintln!(
        "quiet-clock-daemon {} (Phase 1 scaffolding, no service yet)\n\
         would own {} at {} (interface {}), defaults {} min focus / {} min break",
        env!("CARGO_PKG_VERSION"),
        DBUS_SERVICE_NAME,
        DBUS_OBJECT_PATH,
        DBUS_INTERFACE_NAME,
        config.focus_minutes,
        config.break_minutes,
    );
    ExitCode::SUCCESS
}
