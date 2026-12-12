//! Boot identity and the reboot rule (Phase 3, ISC-24).
//!
//! `CLOCK_BOOTTIME` restarts at zero on every boot, so a persisted
//! `phase_started_boottime_ms` from a previous boot is meaningless and must never
//! be reused (it would pin the countdown forever). The core therefore stores a boot
//! identity next to the timestamps; when the running identity differs, the phase is
//! discarded and the timer starts in `Idle`.
//!
//! The identity is `/proc/sys/kernel/random/boot_id` (a UUID the kernel generates
//! once per boot). If procfs is unavailable we fall back to `btime` from
//! `/proc/stat`; if neither is readable the phase is discarded too, because we
//! cannot prove the timestamps belong to this boot. The configuration is never
//! discarded — settings survive a reboot (ISC-25).

use std::fs;
use std::path::Path;

use crate::persist::PersistedState;
use crate::state::State;

/// Canonical kernel source of the per-boot UUID.
pub const BOOT_ID_PATH: &str = "/proc/sys/kernel/random/boot_id";
/// Secondary source: the boot timestamp line in `/proc/stat`.
pub const PROC_STAT_PATH: &str = "/proc/stat";

/// Identity of the running boot, or `None` if neither source is readable.
pub fn current_boot_id() -> Option<String> {
    read_boot_id_file(Path::new(BOOT_ID_PATH)).or_else(|| {
        fs::read_to_string(PROC_STAT_PATH)
            .ok()
            .and_then(|raw| boot_id_from_proc_stat(&raw))
    })
}

/// Reads a `boot_id` file, returning its trimmed, non-empty contents.
pub fn read_boot_id_file(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    normalize_boot_id(&raw)
}

/// Trims whitespace and rejects empty content.
pub fn normalize_boot_id(raw: &str) -> Option<String> {
    let id = raw.trim();
    (!id.is_empty()).then(|| id.to_owned())
}

/// Extracts `btime <seconds>` from `/proc/stat` contents as a stable identifier.
pub fn boot_id_from_proc_stat(raw: &str) -> Option<String> {
    raw.lines().find_map(|line| {
        let seconds = line.strip_prefix("btime ")?.trim();
        // Reject anything that is not a plain number.
        seconds
            .chars()
            .all(|c| c.is_ascii_digit())
            .then(|| format!("btime:{seconds}"))
    })
}

/// True when persisted timestamps may not be reused: the running boot differs from
/// the one recorded with the phase, or we cannot identify the running boot at all.
///
/// An unknown identity only forces a reset when a phase is actually stored; a clean
/// `Idle` record has nothing to discard.
pub fn needs_reset(persisted: &PersistedState, current_boot_id: Option<&str>) -> bool {
    match current_boot_id {
        Some(current) => persisted.boot_id != current,
        None => persisted.state != State::Idle,
    }
}

/// Outcome of applying the reboot rule to a loaded record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reconciliation {
    /// Record safe to hand to the state machine for *this* boot.
    pub state: PersistedState,
    /// True when a persisted phase was discarded because of a reboot.
    pub reset: bool,
}

