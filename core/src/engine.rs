//! Persistence-aware facade over [`Core`] for the daemon (Phase 3).
//!
//! [`Engine`] is the only place that combines three things the pure state machine
//! deliberately does not know about:
//!
//! - loading `state.json` and applying the reboot rule ([`crate::boot`]),
//! - writing it back atomically ([`crate::storage`]) whenever a command or a
//!   time-driven transition changes a persisted field,
//! - remembering the boot identity that goes into every written record.
//!
//! Persistence is synchronous *before* the caller acts on a transition, which is
//! what Phase 4 needs: when `advance()` reports `OvertimeEntered { first_time: true }`
//! the `overtime_notified` flag is already on disk, so `BreakEnded` can be emitted
//! without risking a duplicate after a restart (ISC-16).
//!
//! Write failures never take the daemon down: they are recorded as [`Notice`]s and
//! the next save retries the full record (which is always derived from memory, so a
//! failed write cannot corrupt the timer).

use crate::boot;
use crate::clock::Clock;
use crate::persist::{Config, ConfigError, PersistedState};
use crate::state::{Core, State, Transition, View};
use crate::storage::{LoadNotice, StateStore};

/// Something worth telling the user (the daemon prints these on stderr).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// No state file existed: first run, written with the default config.
    FirstRun,
    /// The file could not be read; running Idle with defaults.
    StateUnreadable(String),
    /// The file was rejected (malformed, unknown field/state, bad version/config,
    /// incoherent phase fields); running Idle with defaults.
    StateRejected(String),
    /// A persisted phase belonged to a previous boot and was discarded (ISC-24).
    RebootReset,
    /// The running boot identity could not be read, so a stored phase is dropped.
    BootIdUnknown,
    /// Writing `state.json` failed; the timer keeps running from memory.
    SaveFailed(String),
}

impl std::fmt::Display for Notice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Notice::FirstRun => write!(f, "no saved state yet, wrote defaults"),
            Notice::StateUnreadable(reason) => {
                write!(f, "state file unreadable ({reason}), using defaults")
            }
            Notice::StateRejected(reason) => {
                write!(f, "state file rejected ({reason}), using defaults")
            }
            Notice::RebootReset => write!(f, "reboot detected, starting idle"),
            Notice::BootIdUnknown => {
                write!(f, "boot identity unavailable, discarding any saved phase")
            }
            Notice::SaveFailed(reason) => write!(f, "could not save state: {reason}"),
        }
    }
}

impl From<LoadNotice> for Notice {
    fn from(notice: LoadNotice) -> Self {
        match notice {
            LoadNotice::Missing => Notice::FirstRun,
            LoadNotice::Unreadable(reason) => Notice::StateUnreadable(reason),
            LoadNotice::Rejected(reason) => Notice::StateRejected(reason),
        }
    }
}

/// The daemon's state machine plus its on-disk home.
#[derive(Debug)]
pub struct Engine<C: Clock> {
    store: StateStore,
    core: Core<C>,
    boot_id: String,
    notices: Vec<Notice>,
    /// Break whose overtime began during `open` (a phase that ended while the
    /// daemon was down) and whose `BreakEnded` is still owed to a D-Bus client.
    startup_notification: Option<u64>,
}

impl<C: Clock> Engine<C> {
    /// Loads the stored record, applies the reboot rule and writes the normalized
    /// record back once, so the file matches memory from the first second.
    ///
    /// A phase that ended while the daemon was down is materialized here
    /// (`FocusRunning` → `FocusFinished`, `BreakRunning` → `Overtime`): persistence
    /// rules say such a phase advances normally instead of restarting.
    pub fn open(store: StateStore, clock: C) -> Self {
        Self::open_with_boot_id(store, clock, boot::current_boot_id())
    }

    /// [`Engine::open`] with the running boot identity injected, so the reboot rule
    /// is testable without procfs. `None` means "cannot identify this boot".
    pub(crate) fn open_with_boot_id(
        store: StateStore,
        clock: C,
        running_boot_id: Option<String>,
    ) -> Self {
        let mut notices = Vec::new();

        let loaded = store.load();
        if let Some(notice) = loaded.notice {
            notices.push(Notice::from(notice));
        }

        if running_boot_id.is_none() {
            notices.push(Notice::BootIdUnknown);
        }

        let reconciliation = boot::reconcile(loaded.state, running_boot_id.as_deref());
        if reconciliation.reset {
            notices.push(Notice::RebootReset);
        }

        let boot_id = reconciliation.state.boot_id.clone();
        let mut engine = Self {
            store,
            core: Core::from_persisted(reconciliation.state, clock),
            boot_id,
            notices,
            startup_notification: None,
        };
        // A phase that ended while the daemon was down advances here. When that
        // transition enters overtime for the first time, the notification is owed
        // even though the D-Bus service does not exist yet; Phase 4 collects it
        // through [`Engine::take_startup_notification`]. `advance_now` persists the
        // claimed flag first, so emitting it later cannot duplicate (ISC-16).
        if let Transition::OvertimeEntered {
            break_id,
            first_time: true,
        } = engine.core.advance_now()
        {
            engine.startup_notification = Some(break_id);
        }
        engine.save();
        engine
    }

