# Phase 4 — D-Bus Service

**Goal:** Expose the Phase 2–3 core over the session bus exactly per the Phase 1
contract, with integration tests proving the extension's view of the world (ISC-5, 7, 8, 16, 20, 23, 25).

## Design

- Rust side: `zbus` (async) or `rustbus` — choose in this phase, note in core README.
  Service name/interface from Phase 1 (proposed `org.quietclock.Core`), session bus,
  owned by the daemon from Phase 3.
- Methods (thin wrappers over the pure core — no logic duplicated here):
  - `GetState() -> (state: s, display: s, blink_hz: d)` — returns the *derived* state
    and display at call time, so the extension never computes time itself.
  - `StartFocus()`, `StartBreak()`, `EndBreak()` (= `StartFocus`) — commands; no-ops
    while a countdown is running (ISC-8 is enforced here *and* in the core).
  - `GetConfig() -> (focus_minutes: u32, break_minutes: u32)`,
    `SetConfig(focus_minutes, break_minutes)` — validates whole minutes ≥ 1, persists,
      emits `StateChanged` (Idle display may change).
- Signals:
  - `StateChanged(state, display)` — emitted on every transition **and** whenever the
    displayed value changes. The daemon re-evaluates on a 1 s timer internally and
    emits only on change → this is what satisfies ISC-5 (outside overtime the value
    changes once a minute; in overtime once a second). The extension just renders
    the latest signal (plus one initial `GetState`).
  - `BreakEnded(break_id)` — emitted **exactly once** when overtime begins, driven by
    the persisted `overtime_notified` flag from Phase 3 (ISC-16). Never re-emitted
    for the same `break_id`, including after restarts.
- Errors: invalid config, unknown command arguments → D-Bus error replies, daemon stays up.

## ISC covered

ISC-5 (change-only updates) · ISC-7/8 (click commands over D-Bus) ·
ISC-16 (single notification signal per break) · ISC-20 (starting focus stops blink —
core reports non-overtime state) · ISC-23 (restart recovery visible over D-Bus) ·
ISC-25 (`Get/SetConfig` round-trip).

## Tasks

- [ ] `core/src/dbus.rs`: service registration, method/signal implementations.
- [ ] Wire the 1 s internal re-evaluation loop + change detection → `StateChanged`.
- [ ] Wire overtime entry → persist flag → `BreakEnded` (order matters: persist first).
- [ ] Integration tests (real session bus, e.g. `dbus-run-session` + a small test client
      in Rust or Python/gi):
  - [ ] ISC-5: during focus, signals arrive ~once/minute with changing values, not 1/s.
  - [ ] ISC-5: in overtime, signals arrive 1/s.
  - [ ] ISC-7/8: D-Bus `StartFocus`/`StartBreak`/`EndBreak` drive the same transitions as
        the unit tests; redundant calls are no-ops.
  - [ ] ISC-16: `BreakEnded` fires once; daemon restart in overtime → no second firing.
  - [ ] ISC-20: `StartFocus` from overtime → state FocusRunning, `blink_hz = 0`.
  - [ ] ISC-25: `SetConfig(30, 10)` → `GetConfig` returns 30/10; survives daemon restart.
  - [ ] ISC-23: kill/restart daemon mid-countdown → `GetState` still correct.
- [ ] `busctl introspect` / `gdbus introspect` output matches the Phase 1 XML.

## Done when

- [ ] All integration tests above pass under `dbus-run-session`.
- [ ] The D-Bus API doc (Phase 1) is updated to match the implementation exactly.
- [ ] A hand-rolled client (`gdbus call`) can drive a full cycle: focus → break → overtime → focus.
