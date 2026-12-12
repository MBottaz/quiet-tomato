//! Display formatting and blink rate (Phase 2).
//!
//! Everything here is a pure function of the phase timing and "now": no clock, no
//! state, no I/O. [`crate::state::Core`] turns its fields into a [`DisplayInput`]
//! and calls these functions.
//!
//! Rules (ISA ISC-1 … ISC-5, ISC-17, ISC-19):
//! - Idle / focus: `HH:MM`, countdown rounded **up** to the next whole minute.
//! - Break: `MM:SS`, countdown rounded **up** to the next whole second, so the
//!   display changes every second. Minutes are not capped (`75:00`).
//! - Focus finished: `00:00` forever.
//! - Overtime: `+MM:SS`, counting **up** from `+00:00`, rounded **down** to whole
//!   seconds; the minute field is not capped (`+75:03`), there is no hour field.
//! - Blink: `0.0` outside overtime; `0.5` Hz in overtime, `1.0` Hz from `+15:00`,
//!   `2.0` Hz from `+30:00` and beyond (capped, ISC-19).

const MILLIS_PER_SECOND: u64 = 1_000;
const MILLIS_PER_MINUTE: u64 = 60 * MILLIS_PER_SECOND;
const MINUTES_PER_HOUR: u64 = 60;

/// Blink rate outside overtime. The D-Bus contract reports this as `0.0`.
pub const BLINK_OFF_HZ: f64 = 0.0;
/// Overtime blink rate below `+15:00`.
pub const BLINK_SLOW_HZ: f64 = 0.5;
/// Overtime blink rate from `+15:00`.
pub const BLINK_MEDIUM_HZ: f64 = 1.0;
/// Overtime blink rate from `+30:00` (capped here per ISA).
pub const BLINK_FAST_HZ: f64 = 2.0;
/// Overtime seconds after which the blink speeds up to [`BLINK_MEDIUM_HZ`].
pub const BLINK_MEDIUM_AFTER_SECS: u64 = 15 * 60;
/// Overtime seconds after which the blink speeds up to [`BLINK_FAST_HZ`].
pub const BLINK_FAST_AFTER_SECS: u64 = 30 * 60;

/// What the display needs to know about the current phase.
///
/// The variants mirror [`crate::state::State`], carrying the timestamps that
/// variant needs. Overtime keeps the break start and duration so the elapsed
/// overtime is derived from stored timestamps, never from counted ticks (ISC-21).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayInput {
    /// No phase running; shows the configured focus duration (ISC-10).
    Idle { focus_duration_ms: u64 },
    /// Focus countdown: `phase_started_ms` plus the duration snapshot (ISC-11).
    FocusRunning { started_ms: u64, duration_ms: u64 },
    /// Focus is over and waits at `00:00` (ISC-12).
    FocusFinished,
    /// Break countdown (ISC-14).
    BreakRunning { started_ms: u64, duration_ms: u64 },
    /// Break is over; counts up from `+00:00` (ISC-15, ISC-17).
    Overtime { started_ms: u64, duration_ms: u64 },
}

/// Renders the top-bar text for `now_ms`.
pub fn format_display(input: DisplayInput, now_ms: u64) -> String {
    match input {
        DisplayInput::Idle { focus_duration_ms } => {
            format_hh_mm(minutes_rounded_up(focus_duration_ms))
        }
        DisplayInput::FocusRunning {
            started_ms,
            duration_ms,
        } => {
            let elapsed = elapsed_ms(started_ms, now_ms);
            if elapsed >= duration_ms {
                // Time already reached zero; same text as FocusFinished.
                "00:00".to_owned()
            } else {
                format_hh_mm(minutes_rounded_up(duration_ms - elapsed))
            }
        }
        DisplayInput::FocusFinished => "00:00".to_owned(),
        DisplayInput::BreakRunning {
            started_ms,
            duration_ms,
        } => {
            let elapsed = elapsed_ms(started_ms, now_ms);
            if elapsed >= duration_ms {
                format_overtime(elapsed - duration_ms)
            } else {
                format_mm_ss(duration_ms - elapsed)
            }
        }
        DisplayInput::Overtime {
            started_ms,
            duration_ms,
        } => format_overtime(elapsed_ms(started_ms, now_ms).saturating_sub(duration_ms)),
    }
}

/// Blink rate in hertz for the blink UI: `0.0` outside overtime, else 0.5/1.0/2.0.
/// The extension re-arms its local timer whenever this value changes (ISC-19).
pub fn blink_hz(input: DisplayInput, now_ms: u64) -> f64 {
    let overtime_ms = match input {
        DisplayInput::Overtime {
            started_ms,
            duration_ms,
        } => Some(elapsed_ms(started_ms, now_ms).saturating_sub(duration_ms)),
        DisplayInput::BreakRunning {
            started_ms,
            duration_ms,
        } => {
            let elapsed = elapsed_ms(started_ms, now_ms);
            if elapsed >= duration_ms {
                Some(elapsed - duration_ms)
            } else {
                None
            }
        }
        DisplayInput::Idle { .. }
        | DisplayInput::FocusRunning { .. }
        | DisplayInput::FocusFinished => None,
    };

    match overtime_ms {
        None => BLINK_OFF_HZ,
        Some(ms) => {
            let seconds = ms / MILLIS_PER_SECOND;
            if seconds >= BLINK_FAST_AFTER_SECS {
                BLINK_FAST_HZ
            } else if seconds >= BLINK_MEDIUM_AFTER_SECS {
                BLINK_MEDIUM_HZ
            } else {
                BLINK_SLOW_HZ
            }
        }
    }
}

