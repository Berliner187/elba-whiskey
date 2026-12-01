use super::*;
use crate::util::{fmt_ts, human};

const MAX_NOTE_BYTES: usize = 4 * 1024 * 1024;

impl App {
    pub(super) fn enter_notes(&mut self) {
        self.note_hits = None;
        self.note_sel = 0;
        self.load_notes();
        self.go(Screen::Notes);
    }

    pub(super) fn load_notes(&mut self) {
        let Some(v) = &self.vault else { return };
        let mut n: Vec<(ItemId, String)> =
            v.list().into_iter().filter(|i| i.kind == ItemKind::Note).map(|i| (i.id, i.name)).collect();
        n.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        self.notes = n;
        if self.note_sel >= self.notes.len() {
            self.note_sel = self.notes.len().saturating_sub(1);
        }
    }

    fn shown_notes(&self) -> Vec<(ItemId, String)> {
        match &self.note_hits {
            Some(h) => h.clone(),
            None => self.notes.clone(),
        }
    }

    fn open_note(&mut self, id: ItemId) {
        let text = match self.vault.as_ref().map(|v| v.get_inline(id)) {
            Some(Ok(b)) => match String::from_utf8(b.to_vec()) {
                Ok(t) => Zeroizing::new(t),
                Err(_) => {
                    self.say(Kind::Err, "This note is not valid UTF-8 text.");
                    return;
                }
            },
            Some(Err(e)) => {
                self.say(Kind::Err, format!("Cannot read note: {e}"));
                return;
            }
            None => return,
        };
        self.note_title = self.notes.iter().find(|n| n.0 == id).map(|n| n.1.clone()).unwrap_or_default();
        self.note_id = Some(id);
        *self.editor.get_mut() = Some(Editor::from_text(&text));
        self.preview = false;
        self.find_open = false;
        self.go(Screen::NoteEditor);
    }

