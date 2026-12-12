//! D-Bus service (Phase 4).
//!
//! Exposes the [`Engine`] over the session bus exactly as fixed by the Phase 1
//! contract (`dbus/org.quietclock.Core.xml`, explained in `dbus/README.md`):
//! `GetState` / `StartFocus` / `StartBreak` / `EndBreak` / `Reset` / `GetConfig` /
//! `SetConfig` plus the `StateChanged` and `BreakEnded` signals.
//!
//! Everything here is a thin adapter: the timer logic stays in [`crate::state`],
//! persistence and the "persist before emitting" ordering stay in [`crate::engine`].
//! This module only
//!
//! - converts [`View`] values into D-Bus replies and signals,
//! - re-evaluates once per second and emits `StateChanged` **only when the derived
//!   view changed** (ISC-5): roughly once a minute outside overtime, once a second
//!   during it,
//! - turns the `overtime_notified` flag into exactly one `BreakEnded` per break
//!   (ISC-16), including a break that ended while the daemon was down,
//! - maps invalid configuration onto the contract's error
//!   `org.quietclock.Core.Error.InvalidConfig`.
//!
//! zbus was chosen over rustbus: it generates the service from a Rust `impl` block,
//! emits real introspection data (so `busctl introspect` matches the Phase 1 XML),
//! and is pure Rust, so the daemon still links no libdbus or GNOME libraries.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::signal::unix::{signal, SignalKind};
use zbus::connection::Builder;
use zbus::object_server::SignalEmitter;

use crate::clock::BoottimeClock;
use crate::engine::{Engine, Notice};
use crate::persist::{Config, ConfigError};
use crate::state::{Transition, View};
use crate::{DBUS_OBJECT_PATH, DBUS_SERVICE_NAME};

/// Internal re-evaluation period. Time is always derived from `CLOCK_BOOTTIME`, so
/// the tick only makes transitions durable promptly and drives change signals; a
/// late tick cannot drift the timer.
const TICK: Duration = Duration::from_secs(1);

/// Errors returned by the service methods, with the contract's error names.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.quietclock.Core.Error")]
enum CoreError {
    /// A signal could not be sent (client gone, bus unavailable): not fatal.
    #[zbus(error)]
    ZBus(zbus::Error),
    /// A duration was not a whole number of minutes ≥ 1.
    InvalidConfig(String),
}

impl From<ConfigError> for CoreError {
    fn from(err: ConfigError) -> Self {
        Self::InvalidConfig(err.to_string())
    }
}

/// Mutable state behind the service: the persistence-aware engine plus the last
/// view already published, which is what makes signals change-only (ISC-5).
#[derive(Debug)]
struct Inner {
    engine: Engine<BoottimeClock>,
    last: View,
}

/// The exported object. Cloning is cheap and shares the same state: one clone is
/// served by zbus, another drives the tick loop.
#[derive(Debug, Clone)]
pub struct CoreService {
    inner: Arc<Mutex<Inner>>,
}

impl CoreService {
    /// Wraps a freshly opened engine. `last` starts at the current view so the first
    /// tick without a change emits nothing.
    pub fn new(engine: Engine<BoottimeClock>) -> Self {
        let last = engine.view();
        Self {
            inner: Arc::new(Mutex::new(Inner { engine, last })),
        }
    }

    /// A poisoned lock only means a previous handler panicked; the timer state is
    /// still coherent (it derives from plain fields), so recover instead of crashing
    /// the daemon and every later call.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Current derived view.
    fn view(&self) -> View {
        self.lock().engine.view()
    }

    /// Applies a command/time step and returns the view if it differs from the last
    /// published one. Called while the lock is already held.
    fn record_change(inner: &mut Inner) -> Option<View> {
        let view = inner.engine.view();
        if inner.last == view {
            None
        } else {
            inner.last = view.clone();
            Some(view)
        }
    }

    /// Runs a mutating command, persists it (inside `Engine`) and reports what changed.
    fn command<T>(&self, run: impl FnOnce(&mut Engine<BoottimeClock>) -> T) -> (T, Option<View>) {
        let mut inner = self.lock();
        let result = run(&mut inner.engine);
        let change = Self::record_change(&mut inner);
        (result, change)
    }

