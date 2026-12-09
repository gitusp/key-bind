#!/bin/bash
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/key-remap-e2e.XXXXXX")
remap_pid=""

cleanup() {
	if [[ -n $remap_pid ]]; then
		kill "$remap_pid" 2>/dev/null || true
	fi
	rm -rf "$work"
}
trap cleanup EXIT

fail() {
	echo "e2e: FAIL: $*" >&2
	exit 1
}

cat >"$work/observe.swift" <<'EOF'
import ApplicationServices
import Foundation

guard AXIsProcessTrusted() else {
    FileHandle.standardError.write(Data("not trusted for Accessibility\n".utf8))
    exit(3)
}
let tag: Int64 = 0x6b72_6532
let keys: [String: CGKeyCode] = [
    "a": 0, "h": 4, "x": 7, "b": 11, "q": 12, "w": 13, "tab": 48, "delete": 51, "escape": 53,
]
let modifiers: [(String, CGEventFlags)] = [
    ("cmd", .maskCommand), ("ctrl", .maskControl), ("opt", .maskAlternate), ("shift", .maskShift),
]

let expected = 2 * (CommandLine.arguments.count - 1)
var seen = 0

let callback: CGEventTapCallBack = { _, type, event, _ in
    guard event.getIntegerValueField(.eventSourceUserData) == tag else {
        return Unmanaged.passUnretained(event)
    }
    let code = event.getIntegerValueField(.keyboardEventKeycode)
    let name = keys.first { Int64($0.value) == code }?.key ?? String(code)
    let held = modifiers.filter { event.flags.contains($0.1) }.map(\.0)
    print(type == .keyDown ? "down" : "up", ([name] + held).joined(separator: "+"))
    seen += 1
    if seen == expected {
        fflush(stdout)
        exit(0)
    }
    return nil
}

let mask = (1 << CGEventType.keyDown.rawValue) | (1 << CGEventType.keyUp.rawValue)
guard let tap = CGEvent.tapCreate(
    tap: .cgSessionEventTap, place: .headInsertEventTap, options: .defaultTap,
    eventsOfInterest: CGEventMask(mask), callback: callback, userInfo: nil)
else { exit(4) }
CFRunLoopAddSource(CFRunLoopGetMain(), CFMachPortCreateRunLoopSource(nil, tap, 0), .commonModes)
CGEvent.tapEnable(tap: tap, enable: true)

let source = CGEventSource(stateID: .hidSystemState)
DispatchQueue.main.async {
    for combo in CommandLine.arguments.dropFirst() {
        var names = combo.split(separator: "+").map(String.init)
        let key = keys[names.removeLast()]!
        let flags = CGEventFlags(modifiers.filter { names.contains($0.0) }.map(\.1))
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: source, virtualKey: key, keyDown: down)!
            event.flags = flags
            event.setIntegerValueField(.eventSourceUserData, value: tag)
            event.post(tap: .cghidEventTap)
        }
    }
}
DispatchQueue.main.asyncAfter(deadline: .now() + (expected == 0 ? 0 : 3)) {
    fflush(stdout)
    exit(expected == 0 ? 0 : 5)
}
CFRunLoopRun()
EOF

echo "e2e: compiling the key observer"
/usr/bin/swiftc -O -o "$work/observe" "$work/observe.swift"
"$work/observe" >/dev/null ||
	fail "grant Accessibility to this terminal app in System Settings > Privacy & Security > Accessibility, then run the script again"

expect() {
	local description=$1 input=$2 expected=$3 actual
	actual=$("$work/observe" "$input" | paste -sd' ' -)
	[[ $actual == "$expected" ]] || fail "$description: expected '$expected', got '$actual'"
	echo "e2e: ok: $description"
}

expect "without key-remap, ctrl+h arrives unchanged" ctrl+h "down h+ctrl up h+ctrl"

frontmost=$(osascript -e 'id of application (path to frontmost application as text)')
mkdir -p "$work/config/key-remap"
cat >"$work/config/key-remap/config.toml" <<EOF
[[rules]]
from = "ctrl+h"
to = "delete"

[[rules]]
from = "escape"
to = "tab"

[[rules]]
from = "tab"
to = "escape"

[[rules]]
from = "q"
to = "w"
only = ["$frontmost"]

[[rules]]
from = "a"
to = "b"
except = ["$frontmost"]
EOF

echo "e2e: building key-remap"
cargo build --quiet --manifest-path "$repo/Cargo.toml"
XDG_CONFIG_HOME="$work/config" "$repo/target/debug/key-remap" 2>"$work/key-remap.log" &
remap_pid=$!
for _ in {1..50}; do
	grep -q '^loaded 5 rules' "$work/key-remap.log" && break
	sleep 0.1
done
grep -q '^loaded 5 rules' "$work/key-remap.log" || fail "key-remap did not load the config: $(cat "$work/key-remap.log")"
sleep 0.5

expect "ctrl+h becomes delete" ctrl+h "down delete up delete"
expect "escape becomes tab" escape "down tab up tab"
expect "tab becomes escape" tab "down escape up escape"
expect "held shift passes through" shift+escape "down tab+shift up tab+shift"
expect "an only rule for the frontmost app fires" q "down w up w"
expect "an except rule for the frontmost app does not fire" a "down a up a"
expect "an unmatched key passes through" x "down x up x"

kill -0 "$remap_pid" 2>/dev/null || fail "key-remap exited: $(cat "$work/key-remap.log")"
echo "e2e: all checks passed"