    /// Break whose overtime began during [`Engine::open`], if its one allowed
    /// notification has not been emitted yet (ISC-16). `None` after the first call.
    pub fn take_startup_notification(&mut self) -> Option<u64> {
        self.startup_notification.take()
    }

    /// State machine view (derived state, display text, blink rate) right now.
    pub fn view(&self) -> View {
        self.core.view()
    }

    /// Configuration in effect for future phases.
    pub fn config(&self) -> Config {
        self.core.config()
    }

    /// Read-only access to the pure core (Phase 4 exposes this over D-Bus).
    pub fn core(&self) -> &Core<C> {
        &self.core
    }

    /// The store this engine writes to.
    pub fn store(&self) -> &StateStore {
        &self.store
    }

    /// Boot identity written into every record.
    pub fn boot_id(&self) -> &str {
        &self.boot_id
    }

    /// Drains pending notices (startup warnings and save failures) for logging.
    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    /// Materializes a time-driven transition and persists it if anything changed.
    pub fn advance(&mut self) -> Transition {
        let before = self.snapshot();
        let transition = self.core.advance_now();
        if transition.is_change() {
            self.persist_if_changed(&before);
        }
        transition
    }

    /// Starts focus from Idle/FocusFinished/Overtime; persists on change.
    pub fn start_focus(&mut self) -> State {
        let before = self.snapshot();
        let state = self.core.start_focus();
        self.persist_if_changed(&before);
        state
    }

    /// Starts a break from FocusFinished; persists on change.
    pub fn start_break(&mut self) -> State {
        let before = self.snapshot();
        let state = self.core.start_break();
        self.persist_if_changed(&before);
        state
    }

    /// Ends a break (starts focus) from BreakRunning/Overtime; persists on change.
    pub fn end_break(&mut self) -> State {
        let before = self.snapshot();
        let state = self.core.end_break();
        self.persist_if_changed(&before);
        state
    }

    /// Discards the current phase and returns to Idle (Settings "Reset timer").
    pub fn reset(&mut self) -> State {
        let before = self.snapshot();
        let state = self.core.reset();
        self.persist_if_changed(&before);
        state
    }

    /// Applies a new config for future phases and persists it (ISC-25).
    pub fn set_config(&mut self, config: Config) -> Result<(), ConfigError> {
        let before = self.snapshot();
        self.core.set_config(config)?;
        self.persist_if_changed(&before);
        Ok(())
    }

    /// The record memory currently describes.
    pub fn snapshot(&self) -> PersistedState {
        self.core.to_persisted(self.boot_id.as_str())
    }

    /// Writes the current snapshot unconditionally (startup, explicit flush).
    fn save(&mut self) {
        let snapshot = self.snapshot();
        if let Err(err) = self.store.save(&snapshot) {
            self.notices.push(Notice::SaveFailed(err.to_string()));
        }
    }

    /// Saves only when a persisted field actually changed, so a redundant click or
    /// a tick that changes nothing never touches the disk.
    fn persist_if_changed(&mut self, before: &PersistedState) {
        if &self.snapshot() != before {
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::persist::FORMAT_VERSION;
    use crate::test_support::TempDir;

    const SEC: u64 = 1_000;
    const MIN: u64 = 60 * SEC;
    const BOOT: u64 = 5_000_000;
    const BOOT_ID: &str = "test-boot";

    fn config() -> Config {
        Config::new(25, 5).unwrap()
    }

    fn store(temp: &TempDir) -> StateStore {
        StateStore::new(temp.path())
    }

    fn boot_id() -> Option<String> {
        Some(BOOT_ID.to_owned())
    }

    fn open<'a>(store: &StateStore, clock: &'a FakeClock) -> Engine<&'a FakeClock> {
        Engine::open_with_boot_id(store.clone(), clock, boot_id())
    }

    fn persisted_focus(boot_id: &str, started_ms: u64) -> PersistedState {
        PersistedState {
            version: FORMAT_VERSION,
            boot_id: boot_id.into(),
            state: State::FocusRunning,
            phase_started_boottime_ms: started_ms,
            duration_ms: 25 * MIN,
            break_id: 0,
            overtime_notified: false,
            config: config(),
        }
    }

