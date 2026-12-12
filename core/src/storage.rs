//! Atomic persistence of `state.json` (Phase 3).
//!
//! Everything this project stores lives in one directory, so uninstalling means
//! deleting one tree (see `docs/persistence-format.md`):
//!
//! ```text
//! ${QUIET_CLOCK_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/quiet-clock}/
//! └── state.json
//! ```
//!
//! Writes are atomic: the record is written and fsynced to a temporary file in the
//! same directory, then `rename`d over `state.json`, then the directory itself is
//! fsynced. A crash at any point leaves either the previous or the new record,
//! never a torn one.
//!
//! Loading never panics: a missing, unreadable, malformed or incoherent file yields
//! an Idle record with the default config plus a [`LoadNotice`] explaining what
//! happened. The daemon turns that into a warning on stderr.

use std::env;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::persist::{Config, PersistedState};
use crate::{DATA_DIR_NAME, STATE_FILE_NAME};

/// Resolves the data directory, honouring the environment in this order:
///
/// 1. `QUIET_CLOCK_DATA_DIR` (tests, portable instances),
/// 2. `$XDG_DATA_HOME/quiet-clock` (only if absolute, as the XDG spec requires),
/// 3. `$HOME/.local/share/quiet-clock`,
/// 4. `.local/share/quiet-clock` relative to the working directory (no HOME).
pub fn default_data_dir() -> PathBuf {
    data_dir_from(
        env::var_os("QUIET_CLOCK_DATA_DIR").map(PathBuf::from),
        env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        env::var_os("HOME").map(PathBuf::from),
    )
}

/// Pure part of [`default_data_dir`], so the precedence is testable without
/// mutating the process environment.
pub fn data_dir_from(
    override_dir: Option<PathBuf>,
    xdg_data_home: Option<PathBuf>,
    home: Option<PathBuf>,
) -> PathBuf {
    if let Some(dir) = override_dir {
        return dir;
    }
    let base = xdg_data_home
        .filter(|path| path.is_absolute())
        .or_else(|| home.map(|home| home.join(".local/share")))
        .unwrap_or_else(|| PathBuf::from(".local/share"));
    base.join(DATA_DIR_NAME)
}

/// Result of [`StateStore::load`]: always a usable record, plus what went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub state: PersistedState,
    /// `None` when an existing record loaded cleanly.
    pub notice: Option<LoadNotice>,
}

/// Why [`StateStore::load`] did not return an on-disk record verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadNotice {
    /// No file yet: first run, normal (not an error).
    Missing,
    /// The file exists but cannot be read (permissions, I/O, it is a directory).
    Unreadable(String),
    /// The file was read but rejected: malformed JSON, unknown field/state,
    /// unsupported version, invalid config or incoherent phase fields.
    Rejected(String),
}

impl std::fmt::Display for LoadNotice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadNotice::Missing => write!(f, "no saved state yet, starting idle"),
            LoadNotice::Unreadable(reason) => {
                write!(f, "state file is unreadable ({reason}), starting idle")
            }
            LoadNotice::Rejected(reason) => {
                write!(f, "state file rejected ({reason}), starting idle")
            }
        }
    }
}

/// A directory holding the one `state.json` file (plus transient temp files).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateStore {
    dir: PathBuf,
}

impl StateStore {
    /// Store rooted at an explicit directory (tests, alternate instances).
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Store rooted at [`default_data_dir`] (what the daemon uses).
    pub fn from_env() -> Self {
        Self::new(default_data_dir())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn state_path(&self) -> PathBuf {
        self.dir.join(STATE_FILE_NAME)
    }

    /// Loads the record, falling back to Idle + default config on any problem.
    pub fn load(&self) -> Loaded {
        let fallback = || PersistedState::idle(String::new(), Config::default());

        let raw = match fs::read_to_string(self.state_path()) {
            Ok(raw) => raw,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Loaded {
                    state: fallback(),
                    notice: Some(LoadNotice::Missing),
                };
            }
            Err(err) => {
                return Loaded {
                    state: fallback(),
                    notice: Some(LoadNotice::Unreadable(err.to_string())),
                };
            }
        };

        match PersistedState::from_json_str(&raw) {
            Ok(state) => Loaded {
                state,
                notice: None,
            },
            Err(err) => Loaded {
                state: fallback(),
                notice: Some(LoadNotice::Rejected(err.to_string())),
            },
        }
    }

