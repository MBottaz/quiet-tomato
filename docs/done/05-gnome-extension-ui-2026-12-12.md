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

- [x] `extension/extension.js` + `extension/logic.js`: panel label, D-Bus proxy, `StateChanged` handler, fixed-width style.
- [x] Left/right click handlers + popup menu with dynamic "End break" item.
- [x] Blink timer management (start on overtime, rate changes, stop otherwise).
- [x] `Main.notify` on `BreakEnded`; verify no notification at focus end.
- [x] `prefs.js` stub that opens the Settings window placeholder (real UI in Phase 6).
- [x] Manual test script `tools/manual-extension-test.sh` (throwaway core, 1-minute phases):
      full cycle Idle → focus → finished → break → overtime → focus, watching the bar.
- [x] Check the GNOME log for errors during enable/disable cycles (none; three
      disable/enable cycles left exactly one indicator and kept the display).

## Done when

- [x] A full Pomodoro cycle runs from the top bar with one-click transitions (M).
- [x] Left click during a countdown does nothing; right-click menu is correct in every state (M).
- [x] Overtime blinks green at visibly increasing rates; starting focus restores neutral (M).
- [x] Enable/disable repeatedly with no errors or duplicate indicators; a full Shell
      restart is the Phase 6 manual pass (Wayland cannot restart the Shell in place).


## Result (2026-12-12)

Delivered the thin client: `extension/extension.js`, the pure helpers in
`extension/logic.js`, `extension/prefs.js` (placeholder) and the updated
`stylesheet.css`. The extension is installed and enabled locally; the real core
was not modified.

What it does, exactly as the core reports it:

- **Display**: `PanelMenu.Button` with one `St.Label` child. Text is the last
  `display` from `GetState`/`StateChanged`; it is only assigned when the string
  differs. The label uses `font-family: monospace` plus tabular figures, so
  `00:09 → 00:10 → 01:00` never shifts the panel (ISC-6).
- **Clicks**: GNOME 51's `PanelMenu.Button` opens its menu through a private
  `Clutter.ClickGesture` on every press, not through a `button-press-event`
  handler. The extension disables that gesture and handles press events itself:
  left = `StartFocus` from Idle/Overtime, `StartBreak` from FocusFinished,
  nothing in FocusRunning/BreakRunning (ISC-7/8); right = menu (ISC-9). The
  precedence is in `logic.js`, not in event code.
- **Menu**: Settings always; End break only while `BreakRunning`, refreshed on
  every state. End break calls `EndBreak()`, which starts focus.
- **Overtime**: the label gets `quiet-clock-overtime` (`#33d17a`); the blink is
  a `GLib.timeout_add` toggling label *opacity* (not visibility, which would
  collapse the button width) at `1000 / (2 * blink_hz)` ms: 1 s, 0.5 s, 0.25 s
  for 0.5/1/2 Hz. The timer is re-armed only when the rate changes, and stopped
  with neutral colour restored on any other state (ISC-18/19/20).
- **Notification**: `Main.notify()` on `BreakEnded`, guarded by the last seen
  `break_id`; no sound, and no notification at focus completion (ISC-13/16).
- **Lifecycle**: `Gio.DBusProxy` on `org.quietclock.Core`; `StateChanged` and
  `BreakEnded` handlers are disconnected in `disable()`. Core restarts are
  followed through `notify::g-name-owner`; while the name is unowned the label
  says `--:--` and GetState retries with 1→30 s backoff. Blink/retry sources are
  always removed on disable, so reloading does not leak timers or indicators.

Tests:

- `make check-extension` / `make check` runs `tools/test-extension-logic.js`
  under plain `gjs` (no Shell, no bus): click mapping for every state, menu
  visibility, and the 0.5/1/2 Hz intervals.
- `tools/manual-extension-test.sh` starts a throwaway core with 1-minute phases
  and walks a human through the full cycle while checking every reachable state
  over D-Bus. It refuses to run while another daemon owns the bus name.
- The live GNOME 51 session was driven with a throwaway core and synthetic
  pointer events: Idle → focus → no-op click → FocusFinished (silent) →
  BreakRunning (menu showed Settings + End break; left click was a no-op) →
  Overtime (one notification; green digits; blink intervals measured from
  screen-cast frames as ~1 s, ~0.5 s and ~0.25 s at 0.5/1/2 Hz) → menu
  End break → FocusRunning, neutral, blink stopped. Three disable/enable cycles
  left exactly one panel button and produced no JS errors in the journal.

Caveat for this development session only: GNOME Shell caches `hasPrefs` when it
creates its extension list at startup. Because `prefs.js` was added after the
current Shell had started, right-click → Settings is a no-op until the next
logout/login; `LaunchExtensionPrefs` already opens the placeholder window, and a
fresh login has the file in place. Phase 6 replaces the placeholder with the real
Settings window and re-runs this manual pass after a login.

ISA ticks: ISC-6, ISC-7, ISC-8, ISC-9, ISC-13, ISC-16, ISC-18, ISC-19 (M halves
now passed; their U/I halves were already green). ISC-20 was already ticked.
