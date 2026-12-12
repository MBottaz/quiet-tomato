//! Phase 4 integration tests: the real daemon over a real (private) session bus.
//!
//! Every test starts its own `dbus-daemon` and its own daemon process with a
//! temporary data directory, so the suite can run in parallel and never touches
//! the developer's session bus. What is asserted here is exactly what the GNOME
//! extension will see: the Phase 1 contract, change-only `StateChanged` signals
//! (ISC-5), single `BreakEnded` (ISC-16), commands (ISC-7/8/20), config
//! round-trip and persistence (ISC-25), and restart recovery (ISC-23).

use std::collections::BTreeMap;
use std::time::Duration;

use tokio::time::{timeout_at, Instant};
use zbus::export::futures_core::Stream;
use zbus::Connection;

use quiet_clock_core::clock::{BoottimeClock, Clock};
use quiet_clock_core::persist::{Config, PersistedState, FORMAT_VERSION};
use quiet_clock_core::state::State;
use quiet_clock_core::{DBUS_OBJECT_PATH, DBUS_SERVICE_NAME};

mod support;

use support::{Daemon, PrivateBus, TempDir};

/// The client side of the contract, exactly as the extension will use it.
#[zbus::proxy(
    interface = "org.quietclock.Core",
    default_service = "org.quietclock.Core",
    default_path = "/org/quietclock/Core"
)]
trait QuietClock {
    fn get_state(&self) -> zbus::Result<(String, String, f64)>;
    fn start_focus(&self) -> zbus::Result<()>;
    fn start_break(&self) -> zbus::Result<()>;
    fn end_break(&self) -> zbus::Result<()>;
    fn reset(&self) -> zbus::Result<()>;
    fn get_config(&self) -> zbus::Result<(u32, u32)>;
    fn set_config(&self, focus_minutes: u32, break_minutes: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    fn state_changed(&self, state: &str, display: &str, blink_hz: f64) -> zbus::Result<()>;

    #[zbus(signal)]
    fn break_ended(&self, break_id: u64) -> zbus::Result<()>;
}

const MIN: u64 = 60_000;

/// How long the daemon may take to appear on the bus.
const SERVICE_TIMEOUT: Duration = Duration::from_secs(5);

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

struct Harness {
    dir: TempDir,
    bus: PrivateBus,
    daemon: Option<Daemon>,
}

impl Harness {
    /// A private bus and data directory, with `seed` on disk but no daemon yet.
    /// Lets a test register its signal match rule before the service exists.
    fn prepare(label: &str, seed: Option<PersistedState>) -> Self {
        let dir = TempDir::new(label);
        if let Some(state) = seed {
            dir.store().save(&state).expect("fixture saved");
        }
        let bus = PrivateBus::start();
        Self {
            dir,
            bus,
            daemon: None,
        }
    }

    /// Fresh daemon (first run) or one seeded with `seed` before it starts.
    fn start(label: &str, seed: Option<PersistedState>) -> Self {
        let mut harness = Self::prepare(label, seed);
        harness.spawn();
        harness
    }

    fn spawn(&mut self) {
        self.daemon = Some(Daemon::start(self.bus.clone(), self.dir.path()));
    }

    fn stop_hard(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            daemon.kill_hard();
        }
    }

    fn restart_hard(&mut self) {
        self.stop_hard();
        self.spawn();
    }

    fn reseed(&mut self, state: PersistedState) {
        self.stop_hard();
        self.dir.store().save(&state).expect("fixture saved");
        self.spawn();
    }
}

async fn connect(bus: &PrivateBus) -> Connection {
    zbus::connection::Builder::address(bus.address())
        .build()
        .await
        .expect("the test connects to its private bus")
}

/// Waits until the daemon owns the name and answers `GetState`.
async fn await_service(conn: &Connection) -> QuietClockProxy<'_> {
    let deadline = Instant::now() + SERVICE_TIMEOUT;
    loop {
        let proxy = QuietClockProxy::new(conn)
            .await
            .expect("proxy construction needs no service");
        match proxy.get_state().await {
            Ok(_) => return proxy,
            Err(_) if Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(25)).await
            }
            Err(err) => panic!("service did not appear within {SERVICE_TIMEOUT:?}: {err}"),
        }
    }
}

