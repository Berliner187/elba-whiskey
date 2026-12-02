//! The notes section: open a note, type, and it saves itself. No modes, no Save button.
//!
//! A note is saved about a second after the last keystroke, and at once when you switch to
//! another note, lock, or close. The first line is the title. Tags and the pin go with it.
use super::{Elba, Kind, Purpose, Screen, Section};
use elba_app::entries;
use elba_app::markdown::{self, Enter};
use elba_app::Command;
use elba_core::ItemId;
use iced::widget::text_editor::{self, Action, Edit, Motion};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::{Zeroize, Zeroizing};

/// How long after the last keystroke a note is saved.
pub const AUTOSAVE: Duration = Duration::from_millis(900);

/// The note open in the editor.
pub struct NoteEdit {
    pub id: Option<ItemId>,
    pub content: text_editor::Content,
    pub tags: String,
    pub pinned: bool,
    pub(super) rev: u64,
    pub(super) saved_rev: u64,
    pub(super) tags_dirty: bool,
    pub(super) last_edit: Instant,
    pub(super) inflight: u32,
}

impl NoteEdit {
    pub fn blank() -> NoteEdit {
        NoteEdit::new(None, "", &[])
    }

    pub fn new(id: Option<ItemId>, text: &str, item_tags: &[String]) -> NoteEdit {
        NoteEdit {
            id,
            content: text_editor::Content::with_text(text),
            tags: entries::user_tags(item_tags).join(", "),
            pinned: entries::is_pinned(item_tags),
            rev: 0,
            saved_rev: 0,
            tags_dirty: false,
            last_edit: Instant::now(),
            inflight: 0,
        }
    }

    /// The text as it will be stored: no trailing blank lines (the editor adds one).
    pub fn text(&self) -> Zeroizing<String> {
        let mut t = self.content.text();
        while t.ends_with('\n') {
            t.pop();
        }
        Zeroizing::new(t)
    }

    /// Something changed since the last save.
    pub fn dirty(&self) -> bool {
        self.rev != self.saved_rev || self.tags_dirty
    }

    /// Words and characters, for the footer.
    pub fn counts(&self) -> (usize, usize) {
        let t = self.text();
        (t.split_whitespace().count(), t.chars().count())
    }
}

impl Drop for NoteEdit {
    fn drop(&mut self) {
        self.tags.zeroize();
        // The editor's own copy of the text is replaced, not wiped (see SPEC, gaps of 4.1).
        self.content = text_editor::Content::new();
    }
}

impl Elba {
    pub fn section(&self) -> Section {
        self.section
    }

    /// Titles of the notes in list order (pinned first, then newest), after the search filter.
    pub fn visible_notes(&self) -> Vec<String> {
        let mut notes: Vec<_> = self.items.iter().filter(|i| i.kind == elba_core::ItemKind::Note).cloned().collect();
        entries::order_notes(&mut notes);
        notes.into_iter().filter(|i| entries::matches(i, &self.search)).map(|i| i.name).collect()
    }

    pub fn id_of_note(&self, title: &str) -> Option<ItemId> {
        self.items.iter().find(|i| i.kind == elba_core::ItemKind::Note && i.name == title).map(|i| i.id)
    }

    /// The text of the open note (tests).
    pub fn note_text(&self) -> Option<String> {
        self.note.as_ref().map(|n| n.text().to_string())
    }

    pub fn note_is_saved(&self) -> bool {
        self.note.as_ref().map_or(true, |n| !n.dirty() && n.inflight == 0)
    }

    pub(super) fn switch_section(&mut self, s: Section) {
        if self.screen != Screen::Vault || self.section == s {
            return;
        }
        self.flush_note();
        self.section = s;
        self.mode = super::Mode::View;
        self.selected = None;
        self.detail = None;
        self.note = None;
        self.note_confirm_delete = false;
        self.files.leave();
        self.search.clear();
        self.reveal_until = None;
        self.hist_shown = None;
        if s == Section::Audit {
            self.audit_request();
        }
    }

    pub(super) fn open_note(&mut self, id: ItemId) {
        self.flush_note();
        self.selected = Some(id);
        self.note = None;
        self.note_confirm_delete = false;
        self.send(Command::GetNote(id), Purpose::NoteLoad(id));
    }

    pub(super) fn new_note(&mut self) {
        self.flush_note();
        self.selected = None;
        self.note_confirm_delete = false;
        self.note = Some(NoteEdit::blank());
        self.focus_pending = true;
    }

    /// Edits made in the editor widget.
    pub(super) fn note_action(&mut self, a: Action) {
        let Some(n) = &mut self.note else { return };
        if a.is_edit() {
            n.rev += 1;
            n.last_edit = Instant::now();
        }
        n.content.perform(a);
    }