    /// One tick of the internal loop: materialize a time-driven transition and
    /// report the resulting change and, if overtime was entered for the first time,
    /// the break to notify about. `Engine::advance` persists `overtime_notified`
    /// *before* returning, so emitting after this call can never duplicate (ISC-16).
    fn advance(&self) -> (Option<View>, Option<u64>) {
        let mut inner = self.lock();
        let transition = inner.engine.advance();
        let change = Self::record_change(&mut inner);
        let break_ended = match transition {
            Transition::OvertimeEntered {
                break_id,
                first_time: true,
            } => Some(break_id),
            _ => None,
        };
        (change, break_ended)
    }

    /// A break that ended while the daemon was down enters overtime during
    /// `Engine::open`, before the bus name exists. Its notification is still owed
    /// exactly once, so it is handed over here and emitted right after startup.
    fn take_startup_notification(&self) -> Option<u64> {
        self.lock().engine.take_startup_notification()
    }

    /// Startup/disk warnings for stderr, like the Phase 3 daemon.
    fn take_notices(&self) -> Vec<Notice> {
        self.lock().engine.take_notices()
    }

    /// Emits the change-only `StateChanged` and, when owed, `BreakEnded`.
    async fn publish(
        signal_emitter: &SignalEmitter<'_>,
        change: Option<View>,
        break_ended: Option<u64>,
    ) -> zbus::Result<()> {
        if let Some(view) = change {
            Self::state_changed(
                signal_emitter,
                view.state.as_str(),
                &view.display,
                view.blink_hz,
            )
            .await?;
        }
        if let Some(break_id) = break_ended {
            Self::break_ended(signal_emitter, break_id).await?;
        }
        Ok(())
    }

    /// Emits signals for a change that already happened; failures are logged, never
    /// fatal, just like a failed state-file write.
    async fn publish_or_log(
        signal_emitter: &SignalEmitter<'_>,
        change: Option<View>,
        break_ended: Option<u64>,
    ) {
        if let Err(err) = Self::publish(signal_emitter, change, break_ended).await {
            eprintln!("quiet-clock: could not emit D-Bus signal: {err}");
        }
    }
}

/// The D-Bus interface. Method names are converted to PascalCase by zbus, so
/// `get_state` is `GetState`; the `out_args` keep the argument names from the
/// Phase 1 XML visible in introspection.
#[zbus::interface(name = "org.quietclock.Core")]
impl CoreService {
    /// Derived state, display text and blink rate at call time (ISC-5).
    #[zbus(out_args("state", "display", "blink_hz"))]
    async fn get_state(&self) -> (String, String, f64) {
        let view = self.view();
        (
            view.state.as_str().to_owned(),
            view.display,
            view.blink_hz,
        )
    }

    /// Idle/FocusFinished/Overtime → focus; no-op while a countdown runs (ISC-8).
    async fn start_focus(
        &self,
        #[zbus(signal_emitter)] signal_emitter: SignalEmitter<'_>,
    ) -> Result<(), CoreError> {
        let (_, change) = self.command(|engine| engine.start_focus());
        Self::publish(&signal_emitter, change, None).await?;
        Ok(())
    }

    /// FocusFinished → break; no-op in every other state.
    async fn start_break(
        &self,
        #[zbus(signal_emitter)] signal_emitter: SignalEmitter<'_>,
    ) -> Result<(), CoreError> {
        let (_, change) = self.command(|engine| engine.start_break());
        Self::publish(&signal_emitter, change, None).await?;
        Ok(())
    }

    /// BreakRunning/Overtime → focus; equivalent to `StartFocus` so a double click
    /// is harmless.
    async fn end_break(
        &self,
        #[zbus(signal_emitter)] signal_emitter: SignalEmitter<'_>,
    ) -> Result<(), CoreError> {
        let (_, change) = self.command(|engine| engine.end_break());
        Self::publish(&signal_emitter, change, None).await?;
        Ok(())
    }

    /// Any state → Idle, discarding the current phase (Settings "Reset timer").
    /// The configuration is untouched, and a redundant reset is a silent no-op.
    async fn reset(
        &self,
        #[zbus(signal_emitter)] signal_emitter: SignalEmitter<'_>,
    ) -> Result<(), CoreError> {
        let (_, change) = self.command(|engine| engine.reset());
        Self::publish(&signal_emitter, change, None).await?;
        Ok(())
    }

