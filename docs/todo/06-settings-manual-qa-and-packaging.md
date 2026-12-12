# Phase 6 — Settings, Manual QA and Packaging

**Goal:** The Settings window (ISC-25), the full manual pass over every **M** criterion,
and a clean install story. After this phase the ISA checklist should be fully ticked.

## Settings window (ISC-25)

- `extension/prefs.js` + `extension/settings.ui` (GTK4/Adwaita via `Gtk.Builder`,
  loaded with `getCurrentFileDir()` — no compiled resources needed for a local install).
- Two spin entries: **Focus duration** (default 25) and **Break duration** (default 5),
  whole minutes, minimum 1. On save → D-Bus `SetConfig`; on open → `GetConfig`
  (the core is the source of truth, not GSettings — keep one store only).
- No other controls. No extra settings anywhere (ISA constraint) — if a setting is
  proposed, it needs an ISA amendment first.

## Manual QA pass (tick the ISA only when each passes in a real GNOME session)

Use 1-minute durations via Settings to keep the pass short, then restore 25/5.

- [ ] ISC-6: digits fixed-width; `00:09 → 00:10 → 00:59 → 01:00` never shifts layout.
- [ ] ISC-7: left click starts focus (Idle), break (Focus Finished), focus (Overtime); no menu opens.
- [ ] ISC-8: left click during focus and during break does nothing.
- [ ] ISC-9: right click → menu with Settings; "End break" only during break; it starts focus.
- [ ] ISC-13: focus end → no notification, sound, blink or color change.
- [ ] ISC-16: break end → exactly one notification; dismiss it → blink continues (ISC-18);
      restart core + Shell in overtime → no second notification (I, re-verify).
- [ ] ISC-18/19: green blink at 0.5 Hz, speeding to 1 Hz at `+15:00` and 2 Hz at `+30:00`
      (verify the first two rates live; 30:00 by short-circuiting the clock or code inspection + timer check).
- [ ] ISC-20: click during overtime → blink stops, neutral color, focus starts.
- [ ] ISC-22: start a phase, suspend the machine (`systemctl suspend`), wait, resume →
      elapsed suspended time is counted. *(Ask the user first — see overview Q4.)*
- [ ] ISC-23: restart core and/or GNOME Shell mid-phase → state and remaining time intact.
- [ ] ISC-24: reboot → clock starts in Idle showing the focus duration.
- [ ] ISC-25: change durations in Settings → persist across reboot; defaults 25/5 on fresh install.

## Packaging / install

- [ ] `make install` (or install script): Rust binary → `~/.local/bin` (or libexec),
      systemd user unit enabled, extension → `~/.local/share/gnome-shell/extensions/<uuid>/`,
      D-Bus service file if needed (`dbus-1/services/`).
- [ ] `README.md`: prerequisites (Rust, GNOME ≥ 51.1), install/uninstall, how to run tests,
      how to enable the extension (`gnome-extensions enable <uuid>`), troubleshooting
      (journal commands for core and Shell).
- [ ] `git tag v0.1.0` + first release checklist: ISA fully ticked, no leftover debug logs,
      version numbers in `Cargo.toml` and `metadata.json` agree.
- [ ] Record any behaviour discovered during QA as dated entries in the ISA Decisions section.

## Done when

- [ ] Every ISC-1…ISC-25 box in `docs/ISA-quiet-tomato.md` is ticked with its check (U/I/M) passed.
- [ ] A clean machine/user account can install and run the timer from the README alone.
- [ ] Uninstall removes extension, daemon unit and state/config files (or documents what remains).
