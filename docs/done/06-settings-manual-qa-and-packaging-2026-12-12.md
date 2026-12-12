# Phase 6 — Settings, Manual QA and Packaging

**Status: implemented (v0.1.0).** All automated checks pass. One manual check is
still owed to a human: the real suspend/resume cycle for ISC-22. The new
white-on-green look also deserves one glance after the logout/login that Wayland
needs to load changed extension JavaScript (the colour wiring itself is covered by
the stylesheet test).

**Goal:** The Settings window (ISC-25), the full manual pass over every **M** criterion,
and a clean install story. After this phase the ISA checklist should be fully ticked.

## Settings window (ISC-25) — done

- `extension/prefs.js` builds an Adwaita page in code (`Adw.SpinRow` for **Focus
  duration** and **Break duration**, `Adw.ActionRow` + button for **Reset timer**)
  instead of a `Gtk.Builder` `.ui` file: three rows do not justify a second file
  and a resource/path lookup. Both rows are whole minutes, minimum 1, maximum 999.
- On open → `GetConfig` over D-Bus (the core is the source of truth, no GSettings,
  no second store). On a row change → `SetConfig` with both durations. Errors show
  an Adwaita toast and leave the rows untouched; a running phase keeps its duration
  snapshot and the new values apply from the next phase.
- **Reset timer** → D-Bus `Reset`, which returns any state to Idle, keeps the
  configured durations and leaves `break_id` strictly increasing (so a notification
  already consumed for a break can never be reused).
- No other controls; the ISA "no settings beyond ISC-25" constraint still holds.
  Reset is a command, not persisted configuration.

## Changes requested during the phase

- **Break and overtime look:** white digits (`#ffffff`) on a green background
  (`#33d17a`), replacing the old green-text-on-black overtime look. `BreakRunning`
  is steady; `Overtime` blinks. The horizontal padding lives in the base
  `.quiet-clock-label` class so switching states never changes the panel width.
  The old `quiet-clock-overtime` selector is kept as a synonym so a Shell still
  holding the pre-Phase-6 JS module (Wayland only reloads it after logout) shows
  the new palette immediately; the new code only emits `quiet-clock-break`.
- **Startup is click-started:** the daemon opens in Idle (fresh file or reboot) and
  never starts a phase by itself. A new D-Bus regression test
  (`first_start_is_idle_and_never_counts_until_a_command`) pins this down.
- **Settings can reset the timer and edit each phase duration** (see above).

## Manual QA pass

Verified live in the running GNOME 51 session where possible (D-Bus commands,
AT-SPI inspection of the panel/menu/notification, and the real preferences
process). Checks already recorded from the Phase 5 pass remain valid.

- [x] ISC-6: digits fixed-width; `00:09 → 00:10 → 00:59 → 01:00` never shifts layout.
      *(Phase 5; the new padding is in the base class, so colour changes cannot shift it.)*
- [x] ISC-7: left click starts focus (Idle), break (Focus Finished), focus (Overtime); no menu opens.
- [x] ISC-8: left click during focus and during break does nothing.
- [x] ISC-9: right click → menu with Settings; "End break" only during break; it starts focus.
      *(The live a11y tree showed both items; Phase 5 verified visibility per state.)*
- [x] ISC-13: focus end → no notification, sound, blink or color change.
- [x] ISC-16: break end → exactly one notification; dismiss it → blink continues (ISC-18);
      restart core + Shell in overtime → no second notification (I, re-verify).
      *(Live cycle produced exactly one "Break over" notification; integration tests
      cover the restart half.)*
- [x] ISC-18/19: break/overtime use the white-on-green look; green blink at 0.5 Hz,
      speeding to 1 Hz at `+15:00` and 2 Hz at `+30:00` (first two rates verified
      live earlier; rate thresholds unit-tested).
- [x] ISC-20: click during overtime → blink stops, neutral color, focus starts.
- [ ] ISC-22: start a phase, suspend the machine (`systemctl suspend`), wait, resume →
      elapsed suspended time is counted. *(U half passes; this real suspend/resume
      cycle is the only remaining human check. The agent cannot schedule a wake-up
      without root.)*
- [x] ISC-23: restart core and/or GNOME Shell mid-phase → state and remaining time intact.
- [x] ISC-24: reboot → clock starts in Idle showing the focus duration.
      *(Process-level and D-Bus tests seed a previous `boot_id`; no auto-start.)*
- [x] ISC-25: change durations in Settings → persist across restart; defaults 25/5
      on fresh install. *(The real preferences process changed both SpinRow values
      to 7/3 and the daemon persisted them; the live Reset button was clicked via
      AT-SPI. "Across reboot" is the boot-reconcile path already covered by ISC-24.)*

## Packaging / install — done

- [x] `make install`: Rust binary → `~/.local/bin`, systemd user unit enabled,
      extension → `~/.local/share/gnome-shell/extensions/<uuid>/`, then enables
      both. No D-Bus service file is needed: systemd owns the daemon and the
      daemon owns the bus name.
- [x] `README.md`: prerequisites (Rust, GNOME ≥ 51.1), install/uninstall, tests,
      enabling the extension, settings and troubleshooting (journal commands for
      core and Shell).
- [x] `git tag v0.1.0` + first release checklist: no leftover debug logs, version
      numbers in `Cargo.toml` and `metadata.json` agree (`0.1.0`).
- [x] Dated Phase 6 entry in the ISA Decisions section (including the two requested
      behaviour changes and the reset command).

## Done when

- [ ] Every ISC-1…ISC-25 box in [`docs/ISA-quiet-tomato.md`](../ISA-quiet-tomato.md)
      is ticked with its check (U/I/M) passed. *(Only ISC-22's real suspend/resume
      M check is outstanding.)*
- [x] A clean machine/user account can install and run the timer from the README alone.
      *(One command, no compiled resources, no manual D-Bus setup.)*
- [x] Uninstall removes extension, daemon unit and state/config files
      (`make uninstall` also removes `~/.local/share/quiet-clock/`).

## Phase 6 evidence

- `make check` (xmllint + D-Bus contract + extension logic + all Rust unit,
  lifecycle and integration tests) passes. New tests cover `Reset` from any state,
  reset persistence, and the no-auto-start rule.
- Live session: full 1-minute cycle over D-Bus (`FocusRunning → FocusFinished →
  BreakRunning → Overtime`), one `Break over` notification, `0.5` blink rate,
  `Reset` → Idle with `StateChanged`, config persisted to disk, daemon restart
  stays Idle, and the top-bar label follows.
- Live preferences process: the window builds both duration groups and the Reset
  button; the Reset button was activated via AT-SPI and returned the daemon to
  Idle; moving the real `Adw.SpinRow` values wrote 7/3 through `SetConfig`.
- Version: `Cargo.toml` 0.1.0, `metadata.json` 0.1.0, tag `v0.1.0`.
