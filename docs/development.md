# Developing Quiet Clock

**TL;DR** — `make` builds the Rust core and runs every contract check; `make check`
is the gate before a commit, `make demo` exercises the daemon without a GNOME
session, and `tools/manual-extension-test.sh` walks the human-visible parts. This
document is the developer companion to the user-facing [`README.md`](../README.md):
architecture, commands, tools, debugging recipes and the workflow for a new
feature.

Source of truth for behaviour: [`docs/ISA-quiet-tomato.md`](ISA-quiet-tomato.md).
D-Bus contract: [`dbus/README.md`](../dbus/README.md) and
[`dbus/org.quietclock.Core.xml`](../dbus/org.quietclock.Core.xml). Persisted
format: [`docs/persistence-format.md`](persistence-format.md).

## Architecture and layout

**TL;DR** — Rust owns state, time and settings; the GNOME extension is a thin
D-Bus client that only renders strings, colours, clicks, the background blink
and the notification. The Settings window also carries lifecycle buttons for the
systemd user service.

```
core/        Rust crate: library + daemon binary (state, timekeeping, config, D-Bus)
  systemd/   user unit for the daemon
  tests/     process-level lifecycle tests + D-Bus integration tests
extension/   GNOME Shell extension: extension.js, logic.js, prefs.js, stylesheet.css
dbus/        D-Bus interface XML and its contract documentation
docs/        ISA, phase plan, persistence format, this guide, README images
tools/       contract checks, extension-logic tests, demo and manual-test scripts
```

Commit boundaries that keep the design honest:

| Contract | Source of truth |
|---|---|
| D-Bus API (`org.quietclock.Core`) | [`dbus/org.quietclock.Core.xml`](../dbus/org.quietclock.Core.xml), explained in [`dbus/README.md`](../dbus/README.md) |
| Persisted state + config (`~/.local/share/quiet-clock/state.json`) | [`docs/persistence-format.md`](persistence-format.md), types in `core/src/persist.rs` |
| State vocabulary (`Idle`, `FocusRunning`, `FocusFinished`, `BreakRunning`, `Overtime`) | `core/src/state.rs`, shared verbatim by JSON and D-Bus |
| Display text and blink rates | `core/src/display.rs` — pure functions, no clock or I/O |
| Focus/break colours and click decisions | `extension/logic.js` + `extension/stylesheet.css`, tested by `make check-extension` |
| Daemon start/stop/restart | `extension/prefs.js` runs `systemctl --user`; lifecycle control, not a setting or a D-Bus method |

Runtime data (state + config) lives in one removable directory:
`${QUIET_CLOCK_DATA_DIR:-${XDG_DATA_HOME:-~/.local/share}/quiet-clock}/state.json`.
`QUIET_CLOCK_DATA_DIR` is the test/portable override. There is no GSettings
schema, no separate config file and no network access. The top-bar label uses a
monospace face and tabular figures so changing digits never shift the panel.

**Status:** v0.1.0, Phase 6 complete. Phase notes are in [`docs/done/`](done/) and
the plan in [`docs/todo/00-overview.md`](todo/00-overview.md). The only ISA checks
still owed are the real suspend/resume **M** check (ISC-22) and a live glance at
the red focus palette, the darker break green and the background-only overtime
blink (ISC-18).

## Prerequisites

**TL;DR** — Rust 1.89+, GNOME Shell 51, and the test tools `gjs`, `xmllint`,
`python3-gobject`, `dbus-daemon`/`gdbus`; `rustfmt`/`clippy` are optional.

- Rust (tested with `rustc` 1.100 / `cargo` 1.100; the crate needs 1.89 for
  `zbus` 6)
- GNOME Shell 51.1
- `gjs` (ships with GNOME Shell; runs the extension-logic checks in `make check`)
- `xmllint`, `python3` with PyGObject (for `make check`)
- `dbus-daemon` and `gdbus` (integration tests and `make demo`; part of a normal
  Fedora/Debian desktop install)
- Optional: `rustfmt` and `clippy` packages for `make fmt` / `make lint`

## Build and test