    /// Persisted configuration.
    #[zbus(out_args("focus_minutes", "break_minutes"))]
    async fn get_config(&self) -> (u32, u32) {
        let config = self.lock().engine.config();
        (config.focus_minutes, config.break_minutes)
    }

    /// Validates, persists, then signals the display change (ISC-25).
    async fn set_config(
        &self,
        focus_minutes: u32,
        break_minutes: u32,
        #[zbus(signal_emitter)] signal_emitter: SignalEmitter<'_>,
    ) -> Result<(), CoreError> {
        // Reject before touching state or disk: no side effects on invalid input.
        let config = Config::new(focus_minutes, break_minutes)?;
        let (result, change) = self.command(|engine| engine.set_config(config));
        result?;
        Self::publish_or_log(&signal_emitter, change, None).await;
        Ok(())
    }

    /// Emitted on every transition and whenever state, display or blink rate changed.
    #[zbus(signal)]
    async fn state_changed(
        signal_emitter: &SignalEmitter<'_>,
        state: &str,
        display: &str,
        blink_hz: f64,
    ) -> zbus::Result<()>;

    /// Emitted exactly once per break, when overtime begins (ISC-16).
    #[zbus(signal)]
    async fn break_ended(signal_emitter: &SignalEmitter<'_>, break_id: u64) -> zbus::Result<()>;
}

/// Logs startup and disk warnings on stderr (the systemd journal collects them).
fn report_notices(service: &CoreService) {
    for notice in service.take_notices() {
        eprintln!("quiet-clock: {notice}");
    }
}

/// Owns `org.quietclock.Core` on the session bus and drives the 1 s loop until
/// SIGTERM/SIGINT. Returns an error when the bus is missing or the name is taken,
/// which the daemon reports and systemd's `Restart=on-failure` acts on.
pub async fn serve(engine: Engine<BoottimeClock>) -> zbus::Result<()> {
    let service = CoreService::new(engine);
    report_notices(&service);

    let connection = Builder::session()
        .name(DBUS_SERVICE_NAME)
        .serve_at(DBUS_OBJECT_PATH, service.clone())
        .build()
        .await?;
    let signal_emitter = SignalEmitter::new(&connection, DBUS_OBJECT_PATH)?;

    // A break that ended while the daemon was down owes one notification; it is
    // emitted now that a client can actually receive it.
    if let Some(break_id) = service.take_startup_notification() {
        CoreService::publish_or_log(&signal_emitter, None, Some(break_id)).await;
    }

    let mut ticks = tokio::time::interval(TICK);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // The first tick fires immediately; skip it, the state is fresh from `open`.
    ticks.tick().await;

    let mut sigterm = signal(SignalKind::terminate())
        .map_err(|err| zbus::Error::Failure(format!("cannot listen for SIGTERM: {err}")))?;
    let mut sigint = signal(SignalKind::interrupt())
        .map_err(|err| zbus::Error::Failure(format!("cannot listen for SIGINT: {err}")))?;
    // A lost session bus (e.g. a full GNOME session restart) leaves the daemon
    // useless: exit non-zero so systemd re-launches it on the new bus.
    let closed = connection.closed();
    tokio::pin!(closed);

    loop {
        tokio::select! {
            _ = ticks.tick() => {
                let (change, break_ended) = service.advance();
                CoreService::publish_or_log(&signal_emitter, change, break_ended).await;
                report_notices(&service);
            }
            _ = sigterm.recv() => break,
            _ = sigint.recv() => break,
            _ = &mut closed => {
                return Err(zbus::Error::Failure(
                    "session bus connection closed".to_owned(),
                ));
            }
        }
    }

    // One last evaluation so a phase that ended during the final tick is persisted.
    service.advance();
    report_notices(&service);
    Ok(())
}

#[cfg(test)]
mod tests {
    //! The service logic above is exercised end-to-end over a real private bus in
    //! `tests/dbus_service.rs`; these unit tests cover the mapping-only pieces.

    use super::*;

    #[test]
    fn invalid_config_error_has_the_contract_name() {
        use zbus::DBusError;
        let err = CoreError::from(ConfigError::ZeroDuration {
            field: "focus_minutes",
        });
        assert_eq!(
            err.name(),
            zbus::names::ErrorName::from_static_str("org.quietclock.Core.Error.InvalidConfig")
                .unwrap()
        );
        assert!(err.description().unwrap().contains("focus_minutes"));
    }
}
