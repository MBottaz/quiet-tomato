# Phase 3 — Persistence, Config and Daemon Lifecycle

**Goal:** The core survives restarts/crashes of itself and of GNOME Shell, counts
suspended time, and resets to Idle after a reboot (ISC-22–24). Settings persist (ISC-25, core side).

## Design

- **State file:** pretty-printed JSON (format fixed in Phase 1) at
  `${QUIET_CLOCK_DATA_DIR:-${XDG_DATA_HOME:-~/.local/share}/quiet-clock}/state.json`
  — the Phase 1 decision for one removable tree wins over this plan's earlier
  `~/.local/state` sketch. Written **atomically** (temp file in the same directory,
  `fsync`, `rename`, directory `fsync`) on every transition, on config changes and
  once at startup for normalization, so a crash mid-write never corrupts it.
- **Config:** same file and directory (overview Q2), `focus_minutes` (default 25),
  `break_minutes` (default 5), whole minutes only, validated on load (reject
  0/negative/non-integer → fall back to defaults, log warning).
- **Boot detection:** store the current `boot_id` (`/proc/sys/kernel/random/boot_id`
  or `btime` from `/proc/stat`) alongside state. On startup, if it differs from the
  running boot → discard persisted phase, start in `Idle` (ISC-24). `CLOCK_BOOTTIME`
  values are meaningless across boots, so timestamps must never be reused after reboot.
- **Overtime-notified flag:** persisted per break (`break_id` + `overtime_notified: bool`),
  set the first time overtime is entered. This is what makes ISC-16 ("never repeated
  for that break, even after a restart") enforceable — the D-Bus layer (Phase 4) only
  emits the notification signal when this flag flips false→true.
- **Daemon:** `core/src/main.rs` binary that loads state, prints nothing (warnings
  only, to stderr), handles SIGTERM gracefully. Start method chosen: systemd user
  service (`core/systemd/quiet-clock.service`, `WantedBy=default.target`) over a
  GNOME autostart entry — desktop-independent, journald logging, crash restart,
  starts with the user manager and survives a Shell restart. No GNOME libraries
  linked (asserted with `ldd`). A thin `core/src/engine.rs` layer owns
  load/save-around-the-core so Phase 4 can reuse it.

## ISC covered

ISC-22 (CLOCK_BOOTTIME counts suspend — production clock + test) ·
ISC-23 (state/timing survive core crash/restart — reload from file) ·
ISC-24 (reboot → Idle) · ISC-25 (config defaults + persistence, core side) ·
ISC-16 infrastructure (persisted `overtime_notified`).

## Tasks

- [x] `core/src/storage.rs`: load/save state + config, atomic write, corrupt-file recovery
      (corrupt/missing → Idle + default config, never panic).
- [x] `core/src/boot.rs`: read current boot identity; `needs_reset(persisted) -> bool`.
- [x] `core/src/main.rs`: load-on-start, boot check, save-on-transition, SIGTERM handler.
- [x] `core/src/engine.rs`: persistence facade (load → reconcile → advance → save,
      save-before-return on transitions) shared by the daemon and Phase 4.
- [x] Unit/integration tests (fake clock + temp dirs):
  - [x] ISC-23: persist mid-focus → "restart" (new Core from file) → same remaining time.
  - [x] ISC-23: persist in overtime → restart → overtime continues, notified flag still set.
  - [x] ISC-24: persisted state with a *different* boot_id → starts Idle, ignores timestamps.
  - [x] ISC-25: missing config → 25/5; custom config round-trips; invalid values → defaults.
  - [x] ISC-22: production clock uses `CLOCK_BOOTTIME` (assert via code review + a
        `clock_gettime(CLOCK_BOOTTIME)` smoke test; full suspend check is manual in Phase 6).
- [x] systemd user unit or autostart entry + `systemctl --user enable --now` instructions.

## Done when

- [x] Kill the daemon mid-focus and mid-overtime; on restart it resumes correctly (I).
      Verified at process level with a real spawn/SIGKILL/restart test; the D-Bus
      re-check is the Phase 4 integration test.
- [x] Simulated reboot (changed boot_id) resets to Idle (U).
- [x] `ldd` on the daemon shows no GNOME/Shell libraries; it runs headless.

## Result (2026-12-12)

Delivered: `core/src/storage.rs` (path resolution, total loading, atomic saving),
`core/src/boot.rs` (boot identity + reboot rule), `core/src/engine.rs` (the
persistence-aware facade), a rewritten `core/src/main.rs` (1 s loop, SIGTERM/SIGINT,
stderr-only warnings) and `core/systemd/quiet-clock.service` plus
`make install-daemon` / `make uninstall-daemon`.

`cargo test` is 75 green: 70 unit tests (a new storage/boot/engine suite plus the
existing Phase 1–2 suites) and 5 process-level tests in
`core/tests/daemon_lifecycle.rs` that spawn the real daemon, send SIGTERM and
SIGKILL, restart it and check the recovered file — including the `ldd` assertion
that no GNOME/GLib/GJS library is linked. `make check` passes.

How it behaves:

- **Atomic + minimal writes.** One `state.json`, written through a temp file +
  `fsync` + `rename` + directory `fsync`. Startup writes once (normalization); then
  only real transitions and config changes write. A tick that changes nothing and a
  redundant click do not touch the disk (tested by mtime).
- **Total loading.** Missing → first run; malformed, unknown field/state, wrong
  version, 0-minute config, or incoherent phase fields → Idle + defaults with a
  warning, never a panic. An idle file with stale phase fields is normalized rather
  than rejected, so it does not cost the user their config.
- **Reboot.** `/proc/sys/kernel/random/boot_id` (fallback: `btime` in `/proc/stat`)
  is compared with the stored id. A mismatch, or an unreadable identity while a
  phase is stored, zeroes every phase field and keeps the config (ISC-24/25). A
  clean Idle record is not reported as a reboot.
- **Restart/crash.** A phase that ended while the daemon was down advances on the
  next start (focus → FocusFinished, break → Overtime). Overtime resumes with the
  same `break_id` and `overtime_notified: true`, so the Phase 4 `BreakEnded` can
  never fire twice. `Engine::advance()` persists that flag *before* it returns the
  transition.
- **Daemon.** 1 s evaluation loop (all values derived from `CLOCK_BOOTTIME`, never
  from ticks), `sigaction`-handled SIGTERM/SIGINT, exit 0 on stop, ~1.3 MB RSS under
  systemd. `systemctl --user enable --now quiet-clock.service` was run against the
  installed unit, the service came up and wrote `~/.local/share/quiet-clock/`,
  then it was stopped and disabled again so Phases 4–6 can control the service;
  `systemd-analyze --user verify` accepts the unit.

ISA: no criterion was ticked in this phase. ISC-22's **U** half now has production
clock tests (`CLOCK_BOOTTIME` non-zero, monotonic, ≥ `CLOCK_MONOTONIC`) but its **M**
check is Phase 6; ISC-23/24/25 are proven at process level here and will be ticked
after their **I** checks over D-Bus in Phase 4.
