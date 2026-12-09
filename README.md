# key-bind

key-bind changes what a key press sends on macOS. A key press can also put the frontmost window on one half of its screen, or make the window fill the screen. You write rules in a TOML file, such as "ctrl+h sends backspace", "escape and tab trade places", or "option+left puts the window on the left half". A rule can apply only in some apps, or in every app except some. There is no settings window.

## Install

You need macOS and a Rust toolchain.

```sh
cargo install --git https://github.com/gitusp/key-bind
```

The binary goes to `~/.cargo/bin/key-bind`.

## Grant Accessibility permission

key-bind reads and rewrites key events and moves windows, so it needs Accessibility permission. If the permission is missing, key-bind asks macOS to show a prompt, prints where to grant it, and exits with status 1.

Open **System Settings > Privacy & Security > Accessibility** and turn on the app that starts key-bind:

- When you start key-bind from a terminal, turn on the terminal app.
- When launchd starts key-bind at login, turn on the `key-bind` binary itself.

If key-bind loses the permission while it runs, for example because you remove or turn off its entry, macOS stops all key input until key-bind exits. Change the list only while key-bind is stopped.

A grant on the `key-bind` binary applies only to that exact build. After you rebuild or reinstall key-bind, the old grant no longer applies. To rebuild or reinstall key-bind:

