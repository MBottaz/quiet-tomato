//! User configuration (ISC-25).
//!
//! The configuration lives in memory for as long as the daemon runs; it is not
//! persisted. Every daemon start begins with [`Config::default`] (30/5), and a
//! non-default duration lasts only for that session.

/// Default focus duration in minutes (ISC-25).
pub const DEFAULT_FOCUS_MINUTES: u32 = 30;
/// Default break duration in minutes (ISC-25).
pub const DEFAULT_BREAK_MINUTES: u32 = 5;

/// User configuration: whole minutes only (ISC-25).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
            return Err(ConfigError::ZeroDuration {
                field: "focus_minutes",
            });
        }
        if self.break_minutes < 1 {
            return Err(ConfigError::ZeroDuration {
                field: "break_minutes",
            });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_thirty_and_five() {
        let config = Config::default();
        assert_eq!(config.focus_minutes, DEFAULT_FOCUS_MINUTES);
        assert_eq!(config.break_minutes, DEFAULT_BREAK_MINUTES);
        assert_eq!((config.focus_minutes, config.break_minutes), (30, 5));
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
    }

    #[test]
    fn durations_convert_from_whole_minutes() {
        let config = Config::new(30, 5).unwrap();
        assert_eq!(config.focus_duration_ms(), 30 * 60 * 1000);
        assert_eq!(config.break_duration_ms(), 5 * 60 * 1000);
    }
}