/// Milliseconds elapsed since `started_ms`; clock jumps backwards count as zero.
fn elapsed_ms(started_ms: u64, now_ms: u64) -> u64 {
    now_ms.saturating_sub(started_ms)
}

/// Countdown minutes, rounded up: 24:59 remaining → 25 minutes (ISC-3).
fn minutes_rounded_up(remaining_ms: u64) -> u64 {
    remaining_ms.div_ceil(MILLIS_PER_MINUTE)
}

/// `HH:MM` with at least two digits per field.
fn format_hh_mm(total_minutes: u64) -> String {
    format!(
        "{:02}:{:02}",
        total_minutes / MINUTES_PER_HOUR,
        total_minutes % MINUTES_PER_HOUR
    )
}

/// `MM:SS` with at least two digits per field. Minutes are not capped at 59.
fn format_mm_ss(remaining_ms: u64) -> String {
    let total_seconds = remaining_ms.div_ceil(MILLIS_PER_SECOND);
    format!("{:02}:{:02}", total_seconds / 60, total_seconds % 60)
}

/// `+MM:SS`; minutes are not capped at 59 (ISC-17).
fn format_overtime(elapsed_ms: u64) -> String {
    let seconds = elapsed_ms / MILLIS_PER_SECOND;
    format!("+{:02}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: u64 = 1_000;
    const MIN: u64 = 60 * SEC;
    const HOUR: u64 = 60 * MIN;

    fn focus_running(started_ms: u64, minutes: u64) -> DisplayInput {
        DisplayInput::FocusRunning {
            started_ms,
            duration_ms: minutes * MIN,
        }
    }

    fn break_running(started_ms: u64, minutes: u64) -> DisplayInput {
        DisplayInput::BreakRunning {
            started_ms,
            duration_ms: minutes * MIN,
        }
    }

    fn overtime(started_ms: u64, break_minutes: u64) -> DisplayInput {
        DisplayInput::Overtime {
            started_ms,
            duration_ms: break_minutes * MIN,
        }
    }

    fn assert_hh_mm(text: &str) {
        let (hours, minutes) = text.split_once(':').expect("HH:MM must contain a colon");
        assert_eq!(hours.len(), 2, "hours are zero-padded in {text:?}");
        assert_eq!(minutes.len(), 2, "minutes are zero-padded in {text:?}");
        assert!(hours.chars().all(|c| c.is_ascii_digit()), "{text:?}");
        assert!(minutes.chars().all(|c| c.is_ascii_digit()), "{text:?}");
    }

    fn assert_mm_ss(text: &str) {
        let (minutes, seconds) = text.split_once(':').expect("MM:SS must contain a colon");
        assert_eq!(minutes.len(), 2, "minutes are zero-padded in {text:?}");
        assert_eq!(seconds.len(), 2, "seconds are zero-padded in {text:?}");
        assert!(minutes.chars().all(|c| c.is_ascii_digit()), "{text:?}");
        assert!(seconds.chars().all(|c| c.is_ascii_digit()), "{text:?}");
        assert!(seconds.parse::<u64>().unwrap() < 60, "seconds are 00..59 in {text:?}");
    }

    #[test]
    fn isc1_focus_shows_hh_mm() {
        // 25 min idle, 10 min left, 90 min total.
        assert_eq!(
            format_display(
                DisplayInput::Idle {
                    focus_duration_ms: 25 * MIN
                },
                0
            ),
            "00:25"
        );
        assert_eq!(format_display(focus_running(0, 10), 0), "00:10");
        assert_eq!(format_display(focus_running(0, 90), 0), "01:30");
        assert_hh_mm(&format_display(focus_running(0, 10), 0));
        assert_hh_mm(&format_display(focus_running(0, 90), 30 * MIN));
    }

    #[test]
    fn isc2_break_shows_mm_ss_and_changes_every_second() {
        assert_eq!(format_display(break_running(0, 45), 0), "45:00");
        assert_eq!(format_display(break_running(0, 75), 0), "75:00");
        assert_eq!(format_display(break_running(0, 9), 0), "09:00");
        assert_eq!(format_display(break_running(0, 60), 0), "60:00");
        assert_mm_ss(&format_display(break_running(0, 45), 0));
        assert_mm_ss(&format_display(break_running(0, 75), 0));

        // Each whole second changes the text, so the daemon emits every second.
        assert_eq!(format_display(break_running(0, 5), 0), "05:00");
        assert_eq!(format_display(break_running(0, 5), SEC), "04:59");
        assert_eq!(format_display(break_running(0, 5), 2 * SEC), "04:58");
    }

    #[test]
    fn isc3_countdowns_round_up_to_the_next_whole_unit() {
        let focus = focus_running(0, 25);
        assert_eq!(format_display(focus, SEC), "00:25");
        // Exactly one millisecond left over 24:00 still rounds up to 25.
        assert_eq!(format_display(focus, 59_999), "00:25");
        // Exactly 24:00 remaining is 24, not 25.
        assert_eq!(format_display(focus, 60_000), "00:24");
        assert_eq!(format_display(focus, 25 * MIN - 1), "00:01");
        assert_eq!(format_display(focus, 25 * MIN), "00:00");

        let brk = break_running(0, 5);
        assert_eq!(format_display(brk, 1), "05:00");
        assert_eq!(format_display(brk, SEC), "04:59");
        assert_eq!(format_display(brk, MIN), "04:00");
        assert_eq!(format_display(brk, 5 * MIN - 1), "00:01");
        assert_eq!(format_display(brk, 5 * MIN), "+00:00");
    }

    #[test]
    fn isc4_seconds_appear_in_break_and_overtime_but_not_focus() {
        // Focus keeps its minute-only display, i.e. the text does not change within
        // a minute.
        for second in 0..60 {
            assert_eq!(format_display(focus_running(0, 25), second * SEC), "00:25");
        }
        assert_hh_mm(&format_display(focus_running(0, 90), 0));

        // Break now has a seconds field and updates every second.
        assert_eq!(format_display(break_running(0, 5), 0), "05:00");
        assert_eq!(format_display(break_running(0, 5), SEC), "04:59");
        assert_mm_ss(&format_display(break_running(0, 5), 0));

        // Overtime still changes every second.
        assert_eq!(format_display(overtime(0, 5), 5 * MIN), "+00:00");
        assert_eq!(format_display(overtime(0, 5), 5 * MIN + SEC), "+00:01");
    }

    #[test]
    fn isc17_overtime_is_plus_mm_ss_counting_up_floored() {
        let ot = overtime(0, 5);
        assert_eq!(format_display(ot, 5 * MIN), "+00:00");
        assert_eq!(format_display(ot, 5 * MIN + SEC), "+00:01");
        // Rounded down: 1.999 s of overtime still shows one second.
        assert_eq!(format_display(ot, 5 * MIN + 1_999), "+00:01");
        assert_eq!(format_display(ot, 5 * MIN + 59 * SEC), "+00:59");
        assert_eq!(format_display(ot, 5 * MIN + 60 * SEC), "+01:00");
        // Minutes pass 59 with no hour component.
        assert_eq!(format_display(ot, 5 * MIN + 3_599 * SEC), "+59:59");
        assert_eq!(format_display(ot, 5 * MIN + 3_600 * SEC), "+60:00");
        assert_eq!(format_display(ot, 5 * MIN + 4_503 * SEC), "+75:03");
        // A break whose end has passed renders as overtime even before Core advances.
        assert_eq!(
            format_display(break_running(0, 5), 5 * MIN + 2 * SEC),
            "+00:02"
        );
    }

    #[test]
    fn isc19_blink_rate_thresholds() {
        assert_eq!(
            blink_hz(
                DisplayInput::Idle {
                    focus_duration_ms: 25 * MIN
                },
                0
            ),
            BLINK_OFF_HZ
        );
        assert_eq!(blink_hz(focus_running(0, 25), 10 * MIN), BLINK_OFF_HZ);
        assert_eq!(blink_hz(DisplayInput::FocusFinished, 0), BLINK_OFF_HZ);
        assert_eq!(blink_hz(break_running(0, 5), MIN), BLINK_OFF_HZ);

        let ot = overtime(0, 5);
        assert_eq!(blink_hz(ot, 5 * MIN), BLINK_SLOW_HZ);
        assert_eq!(blink_hz(ot, 5 * MIN + 14 * MIN + 59 * SEC), BLINK_SLOW_HZ);
        assert_eq!(blink_hz(ot, 5 * MIN + 15 * MIN - 1), BLINK_SLOW_HZ);
        assert_eq!(blink_hz(ot, 5 * MIN + 15 * MIN), BLINK_MEDIUM_HZ);
        assert_eq!(blink_hz(ot, 5 * MIN + 29 * MIN + 59 * SEC), BLINK_MEDIUM_HZ);
        assert_eq!(blink_hz(ot, 5 * MIN + 30 * MIN), BLINK_FAST_HZ);
        assert_eq!(blink_hz(ot, 5 * MIN + 24 * HOUR), BLINK_FAST_HZ);

        // BreakRunning past its end behaves like Overtime.
        assert_eq!(
            blink_hz(break_running(0, 5), 5 * MIN + 15 * MIN),
            BLINK_MEDIUM_HZ
        );
    }
}
