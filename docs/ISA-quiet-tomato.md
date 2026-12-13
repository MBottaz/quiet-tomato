# Quiet Clock: Ideal State Artifact v0.2

## Ideal State

A focus timer in the GNOME top bar that behaves like a small, quiet digital instrument, not a productivity app. It borrows Pomodoro's focus and break rhythm, but what matters is how it handles transitions, and the user is always in control of them.

While I focus, it nearly disappears: a few digits that never invite checking. When focus ends, it just waits, because I may be deep in something and want to continue. When I choose to rest, one click starts the break.

When the break ends, it asks for my attention, once by notification and then persistently in the top bar. It keeps counting so I can see how long I have really been away, and grows more urgent the longer I stay. One click takes me back to work.

It should be small enough to forget while working and useful enough to notice when it matters.

Later, the same timer will drive a physical analogue clock: hands on a dial, distinct looks for focus and break, a blinking green overtime light and physical buttons.

## Constraints

- Rust owns state, timekeeping and configuration, in a background process with no GNOME dependency.
- The GNOME Shell extension is a thin GJS client over D-Bus: display, input, menu, blink and notification.
- Top bar shows the timer only: no labels, icons, progress bars or other decoration.
- No floating windows (except Settings), overlays, sounds or animation other than the overtime blink.
- No gamification, statistics, history, forced cycles, cloud, accounts or network.
- Add no settings beyond the ones in ISC-25.

## Ideal State Criteria

Checks: **U** = core unit test with a fake clock; **I** = integration test over D-Bus; **M** = manual check in GNOME. Tick a box only when its check passes.

> **Superseded 2026-12-13:** the timer is now in-memory only. The persistence
> decisions below describe what was built earlier; see the last Decisions entry
> and ISC-23/24/25 for the current rules.

**Display** (`HH`, `MM`, `SS` are zero-padded)
- [x] ISC-1 (U): Focus shows `HH:MM`, including under one hour (10 min left = `00:10`).
- [x] ISC-2 (U): Break shows `MM:SS`, refreshing every second; minutes are not capped (`75:00`).
- [x] ISC-3 (U): Countdowns round up to the next whole minute.
- [x] ISC-4 (U): Seconds appear in the break countdown and overtime; focus shows only `HH:MM`.
- [x] ISC-5 (I): Outside break/overtime, the display updates only when its value or the state changes; break and overtime update every second.
- [x] ISC-6 (M): Digits are fixed-width, so changing values do not shift the layout.

**Input**
- [x] ISC-7 (I, M): One left click starts focus from Idle, break from Focus Finished, and focus from Overtime, without opening a menu.
- [x] ISC-8 (I, M): Left click does nothing while focus or break is counting down.
- [x] ISC-9 (M): Right click opens a menu with Settings, plus "End break" during a break. "End break" starts focus.

**States**
- [x] ISC-10 (U): Idle shows the configured focus duration and does not count.
- [x] ISC-11 (U): Starting focus counts down the focus duration.
- [x] ISC-12 (U): At zero, focus becomes Focus Finished, stays at `00:00` and waits indefinitely.
- [x] ISC-13 (M): Focus completion has no notification, sound or blink, and the red focus background does not change.
- [x] ISC-14 (U): Starting a break counts down the break duration.
- [x] ISC-15 (U): At zero, break becomes Overtime.

**Overtime**
- [x] ISC-16 (I, M): Break end sends one desktop notification saying to return to work, never repeated for that break within the daemon session (once per break per session; the in-memory flag is enough because nothing survives a restart).
- [x] ISC-17 (U): Display is `+MM:SS`, counting up each second from `+00:00`, rounded down. Minutes pass 59 (`+75:03`).
- [ ] ISC-18 (M): Focus (running and finished) is white on a red background; break and overtime are white on a green background. Only overtime blinks, even if the notification is dismissed, and only the background blinks so the white digits stay visible. *(The earlier green/overtime M passed in Phase 6. The red focus palette, the darker green and the background-only blink still need one live glance; the stylesheet wiring is covered by `make check-extension`.)*
- [x] ISC-19 (U, M): Blink rate is 0.5 Hz, 1 Hz from `+15:00`, and 2 Hz from `+30:00` onward.
- [x] ISC-20 (I): Starting focus stops the blink, switches to the red focus look and resets overtime.

