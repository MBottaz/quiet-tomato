//! Timer state vocabulary and state machine (Phase 2).
//!
//! These five names are the single shared vocabulary between the Rust core,
//! the persisted JSON and the D-Bus API (see `dbus/org.quietclock.Core.xml`).
//! They must stay verbatim: `Idle`, `FocusRunning`, `FocusFinished`,
//! `BreakRunning`, `Overtime`.
//!
//! [`Core`] is the pure state machine: it holds the state, the phase timestamps,
//! the duration snapshot and the config, and it takes its time from an injected
//! [`Clock`]. Everything time-dependent is *derived* from the stored timestamps
//! on every read (ISC-21), so a suspend, a clock jump while the daemon was down,
//! or a missed timer tick cannot drift the timer.

use serde::{Deserialize, Serialize};

use crate::clock::Clock;
use crate::display::{blink_hz, format_display, DisplayInput};
use crate::persist::{Config, ConfigError, PersistedState, FORMAT_VERSION};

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

/// Result of materializing a time-driven transition in [`Core::advance`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    /// Nothing changed.
    None,
    /// Focus reached zero and now waits at `00:00` (ISC-12).
    FocusFinished,
    /// Break reached zero and overtime began (ISC-15, ISC-17).
    OvertimeEntered {
        /// The break this overtime belongs to.
        break_id: u64,
        /// True only the first time this break enters overtime. When set, the caller
        /// must persist `overtime_notified` *before* emitting `BreakEnded` (ISC-16).
        first_time: bool,
    },
}

impl Transition {
    /// True for anything except [`Transition::None`].
    pub fn is_change(self) -> bool {
        !matches!(self, Transition::None)
    }
}

/// Everything one `GetState` call or `StateChanged` signal needs, derived at a
/// single instant so the extension never has to compute time itself.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    /// State derived from the timestamps at that instant.
    pub state: State,
    /// Top-bar text at that instant, e.g. `00:25`, `05:00`, `+02:13`.
    pub display: String,
    /// Overtime blink rate in hertz; `0.0` outside overtime (ISC-19).
    pub blink_hz: f64,
}

/// The pure timer state machine.
///
/// `C` is the injected clock: [`crate::clock::BoottimeClock`] in production, a
/// [`crate::clock::FakeClock`] in unit tests. No files, D-Bus or GNOME here — the
/// daemon layer owns persistence and transport.
///
/// Command semantics (surfaced over D-Bus in Phase 4):
/// - `StartFocus`: from `Idle`, `FocusFinished` or `Overtime`; no-op while focus or
///   break counts down (ISC-8).
/// - `StartBreak`: from `FocusFinished` only; no-op elsewhere.
/// - `EndBreak`: from `BreakRunning` or `Overtime`, equivalent to starting focus;
///   no-op elsewhere.
///
/// Commands decide on the *derived* state at the clock's current time, so they do
/// the right thing even if the 1 s evaluation loop has not run since the phase
/// ended.
#[derive(Debug)]
pub struct Core<C: Clock> {
    clock: C,
    state: State,
    phase_started_boottime_ms: u64,
    duration_ms: u64,
    break_id: u64,
    overtime_notified: bool,
    config: Config,
}

impl<C: Clock> Core<C> {
    /// Fresh, idle machine using `clock` for all time reads.
    pub fn new(config: Config, clock: C) -> Self {
        Self {
            clock,
            state: State::Idle,
            phase_started_boottime_ms: 0,
            duration_ms: 0,
            break_id: 0,
            overtime_notified: false,
            config,
        }
    }

    /// Rebuilds the machine from a persisted record.
    ///
    /// No boot-identity check happens here: Phase 3 compares `boot_id` and calls
    /// this only when the timestamps still belong to the running boot (ISC-24).
    pub fn from_persisted(persisted: PersistedState, clock: C) -> Self {
        Self {
            clock,
            state: persisted.state,
            phase_started_boottime_ms: persisted.phase_started_boottime_ms,
            duration_ms: persisted.duration_ms,
            break_id: persisted.break_id,
            overtime_notified: persisted.overtime_notified,
            config: persisted.config,
        }
    }

