//! Quiet Clock core library.
//!
//! Phase 1 scaffolding: identities and the persistence contract only.
//! No timer logic yet — that arrives in Phase 2 (`clock`, `state`, `display`).
//!
//! The crate is intentionally GNOME-free so the same core can later drive
//! other front-ends (e.g. a physical analogue clock).

pub mod persist;
pub mod state;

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
