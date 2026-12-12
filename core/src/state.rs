//! The timer state vocabulary.
//!
//! These five names are the single shared vocabulary between the Rust core,
//! the persisted JSON and the D-Bus API (see `dbus/org.quietclock.Core.xml`).
//! They must stay verbatim: `Idle`, `FocusRunning`, `FocusFinished`,
//! `BreakRunning`, `Overtime`.
//!
//! Phase 1 defines the names only; Phase 2 adds the transition logic in this module.

use serde::{Deserialize, Serialize};

/// State of the timer, as reported over D-Bus and stored in `state.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum State {
    /// No phase running; shows the configured focus duration and does not count (ISC-10).
    #[default]
    Idle,
    /// Focus countdown running (ISC-11).
    FocusRunning,
    /// Focus reached zero and waits indefinitely at `00:00` (ISC-12).
    FocusFinished,
    /// Break countdown running (ISC-14).
    BreakRunning,
    /// Break reached zero; counts up with seconds (ISC-15, ISC-17).
    Overtime,
}

impl State {
    /// Wire/storage spelling, identical to the Rust variant name.
    pub fn as_str(self) -> &'static str {
        match self {
            State::Idle => "Idle",
            State::FocusRunning => "FocusRunning",
            State::FocusFinished => "FocusFinished",
            State::BreakRunning => "BreakRunning",
            State::Overtime => "Overtime",
        }
    }

    /// True while a countdown is in progress (left click must be a no-op, ISC-8).
    pub fn is_counting_down(self) -> bool {
        matches!(self, State::FocusRunning | State::BreakRunning)
    }

    /// True while the phase has ended and the user has not acted yet.
    pub fn is_overtime(self) -> bool {
        matches!(self, State::Overtime)
    }
}

impl std::fmt::Display for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_the_shared_vocabulary() {
        let names = [
            State::Idle,
            State::FocusRunning,
            State::FocusFinished,
            State::BreakRunning,
            State::Overtime,
        ]
        .map(State::as_str);
        assert_eq!(
            names,
            [
                "Idle",
                "FocusRunning",
                "FocusFinished",
                "BreakRunning",
                "Overtime"
            ]
        );
    }

    #[test]
    fn serde_uses_the_same_names() {
        for state in [
            State::Idle,
            State::FocusRunning,
            State::FocusFinished,
            State::BreakRunning,
            State::Overtime,
        ] {
            let json = serde_json::to_string(&state).unwrap();
            assert_eq!(json, format!("\"{}\"", state.as_str()));
            assert_eq!(serde_json::from_str::<State>(&json).unwrap(), state);
        }
    }

    #[test]
    fn only_countdown_states_count() {
        assert!(State::FocusRunning.is_counting_down());
        assert!(State::BreakRunning.is_counting_down());
        assert!(!State::Idle.is_counting_down());
        assert!(!State::FocusFinished.is_counting_down());
        assert!(!State::Overtime.is_counting_down());
    }
}
