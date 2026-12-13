# quiet-clock-core

Rust crate behind Quiet Clock. Deliberately free of GNOME, D-Bus and filesystem
dependencies in its pure part, so the same core can later drive other front-ends
(see `docs/ISA-quiet-tomato.md`, Decisions).

## Status

The timer logic, the in-memory configuration, the daemon loop and the
`org.quietclock.Core` D-Bus service all exist. The crate is GNOME-free; only the
`dbus` module (and `main.rs`) know about zbus/tokio. The GNOME extension is a thin
client in `../extension/`.

Nothing is persisted: every daemon start is Idle with the default 30/5 durations,
and a custom configuration lasts only for the daemon's session.

| File | Contents |
|---|---|
| `src/lib.rs` | D-Bus identities shared with the daemon (service name, path, interface). |
| `src/clock.rs` | `Clock` trait, `BoottimeClock` (`CLOCK_BOOTTIME`), test-only `FakeClock`. |
| `src/config.rs` | `Config { focus_minutes, break_minutes }`, defaults 30/5, validation and minute→ms conversion. |
| `src/state.rs` | Five state names plus `Core`: commands `start_focus` / `start_break` / `end_break` / `set_config`, derivation `state_at` / `view`, `Transition`, `View`. |
| `src/display.rs` | Pure formatting (`HH:MM`, `MM:SS`, `+MM:SS`, round-up/floor) and `blink_hz` (0.5/1/2 Hz). |
| `src/dbus.rs` | zbus service: methods, change-only `StateChanged`, single `BreakEnded`, 1 s loop. |
| `src/main.rs` | `quiet-clock-daemon`: builds an Idle `Core` with the default config, serves D-Bus, stops on SIGTERM/SIGINT. |

## Using the core

- `Core::new(Config::default(), BoottimeClock::new())` starts in Idle and shows
  `00:30`. There is no restore path.
- Commands decide on the *derived* state at the clock's current time and are no-ops
  where the ISA forbids a transition (ISC-8).
- Reads (`state_now`, `view`, `display_at`) derive everything from
  `phase_started_boottime_ms` + `duration_ms`; time passing never needs a tick.
- `advance(now)` materializes time-driven transitions (`FocusFinished`,
  `OvertimeEntered { break_id, first_time }`). `dbus::serve` emits `BreakEnded`
  only for `first_time`, and the in-memory `overtime_notified` flag guarantees it
  once per break per session (ISC-16).
- `view()` is the one derived view every reply/signal uses, so the extension never
  computes time.
- `set_config` changes the durations for the rest of the session; a running phase
  keeps its duration snapshot, and a daemon restart returns to the defaults.

## D-Bus

`dbus::serve(core)` owns `org.quietclock.Core` and returns only on SIGTERM/SIGINT.
It must be run on a tokio runtime (the binary uses `#[tokio::main]`). zbus 6 was
chosen over rustbus because the `#[zbus::interface]` macro generates the service,
introspection and client proxies from one declaration, and it is pure Rust (no
libdbus), keeping the "no GNOME libraries" `ldd` check true. The crate therefore
needs Rust 1.89.

Integration tests (`tests/dbus_service.rs`) start a private `dbus-daemon` per test,
so they never touch the real session bus and run in parallel with `cargo test`.

## Build

```sh
cargo build --manifest-path core/Cargo.toml
cargo test  --manifest-path core/Cargo.toml
```
