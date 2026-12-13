//! Quiet Clock core library.
//!
//! `clock` reads `CLOCK_BOOTTIME` (or serves a fake clock in tests), `state`
//! holds the machine and its commands, `display` renders the top-bar text and
//! the overtime blink rate, and `config` holds the two session durations.
//!
//! `dbus` exports the core as `org.quietclock.Core` on the session bus, with
//! change-only `StateChanged` signals and one `BreakEnded` per break.
//!
//! The crate is intentionally GNOME-free, and only `dbus` knows about D-Bus, so
//! the same core can later drive other front-ends (e.g. a physical analogue clock).

pub mod clock;
pub mod config;
pub mod dbus;
pub mod display;
pub mod state;

/// D-Bus well-known name owned by the daemon on the session bus.
pub const DBUS_SERVICE_NAME: &str = "org.quietclock.Core";

/// D-Bus object path exported by the daemon.
pub const DBUS_OBJECT_PATH: &str = "/org/quietclock/Core";

/// D-Bus interface name carrying the whole API.
pub const DBUS_INTERFACE_NAME: &str = "org.quietclock.Core";
