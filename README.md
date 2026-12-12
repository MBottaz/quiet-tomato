# Quiet Clock

A quiet focus timer for the GNOME top bar: a few digits that never invite checking,
one left click to start focus, one to rest, and a single notification when the break
ends. Full specification: [`docs/ISA-quiet-tomato.md`](docs/ISA-quiet-tomato.md).

> **Status: Phase 5 (GNOME Shell UI).** The timer logic is a pure Rust library,
> `state.json` is written atomically and survives crashes and reboots, and
> `quiet-clock-daemon` serves `org.quietclock.Core` on the session bus. The GNOME
> Shell extension now renders the digits, handles left/right clicks, blinks in
> overtime and shows the break notification. Settings is still the Phase 5
> placeholder window; the real one arrives in Phase 6. See
> [`docs/todo/`](docs/todo/) for the remaining plan.

## Layout

```
core/        Rust crate: library + daemon binary (state, timekeeping, config, D-Bus)
  systemd/   user unit for the daemon
  tests/     process-level lifecycle tests + D-Bus integration tests
extension/   GNOME Shell extension: extension.js, logic.js, prefs.js, stylesheet.css
dbus/        D-Bus interface XML and its contract documentation
docs/        ISA, phase plan, persistence format
tools/       contract checks, extension-logic tests, demo and manual-test scripts
```

Runtime data (state + config) lives in one removable directory:
`${QUIET_CLOCK_DATA_DIR:-${XDG_DATA_HOME:-~/.local/share}/quiet-clock}/state.json`.
See [`docs/persistence-format.md`](docs/persistence-format.md) for the file format.

## Contracts fixed in Phase 1

| Contract | Source of truth |
|---|---|
| D-Bus API (`org.quietclock.Core`) | [`dbus/org.quietclock.Core.xml`](dbus/org.quietclock.Core.xml), explained in [`dbus/README.md`](dbus/README.md) |
| Persisted state + config (`~/.local/share/quiet-clock/state.json`) | [`docs/persistence-format.md`](docs/persistence-format.md), types in `core/src/persist.rs` |
| State vocabulary (`Idle`, `FocusRunning`, `FocusFinished`, `BreakRunning`, `Overtime`) | `core/src/state.rs`, shared verbatim by JSON and D-Bus |

## Prerequisites

- Rust (tested with `rustc` 1.100 / `cargo` 1.100; the crate needs 1.89 for `zbus` 6)
- GNOME Shell 51.1
- `gjs` (ships with GNOME Shell; runs the extension-logic checks in `make check`)
- `xmllint`, `python3` with PyGObject (for `make check`)
- `dbus-daemon` and `gdbus` (integration tests and `make demo`; part of a normal
  Fedora/Debian desktop install)
- Optional: `rustfmt` and `clippy` packages for `make fmt` / `make lint`

## Build and test

```sh
make            # cargo build + contract checks + tests
make test       # cargo test (unit + daemon lifecycle, no GNOME needed)
make check      # xmllint + D-Bus contract + extension logic + cargo tests
make check-extension  # plain gjs: click mapping, menu visibility, blink intervals
make run-daemon # run the daemon in the foreground (Ctrl+C stops it)
```

`make test` includes process-level checks that spawn the real daemon, kill it
mid-focus and mid-overtime, restart it and assert the state survived, and that
`ldd` shows no GNOME/GLib libraries. The Phase 4 suite (`core/tests/dbus_service.rs`)
starts a **private `dbus-daemon` per test**, so it never touches your session bus
and can run in parallel. It asserts the Phase 1 contract by introspection,
change-only signals (one per second in overtime, none per second in focus),
`BreakEnded` exactly once across restarts, the command semantics, config
round-trip and restart recovery.

`make check-extension` runs `tools/test-extension-logic.js` with plain `gjs`: the
left-click decision table for every state (ISC-7/8), "End break" menu visibility
(ISC-9) and the 0.5/1/2 Hz blink intervals (ISC-18/19). No Shell, display or bus
is needed.

## Install and run

The extension is a thin client: start the core daemon first, then enable the
extension. For development, both are plain local installs:

```sh
make install-daemon       # binary to ~/.local/bin, unit to ~/.config/systemd/user
systemctl --user enable --now quiet-clock.service

make install-extension    # copy extension/ into ~/.local/share/gnome-shell/extensions/<uuid>/
gnome-extensions enable quiet-clock@quietclock.org
```