**TL;DR** — `make check` runs the D-Bus contract, the extension logic and the
full Rust suite; unit tests use a fake clock, integration tests start a private
`dbus-daemon`, so none of it touches your session bus.

```sh
make            # cargo build + contract checks + tests
make test       # cargo test (unit + daemon lifecycle, no GNOME needed)
make check      # xmllint + D-Bus contract + extension logic + cargo tests
make check-dbus       # XML introspection contract only
make check-extension  # plain gjs: clicks, menu visibility, colours, blink intervals
make run-daemon       # run the daemon in the foreground (Ctrl+C stops it)
```

`make test` includes process-level checks that spawn the real daemon, kill it
mid-focus and mid-overtime, restart it and assert the state survived, and that
`ldd` shows no GNOME/GLib libraries. The D-Bus suite
(`core/tests/dbus_service.rs`) starts a **private `dbus-daemon` per test**, so it
never touches your session bus and can run in parallel. It asserts the contract by
introspection, change-only signals (one per second in break/overtime, none per
second in focus), `BreakEnded` exactly once across restarts, command semantics,
`Reset`, config round-trip and restart recovery. A fresh data directory stays
`Idle` until an explicit command: starting the daemon never starts a phase.

`make check-extension` runs `tools/test-extension-logic.js` with plain `gjs`: the
left-click decision table for every state (ISC-7/8), "End break" menu visibility
(ISC-9), the focus/break colour classes and the background-only blink class
(ISC-18), and the 0.5/1/2 Hz blink intervals (ISC-18/19). No Shell, display or bus
is needed.

Optional quality gates:

```sh
make fmt     # cargo fmt (needs the rustfmt package)
make lint    # cargo clippy --all-targets -- -D warnings
```

## Install and run

**TL;DR** — `make install` composes the daemon unit and the extension and enables
both. For development, install the two halves separately so you can restart the
daemon or reload just the extension.

One command installs and enables both:

```sh
make install              # daemon + systemd unit + extension, then enables them
```

Or install the two pieces separately:

```sh
make install-daemon       # binary to ~/.local/bin, unit to ~/.config/systemd/user
systemctl --user enable --now quiet-clock.service

make install-extension    # copy extension/ into ~/.local/share/gnome-shell/extensions/<uuid>/
gnome-extensions enable quiet-clock@quietclock.org
```

`make install-daemon` restarts an already-running service after replacing the
binary, so the new daemon code takes effect immediately (state is reloaded from
`state.json`, ISC-23). On Wayland, a **newly installed extension directory** — or
any changed extension JavaScript/CSS — needs one logout/login before the Shell
loads it; re-enabling the extension is not enough because GJS caches the module.
Settings changes do not need a reload: the preferences window is a fresh process
each time.

Settings also has a **Timer daemon** group with a status row and **Start**,
**Stop** and **Restart** buttons. They call `systemctl --user <action>
quiet-clock.service` asynchronously, so the window never blocks. Stopping keeps
the phase on disk and starting/restarting resumes it from the stored timestamps.
If the unit is not installed, the buttons report a failure toast; use
`make install-daemon` first. These controls are lifecycle actions, not timer
settings, so ISC-25 (durations only) is unaffected.

`make uninstall` removes the extension, the daemon unit and the runtime data
directory (`~/.local/share/quiet-clock/`). `make uninstall-extension` and
`make uninstall-daemon` remove the pieces separately; those two leave the data
directory in place.

The systemd unit is deliberately desktop-independent (no GNOME libraries, no
autostart entry): it starts with the user manager, survives a Shell restart and
restarts after a crash (`Restart=on-failure`, a clean SIGTERM stop is not
restarted). It needs `DBUS_SESSION_BUS_ADDRESS`, which the user manager always
exports in a GNOME session; if the bus is missing or the name is already owned,
the daemon exits non-zero and systemd retries.

## Tools for developing and debugging

**TL;DR** — use `make demo` for a side-effect-free daemon, the `gdbus` recipes
below to drive or watch the D-Bus API, and the manual script for anything only a
human can confirm in the Shell.