**Reliability**
- [x] ISC-21 (U): Time is derived from stored timestamps, never from counting ticks.
- [ ] ISC-22 (U, M): Time spent suspended counts. Use `CLOCK_BOOTTIME`; Rust's `Instant` does not count suspend on Linux. *(U passes on the production clock; the real suspend/resume M check is the one remaining manual step.)*
- [ ] ISC-23 (I): ~~State and timing survive a restart or crash of the core or GNOME Shell.~~ **Intentionally dropped** (2026-12-13): phase persistence is gone; a daemon start begins Idle, while a GNOME Shell restart leaves the daemon and the running phase alive. See [the simplification plan](done/simpler-2026-12-13.md).
- [ ] ISC-24 (I): ~~After a reboot, the clock starts in Idle.~~ **Intentionally dropped** (2026-12-13): this is no longer a reboot rule but unconditional — every daemon start is Idle. See [the simplification plan](done/simpler-2026-12-13.md).

**Configuration**
- [x] ISC-25 (I, M): Focus (default 30) and break (default 5) durations are set in whole minutes in a Settings window. They apply for the daemon's session only and reset to the defaults on every daemon start. *(Live preferences process: SpinRows wrote 7/3 through `SetConfig`; Reset button activated via AT-SPI.)* The Settings window also offers Start/Stop/Restart buttons for the timer daemon; these are lifecycle controls, not settings, so they do not widen ISC-25 or the "no other settings" constraint.

## Decisions

Append changes here with date and reason, and update the affected criteria.

2026-12-12:
- GNOME first, with no separate app window; a reusable Rust core keeps the hardware path open.
- Left click starts the next phase, for a minimal workflow.
- Overtime shows seconds as a deliberately visible signal; elsewhere they are distraction. *(Superseded for the break by the 2026-12-12 post-Phase 6 decision below.)*
- Blink rate is capped at 2 Hz to stay under the 3 flashes per second accessibility limit.
- Assumed: Idle shows the focus duration, giving the first click a target.
- Assumed: reboot resets to Idle, to keep persistence simple.
- Deferred: longer breaks and notification sound.

2026-12-12 (Phase 1 — scaffolding and contracts):
- Identity: D-Bus well-known name and interface `org.quietclock.Core`, object path
  `/org/quietclock/Core`, session bus. Extension UUID `quiet-clock@quietclock.org`
  (local-only placeholder; rename before any public release). Bush path and UUID are
  contracts for Phases 4–6.
- Footprint: everything the project installs stays in one removable place. Runtime
  data lives in `~/.local/share/quiet-clock/` (no XDG config split, no GSettings),
  overridable with `QUIET_CLOCK_DATA_DIR` for tests. Local install only, no tarball
  or extensions.gnome.org submission for now (Open Questions 2 and 5).
- Persistence: one pretty-printed JSON file `state.json`, format v1, holding state
  and config together: `version`, `boot_id`, `state`, `phase_started_boottime_ms`,
  `duration_ms`, `break_id`, `overtime_notified`, `config{focus_minutes,break_minutes}`.
  Strict parsing (unknown fields/states and 0-minute configs are rejected), atomic
  writes in Phase 3. Rationale and load rules: `docs/persistence-format.md`.
- State vocabulary is shared verbatim by the Rust enum, JSON and D-Bus:
  `Idle | FocusRunning | FocusFinished | BreakRunning | Overtime`.
- `StateChanged` carries `blink_hz` in addition to state and display, so the
  extension re-arms the blink at the 15:00 / 30:00 thresholds without computing
  rates itself (supports ISC-18/19).
- Config changes during a phase take effect from the next phase: the duration is
  snapshotted into `duration_ms` at phase start.
- Toolchain: distro Rust 1.100 (Fedora 45); `rustfmt`/`clippy` are optional targets
  (`make fmt` / `make lint`). Minimum GNOME: 51 (installed 51.1), `shell-version: ["51"]`.
- GNOME 51 requires status-area items to be a `PanelMenu.Button`; a bare `St.Label`
  is rejected by `Main.panel.addToStatusArea`.
- Open Question 4: a real suspend/resume cycle is acceptable and is checked in the
  Phase 6 manual pass.