    /// Enter: continue a list, end an empty list item, or just break the line.
    pub(super) fn note_enter(&mut self) {
        let Some(n) = &mut self.note else { return };
        n.rev += 1;
        n.last_edit = Instant::now();
        let cur = n.content.cursor();
        let plain = Action::Edit(Edit::Enter);
        if cur.selection.is_some() {
            n.content.perform(plain);
            return;
        }
        let Some(line) = n.content.line(cur.position.line).map(|l| l.text.to_string()) else {
            n.content.perform(plain);
            return;
        };
        if cur.position.column != line.len() {
            n.content.perform(plain);
            return;
        }
        match markdown::on_enter(&line) {
            Enter::Plain => n.content.perform(plain),
            Enter::Continue(prefix) => {
                n.content.perform(plain);
                for c in prefix.chars() {
                    n.content.perform(Action::Edit(Edit::Insert(c)));
                }
            }
            Enter::Clear(chars) => {
                for _ in 0..chars {
                    n.content.perform(Action::Edit(Edit::Backspace));
                }
            }
        }
    }

    /// Flip the check box on the cursor's line.
    pub(super) fn note_toggle_check(&mut self) {
        let Some(n) = &mut self.note else { return };
        let cur = n.content.cursor();
        let Some(line) = n.content.line(cur.position.line).map(|l| l.text.to_string()) else { return };
        let Some(new) = markdown::toggle_check(&line) else { return };
        // Replace the whole line, then put the cursor back where it was.
        n.content.perform(Action::Move(Motion::Home));
        n.content.perform(Action::Select(Motion::End));
        n.content.perform(Action::Edit(Edit::Paste(Arc::new(new))));
        n.content.perform(Action::Move(Motion::Home));
        for _ in 0..line[..cur.position.column.min(line.len())].chars().count() {
            n.content.perform(Action::Move(Motion::Right));
        }
        n.rev += 1;
        n.last_edit = Instant::now();
    }

    pub(super) fn note_tags(&mut self, s: String) {
        if let Some(n) = &mut self.note {
            n.tags = s;
            n.tags_dirty = true;
            n.last_edit = Instant::now();
        }
    }

    pub(super) fn note_pin(&mut self) {
        if let Some(n) = &mut self.note {
            n.pinned = !n.pinned;
            n.tags_dirty = true;
            n.last_edit = Instant::now();
        }
    }

    /// Save now if anything changed (switching notes, locking, closing).
    pub(super) fn flush_note(&mut self) {
        self.drain();
        self.save_note();
    }

    /// Called from the timer: save a second after the last keystroke.
    pub(super) fn autosave_note(&mut self) {
        let due = self.note.as_ref().map_or(false, |n| n.dirty() && n.inflight == 0 && n.last_edit.elapsed() >= AUTOSAVE);
        if due {
            self.save_note();
        }
    }

    fn save_note(&mut self) {
        let Some(n) = &mut self.note else { return };
        if !n.dirty() {
            return;
        }
        let user = entries::parse_tags(&n.tags);
        let tags = entries::compose_note_tags(&user, n.pinned);
        let text_changed = n.rev != n.saved_rev;
        if text_changed {
            let text = n.text();
            if n.id.is_none() && text.trim().is_empty() {
                // A new note with nothing in it is never created.
                n.saved_rev = n.rev;
                n.tags_dirty = false;
                return;
            }
            // The tags travel after the text when the note is new or they changed.
            let with_tags = n.tags_dirty || n.id.is_none() && !tags.is_empty();
            let title = markdown::title_of(&text).unwrap_or_else(|| "Untitled".to_string());
            let (id, rev) = (n.id, n.rev);
            n.tags_dirty = false;
            n.inflight += 1;
            self.send(
                Command::SaveNote { id, title, text },
                Purpose::NoteSave { rev, id, tags: with_tags.then_some(tags) },
            );
        } else if let Some(id) = n.id {
            n.tags_dirty = false;
            self.send(Command::SetTags(id, tags), Purpose::NoteTags);
        }
    }

    /// The engine answered a save.
    pub(super) fn note_saved(&mut self, rev: u64, sent_for: Option<ItemId>, id: ItemId, tags: Option<Vec<String>>) {
        if let Some(n) = &mut self.note {
            if n.id == sent_for {
                n.id = Some(id);
                n.saved_rev = n.saved_rev.max(rev);
                n.inflight = n.inflight.saturating_sub(1);
                if sent_for.is_none() {
                    self.selected = Some(id);
                }
            }
        }
        match tags {
            Some(t) => self.send(Command::SetTags(id, t), Purpose::NoteTags),
            None => self.send(Command::List, Purpose::Relist),
        }
    }

    pub(super) fn note_failed(&mut self, why: &str) {
        if let Some(n) = &mut self.note {
            n.inflight = n.inflight.saturating_sub(1);
            // Keep it dirty so the next tick tries again, but not in a tight loop.
            n.last_edit = Instant::now();
        }
        self.say(Kind::Err, format!("Could not save the note: {why}"));
    }
}