fn boottime_ms() -> u64 {
    BoottimeClock::new().now_boottime_ms()
}

fn running_boot_id() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .expect("this machine exposes a boot id")
        .trim()
        .to_owned()
}

fn persisted(state: State, started_ms: u64, duration_ms: u64, notified: bool) -> PersistedState {
    PersistedState {
        version: FORMAT_VERSION,
        boot_id: running_boot_id(),
        state,
        phase_started_boottime_ms: started_ms,
        duration_ms,
        break_id: if matches!(state, State::BreakRunning | State::Overtime) {
            1
        } else {
            0
        },
        overtime_notified: notified,
        config: Config::new(25, 5).expect("default-like config"),
    }
}

fn seeded_break(minutes: u32, started_ms: u64, notified: bool) -> PersistedState {
    PersistedState {
        config: Config::new(25, minutes).expect("valid config"),
        ..persisted(State::BreakRunning, started_ms, u64::from(minutes) * MIN, notified)
    }
}

// ---------------------------------------------------------------------------
// Signal helpers (no extra dependency: poll the futures_core stream directly)
// ---------------------------------------------------------------------------

async fn next_state_changed(
    stream: &mut StateChangedStream,
) -> Option<StateChanged> {
    std::future::poll_fn(|cx| std::pin::Pin::new(&mut *stream).poll_next(cx)).await
}

async fn next_break_ended(stream: &mut BreakEndedStream) -> Option<BreakEnded> {
    std::future::poll_fn(|cx| std::pin::Pin::new(&mut *stream).poll_next(cx)).await
}

/// Collects `StateChanged` payloads for `window`.
async fn state_changes(
    stream: &mut StateChangedStream,
    window: Duration,
) -> Vec<(String, String, f64)> {
    let deadline = Instant::now() + window;
    let mut changes = Vec::new();
    loop {
        match timeout_at(deadline, next_state_changed(stream)).await {
            Err(_) | Ok(None) => return changes,
            Ok(Some(signal)) => {
                let args = signal.args().expect("StateChanged decodes");
                changes.push((
                    args.state().to_string(),
                    args.display().to_string(),
                    *args.blink_hz(),
                ));
            }
        }
    }
}

