# quiet-clock-core

Rust crate behind Quiet Clock. Deliberately free of GNOME, D-Bus and filesystem
dependencies in its pure part, so the same core can later drive other front-ends
(see `docs/ISA-quiet-tomato.md`, Decisions).

## Status (Phase 4)

Timer logic, persistence, the daemon loop and the `org.quietclock.Core` D-Bus
service all exist. The crate is GNOME-free; only the `dbus` module (and `main.rs`)
know about zbus/tokio. The GNOME extension is Phase 5.

| File | Contents |
|---|---|
| `src/lib.rs` | Identities shared with D-Bus and storage (service name, path, interface, data dir, file name). |
| `src/clock.rs` | `Clock` trait, `BoottimeClock` (`CLOCK_BOOTTIME`), test-only `FakeClock`. |
| `src/state.rs` | Five state names plus `Core`: commands `start_focus` / `start_break` / `end_break` / `set_config`, derivation `state_at` / `view`, `Transition`, `View`. |
| `src/display.rs` | Pure formatting (`HH:MM`, `MM`, `+MM:SS`, round-up/floor) and `blink_hz` (0.5/1/2 Hz). |
| `src/persist.rs` | The `state.json` contract types (`PersistedState`, `Config`), defaults 25/5, validation and load rules. |
| `src/storage.rs` | Atomic load/save of `state.json` (`StateStore`), total loading (never panics), `QUIET_CLOCK_DATA_DIR`. |
| `src/boot.rs` | Boot identity and the reboot rule (`needs_reset`, `reconcile`), ISC-24. |
| `src/engine.rs` | Persistence facade: load → reboot check → advance → save; save-before-return ordering (`BreakEnded`, ISC-16). |
| `src/dbus.rs` | zbus service: methods, change-only `StateChanged`, single `BreakEnded`, 1 s loop. |
| `src/main.rs` | `quiet-clock-daemon`: opens the engine, serves D-Bus, stops on SIGTERM/SIGINT. |

## Using the core

- `Core::new(config, BoottimeClock::new())` starts Idle. `Core::from_persisted(record,
  clock)` restarts a phase (Phase 3 adds the boot-id check first) and
  `to_persisted(boot_id)` renders the record.
- Commands decide on the *derived* state at the clock's current time and are no-ops
  where the ISA forbids a transition (ISC-8).
- Reads (`state_now`, `view`, `display_at`) derive everything from
  `phase_started_boottime_ms` + `duration_ms`; time passing never needs a tick.
- `advance(now)` materializes time-driven transitions (`FocusFinished`,
  `OvertimeEntered { break_id, first_time }`). `Engine::advance()` persists first
  and returns the transition; `dbus::serve` emits `BreakEnded` only for `first_time`
  (ISC-16). A break that ended while the daemon was down is carried by
  `Engine::take_startup_notification()` and emitted right after the bus name exists.
- `Engine::view()` is the one derived view every reply/signal uses, so the
  extension never computes time.

## D-Bus

`dbus::serve(engine)` owns `org.quietclock.Core` and returns only on SIGTERM/SIGINT.
It must be run on a tokio runtime (the binary uses `#[tokio::main]`). zbus 6 was
chosen over rustbus because the `#[zbus::interface]` macro generates the service,
introspection and client proxies from one declaration, and it is pure Rust (no
libdbus), keeping the "no GNOME libraries" `ldd` check true. The crate therefore
needs Rust 1.89.

Integration tests (`tests/dbus_service.rs`) start a private `dbus-daemon` per test,
so they never touch the real session bus and run in parallel with `cargo test`.

## Next phase

Phase 5 (`../extension/`) consumes this service: `Gio.DBusProxy`, render
`StateChanged`, forward clicks, blink and notify.

## Persistence

Single file `~/.local/share/quiet-clock/state.json` holding state **and** config;
`QUIET_CLOCK_DATA_DIR` overrides the directory. Format, field-by-field, with examples
and load/write rules: [`../docs/persistence-format.md`](../docs/persistence-format.md).

Design notes for the format:

- **JSON, not TOML**: the data is a small fixed record that the core serializes itself;
  no human is expected to hand-edit it, and `serde_json` is the smallest dependency
  that also gives strict schema checks (`deny_unknown_fields`).
- **One file**: state and config are read together at startup and the project must be
  removable as a single directory (overview Q2/Q5).
- **Timestamps, not counters**: `phase_started_boottime_ms` + `duration_ms` are enough
  to derive everything after a restart (ISC-21/22/23), while the duration snapshot
  makes "config changes apply from the next phase" unambiguous.

## Build

```sh
cargo build --manifest-path core/Cargo.toml
cargo test  --manifest-path core/Cargo.toml
```