1. Stop key-bind. When launchd runs it, run `launchctl bootout gui/$(id -u)/io.github.gitusp.key-bind`.
2. Rebuild or reinstall key-bind.
3. Remove the `key-bind` entry from the list, and add the new binary.
4. Start key-bind. When launchd runs it, run the `launchctl bootstrap` command in [Run at login](#run-at-login).

## Write the config file

key-bind reads `$XDG_CONFIG_HOME/key-bind/config.toml`. When `XDG_CONFIG_HOME` is not set, or is not an absolute path, it reads `~/.config/key-bind/config.toml`. Run `key-bind --help` to print the path it uses.

Each rule is a `[[rules]]` table:

```toml
[[rules]]
from = "ctrl+h"
to = "backspace"
except = ["com.apple.Terminal"]

[[rules]]
from = "escape"
to = "tab"

[[rules]]
from = "tab"
to = "escape"

[[rules]]
from = "cmd+shift+j"
to = "page_down"
only = ["com.apple.Safari", "org.mozilla.firefox"]

[[rules]]
from = "opt+left"
place = "left"
```

| Field | Required | Value |
| --- | --- | --- |
| `from` | yes | The key combination to catch. |
| `to` | `to` or `place` | The key combination to send instead. |
| `place` | `to` or `place` | Where to put the frontmost window instead of sending a key. See [Place a window](#place-a-window). |
| `only` | no | Bundle ids. The rule applies only when one of these apps is frontmost. |
| `except` | no | Bundle ids. The rule applies unless one of these apps is frontmost. |

A rule has `to` or `place`, but not both. A rule can have `only` or `except`, but not both. Any other field is an error.

A key combination is zero or more modifier names, then one key name, joined by `+`. Names are lowercase. The key name comes last, for example `cmd+shift+k`, `ctrl+h`, or `escape`.

key-bind reloads the file on the first key press after you save it. If key-bind cannot read or parse the new file, it prints the error and keeps the previous rules. At startup, an error in the file stops key-bind with the line and column of the problem.

## Key and modifier names

Key names refer to the physical position of a key on a US ANSI keyboard. On another layout, a name means the key in that position. For example, `a` on a French AZERTY keyboard is the key labeled Q. Where a row lists two names, both mean the same key.

| Key | Names |
| --- | --- |
| Letters | `a` to `z` |
| Digits on the main row | `0` to `9` |
| Function keys | `f1` to `f20` |
| Return | `return`, `enter` |
| Tab | `tab` |
| Space | `space` |
| Delete, left of the cursor | `delete`, `backspace` |
| Delete, right of the cursor | `forward_delete` |
| Escape | `escape`, `esc` |
| Arrows | `left`, `right`, `up`, `down` |
| Home and End | `home`, `end` |
| Page Up and Page Down | `page_up`, `page_down` |
| `-` | `minus` |
| `=` | `equal` |
| `[` | `left_bracket` |
| `]` | `right_bracket` |
| `\` | `backslash` |
| `;` | `semicolon` |
| `'` | `quote` |
| `,` | `comma` |
| `.` | `period` |
| `/` | `slash` |
| `` ` `` | `grave` |
| JIS 英数 | `eisu` |
| JIS かな | `kana` |
| JIS ¥ | `yen` |
| JIS _ | `underscore` |

`enter` is the main Return key, not the Enter key on a numeric keypad.

| Modifier | Names |
| --- | --- |
| Command | `cmd`, `command` |
| Control | `ctrl`, `control` |
| Option | `opt`, `option`, `alt` |
| Shift | `shift` |

Left and right modifier keys are the same modifier.

## Place a window

A `place` rule moves and resizes the focused window of the frontmost app.

| `place` | Where the window goes |
| --- | --- |
| `left` | The left half of the screen. |
| `right` | The right half of the screen. |
| `top` | The top half of the screen. |
| `bottom` | The bottom half of the screen. |
| `fill` | The whole screen. |

The screen is the one that holds the center of the window. If no screen holds the center, the window goes to the primary display. The window does not cover the menu bar or the Dock. When the width or height is an odd number of points, the right or bottom half gets the extra point, so two halves meet with no gap.

No app receives the key press that places a window. Its autorepeat and its release go to no app either. Holding the key places the window once.

## How rules match

When a key goes down, key-bind looks for rules whose `from` key is that key. A `to` rule matches when all of its `from` modifiers are held. Other held modifiers do not stop a match. With the rule `ctrl+h` to `backspace`, ctrl+h and option+ctrl+h both match.

A `place` rule matches only when the held modifiers are exactly its `from` modifiers. A place has no output to carry extra modifiers, so extra modifiers make a different shortcut. With the rule `opt+left` to place `left`, option+shift+left still selects a word, and command+option+left still reaches the app.

The app filter must also pass. `only` passes when the frontmost app's bundle id is in the list. `except` passes when it is not in the list, or when macOS reports no frontmost app. Bundle ids must match exactly, including case.

If several rules match, the rule with the most modifiers in `from` wins. If two rules have the same number, the rule that comes first in the file wins.

Held modifiers that the winning `to` rule does not name pass through to the output. With the rule `escape` to `tab`, shift+escape sends shift+tab. With `ctrl+h` to `backspace`, option+ctrl+h sends option+backspace.

key-bind never matches its own output against the rules. Two rules that swap escape and tab therefore work together, and a key does not pass through two rules.

key-bind decides what a key press does when the key first goes down. Autorepeat repeats that decision. A key that passed through keeps passing through while it repeats, even if you press a modifier, and a remapped key keeps sending the same combination. The key release goes out as the same key as the press, even if you release a modifier first.

## Find an app's bundle id

```sh
osascript -e 'id of app "Safari"'
```

This prints `com.apple.Safari`.

## Run at login

1. Write this file to `~/Library/LaunchAgents/io.github.gitusp.key-bind.plist`. Replace `/Users/you` with your home directory, because launchd does not expand `~`.

   ```xml
   <?xml version="1.0" encoding="UTF-8"?>
   <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
   <plist version="1.0">
   <dict>
       <key>Label</key>
       <string>io.github.gitusp.key-bind</string>
       <key>ProgramArguments</key>
       <array>
           <string>/Users/you/.cargo/bin/key-bind</string>
       </array>
       <key>RunAtLoad</key>
       <true/>
       <key>KeepAlive</key>
       <dict>
           <key>Crashed</key>
           <true/>
       </dict>
       <key>StandardErrorPath</key>
       <string>/Users/you/Library/Logs/key-bind.log</string>
   </dict>
   </plist>
   ```

2. Grant Accessibility permission to `/Users/you/.cargo/bin/key-bind`, as described in [Grant Accessibility permission](#grant-accessibility-permission).

3. Load the agent:

   ```sh
   launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/io.github.gitusp.key-bind.plist
   ```

With `KeepAlive` set to `Crashed`, launchd restarts key-bind after a crash, but not after it exits with an error such as a missing permission. Check the log file when key-bind does not run.

launchd does not set `XDG_CONFIG_HOME`, so the agent reads `~/.config/key-bind/config.toml`. To use another directory, add an `EnvironmentVariables` dictionary with `XDG_CONFIG_HOME` to the plist.

key-bind writes startup messages, reloads, and errors to the log file. It never logs the keys you type.

To reinstall key-bind:

1. Stop the agent:

   ```sh
   launchctl bootout gui/$(id -u)/io.github.gitusp.key-bind
   ```

2. Reinstall key-bind.
3. Remove the `key-bind` entry from the Accessibility list, and add the new binary.
4. Start the agent:

   ```sh
   launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/io.github.gitusp.key-bind.plist
   ```

To stop the agent and keep it from starting at login:

```sh
launchctl bootout gui/$(id -u)/io.github.gitusp.key-bind
```

## Limitations

- Caps lock, fn, and the modifier keys cannot be a `from` or a `to` key.
- Keys that are not in the name table, such as numeric keypad keys and media keys, cannot appear in a rule.
- `only` and `except` check the app that macOS reports as frontmost when the key goes down. A panel that takes keys without making its app frontmost is matched as the frontmost app.
- A window with a minimum size cannot shrink to a half. It keeps its minimum size.
- A full-screen window, a window that cannot be resized, and a window of an app that does not expose its windows to Accessibility cannot be placed. key-bind writes the Accessibility error code to its log.

## Test

`cargo test` runs the unit tests. `scripts/e2e.sh` starts key-bind with a test config, posts tagged key events, and checks the events that come out of key-bind. A second event tap reads and drops the tagged events, so no app receives them. The window check is the exception. It opens a window, takes focus for under a second, posts option+left and option+return, and checks where the window goes. The terminal that runs the script needs Accessibility permission.
