# Phase 1 — Scaffolding and Contracts

**Goal:** An empty-but-buildable skeleton with the interfaces between core and extension
fixed in writing, so later phases implement against a contract, not guesswork.
No timer behaviour yet.

## Scope

In:
- Repo layout: `core/` (Rust crate: library + daemon binary), `extension/` (GJS),
  `dbus/` (interface XML), `todo/` (this plan). Confirm/adjust against Open Questions
  in [00-overview.md](../todo/00-overview.md).
- Install Rust toolchain (see Q3 in overview) — `cargo build` and `cargo test` must work.
- Decide and document in `dbus/org.quietclock.Core.xml` (name TBD):
  - Properties/methods: `GetState() -> (state, display_text, …)`, `StartFocus()`,
    `StartBreak()`, `EndBreak()` (≡ start focus), `GetConfig()`, `SetConfig(focus_min, break_min)`.
  - Signal(s): `StateChanged` (state and/or display value changed) — must support
    ISC-5 (update only when value/state changes) without the extension polling every second.
  - State names shared verbatim with the Rust enum: `Idle | FocusRunning | FocusFinished | BreakRunning | Overtime`.
- Decide persistence format: single state file (JSON or TOML) holding
  `state`, `phase_started_boottime_ms`, `duration_ms`, `break_id`, `overtime_notified`,
  `boot_id`, plus config (`focus_minutes`, `break_minutes`). Record the choice in the file.
- GJS extension skeleton: `metadata.json` (uuid, shell-version incl. 51.1), `extension.js`
  that registers/unregisters a panel button and logs a hello — no real UI yet.
- CI-less baseline: a `Makefile` or README with `make build / make test / make install-extension`
  targets (local install into `~/.local/share/gnome-shell/extensions/<uuid>/`).

Out: any state-machine logic, formatting, D-Bus implementation, real extension UI.

## Tasks

- [x] Create `core/Cargo.toml` + `src/main.rs` / `src/lib.rs` hello-world; `cargo test` green.
- [x] Write the D-Bus interface XML and a one-page `dbus/README.md` explaining each method/signal.
- [x] Write the persistence-format doc (`core/README.md` or `docs/` note) with an example file.
- [x] Create `extension/{metadata.json,extension.js}` skeleton; loads in GNOME without errors
      (check with `journalctl /usr/bin/gnome-shell -f` or Looking Glass).
- [x] Add `.gitignore`, `README.md` (build/run/install), initial `git init` + first commit.
- [x] Resolve Open Questions 1–3 from the overview; record answers in the ISA Decisions section.

## Tests

- `cargo build && cargo test` pass on a clean checkout — 11 tests green.
- Extension skeleton enables/disables cleanly in GNOME (M) — verified in a headless
  `gnome-shell 51.1` session: enable → `ACTIVE`, disable → `INACTIVE`, re-enable →
  `ACTIVE`, no CRITICAL/WARNING for the extension.
- D-Bus XML validates (`xmllint` + `Gio.DBusNodeInfo` contract script in `make check`).

## Done when

- [x] A fresh clone builds and tests with one documented command (`make check`).
- [x] The D-Bus contract and persistence format exist on disk and are referenced by later phases.
- [x] ISA Decisions updated with the chosen names, file locations and Rust toolchain.

## Result (2026-12-12)

Delivered: `core/` crate with the shared identities, the state vocabulary and the
`state.json` contract types (11 unit tests), `dbus/org.quietclock.Core.xml` +
`dbus/README.md`, `docs/persistence-format.md`, `core/README.md`, the GJS skeleton,
`Makefile` (`build`/`test`/`check`/`install-extension`), `tools/check-dbus-xml.py`,
`README.md`, `.gitignore`, first commit.

Open Questions 1–3 resolved in the ISA Decisions; see also `00-overview.md`.
Two notes for later phases:

- GNOME 51 requires status-area entries to be a `PanelMenu.Button`; a bare `St.Label`
  fails with "Status indicator must be an instance of PanelMenu.Button".
- The Shell only rescans the extensions directory at startup, so a new local install
  needs a Shell restart/logout before `gnome-extensions enable` can see it.
- Contracts are checked, not just documented: `make check` fails on D-Bus drift and
  the persistence tests pin the on-disk field names. Update both when the API changes.
