// Quiet Clock — unit checks for the extension's pure UI logic (Phase 5).
//
// Run with `gjs -m tools/test-extension-logic.js` (part of `make check`).
// No Shell, no D-Bus, no display: these are the small decisions the thin
// client makes locally, kept out of extension.js so they can be tested.

import Gio from 'gi://Gio';

import {blinkIntervalMs, primaryClickCommand, showEndBreak, showsBreakStyle, showsFocusStyle}
    from '../extension/logic.js';

let failures = 0;

function eq(actual, expected, label) {
    if (Object.is(actual, expected))
        return;
    failures++;
    printerr(`FAIL ${label}: expected ${String(expected)}, got ${String(actual)}`);
}

function check(condition, label) {
    eq(Boolean(condition), true, label);
}

// ISC-7/8: left click only starts something outside the two countdowns.
eq(primaryClickCommand('Idle'), 'StartFocus', 'Idle → focus');
eq(primaryClickCommand('FocusFinished'), 'StartBreak', 'FocusFinished → break');
eq(primaryClickCommand('Overtime'), 'StartFocus', 'Overtime → focus (ISC-20)');
eq(primaryClickCommand('FocusRunning'), null, 'FocusRunning ignores left click');
eq(primaryClickCommand('BreakRunning'), null, 'BreakRunning ignores left click');
eq(primaryClickCommand('SomethingElse'), null, 'unknown state ignores left click');
eq(primaryClickCommand(null), null, 'unavailable core ignores left click');

// ISC-9: "End break" exists only while a break counts down.
check(showEndBreak('BreakRunning'), 'End break shown during a break');
for (const state of ['Idle', 'FocusRunning', 'FocusFinished', 'Overtime', null])
    check(!showEndBreak(state), `End break hidden in ${String(state)}`);

// Break and overtime share the white-on-green look.
check(showsBreakStyle('BreakRunning'), 'break uses the green background');
check(showsBreakStyle('Overtime'), 'overtime uses the green background');
for (const state of ['Idle', 'FocusRunning', 'FocusFinished', null])
    check(!showsBreakStyle(state), `${String(state)} is not the break look`);

// Focus and its finished-at-00:00 state share the white-on-red look.
check(showsFocusStyle('FocusRunning'), 'running focus uses the red background');
check(showsFocusStyle('FocusFinished'), 'finished focus keeps the red background');
for (const state of ['Idle', 'BreakRunning', 'Overtime', null])
    check(!showsFocusStyle(state), `${String(state)} is not the focus look`);

// ISC-18/19: a blink is one full cycle, so toggles happen at twice the rate.
eq(blinkIntervalMs(0.5), 1000, '0.5 Hz toggles every 1 s');
eq(blinkIntervalMs(1), 500, '1 Hz toggles every 0.5 s');
eq(blinkIntervalMs(2), 250, '2 Hz toggles every 0.25 s');
eq(blinkIntervalMs(0), 0, 'no blink outside overtime');
eq(blinkIntervalMs(-1), 0, 'negative rate means no blink');
eq(blinkIntervalMs(NaN), 0, 'NaN rate means no blink');
eq(blinkIntervalMs(undefined), 0, 'missing rate means no blink');
eq(blinkIntervalMs(100), 100, 'absurd rates are clamped to a 100 ms floor');

// The stylesheet must contain the classes extension.js actually applies.
const cssFile = Gio.File.new_for_uri(import.meta.url)
    .get_parent().get_parent()
    .get_child('extension').get_child('stylesheet.css');
const [, cssBytes] = cssFile.load_contents(null);
const css = new TextDecoder().decode(cssBytes);
for (const selector of ['.quiet-clock-label', '.quiet-clock-focus', '.quiet-clock-break',
    '.quiet-clock-blink-off'])
    check(css.includes(selector), `stylesheet defines ${selector}`);
check(css.includes('background-color: #26a269'), 'break style has the darker green background');
check(css.includes('background-color: #e01b24'), 'focus style has a red background');
check(css.includes('background-color: transparent'), 'blink hides only the background');
check(css.includes('color: #ffffff'), 'break and focus styles have white digits');

if (failures)
    throw new Error(`${failures} extension logic check(s) failed`);

print('OK: extension UI logic (clicks, menu visibility, focus/break colours, blink rates)');
