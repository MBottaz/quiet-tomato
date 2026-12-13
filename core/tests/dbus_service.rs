//! D-Bus integration tests: the real daemon over a real (private) session bus.
//!
//! Every test starts its own `dbus-daemon` and its own daemon process, so the
//! suite can run in parallel and never touches the developer's session bus.
//! What is asserted here is what the GNOME extension sees: the Phase 1 contract,
//! a fresh Idle start at the default durations, commands (ISC-7/8/20), `Reset`,
//! config round-trip (ISC-25) and change-only `StateChanged` signals (ISC-5).
//!
//! Elapsed-time behaviour (breaks, overtime, `BreakEnded`) is unit-tested with the
//! fake clock in `state.rs`; integration tests must not wait real minutes.

use std::collections::BTreeMap;
use std::time::Duration;

use tokio::time::{timeout_at, Instant};
use zbus::export::futures_core::Stream;
use zbus::Connection;

use quiet_clock_core::{DBUS_OBJECT_PATH, DBUS_SERVICE_NAME};

mod support;

use support::{Daemon, PrivateBus};

/// The client side of the contract, exactly as the extension uses it.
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

/// How long the daemon may take to appear on the bus.
const SERVICE_TIMEOUT: Duration = Duration::from_secs(5);

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

struct Harness {
    bus: PrivateBus,
    daemon: Option<Daemon>,
}

impl Harness {
    fn start() -> Self {
        let bus = PrivateBus::start();
        let daemon = Daemon::start(bus.clone());
        Self {
            bus,
            daemon: Some(daemon),
        }
    }

    fn kill(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            daemon.kill_hard();
        }
    }

    fn restart(&mut self) {
        self.kill();
        self.daemon = Some(Daemon::start(self.bus.clone()));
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

// ---------------------------------------------------------------------------
// Signal helpers (no extra dependency: poll the futures_core stream directly)
// ---------------------------------------------------------------------------

async fn next_state_changed(stream: &mut StateChangedStream) -> Option<StateChanged> {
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
    let harness = Harness::start();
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
// Fresh start and change-only signals
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn daemon_starts_idle_at_the_default_durations() {
    let harness = Harness::start();
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    let (state, display, blink) = proxy.get_state().await.expect("state");
    assert_eq!((state.as_str(), display.as_str(), blink), ("Idle", "00:30", 0.0));
    assert_eq!(proxy.get_config().await.expect("config"), (30, 5));

    // Nothing is started by the daemon or the bus coming up.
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
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn focus_does_not_signal_once_per_second() {
    let harness = Harness::start();
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    let mut stream = proxy
        .receive_state_changed()
        .await
        .expect("match rule installed");
    proxy.start_focus().await.expect("StartFocus");
    let changes = state_changes(&mut stream, Duration::from_millis(300)).await;
    assert_eq!(changes.len(), 1, "one transition, one signal: {changes:?}");
    assert_eq!(changes[0].0, "FocusRunning");
    assert_eq!(changes[0].1, "00:30");

    // The focus display only changes once a minute, so a quiet window stays quiet.
    assert!(
        state_changes(&mut stream, Duration::from_millis(2_500))
            .await
            .is_empty(),
        "focus display changes once a minute"
    );
    let (state, display, blink) = proxy.get_state().await.expect("state");
    assert_eq!((state.as_str(), display.as_str()), ("FocusRunning", "00:30"));
    assert_eq!(blink, 0.0);
}

// ---------------------------------------------------------------------------
// ISC-7 / ISC-8: commands and redundant calls
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn left_click_commands_and_redundant_calls_are_noops() {
    let harness = Harness::start();
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    // Idle only accepts StartFocus; the other commands change nothing.
    assert_eq!(proxy.get_state().await.expect("state").0, "Idle");
    proxy.start_break().await.expect("no-op succeeds");
    proxy.end_break().await.expect("no-op succeeds");
    assert_eq!(proxy.get_state().await.expect("state").0, "Idle");

    // StartFocus moves Idle → FocusRunning.
    proxy.start_focus().await.expect("StartFocus");
    let (state, display, blink) = proxy.get_state().await.expect("state");
    assert_eq!((state.as_str(), display.as_str()), ("FocusRunning", "00:30"));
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
    assert_eq!((state.as_str(), display.as_str()), ("FocusRunning", "00:30"));
}

// ---------------------------------------------------------------------------
// Reset (Settings "Reset timer")
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reset_discards_the_phase_and_keeps_the_durations() {
    let harness = Harness::start();
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    proxy.set_config(40, 10).await.expect("SetConfig");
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
        vec![("Idle".to_owned(), "00:40".to_owned(), 0.0)],
        "reset returns to Idle with the configured focus duration"
    );
    assert_eq!(proxy.get_config().await.expect("config untouched"), (40, 10));

    // Resetting an idle timer is a no-op that emits nothing.
    proxy.reset().await.expect("redundant Reset is a no-op");
    assert!(
        state_changes(&mut stream, Duration::from_millis(1_200))
            .await
            .is_empty(),
        "a redundant Reset emits nothing"
    );
}

// ---------------------------------------------------------------------------
// ISC-25: configuration, in-session only
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn config_round_trip_in_session_and_invalid_values_are_rejected() {
    let harness = Harness::start();
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    assert_eq!(proxy.get_config().await.expect("GetConfig"), (30, 5));
    proxy.set_config(45, 10).await.expect("SetConfig");
    assert_eq!(proxy.get_config().await.expect("GetConfig"), (45, 10));
    assert_eq!(
        proxy.get_state().await.expect("Idle shows focus duration").1,
        "00:45",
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
    assert_eq!(proxy.get_config().await.expect("unchanged"), (45, 10));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_discards_the_phase_and_the_custom_durations() {
    let mut harness = Harness::start();
    let conn = connect(&harness.bus).await;
    let proxy = await_service(&conn).await;

    proxy.set_config(45, 10).await.expect("SetConfig");
    proxy.start_focus().await.expect("StartFocus");
    assert_eq!(proxy.get_state().await.expect("state").0, "FocusRunning");

    harness.restart();
    let proxy = await_service(&conn).await;
    let (state, display, blink) = proxy.get_state().await.expect("state");
    assert_eq!(
        (state.as_str(), display.as_str(), blink),
        ("Idle", "00:30", 0.0),
        "a daemon restart starts fresh in Idle with the defaults"
    );
    assert_eq!(proxy.get_config().await.expect("defaults"), (30, 5));
}
