# Phase 2 — Rust Core State Machine (Pure Logic)

**Goal:** All timer behaviour as a pure, clock-injected Rust library with exhaustive
fake-clock unit tests — no D-Bus, no files, no GNOME. This is where most ISC criteria pass.

## Design

- `clock` trait: `fn now_boottime_ms() -> u64`, backed in production by `CLOCK_BOOTTIME`
  (via `libc::clock_gettime`) and in tests by a manually-advanced fake clock.
  **Never** use `std::time::Instant` (does not count suspend on Linux — ISC-22) and
  never count ticks (ISC-21): every value is derived from stored timestamps.
- State machine (transitions only via explicit commands + time derivation):

  ```
  Idle --StartFocus--> FocusRunning --(t>=end)--> FocusFinished --StartBreak--> BreakRunning
  Idle <--(reboot)--------- FocusFinished --StartFocus--> FocusRunning
  BreakRunning --(t>=end)--> Overtime --StartFocus/EndBreak--> FocusRunning
  BreakRunning --EndBreak--> FocusRunning
  ```

- `display(now) -> String` per state:
  - Idle / FocusRunning / FocusFinished: `HH:MM`, zero-padded, countdown **rounded up**
    to the next whole minute (`ceil(remaining / 60s)`); FocusFinished stays `00:00` forever.
  - BreakRunning: `MM` under 1 h, else `HH:MM`, same round-up rule.
  - Overtime: `+MM:SS` counting up each second from `+00:00`, rounded **down**;
    minutes pass 59 (`+75:03`), no hour component.
- Blink-rate helper (pure): `blink_hz(overtime_secs) -> 0.5 | 1.0 | 2.0`
  (0.5 Hz; 1 Hz from `+15:00`; 2 Hz from `+30:00` — capped at 2 Hz per ISA).
- `StartFocus`/`StartBreak` while already running: no-op (returns current state) —
  the core must be safe against the extension sending redundant clicks (ISC-8).
- Changing config mid-phase: duration snapshot is taken at phase start; new durations
  apply from the next phase (record this decision; simplest consistent semantics).

## ISC covered

ISC-1, 2, 3, 4 (formatting) · ISC-10, 11, 12, 14, 15 (states/transitions) ·
ISC-17 (overtime format) · ISC-19 (rate thresholds, logic only) · ISC-21 (timestamp derivation).

## Tasks

- [x] `core/src/clock.rs`: `Clock` trait, `BoottimeClock`, `FakeClock` (test-only).
- [x] `core/src/state.rs`: state enum, `Core` struct holding state + timestamps + config,
      commands `start_focus`, `start_break`, `end_break`, derived `state_at(now)`.
- [x] `core/src/display.rs`: `format_display(state, now) -> String` + `blink_hz`.
- [x] Unit tests (all **U**, fake clock) — at minimum:
  - [x] ISC-1: 10 min left → `00:10`; 25 min idle → `00:25`; 90 min → `01:30`.
  - [x] ISC-2: break 45 min → `45`; break 75 min → `01:15`.
  - [x] ISC-3: 24:59 remaining → `00:25` (rounds up); exactly 24:00 → `00:24`.
  - [x] ISC-4: no seconds anywhere except overtime.
  - [x] ISC-10–12: Idle does not count; focus counts down; at zero → FocusFinished, pinned `00:00`.
  - [x] ISC-14/15: break counts down; at zero → Overtime.
  - [x] ISC-17: `+00:00` at start, `+00:01` after 1 s (floor), `+75:03` at 4503 s.
  - [x] ISC-19: 0.5 Hz at 14:59, 1 Hz at 15:00, 2 Hz at 30:00 and beyond.
  - [x] ISC-21: jumping the fake clock (no intermediate ticks) yields the same state/display.
  - [x] Redundant `start_*` while running is a no-op (supports ISC-8).

## Done when

- [x] `cargo test` covers every ISC listed above and passes.
- [x] No dependency on D-Bus, files, or GNOME in the state-machine module (pure library).
- [x] Display/state behaviour is fully specifiable from the tests alone.

## Result (2026-12-12)

Delivered: `core/src/clock.rs` (`Clock`, `BoottimeClock`, test-only `FakeClock`),
`core/src/state.rs` (`Core`, `Transition`, `View` plus the command/derivation logic),
`core/src/display.rs` (`DisplayInput`, `format_display`, `blink_hz`), and **24 new
unit tests**. `cargo test` is 35 green (11 from Phase 1 + 24 new); `make check` passes.

Proven by unit tests: ISC-1, ISC-2, ISC-3, ISC-4, ISC-10, ISC-11, ISC-12, ISC-14,
ISC-15, ISC-17, ISC-21, the redundant-command/no-op behaviour behind ISC-8, and the
ISC-19 rate thresholds (logic only — the M check is Phase 6).

Notes for later phases:

- `Core<C: Clock>` owns the clock by value: the daemon will use
  `Core::new(config, BoottimeClock::new())`, tests use `&FakeClock`.
- `advance(now)` returns `Transition::OvertimeEntered { break_id, first_time }`; when
  `first_time` is true, persist `overtime_notified` **before** emitting `BreakEnded`
  (Phase 4 ordering rule).
- `to_persisted(boot_id)` / `from_persisted(record, clock)` bridge Phases 2 and 3; the
  boot-identity check and atomic file writes stay in Phase 3.
- Added `libc` (only `clock_gettime`). The pure modules remain free of files, D-Bus and
  GNOME.