| Tool | What it is for |
|---|---|
| `make` / `make check` | Build and run all automated evidence: Rust tests, D-Bus contract, extension logic. |
| `make check-dbus` (`tools/check-dbus-xml.py`) | Validates the live XML and the state vocabulary; catches contract drift. |
| `make check-extension` (`tools/test-extension-logic.js`) | Plain `gjs` tests for click mapping, menu visibility, colour classes and blink intervals. |
| `make demo` (`tools/demo.sh`) | Private bus + throwaway state, seeds a break ending in two seconds and drives the real daemon with `gdbus`. No side effects. |
| `tools/manual-extension-test.sh` | Guided one-cycle human pass at 1-minute phases using a throwaway core: menu, colours, background-only blink, notification. |
| `gdbus` / `busctl` | Call methods, inspect the live interface, watch signals. Recipes below. |
| `systemctl --user` / `journalctl --user` | Daemon lifecycle and logs. |
| `gnome-extensions` | `info`, `disable`, `enable` the extension from a terminal. |
| GNOME Shell Looking Glass (`Alt+F2`, then `lg`) | Inspect extension errors and Shell state interactively. |

### Drive the core from the command line

The daemon is usable without the extension. Two ways:

```sh
make demo     # private bus + throwaway state, ends in ~4 s; no side effects
```

or against your real session bus (stop the systemd unit first if it is running):

```sh
make run-daemon    # foreground; Ctrl+C stops it
```

Then in another terminal:

```sh
# What the extension calls
gdbus call --session --dest org.quietclock.Core \
  --object-path /org/quietclock/Core --method org.quietclock.Core.GetState

gdbus call --session --dest org.quietclock.Core \
  --object-path /org/quietclock/Core --method org.quietclock.Core.StartFocus

gdbus call --session --dest org.quietclock.Core \
  --object-path /org/quietclock/Core --method org.quietclock.Core.SetConfig 30 10

gdbus call --session --dest org.quietclock.Core \
  --object-path /org/quietclock/Core --method org.quietclock.Core.Reset

# Watch signals (focus changes about once a minute; break and overtime once a
# second; BreakEnded when the break hits zero)
gdbus monitor --session --dest org.quietclock.Core

# Inspect the exported API (must match dbus/org.quietclock.Core.xml)
busctl --user introspect org.quietclock.Core /org/quietclock/Core
```

The full cycle takes real time (focus 25 min, break 5 min by default). Use a
throwaway state or change `SetConfig`, or use `make demo` for a fast look at the
overtime behaviour (it seeds a break that ends two seconds after startup).

## Debugging

**TL;DR** — `--:--` means the extension is loaded but the daemon is not on the
bus; check the unit first, then the state file, then the Shell log. Use
`gdbus monitor` to see whether the core or the UI is at fault.

- `cargo: command not found` → install the Rust toolchain (`cargo`, `rustc`).
- `make check` fails on `import gi` → install `python3-gobject`.
- `make check` fails on `gjs` → install the `gjs` package (normally part of GNOME).
- **The UI shows an older build** (for example no red focus background, or a
  break display in minutes only) → the installed files or the running daemon are
  stale. Compare `stat` times and hashes of
  `~/.local/share/gnome-shell/extensions/quiet-clock@quietclock.org/` and
  `~/.local/bin/quiet-clock-daemon` with the checkout, then run
  `make install-extension` and `make install-daemon` (which now restarts the
  service). Log out and back in on Wayland to reload the extension JavaScript and
  CSS. Check with `systemctl --user status quiet-clock.service` that the process
  start time is recent.
- The panel shows `--:--` → the extension is loaded but `org.quietclock.Core` is
  not on the session bus. Start the daemon (Settings → **Timer daemon → Start**,
  `systemctl --user start quiet-clock.service`, or `make run-daemon`); the
  extension reconnects automatically. First confirm the name exists with
  `busctl --user list | grep quietclock`.
- Settings → **Timer daemon** reports a failure toast → the unit is probably not
  installed or `systemctl` is missing. Run `make install-daemon`, then check
  `systemctl --user status quiet-clock.service`.
- The digits do not update during a break → call `GetState` and watch
  `gdbus monitor`; the core should emit a new `MM:SS` value every second. If the
  core is silent, the daemon is stale or not the process you think it is.
