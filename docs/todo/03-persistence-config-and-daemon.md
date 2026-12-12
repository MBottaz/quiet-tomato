# Phase 3 — Persistence, Config and Daemon Lifecycle

**Goal:** The core survives restarts/crashes of itself and of GNOME Shell, counts
suspended time, and resets to Idle after a reboot (ISC-22–24). Settings persist (ISC-25, core side).

## Design

- **State file:** pretty-printed JSON/TOML (format fixed in Phase 1) in the XDG state
  dir, e.g. `~/.local/state/quiet-clock/state.json`. Written **atomically**
  (write temp file + `rename`) on every transition and on first overtime second,
  so a crash mid-write never corrupts it.
- **Config file:** same directory (or XDG config dir — see overview Q2):
  `focus_minutes` (default 25), `break_minutes` (default 5), whole minutes only,
  validated on load (reject 0/negative/non-integer → fall back to defaults, log warning).
- **Boot detection:** store the current `boot_id` (`/proc/sys/kernel/random/boot_id`
  or `btime` from `/proc/stat`) alongside state. On startup, if it differs from the
  running boot → discard persisted phase, start in `Idle` (ISC-24). `CLOCK_BOOTTIME`
  values are meaningless across boots, so timestamps must never be reused after reboot.
- **Overtime-notified flag:** persisted per break (`break_id` + `overtime_notified: bool`),
  set the first time overtime is entered. This is what makes ISC-16 ("never repeated
  for that break, even after a restart") enforceable — the D-Bus layer (Phase 4) only
  emits the notification signal when this flag flips false→true.
- **Daemon:** `core/src/main.rs` binary that loads state, prints nothing, handles
  SIGTERM gracefully. Start method: systemd user service
  (`core/systemd/quiet-clock.service`, `WantedBy=default.target`) **or** autostart
  `.desktop` — pick one in this phase and document why. No GNOME libraries linked.

## ISC covered

ISC-22 (CLOCK_BOOTTIME counts suspend — production clock + test) ·
ISC-23 (state/timing survive core crash/restart — reload from file) ·
ISC-24 (reboot → Idle) · ISC-25 (config defaults + persistence, core side) ·
ISC-16 infrastructure (persisted `overtime_notified`).

## Tasks

- [ ] `core/src/storage.rs`: load/save state + config, atomic write, corrupt-file recovery
      (corrupt/missing → Idle + default config, never panic).
- [ ] `core/src/boot.rs`: read current boot identity; `needs_reset(persisted) -> bool`.
- [ ] `core/src/main.rs`: load-on-start, boot check, save-on-transition, SIGTERM handler.
- [ ] Unit/integration tests (fake clock + temp dirs):
  - [ ] ISC-23: persist mid-focus → "restart" (new Core from file) → same remaining time.
  - [ ] ISC-23: persist in overtime → restart → overtime continues, notified flag still set.
  - [ ] ISC-24: persisted state with a *different* boot_id → starts Idle, ignores timestamps.
  - [ ] ISC-25: missing config → 25/5; custom config round-trips; invalid values → defaults.
  - [ ] ISC-22: production clock uses `CLOCK_BOOTTIME` (assert via code review + a
        `clock_gettime(CLOCK_BOOTTIME)` smoke test; full suspend check is manual in Phase 6).
- [ ] systemd user unit or autostart entry + `systemctl --user enable --now` instructions.

## Done when

- [ ] Kill the daemon mid-focus and mid-overtime; on restart it resumes correctly (I).
- [ ] Simulated reboot (changed boot_id) resets to Idle (U).
- [ ] `ldd` on the daemon shows no GNOME/Shell libraries; it runs headless.
