//! Clock abstraction for the core (Phase 2).
//!
//! All time decisions go through the [`Clock`] trait so the state machine can be
//! driven by a manually advanced [`FakeClock`] in unit tests and by the kernel in
//! production.
//!
//! Production uses `CLOCK_BOOTTIME` (ISC-22): unlike `std::time::Instant`, it keeps
//! counting while the machine is suspended. Values are absolute milliseconds since
//! boot, never tick counts (ISC-21).

/// Source of monotonic, suspend-inclusive time.
pub trait Clock {
    /// Milliseconds since boot, including time spent suspended (ISC-22).
    fn now_boottime_ms(&self) -> u64;
}

/// Shared references are clocks too, so a test can keep ownership of its [`FakeClock`]
/// and still hand it to [`crate::state::Core`] (which takes the clock by value).
impl<T: Clock + ?Sized> Clock for &T {
    fn now_boottime_ms(&self) -> u64 {
        (*self).now_boottime_ms()
    }
}

/// Production clock backed by `CLOCK_BOOTTIME`.
#[derive(Debug, Clone, Copy, Default)]
pub struct BoottimeClock;

impl BoottimeClock {
    pub fn new() -> Self {
        Self
    }
}

impl Clock for BoottimeClock {
    fn now_boottime_ms(&self) -> u64 {
        // CLOCK_BOOTTIME is the one we want. If the kernel ever refuses it (it does
        // not on Linux), fall back to CLOCK_MONOTONIC so the timer keeps working,
        // accepting that suspended time would then be lost.
        read_clock_ms(libc::CLOCK_BOOTTIME)
            .or_else(|| read_clock_ms(libc::CLOCK_MONOTONIC))
            .unwrap_or(0)
    }
}

fn read_clock_ms(clock_id: libc::clockid_t) -> Option<u64> {
    let mut timespec = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime writes into a valid, exclusively borrowed timespec and
    // has no other side effects.
    let rc = unsafe { libc::clock_gettime(clock_id, &mut timespec) };
    if rc != 0 {
        return None;
    }
    let secs = u64::try_from(timespec.tv_sec).ok()?;
    let nanos = u64::try_from(timespec.tv_nsec).ok()?;
    Some(secs.saturating_mul(1_000).saturating_add(nanos / 1_000_000))
}

/// Manually advanced clock for unit tests. Test-only by design: production code
/// must not be able to fabricate time.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct FakeClock {
    now_ms: std::cell::Cell<u64>,
}

#[cfg(test)]
impl FakeClock {
    /// Starts the clock at an arbitrary "milliseconds since boot" value.
    pub fn new(now_ms: u64) -> Self {
        Self {
            now_ms: std::cell::Cell::new(now_ms),
        }
    }

    /// Jumps to an absolute value (going backwards is allowed but unusual).
    pub fn set_ms(&self, now_ms: u64) {
        self.now_ms.set(now_ms);
    }

    /// Moves time forward, e.g. by one second, without any intermediate ticks.
    pub fn advance_ms(&self, delta_ms: u64) {
        self.now_ms.set(self.now_ms.get().saturating_add(delta_ms));
    }
}

#[cfg(test)]
impl Clock for FakeClock {
    fn now_boottime_ms(&self) -> u64 {
        self.now_ms.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn fake_clock_reports_what_the_test_sets() {
        let clock = FakeClock::new(1_000);
        assert_eq!(clock.now_boottime_ms(), 1_000);
        clock.advance_ms(500);
        assert_eq!(clock.now_boottime_ms(), 1_500);
        clock.set_ms(42);
        assert_eq!(clock.now_boottime_ms(), 42);
    }

    #[test]
    fn clock_trait_works_through_references() {
        fn read<C: Clock>(clock: C) -> u64 {
            clock.now_boottime_ms()
        }
        let clock = FakeClock::new(7);
        assert_eq!(read(&clock), 7);
        assert_eq!(clock.now_boottime_ms(), 7);
    }

    #[test]
    fn boottime_clock_is_nonzero_and_monotonic() {
        let clock = BoottimeClock::new();
        let first = clock.now_boottime_ms();
        assert!(first > 0, "CLOCK_BOOTTIME should be past boot");
        std::thread::sleep(Duration::from_millis(2));
        let second = clock.now_boottime_ms();
        assert!(second >= first, "CLOCK_BOOTTIME must not go backwards");
    }

    #[test]
    fn boottime_counts_at_least_as_much_as_monotonic() {
        // The production clock must be CLOCK_BOOTTIME, which keeps counting during
        // suspend (ISC-22). CLOCK_MONOTONIC stops at suspend, so BOOTTIME is always
        // >= MONOTONIC; they are equal only until the first suspend. A real
        // suspend/resume cycle is the Phase 6 manual check.
        let boottime = read_clock_ms(libc::CLOCK_BOOTTIME).expect("CLOCK_BOOTTIME readable");
        let monotonic = read_clock_ms(libc::CLOCK_MONOTONIC).expect("CLOCK_MONOTONIC readable");
        assert!(
            boottime >= monotonic,
            "BOOTTIME ({boottime} ms) must include MONOTONIC ({monotonic} ms)"
        );
    }
}
