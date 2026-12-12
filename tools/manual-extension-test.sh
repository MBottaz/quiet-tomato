#!/usr/bin/env bash
# Quiet Clock — guided manual pass for the top-bar extension (Phase 5).
#
#   ./tools/manual-extension-test.sh
#
# Starts a throwaway core on the session bus with 1-minute focus/break
# durations, then walks you through one full cycle in the top bar:
#   Idle → focus → FocusFinished → break → Overtime → focus.
# It checks every observable state over D-Bus and asks you to confirm what
# only a human can see (menu contents, colour, blink, notification).
#
# The throwaway data directory means your real state.json and config are never
# touched. The script refuses to run if another daemon already owns
# org.quietclock.Core: stop quiet-clock.service (or the other daemon) first.
#
# Requires the extension to be installed and enabled:
#   make install-extension && gnome-extensions enable quiet-clock@quietclock.org

set -euo pipefail

ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
UUID=quiet-clock@quietclock.org
BUS_NAME=org.quietclock.Core
OBJECT_PATH=/org/quietclock/Core
INTERFACE=org.quietclock.Core
BINARY="$ROOT/core/target/debug/quiet-clock-daemon"
DATA_DIR=
DAEMON_PID=

say()  { printf '\n\033[1m%s\033[0m\n' "$*"; }
note() { printf '  %s\n' "$*"; }
ask()  { printf '\n  %s\n  Press Enter when ready… ' "$*"; read -r _; }

cleanup() {
    if [[ -n "$DAEMON_PID" ]] && kill -0 "$DAEMON_PID" 2>/dev/null; then
        kill "$DAEMON_PID" 2>/dev/null || true
        wait "$DAEMON_PID" 2>/dev/null || true
    fi
    if [[ -n "$DATA_DIR" ]]; then
        rm -rf -- "$DATA_DIR"
    fi
}
trap cleanup EXIT INT TERM

core_call() {
    gdbus call --session --dest "$BUS_NAME" --object-path "$OBJECT_PATH" \
        --method "$INTERFACE.$1" "${@:2}"
}

get_state() {
    core_call GetState | sed -E "s/^\('([^']*)'.*/\1/"
}

get_display() {
    core_call GetState | sed -E "s/^\('[^']*', '([^']*)'.*/\1/"
}

core_reachable() {
    gdbus call --session --dest "$BUS_NAME" --object-path "$OBJECT_PATH" \
        --method "$INTERFACE.GetState" >/dev/null 2>&1
}

expect_state() {
    local expected=$1 label=$2 actual
    actual=$(get_state)
    if [[ "$actual" != "$expected" ]]; then
        printf '\nFAIL: %s: expected state %s, core says %s (%s)\n' \
            "$label" "$expected" "$actual" "$(get_display)"
        exit 1
    fi
    note "OK: $label — $actual ($(get_display))"
}

wait_for_state() {
    local expected=$1 timeout=$2 waited=0 actual
    while (( waited < timeout )); do
        actual=$(get_state)
        if [[ "$actual" == "$expected" ]]; then
            note "OK: reached $expected ($(get_display))"
            return 0
        fi
        sleep 1
        waited=$((waited + 1))
        if (( waited % 5 == 0 )); then
            printf '  … waiting for %s (currently %s)\n' "$expected" "$actual"
        fi
    done
    printf '\nFAIL: timed out waiting for %s (core says %s)\n' \
        "$expected" "$(get_state)"
    exit 1
}

if ! command -v gdbus >/dev/null; then
    echo "gdbus is required (part of a normal desktop install)." >&2
    exit 2
fi

if core_reachable; then
    cat >&2 <<MSG

Another core already owns $BUS_NAME.
This script needs an exclusive session bus name so it cannot disturb your
real state. Stop it first, then run this script again:

    systemctl --user stop quiet-clock.service    # if installed as a unit
    # or stop the foreground `make run-daemon` with Ctrl+C

MSG
    exit 2
fi

if ! command -v gnome-extensions >/dev/null; then
    echo "gnome-extensions is required to check the extension status." >&2
    exit 2
fi

if ! gsettings get org.gnome.shell enabled-extensions 2>/dev/null | grep -Fq "$UUID"; then
    cat >&2 <<MSG

$UUID is not enabled. Install and enable it first:

    make install-extension
    gnome-extensions enable $UUID

On Wayland a newly installed extension directory is only noticed after a
log out and back in. Then run this script again.

MSG
    exit 2
fi

if [[ ! -x "$BINARY" ]]; then
    note "building the core…"
    make -C "$ROOT" build >/dev/null
fi

DATA_DIR=$(mktemp -d)
export QUIET_CLOCK_DATA_DIR=$DATA_DIR
"$BINARY" >"$DATA_DIR/daemon.log" 2>&1 &
DAEMON_PID=$!

for _ in $(seq 1 50); do
    core_reachable && break
    sleep 0.1
done
if ! core_reachable; then
    echo "FAIL: the throwaway core did not start; see $DATA_DIR/daemon.log" >&2
    exit 1
fi

core_call SetConfig 1 1 >/dev/null
expect_state Idle "fresh start is Idle and shows the focus duration"

say "Phase 5 manual pass — one full cycle at 1 minute per phase"
note "Test core PID $DAEMON_PID on a throwaway data directory."
note "The top bar should show 00:01."
note "If it shows --:--, the extension is not connected/running yet."

say "1. Left click starts focus"
ask "Left-click the digits in the top bar once."
expect_state FocusRunning "left click from Idle starts focus"
note "The digits have a red background and count down (00:01 → 00:00) with no layout shift."

ask "Left-click the digits again while focus is counting."
expect_state FocusRunning "left click during a countdown is a no-op (ISC-8)"

say "2. Focus ends silently"
note "Waiting for the 1-minute focus to reach zero…"
wait_for_state FocusFinished 75
note "There must be no notification, sound or blink here, and the red background stays steady (ISC-13)."
ask "Confirm that focus completion was silent and the digits rest at 00:00 on red."

say "3. Left click starts the break"
ask "Left-click the finished digits once."
expect_state BreakRunning "left click from FocusFinished starts the break"
note "The background is now green and the digits count down in MM:SS (e.g. 01:00 → 00:59)."

say "4. Right-click menu"
ask "Right-click the digits. Check: Settings is always there, End break is shown while the break counts down. Close it again."
note "Menu contents cannot be checked over D-Bus; this is the human bit (ISC-9)."

ask "Left-click the digits while the break is counting."
expect_state BreakRunning "left click during a break is a no-op (ISC-8)"

say "5. Break ends: one notification, green blink"
note "Waiting for the 1-minute break to reach zero…"
wait_for_state Overtime 75
note "Expect exactly one notification saying to return to work (ISC-16)."
note "The green background blinks at 0.5 Hz (one toggle per second); the white digits never disappear."
note "Dismiss the notification: the blink must continue (ISC-18)."
ask "Confirm: exactly one notification, green background blinking, white digits always visible."

say "6. End break from the menu"
ask "Right-click the digits and choose End break."
expect_state FocusRunning "End break starts focus and stops overtime (ISC-9/20)"
note "The green background is gone; focus is red and no longer blinking."
note "The new focus is counting down from 00:01."

say "Done — the script will now stop the throwaway core."
note "Your real state/config were untouched."
note "Restart your real daemon with: systemctl --user start quiet-clock.service"
note "or: make run-daemon"

printf '\n\033[1mPhase 5 manual checks completed.\033[0m\n'