    #[test]
    fn isc25_first_run_creates_the_file_with_defaults() {
        let temp = TempDir::new("engine-first-run");
        let store = store(&temp);
        let clock = FakeClock::new(BOOT);

        let mut engine = open(&store, &clock);

        assert_eq!(engine.view().state, State::Idle);
        assert_eq!(engine.view().display, "00:25");
        assert_eq!(engine.config(), Config::default());
        assert_eq!(engine.take_notices(), vec![Notice::FirstRun]);
        assert!(store.state_path().is_file());
        let persisted = store.load().state;
        assert_eq!(persisted.boot_id, BOOT_ID);
        assert_eq!(persisted.config, Config::default());
    }

    #[test]
    fn isc23_focus_survives_a_restart_with_the_same_remaining_time() {
        let temp = TempDir::new("engine-restart-focus");
        let store = store(&temp);
        let clock = FakeClock::new(BOOT);

        let mut engine = open(&store, &clock);
        assert_eq!(engine.start_focus(), State::FocusRunning);
        clock.advance_ms(10 * MIN);
        assert_eq!(engine.view().display, "00:15");
        let started = engine.core().phase_started_boottime_ms();
        drop(engine);

        // "Restart": a fresh engine, same store and clock.
        let engine = open(&store, &clock);
        assert_eq!(engine.view().state, State::FocusRunning);
        assert_eq!(engine.view().display, "00:15");
        assert_eq!(engine.core().phase_started_boottime_ms(), started);
        assert_eq!(engine.core().duration_ms(), 25 * MIN);
    }

    #[test]
    fn isc23_overtime_survives_a_restart_and_keeps_the_notified_flag() {
        let temp = TempDir::new("engine-restart-overtime");
        let store = store(&temp);
        let clock = FakeClock::new(BOOT);

        let mut engine = open(&store, &clock);
        engine.start_focus();
        clock.advance_ms(25 * MIN);
        assert_eq!(engine.start_break(), State::BreakRunning);
        clock.advance_ms(5 * MIN + 20 * SEC);
        assert_eq!(
            engine.advance(),
            Transition::OvertimeEntered {
                break_id: 1,
                first_time: true,
            }
        );
        // Persisted before the caller could emit anything (ISC-16 ordering rule).
        let on_disk = store.load().state;
        assert_eq!(on_disk, engine.snapshot());
        assert!(on_disk.overtime_notified);
        drop(engine);

        let mut engine = open(&store, &clock);
        assert_eq!(engine.view().state, State::Overtime);
        assert_eq!(engine.view().display, "+00:20");
        assert!(engine.core().overtime_notified());
        assert_eq!(engine.advance(), Transition::None);
        clock.advance_ms(5 * MIN);
        assert_eq!(engine.advance(), Transition::None, "no second notification");
    }

    #[test]
    fn reset_discards_the_phase_and_persists_idle() {
        let temp = TempDir::new("engine-reset");
        let store = store(&temp);
        let clock = FakeClock::new(BOOT);

        let mut engine = open(&store, &clock);
        engine.start_focus();
        clock.advance_ms(5 * MIN);

        assert_eq!(engine.reset(), State::Idle);
        assert_eq!(engine.view().display, "00:25");
        let on_disk = store.load().state;
        assert_eq!(on_disk.state, State::Idle);
        assert_eq!(on_disk.phase_started_boottime_ms, 0);
        assert_eq!(on_disk.duration_ms, 0);
        assert_eq!(on_disk.config, config());
        drop(engine);

        // A restart after the reset stays idle: no phase was left behind.
        let engine = open(&store, &clock);
        assert_eq!(engine.view().state, State::Idle);
        assert_eq!(engine.view().display, "00:25");
    }

    #[test]
    fn isc24_reboot_discards_the_phase_and_keeps_the_config() {
        let temp = TempDir::new("engine-reboot");
        let store = store(&temp);
        let clock = FakeClock::new(BOOT);

        let persisted = PersistedState {
            version: FORMAT_VERSION,
            boot_id: "previous-boot".into(),
            state: State::BreakRunning,
            phase_started_boottime_ms: BOOT - 10 * MIN,
            duration_ms: 5 * MIN,
            break_id: 2,
            overtime_notified: false,
            config: Config::new(50, 10).unwrap(),
        };
        store.save(&persisted).unwrap();

        let mut engine = open(&store, &clock);
        assert_eq!(engine.view().state, State::Idle);
        assert_eq!(engine.view().display, "00:50");
        assert!(engine.take_notices().contains(&Notice::RebootReset));

        let on_disk = store.load().state;
        assert_eq!(on_disk.state, State::Idle);
        assert_eq!(on_disk.phase_started_boottime_ms, 0);
        assert_eq!(on_disk.duration_ms, 0);
        assert_eq!(on_disk.break_id, 0);
        assert_eq!(on_disk.config, Config::new(50, 10).unwrap());
        assert_eq!(on_disk.boot_id, BOOT_ID);
    }