    /// Current fields as a persistable record. The caller supplies the boot id.
    pub fn to_persisted(&self, boot_id: impl Into<String>) -> PersistedState {
        PersistedState {
            version: FORMAT_VERSION,
            boot_id: boot_id.into(),
            state: self.state,
            phase_started_boottime_ms: self.phase_started_boottime_ms,
            duration_ms: self.duration_ms,
            break_id: self.break_id,
            overtime_notified: self.overtime_notified,
            config: self.config,
        }
    }

    /// Current time from the injected clock, in milliseconds since boot.
    pub fn now(&self) -> u64 {
        self.clock.now_boottime_ms()
    }

    /// User configuration currently in effect for *future* phases.
    pub fn config(&self) -> Config {
        self.config
    }

    /// State as last materialized by a command or [`Core::advance`].
    /// Use [`Core::state_at`] or [`Core::state_now`] for the derived state.
    pub fn stored_state(&self) -> State {
        self.state
    }

    /// Timestamp of the current phase, `CLOCK_BOOTTIME` milliseconds (0 in Idle).
    pub fn phase_started_boottime_ms(&self) -> u64 {
        self.phase_started_boottime_ms
    }

    /// Duration snapshot of the current phase (0 in Idle).
    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }

    /// Identifier of the current/last break; incremented when a break starts.
    pub fn break_id(&self) -> u64 {
        self.break_id
    }

    /// Whether the break-end notification was already claimed for this break.
    pub fn overtime_notified(&self) -> bool {
        self.overtime_notified
    }

    /// Derives the state at `now_ms` without mutating anything.
    ///
    /// `FocusRunning` whose time has passed is `FocusFinished`; `BreakRunning`
    /// whose time has passed is `Overtime`. Everything else is itself.
    pub fn state_at(&self, now_ms: u64) -> State {
        match self.state {
            State::FocusRunning if self.phase_ended_at(now_ms) => State::FocusFinished,
            State::BreakRunning if self.phase_ended_at(now_ms) => State::Overtime,
            state => state,
        }
    }

    /// Derived state at the injected clock's current time.
    pub fn state_now(&self) -> State {
        self.state_at(self.now())
    }

    /// Display input for the given instant, mirroring the derived state.
    pub fn timing_at(&self, now_ms: u64) -> DisplayInput {
        match self.state_at(now_ms) {
            State::Idle => DisplayInput::Idle {
                focus_duration_ms: self.config.focus_duration_ms(),
            },
            State::FocusRunning => DisplayInput::FocusRunning {
                started_ms: self.phase_started_boottime_ms,
                duration_ms: self.duration_ms,
            },
            State::FocusFinished => DisplayInput::FocusFinished,
            State::BreakRunning => DisplayInput::BreakRunning {
                started_ms: self.phase_started_boottime_ms,
                duration_ms: self.duration_ms,
            },
            State::Overtime => DisplayInput::Overtime {
                started_ms: self.phase_started_boottime_ms,
                duration_ms: self.duration_ms,
            },
        }
    }

    /// Top-bar text at `now_ms`.
    pub fn display_at(&self, now_ms: u64) -> String {
        format_display(self.timing_at(now_ms), now_ms)
    }

    /// Overtime blink rate at `now_ms` (0.0 outside overtime).
    pub fn blink_hz_at(&self, now_ms: u64) -> f64 {
        blink_hz(self.timing_at(now_ms), now_ms)
    }

    /// State, display and blink rate at `now_ms`.
    pub fn view_at(&self, now_ms: u64) -> View {
        let state = self.state_at(now_ms);
        let input = self.timing_at(now_ms);
        View {
            state,
            display: format_display(input, now_ms),
            blink_hz: blink_hz(input, now_ms),
        }
    }

    /// State, display and blink rate at the injected clock's current time.
    pub fn view(&self) -> View {
        self.view_at(self.now())
    }

    /// Materializes any time-driven transition into the stored state at `now_ms`.
    ///
    /// This is what the daemon's 1 s loop calls. The display already derives the
    /// same values without this call; advancing matters for persistence and for
    /// emitting `BreakEnded` exactly once (the caller must save `overtime_notified`
    /// before emitting when `first_time` is true).
    pub fn advance(&mut self, now_ms: u64) -> Transition {
        match self.state {
            State::FocusRunning if self.phase_ended_at(now_ms) => {
                self.state = State::FocusFinished;
                Transition::FocusFinished
            }
            State::BreakRunning if self.phase_ended_at(now_ms) => {
                self.state = State::Overtime;
                let first_time = !self.overtime_notified;
                self.overtime_notified = true;
                Transition::OvertimeEntered {
                    break_id: self.break_id,
                    first_time,
                }
            }
            _ => Transition::None,
        }
    }

    /// [`Core::advance`] at the injected clock's current time.
    pub fn advance_now(&mut self) -> Transition {
        let now = self.now();
        self.advance(now)
    }

    /// Starts a focus phase from `Idle`, `FocusFinished` or `Overtime`.
    /// No-op (returns the current state) while focus or break counts down (ISC-8).
    pub fn start_focus(&mut self) -> State {
        let now = self.now();
        match self.state_at(now) {
            State::Idle | State::FocusFinished | State::Overtime => self.begin_focus(now),
            State::FocusRunning | State::BreakRunning => {}
        }
        self.state_at(now)
    }

    /// Starts a break phase from `FocusFinished`; no-op in every other state.
    pub fn start_break(&mut self) -> State {
        let now = self.now();
        if self.state_at(now) == State::FocusFinished {
            self.state = State::BreakRunning;
            self.phase_started_boottime_ms = now;
            self.duration_ms = self.config.break_duration_ms();
            self.break_id = self.break_id.saturating_add(1);
            self.overtime_notified = false;
        }
        self.state_at(now)
    }

    /// Ends a break by starting focus (ISC-9 "End break"); no-op outside
    /// `BreakRunning`/`Overtime`. Equivalent to focus for those two states.
    pub fn end_break(&mut self) -> State {
        let now = self.now();
        match self.state_at(now) {
            State::BreakRunning | State::Overtime => self.begin_focus(now),
            _ => {}
        }
        self.state_at(now)
    }

    /// Discards the current phase and returns to `Idle` (Settings "Reset timer").
    ///
    /// Idle shows the configured focus duration again and does not count; a later
    /// click starts a fresh focus (ISC-10). `break_id` is deliberately left alone:
    /// it only ever increases, so an already-notified break can never be reused by
    /// a future one (ISC-16).
    pub fn reset(&mut self) -> State {
        self.state = State::Idle;
        self.phase_started_boottime_ms = 0;
        self.duration_ms = 0;
        self.overtime_notified = false;
        State::Idle
    }

    /// Replaces the config for future phases.
    ///
    /// A phase already running keeps its `duration_ms` snapshot; the new durations
    /// apply from the next phase (ISA Decision 2026-12-12). In `Idle` the shown
    /// focus duration changes immediately.
    pub fn set_config(&mut self, config: Config) -> Result<(), ConfigError> {
        config.validate()?;
        self.config = config;
        Ok(())
    }

    /// True when the current phase's duration has fully elapsed at `now_ms`.
    fn phase_ended_at(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.phase_started_boottime_ms) >= self.duration_ms
    }

    /// Starts a focus phase at `now_ms` with a fresh duration snapshot.
    fn begin_focus(&mut self, now_ms: u64) {
        self.state = State::FocusRunning;
        self.phase_started_boottime_ms = now_ms;
        self.duration_ms = self.config.focus_duration_ms();
        self.overtime_notified = false;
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

    use crate::clock::FakeClock;
    use crate::persist::{Config, ConfigError};

    const SEC: u64 = 1_000;
    const MIN: u64 = 60 * SEC;
    const HOUR: u64 = 60 * MIN;
    /// Arbitrary boottime, so tests also prove timestamps need no epoch.
    const BOOT: u64 = 1_234_567;

    fn config() -> Config {
        Config::new(25, 5).unwrap()
    }

    fn new_core(clock: &FakeClock) -> Core<&FakeClock> {
        Core::new(config(), clock)
    }

    #[test]
    fn reset_returns_any_phase_to_idle_and_keeps_break_ids_monotonic() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);

        core.start_focus();
        clock.advance_ms(25 * MIN);
        core.start_break();
        clock.advance_ms(5 * MIN + SEC);
        let break_id = core.break_id();
        assert_eq!(core.state_now(), State::Overtime);
        assert_eq!(
            core.advance_now(),
            Transition::OvertimeEntered {
                break_id,
                first_time: true,
            }
        );
        assert!(core.overtime_notified());

        assert_eq!(core.reset(), State::Idle);
        assert_eq!(core.state_now(), State::Idle);
        assert_eq!(core.phase_started_boottime_ms(), 0);
        assert_eq!(core.duration_ms(), 0);
        assert!(!core.overtime_notified());
        assert_eq!(core.break_id(), break_id, "ids never go backwards");
        assert_eq!(core.view().display, "00:25");
        assert_eq!(core.view().blink_hz, 0.0);

        // And from Idle, reset is a no-op that keeps the clock free of phases.
        clock.advance_ms(48 * HOUR);
        assert_eq!(core.reset(), State::Idle);
        assert_eq!(core.view().display, "00:25");
    }

    #[test]
    fn isc10_idle_shows_focus_duration_and_does_not_count() {
        let clock = FakeClock::new(BOOT);
        let core = new_core(&clock);
        assert_eq!(core.state_now(), State::Idle);
        assert_eq!(core.stored_state(), State::Idle);

        let view = core.view();
        assert_eq!(view.display, "00:25");
        assert_eq!(view.blink_hz, 0.0);

        clock.advance_ms(48 * HOUR);
        assert_eq!(core.state_now(), State::Idle);
        assert_eq!(core.stored_state(), State::Idle);
        assert_eq!(core.view().display, "00:25");
    }

    #[test]
    fn isc11_starting_focus_counts_down() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);

        assert_eq!(core.start_focus(), State::FocusRunning);
        assert_eq!(core.stored_state(), State::FocusRunning);
        assert_eq!(core.phase_started_boottime_ms(), BOOT);
        assert_eq!(core.duration_ms(), 25 * MIN);
        assert_eq!(core.view().display, "00:25");

        clock.advance_ms(SEC);
        assert_eq!(core.view().display, "00:25"); // still rounds up
        clock.advance_ms(5 * MIN);
        // 19:59 remaining still rounds up to 20.
        assert_eq!(core.view().display, "00:20");
        assert_eq!(core.view().state, State::FocusRunning);
    }

    #[test]
    fn isc12_focus_finishes_at_zero_and_waits_forever() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);
        core.start_focus();
        clock.advance_ms(25 * MIN);

        // Derived immediately from the timestamps, before any tick/advance runs.
        assert_eq!(core.state_now(), State::FocusFinished);
        assert_eq!(core.view().display, "00:00");
        assert_eq!(core.view().blink_hz, 0.0);

        assert_eq!(core.advance_now(), Transition::FocusFinished);
        assert_eq!(core.stored_state(), State::FocusFinished);
        assert_eq!(core.advance_now(), Transition::None);

        clock.advance_ms(100 * HOUR);
        assert_eq!(core.state_now(), State::FocusFinished);
        assert_eq!(core.view().display, "00:00");
    }

    #[test]
    fn isc14_starting_a_break_counts_down() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);
        core.start_focus();
        clock.advance_ms(25 * MIN);

        assert_eq!(core.start_break(), State::BreakRunning);
        assert_eq!(core.duration_ms(), 5 * MIN);
        assert_eq!(core.break_id(), 1);
        assert_eq!(core.view().display, "05:00");

        clock.advance_ms(MIN);
        assert_eq!(core.view().display, "04:00");
        clock.advance_ms(4 * MIN - SEC);
        assert_eq!(core.view().display, "00:01");
        assert_eq!(core.view().state, State::BreakRunning);
    }

    #[test]
    fn isc15_break_becomes_overtime_at_zero() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);
        core.start_focus();
        clock.advance_ms(25 * MIN);
        core.start_break();
        clock.advance_ms(5 * MIN);

        assert_eq!(core.state_now(), State::Overtime);
        assert_eq!(core.view().display, "+00:00");
        assert_eq!(core.view().blink_hz, 0.5);
        assert_eq!(
            core.advance_now(),
            Transition::OvertimeEntered {
                break_id: 1,
                first_time: true,
            }
        );
        assert!(core.overtime_notified());
        assert_eq!(core.advance_now(), Transition::None);

        clock.advance_ms(SEC);
        assert_eq!(core.view().display, "+00:01");
        clock.advance_ms(4_502 * SEC);
        assert_eq!(core.view().display, "+75:03");
    }

    #[test]
    fn one_click_per_transition_runs_a_full_cycle() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);

        assert_eq!(core.start_focus(), State::FocusRunning);
        clock.advance_ms(25 * MIN);
        assert_eq!(core.state_now(), State::FocusFinished);
        assert_eq!(core.start_break(), State::BreakRunning);
        clock.advance_ms(5 * MIN);
        assert_eq!(core.state_now(), State::Overtime);
        assert_eq!(core.start_focus(), State::FocusRunning);
        assert_eq!(core.view().display, "00:25");
        assert_eq!(core.view().blink_hz, 0.0);
        assert_eq!(core.break_id(), 1, "focus does not start a new break");
    }

    #[test]
    fn redundant_or_mistimed_commands_are_noops() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);

        // Idle only accepts StartFocus.
        assert_eq!(core.start_break(), State::Idle);
        assert_eq!(core.end_break(), State::Idle);
        assert_eq!(core.stored_state(), State::Idle);

        assert_eq!(core.start_focus(), State::FocusRunning);
        let started = core.phase_started_boottime_ms();
        let duration = core.duration_ms();
        assert_eq!(core.start_focus(), State::FocusRunning);
        assert_eq!(core.phase_started_boottime_ms(), started);
        assert_eq!(core.duration_ms(), duration);
        assert_eq!(core.start_break(), State::FocusRunning);
        assert_eq!(core.break_id(), 0);
        assert_eq!(core.end_break(), State::FocusRunning);
        assert_eq!(core.phase_started_boottime_ms(), started);

        // During the break, clicking focus or break again does nothing (ISC-8).
        clock.advance_ms(25 * MIN);
        assert_eq!(core.start_break(), State::BreakRunning);
        assert_eq!(core.break_id(), 1);
        assert_eq!(core.start_break(), State::BreakRunning);
        assert_eq!(core.break_id(), 1);
        assert_eq!(core.start_focus(), State::BreakRunning);
        // EndBreak is the way out of a break.
        assert_eq!(core.end_break(), State::FocusRunning);
        assert_eq!(core.duration_ms(), 25 * MIN);
    }

    #[test]
    fn end_break_starts_focus_from_break_and_overtime_only() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);

        // From FocusFinished the action is StartBreak, not EndBreak.
        core.start_focus();
        clock.advance_ms(25 * MIN);
        assert_eq!(core.end_break(), State::FocusFinished);
        assert_eq!(core.break_id(), 0);

        // From BreakRunning.
        assert_eq!(core.start_break(), State::BreakRunning);
        clock.advance_ms(MIN);
        assert_eq!(core.end_break(), State::FocusRunning);
        assert_eq!(core.view().display, "00:25");

        // From Overtime.
        clock.advance_ms(25 * MIN);
        assert_eq!(core.start_break(), State::BreakRunning);
        clock.advance_ms(5 * MIN);
        assert_eq!(core.state_now(), State::Overtime);
        assert_eq!(core.end_break(), State::FocusRunning);
        assert_eq!(core.break_id(), 2);
    }

    #[test]
    fn isc21_every_value_is_derived_from_stored_timestamps() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);
        core.start_focus();

        // No tick or advance at all: one jump far past the end.
        clock.set_ms(BOOT + 10 * HOUR);
        assert_eq!(core.state_now(), State::FocusFinished);
        assert_eq!(core.view().display, "00:00");

        // Same for a break that ended hours ago (no hour field in overtime).
        clock.set_ms(BOOT + 25 * MIN);
        assert_eq!(core.start_break(), State::BreakRunning);
        clock.set_ms(BOOT + 25 * MIN + 10 * HOUR);
        assert_eq!(core.state_now(), State::Overtime);
        // 10 h since break start minus its 5 min duration.
        assert_eq!(core.view().display, "+595:00");
        assert_eq!(core.view().blink_hz, 2.0);
    }

    #[test]
    fn isc21_jumping_the_clock_matches_stepping_it() {
        // Focus: stepping second by second must equal one big jump.
        let stepped_clock = FakeClock::new(BOOT);
        let jumped_clock = FakeClock::new(BOOT);
        let mut stepped = new_core(&stepped_clock);
        let mut jumped = new_core(&jumped_clock);
        stepped.start_focus();
        jumped.start_focus();

        for _ in 0..25 * 60 {
            stepped_clock.advance_ms(SEC);
            stepped.advance_now();
        }
        jumped_clock.advance_ms(25 * MIN);

        assert_eq!(stepped.view(), jumped.view());
        assert_eq!(stepped.state_now(), jumped.state_now());
        assert_eq!(stepped.view().display, "00:00");

        // Overtime: same comparison across the break-end boundary.
        let persisted = jumped.to_persisted("boot");
        let stepped_clock = FakeClock::new(BOOT + 25 * MIN);
        let jumped_clock = FakeClock::new(BOOT + 25 * MIN);
        let mut stepped = Core::from_persisted(persisted.clone(), &stepped_clock);
        let mut jumped = Core::from_persisted(persisted, &jumped_clock);
        assert_eq!(stepped.start_break(), State::BreakRunning);
        assert_eq!(jumped.start_break(), State::BreakRunning);

        for _ in 0..5 * 60 + 20 {
            stepped_clock.advance_ms(SEC);
            stepped.advance_now();
        }
        jumped_clock.advance_ms((5 * 60 + 20) * SEC);

        assert_eq!(stepped.view(), jumped.view());
        assert_eq!(stepped.view().display, "+00:20");
        assert_eq!(stepped.state_now(), State::Overtime);
        assert_eq!(jumped.state_now(), State::Overtime);
    }

    #[test]
    fn overtime_notification_is_claimed_once_and_survives_a_reload() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);
        core.start_focus();
        clock.advance_ms(25 * MIN);
        core.start_break();
        clock.advance_ms(5 * MIN);

        assert_eq!(
            core.advance_now(),
            Transition::OvertimeEntered {
                break_id: 1,
                first_time: true,
            }
        );
        assert!(core.overtime_notified());

        let mut reloaded = Core::from_persisted(core.to_persisted("boot"), &clock);
        assert_eq!(reloaded.state_now(), State::Overtime);
        assert!(reloaded.overtime_notified());
        assert_eq!(reloaded.advance_now(), Transition::None);
        clock.advance_ms(5 * MIN);
        assert_eq!(reloaded.advance_now(), Transition::None);
    }

    #[test]
    fn config_change_mid_phase_applies_from_the_next_phase() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);
        core.start_focus();
        clock.advance_ms(10 * MIN);

        core.set_config(Config::new(50, 10).unwrap()).unwrap();
        assert_eq!(core.view().display, "00:15", "still the 25-min snapshot");
        assert_eq!(core.duration_ms(), 25 * MIN);

        clock.advance_ms(15 * MIN);
        assert_eq!(core.advance_now(), Transition::FocusFinished);
        assert_eq!(core.start_break(), State::BreakRunning);
        assert_eq!(core.duration_ms(), 10 * MIN);
        assert_eq!(core.view().display, "10:00");

        core.end_break();
        assert_eq!(core.duration_ms(), 50 * MIN);
        assert_eq!(core.view().display, "00:50");
    }

    #[test]
    fn config_change_while_idle_updates_the_shown_duration() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);
        assert_eq!(core.view().display, "00:25");
        core.set_config(Config::new(90, 20).unwrap()).unwrap();
        assert_eq!(core.view().display, "01:30");
    }

    #[test]
    fn invalid_config_is_rejected_and_changes_nothing() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);
        let bad = Config {
            focus_minutes: 0,
            break_minutes: 5,
        };
        assert_eq!(
            core.set_config(bad),
            Err(ConfigError::ZeroDuration {
                field: "focus_minutes"
            })
        );
        assert_eq!(core.config(), config());
    }

    #[test]
    fn persisted_round_trip_preserves_the_running_phase() {
        let clock = FakeClock::new(BOOT);
        let mut core = new_core(&clock);
        core.start_focus();
        clock.advance_ms(3 * MIN);

        let persisted = core.to_persisted("boot-x");
        assert_eq!(persisted.state, State::FocusRunning);
        assert_eq!(persisted.phase_started_boottime_ms, BOOT);
        assert_eq!(persisted.duration_ms, 25 * MIN);
        assert_eq!(persisted.config, config());

        let restored = Core::from_persisted(persisted, &clock);
        assert_eq!(restored.view(), core.view());
        assert_eq!(restored.break_id(), core.break_id());
        assert_eq!(restored.overtime_notified(), core.overtime_notified());
    }
}