On Wayland, a **newly installed extension directory** may need one logout/login
before the Shell notices it. If the top bar shows `--:--`, the extension is loaded
but the core is not reachable: check
`systemctl --user status quiet-clock.service` (or `make run-daemon`).

The full one-command `make install` (extension + daemon + settings notes) arrives
in Phase 6. `make uninstall-extension` and `make uninstall-daemon` remove the two
pieces separately; neither touches the data directory.

## Using the timer

The top bar shows only the digits. There is no icon, label or progress bar.

- **Left click** starts focus from Idle, starts a break when focus has finished,
  and starts focus again from overtime. While focus or a break is counting down,
  a left click does nothing. It never opens a menu.
- **Right click** opens the menu. **Settings** is always there (Phase 5 opens a
  placeholder window; Phase 6 brings the two duration spin rows). **End break**
  appears only while a break is counting down and starts focus.
- Focus completion is silent: the digits simply stop at `00:00`, with no
  notification, sound, blink or colour change.
- When the break ends, a single notification says to return to work and the digits
  turn green and blink: 0.5 Hz, then 1 Hz from `+15:00`, then 2 Hz from `+30:00`.
  The blink is local UI and keeps going if you dismiss the notification. Starting
  focus restores the neutral colour and stops the blink.
- The display is monospace/tabular, so changing digits never shifts the panel.

`make install-extension` changes files in an already-enabled extension directory;
on Wayland, disable/re-enable (or log out/in) to load them.

### Guided manual pass

`tools/manual-extension-test.sh` starts a **throwaway core** on the session bus with
1-minute focus/break durations, so your real `state.json` and config are never
touched. It refuses to run while another daemon owns `org.quietclock.Core`; stop
`quiet-clock.service` first. The script then walks one full cycle and checks each
state over D-Bus, asking you to confirm the human bits (menu contents, colour,
blink, notification):

```sh
systemctl --user stop quiet-clock.service
./tools/manual-extension-test.sh
```

At the end it stops the throwaway core; restart your real one with
`systemctl --user start quiet-clock.service`.

## Drive the core from the command line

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

# Watch signals (StateChanged once a minute in focus, once a second in overtime;
# BreakEnded when the break hits zero)
gdbus monitor --session --dest org.quietclock.Core

# Inspect the exported API (must match dbus/org.quietclock.Core.xml)
busctl --user introspect org.quietclock.Core /org/quietclock/Core
```

The full cycle takes real time (focus 25 min, break 5 min by default). For a fast
look at the overtime behaviour, `make demo` seeds a break that ends two seconds
after the daemon starts.

## Run the daemon under systemd

```sh
make install-daemon       # binary to ~/.local/bin, unit to ~/.config/systemd/user
systemctl --user enable --now quiet-clock.service
systemctl --user status quiet-clock.service
journalctl --user -u quiet-clock.service -f
```

`make uninstall-daemon` removes the binary and the unit but leaves the data
directory. The service is deliberately desktop-independent (no GNOME libraries,
no autostart entry): it starts with the user manager, survives a Shell restart and
restarts after a crash (`Restart=on-failure`, a clean SIGTERM stop is not
restarted). It needs `DBUS_SESSION_BUS_ADDRESS`, which the user manager always
exports in a GNOME session; if the bus is missing or the name is already owned,
the daemon exits non-zero and systemd retries.

## Troubleshooting

- `cargo: command not found` → install the Rust toolchain (`cargo`, `rustc`).
- `make check` fails on `import gi` → install `python3-gobject`.
- `make check` fails on `gjs` → install the `gjs` package (normally part of GNOME).
- The panel shows `--:--` → the extension is loaded but `org.quietclock.Core` is
  not on the session bus. Start the daemon (`systemctl --user start
  quiet-clock.service` or `make run-daemon`) and it reconnects automatically.
- Right-click → Settings does nothing right after adding `prefs.js` in a running
  Wayland session → GNOME caches "has prefs" when it starts. Log out and back in
  once; the placeholder window then opens (Phase 6 replaces it).
- `cannot serve org.quietclock.Core ... Name already taken` — another daemon is
  running (`systemctl --user status quiet-clock.service` or a stray `make run-daemon`).
- The D-Bus tests fail with `dbus-daemon is installed` — install the `dbus-daemon`
  (usually `dbus-daemon`/`dbus-tools` package); no test touches the real session bus.
- Shell-side log for the extension:
  `journalctl --user -f -o cat /usr/bin/gnome-shell | grep quiet-clock`.