- The timer is already counting after a logout/login → that is a same-boot daemon
  restart (ISC-23), not a phase started by the system. After a real reboot the
  clock always starts Idle (ISC-24); run `Reset` in Settings to stop a phase
  without waiting for the countdown.
- Right-click → Settings does nothing right after adding `prefs.js` in a running
  Wayland session → GNOME caches "has prefs" when it starts. Log out and back in
  once; the Settings window then opens (it is rebuilt each time, so later edits
  need no extra reload).
- Changed extension JavaScript does not take effect → on Wayland, log out and
  back in (or disable/enable the extension if the Shell permits it). Check
  `gnome-extensions info quiet-clock@quietclock.org`.
- `cannot serve org.quietclock.Core ... Name already taken` → another daemon is
  running (`systemctl --user status quiet-clock.service` or a stray
  `make run-daemon`).
- The D-Bus tests fail with `dbus-daemon is installed` → install the
  `dbus-daemon`/`dbus-tools` package; no test touches the real session bus.
- Shell-side log for the extension:
  `journalctl --user -f -o cat /usr/bin/gnome-shell | grep quiet-clock`.
- Daemon log: `journalctl --user -u quiet-clock.service -f`.
- Inspect persisted state: `${XDG_DATA_HOME:-~/.local/share}/quiet-clock/state.json`
  (format and load rules in [`persistence-format.md`](persistence-format.md)).
- Reset a wedged development state safely: stop the service, delete the
  throwaway/real data directory only if you accept losing the phase and config, or
  call `Reset` / `SetConfig` over D-Bus.

The guided human pass (`tools/manual-extension-test.sh`) starts a throwaway core
with 1-minute phases, so your real `state.json` and config are never touched. It
refuses to run while another daemon owns `org.quietclock.Core`; stop
`quiet-clock.service` first. It checks each state over D-Bus and asks you to
confirm the human bits:

```sh
systemctl --user stop quiet-clock.service
./tools/manual-extension-test.sh
```

At the end it stops the throwaway core; restart your real one with
`systemctl --user start quiet-clock.service`.

## Adding a feature

**TL;DR** — change the ISA first, keep the core pure and GNOME-free, add the
D-Bus contract change to the XML, make the extension decision testable in
`logic.js`, then run `make check` and the manual pass.

1. **Write the criterion.** Add or amend an ISC in `docs/ISA-quiet-tomato.md` with
   its check type (**U** fake-clock unit, **I** D-Bus integration, **M** manual
   GNOME) and a dated decision explaining the trade-off.
2. **Core first.** Put state/time/display logic in `core/src/` with unit tests. No
   GNOME, D-Bus or I/O in `state.rs`/`display.rs`; everything time-dependent must
   derive from stored timestamps through the injected `Clock`.
3. **Contract next.** If the extension needs a new method/signal/field, update
   `dbus/org.quietclock.Core.xml` and `dbus/README.md` together, then
   `core/src/dbus.rs` and the integration tests.
4. **Extension last.** Keep `extension.js` thin. Put local decisions (click
   mapping, style selection, blink interval) in `extension/logic.js` and test them
   in `tools/test-extension-logic.js`. Add any new stylesheet selector to that
   test too.
5. **Prove it.** `make check`, then `tools/manual-extension-test.sh` for the
   **M** parts (colour, background-only blink, notification, menu). Update the ISA
   tick only after the stated check passes.

Historical phase notes live in [`docs/done/`](done/) and the original plan in
[`docs/todo/00-overview.md`](todo/00-overview.md); they describe how the current
design was reached, not the current rules.

## Packaging notes

Version `0.1.0` is shared by `core/Cargo.toml`, `extension/metadata.json` and the
`v0.1.0` tag. Local install only for now: no tarball or extensions.gnome.org
submission. The extension UUID is `quiet-clock@quietclock.org`; the D-Bus name,
object path and interface are `org.quietclock.Core`, `/org/quietclock/Core` and
`org.quietclock.Core`. The project is MIT licensed; see [`LICENSE`](../LICENSE).
