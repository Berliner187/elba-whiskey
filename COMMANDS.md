# Elba: commands and keys

Press `⌘K` (Ctrl+K on Windows and Linux) to open the command box. An empty box lists every
command below. Click a row, or move with the arrow keys and press Enter.

- `gen` runs at once and shows six passwords in the box. Click one to copy it.
  It leaves the clipboard after the time set with `clip`. Nothing is saved.
- Every other command with choices opens its choices when clicked. Pick one to apply it.
- Half a word is enough to find a command: `cl` finds `clip`.

This file and the app are kept equal by a test (`commands_md_lists_exactly_the_commands_and_keys_of_the_app`).
If you add a command, add it to `crates/elba-desktop/src/app/commands.rs` and to this file.

## Commands

| Command | What it does | Example | Other words |
|---|---|---|---|
| `new` | New password | `new` | |
| `note` | New note | `note` | |
| `passwords` | Go to passwords | `passwords` | |
| `notes` | Go to notes | `notes` | |
| `files` | Go to files | `files` | |
| `audit` | Go to the audit | `audit` | |
| `settings` | Settings and themes | `settings` | |
| `lock` | Lock the vault now | `lock` | |
| `gen [length]` | Make passwords and show them here; click one to copy it | `gen 24` | `generate` |
| `find <text>` | Search the passwords | `find github` | `f` |
| `sound on/off` | Sounds on or off | `sound off` | |
| `volume [0-100]` | Volume in percent | `volume 50` | `vol` |
| `autolock [time]` | Idle time before the vault locks: 90s, 5m, 2h, never | `autolock 10m` | `lock-after` |
| `fold on/off` | One row per site, or one row per entry | `fold off` | `group` |
| `titles on/off` | Titles (letters, ages) in the list | `titles off` | `segments` |
| `theme [name]` | Colour theme | `theme phosphor` | |
| `sort name/changed/created` | Order of the passwords | `sort changed` | |
| `splash full/short/off` | The logo at start | `splash short` | |
| `clip [time]` | Seconds a copied secret stays on the clipboard: 10s, 30s, 1m | `clip 30s` | |
| `reveal [time]` | Seconds a shown password stays on screen | `reveal 10s` | |
| `dates iso/long` | 2026-12-04 or 4 Dec 2026 | `dates long` | |
| `old [days]` | Days after which the audit calls a password old | `old 730` | |
| `party` | Any key leaves | `party` | `rave`, `house`, `chaos` |

`party` is not in the list of the empty box. It is there when asked for.

`time` is a number of seconds, or a number with `s`, `m` or `h`. Limits: `clip` 5 s to 5 min,
`reveal` 3 s to 5 min, `autolock` 15 s to a day, `old` 30 to 3650 days.

## Keys

`⌘` is Cmd on macOS and Ctrl on Windows and Linux.

| Keys | What it does |
|---|---|
| `⌘K` | Open the command box |
| `⌘N` | New password |
| `⌘S` | Save the entry being edited |
| `⌘F` | Search |
| `⌘1` | Passwords |
| `⌘2` | Notes |
| `⌘3` | Files |
| `⌘4` | Audit |
| `⌘,` | Settings and themes |
| `⌘L` | Lock |
| `⌘⇧C` | Copy the password |
| `⌘⇧L` | Copy the login |
| `⌘⇧U` | Copy the address |
| `⌘⇧O` | Copy the one-time code |
| `⌘⌫` | Delete the entry (asks first) |
| `Esc` | Close, or cancel |

## Settings kept in `settings.conf`

`sound`, `splash`, `volume`, `sort`, `theme`, `autolock`, `group`, `segments`, `clip`, `reveal`,
`dates`, `old_days`. All of them can be changed from the settings panel (`⌘,`) or from the box.
