# Persistence format (Phase 1 contract)

Date: 2026-12-12 · Format version: **1** · Reference types: `core/src/persist.rs`

## Where

Everything the project persists lives in **one directory**, so uninstalling means
deleting a single tree (overview Q2/Q5):

```
${XDG_DATA_HOME:-$HOME/.local/share}/quiet-clock/
└── state.json
```

`QUIET_CLOCK_DATA_DIR` overrides the directory (used by tests; also handy for a
portable/second instance). There is no separate config file and no GSettings schema:
the core is the single source of truth, and the Settings window (Phase 6) edits it
over D-Bus.

## Why one file

State and configuration change together (changing focus duration while idle changes
what is displayed), are read together at startup, and are written rarely (once per
phase transition). One atomic file is simpler to keep consistent than two, and it
matches the "whole project in one removable directory" requirement.

## Format

Pretty-printed JSON, UTF-8, one trailing newline, written atomically
(temp file in the same directory + `rename`, Phase 3). Field names are part of the
contract; unknown fields and unknown states are rejected on load.

```json
{
  "version": 1,
  "boot_id": "7f1c0f2e-3a4b-4c5d-8e9f-0a1b2c3d4e5f",
  "state": "FocusRunning",
  "phase_started_boottime_ms": 5234567,
  "duration_ms": 1500000,
  "break_id": 3,
  "overtime_notified": false,
  "config": {
    "focus_minutes": 25,
    "break_minutes": 5
  }
}
```

| Field | Type | Meaning |
|---|---|---|
| `version` | `u32` | On-disk format version. `1` now; unknown versions are refused (fall back to Idle + defaults, log a warning). |
| `boot_id` | string | Contents of `/proc/sys/kernel/random/boot_id` when the phase started. Differs on startup ⇒ machine rebooted ⇒ discard the phase, start `Idle` (ISC-24). |
| `state` | string | One of `Idle`, `FocusRunning`, `FocusFinished`, `BreakRunning`, `Overtime` — the same vocabulary as the Rust enum and the D-Bus API. |
| `phase_started_boottime_ms` | `u64` | `CLOCK_BOOTTIME` in milliseconds at phase start. `0` in `Idle`. Every displayed value is derived from this, never from tick counting (ISC-21) and it includes suspended time (ISC-22). |
| `duration_ms` | `u64` | Snapshot of the phase duration taken at phase start, so changing the config mid-phase only affects the next phase. `0` in `Idle`. |
| `break_id` | `u64` | Incremented when a break starts; `0` before the first break. Scopes `overtime_notified`. |
| `overtime_notified` | bool | Set (and persisted) the first time overtime begins for `break_id`. Makes the break-end notification fire at most once per break, even across restarts (ISC-16). |
| `config.focus_minutes` | `u32` | Focus duration, whole minutes, ≥ 1, default 25 (ISC-25). |
| `config.break_minutes` | `u32` | Break duration, whole minutes, ≥ 1, default 5 (ISC-25). |

Idle example (fresh install, or after a reboot):

```json
{
  "version": 1,
  "boot_id": "7f1c0f2e-3a4b-4c5d-8e9f-0a1b2c3d4e5f",
  "state": "Idle",
  "phase_started_boottime_ms": 0,
  "duration_ms": 0,
  "break_id": 0,
  "overtime_notified": false,
  "config": {
    "focus_minutes": 25,
    "break_minutes": 5
  }
}
```

## Load rules (Phase 3 implements, Phase 1 fixes)

1. Missing file → `Idle`, default config, normal first-run.
2. Malformed JSON, unknown field/state, unsupported `version`, invalid config
   (`0` minutes) or incoherent phase fields (`state != Idle` with
   `duration_ms == 0`; `BreakRunning`/`Overtime` with `break_id == 0`) → `Idle`
   with default config, log a warning, never panic.
3. `boot_id` mismatch, or an unreadable boot identity while a phase is stored →
   `Idle`, keep cached `config`? **No**: keep the parsed `config` (settings should
   survive a reboot, ISC-25) and discard only the phase fields. Timestamps are never
   reused across boots. An `Idle` record is not treated as a reboot; its stale boot
   id and phase fields are normalized instead.
4. `state != Idle` → derive the current state from the timestamps on first read;
   a phase whose end already passed while the daemon was down advances normally
   (focus → `FocusFinished`, break → `Overtime`), it does not restart.

## Write rules (Phase 3 implements)

- Atomically, on every transition (start focus, start break, focus finished,
  overtime entered) and when the config changes.
- Atomically, once at daemon startup, to normalize the record (boot id, Idle phase
  fields) and to persist a phase that ended while the daemon was down.
- `overtime_notified` is persisted **before** `BreakEnded` is emitted over D-Bus.
- No write is needed for the passing of time itself: all of it is derived.

## Boot identity

The value of `boot_id` is read from `/proc/sys/kernel/random/boot_id`. If procfs is
not available the daemon falls back to `btime <seconds>` from `/proc/stat`; if
neither is readable it cannot prove the timestamps belong to this boot and discards
any stored phase. `CLOCK_BOOTTIME` restarts at zero on each boot, so a persisted
timestamp from another boot would otherwise pin the countdown forever.