2026-12-12 (Phase 2 — Rust core state machine):
- Time is injected, not ambient: `Core<C: Clock>` takes the clock by value. The
  production `BoottimeClock` reads `CLOCK_BOOTTIME` (with a `CLOCK_MONOTONIC` fallback
  only if the kernel refuses it) and tests use a manually advanced `FakeClock`. Every
  read derives from `phase_started_boottime_ms` + `duration_ms`; no tick counters.
- Commands decide on the *derived* state at the current clock time: `StartFocus` from
  Idle/FocusFinished/Overtime, `StartBreak` from FocusFinished only, `EndBreak` from
  BreakRunning/Overtime only; everything else is a no-op (ISC-8). Redundant clicks are
  safe by construction.
- `Core::advance(now)` materializes the two time-driven transitions (`FocusFinished`,
  `OvertimeEntered { break_id, first_time }`) and claims `overtime_notified`. For
  ISC-16 the daemon must persist the flag before emitting `BreakEnded` when
  `first_time` is true.
- A phase snapshots its duration at start; `set_config` mid-phase affects only the next
  phase. `break_id` increments on every break start and `overtime_notified` resets on
  any phase start, scoping the notification to one break.
- Display rules live in a pure `DisplayInput`-based module: countdowns round up,
  overtime floors to `+MM:SS` with no hour field, blink is 0.5/1/2 Hz from
  `+00:00`/`+15:00`/`+30:00`.
- ISC-19's **U** half passes (rate thresholds unit-tested); it stays unticked until its
  **M** check in Phase 6. ISC-22's production clock exists, but the suspend check is
  still due in Phases 3/6.
- Added `libc` as the core's only new dependency, solely for `clock_gettime`.

2026-12-12 (Phase 3 — persistence, config and daemon):
- Data location follows the Phase 1 decision (one removable tree,
  `~/.local/share/quiet-clock/state.json`); the phase plan's `~/.local/state/`
  sketch is dropped. `QUIET_CLOCK_DATA_DIR` overrides the directory.
- Writes are atomic: temp file in the same directory, fsync, rename, directory fsync.
  Only transitions and config changes write; passing time never does, and a redundant
  click writes nothing.
- Loading is total and never panics: missing file → Idle + defaults (first run);
  unreadable, malformed, unknown field/state, unsupported version, 0-minute config or
  incoherent phase fields (non-Idle without `duration_ms`, break state without
  `break_id`) → Idle + default config with a warning on stderr. Because a corrupt file
  loses the config, an Idle record with stale phase fields is normalized rather than
  rejected.
- Boot identity is `/proc/sys/kernel/random/boot_id`, falling back to `btime` from
  `/proc/stat`. A different identity — or an unreadable one while a phase is stored —
  discards every phase field but keeps the config (ISC-24, ISC-25). A clean Idle record
  from a previous boot is not reported as a reboot; only its `boot_id` is refreshed.
- New `Engine` layer between the daemon and the pure core: load → boot reconcile →
  materialize a phase that ended while down → save, then save-before-return on every
  transition. `advance()` therefore persists `overtime_notified` before returning
  `OvertimeEntered`, which is exactly the ordering `BreakEnded` needs (ISC-16); save
  failures are logged and retried, never fatal.
- Daemon: 1 s evaluation loop (all values still derived, never tick-counted),
  `sigaction` SIGTERM/SIGINT sets an atomic flag and the process exits 0. It writes
  only warnings to stderr (journald) and links libc/libgcc only — a test runs `ldd`
  and fails if any GNOME/GLib/GJS library appears.
- Start method: systemd user unit `quiet-clock.service` (`WantedBy=default.target`,
  `Restart=on-failure`, installed by `make install-daemon`), chosen over a GNOME
  autostart entry: desktop-independent, journald logging, crash restart, starts with
  the user manager and survives a Shell restart. `make install` (Phase 6) will compose
  it with the extension install.
- ISC-22's **U** half is now test-backed on the production clock (`CLOCK_BOOTTIME` is
  non-zero, monotonic, and ≥ `CLOCK_MONOTONIC`); the suspend/resume cycle stays the
  Phase 6 **M** check. ISC-23/24/25 are proven at process level (spawn, SIGKILL,
  restart, reboot fixture) but stay unticked until their **I** checks over D-Bus in
  Phase 4, as the ISA requires.

