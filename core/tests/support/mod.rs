//! Shared helpers for the integration tests: a unique data directory, a private
//! session bus per test (so tests can run in parallel and never touch the real
//! session bus) and a daemon guard that is always reaped.
#![allow(dead_code)]

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use quiet_clock_core::storage::StateStore;

/// Time the daemon gets to load, normalize and write the state file.
pub const STARTUP_GRACE: Duration = Duration::from_millis(500);
/// Upper bound for "the daemon should have exited by now".
pub const EXIT_TIMEOUT: Duration = Duration::from_secs(5);

/// Unique temporary directory, deleted on drop.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(label: &str) -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let unique = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "quiet-clock-it-{label}-{}-{unique}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temp dir");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn store(&self) -> StateStore {
        StateStore::new(&self.path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// A private session bus for one test. Cloning shares it; the last clone kills
/// the `dbus-daemon` child.
#[derive(Clone)]
pub struct PrivateBus {
    inner: Arc<BusInner>,
}

struct BusInner {
    child: Child,
    address: String,
}

impl PrivateBus {
    pub fn start() -> Self {
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon is installed (it is required for the Phase 4 tests)");

        let stdout = child.stdout.take().expect("dbus-daemon has a stdout pipe");
        let mut line = String::new();
        BufReader::new(stdout)
            .read_line(&mut line)
            .expect("dbus-daemon prints its address");
        let address = line.trim().to_owned();
        assert!(
            address.starts_with("unix:") || address.starts_with("tcp:"),
            "unexpected private bus address: {address:?}"
        );

        Self {
            inner: Arc::new(BusInner { child, address }),
        }
    }

    pub fn address(&self) -> &str {
        &self.inner.address
    }
}

impl Drop for BusInner {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Child process guard: always reaped, even if an assertion panics.
pub struct Daemon {
    child: Child,
    bus: PrivateBus,
}

impl Daemon {
    /// Starts the real binary on `bus`, with its data directory at `dir`.
    pub fn start(bus: PrivateBus, dir: &Path) -> Self {
        let child = Command::new(env!("CARGO_BIN_EXE_quiet-clock-daemon"))
            .env("QUIET_CLOCK_DATA_DIR", dir)
            .env("DBUS_SESSION_BUS_ADDRESS", bus.address())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the daemon binary starts");
        Self { child, bus }
    }

    /// Starts a fresh private bus owned by this daemon (simple tests).
    pub fn start_isolated(dir: &Path) -> Self {
        Self::start(PrivateBus::start(), dir)
    }

    pub fn address(&self) -> &str {
        self.bus.address()
    }

    pub fn terminate_gracefully(&mut self) -> ExitStatus {
        // SIGTERM is what systemd sends on `systemctl --user stop`.
        // SAFETY: plain syscall on a pid we own.
        let rc = unsafe { libc::kill(self.child.id() as libc::pid_t, libc::SIGTERM) };
        assert_eq!(rc, 0, "kill(SIGTERM) should succeed");
        self.wait()
    }

    pub fn kill_hard(&mut self) -> ExitStatus {
        // Simulates a crash: no chance to clean up.
        self.child.kill().expect("kill -9 should succeed");
        self.wait()
    }

    pub fn wait(&mut self) -> ExitStatus {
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
