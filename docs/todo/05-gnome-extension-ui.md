# Phase 5 — GNOME Shell Extension (UI)

**Goal:** The thin GJS client: a single fixed-width timer in the top bar, one-click
phase starts, right-click menu, overtime blink and one notification (ISC-5–9, 13, 16–20).
No timekeeping or state in GJS — it renders what the core says.

## Design

- `extension/extension.js`: `panel.addToStatusArea` with a `Clutter.Label` (or St.Label),
  text = latest `display` from D-Bus; **monospace/fixed-width font** so digits never
  shift the layout (ISC-6). No icon, no label, no progress bar — digits only.
- D-Bus client: `Gio.DBusProxy` on the Phase 4 service. On `StateChanged`, update the
  label **only if the text actually changed** (ISC-5, belt-and-braces on top of the
  core's change-only signals). Initial `GetState` on enable.
- Input (`event handler` on the label):
  - Left click → `StartFocus` from Idle / Focus Finished / Overtime; `StartBreak`
    from Focus Finished… precisely: Idle→focus, FocusFinished→break, Overtime→focus,
    BreakRunning→focus (via "End break" path only — see below). While FocusRunning
    or BreakRunning, left click does nothing (ISC-8). Never opens the menu (ISC-7).
    Bind to `button-press-event` with `button == 1` (left) only.
  - Right click → popup menu (ISC-9): **Settings** (opens prefs — Phase 6) always;
    **End break** only while BreakRunning, which calls `EndBreak()` → focus.
    Menu must rebuild/refresh on state change so "End break" appears/disappears correctly.
- Overtime blink (ISC-18/19): label color → green; blink via `Mainloop.timeout_add`
  at the interval for the core-reported `blink_hz` (0.5/1/2 Hz), toggling visibility
  or color. Re-arm the timer when the rate changes; cancel it on any non-overtime
  state (ISC-20: neutral color restored, blink stops). Blink is purely local UI —
  it keeps blinking even if the notification is dismissed (ISC-18).
- Notification (ISC-16): on `BreakEnded` signal → `Main.notify('…return to work…', …)`
  exactly once (the core guarantees single emission). No sound (ISA constraint).
- Lifecycle: `enable()` connects proxy + initial state; `disable()` disconnects,
  cancels timers, removes the panel element — reloading GNOME Shell must not leak
  timers or duplicate buttons. Reconnect (with backoff) if the core restarts (ISC-23).
- Focus completion is silent (ISC-13): **no** notification, sound, blink or color
  change when focus ends — the digits simply stop at `00:00`.

## ISC covered

ISC-5 (render on change) · ISC-6 (fixed-width digits, M) · ISC-7/8 (clicks, I+M) ·
ISC-9 (menu + End break, M) · ISC-13 (silent focus end, M) ·
ISC-16 (notify on BreakEnded) · ISC-18/19 (green blink at 0.5/1/2 Hz, M) ·
ISC-20 (blink stops on StartFocus) · ISC-23 (Shell restart → re-reads state).

## Tasks

- [ ] `extension.js`: panel label, D-Bus proxy, `StateChanged` handler, fixed-width style.
- [ ] Left/right click handlers + popup menu with dynamic "End break" item.
- [ ] Blink timer management (start on overtime, rate changes, stop otherwise).
- [ ] `Main.notify` on `BreakEnded`; verify no notification at focus end.
- [ ] `prefs.js` stub that opens the Settings window placeholder (real UI in Phase 6).
- [ ] Manual test script (short durations via config, e.g. focus 1 min / break 1 min):
      full cycle Idle → focus → finished → break → overtime → focus, watching the bar.
- [ ] Check GNOME log (`journalctl /usr/bin/gnome-shell`) for errors during enable/disable cycles.

## Done when

- [ ] A full Pomodoro cycle runs from the top bar with one-click transitions (M).
- [ ] Left click during a countdown does nothing; right-click menu is correct in every state (M).
- [ ] Overtime blinks green at visibly increasing rates; starting focus restores neutral (M).
- [ ] Enable/disable/reload Shell repeatedly with no errors or duplicate indicators.