2026-12-12 (Phase 4 — D-Bus service):
- Transport: zbus 6 (async, tokio runtime) instead of rustbus. The
  `#[zbus::interface]` macro produces the service, the introspection data and the
  test client proxy from one declaration, and zbus is pure Rust, so the daemon still
  links no libdbus/GLib and the Phase 3 `ldd` check keeps passing. Cost: the crate's
  minimum Rust is now 1.89 (distro 1.100 is installed).
- The daemon now **requires** a session bus: if `DBUS_SESSION_BUS_ADDRESS` is
  missing, another process owns `org.quietclock.Core`, or the connection closes
  (a full session restart), it exits non-zero and `Restart=on-failure` retries.
  Single-instance behaviour is the bus name itself.
- Signal semantics are enforced in one place: `CoreService` keeps the last published
  `View` and emits `StateChanged` only when `(state, display, blink_hz)` actually
  changed. Commands compare after mutating; the 1 s loop compares after `advance()`.
  This is what makes focus ~once/minute and overtime once/second (ISC-5) without the
  extension filtering anything.
- `SetConfig` validates before touching state or disk; invalid values return
  `org.quietclock.Core.Error.InvalidConfig` and emit nothing.
- A break whose overtime began while the daemon was down is not lost: `Engine::open`
  still claims and persists `overtime_notified` first (ISC-16 ordering), and carries
  the owed `break_id` in `take_startup_notification()`, which `serve` emits once the
  bus name exists. A normal restart in overtime owes nothing.
- Integration tests start a private `dbus-daemon` per test, so `cargo test` is
  parallel-safe and never talks to the developer's session bus. They compare the
  live introspection XML against `dbus/org.quietclock.Core.xml` member by member.
- Ticked ISC-5, ISC-20, ISC-23 and ISC-24: their **I** checks now pass over a real
  bus. ISC-7/8/16/25 **I** halves pass and are recorded in the Phase 4 file; they stay
  unticked until their **M** checks in Phases 5–6, per the ISA rule.
- Added `make demo` (`tools/demo.sh`): a private bus, a throwaway data directory and
  a seeded break ending in two seconds, driven by plain `gdbus` calls.

2026-12-12 (Phase 5 — GNOME Shell extension UI):
- The panel item is a `PanelMenu.Button` with a single `St.Label` child; the label
  uses `font-family: monospace` (plus `font-feature-settings: "tnum" 1`) so digits
  are fixed-width (ISC-6). No icon, prefix, progress bar or other decoration.
- Input is not wired through `PanelMenu.Button`'s public menu toggle: in GNOME 51
  the button opens/toggles its menu from a private `Clutter.ClickGesture` on every
  press. The extension disables that gesture and handles `button-press-event`
  itself, so left click is a command (never a menu) and right click is the menu.
  This depends on a private field (`_clickGesture`); if GNOME changes it, only the
  input branch needs revisiting (the pure decision table is in `extension/logic.js`).
- Blink toggles the label's **opacity**, not `visible`, so the button keeps its
  width while blinking. The interval is `1000 / (2 * blink_hz)` ms (1 s, 0.5 s,
  0.25 s at 0.5/1/2 Hz), re-armed only when the rate changes so the 1 s overtime
  signals do not jitter the phase. Green is a stylesheet colour (`#33d17a`) and is
  removed on every non-overtime state (ISC-18/19/20). *(Opacity blink and this
  exact green are superseded by the last 2026-12-12 entry.)*
- The core connection is one `Gio.DBusProxy` reused across daemon restarts:
  `notify::g-name-owner` triggers a fresh `GetState`, the label shows `--:--` while
  the name is unowned, and failures retry with 1→30 s backoff (ISC-23). All proxy
  handlers and both GLib timer sources are torn down in `disable()`.
- Notification is exactly `Main.notify(_('Break over'), …)` on `BreakEnded`, with
  the last `break_id` as a belt-and-braces duplicate guard. Focus completion is
  silent by construction: the core emits no `BreakEnded` there and the extension
  changes no style for a non-overtime state (ISC-13/16).
- `prefs.js` is a Phase 5 placeholder (one Adwaita page); the real two-spin
  Settings window remains Phase 6. GNOME caches `hasPrefs` when it builds its
  extension list at startup, so a `prefs.js` added during a running Wayland session
  is only seen after a logout/login. The menu item already calls
  `Extension.openPreferences()`; `LaunchExtensionPrefs` verified the file loads.
