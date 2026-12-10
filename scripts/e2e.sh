#!/bin/bash
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
place="$repo/target/debug/place"
work=$(mktemp -d "${TMPDIR:-/tmp}/place-e2e.XXXXXX")
window_pid=""

cleanup() {
	if [[ -n $window_pid ]]; then
		kill "$window_pid" 2>/dev/null || true
	fi
	rm -rf "$work"
}
trap cleanup EXIT

fail() {
	echo "e2e: FAIL: $*" >&2
	exit 1
}

# place runs from this script, as it would from Karabiner-Elements, so the
# window app learns from requests on stdin when to check its frame.
cat >"$work/window.swift" <<'EOF'
import AppKit

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let pid = ProcessInfo.processInfo.processIdentifier
let previous = NSWorkspace.shared.frontmostApplication
let visible = NSScreen.screens[0].visibleFrame
let window = NSWindow(
    contentRect: NSRect(x: visible.midX - 200, y: visible.midY - 150, width: 400, height: 300),
    styleMask: [.titled, .resizable], backing: .buffered, defer: false)
let leftHalf = NSRect(
    x: visible.minX, y: visible.minY,
    width: (visible.minX + visible.width / 2).rounded(.down) - visible.minX, height: visible.height)
let clock = ContinuousClock()
var focused = clock.now

func reply(_ line: String) {
    print(line)
    fflush(stdout)
}

func finish(_ status: Int32, _ message: String? = nil) -> Never {
    if let message { reply(message) }
    previous?.activate()
    let held = clock.now - focused
    reply("focus: \(held.components.seconds * 1000 + held.components.attoseconds / 1_000_000_000_000_000) ms")
    exit(status)
}

func near(_ a: NSRect, _ b: NSRect) -> Bool {
    [a.minX - b.minX, a.minY - b.minY, a.width - b.width, a.height - b.height].allSatisfy { abs($0) <= 1 }
}

func isFrontmost() -> Bool {
    NSWorkspace.shared.frontmostApplication?.processIdentifier == pid
}

func wait(until done: () -> Bool) async -> Bool {
    for _ in 0..<100 where !done() {
        try? await Task.sleep(for: .milliseconds(20))
    }
    return done()
}

@MainActor
func expect(_ expected: NSRect, _ description: String) async {
    guard await wait(until: { near(window.frame, expected) })
    else { finish(1, "fail: \(description): expected \(expected), got \(window.frame)") }
    reply("ok: \(description)")
}

Task { @MainActor in
    focused = clock.now
    window.makeKeyAndOrderFront(nil)
    app.activate(ignoringOtherApps: true)
    guard await wait(until: isFrontmost)
    else { finish(1, "fail: the window app did not become frontmost") }
    reply("ok: the window app is frontmost")
    do {
        for try await request in FileHandle.standardInput.bytes.lines {
            switch request {
            case "left":
                await expect(leftHalf, "place left puts the window on the left half")
            case "fill":
                await expect(visible, "place fill makes the window fill the screen")
            case "hide":
                window.orderOut(nil)
                guard await wait(until: { !window.isVisible }), isFrontmost()
                else { finish(1, "fail: the window app lost focus when it hid its window") }
                reply("ok: the window app is frontmost with no window")
            default:
                finish(1, "fail: unknown request \(request)")
            }
        }
    } catch {
        finish(1, "fail: cannot read a request: \(error)")
    }
    finish(0)
}
app.run()
EOF

echo "e2e: compiling the window app"
/usr/bin/swiftc -O -o "$work/window" "$work/window.swift"
echo "e2e: building place"
cargo build --quiet --manifest-path "$repo/Cargo.toml"

run() {
	status=0
	"$place" "$@" >"$work/out" 2>"$work/err" || status=$?
}

for args in "" "lft" "left right"; do
	# Word splitting turns each entry into its argument list.
	# shellcheck disable=SC2086
	run $args
	[[ $status == 2 ]] || fail "place $args exited with $status, not 2"
	[[ ! -s $work/out ]] || fail "place $args printed to stdout: $(cat "$work/out")"
	grep -q '^usage: place <left|right|top|bottom|fill>$' "$work/err" ||
		fail "place $args did not print the usage: $(cat "$work/err")"
done
echo "e2e: ok: a missing, unknown, or extra argument prints the usage and exits with 2"

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$repo/Cargo.toml")
run --version
[[ $status == 0 && $(cat "$work/out") == "place $version" ]] ||
	fail "place --version exited with $status and printed: $(cat "$work/out" "$work/err")"
echo "e2e: ok: place --version prints place $version"

mkfifo "$work/requests" "$work/replies"
"$work/window" <"$work/requests" >"$work/replies" &
window_pid=$!
exec 3>"$work/requests" 4<"$work/replies"

expect_reply() {
	local reply
	read -r -t 5 reply <&4 || fail "the window app did not reply"
	[[ $reply == ok:* ]] || fail "${reply#fail: }"
	echo "e2e: $reply"
}

expect_reply
for where in left fill; do
	run "$where"
	[[ $status == 0 && ! -s $work/err ]] || fail "place $where exited with $status: $(cat "$work/err")"
	echo "$where" >&3
	expect_reply
done

echo hide >&3
expect_reply
run left
[[ $status == 1 && $(cat "$work/err") == "place: the frontmost app has no focused window" ]] ||
	fail "place left with no window exited with $status and printed: $(cat "$work/err")"
echo "e2e: ok: place left exits with 1 when the frontmost app has no window"

exec 3>&-
read -r -t 5 focus <&4 || fail "the window app did not report its focus time"
wait "$window_pid" || fail "the window app exited with $?"
window_pid=""
echo "e2e: the window app held focus for ${focus#focus: }"

echo "e2e: all checks passed"