    /// Atomically writes `state` as pretty JSON (one trailing newline).
    ///
    /// The temp file lives in the same directory so `rename` stays atomic; it is
    /// fsynced before the rename and the directory is fsynced afterwards, which is
    /// what makes the write survive a crash or power loss.
    pub fn save(&self, state: &PersistedState) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let contents = state.to_json_pretty();
        let temp = self.temp_path();

        let write_result = (|| -> io::Result<()> {
            // `truncate` rather than `create_new`: a temp file left behind by a crash
            // whose pid we later reuse must not block saving. The name is unique to
            // this process and write, so nobody else can be writing it.
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&temp)?;
            file.write_all(contents.as_bytes())?;
            file.sync_all()
        })();
        if let Err(err) = write_result {
            let _ = fs::remove_file(&temp);
            return Err(err);
        }

        if let Err(err) = fs::rename(&temp, self.state_path()) {
            let _ = fs::remove_file(&temp);
            return Err(err);
        }

        // Best effort: the rename is already atomic and visible; the directory fsync
        // only makes it durable (some filesystems refuse to fsync a directory).
        if let Ok(dir) = File::open(&self.dir) {
            let _ = dir.sync_all();
        }
        Ok(())
    }

    /// Unique temp path in the data directory; a leftover can never be mistaken
    /// for `state.json` because of the leading dot and `.tmp` suffix.
    fn temp_path(&self) -> PathBuf {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        self.dir.join(format!(
            ".{STATE_FILE_NAME}.{}.{}.tmp",
            std::process::id(),
            sequence
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::State;
    use crate::test_support::TempDir;

    fn running_focus() -> PersistedState {
        PersistedState {
            version: crate::persist::FORMAT_VERSION,
            boot_id: "boot-a".into(),
            state: State::FocusRunning,
            phase_started_boottime_ms: 1_000,
            duration_ms: 25 * 60_000,
            break_id: 0,
            overtime_notified: false,
            config: Config::new(50, 10).unwrap(),
        }
    }

    #[test]
    fn data_dir_precedence_is_override_xdg_home_fallback() {
        let override_dir = Some(PathBuf::from("/tmp/override"));
        let xdg = Some(PathBuf::from("/xdg"));
        let home = Some(PathBuf::from("/home/me"));
        assert_eq!(
            data_dir_from(override_dir.clone(), xdg.clone(), home.clone()),
            PathBuf::from("/tmp/override")
        );
        assert_eq!(
            data_dir_from(None, xdg.clone(), home.clone()),
            PathBuf::from("/xdg").join(DATA_DIR_NAME)
        );
        // A relative XDG_DATA_HOME is invalid per the spec and must be ignored.
        assert_eq!(
            data_dir_from(
                None,
                Some(PathBuf::from("relative")),
                Some(PathBuf::from("/home/me"))
            ),
            PathBuf::from("/home/me/.local/share").join(DATA_DIR_NAME)
        );
        assert_eq!(
            data_dir_from(None, None, home),
            PathBuf::from("/home/me/.local/share").join(DATA_DIR_NAME)
        );
        assert_eq!(
            data_dir_from(None, None, None),
            PathBuf::from(".local/share").join(DATA_DIR_NAME)
        );
    }

    #[test]
    fn save_then_load_round_trips_every_field() {
        let temp = TempDir::new("storage-round-trip");
        let store = StateStore::new(temp.path());
        let state = running_focus();

        store.save(&state).unwrap();
        let loaded = store.load();

        assert_eq!(loaded.notice, None);
        assert_eq!(loaded.state, state);
        assert_eq!(store.state_path(), temp.path().join(STATE_FILE_NAME));
        let raw = fs::read_to_string(store.state_path()).unwrap();
        assert!(raw.ends_with("}\n"), "pretty JSON with one trailing newline");
        assert!(raw.contains("\"focus_minutes\": 50"));
    }

    #[test]
    fn save_leaves_no_temporary_files_behind() {
        let temp = TempDir::new("storage-temp-cleanup");
        let store = StateStore::new(temp.path());
        store.save(&running_focus()).unwrap();
        store.save(&running_focus()).unwrap();

        let leftovers: Vec<_> = fs::read_dir(temp.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name())
            .filter(|name| name != STATE_FILE_NAME)
            .collect();
        assert!(leftovers.is_empty(), "unexpected files: {leftovers:?}");
    }

    #[test]
    fn saving_over_an_existing_file_replaces_it_completely() {
        let temp = TempDir::new("storage-replace");
        let store = StateStore::new(temp.path());
        store.save(&running_focus()).unwrap();

        let idle = PersistedState::idle("boot-b", Config::default());
        store.save(&idle).unwrap();
        assert_eq!(store.load().state, idle);
    }

    #[test]
    fn missing_file_is_a_normal_first_run() {
        let temp = TempDir::new("storage-missing");
        let loaded = StateStore::new(temp.path().join("not-created")).load();

        assert_eq!(loaded.notice, Some(LoadNotice::Missing));
        assert_eq!(loaded.state.state, State::Idle);
        assert_eq!(loaded.state.config, Config::default());
    }

    #[test]
    fn corrupt_json_falls_back_to_idle_defaults() {
        let temp = TempDir::new("storage-corrupt");
        let store = StateStore::new(temp.path());
        fs::write(store.state_path(), "{ not json").unwrap();

        let loaded = store.load();
        assert!(matches!(loaded.notice, Some(LoadNotice::Rejected(_))));
        assert_eq!(loaded.state.state, State::Idle);
        assert_eq!(loaded.state.config, Config::default());
        assert_eq!(loaded.state.phase_started_boottime_ms, 0);
    }

    #[test]
    fn unsupported_version_and_invalid_config_are_rejected() {
        let temp = TempDir::new("storage-rejected");
        let store = StateStore::new(temp.path());

        let raw = running_focus().to_json_pretty().replace("\"version\": 1", "\"version\": 9");
        fs::write(store.state_path(), raw).unwrap();
        assert!(matches!(
            store.load().notice,
            Some(LoadNotice::Rejected(_))
        ));

        let raw = running_focus()
            .to_json_pretty()
            .replace("\"break_minutes\": 10", "\"break_minutes\": 0");
        fs::write(store.state_path(), raw).unwrap();
        let loaded = store.load();
        assert!(matches!(loaded.notice, Some(LoadNotice::Rejected(_))));
        assert_eq!(loaded.state.config, Config::default());
    }

    #[test]
    fn incoherent_phase_is_rejected() {
        let temp = TempDir::new("storage-incoherent");
        let store = StateStore::new(temp.path());
        let mut state = running_focus();
        state.duration_ms = 0;
        fs::write(store.state_path(), state.to_json_pretty()).unwrap();

        assert!(matches!(
            store.load().notice,
            Some(LoadNotice::Rejected(_))
        ));
    }

    #[test]
    fn unreadable_state_path_is_reported_not_fatal() {
        let temp = TempDir::new("storage-unreadable");
        let store = StateStore::new(temp.path());
        // A directory where the file should be: read_to_string fails with EISDIR.
        fs::create_dir_all(store.state_path()).unwrap();

        let loaded = store.load();
        assert!(matches!(
            loaded.notice,
            Some(LoadNotice::Unreadable(_))
        ));
        assert_eq!(loaded.state.state, State::Idle);
        // Saving then fails cleanly instead of panicking.
        assert!(store.save(&running_focus()).is_err());
    }

    #[test]
    fn save_creates_the_data_directory() {
        let temp = TempDir::new("storage-mkdir");
        let nested = temp.path().join("a").join("b");
        let store = StateStore::new(&nested);
        store.save(&running_focus()).unwrap();
        assert!(nested.join(STATE_FILE_NAME).is_file());
    }

    #[test]
    fn os_string_override_can_point_anywhere() {
        let value: std::ffi::OsString = std::ffi::OsString::from("/var/tmp/quiet-clock");
        assert_eq!(
            data_dir_from(Some(PathBuf::from(&value)), None, None),
            PathBuf::from("/var/tmp/quiet-clock")
        );
    }
}
