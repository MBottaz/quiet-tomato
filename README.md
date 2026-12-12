# Quiet Clock

A quiet focus timer for the GNOME top bar: a few digits that never invite checking,
one left click to start focus, one to rest, and a single notification when the break
ends. Full specification: [`docs/ISA-quiet-tomato.md`](docs/ISA-quiet-tomato.md).

> **Status: Phase 2 (core state machine).** The timer logic, display formatting and
> blink rates exist and are tested as a pure Rust library with a fake clock. There is
> no daemon loop, D-Bus service or real UI yet. See [`docs/todo/`](docs/todo/) for the
> remaining plan.

## Layout

```
core/        Rust crate: library + daemon binary (state, timekeeping, config)
extension/   GNOME Shell extension (thin GJS client over D-Bus)
dbus/        D-Bus interface XML and its contract documentation
docs/        ISA, phase plan, persistence format
tools/       contract validation scripts (run by `make check`)
```

## Contracts fixed in Phase 1

| Contract | Source of truth |
|---|---|
| D-Bus API (`org.quietclock.Core`) | [`dbus/org.quietclock.Core.xml`](dbus/org.quietclock.Core.xml), explained in [`dbus/README.md`](dbus/README.md) |
| Persisted state + config (`~/.local/share/quiet-clock/state.json`) | [`docs/persistence-format.md`](docs/persistence-format.md), types in `core/src/persist.rs` |
| State vocabulary (`Idle`, `FocusRunning`, `FocusFinished`, `BreakRunning`, `Overtime`) | `core/src/state.rs`, shared verbatim by JSON and D-Bus |

## Prerequisites

- Rust (tested with `rustc` 1.100 / `cargo` 1.100; minimum edition 2021)
- GNOME Shell 51.1
- `xmllint`, `python3` with PyGObject (for `make check`)
- Optional: `rustfmt` and `clippy` packages for `make fmt` / `make lint`

## Build and test

```sh
make            # cargo build + contract checks + tests
make test       # cargo test only
make check      # xmllint + D-Bus contract check + tests (one command, clean checkout)
make run-daemon # run the Phase 2 core stub binary
```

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

Nothing else is installed yet: the daemon and its systemd user unit arrive in
Phases 3–4 and 6, all of it under the same removable footprint.

## Troubleshooting

- `cargo: command not found` → install the Rust toolchain (`cargo`, `rustc`).
- `make check` fails on `import gi` → install `python3-gobject`.
- The panel shows `--:--` — expected: this is the skeleton placeholder; Phase 5
  replaces it with the timer.
