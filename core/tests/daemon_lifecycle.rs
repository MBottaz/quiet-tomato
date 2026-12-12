//! Process-level lifecycle tests for the Phase 3 daemon.
//!
//! These spawn the real binary (with `QUIET_CLOCK_DATA_DIR` pointing at a temp
//! directory), kill it mid-phase and restart it, exactly as systemd or a crash
//! would. They are the core-side evidence for ISC-22/23/24; the D-Bus-level
//! re-check of ISC-23 arrives with Phase 4.

use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use quiet_clock_core::clock::{BoottimeClock, Clock};
use quiet_clock_core::engine::Engine;
use quiet_clock_core::persist::{Config, PersistedState, FORMAT_VERSION};
use quiet_clock_core::state::State;
use quiet_clock_core::storage::StateStore;

/// Time the daemon gets to load, normalize and write the state file.
const STARTUP_GRACE: Duration = Duration::from_millis(500);
/// Upper bound for "the daemon should have exited by now".
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);

const MIN: u64 = 60_000;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "quiet-clock-it-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temp dir");
        Self { path }
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }

    fn store(&self) -> StateStore {
        StateStore::new(&self.path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Child process guard: always reaped, even if an assertion panics.
struct Daemon {
    child: Child,
}

impl Daemon {
    fn start(dir: &TempDir) -> Self {
        let child = Command::new(env!("CARGO_BIN_EXE_quiet-clock-daemon"))
            .env("QUIET_CLOCK_DATA_DIR", dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the daemon binary starts");
        Self { child }
    }

    fn terminate_gracefully(&mut self) -> ExitStatus {
        // SIGTERM is what systemd sends on `systemctl --user stop`.
        // SAFETY: plain syscall on a pid we own.
        let rc = unsafe { libc::kill(self.child.id() as libc::pid_t, libc::SIGTERM) };
        assert_eq!(rc, 0, "kill(SIGTERM) should succeed");
        self.wait()
    }

    fn kill_hard(&mut self) -> ExitStatus {
        // Simulates a crash: no chance to clean up.
        self.child.kill().expect("kill -9 should succeed");
        self.wait()
    }

    fn wait(&mut self) -> ExitStatus {
        let deadline = Instant::now() + EXIT_TIMEOUT;
        loop {
            if let Some(status) = self.child.try_wait().expect("try_wait") {
                return status;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                panic!("daemon did not exit within {EXIT_TIMEOUT:?}");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn running_boot_id() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .expect("this machine exposes a boot id")
        .trim()
        .to_owned()
}

fn now_boottime_ms() -> u64 {
    BoottimeClock::new().now_boottime_ms()
}

/// Reads the persisted record exactly as the daemon writes it.
fn read_state(dir: &TempDir) -> PersistedState {
    let raw = fs::read_to_string(dir.store().state_path()).expect("state.json exists");
    PersistedState::from_json_str(&raw).expect("state.json parses under the v1 contract")
}

fn focus(started_ms: u64, minutes: u64, config: Config) -> PersistedState {
    PersistedState {
        version: FORMAT_VERSION,
        boot_id: running_boot_id(),
        state: State::FocusRunning,
        phase_started_boottime_ms: started_ms,
        duration_ms: minutes * MIN,
        break_id: 0,
        overtime_notified: false,
        config,
    }
}

fn overtime(started_ms: u64, minutes: u64, break_id: u64) -> PersistedState {
    PersistedState {
        version: FORMAT_VERSION,
        boot_id: running_boot_id(),
        state: State::Overtime,
        phase_started_boottime_ms: started_ms,
        duration_ms: minutes * MIN,
        break_id,
        overtime_notified: true,
        config: Config::default(),
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn daemon_creates_the_state_file_and_stops_cleanly_on_sigterm() {
    let temp = TempDir::new("sigterm");
    let mut daemon = Daemon::start(&temp);
    std::thread::sleep(STARTUP_GRACE);

    assert!(
        temp.store().state_path().is_file(),
        "first start must materialize state.json"
    );

    let status = daemon.terminate_gracefully();
    assert!(status.success(), "SIGTERM must exit 0, got {status:?}");

    let state = read_state(&temp);
    assert_eq!(state.state, State::Idle);
    assert_eq!(state.config, Config::default());
    assert_eq!(state.boot_id, running_boot_id());
}

#[test]
fn isc23_focus_survives_a_crash_with_the_same_remaining_time() {
    let temp = TempDir::new("crash-focus");
    let started = now_boottime_ms().saturating_sub(10 * MIN);
    let fixture = focus(started, 25, Config::new(30, 6).unwrap());
    temp.store().save(&fixture).expect("fixture saved");

    let mut daemon = Daemon::start(&temp);
    std::thread::sleep(STARTUP_GRACE);
    let status = daemon.kill_hard();
    assert!(!status.success(), "SIGKILL cannot exit successfully");

    let state = read_state(&temp);
    assert_eq!(state.state, State::FocusRunning);
    assert_eq!(state.phase_started_boottime_ms, started, "timestamps kept");
    assert_eq!(state.duration_ms, 25 * MIN);
    assert_eq!(state.config, Config::new(30, 6).unwrap());

    // Reloading through the same engine the daemon uses shows ~15 minutes left and
    // the same running phase: nothing restarted, nothing drifted.
    let clock = BoottimeClock::new();
    let engine = Engine::open(temp.store(), &clock);
    assert_eq!(engine.view().state, State::FocusRunning);
    assert_eq!(engine.view().display, "00:15");
}

#[test]
fn isc23_overtime_survives_a_crash_and_keeps_the_notification_flag() {
    let temp = TempDir::new("crash-overtime");
    let started = now_boottime_ms().saturating_sub(6 * MIN);
    temp.store()
        .save(&overtime(started, 5, 3))
        .expect("fixture saved");

    let mut daemon = Daemon::start(&temp);
    std::thread::sleep(STARTUP_GRACE);
    daemon.kill_hard();

    let state = read_state(&temp);
    assert_eq!(state.state, State::Overtime);
    assert_eq!(state.break_id, 3);
    assert!(state.overtime_notified, "flag survives a restart (ISC-16)");
    assert_eq!(state.duration_ms, 5 * MIN);

    // Overtime continues where it was: about one minute over the break.
    let clock = BoottimeClock::new();
    let engine = Engine::open(temp.store(), &clock);
    assert_eq!(engine.view().state, State::Overtime);
    assert!(
        engine.view().display.starts_with("+01:0"),
        "expected about +01:00, got {}",
        engine.view().display
    );
    assert_eq!(engine.view().blink_hz, 0.5);
    assert!(engine.core().overtime_notified());
}

#[test]
fn isc24_reboot_starts_idle_and_keeps_the_config() {
    let temp = TempDir::new("reboot");
    let fixture = PersistedState {
        version: FORMAT_VERSION,
        // Simulated previous boot: same shape as a real file, different identity.
        boot_id: "00000000-0000-0000-0000-000000000000".into(),
        state: State::BreakRunning,
        phase_started_boottime_ms: now_boottime_ms().saturating_sub(MIN),
        duration_ms: 5 * MIN,
        break_id: 7,
        overtime_notified: true,
        config: Config::new(50, 10).unwrap(),
    };
    temp.store().save(&fixture).expect("fixture saved");

    let mut daemon = Daemon::start(&temp);
    std::thread::sleep(STARTUP_GRACE);
    let status = daemon.terminate_gracefully();
    assert!(status.success());

    let state = read_state(&temp);
    assert_eq!(state.state, State::Idle, "a reboot resets the phase (ISC-24)");
    assert_eq!(state.phase_started_boottime_ms, 0);
    assert_eq!(state.duration_ms, 0);
    assert_eq!(state.break_id, 0);
    assert!(!state.overtime_notified);
    assert_eq!(state.config, Config::new(50, 10).unwrap(), "config survives");
    assert_eq!(state.boot_id, running_boot_id(), "boot id refreshed");
}

#[test]
fn daemon_links_no_gnome_or_gui_libraries() {
    let output = Command::new("ldd")
        .arg(env!("CARGO_BIN_EXE_quiet-clock-daemon"))
        .output()
        .expect("ldd is available");
    let mut text = String::from_utf8_lossy(&output.stdout).to_lowercase();
    text.push_str(&String::from_utf8_lossy(&output.stderr).to_lowercase());

    // A headless timer must stay independent of the desktop stack; this is also
    // what keeps the future analogue-clock front-end possible.
    for needle in [
        "libgnome", "libgtk", "libgdk", "libgio", "libglib", "libgobject", "libgjs",
        "libmutter", "libclutter",
    ] {
        assert!(
            !text.contains(needle),
            "daemon must link no GNOME/GUI libraries, found {needle}:\n{text}"
        );
    }
}
