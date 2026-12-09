#!/bin/bash
# End-to-end check: key-remap rewrites synthetic key events typed into TextEdit.
#
# The terminal that runs this script needs Accessibility permission. The
# script opens a TextEdit document and takes focus for a few seconds.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/key-remap-e2e.XXXXXX")
remap_pid=""
document=""
textedit_was_running=$(pgrep -xq TextEdit && echo yes || echo no)
previous_app=$(osascript -e 'id of application (path to frontmost application as text)' 2>/dev/null || true)

cleanup() {
	if [[ -n $remap_pid ]]; then
		kill "$remap_pid" 2>/dev/null || true
	fi
	if [[ -n $document ]]; then
		osascript -e "tell application \"TextEdit\" to close document \"$document\" saving no" >/dev/null 2>&1 || true
	fi
	if [[ $textedit_was_running == no ]]; then
		osascript -e 'tell application "TextEdit" to quit' >/dev/null 2>&1 || true
	fi
	if [[ -n $previous_app ]]; then
		open -b "$previous_app" 2>/dev/null || true
	fi
	rm -rf "$work"
}
trap cleanup EXIT

fail() {
	echo "e2e: FAIL: $*" >&2
	exit 1
}

wait_for() {
	local tries=50
	until "$@"; do
		((--tries > 0)) || return 1
		sleep 0.1
	done
}

mkdir -p "$work/config/key-remap"
cat >"$work/config/key-remap/config.toml" <<'EOF'
[[rules]]
from = "ctrl+h"
to = "backspace"

[[rules]]
from = "escape"
to = "tab"

[[rules]]
from = "tab"
to = "escape"

[[rules]]
from = "q"
to = "w"
only = ["com.apple.TextEdit"]

[[rules]]
from = "a"
to = "b"
except = ["com.apple.TextEdit"]
EOF

# Posts each argument, such as "ctrl+h", as a key down and key up at the HID tap.
# With no arguments it only checks the Accessibility permission.
cat >"$work/post.swift" <<'EOF'
import ApplicationServices
import Foundation

guard AXIsProcessTrusted() else {
    FileHandle.standardError.write(Data("not trusted for Accessibility\n".utf8))
    exit(3)
}
let keys: [String: CGKeyCode] = ["a": 0, "h": 4, "x": 7, "q": 12, "y": 16, "tab": 48, "escape": 53]
let modifiers: [String: CGEventFlags] = ["ctrl": .maskControl, "shift": .maskShift]
let source = CGEventSource(stateID: .hidSystemState)
for combo in CommandLine.arguments.dropFirst() {
    var names = combo.split(separator: "+").map(String.init)
    let key = names.removeLast()
    var flags: CGEventFlags = []
    for name in names { flags.insert(modifiers[name]!) }
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: source, virtualKey: keys[key]!, keyDown: down)!
        event.flags = flags
        event.post(tap: .cghidEventTap)
        usleep(30_000)
    }
}
EOF

echo "e2e: compiling the key poster"
/usr/bin/swiftc -O -o "$work/post" "$work/post.swift"
"$work/post" || fail "grant Accessibility to this terminal app in System Settings > Privacy & Security > Accessibility, then run the script again"

echo "e2e: building key-remap"
cargo build --quiet --manifest-path "$repo/Cargo.toml"
XDG_CONFIG_HOME="$work/config" "$repo/target/debug/key-remap" 2>"$work/key-remap.log" &
remap_pid=$!
wait_for grep -q '^loaded 5 rules' "$work/key-remap.log" || fail "key-remap did not load the config: $(cat "$work/key-remap.log")"
sleep 1
kill -0 "$remap_pid" 2>/dev/null || fail "key-remap exited: $(cat "$work/key-remap.log")"

echo "e2e: opening a TextEdit document"
document=$(osascript -e 'tell application "TextEdit" to get name of (make new document)')
osascript -e 'tell application "TextEdit" to activate'
frontmost_is_textedit() {
	[[ $(osascript -e 'id of application (path to frontmost application as text)') == com.apple.TextEdit ]]
}
wait_for frontmost_is_textedit || fail "TextEdit did not become the frontmost app"
sleep 0.5

# Types the given combos, then checks the document text.
expect_after() {
	local expected=$1 description=$2
	shift 2
	"$work/post" "$@"
	sleep 0.3
	local text
	text=$(osascript -e "tell application \"TextEdit\" to get text of document \"$document\"")
	[[ $text == "$expected" ]] || fail "$description: expected $(printf %q "$expected"), got $(printf %q "$text")"
	echo "e2e: ok: $description"
}

expect_after "x" "ctrl+h becomes backspace" x y ctrl+h
expect_after $'x\t' "escape becomes tab" escape
expect_after $'x\t' "tab becomes escape and types nothing" tab
expect_after $'x\tw' "an only rule for TextEdit fires" q
expect_after $'x\twa' "an except rule for TextEdit does not fire" a

echo "e2e: all checks passed"