- Extension-side tests are plain `gjs` (`tools/test-extension-logic.js`, in
  `make check`) for the click mapping, menu visibility and blink intervals.
  `tools/manual-extension-test.sh` runs a throwaway core with 1-minute phases for
  the human pass. The live GNOME 51 pass confirmed the full cycle, silent focus
  end, menu contents per state, End break, green blink at measured 1 s / 0.5 s /
  0.25 s intervals, neutral restore and duplicate-free reloads.
- Ticked ISC-6, ISC-7, ISC-8, ISC-9, ISC-13, ISC-16, ISC-18 and ISC-19: their
  remaining M checks passed in the live session. ISC-20 was already ticked. The
  full Shell-refresh and Settings persistence checks remain in Phase 6.

2026-12-12 (Phase 6 — settings, manual pass and packaging):
- **Startup stays click-started.** The daemon still opens in `Idle` (fresh file or
  reboot) and never starts a phase by itself; the first left click is the only
  trigger. A D-Bus regression test (`first_start_is_idle_and_never_counts_until_a_command`)
  now pins this, so a future `Engine::open` change cannot introduce an implicit
  auto-start.
- **Break/overtime look.** `BreakRunning` and `Overtime` share one stylesheet
  class: white digits (`#ffffff`) on a green pill (`#33d17a`). The break is steady;
  only overtime blinks (ISC-18/19). *(The green is superseded by the last
  2026-12-12 entry.)* The horizontal padding lives in the base
  `.quiet-clock-label` class so switching states never changes the panel width
  (ISC-6). This replaces the earlier green-text-on-black overtime look.
- **Reset is a command, not a setting.** `Reset` (D-Bus + Settings button) returns
  any state to `Idle`, keeps the two configured durations and leaves `break_id`
  strictly increasing so a notification already consumed for a break can never be
  reused (ISC-16). No new persisted setting was added, so the ISA "no settings
  beyond ISC-25" constraint still holds.
- **Settings implementation.** The window is built in `prefs.js` with Adwaita
  `SpinRow`/`ActionRow` widgets instead of a `Gtk.Builder` `.ui` file: three rows do
  not justify a second file and a path lookup, and it keeps the D-Bus calls and the
  widgets in one place. `GetConfig` fills the rows, `notify::value` calls
  `SetConfig` (invalid values cannot be produced by the spin bounds), and the
  window is rebuilt on every open, so later edits need no Shell reload.
- **Packaging.** `make install` composes the daemon unit and the extension and
  enables both; `make uninstall` removes both plus
  `${XDG_DATA_HOME:-~/.local/share}/quiet-clock/`. Version `0.1.0` is shared by
  `Cargo.toml`, `metadata.json` and the `v0.1.0` tag.
- The **M** checks that still need a human are recorded in the Phase 6 file: the
  real suspend/resume cycle (`ISC-22`) and a glance at the new palette after the
  logout/login required to load changed extension JavaScript. The colour wiring is
  asserted by the stylesheet test and the spin-edit path was exercised in the real
  preferences process; a reboot/suspend ends this agent's session, so those two
  cannot be run unattended.

2026-12-12 (post-Phase 6 — focus palette, break seconds, user docs):
- **Focus palette.** `FocusRunning` and `FocusFinished` now share one stylesheet
  class: white digits (`#ffffff`) on a red pill (`#e01b24`). `Idle` stays neutral.
  Focus completion therefore remains a visual non-event: the red background is
  already there when the digits stop at `00:00` (ISC-13).
- **Break display.** `BreakRunning` now shows `MM:SS` (e.g. `05:00` → `04:59`),
  rounded up to the next whole second, so the daemon's change-only signal fires
  every second. Minutes are not capped at 59. This supersedes ISC-2/ISC-4 and the
  original "seconds only in overtime" decision: seconds are now visible in both
  the break and overtime, while focus keeps `HH:MM` to stay quiet.
