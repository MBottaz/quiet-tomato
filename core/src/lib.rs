//! Quiet Clock core library.
//!
//! Phase 2: the full timer behaviour as pure, clock-injected logic. `clock` reads
//! `CLOCK_BOOTTIME` (or serves a fake clock in tests), `state` holds the machine and
//! its commands, `display` renders the top-bar text and the overtime blink rate.
//! `persist` keeps the on-disk contract from Phase 1.
//!
//! Phase 3: `storage` loads/saves that contract atomically, `boot` decides whether
//! persisted timestamps still belong to the running boot, and `engine` wraps the
//! state machine with persistence for the daemon in `main.rs`.
//!
//! Phase 4: `dbus` exports that engine as `org.quietclock.Core` on the session bus,
//! with change-only `StateChanged` signals and one `BreakEnded` per break.
//!
//! The crate is intentionally GNOME-free, and only `dbus` knows about D-Bus, so the
//! same core can later drive other front-ends (e.g. a physical analogue clock).

pub mod boot;
pub mod clock;
pub mod dbus;
pub mod display;
pub mod engine;
pub mod persist;
pub mod state;
pub mod storage;

#[cfg(test)]
mod test_support;

/// D-Bus well-known name owned by the daemon on the session bus.
pub const DBUS_SERVICE_NAME: &str = "org.quietclock.Core";

/// D-Bus object path exported by the daemon.
pub const DBUS_OBJECT_PATH: &str = "/org/quietclock/Core";

/// D-Bus interface name carrying the whole API.
pub const DBUS_INTERFACE_NAME: &str = "org.quietclock.Core";

/// Base directory (relative to `$XDG_DATA_HOME`, default `~/.local/share`)
/// holding persisted state and configuration.
pub const DATA_DIR_NAME: &str = "quiet-clock";

/// Name of the single state+config file inside [`DATA_DIR_NAME`].
pub const STATE_FILE_NAME: &str = "state.json";