    pub(super) fn key_notes(&mut self, k: KeyEvent) {
        let list = self.shown_notes();
        match k.code {
            KeyCode::Esc => {
                if self.note_hits.is_some() {
                    self.note_hits = None;
                    self.note_sel = 0;
                } else {
                    self.input.clear();
                    self.go(Screen::Resources);
                }
            }
            KeyCode::Up => {
                self.input.clear();
                self.note_sel = self.note_sel.saturating_sub(1);
            }
            KeyCode::Down => {
                self.input.clear();
                if self.note_sel + 1 < list.len() {
                    self.note_sel += 1;
                }
            }
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Enter => {
                let idx = if self.input.is_empty() {
                    Some(self.note_sel)
                } else {
                    self.input.parse::<usize>().ok().and_then(|n| n.checked_sub(1))
                };
                self.input.clear();
                match idx.and_then(|i| list.get(i).map(|e| (i, e.0))) {
                    Some((i, id)) => {
                        self.note_sel = i;
                        self.open_note(id);
                    }
                    None => self.say(Kind::Err, "No such note."),
                }
            }
            KeyCode::Char('-') => {}
            KeyCode::Char(c) if c.is_ascii_digit() => {
                if self.input.len() < 6 {
                    self.input.push(c);
                }
            }
            KeyCode::Char(c) => {
                let target = list.get(self.note_sel).map(|e| e.0);
                match c.to_ascii_uppercase() {
                    'A' => {
                        self.note_renaming = false;
                        self.note_id = None;
                        self.form = Form::new(vec![Field::new("Title:", false)]);
                        self.go(Screen::NoteTitle);
                    }
                    'R' => match target {
                        Some(id) => {
                            self.note_renaming = true;
                            self.note_id = Some(id);
                            let name = self.notes.iter().find(|n| n.0 == id).map(|n| n.1.clone()).unwrap_or_default();
                            self.form = Form::new(vec![Field::with("Title:", false, &name)]);
                            self.go(Screen::NoteTitle);
                        }
                        None => self.say(Kind::Err, "Select a note first."),
                    },
                    'D' => match target {
                        Some(id) => {
                            self.note_id = Some(id);
                            self.go(Screen::NoteDelete);
                        }
                        None => self.say(Kind::Err, "Select a note first."),
                    },
                    '/' => {
                        self.form = Form::new(vec![Field::new("Search for:", false)]);
                        self.go(Screen::NoteSearch);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    pub(super) fn key_note_title(&mut self, k: KeyEvent) {
        match self.form.key(k) {
            FormEvent::Cancel => {
                self.form.clear();
                self.go(Screen::Notes);
            }
            FormEvent::Submit => {
                let title = self.form.value(0).trim().to_string();
                if title.is_empty() {
                    self.say(Kind::Err, "A title is required.");
                    return;
                }
                self.form.clear();
                if self.note_renaming {
                    let id = self.note_id.take();
                    let res = match (&mut self.vault, id) {
                        (Some(v), Some(id)) => v.rename(id, &title),
                        _ => Err(Error::NotFound),
                    };
                    match res {
                        Ok(()) => {
                            self.load_notes();
                            self.go(Screen::Notes);
                            self.say(Kind::Ok, "Renamed.");
                        }
                        Err(e) => self.say(Kind::Err, format!("Could not rename: {e}")),
                    }
                } else {
                    self.note_title = title;
                    self.note_id = None;
                    *self.editor.get_mut() = Some(Editor::from_text(""));
                    self.preview = false;
                    self.find_open = false;
                    self.go(Screen::NoteEditor);
                }
            }
            FormEvent::None => {}
        }
    }

    pub(super) fn key_note_search(&mut self, k: KeyEvent) {
        match self.form.key(k) {
            FormEvent::Cancel => {
                self.form.clear();
                self.go(Screen::Notes);
            }
            FormEvent::Submit => {
                let q = self.form.value(0).trim().to_lowercase();
                self.form.clear();
                if q.is_empty() {
                    self.go(Screen::Notes);
                    return;
                }
                let mut hits = Vec::new();
                if let Some(v) = &self.vault {
                    for (id, title) in &self.notes {
                        let Ok(b) = v.get_inline(*id) else { continue };
                        let text = String::from_utf8_lossy(&b).into_owned();
                        let in_title = title.to_lowercase().contains(&q);
                        let line = text.lines().find(|l| l.to_lowercase().contains(&q));
                        if in_title || line.is_some() {
                            let snip: String = line.unwrap_or("").trim().chars().take(50).collect();
                            hits.push((*id, if snip.is_empty() { title.clone() } else { format!("{title}  \u{2014}  {snip}") }));
                        }
                    }
                }
                let n = hits.len();
                self.note_hits = Some(hits);
                self.note_sel = 0;
                self.go(Screen::Notes);
                self.say(Kind::Info, format!("{n} match(es). Esc clears the search."));
            }
            FormEvent::None => {}
        }
    }

    pub(super) fn key_note_delete(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                let id = self.note_id.take();
                let res = match (&mut self.vault, id) {
                    (Some(v), Some(id)) => v.delete(id),
                    _ => Err(Error::NotFound),
                };
                match res {
                    Ok(()) => {
                        self.note_hits = None;
                        self.load_notes();
                        self.go(Screen::Notes);
                        self.say(Kind::Ok, "Removed.");
                    }
                    Err(e) => self.say(Kind::Err, format!("Could not remove: {e}")),
                }
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc | KeyCode::Enter => {
                self.note_id = None;
                self.go(Screen::Notes);
            }
            _ => {}
        }
    }

    /// Save the open note. Returns an error text on failure.
    fn save_note_inner(&mut self) -> Result<(), String> {
        let Some(ed) = self.editor.get_mut().as_mut() else { return Ok(()) };
        let text = ed.text();
        if text.len() > MAX_NOTE_BYTES {
            return Err("note is larger than 4 MiB".into());
        }
        let title = self.note_title.clone();
        let id = self.note_id;
        let v = self.vault.as_mut().ok_or("vault is locked")?;
        let res = match id {
            Some(id) => v.set_inline(id, text.as_bytes()).map(|_| id),
            None => v.put_inline(ItemKind::Note, &title, &[], text.as_bytes()),
        };
        match res {
            Ok(id) => {
                self.note_id = Some(id);
                if let Some(ed) = self.editor.get_mut().as_mut() {
                    ed.mark_saved();
                }
                self.load_notes();
                Ok(())
            }
            Err(e) => Err(e.to_string()),
        }
    }

    pub(super) fn save_note(&mut self) -> bool {
        match self.save_note_inner() {
            Ok(()) => {
                self.say(Kind::Ok, "Saved.");
                true
            }
            Err(e) => {
                self.say(Kind::Err, format!("Could not save: {e}"));
                false
            }
        }
    }

    /// Called before locking: save unsaved edits so nothing is lost. Returns an error text.
    pub(super) fn autosave_note(&mut self) -> Option<String> {
        let dirty = self.editor.get_mut().as_ref().map_or(false, |e| e.dirty);
        if dirty && self.vault.is_some() {
            return self.save_note_inner().err();
        }
        None
    }

    fn leave_editor(&mut self) {
        *self.editor.get_mut() = None;
        self.note_id = None;
        self.find_open = false;
        self.preview = false;
        self.load_notes();
        self.go(Screen::Notes);
    }

    pub(super) fn key_note_leave(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Char('s') | KeyCode::Char('S') => {
                if self.save_note() {
                    self.leave_editor();
                } else {
                    self.go(Screen::NoteEditor);
                }
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Char('d') | KeyCode::Char('D') => self.leave_editor(),
            KeyCode::Esc | KeyCode::Char('c') | KeyCode::Char('C') => self.go(Screen::NoteEditor),
            _ => {}
        }
    }

    pub(super) fn key_editor(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);

        if self.find_open {
            match k.code {
                KeyCode::Esc => self.find_open = false,
                KeyCode::Enter | KeyCode::Down => {
                    let q = self.find_form.value(0).to_string();
                    if let Some(ed) = self.editor.get_mut() {
                        if !ed.find(&q, true) {
                            self.say(Kind::Info, "Not found.");
                        }
                    }
                }
                KeyCode::Up => {
                    let q = self.find_form.value(0).to_string();
                    if let Some(ed) = self.editor.get_mut() {
                        ed.find(&q, false);
                    }
                }
                _ => {
                    let _ = self.find_form.key(k);
                }
            }
            return;
        }

        if self.preview {
            match k.code {
                KeyCode::Up => self.preview_scroll.set(self.preview_scroll.get().saturating_sub(1)),
                KeyCode::Down => self.preview_scroll.set(self.preview_scroll.get() + 1),
                KeyCode::PageUp => self.preview_scroll.set(self.preview_scroll.get().saturating_sub(15)),
                KeyCode::PageDown => self.preview_scroll.set(self.preview_scroll.get() + 15),
                KeyCode::Home => self.preview_scroll.set(0),
                KeyCode::Esc => self.preview = false,
                KeyCode::Char('p') if ctrl => self.preview = false,
                _ => {}
            }
            return;
        }

        if ctrl {
            match k.code {
                KeyCode::Char('s') => {
                    self.save_note();
                }
                KeyCode::Char('q') => self.try_leave(),
                KeyCode::Char('p') => {
                    self.preview = true;
                    self.preview_scroll.set(0);
                }
                KeyCode::Char('f') => {
                    self.find_form.clear();
                    self.find_open = true;
                }
                KeyCode::Char('z') => self.with_ed(|e| e.undo()),
                KeyCode::Char('y') => self.with_ed(|e| e.redo()),
                KeyCode::Char('b') => self.with_ed(|e| e.toggle_inline("**")),
                KeyCode::Char('t') => self.with_ed(|e| e.toggle_inline("*")),
                KeyCode::Char('e') => self.with_ed(|e| e.toggle_inline("`")),
                KeyCode::Char('g') => self.with_ed(|e| e.toggle_inline("~~")),
                KeyCode::Char('k') => self.with_ed(|e| e.insert_link()),
                KeyCode::Char('r') => self.with_ed(|e| e.cycle_heading()),
                KeyCode::Char('o') => self.with_ed(|e| e.toggle_list()),
                KeyCode::Char('a') => self.with_ed(|e| e.select_all()),
                KeyCode::Char('w') => self.with_ed(|e| e.delete_word_back()),
                KeyCode::Char('c') | KeyCode::Char('x') => {
                    let cut = k.code == KeyCode::Char('x');
                    let text = self.editor.get_mut().as_mut().and_then(|e| if cut { e.cut() } else { e.selected_text() });
                    match text {
                        Some(t) => match clip::copy(&t) {
                            Ok(()) => {
                                self.clip_clear_at = Some(self.now + CLIP_SECS);
                                self.say(Kind::Ok, format!("Copied. Clipboard clears in {CLIP_SECS:.0} s."));
                            }
                            Err(e) => self.say(Kind::Err, e),
                        },
                        None => self.say(Kind::Info, "Nothing selected."),
                    }
                }
                KeyCode::Left => self.with_ed(|e| e.word_left(shift)),
                KeyCode::Right => self.with_ed(|e| e.word_right(shift)),
                KeyCode::Home => self.with_ed(|e| e.doc_start(shift)),
                KeyCode::End => self.with_ed(|e| e.doc_end(shift)),
                _ => {}
            }
            return;
        }

        match k.code {
            KeyCode::Esc => self.try_leave(),
            KeyCode::Left if alt => self.with_ed(|e| e.word_left(shift)),
            KeyCode::Right if alt => self.with_ed(|e| e.word_right(shift)),
            KeyCode::Left => self.with_ed(|e| e.left(shift)),
            KeyCode::Right => self.with_ed(|e| e.right(shift)),
            KeyCode::Up => self.with_ed(|e| e.up(shift)),
            KeyCode::Down => self.with_ed(|e| e.down(shift)),
            KeyCode::Home => self.with_ed(|e| e.home(shift)),
            KeyCode::End => self.with_ed(|e| e.end(shift)),
            KeyCode::PageUp => self.with_ed(|e| e.page(false, shift)),
            KeyCode::PageDown => self.with_ed(|e| e.page(true, shift)),
            KeyCode::Enter => self.with_ed(|e| e.newline()),
            KeyCode::Backspace if alt => self.with_ed(|e| e.delete_word_back()),
            KeyCode::Backspace => self.with_ed(|e| e.backspace()),
            KeyCode::Delete => self.with_ed(|e| e.delete()),
            KeyCode::Tab => self.with_ed(|e| e.insert_char('\t')),
            KeyCode::Char(c) if !alt => self.with_ed(|e| e.insert_char(c)),
            _ => {}
        }
    }

    fn with_ed(&mut self, f: impl FnOnce(&mut Editor)) {
        if let Some(e) = self.editor.get_mut().as_mut() {
            f(e);
        }
    }

    fn try_leave(&mut self) {
        let dirty = self.editor.get_mut().as_ref().map_or(false, |e| e.dirty);
        if dirty {
            self.go(Screen::NoteLeave);
        } else {
            self.leave_editor();
        }
    }

    // ------------------------------------------------------------------ drawing

    pub(super) fn draw_notes(&self, f: &mut Frame, area: Rect) {
        let mut lines = self.banner("ELBA/NOTES", area.width);
        lines.push(Line::from(""));
        let list = self.shown_notes();
        let rows = (area.height as usize).saturating_sub(12).max(3);
        if list.is_empty() {
            lines.push(Line::from(Span::styled(
                if self.note_hits.is_some() { " (no matches)" } else { " (no notes yet - press A to write one)" },
                self.th.a3(),
            )));
        } else {
            let start = (self.note_sel + 1).saturating_sub(rows);
            for (i, (id, label)) in list.iter().enumerate().skip(start).take(rows) {
                let sel = i == self.note_sel;
                let meta = self
                    .vault
                    .as_ref()
                    .and_then(|v| v.info(*id).ok())
                    .map(|i| format!("   {}  {}", human(i.size), fmt_ts(i.modified)))
                    .unwrap_or_default();
                lines.push(Line::from(vec![
                    Span::raw(" "),
                    Span::styled(if sel { ">" } else { " " }, self.th.a5()),
                    Span::styled("[", self.th.a3()),
                    Span::styled(format!("{}", i + 1), self.th.a1()),
                    Span::styled("] ", self.th.a3()),
                    Span::styled(label.clone(), if sel { self.th.a4().add_modifier(Modifier::BOLD) } else { self.th.a4() }),
                    Span::styled(meta, self.th.a3()),
                ]));
            }
        }
        lines.push(Line::from(""));
        for (k, t) in [("A", "New note"), ("R", "Rename"), ("D", "Delete"), ("/", "Search"), ("Enter", "Open"), ("Esc", "Back")] {
            lines.push(Line::from(vec![
                Span::styled(" [", self.th.a3()),
                Span::styled(k.to_string(), self.th.a1()),
                Span::styled("]  \u{2014}  ", self.th.a3()),
                Span::styled(t.to_string(), self.th.a2()),
            ]));
        }
        lines.push(Line::from(vec![
            Span::styled(" ELBA/NOTES ~E ", self.th.a1()),
            Span::styled(self.input.clone(), self.th.a4()),
            Span::styled(if self.blink() { "\u{2588}" } else { " " }, self.th.a4()),
        ]));
        f.render_widget(Paragraph::new(lines), area);
    }

    pub(super) fn draw_note_confirm(&self, f: &mut Frame, area: Rect, delete: bool) {
        let mut lines = self.banner(if delete { "ELBA/NOTES/REMOVE" } else { "ELBA/NOTES/UNSAVED" }, area.width);
        lines.push(Line::from(""));
        if delete {
            let name = self.notes.iter().find(|n| Some(n.0) == self.note_id).map(|n| n.1.clone()).unwrap_or_default();
            lines.push(Line::from(vec![
                Span::styled(" Remove note ", self.th.a1()),
                Span::styled(name, self.th.a4().add_modifier(Modifier::BOLD)),
                Span::styled(" permanently?", self.th.a1()),
            ]));
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(" [Y] yes, remove      [N] no, keep", self.th.a2())));
        } else {
            lines.push(Line::from(Span::styled(" This note has unsaved changes.", self.th.a1())));
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(" [Y] save and leave   [N] discard changes   [Esc] keep editing", self.th.a2())));
        }
        f.render_widget(Paragraph::new(lines), area);
    }

    pub(super) fn draw_editor(&self, f: &mut Frame, area: Rect) {
        let mut guard = self.editor.borrow_mut();
        let Some(ed) = guard.as_mut() else { return };
        let dirty = if ed.dirty { " *" } else { "" };
        let title = format!("ELBA/NOTES/{}{}", self.note_title.to_uppercase(), dirty);
        f.render_widget(Paragraph::new(self.banner(&title, area.width)), Rect::new(area.x, area.y, area.width, 3));
        let text_h = area.height.saturating_sub(3 + 2);
        let text_area = Rect::new(area.x + 1, area.y + 3, area.width.saturating_sub(2), text_h);
        if self.preview {
            let text = ed.text();
            let lines = markdown::render_preview(&text, text_area.width as usize, &self.th);
            let max = lines.len().saturating_sub(text_h as usize);
            let scroll = self.preview_scroll.get().min(max);
            self.preview_scroll.set(scroll);
            f.render_widget(Paragraph::new(lines).scroll((scroll as u16, 0)), text_area);
        } else {
            ed.set_viewport(text_area.width as usize, text_area.height as usize);
            let lines = ed.render(&self.th, self.blink() || true);
            f.render_widget(Paragraph::new(lines), text_area);
        }
        let hint = if self.preview {
            " PREVIEW   Up/Down/PgUp/PgDn: scroll   Ctrl-P or Esc: back to editing   (links are never opened)"
        } else {
            if area.width >= 118 {
                " ^S Save  ^P Preview  ^F Find  ^Z/^Y Undo/Redo  ^B Bold  ^T Italic  ^E Code  ^G Strike  ^K Link  ^R Heading  ^O List  Esc Back"
            } else {
                " ^S Save ^P Preview ^F Find ^Z/^Y Undo ^B ^T ^E ^G ^K ^R ^O Format  Esc Back"
            }
        };
        let y = area.y + area.height - 2;
        f.render_widget(Paragraph::new(Line::from(Span::styled(hint, self.th.a3()))), Rect::new(area.x, y, area.width, 1));
        let status = if self.find_open {
            Line::from(vec![
                Span::styled(" Find: ", self.th.a1()),
                Span::styled(self.find_form.value(0).to_string(), self.th.a4()),
                Span::styled("\u{2588}", self.th.a4()),
                Span::styled("   Enter/Down: next   Up: previous   Esc: close", self.th.a3()),
            ])
        } else {
            let (ln, col) = ed.position();
            Line::from(Span::styled(
                format!(
                    " Ln {ln}, Col {col}    {} words    {} chars{}",
                    ed.word_count(),
                    ed.char_count(),
                    if ed.dirty { "    modified" } else { "    saved" }
                ),
                self.th.a2(),
            ))
        };
        f.render_widget(Paragraph::new(status), Rect::new(area.x, y + 1, area.width, 1));
    }
}