/// Collects `BreakEnded` ids for `window`.
async fn break_endings(stream: &mut BreakEndedStream, window: Duration) -> Vec<u64> {
    let deadline = Instant::now() + window;
    let mut ids = Vec::new();
    loop {
        match timeout_at(deadline, next_break_ended(stream)).await {
            Err(_) | Ok(None) => return ids,
            Ok(Some(signal)) => {
                let args = signal.args().expect("BreakEnded decodes");
                ids.push(*args.break_id());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Introspection vs the Phase 1 contract
// ---------------------------------------------------------------------------

type Member = (String, String, String); // (argument name, type, direction)

/// Extracts the methods and signals of the contract interface, with their
/// arguments, from any introspection XML (contract file or live daemon).
fn interface_members(
    xml: &str,
    interface: &str,
) -> (BTreeMap<String, Vec<Member>>, BTreeMap<String, Vec<Member>>) {
    let open = format!("<interface name=\"{interface}\"");
    let start = xml.find(&open).unwrap_or_else(|| panic!("no interface {interface}"));
    let end = start + xml[start..].find("</interface>").expect("closed interface");
    let block = &xml[start..end];

    let mut methods = BTreeMap::new();
    let mut signals = BTreeMap::new();
    for (tag, out) in [("method", &mut methods), ("signal", &mut signals)] {
        let open = format!("<{tag} ");
        let close = format!("</{tag}>");
        let mut cursor = 0;
        while let Some(rel) = block[cursor..].find(&open) {
            let body_start = cursor + rel + open.len();
            let name = attribute(&block[body_start..], "name").expect("member has a name");
            let body_end = body_start + block[body_start..].find(&close).expect("closed member");
            let body = &block[body_start..body_end];
            let args = arguments(body, tag == "method");
            out.insert(name, args);
            cursor = body_end + close.len();
        }
    }
    (methods, signals)
}

fn attribute(fragment: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=\"");
    let start = fragment.find(&needle)? + needle.len();
    let end = start + fragment[start..].find('"')?;
    Some(fragment[start..end].to_owned())
}

fn arguments(body: &str, is_method: bool) -> Vec<Member> {
    let mut args = Vec::new();
    let mut cursor = 0;
    while let Some(rel) = body[cursor..].find("<arg ") {
        let start = cursor + rel;
        let end = start + body[start..].find('>').expect("arg tag closes");
        let tag = &body[start..end];
        let name = attribute(tag, "name").unwrap_or_default();
        let ty = attribute(tag, "type").expect("arg has a type");
        let direction = attribute(tag, "direction")
            .unwrap_or_else(|| if is_method { "in".to_owned() } else { "out".to_owned() });
        if is_method {
            args.push((name, ty, direction));
        } else {
            // Signals have no direction in the contract; compare name and type only.
            args.push((name, ty, "out".to_owned()));
        }
        cursor = end;
    }
    args
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn introspection_matches_the_phase_1_contract() {
    let harness = Harness::start("dbus-introspect", None);
    let conn = connect(&harness.bus).await;
    let _service = await_service(&conn).await;

    let introspectable = zbus::fdo::IntrospectableProxy::builder(&conn)
        .destination(DBUS_SERVICE_NAME)
        .path(DBUS_OBJECT_PATH)
        .build()
        .await
        .expect("Introspectable is built in");
    let live = introspectable.introspect().await.expect("introspection works");

    let contract = include_str!("../../dbus/org.quietclock.Core.xml");
    let (expected_methods, expected_signals) =
        interface_members(contract, "org.quietclock.Core");
    let (methods, signals) = interface_members(&live, "org.quietclock.Core");

    assert_eq!(methods, expected_methods, "methods drifted from the contract");
    assert_eq!(signals, expected_signals, "signals drifted from the contract");
}

// ---------------------------------------------------------------------------
// ISC-5: change-only signals
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isc5_focus_does_not_signal_once_per_second() {
    let started = boottime_ms().saturating_sub(10 * MIN);
    let harness = Harness::start(
        "dbus-isc5-focus",
        Some(persisted(State::FocusRunning, started, 25 * MIN, false)),
    );
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    let mut stream = proxy
        .receive_state_changed()
        .await
        .expect("match rule installed");
    let changes = state_changes(&mut stream, Duration::from_millis(2_500)).await;
    assert!(
        changes.is_empty(),
        "focus display changes once a minute, got {changes:?}"
    );

    let (state, display, blink) = proxy.get_state().await.expect("GetState");
    assert_eq!(state, "FocusRunning");
    assert_eq!(display, "00:15");
    assert_eq!(blink, 0.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isc5_break_signals_once_per_second_with_mm_ss() {
    let started = boottime_ms();
    let harness = Harness::start(
        "dbus-isc5-break",
        Some(persisted(State::BreakRunning, started, 5 * MIN, false)),
    );
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    let mut stream = proxy
        .receive_state_changed()
        .await
        .expect("match rule installed");
    let changes = state_changes(&mut stream, Duration::from_millis(3_200)).await;
    assert!(
        changes.len() >= 3,
        "the break display must update every second, got {changes:?}"
    );
    for (state, display, blink) in &changes {
        assert_eq!(state, "BreakRunning");
        assert_eq!(display.len(), 5, "break display is MM:SS: {display}");
        assert_eq!(display.as_bytes()[2], b':', "break display is MM:SS: {display}");
        assert_eq!(*blink, 0.0, "the steady break must not blink");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isc5_overtime_signals_once_per_second() {
    let started = boottime_ms().saturating_sub(6 * MIN);
    let harness = Harness::start(
        "dbus-isc5-overtime",
        Some(persisted(State::Overtime, started, 5 * MIN, true)),
    );
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    let mut stream = proxy
        .receive_state_changed()
        .await
        .expect("match rule installed");
    let changes = state_changes(&mut stream, Duration::from_millis(3_200)).await;
    assert!(
        changes.len() >= 3,
        "overtime must update every second, got {changes:?}"
    );
    for (state, display, blink) in &changes {
        assert_eq!(state, "Overtime");
        assert!(display.starts_with('+'), "overtime display is +MM:SS: {display}");
        assert_eq!(*blink, 0.5);
    }
}

// ---------------------------------------------------------------------------
// ISC-7 / ISC-8 / ISC-20: commands
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isc7_8_left_click_commands_and_redundant_calls() {
    let harness = Harness::start("dbus-commands", None);
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    // Idle only accepts StartFocus; the other commands change nothing.
    assert_eq!(proxy.get_state().await.expect("state").0, "Idle");
    proxy.start_break().await.expect("no-op succeeds");
    proxy.end_break().await.expect("no-op succeeds");
    assert_eq!(proxy.get_state().await.expect("state").0, "Idle");

    // StartFocus moves Idle → FocusRunning and signals it once.
    let mut stream = proxy
        .receive_state_changed()
        .await
        .expect("match rule installed");
    proxy.start_focus().await.expect("StartFocus");
    let changes = state_changes(&mut stream, Duration::from_millis(300)).await;
    assert_eq!(changes.len(), 1, "one transition, one signal: {changes:?}");
    assert_eq!(changes[0].0, "FocusRunning");

    let (state, display, blink) = proxy.get_state().await.expect("state");
    assert_eq!((state.as_str(), display.as_str()), ("FocusRunning", "00:25"));
    assert_eq!(blink, 0.0);

    // While focus counts down, every command is a no-op (ISC-8).
    let mut stream = proxy
        .receive_state_changed()
        .await
        .expect("match rule installed");
    proxy.start_focus().await.expect("no-op");
    proxy.start_break().await.expect("no-op");
    proxy.end_break().await.expect("no-op");
    assert!(
        state_changes(&mut stream, Duration::from_millis(1_500))
            .await
            .is_empty(),
        "no-ops must emit nothing"
    );
    let (state, display, _) = proxy.get_state().await.expect("state");
    assert_eq!((state.as_str(), display.as_str()), ("FocusRunning", "00:25"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isc7_focus_finished_starts_a_break_and_end_break_returns_to_focus() {
    let harness = Harness::start(
        "dbus-focused-finished",
        Some(persisted(State::FocusFinished, 0, 25 * MIN, false)),
    );
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    assert_eq!(proxy.get_state().await.expect("state").0, "FocusFinished");
    proxy.start_break().await.expect("StartBreak");
    let (state, display, blink) = proxy.get_state().await.expect("state");
    assert_eq!((state.as_str(), display.as_str()), ("BreakRunning", "05:00"));
    assert_eq!(blink, 0.0);

    // A second StartBreak is a no-op (ISC-8); EndBreak is the way out.
    proxy.start_break().await.expect("no-op");
    assert_eq!(proxy.get_state().await.expect("state").0, "BreakRunning");
    proxy.end_break().await.expect("EndBreak");
    let (state, display, blink) = proxy.get_state().await.expect("state");
    assert_eq!((state.as_str(), display.as_str()), ("FocusRunning", "00:25"));
    assert_eq!(blink, 0.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isc20_start_focus_from_overtime_stops_the_blink() {
    let started = boottime_ms().saturating_sub(5 * MIN + 20_000);
    let harness = Harness::start(
        "dbus-isc20",
        Some(persisted(State::Overtime, started, 5 * MIN, true)),
    );
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    let (state, display, blink) = proxy.get_state().await.expect("state");
    assert_eq!(state, "Overtime");
    assert_eq!(display, "+00:20");
    assert_eq!(blink, 0.5);

    let mut ended = proxy
        .receive_break_ended()
        .await
        .expect("match rule installed");
    proxy.start_focus().await.expect("StartFocus");
    let (state, display, blink) = proxy.get_state().await.expect("state");
    assert_eq!((state.as_str(), display.as_str()), ("FocusRunning", "00:25"));
    assert_eq!(blink, 0.0, "starting focus stops the overtime blink (ISC-20)");
    assert!(
        break_endings(&mut ended, Duration::from_millis(1_200))
            .await
            .is_empty(),
        "returning to focus does not re-notify"
    );
}

// ---------------------------------------------------------------------------
// ISC-16: exactly one BreakEnded per break, also across restarts
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isc16_break_ended_fires_once_and_never_again_after_a_restart() {
    // Break that ends about a second after startup: one live transition.
    let mut harness = Harness::prepare(
        "dbus-isc16",
        Some(seeded_break(1, boottime_ms().saturating_sub(59_000), false)),
    );
    let conn = connect(&harness.bus).await;

    // Subscribe before the daemon exists: the match rule is on the well-known
    // name, so a notification cannot be missed.
    let early = QuietClockProxy::new(&conn)
        .await
        .expect("proxy construction needs no service");
    let mut ended = early
        .receive_break_ended()
        .await
        .expect("match rule installed");

    harness.spawn();
    let proxy = await_service(&conn).await;
    let ids = break_endings(&mut ended, Duration::from_millis(3_000)).await;
    assert_eq!(ids, vec![1], "one notification when overtime begins");
    assert_eq!(proxy.get_state().await.expect("state").0, "Overtime");

    // Crash and restart while in overtime: the persisted flag forbids a repeat.
    harness.restart_hard();
    let proxy = await_service(&conn).await;
    assert_eq!(proxy.get_state().await.expect("state").0, "Overtime");
    assert!(
        break_endings(&mut ended, Duration::from_millis(2_000))
            .await
            .is_empty(),
        "no second notification for the same break, even after a restart"
    );

    // Break that ended while the daemon was down and was never notified: the
    // one owed notification arrives once the service is back.
    harness.reseed(seeded_break(
        1,
        boottime_ms().saturating_sub(2 * MIN),
        false,
    ));
    let _proxy = await_service(&conn).await;
    let ids = break_endings(&mut ended, Duration::from_millis(1_500)).await;
    assert_eq!(ids, vec![1], "the notification lost while down is delivered once");

    harness.restart_hard();
    let _proxy = await_service(&conn).await;
    assert!(
        break_endings(&mut ended, Duration::from_millis(1_500))
            .await
            .is_empty(),
        "and not again after another restart"
    );
}

// ---------------------------------------------------------------------------
// First start: the timer waits for a click (ISC-10, ISC-24)
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_start_is_idle_and_never_counts_until_a_command() {
    let harness = Harness::start("dbus-first-start", None);
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    // Fresh state file: Idle at the configured focus duration, not a running phase.
    let (state, display, blink) = proxy.get_state().await.expect("state");
    assert_eq!((state.as_str(), display.as_str(), blink), ("Idle", "00:25", 0.0));

    // Nothing is started by the daemon or the bus coming up: no signal, same view.
    let mut stream = proxy
        .receive_state_changed()
        .await
        .expect("match rule installed");
    assert!(
        state_changes(&mut stream, Duration::from_millis(2_500))
            .await
            .is_empty(),
        "startup must not start or advance a phase"
    );
    assert_eq!(proxy.get_state().await.expect("state").0, "Idle");

    // Only an explicit command starts the countdown.
    proxy.start_focus().await.expect("StartFocus");
    let (state, display, _) = proxy.get_state().await.expect("state");
    assert_eq!((state.as_str(), display.as_str()), ("FocusRunning", "00:25"));
}

// ---------------------------------------------------------------------------
// Reset (Settings "Reset timer")
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reset_discards_the_phase_keeps_the_config_and_persists() {
    let mut harness = Harness::start("dbus-reset", None);
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    proxy.set_config(30, 10).await.expect("SetConfig");
    proxy.start_focus().await.expect("StartFocus");
    assert_eq!(proxy.get_state().await.expect("state").0, "FocusRunning");

    let mut stream = proxy
        .receive_state_changed()
        .await
        .expect("match rule installed");
    proxy.reset().await.expect("Reset");
    let changes = state_changes(&mut stream, Duration::from_millis(300)).await;
    assert_eq!(
        changes,
        vec![("Idle".to_owned(), "00:30".to_owned(), 0.0)],
        "reset returns to Idle with the configured focus duration"
    );
    assert_eq!(proxy.get_config().await.expect("config untouched"), (30, 10));

    // Resetting an idle timer is a no-op that emits nothing.
    let mut stream = proxy
        .receive_state_changed()
        .await
        .expect("match rule installed");
    proxy.reset().await.expect("redundant Reset is a no-op");
    assert!(state_changes(&mut stream, Duration::from_millis(1_200))
        .await
        .is_empty());

    // The discarded phase is not resurrected by a restart.
    harness.restart_hard();
    let proxy = await_service(&conn).await;
    assert_eq!(proxy.get_state().await.expect("state").0, "Idle");
    assert_eq!(proxy.get_config().await.expect("config"), (30, 10));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reset_from_overtime_stops_the_blink_without_a_second_notification() {
    let started = boottime_ms().saturating_sub(6 * MIN);
    let harness = Harness::start(
        "dbus-reset-overtime",
        Some(persisted(State::Overtime, started, 5 * MIN, true)),
    );
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    let (state, _, blink) = proxy.get_state().await.expect("state");
    assert_eq!((state.as_str(), blink), ("Overtime", 0.5));

    let mut ended = proxy
        .receive_break_ended()
        .await
        .expect("match rule installed");
    let mut stream = proxy
        .receive_state_changed()
        .await
        .expect("match rule installed");
    proxy.reset().await.expect("Reset");
    let changes = state_changes(&mut stream, Duration::from_millis(300)).await;
    assert_eq!(changes, vec![("Idle".to_owned(), "00:25".to_owned(), 0.0)]);
    assert!(
        break_endings(&mut ended, Duration::from_millis(1_200))
            .await
            .is_empty(),
        "resetting an overtime break must not notify again"
    );
}

// ---------------------------------------------------------------------------
// ISC-25: configuration
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isc25_config_round_trip_rejects_invalid_values_and_survives_restart() {
    let mut harness = Harness::start("dbus-isc25", None);
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    assert_eq!(proxy.get_config().await.expect("GetConfig"), (25, 5));
    proxy.set_config(30, 10).await.expect("SetConfig");
    assert_eq!(proxy.get_config().await.expect("GetConfig"), (30, 10));
    assert_eq!(
        proxy.get_state().await.expect("Idle shows focus duration").1,
        "00:30",
        "the Idle display follows the new focus duration"
    );

    // Invalid values are rejected with the contract's error name, no side effect.
    let err = proxy.set_config(0, 10).await.expect_err("0 minutes is invalid");
    match err {
        zbus::Error::MethodError(name, _, _) => assert_eq!(
            name.as_str(),
            "org.quietclock.Core.Error.InvalidConfig"
        ),
        other => panic!("expected a D-Bus error reply, got {other:?}"),
    }
    assert_eq!(proxy.get_config().await.expect("unchanged"), (30, 10));

    harness.restart_hard();
    let proxy = await_service(&conn).await;
    assert_eq!(proxy.get_config().await.expect("persisted"), (30, 10));
    assert_eq!(proxy.get_state().await.expect("state").1, "00:30");
}


// ---------------------------------------------------------------------------
// ISC-24: a reboot resets to Idle, seen over D-Bus
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isc24_reboot_starts_idle_and_keeps_the_config() {
    // A record whose timestamps belong to a previous boot: the daemon must ignore
    // them and answer Idle, while keeping the user's configuration.
    let fixture = PersistedState {
        version: FORMAT_VERSION,
        boot_id: "00000000-0000-0000-0000-000000000000".into(),
        state: State::BreakRunning,
        phase_started_boottime_ms: boottime_ms().saturating_sub(MIN),
        duration_ms: 5 * MIN,
        break_id: 7,
        overtime_notified: true,
        config: Config::new(50, 10).expect("valid config"),
    };
    let harness = Harness::start("dbus-isc24", Some(fixture));
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    let (state, display, blink) = proxy.get_state().await.expect("state");
    assert_eq!((state.as_str(), display.as_str(), blink), ("Idle", "00:50", 0.0));
    assert_eq!(proxy.get_config().await.expect("config survives"), (50, 10));
}

// ---------------------------------------------------------------------------
// ISC-23: restart recovery seen over D-Bus
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isc23_focus_survives_a_crash_as_seen_over_dbus() {
    let mut harness = Harness::start("dbus-isc23", None);
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    proxy.start_focus().await.expect("StartFocus");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let before = proxy.get_state().await.expect("state");

    harness.restart_hard();
    let proxy = await_service(&conn).await;
    let (state, display, blink) = proxy.get_state().await.expect("state");
    assert_eq!(state, "FocusRunning");
    assert_eq!((display.as_str(), blink), (before.1.as_str(), 0.0));

    // Still counting the same phase, not restarted.
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!(
        proxy.get_state().await.expect("state").0,
        "FocusRunning",
        "the recovered phase keeps running"
    );
}