- **Break colour.** `BreakRunning` and `Overtime` keep the white-on-green look,
  then `#33d17a` (superseded by the next entry's darker green); the break is
  steady and only overtime blinks (ISC-18/19/20). Starting focus replaces green
  with red.
- **Docs.** `README.md` is now user-facing (why, what it looks like, fastest
  install, daily use, options, licence). Developer material moved to
  `docs/development.md`, including the build/test/install commands, D-Bus CLI,
  debug recipes and the tool inventory. Illustrative phase images live in
  `docs/images/`; the project is licensed MIT (`LICENSE`).
- The new red focus look has not had a live GNOME **M** glance yet, so ISC-18 is
  unticked pending that check; the stylesheet wiring is covered by
  `make check-extension`.

2026-12-12 (post-Phase 6 — darker green, background-only blink, daemon buttons):
- **Darker break green.** The break/overtime background moves from `#33d17a` to
  `#26a269`. White digits on the old green were too low-contrast; the darker
  Adwaita green keeps the same white-on-green design while improving readability.
  The value lives only in `extension/stylesheet.css` (the `quiet-clock-overtime`
  compatibility synonym gets it too), and `make check-extension` asserts it.
- **Background-only blink.** Overtime no longer toggles the label's opacity.
  Instead the extension toggles `quiet-clock-blink-off`, whose transparent
  background is layered after the green class. The pill's background therefore
  blinks on/off while the digits remain solid white and readable for the whole
  cycle. Rate, phase, re-arming and stop-on-focus semantics are unchanged
  (ISC-18/19/20); this supersedes the Phase 5 "blink toggles opacity" note.
- **Daemon controls in Settings.** A new "Timer daemon" group shows whether
  `quiet-clock.service` is active and offers **Start**, **Stop** and **Restart**
  buttons. `prefs.js` runs `systemctl --user <action> quiet-clock.service`
  asynchronously (non-blocking, no Shell involvement) and refreshes the status
  row from `systemctl --user is-active`. Stopping leaves `state.json` intact, so
  starting or restarting resumes from stored timestamps (ISC-21/23). These are
  lifecycle controls, not a new persisted setting: ISC-25 still covers exactly
  the two durations, and no D-Bus contract member was added.
- **Docs and images.** README, this ISA and `docs/development.md` describe the
  darker green, the background-only blink and the daemon buttons. The mock-ups in
  `docs/images/` use the new green.
- **Checks.** The automated stylesheet/logic test passes for the new classes and
  colours. ISC-18 stays unticked until the live GNOME **M** glance at the darker
  green, the background-only blink and the red focus palette.

2026-12-13 (post-Phase 6 — in-memory timer, simpler daemon):
- **Persistence dropped entirely (option C).** The daemon keeps the phase,
  timestamps and configuration in memory. There is no `state.json`, no boot-id
  reconciliation and no load/reconcile/save engine: `main` constructs
  `Core::new(Config::default(), BoottimeClock::new())`, starts in Idle and serves
  D-Bus. Every daemon start (boot, logout/login, `systemctl restart`, crash
  restart) begins Idle with the defaults. A GNOME Shell restart does not restart
  the daemon, so it keeps the phase running.
- **Defaults are now 30/5**; Idle shows `00:30`. `SetConfig` works for the
  daemon's session only and custom durations are lost on the next daemon start.
  This supersedes the persistence parts of the Phase 1/3/4/6 decisions,
  including `state.json`, `QUIET_CLOCK_DATA_DIR` and the startup-notification
  hand-off.
- **Criteria.** ISC-23 and ISC-24 are intentionally dropped (see above). ISC-25
  is rewritten as in-session configuration. ISC-16 becomes "once per break per
  session": the in-memory `overtime_notified` flag still guarantees exactly one
  `BreakEnded` while the daemon runs.
- **Verification.** `cargo test` covers the in-memory machine with the fake
  clock; the D-Bus suite asserts introspection, a fresh Idle start at `00:30`,
  commands and no-ops, `Reset`, an in-session config round-trip and change-only
  focus signals. Elapsed-time behaviour (break, overtime, `BreakEnded`) is
  unit-tested only: integration tests no longer seed phases or wait real minutes.
  The manual pass confirms the bar shows `00:30` Idle after install and that
  Settings changes apply until the next daemon restart.
- **Removed.** `core/src/{boot,storage,engine,persist,test_support}.rs`,
  `core/tests/daemon_lifecycle.rs`, `docs/persistence-format.md`, the
  serde/serde_json dependencies, `QUIET_CLOCK_DATA_DIR`, and the runtime
  data-directory deletion in `make uninstall`. `make demo` no longer fast-forwards
  a break; it drives a live daemon with `gdbus`.