    #[test]
    fn isc25_config_round_trips_and_survives_a_restart() {
        let temp = TempDir::new("engine-config");
        let store = store(&temp);
        let clock = FakeClock::new(BOOT);

        let mut engine = open(&store, &clock);
        assert_eq!(engine.set_config(Config::new(90, 20).unwrap()), Ok(()));
        assert_eq!(engine.view().display, "01:30");
        assert_eq!(store.load().state.config, Config::new(90, 20).unwrap());
        drop(engine);

        let engine = open(&store, &clock);
        assert_eq!(engine.config(), Config::new(90, 20).unwrap());
        assert_eq!(engine.view().display, "01:30");
    }

    #[test]
    fn invalid_config_is_rejected_without_touching_the_file() {
        let temp = TempDir::new("engine-bad-config");
        let store = store(&temp);
        let clock = FakeClock::new(BOOT);

        let mut engine = open(&store, &clock);
        let before = engine.snapshot();
        assert!(engine
            .set_config(Config {
                focus_minutes: 0,
                break_minutes: 5,
            })
            .is_err());
        assert_eq!(engine.config(), Config::default());
        assert_eq!(engine.snapshot(), before);
    }

    #[test]
    fn phase_that_ended_while_down_advances_on_start() {
        let temp = TempDir::new("engine-advance-on-start");
        let store = store(&temp);
        let clock = FakeClock::new(BOOT);

        // Focus that ended 30 minutes ago, while the daemon was not running.
        store
            .save(&persisted_focus(BOOT_ID, BOOT - 55 * MIN))
            .unwrap();

        let engine = open(&store, &clock);
        assert_eq!(engine.view().state, State::FocusFinished);
        assert_eq!(engine.view().display, "00:00");
        assert_eq!(store.load().state.state, State::FocusFinished);
    }

    #[test]
    fn break_ended_while_down_hands_one_startup_notification() {
        let temp = TempDir::new("engine-startup-notification");
        let store = store(&temp);
        let clock = FakeClock::new(BOOT);

        // Break countdown that ended while nothing was running, never notified.
        store
            .save(&PersistedState {
                version: FORMAT_VERSION,
                boot_id: BOOT_ID.into(),
                state: State::BreakRunning,
                phase_started_boottime_ms: BOOT - 10 * MIN,
                duration_ms: 5 * MIN,
                break_id: 4,
                overtime_notified: false,
                config: config(),
            })
            .unwrap();

        let mut engine = open(&store, &clock);
        assert_eq!(engine.view().state, State::Overtime);
        assert!(store.load().state.overtime_notified, "claimed and saved first");
        assert_eq!(engine.take_startup_notification(), Some(4));
        assert_eq!(engine.take_startup_notification(), None, "exactly once");

        // A restart now sees the persisted flag and owes nothing.
        let mut restarted = open(&store, &clock);
        assert_eq!(restarted.take_startup_notification(), None);
    }

    #[test]
    fn corrupt_file_recovers_to_idle_with_defaults_and_is_rewritten() {
        let temp = TempDir::new("engine-corrupt");
        let store = store(&temp);
        let clock = FakeClock::new(BOOT);
        std::fs::write(store.state_path(), "definitely not json").unwrap();

        let mut engine = open(&store, &clock);
        assert_eq!(engine.view().state, State::Idle);
        assert_eq!(engine.config(), Config::default());
        assert!(engine
            .take_notices()
            .iter()
            .any(|notice| matches!(notice, Notice::StateRejected(_))));
        assert_eq!(store.load().notice, None, "startup rewrote a clean file");
        assert_eq!(store.load().state.boot_id, BOOT_ID);
    }

    #[test]
    fn redundant_commands_write_nothing() {
        let temp = TempDir::new("engine-no-write");
        let store = store(&temp);
        let clock = FakeClock::new(BOOT);

        let mut engine = open(&store, &clock);
        engine.start_focus();
        let path = store.state_path();
        let first = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));

        // Already focusing: clicks are no-ops (ISC-8) and must not touch the disk.
        engine.start_focus();
        engine.start_break();
        engine.end_break();
        assert_eq!(engine.advance(), Transition::None);
        let second = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn every_command_persists_the_transition_it_makes() {
        let temp = TempDir::new("engine-persist-commands");
        let store = store(&temp);
        let clock = FakeClock::new(BOOT);
        let mut engine = open(&store, &clock);

        engine.start_focus();
        assert_eq!(store.load().state.state, State::FocusRunning);

        clock.advance_ms(25 * MIN);
        engine.advance();
        assert_eq!(store.load().state.state, State::FocusFinished);

        clock.advance_ms(MIN);
        engine.start_break();
        assert_eq!(store.load().state.state, State::BreakRunning);
        assert_eq!(store.load().state.break_id, 1);

        clock.advance_ms(MIN);
        engine.end_break();
        assert_eq!(store.load().state.state, State::FocusRunning);
    }
}
