// Quiet Clock — unit checks for the extension's pure UI logic (Phase 5).
//
// Run with `gjs -m tools/test-extension-logic.js` (part of `make check`).
// No Shell, no D-Bus, no display: these are the small decisions the thin
// client makes locally, kept out of extension.js so they can be tested.

import Gio from 'gi://Gio';

import {blinkIntervalMs, primaryClickCommand, showEndBreak, showsBreakStyle}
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

// Break and overtime share the white-on-green look; focus stays neutral.
check(showsBreakStyle('BreakRunning'), 'break uses the green background');
check(showsBreakStyle('Overtime'), 'overtime uses the green background');
for (const state of ['Idle', 'FocusRunning', 'FocusFinished', null])
    check(!showsBreakStyle(state), `${String(state)} stays neutral`);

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
for (const selector of ['.quiet-clock-label', '.quiet-clock-break'])
    check(css.includes(selector), `stylesheet defines ${selector}`);
check(css.includes('background-color: #33d17a'), 'break style has a green background');
check(css.includes('color: #ffffff'), 'break style has white digits');

if (failures)
    throw new Error(`${failures} extension logic check(s) failed`);

print('OK: extension UI logic (clicks, menu visibility, break colours, blink rates)');
