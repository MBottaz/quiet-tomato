# quiet-clock-core

Rust crate behind Quiet Clock. Deliberately free of GNOME, D-Bus and filesystem
dependencies in its pure part, so the same core can later drive other front-ends
(see `docs/ISA-quiet-tomato.md`, Decisions).

## Status (Phase 1)

No timer logic yet. Present:

| File | Contents |
|---|---|
| `src/lib.rs` | Identities shared with D-Bus and storage (service name, path, interface, data dir, file name). |
| `src/state.rs` | The five state names as a serde enum, with helpers `is_counting_down()` / `is_overtime()`. |
| `src/persist.rs` | The `state.json` contract types (`PersistedState`, `Config`), defaults 25/5, validation and load rules. |
| `src/main.rs` | `quiet-clock-daemon` stub; Phase 3 turns it into the real daemon. |

## Planned modules

- Phase 2: `clock.rs` (`CLOCK_BOOTTIME` trait + fake clock), state machine in
  `state.rs`, `display.rs` (formatting, blink rate).
- Phase 3: `storage.rs` (atomic load/save), `boot.rs` (boot id / reboot reset).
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
