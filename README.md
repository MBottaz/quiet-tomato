# Quiet Clock

A quiet focus timer for the GNOME top bar: a few digits, one click, and one
notification when your break ends. No accounts, no stats, no streak, no sound.

**TL;DR** — clone the repo and run `make install`, then log out and back in on
Wayland. Left click starts focus or a break, right click opens Settings. The timer
survives a daemon or Shell restart, starts Idle after a reboot, and is MIT
licensed.

## Why Quiet Clock

**TL;DR** — it is a Pomodoro-shaped timer that stays out of the way: it never
starts a phase by itself, keeps focus silent, asks for attention exactly once
when a break ends, then lets overtime grow visibly until you choose to return.

Most focus apps want to be a workspace: task lists, statistics, streaks, sounds,
accounts and a window you keep checking. Quiet Clock is the opposite.

- **You control every transition.** It starts Idle and does nothing until you
  click. There are no forced cycles and no automatic break.
- **Focus is silent.** The digits count down; when they reach `00:00` they simply
  wait. No notification, sound or blink interrupts deep work.
- **One break notification.** When the break ends you get a single desktop
  notification. Overtime then keeps counting in the top bar, its background
  blinking faster the longer you stay away, even if you dismiss the notification.
  The white digits stay visible the whole time.
- **Nothing to lose.** The core daemon derives time from stored timestamps, so a
  crash or a Shell restart does not restart your phase. After a real reboot the
  clock returns to Idle.
- **Local and removable.** No network, accounts, telemetry or cloud. State and
  settings live in one directory you can delete.

## What it looks like

**TL;DR** — the top bar shows only the digits. Idle is neutral, focus is red,
break is green and counts down in `MM:SS`, and overtime counts up while its green
background blinks (the digits themselves always stay visible).

| Phase | Top bar | What is happening |
|---|---|---|
| Idle | <img src="docs/images/idle.png" alt="Idle: 00:25 on a neutral background" width="340"> | Shows your focus duration but does not count. |
| Focus | <img src="docs/images/focus.png" alt="Focus: 24:37 on a red background" width="340"> | Red background, counts down in `HH:MM`. Silent when it ends. |
| Focus finished | <img src="docs/images/focus-finished.png" alt="Focus finished: 00:00 on a red background" width="340"> | Stays red at `00:00` and waits for your click. |
| Break | <img src="docs/images/break.png" alt="Break: 04:12 on a green background" width="340"> | Green background, counts down in `MM:SS`, refreshing every second. |
| Overtime | <img src="docs/images/overtime.png" alt="Overtime: +00:07 on a green background" width="340"> | Green background blinking, white digits visible, counting up from `+00:00`. |

The full cycle as an animation:

![Quiet Clock phases animation](docs/images/timer.gif)

The images are illustrative mock-ups of the top-bar pill; the real extension is a
thin GNOME Shell client and follows your Shell theme for the neutral state.

## Get started fast

**TL;DR** — install Rust and the GNOME 51 build tools, run `make install`, and
log out/back in once on Wayland. The top bar should show `00:25`.

Requirements: GNOME Shell 51 and a Rust toolchain (`cargo`, `rustc`). The install
also uses `systemctl`, `gnome-extensions` and the usual desktop D-Bus tools. Test
and development tools are listed in the [developer guide](docs/development.md).

From a checkout of this repository:

```sh
make install
```

`make install` builds the daemon, installs both halves and enables them. It also
restarts the daemon if it was already running, so updated daemon code takes effect
immediately. On Wayland, a newly installed extension — or changed extension
JavaScript/CSS — is only picked up after one logout/login; after that the top bar
shows the timer.

To remove everything, including the state and settings directory:

```sh
make uninstall
```

## Use it

**TL;DR** — left click starts focus, then starts the break, then starts focus
again. Right click opens Settings and, during a break, **End break**. A click
while a countdown is running does nothing.

- **Idle:** shows the configured focus duration. Nothing counts until you click.
- **Left click:** starts focus from Idle, starts the break when focus has
  finished, and starts focus again from overtime. It never opens a menu.
- **While counting down:** a left click is a no-op, so you cannot accidentally
  skip a phase.
- **Focus end:** the digits stop at `00:00` on the same red background, with no
  notification, sound or blink.
- **Break end:** one notification says the break is over. The digits start
  counting overtime while the green background blinks at 0.5 Hz, then 1 Hz from
  `+15:00` and 2 Hz from `+30:00`. Only the background blinks, so the white
  digits remain readable throughout.
- **Right click:** opens the menu. **Settings** is always available; **End break**
  appears only while a break is counting down and starts focus immediately.

## Settings and other options

**TL;DR** — right click → **Settings** to change the focus and break durations in
whole minutes; changes apply from the next phase. **Reset timer** returns to Idle
without changing the durations. The same window can start, stop and restart the
timer daemon.

- **Focus duration:** default 25 minutes.
- **Break duration:** default 5 minutes.
- **Reset timer:** discards the current phase, keeps your durations, and returns
  to Idle.
- **Timer daemon:** shows whether `quiet-clock.service` is running and offers
  **Start**, **Stop** and **Restart** buttons. Stopping keeps the phase on disk;
  starting or restarting resumes from the stored timestamps. These are lifecycle
  controls, not timer settings.
- **End break:** the menu shortcut from a running break or overtime back to focus.

The same operations are available from a terminal if you prefer:

```sh
systemctl --user start quiet-clock.service
systemctl --user stop quiet-clock.service
systemctl --user restart quiet-clock.service
```

Check the service or follow its log:

```sh
systemctl --user status quiet-clock.service
journalctl --user -u quiet-clock.service -f
```

Advanced users can drive the daemon directly over D-Bus without the extension;
the commands are in the [developer guide](docs/development.md).

## If something looks wrong

**TL;DR** — `--:--` in the top bar means the extension is running but the daemon
is not reachable; start `quiet-clock.service`. A freshly installed extension on
Wayland may need one logout/login before it appears.

```sh
systemctl --user start quiet-clock.service
```

If the digits are frozen, check the service status first, then the Shell log:

```sh
journalctl --user -u quiet-clock.service -f
journalctl --user -f -o cat /usr/bin/gnome-shell | grep quiet-clock
```

More detailed diagnosis, logs, state-file inspection and the throwaway manual test
are in the [developer guide](docs/development.md).

## Development, specification and licence

**TL;DR** — the user-facing file is this README; the developer guide explains
build, test, debugging and new-feature workflow. The full behaviour spec is the
ISA, the D-Bus contract is under `dbus/`, and the project is MIT licensed.

- [Developer guide](docs/development.md) — build, test, install, tools, debugging.
- [Ideal State Artifact](docs/ISA-quiet-tomato.md) — criteria and decisions.
- [D-Bus contract](dbus/README.md) — methods, signals and invariants.
- [Persistence format](docs/persistence-format.md) — `state.json` layout and load rules.

Quiet Clock is released under the [MIT License](LICENSE).
