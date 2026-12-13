# D-Bus contract — `org.quietclock.Core`

Date: 2026-12-12 · Contract version: 1 · Machine-readable source: [`org.quietclock.Core.xml`](org.quietclock.Core.xml)

`Reset` was added in Phase 6 for the Settings window; the rest of the contract is
unchanged since Phase 1.

The Rust daemon owns this name on the **session bus**; the GNOME extension is a thin
client. All timekeeping lives in the core: the extension only renders the strings and
rates it receives and forwards clicks.

| Item | Value |
|---|---|
| Bus name | `org.quietclock.Core` |
| Object path | `/org/quietclock/Core` |
| Interface | `org.quietclock.Core` |
| Implementation | Phase 4, `core/src/dbus.rs` (zbus 6), owned by `quiet-clock-daemon` |

Rust mirrors these constants in `core/src/lib.rs`
(`DBUS_SERVICE_NAME`, `DBUS_OBJECT_PATH`, `DBUS_INTERFACE_NAME`).

## State vocabulary

One vocabulary, verbatim, everywhere (D-Bus and Rust enum):
`Idle | FocusRunning | FocusFinished | BreakRunning | Overtime`.

## Methods

### `GetState() → (s state, s display, d blink_hz)`

Derived values **at call time**, so the extension never computes time itself.
`display` is the exact top-bar text (`00:30` for focus, `05:00` for a break,
`+00:00` for overtime, …).
`blink_hz` is `0.0` outside overtime, otherwise `0.5`, `1.0` or `2.0`
(the rate the extension should blink at right now).

### `StartFocus()`

Idle → focus. FocusFinished → focus. Overtime → focus (also stops the blink, ISC-20).
No-op while focus or break is counting down (ISC-8), and a no-op in `BreakRunning`
(ending a break early is `EndBreak`).

### `StartBreak()`

FocusFinished → break. No-op in every other state.

### `EndBreak()`

`BreakRunning` or `Overtime` → focus. Defined as equivalent to `StartFocus`, so a
redundant double click is harmless.

### `Reset()`

Any state → `Idle`, discarding the current phase (the Settings window's **Reset
timer** button). The configuration is untouched: Idle shows the configured focus
duration again and waits for a click. `break_id` keeps increasing, so an
already-notified break can never be reused by a future one (ISC-16). Resetting an
idle timer is a silent no-op.

### `GetConfig() → (u focus_minutes, u break_minutes)`

Configuration in effect for the current daemon session.

### `SetConfig(u focus_minutes, u break_minutes)`

Whole minutes, each ≥ 1. Validates, applies for the current session, then emits
`StateChanged` (the Idle display follows the new focus duration). The values reset
to the defaults when the daemon restarts. Invalid values are rejected without side
effects via the error `org.quietclock.Core.Error.InvalidConfig` (ISA constraint: no
settings beyond these two, ISC-25).

## Signals

### `StateChanged(s state, s display, d blink_hz)`

Emitted on every state transition **and** whenever `display` or `blink_hz` changes.
The daemon re-evaluates internally once per second and emits only on change, which is
what satisfies ISC-5: focus changes about once a minute, while a break and overtime
change once per second (their displays include seconds). The extension renders the
latest signal after one initial `GetState()`.

### `BreakEnded(t break_id)`

Emitted **exactly once** per break, at the moment overtime begins, after the
in-memory `overtime_notified` flag has been set, so a repeated evaluation cannot
produce a second notification. The guarantee is per daemon session: nothing is
persisted, so a daemon restart begins Idle and cannot re-notify (ISC-16). `break_id`
is the incrementing id from the daemon; the extension may use it to correlate, but
must not react twice to the same id.

## Invariants kept by the daemon

- No signal is emitted when nothing observable changed (ISC-5).
- Focus completion emits only a `StateChanged` with `display = "00:00"`: no
  `BreakEnded`, no `blink_hz` (ISC-13).
- `blink_hz > 0` if and only if `state == "Overtime"` (ISC-18/19/20).
- Commands are idempotent from the client's point of view: repeated clicks during a
  countdown change nothing and emit nothing (ISC-8). `Reset` in `Idle` emits nothing
  either.

## Quick manual check (Phase 4 is implemented)

```sh
make demo   # private bus, fresh Idle daemon, runs in a few seconds
```

Against your real session bus (`make run-daemon` first):

```sh
gdbus introspect --session \
  --dest org.quietclock.Core \
  --object-path /org/quietclock/Core

gdbus call --session --dest org.quietclock.Core \
  --object-path /org/quietclock/Core \
  --method org.quietclock.Core.GetState

gdbus monitor --session --dest org.quietclock.Core
```
