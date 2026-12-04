#!/bin/sh
# Checks that the files of stage 8 / 8b really are in this repository (nothing is changed).
cd "$(dirname "$0")/.." || exit 1
bad=0
chk() { # file  text
  if grep -q -- "$2" "$1" 2>/dev/null; then echo "ok       $1"; else echo "MISSING  $1  (no \"$2\")"; bad=1; fi
}
chk crates/elba-sound/src/lib.rs "pub fn render"
chk crates/elba-platform/src/audio.rs "pub fn play"
chk crates/elba-app/src/settings.rs "pub enum Sort"
chk crates/elba-app/src/entries.rs "pub fn web_url"
chk crates/elba-app/src/art.rs "pub fn post_lines"
chk crates/elba-desktop/src/app.rs "fn open_url"
chk crates/elba-desktop/src/app/palette.rs "Hit::SortBy"
chk crates/elba-desktop/src/app/entry_view.rs "sorted by"
chk crates/elba-desktop/src/app/entry_view.rs "Created"
chk crates/elba-desktop/tests/flow.rs "sorting_by_date"
chk crates/elba-desktop/src/app/palette.rs "Hit::Volume"
chk crates/elba-app/src/bwjson.rs "pub fn to_table"
chk crates/elba-app/src/party.rs "pub fn frame"
chk crates/elba-app/src/art.rs "pub fn unlock_lines"
chk crates/elba-desktop/src/app/unlock.rs "fn unlock_begin"
chk crates/elba-desktop/src/app/settings_view.rs "fn set_autolock"
chk crates/elba-sound/src/party.rs "pub fn render"
chk crates/elba-desktop/src/app/party.rs "fn party_start"
chk crates/elba-platform/src/audio.rs "pub fn play_loop"
chk crates/elba-core/src/vault.rs "put_inline_many_at"
chk crates/elba-desktop/src/theme.rs "pub const BUILTIN"
chk crates/elba-desktop/src/app/settings_view.rs "ELBA/SETTINGS"
chk crates/elba-desktop/src/app/entry_view.rs "theme::a4()\|a4()"
chk crates/elba-sound/src/lib.rs "disk drive"
chk crates/elba-app/src/group.rs "pub fn site_key"
chk crates/elba-desktop/src/app/list_view.rs "fn list_view\|segments"
chk crates/elba-app/src/engine.rs "Merge"
chk crates/elba-desktop/src/app/audit.rs "Duplicates"
chk crates/elba-desktop/src/app/commands.rs "pub const COMMANDS"
chk crates/elba-app/src/settings.rs "pub enum DateFormat"
chk crates/elba-desktop/src/app/settings_view.rs "fn set_clip"
chk COMMANDS.md "gen \\[length\\]"
chk scripts/check-version.sh "workspace.package"
chk Cargo.toml "workspace.package"
[ $bad = 0 ] && echo "ALL APPLIED" || { echo "Some files were NOT replaced. Unpack again with: unzip -o <zip> -d <repo>"; exit 1; }
