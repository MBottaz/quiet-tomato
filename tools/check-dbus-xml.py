#!/usr/bin/env python3
"""Validate dbus/org.quietclock.Core.xml and check it matches the Phase 1 contract.

Fails (non-zero exit) on malformed XML or on any drift in the shared API:
methods, directions and signatures, signals, and the state vocabulary documented
in the file. Run with `make check`.
"""

from pathlib import Path
import sys

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio  # noqa: E402

XML_PATH = Path(__file__).resolve().parent.parent / "dbus" / "org.quietclock.Core.xml"
INTERFACE = "org.quietclock.Core"
STATES = {"Idle", "FocusRunning", "FocusFinished", "BreakRunning", "Overtime"}

EXPECTED_METHODS = {
    "GetState": ([], [("state", "s"), ("display", "s"), ("blink_hz", "d")]),
    "StartFocus": ([], []),
    "StartBreak": ([], []),
    "EndBreak": ([], []),
    "Reset": ([], []),
    "GetConfig": ([], [("focus_minutes", "u"), ("break_minutes", "u")]),
    "SetConfig": ([("focus_minutes", "u"), ("break_minutes", "u")], []),
}

EXPECTED_SIGNALS = {
    "StateChanged": [("state", "s"), ("display", "s"), ("blink_hz", "d")],
    "BreakEnded": [("break_id", "t")],
}


def signature(args):
    return [(arg.name, arg.signature) for arg in args]


def fail(message):
    print(f"FAIL: {message}", file=sys.stderr)
    return 1


def main():
    raw = XML_PATH.read_text(encoding="utf-8")

    # 1. Well-formed XML / valid introspection data.
    try:
        node = Gio.DBusNodeInfo.new_for_xml(raw)
    except Exception as error:  # GLib.Error
        return fail(f"{XML_PATH} is not valid D-Bus introspection XML: {error}")
    print(f"ok: {XML_PATH.relative_to(XML_PATH.parent.parent)} parses as D-Bus XML")

    # 2. Single interface, exactly the contract members.
    interfaces = [iface.name for iface in node.interfaces]
    if interfaces != [INTERFACE]:
        return fail(f"expected exactly one interface {INTERFACE}, found {interfaces}")
    iface = node.lookup_interface(INTERFACE)

    methods = {method.name: method for method in iface.methods}
    if set(methods) != set(EXPECTED_METHODS):
        return fail(f"method set drifted: {sorted(methods)} vs {sorted(EXPECTED_METHODS)}")
    for name, (expected_in, expected_out) in EXPECTED_METHODS.items():
        method = methods[name]
        if signature(method.in_args) != expected_in:
            return fail(f"{name} in-args {signature(method.in_args)} != {expected_in}")
        if signature(method.out_args) != expected_out:
            return fail(f"{name} out-args {signature(method.out_args)} != {expected_out}")
    print(f"ok: {len(methods)} methods match the contract")

    signals = {signal.name: signal for signal in iface.signals}
    if set(signals) != set(EXPECTED_SIGNALS):
        return fail(f"signal set drifted: {sorted(signals)} vs {sorted(EXPECTED_SIGNALS)}")
    for name, expected in EXPECTED_SIGNALS.items():
        if signature(signals[name].args) != expected:
            return fail(f"{name} args {signature(signals[name].args)} != {expected}")
    print(f"ok: {len(signals)} signals match the contract")

    # 3. The five state names must appear verbatim in the documentation string.
    missing = sorted(name for name in STATES if name not in raw)
    if missing:
        return fail(f"state vocabulary missing from XML docs: {missing}")
    print("ok: state vocabulary Idle/FocusRunning/FocusFinished/BreakRunning/Overtime present")

    return 0


if __name__ == "__main__":
    sys.exit(main())
