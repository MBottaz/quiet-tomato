// Quiet Clock — pure UI logic (Phase 5).
//
// These helpers hold the few decisions the extension has to make locally:
// which command a left click means in the current state (ISC-7/8) and how
// often to toggle the overtime blink for a core-reported rate (ISC-18/19).
// Keeping them here makes the behaviour testable with plain `gjs`, without a
// running Shell.

/**
 * The D-Bus command a left click should send, or `null` for a no-op.
 *
 * Idle, FocusFinished and Overtime are the only states where a click starts
 * something; the two counting states ignore it (ISC-8), and a break is never
 * ended by a left click (that is the menu's "End break", ISC-9).
 *
 * @param {string|null} state current state from the core
 * @returns {string|null} `StartFocus`, `StartBreak` or `null`
 */
export function primaryClickCommand(state) {
    switch (state) {
    case 'Idle':
    case 'Overtime':
        return 'StartFocus';
    case 'FocusFinished':
        return 'StartBreak';
    default:
        return null;
    }
}

/**
 * Milliseconds between blink on/off toggles for a full cycles-per-second rate.
 *
 * A "blink" is one on/off cycle, so a 1 Hz blink toggles twice per second.
 * The floor of 100 ms keeps a bad value from becoming a fast strobe.
 *
 * @param {number} blinkHz rate reported by the core (0 outside overtime)
 * @returns {number} toggle interval in milliseconds, 0 when no blink is wanted
 */
export function blinkIntervalMs(blinkHz) {
    if (!(blinkHz > 0))
        return 0;
    return Math.max(100, Math.round(1000 / (2 * blinkHz)));
}

/**
 * Whether the menu's "End break" item should be visible.
 *
 * @param {string|null} state current state from the core
 * @returns {boolean} true only while a break is counting down
 */
export function showEndBreak(state) {
    return state === 'BreakRunning';
}

/**
 * Whether the digits use the white-on-green break look.
 *
 * Both the break countdown and overtime share the colours; only overtime blinks
 * (the blink itself is still driven by the core's `blink_hz`, ISC-18/19).
 *
 * @param {string|null} state current state from the core
 * @returns {boolean} true for `BreakRunning` and `Overtime`
 */
export function showsBreakStyle(state) {
    return state === 'BreakRunning' || state === 'Overtime';
}

/**
 * Whether the digits use the white-on-red focus look.
 *
 * The running focus and the finished-at-00:00 state share the colour, so focus
 * completion itself causes no visible colour change (ISC-13). Idle stays neutral.
 *
 * @param {string|null} state current state from the core
 * @returns {boolean} true for `FocusRunning` and `FocusFinished`
 */
export function showsFocusStyle(state) {
    return state === 'FocusRunning' || state === 'FocusFinished';
}
