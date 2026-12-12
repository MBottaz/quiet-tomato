# Quiet Clock

A quiet focus timer for the GNOME top bar: a few digits that never invite checking,
one left click to start focus, one to rest, and a single notification when the break
ends. Full specification: [`docs/ISA-quiet-tomato.md`](docs/ISA-quiet-tomato.md).

> **Status: Phase 4 (D-Bus service).** The timer logic is a pure Rust library,
> `state.json` is written atomically and survives crashes and reboots, and
> `quiet-clock-daemon` serves `org.quietclock.Core` on the session bus with
> change-only `StateChanged` signals and one `BreakEnded` per break. The GNOME Shell
> extension is still the Phase 1 skeleton (it shows `--:--`); the real UI arrives in
> Phase 5. See [`docs/todo/`](docs/todo/) for the remaining plan.

## Layout

```
core/        Rust crate: library + daemon binary (state, timekeeping, config, D-Bus)
  systemd/   user unit for the daemon
  tests/     process-level lifecycle tests + D-Bus integration tests
extension/   GNOME Shell extension (thin GJS client over D-Bus)
dbus/        D-Bus interface XML and its contract documentation
docs/        ISA, phase plan, persistence format
tools/       contract validation scripts (run by `make check`)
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
- `xmllint`, `python3` with PyGObject (for `make check`)
- `dbus-daemon` and `gdbus` (integration tests and `make demo`; part of a normal
  Fedora/Debian desktop install)
- Optional: `rustfmt` and `clippy` packages for `make fmt` / `make lint`

## Build and test

```sh
make            # cargo build + contract checks + tests
make test       # cargo test (unit + daemon lifecycle, no GNOME needed)
make check      # xmllint + D-Bus contract check + tests (one command, clean checkout)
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

## Try the service (Phase 4)

No panel UI yet, but the timer is fully usable from the command line. Two ways:

```sh
make demo     # private bus + throwaway state, ends in ~4 s; no side effects
```

or against your real session bus (stop the systemd unit first if it is running):

```sh
make run-daemon    # foreground; Ctrl+C stops it
```

Then in another terminal:

```sh
# What the extension will call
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

## Install the extension skeleton (development)

```sh
make install-extension    # copies extension/ into ~/.local/share/gnome-shell/extensions/<uuid>/
gnome-extensions enable quiet-clock@quietclock.org
```

On Wayland the extension may need one logout/login before the Shell sees a newly
installed directory. Watch the log with:

```sh
journalctl --user -f -o cat /usr/bin/gnome-shell | grep quiet-clock
```

Remove it again with `make uninstall-extension`.

The daemon and its systemd user unit are installed separately with
`make install-daemon`; the full one-command install (extension + daemon) arrives in
Phase 6.

## Troubleshooting

- `cargo: command not found` → install the Rust toolchain (`cargo`, `rustc`).
- `make check` fails on `import gi` → install `python3-gobject`.
- The panel shows `--:--` — expected: this is the skeleton placeholder; Phase 5
  replaces it with the timer. `gdbus` already works today (see above).
- `cannot serve org.quietclock.Core ... Name already taken` — another daemon is
  running (`systemctl --user status quiet-clock.service` or a stray `make run-daemon`).
- The D-Bus tests fail with `dbus-daemon is installed` — install the `dbus-daemon`
  (usually `dbus-daemon`/`dbus-tools` package); no test touches the real session bus.
