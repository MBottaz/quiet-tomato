#!/usr/bin/env bash
# Quiet Clock — demo.
#
# Runs the real daemon on a *private* session bus and drives it with plain
# `gdbus` calls. Nothing here touches your real session bus or your real daemon.
# The timer is in-memory only, so a phase cannot be fast-forwarded: the demo
# shows the fresh Idle state, a focus countdown and the live signal stream.
#
#   make demo        # or: ./tools/demo.sh
#
# Requires: core built (make demo does that), dbus-daemon, gdbus.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DAEMON="$ROOT/core/target/debug/quiet-clock-daemon"
IFACE="org.quietclock.Core"
PATH_OBJ="/org/quietclock/Core"

for tool in dbus-daemon gdbus; do
    command -v "$tool" >/dev/null || { echo "missing tool: $tool" >&2; exit 1; }
done
[ -x "$DAEMON" ] || { echo "missing $DAEMON — run 'make build' first" >&2; exit 1; }

TMP="$(mktemp -d)"
BUS_PID=""
MONITOR_PID=""
DAEMON_PID=""

cleanup() {
    for pid in "$MONITOR_PID" "$DAEMON_PID" "$BUS_PID"; do
        [ -n "$pid" ] && kill "$pid" 2>/dev/null
    done
    wait 2>/dev/null || true
    rm -rf "$TMP"
}
trap cleanup EXIT

# --- private bus -----------------------------------------------------------
dbus-daemon --session --nofork --print-address=1 >"$TMP/bus.address" 2>"$TMP/bus.log" &
BUS_PID=$!
for _ in $(seq 50); do [ -s "$TMP/bus.address" ] && break; sleep 0.1; done
export DBUS_SESSION_BUS_ADDRESS="$(head -n1 "$TMP/bus.address")"

call() {
    local method="$1"
    shift
    gdbus call --session --dest "$IFACE" --object-path "$PATH_OBJ" --method "$IFACE.$method" "$@" 2>&1
}

# --- start the daemon on the private bus -----------------------------------
"$DAEMON" >"$TMP/daemon.out" 2>"$TMP/daemon.err" &
DAEMON_PID=$!
for _ in $(seq 100); do call GetState >/dev/null 2>&1 && break; sleep 0.05; done

echo "== daemon owns $IFACE on a private bus (pid $DAEMON_PID) =="
echo
echo "1) A fresh daemon starts Idle, showing the default focus duration:"
call GetState
call GetConfig
echo
echo "2) StartFocus begins the countdown (30 minutes by default):"
call StartFocus
call GetState
echo
echo "3) Monitoring signals for ~2.5 s. Focus changes only once a minute, so a"
echo "   quiet display is expected; break/overtime would update every second:"
gdbus monitor --session --dest "$IFACE" >"$TMP/monitor.log" 2>&1 &
MONITOR_PID=$!
sleep 2.5
kill "$MONITOR_PID" 2>/dev/null || true
wait "$MONITOR_PID" 2>/dev/null || true
MONITOR_PID=""
sed 's/^/   /' "$TMP/monitor.log"
echo
echo "4) Reset returns to Idle without touching the durations:"
call Reset
call GetState
echo
echo "5) Configuration round-trip (minutes only, 0 is rejected). It lasts for"
echo "   this daemon session only; a restart goes back to 30/5:"
call SetConfig 40 10
call GetConfig
call GetState
echo "   SetConfig 0 10 (must be rejected):"
call SetConfig 0 10 || true
echo
echo "== done; private bus and daemon torn down =="
