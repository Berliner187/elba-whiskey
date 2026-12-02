# Elba 2.0 "Whiskey Uannar" (alpha)

Local encrypted vault for the terminal: passwords, notes, files. No cloud, no accounts.
Status: ALPHA. Passwords, Markdown notes and files/folders all work end to end.
Not independently audited yet: do not rely on it for anything you cannot afford to lose.

## Run

Double-click `Elba.command` in Finder (macOS), or from a terminal:

```sh
scripts/run.sh            # build if needed and start
scripts/install.sh        # once: installs the `elba` command, then just type `elba`
```

Requires Rust (https://rustup.rs). The first build takes a minute.

To try it without touching your real vault: `ELBA_HOME=/tmp/elba-try scripts/run.sh`.
Use a terminal at least 60x22. `elba --selftest` runs the cryptographic self-tests.
Without `ELBA_HOME` the vault lives in `~/.elba/vault.elba`.

## Share with friends

Option 1, from source (recommended): they install Rust, then run
`cargo install --git https://github.com/Berliner187/elba-whiskey --locked elba-cli`
and type `elba`. Updates: run the same command again.

Option 2, a prebuilt binary: build on your Mac with `cargo build --release`, then send
`target/release/elba`. Binaries built on one Mac run on Macs with the same processor (Apple silicon
or Intel); build separately for each. Files downloaded from the internet are blocked by macOS, so
the recipient must run once: `xattr -d com.apple.quarantine ./elba`.

## Notes (`N`)

Built-in editor (no external editor, no temp or swap files). `Ctrl-S` save, `Ctrl-P` preview,
`Ctrl-F` find, `Ctrl-Z`/`Ctrl-Y` undo/redo, `Ctrl-B` bold, `Ctrl-T` italic, `Ctrl-E` code,
`Ctrl-G` strikethrough, `Ctrl-K` link, `Ctrl-R` heading level, `Ctrl-O` bullet list,
`Ctrl-A` select all, `Ctrl-C`/`Ctrl-X` copy/cut, Shift+arrows select. Paste with your terminal's
paste shortcut. Links are shown with their real target and never opened. Locking saves unsaved text.

## Files and folders (`F`)

`I` encrypt a file or folder (drag it into the window), `E` decrypt to a folder (never overwrites),
`O`/Enter open in a RAM session: the decrypted copy lives only in memory, you edit it in your
normal app, and `S` saves it back encrypted. Locking saves and wipes automatically.
Settings has a switch for the encryption animation: random decorative symbols next to real progress
numbers. It never shows keys, plaintext or real ciphertext.

## Known limits

- Removing an original after encryption is best effort: SSDs and APFS can keep old data.
- The RAM session on macOS (hdiutil) and clipboard via `pbcopy` are not yet verified on real hardware.
- tmpfs on Linux may be swapped to disk; apps you open files with may keep their own caches.

## Layout

- `crates/elba-core` format, cryptography, storage, folders, RAM sessions (see TZ.md)
- `crates/elba-cli` terminal interface (`elba` binary)

## Third-party material

Passphrases use the EFF Long Wordlist (7776 words) by the Electronic Frontier Foundation,
CC BY 3.0 US: https://www.eff.org/dice . See `crates/elba-app/src/data/ATTRIBUTION.txt`.
The desktop app embeds IBM Plex Mono (SIL OFL 1.1).
