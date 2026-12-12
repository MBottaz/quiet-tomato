//! Persistence contract (Phase 1).
//!
//! One JSON file `state.json` inside `~/.local/share/quiet-clock/` holds the
//! timer state *and* the configuration, so everything belonging to this project
//! can be removed with a single directory delete. The authoritative description
//! with a worked example lives in `docs/persistence-format.md`.
//!
//! Phase 1 defines the on-disk shape and its validation rules; Phase 3 adds the
//! atomic load/save implementation.

use serde::{Deserialize, Serialize};

use crate::state::State;

/// Version of the on-disk format. Bump on incompatible changes and add a migration.
pub const FORMAT_VERSION: u32 = 1;

/// Default focus duration in minutes (ISC-25).
pub const DEFAULT_FOCUS_MINUTES: u32 = 25;
/// Default break duration in minutes (ISC-25).
pub const DEFAULT_BREAK_MINUTES: u32 = 5;

/// User configuration: whole minutes only (ISC-25).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub focus_minutes: u32,
    pub break_minutes: u32,
}

impl Config {
    /// Builds a config, rejecting zero durations (whole minutes, minimum 1).
    pub fn new(focus_minutes: u32, break_minutes: u32) -> Result<Self, ConfigError> {
        let config = Self {
            focus_minutes,
            break_minutes,
        };
        config.validate()?;
        Ok(config)
    }

    /// Rejects values that are not valid whole-minute durations.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.focus_minutes < 1 {
            return Err(ConfigError::ZeroDuration { field: "focus_minutes" });
        }
        if self.break_minutes < 1 {
            return Err(ConfigError::ZeroDuration { field: "break_minutes" });
        }
        Ok(())
    }

    /// Focus duration in milliseconds (phase start snapshot).
    pub fn focus_duration_ms(&self) -> u64 {
        u64::from(self.focus_minutes) * 60_000
    }

    /// Break duration in milliseconds (phase start snapshot).
    pub fn break_duration_ms(&self) -> u64 {
        u64::from(self.break_minutes) * 60_000
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            focus_minutes: DEFAULT_FOCUS_MINUTES,
            break_minutes: DEFAULT_BREAK_MINUTES,
        }
    }
}

/// Why a configuration value was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigError {
    ZeroDuration { field: &'static str },
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::ZeroDuration { field } => {
                write!(f, "{field} must be at least 1 whole minute")
            }
        }
    }
}

impl std::error::Error for ConfigError {}

/// The complete contents of `state.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersistedState {
    /// On-disk format version, see [`FORMAT_VERSION`].
    pub version: u32,
    /// Kernel boot identity (`/proc/sys/kernel/random/boot_id`) the timestamps belong to.
    /// A mismatch on startup means "rebooted" → start in Idle (ISC-24).
    pub boot_id: String,
    /// Current state of the timer.
    pub state: State,
    /// `CLOCK_BOOTTIME` at the start of the current phase, in milliseconds.
    /// Unused (0) in Idle.
    pub phase_started_boottime_ms: u64,
    /// Duration snapshot of the current phase in milliseconds, taken at phase start.
    /// Unused (0) in Idle.
    pub duration_ms: u64,
    /// Identifier of the current break, incremented when a break starts. 0 = no break yet.
    pub break_id: u64,
    /// Whether the break-end notification has already been emitted for `break_id`
    /// (ISC-16: at most once per break, even across restarts).
    pub overtime_notified: bool,
    /// User configuration, stored next to the state so this directory is self-contained.
    pub config: Config,
}

impl PersistedState {
    /// Fresh, clean-slate state for the given boot and config (no phase running).
    pub fn idle(boot_id: impl Into<String>, config: Config) -> Self {
        Self {
            version: FORMAT_VERSION,
            boot_id: boot_id.into(),
            state: State::Idle,
            phase_started_boottime_ms: 0,
            duration_ms: 0,
            break_id: 0,
            overtime_notified: false,
            config,
        }
    }

