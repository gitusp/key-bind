# place

`place` moves the focused window of the frontmost app on macOS, then exits. For example, `place left` puts the window on the left half of its screen. No process stays running between runs, and there is no config file. To move a window with a key press, see [Bind keys with Karabiner-Elements](#bind-keys-with-karabiner-elements).

## Install

You need macOS and a Rust toolchain.

```sh
cargo install --git https://github.com/gitusp/place
```

The binary goes to `~/.cargo/bin/place`.

## Places

Give `place` one place as its argument:

```sh
place left
```

| Place | Where the window goes |
| --- | --- |
| `left` | The left half of the screen. |
| `right` | The right half of the screen. |
| `top` | The top half of the screen. |
| `bottom` | The bottom half of the screen. |
| `fill` | The whole screen. |

The screen is the one that holds the center of the window. If no screen holds the center, the window goes to the primary display. The window does not cover the menu bar or the Dock. When the width or height is an odd number of points, the right or bottom half gets the extra point, so two halves meet with no gap.

`place` exits with status 0 after it moves the window. When it cannot move the window, it prints one line that starts with `place:` to stderr and exits with status 1. For a missing, unknown, or extra argument, `place` prints the usage to stderr and exits with status 2. `place --help` prints the places, and `place --version` prints the version.

## Grant Accessibility permission

`place` moves windows through the Accessibility API, so it needs Accessibility permission. If the permission is missing, `place` prints where to grant it and exits with status 1.

macOS checks the app that runs `place`, not the `place` binary. Open **System Settings > Privacy & Security > Accessibility** and turn on that app:

- When you run `place` from a terminal, turn on the terminal app.
- When Karabiner-Elements runs `place`, turn on **Karabiner-Console-User-Server**. That process runs every `shell_command`, so every shell command in your Karabiner rules gets Accessibility permission too.

The grant belongs to that app, so it still applies after you rebuild or reinstall `place`.

## Bind keys with Karabiner-Elements

Karabiner-Elements can run a shell command when you press a key. This rule runs `place left` when you press option+left:

```json
{
	"description": "option+left puts the window on the left half",
	"manipulators": [
		{
			"type": "basic",
			"from": {
				"key_code": "left_arrow",
				"modifiers": { "mandatory": ["option"] }
			},
			"to": [{ "shell_command": "\"$HOME/.cargo/bin/place\" left" }]
		}
	]
}
```

To add the rule:

1. In Karabiner-Elements Settings, select **Complex Modifications**.
2. Click **Add your own rule**.
3. Replace the example text with the rule.
4. Click **Save**.

The rule lists `option` in `mandatory` and has no `optional` list. A key press with any other modifier does not match the rule, so option+shift+left still selects a word.

To bind another place, add a manipulator with another `key_code` and another place in its `shell_command`.

## Limitations

- A window with a minimum size cannot shrink to a half. It keeps its minimum size.
- `place` cannot move a full-screen window, a window that cannot be resized, or a window of an app that does not expose its windows to Accessibility. It prints the Accessibility error code.
- When the frontmost app does not respond, `place` waits up to 1 second for each Accessibility call, then exits with status 1.

## Test

`cargo test` runs the unit tests. `scripts/e2e.sh` builds `place`. It checks the exit status for a missing, an unknown, and an extra argument, and the output of `place --version`. Then the script opens a test app with one window. The test app takes focus for under a second. The script runs `target/debug/place left` and `target/debug/place fill`, and the test app checks where its window goes after each run. Last, the test app hides its window, and the script checks that `place left` exits with status 1. The terminal that runs the script needs Accessibility permission.