/// Applies [`needs_reset`], keeping the parsed configuration either way.
///
/// On a reset every phase field is cleared (`Idle`, zero timestamps, `break_id` 0,
/// no notification pending) so no stale value can leak into the new boot. The
/// `boot_id` is normalized to the running boot so the next start compares like with
/// like. An `Idle` record is never reported as a reset — there is no phase to
/// discard — but its stale boot id is still refreshed.
pub fn reconcile(persisted: PersistedState, current_boot_id: Option<&str>) -> Reconciliation {
    let running_id = current_boot_id.map(str::to_owned);

    if persisted.state != State::Idle && needs_reset(&persisted, current_boot_id) {
        let state = PersistedState::idle(running_id.unwrap_or_default(), persisted.config);
        return Reconciliation { state, reset: true };
    }

    let mut state = persisted;
    if let Some(running_id) = running_id {
        state.boot_id = running_id;
    }
    // Idle ignores the timing fields; normalize them so the file never carries
    // leftovers from a finished phase (they would be rejected for other states).
    if state.state == State::Idle {
        state.phase_started_boottime_ms = 0;
        state.duration_ms = 0;
    }
    Reconciliation { state, reset: false }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::Config;
    use crate::test_support::TempDir;

    const BOOT: &str = "7f1c0f2e-3a4b-4c5d-8e9f-0a1b2c3d4e5f";

    fn focus_running(boot_id: &str) -> PersistedState {
        PersistedState {
            version: crate::persist::FORMAT_VERSION,
            boot_id: boot_id.into(),
            state: State::FocusRunning,
            phase_started_boottime_ms: 1_234_567,
            duration_ms: 25 * 60_000,
            break_id: 0,
            overtime_notified: false,
            config: Config::new(50, 10).unwrap(),
        }
    }

    #[test]
    fn running_boot_id_is_read_from_procfs() {
        let id = current_boot_id().expect("this machine exposes a boot identity");
        assert!(!id.trim().is_empty());
        assert_eq!(id, id.trim());
    }

    #[test]
    fn boot_id_file_is_trimmed_and_empty_content_is_rejected() {
        let temp = TempDir::new("boot-id-file");
        let path = temp.path().join("boot_id");
        fs::write(&path, format!("  {BOOT}\n")).unwrap();
        assert_eq!(read_boot_id_file(&path).as_deref(), Some(BOOT));

        fs::write(&path, " \n\t").unwrap();
        assert_eq!(read_boot_id_file(&path), None);

        assert_eq!(read_boot_id_file(&temp.path().join("absent")), None);
    }

    #[test]
    fn btime_is_the_fallback_identity() {
        let stat = "cpu  1 2 3 4\nbtime 1797063082\nprocesses 1234\n";
        assert_eq!(
            boot_id_from_proc_stat(stat).as_deref(),
            Some("btime:1797063082")
        );
        assert_eq!(boot_id_from_proc_stat("cpu 0 0 0 0\n"), None);
        assert_eq!(boot_id_from_proc_stat("btime not-a-number\n"), None);
    }

    #[test]
    fn same_boot_never_resets() {
        let persisted = focus_running(BOOT);
        assert!(!needs_reset(&persisted, Some(BOOT)));

        let reconciliation = reconcile(persisted.clone(), Some(BOOT));
        assert!(!reconciliation.reset);
        assert_eq!(reconciliation.state, persisted);
    }

    #[test]
    fn different_boot_resets_the_phase_but_keeps_the_config() {
        let persisted = focus_running(BOOT);
        assert!(needs_reset(&persisted, Some("another-boot")));

        let reconciliation = reconcile(persisted.clone(), Some("another-boot"));
        assert!(reconciliation.reset);
        assert_eq!(reconciliation.state.state, State::Idle);
        assert_eq!(reconciliation.state.boot_id, "another-boot");
        assert_eq!(reconciliation.state.phase_started_boottime_ms, 0);
        assert_eq!(reconciliation.state.duration_ms, 0);
        assert_eq!(reconciliation.state.break_id, 0);
        assert!(!reconciliation.state.overtime_notified);
        assert_eq!(reconciliation.state.config, persisted.config);
    }

    #[test]
    fn unknown_boot_discards_any_stored_phase() {
        let persisted = focus_running(BOOT);
        assert!(needs_reset(&persisted, None));
        let reconciliation = reconcile(persisted, None);
        assert!(reconciliation.reset);
        assert_eq!(reconciliation.state.state, State::Idle);
        assert_eq!(reconciliation.state.boot_id, "");
    }

    #[test]
    fn unknown_boot_keeps_a_clean_idle_record() {
        let idle = PersistedState::idle(BOOT, Config::default());
        assert!(!needs_reset(&idle, None));
        let reconciliation = reconcile(idle.clone(), None);
        assert!(!reconciliation.reset);
        // Without a running identity the old one is left alone rather than erased.
        assert_eq!(reconciliation.state.boot_id, BOOT);
    }

    #[test]
    fn idle_phase_fields_are_normalized_away() {
        let mut state = focus_running(BOOT);
        state.state = State::Idle;
        state.duration_ms = 0;
        let reconciliation = reconcile(state, Some(BOOT));
        assert_eq!(reconciliation.state.phase_started_boottime_ms, 0);
        assert!(!reconciliation.reset, "a stale timestamp is not a reboot");
    }

    #[test]
    fn idle_from_a_previous_boot_is_not_reported_as_a_reset() {
        // First run / clean shutdown: nothing to discard, only a boot id to refresh.
        let idle = PersistedState::idle("previous-boot", Config::new(50, 10).unwrap());
        assert!(needs_reset(&idle, Some("this-boot")), "timestamps are stale");
        let reconciliation = reconcile(idle, Some("this-boot"));
        assert!(!reconciliation.reset, "no phase was discarded");
        assert_eq!(reconciliation.state.boot_id, "this-boot");
        assert_eq!(reconciliation.state.config, Config::new(50, 10).unwrap());
    }

    #[test]
    fn overtime_resets_across_boots_and_clears_the_notified_flag() {
        let mut state = focus_running(BOOT);
        state.state = State::Overtime;
        state.break_id = 4;
        state.overtime_notified = true;

        let reconciliation = reconcile(state, Some("next-boot"));
        assert_eq!(reconciliation.state.state, State::Idle);
        assert_eq!(reconciliation.state.break_id, 0);
        assert!(!reconciliation.state.overtime_notified);
    }
}