    /// Parses a file's contents, including format-version, config and phase
    /// validation. Anything the format cannot guarantee is rejected here, so the
    /// caller falls back to a clean Idle instead of trusting broken timestamps.
    pub fn from_json_str(raw: &str) -> Result<Self, PersistError> {
        let parsed: Self = serde_json::from_str(raw).map_err(PersistError::Malformed)?;
        if parsed.version != FORMAT_VERSION {
            return Err(PersistError::UnsupportedVersion {
                found: parsed.version,
                expected: FORMAT_VERSION,
            });
        }
        parsed.config.validate().map_err(PersistError::InvalidConfig)?;
        parsed.check_coherence()?;
        Ok(parsed)
    }

    /// Structural invariants the format relies on: a phase other than Idle always
    /// has a duration snapshot, and a break phase always has a `break_id`.
    ///
    /// Idle is deliberately lenient about stale phase fields; the loader normalizes
    /// them instead of discarding the whole record (and with it the user config).
    pub fn check_coherence(&self) -> Result<(), PersistError> {
        if self.state != State::Idle && self.duration_ms == 0 {
            return Err(PersistError::Incoherent {
                detail: "a phase other than Idle needs a non-zero duration_ms",
            });
        }
        if matches!(self.state, State::BreakRunning | State::Overtime) && self.break_id == 0 {
            return Err(PersistError::Incoherent {
                detail: "a break phase needs a break_id of at least 1",
            });
        }
        Ok(())
    }

    /// Renders the record as pretty-printed JSON (one trailing newline).
    pub fn to_json_pretty(&self) -> String {
        let mut out = serde_json::to_string_pretty(self).expect("PersistedState is serializable");
        out.push('\n');
        out
    }
}

/// Failure modes when loading `state.json`. Callers fall back to
/// [`PersistedState::idle`] with the default config instead of panicking.
#[derive(Debug)]
pub enum PersistError {
    Malformed(serde_json::Error),
    UnsupportedVersion { found: u32, expected: u32 },
    InvalidConfig(ConfigError),
    Incoherent { detail: &'static str },
}

impl std::fmt::Display for PersistError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PersistError::Malformed(err) => write!(f, "malformed state file: {err}"),
            PersistError::UnsupportedVersion { found, expected } => {
                write!(f, "unsupported state file version {found} (expected {expected})")
            }
            PersistError::InvalidConfig(err) => write!(f, "invalid config: {err}"),
            PersistError::Incoherent { detail } => write!(f, "incoherent state file: {detail}"),
        }
    }
}

