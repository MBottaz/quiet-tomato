# Phase 4 — D-Bus Service

**Goal:** Expose the Phase 2–3 core over the session bus exactly per the Phase 1
contract, with integration tests proving the extension's view of the world (ISC-5, 7, 8, 16, 20, 23, 25).

## Design

- Rust side: **zbus 6** (async, tokio) chosen over rustbus; see the 2026-12-12 Phase 4
  entry in the ISA Decisions and `core/README.md`. Service name/interface from Phase 1
  (`org.quietclock.Core`), session bus, owned by the daemon from Phase 3.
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

- [x] `core/src/dbus.rs`: service registration, method/signal implementations.
- [x] Wire the 1 s internal re-evaluation loop + change detection → `StateChanged`.
- [x] Wire overtime entry → persist flag → `BreakEnded` (order matters: persist first).
- [ ] Integration tests (real session bus, e.g. `dbus-run-session` + a small test client
      in Rust or Python/gi):
  - [x] ISC-5: during focus, signals arrive ~once/minute with changing values, not 1/s.
  - [x] ISC-5: in overtime, signals arrive 1/s.
  - [x] ISC-7/8: D-Bus `StartFocus`/`StartBreak`/`EndBreak` drive the same transitions as
        the unit tests; redundant calls are no-ops.
  - [x] ISC-16: `BreakEnded` fires once; daemon restart in overtime → no second firing.
  - [x] ISC-20: `StartFocus` from overtime → state FocusRunning, `blink_hz = 0`.
  - [x] ISC-25: `SetConfig(30, 10)` → `GetConfig` returns 30/10; survives daemon restart.
  - [x] ISC-23: kill/restart daemon mid-countdown → `GetState` still correct.
  - [x] ISC-24: reboot fixture (different `boot_id`) → `GetState` answers Idle, config kept.
- [x] `busctl introspect` / `gdbus introspect` output matches the Phase 1 XML.

## Done when

- [x] All integration tests above pass under `dbus-run-session`.
- [x] The D-Bus API doc (Phase 1) is updated to match the implementation exactly.
- [x] A hand-rolled client (`gdbus call`) can drive a full cycle: focus → break → overtime → focus.

## Result (2026-12-12)

Delivered: `core/src/dbus.rs` — the zbus service, the change-only `StateChanged`
loop and the single `BreakEnded` — plus a rewritten `core/src/main.rs` that serves it
on the session bus and stops on SIGTERM/SIGINT. `Engine` gained
`take_startup_notification()` so a break that reached overtime while the daemon was
down still gets its one notification once the bus name exists.

`cargo test` is 87 green: 72 unit tests (the Phase 1–3 suites plus the startup
notification and D-Bus error-name mappings) and 15 process-level tests —
5 in `core/tests/daemon_lifecycle.rs` and 10 in `core/tests/dbus_service.rs`
(`cargo test --test dbus_service`, ~8 s). `make check` passes.

How the integration tests work: each test starts its own `dbus-daemon --session
--nofork` and its own daemon process with a temporary data directory, so the suite
never touches the developer's session bus and runs in parallel. Deviating from the
plan's `dbus-run-session` sketch was deliberate: one shared bus makes parallel
daemons fight over the well-known name.

What the tests assert, exactly as the Phase 5 extension will see it:

- **Contract**: the live introspection XML and `dbus/org.quietclock.Core.xml` yield
  identical method and signal members with identical argument names, types and
  directions (compared by a small XML scan, no extra dependency).
- **ISC-5**: a seeded focus 10 minutes in emits nothing for 2.5 s; seeded overtime
  emits ≥3 `StateChanged` in 3.2 s, each with the next `+MM:SS` and `blink_hz 0.5`.
- **ISC-7/8**: Idle only accepts `StartFocus`; `StartBreak`/`EndBreak` there and every
  command during a countdown are no-ops that emit nothing; `FocusFinished` →
  `StartBreak`; `EndBreak` → focus.
- **ISC-16**: a break that ends live fires `BreakEnded` once; a hard restart in
  overtime fires none; a break that ended while the daemon was down fires exactly one
  startup notification, and another restart fires none.
- **ISC-20**: `StartFocus` from overtime → `FocusRunning`, `blink_hz 0.0`, no
  `BreakEnded`.
- **ISC-23**: `StartFocus`, SIGKILL mid-countdown, restart → same `FocusRunning`
  phase and display, still counting.
- **ISC-24**: a record from a previous `boot_id` → `GetState` Idle, config kept.
- **ISC-25**: `SetConfig(30, 10)` round-trip and survives a restart; the Idle display
  becomes `00:30`; `SetConfig(0, 10)` returns
  `org.quietclock.Core.Error.InvalidConfig` and changes nothing.

Manual check: `make demo` (`tools/demo.sh`) runs the real daemon on a private bus with
a throwaway data directory and a break seeded to end two seconds in, then drives it
with `gdbus`: `GetState` while counting, `gdbus monitor` across the break end
(`StateChanged 'Overtime' '+00:00' 0.5` immediately followed by `BreakEnded` id 1),
`StartFocus` back to `FocusRunning`, `SetConfig`/`GetConfig` and the rejected
`SetConfig 0 10`. `gdbus introspect` and `busctl --user introspect` show the contract
members. Instructions for a real session bus are in the top-level README.

ISA: ISC-5, ISC-20, ISC-23 and ISC-24 are now ticked (their **I** checks pass).
ISC-7/8/16/25 **I** halves pass but stay unticked until their **M** checks in
Phases 5–6, per the ISA rule. ISC-22's suspend check remains the Phase 6 manual pass.
