# quiet-clock-core

Rust crate behind Quiet Clock. Deliberately free of GNOME, D-Bus and filesystem
dependencies in its pure part, so the same core can later drive other front-ends
(see `docs/ISA-quiet-tomato.md`, Decisions).

## Status (Phase 2)

The timer behaviour exists as pure, clock-injected logic; there is no daemon loop,
no file I/O and no D-Bus yet.

| File | Contents |
|---|---|
| `src/lib.rs` | Identities shared with D-Bus and storage (service name, path, interface, data dir, file name). |
| `src/clock.rs` | `Clock` trait, `BoottimeClock` (`CLOCK_BOOTTIME`), test-only `FakeClock`. |
| `src/state.rs` | Five state names plus `Core`: commands `start_focus` / `start_break` / `end_break` / `set_config`, derivation `state_at` / `view`, `Transition`, `View`. |
| `src/display.rs` | Pure formatting (`HH:MM`, `MM`, `+MM:SS`, round-up/floor) and `blink_hz` (0.5/1/2 Hz). |
| `src/persist.rs` | The `state.json` contract types (`PersistedState`, `Config`), defaults 25/5, validation and load rules. |
| `src/main.rs` | `quiet-clock-daemon` stub, now exercising the core; Phase 3 turns it into the real daemon. |

## Using the core

- `Core::new(config, BoottimeClock::new())` starts Idle. `Core::from_persisted(record,
  clock)` restarts a phase (Phase 3 adds the boot-id check first) and
  `to_persisted(boot_id)` renders the record.
- Commands decide on the *derived* state at the clock's current time and are no-ops
  where the ISA forbids a transition (ISC-8).
- Reads (`state_now`, `view`, `display_at`) derive everything from
  `phase_started_boottime_ms` + `duration_ms`; time passing never needs a tick.
- `advance(now)` materializes time-driven transitions (`FocusFinished`,
  `OvertimeEntered { break_id, first_time }`). On its 1 s loop the daemon calls it;
  when `first_time` is true it must persist `overtime_notified` before emitting
  `BreakEnded` (ISC-16).

## Planned modules

- Phase 3: `storage.rs` (atomic load/save), `boot.rs` (boot id / reboot reset), real
  daemon loop in `main.rs`.
- Phase 4: `dbus.rs` (service per `dbus/org.quietclock.Core.xml`).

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