impl std::error::Error for PersistError {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Canonical example, identical to the one in `docs/persistence-format.md`.
    const EXAMPLE: &str = r#"{
      "version": 1,
      "boot_id": "7f1c0f2e-3a4b-4c5d-8e9f-0a1b2c3d4e5f",
      "state": "FocusRunning",
      "phase_started_boottime_ms": 5234567,
      "duration_ms": 1500000,
      "break_id": 3,
      "overtime_notified": false,
      "config": {
        "focus_minutes": 25,
        "break_minutes": 5
      }
    }"#;

    #[test]
    fn documented_example_parses() {
        let state = PersistedState::from_json_str(EXAMPLE).unwrap();
        assert_eq!(state.version, FORMAT_VERSION);
        assert_eq!(state.state, State::FocusRunning);
        assert_eq!(state.phase_started_boottime_ms, 5_234_567);
        assert_eq!(state.duration_ms, 1_500_000);
        assert_eq!(state.break_id, 3);
        assert!(!state.overtime_notified);
        assert_eq!(state.config, Config::default());
    }

    #[test]
    fn round_trip_preserves_every_field() {
        let state = PersistedState {
            version: FORMAT_VERSION,
            boot_id: "boot".into(),
            state: State::Overtime,
            phase_started_boottime_ms: 42,
            duration_ms: 300_000,
            break_id: 7,
            overtime_notified: true,
            config: Config::new(50, 10).unwrap(),
        };
        let reparsed = PersistedState::from_json_str(&state.to_json_pretty()).unwrap();
        assert_eq!(reparsed, state);
    }

    #[test]
    fn idle_has_no_phase_and_no_notification() {
        let state = PersistedState::idle("boot-a", Config::default());
        assert_eq!(state.state, State::Idle);
        assert_eq!(state.phase_started_boottime_ms, 0);
        assert_eq!(state.duration_ms, 0);
        assert_eq!(state.break_id, 0);
        assert!(!state.overtime_notified);
    }

    #[test]
    fn unknown_state_name_is_rejected() {
        let raw = EXAMPLE.replace("FocusRunning", "Running");
        assert!(matches!(
            PersistedState::from_json_str(&raw),
            Err(PersistError::Malformed(_))
        ));
    }

    #[test]
    fn unknown_field_is_rejected() {
        let raw = EXAMPLE.replace("\"break_id\": 3,", "\"break_id\": 3, \"surprise\": 1,");
        assert!(matches!(
            PersistedState::from_json_str(&raw),
            Err(PersistError::Malformed(_))
        ));
    }

    #[test]
    fn future_format_version_is_rejected() {
        let raw = EXAMPLE.replace("\"version\": 1,", "\"version\": 99,");
        assert!(matches!(
            PersistedState::from_json_str(&raw),
            Err(PersistError::UnsupportedVersion { found: 99, .. })
        ));
    }

    #[test]
    fn zero_duration_is_rejected() {
        assert_eq!(
            Config::new(0, 5),
            Err(ConfigError::ZeroDuration {
                field: "focus_minutes"
            })
        );
        assert_eq!(
            Config::new(25, 0),
            Err(ConfigError::ZeroDuration {
                field: "break_minutes"
            })
        );
        let raw = EXAMPLE.replace("\"break_minutes\": 5", "\"break_minutes\": 0");
        assert!(matches!(
            PersistedState::from_json_str(&raw),
            Err(PersistError::InvalidConfig(_))
        ));
    }

    #[test]
    fn phase_without_duration_is_rejected() {
        let raw = EXAMPLE.replace("\"duration_ms\": 1500000", "\"duration_ms\": 0");
        assert!(matches!(
            PersistedState::from_json_str(&raw),
            Err(PersistError::Incoherent { .. })
        ));
    }

    #[test]
    fn break_phase_without_break_id_is_rejected() {
        let raw = EXAMPLE
            .replace("FocusRunning", "BreakRunning")
            .replace("\"break_id\": 3", "\"break_id\": 0");
        assert!(matches!(
            PersistedState::from_json_str(&raw),
            Err(PersistError::Incoherent { .. })
        ));
    }

    #[test]
    fn idle_tolerates_stale_phase_fields_but_a_running_phase_does_not() {
        // Stale timestamps in Idle are harmless (they are ignored) and must not cost
        // the user their configuration; the loader normalizes them.
        let raw = EXAMPLE
            .replace("FocusRunning", "Idle")
            .replace("\"phase_started_boottime_ms\": 5234567", "\"phase_started_boottime_ms\": 0")
            .replace("\"duration_ms\": 1500000", "\"duration_ms\": 0");
        assert!(PersistedState::from_json_str(&raw).is_ok());

        let raw = EXAMPLE.replace("\"duration_ms\": 1500000", "\"duration_ms\": 0");
        assert!(PersistedState::from_json_str(&raw).is_err());
    }

    #[test]
    fn durations_convert_from_whole_minutes() {
        let config = Config::new(25, 5).unwrap();
        assert_eq!(config.focus_duration_ms(), 25 * 60 * 1000);
        assert_eq!(config.break_duration_ms(), 5 * 60 * 1000);
        assert_eq!(Config::default().focus_minutes, DEFAULT_FOCUS_MINUTES);
        assert_eq!(Config::default().break_minutes, DEFAULT_BREAK_MINUTES);
    }
}
