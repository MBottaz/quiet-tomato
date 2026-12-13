# Quiet Clock — Build Plan Overview

Source of truth: [`docs/ISA-quiet-tomato.md`](../docs/ISA-quiet-tomato.md) v0.2 (criteria ISC-1 … ISC-25).

> **Historical plan.** Phases 1–6 describe what was built at the time. Persistence was later
> dropped in favour of an in-memory timer; see [simpler-2026-12-13.md](../done/simpler-2026-12-13.md).
This folder is the phased implementation plan. Tick a box in the ISA only when its check passes
(**U** = core unit test with fake clock, **I** = integration test over D-Bus, **M** = manual check in GNOME).

## Architecture (from ISA constraints)

```
┌─────────────────────────────────────────────────┐
│ Rust core (background daemon, no GNOME dep)     │
│  - owns: state machine, timekeeping, config     │
│  - CLOCK_BOOTTIME timestamps, never tick counts │
│  - persisted state + config (survives restart)  │
│  - exposes D-Bus service on the session bus     │
└──────────────────┬──────────────────────────────┘
                   │ D-Bus (GetState / Start* / SetConfig / signals)
┌──────────────────┴──────────────────────────────┐
│ GNOME Shell extension (thin GJS client)         │
│  - owns: top-bar display, click/menu, blink,    │
│    notification, Settings window                │
│  - no state or timekeeping of its own           │
└─────────────────────────────────────────────────┘
```

Rules that shape every phase: top bar shows the timer only (no labels/icons/bars);
no floating windows except Settings; no sounds/overlays/animation except the overtime blink;
no gamification, stats, history, forced cycles, cloud, accounts or network; no settings
beyond ISC-25 (focus + break durations, whole minutes).

## Phase map

| Phase | File | Focus | ISC covered |
|---|---|---|---|
| 1 | [01-scaffolding-and-contracts.md](../done/01-scaffolding-and-contracts-2026-12-12.md) ✔ 2026-12-12 | Repo layout, D-Bus + persistence contracts, build/test tooling | — (enables all) |
| 2 | [02-rust-core-state-machine-2026-12-12.md](../done/02-rust-core-state-machine-2026-12-12.md) ✔ 2026-12-12 | Pure state machine, display formatting, fake-clock unit tests | ISC-1–4, 10–12, 14, 15, 17, 19 (rate logic), 21 |
| 3 | [03-persistence-config-and-daemon-2026-12-12.md](../done/03-persistence-config-and-daemon-2026-12-12.md) ✔ 2026-12-12 | State/config storage, reboot detection, daemon lifecycle | ISC-22–25 (core side), 16 (persisted notified flag) |
| 4 | [04-dbus-service-2026-12-12.md](../done/04-dbus-service-2026-12-12.md) ✔ 2026-12-12 | D-Bus service (zbus), change-only signals, integration tests | ISC-5, 20, 23, 24 (I; ticked); 7, 8, 16, 25 (I half) |
| 5 | [05-gnome-extension-ui-2026-12-12.md](../done/05-gnome-extension-ui-2026-12-12.md) ✔ 2026-12-12 | Top-bar widget, clicks, menu, blink, notification | ISC-5–9, 13, 16, 18–20 |
| 6 | [06-settings-manual-qa-and-packaging-2026-12-12.md](../done/06-settings-manual-qa-and-packaging-2026-12-12.md) ✔ 2026-12-12 | Settings window, full manual pass, install/packaging | ISC-9, 13, 18, 19, 22, 25; final ISC sweep (ISC-22 suspend M still owed) |

Hardware (physical analogue clock) is explicitly **out of scope** — the reusable Rust
core is kept GNOME-free so that path stays open later (ISA Decisions).

## Working agreement

- One phase at a time, in order. A phase is done when its "Done when" list is checked,
  not when code merely exists.
- Each phase file lists its own scope, tasks, tests and exit criteria — keep them updated
  as the implementation diverges from the plan, and append dated decisions to the ISA.
- No new settings, features or UI decoration without updating the ISA first.

## Open questions — all resolved in Phase 1

Answers are recorded in [`../ISA-quiet-tomato.md`](../ISA-quiet-tomato.md#decisions)
(2026-12-12 entry).

1. **D-Bus / app identity** — resolved: `org.quietclock.Core` (name, interface and
   object path `/org/quietclock/Core`); extension UUID `quiet-clock@quietclock.org`
   (local-only, rename before any public release).
2. **Config/state location** — resolved: everything in one removable directory,
   `~/.local/share/quiet-clock/state.json` (state + config in one file, no GSettings).
3. **Rust toolchain** — resolved: distro `cargo`/`rustc` 1.100 are installed; minimum
   GNOME is the installed 51.1 (`shell-version: ["51"]`).
4. **Suspend test** — resolved: a real suspend/resume cycle is acceptable; it is part
   of the Phase 6 manual pass.
5. **Distribution** — resolved: local install only, one footprint; `make install`
   (Phase 6) and `make uninstall` remove the extension, the daemon unit and the data
   directory.
