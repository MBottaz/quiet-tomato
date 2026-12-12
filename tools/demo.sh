#!/usr/bin/env bash
# Quiet Clock — Phase 4 demo.
#
# Runs the real daemon on a *private* session bus with a throwaway data directory,
# seeds a break that ends in two seconds, and drives it with plain `gdbus` calls.
# Nothing here touches your real session bus or your real state file.
#
#   make demo        # or: ./tools/demo.sh
#
# Requires: core built (make demo does that), dbus-daemon, gdbus, python3.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DAEMON="$ROOT/core/target/debug/quiet-clock-daemon"
IFACE="org.quietclock.Core"
PATH_OBJ="/org/quietclock/Core"

for tool in dbus-daemon gdbus python3; do
    command -v "$tool" >/dev/null || { echo "missing tool: $tool" >&2; exit 1; }
done
[ -x "$DAEMON" ] || { echo "missing $DAEMON — run 'make build' first" >&2; exit 1; }

TMP="$(mktemp -d)"
BUS_PID=""
BROWSER_PID=""
DAEMON_PID=""

cleanup() {
    for pid in "$BROWSER_PID" "$DAEMON_PID" "$BUS_PID"; do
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
export QUIET_CLOCK_DATA_DIR="$TMP/data"

call() {
    local method="$1"
    shift
    gdbus call --session --dest "$IFACE" --object-path "$PATH_OBJ" --method "$IFACE.$method" "$@" 2>&1
}

# --- seed a break that ends two seconds from now ---------------------------
mkdir -p "$TMP/data"
python3 - "$TMP/data/state.json" <<'PY'
import json, sys, time
boot_id = open("/proc/sys/kernel/random/boot_id").read().strip()
now_ms = time.clock_gettime_ns(time.CLOCK_BOOTTIME) // 1_000_000
break_ms = 5 * 60 * 1000
state = {
    "version": 1,
    "boot_id": boot_id,
    "state": "BreakRunning",
    "phase_started_boottime_ms": now_ms - (break_ms - 2_000),
    "duration_ms": break_ms,
    "break_id": 1,
    "overtime_notified": False,
    "config": {"focus_minutes": 25, "break_minutes": 5},
}
json.dump(state, open(sys.argv[1], "w"), indent=2)
open(sys.argv[1], "a").write("\n")
PY

# --- start the daemon on the private bus -----------------------------------
"$DAEMON" >"$TMP/daemon.out" 2>"$TMP/daemon.err" &
DAEMON_PID=$!
for _ in $(seq 100); do call GetState >/dev/null 2>&1 && break; sleep 0.05; done

echo "== daemon owns $IFACE on a private bus (pid $DAEMON_PID) =="
echo
echo "1) Break is counting down in MM:SS:"
call GetState
echo
echo "2) Monitoring signals while the break ends (focus on Overtime):"
gdbus monitor --session --dest "$IFACE" >"$TMP/monitor.log" 2>&1 &
BROWSER_PID=$!
sleep 3.2
kill "$BROWSER_PID" 2>/dev/null || true
wait "$BROWSER_PID" 2>/dev/null || true
BROWSER_PID=""
sed 's/^/   /' "$TMP/monitor.log"
echo
echo "   Note: BreakEnded fires once; StateChanged now arrives once per second."
echo
echo "3) Overtime display and blink rate:"
call GetState
echo
echo "4) StartFocus from Overtime (stops the blink, shows red focus):"
call StartFocus
call GetState
echo
echo "5) Configuration round-trip (minutes only, 0 is rejected):"
call SetConfig 30 10
call GetConfig
echo "   SetConfig 0 10 (must be rejected):"
call SetConfig 0 10 || true
echo
echo "6) State file written by the daemon:"
sed -n '1,40p' "$TMP/data/state.json"
echo
echo "== done; private bus and daemon torn down, your real state untouched =="
