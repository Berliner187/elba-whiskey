//! The command palette (`⌘K`): one box that finds entries and notes, runs actions, and
//! understands short commands (`new`, `note`, `gen 24`, `find github`, `lock`).
use super::{Elba, Kind, Message, Screen, Section, CLIP_SECS};
use crate::theme::{self, a1, a3, a4, bg, blue, lav, mint};
use elba_app::entries;
use elba_app::generator::{self, Charset};
use elba_core::{ItemId, ItemKind};
use iced::widget::Id as FieldId;
use iced::widget::{button, column, container, mouse_area, opaque, row, text, text_input};
use iced::{Border, Element, Length, Task};
use std::time::Instant;

const MAX_HITS: usize = 9;

pub struct Palette {
    pub query: String,
    pub sel: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    NewPassword,
    NewNote,
    GoPasswords,
    GoNotes,
    GoFiles,
    GoAudit,
    Lock,
    Settings,
    Party,
    Sound(bool),
    SortBy(elba_app::settings::Sort),
    /// Percent, 0 to 100.
    Volume(u32),
    /// Idle seconds before the lock, 0 = never.
    Autolock(u32),
    Theme(String),
    SplashMode(elba_app::settings::Splash),
    /// Make a password of this length and copy it.
    Generate(usize),
    Find(String),
    Entry(ItemId),
    Note(ItemId),
}

pub struct Row {
    pub label: String,
    pub hint: String,
    pub hit: Hit,
}

fn row_of(label: &str, hint: &str, hit: Hit) -> Row {
    Row { label: label.to_string(), hint: hint.to_string(), hit }
}

impl Elba {
    pub fn palette_open(&self) -> bool {
        self.palette.is_some()
    }

    /// What the palette would show for `query`.
    pub fn palette_rows(&self, query: &str) -> Vec<Row> {
        let q = query.trim();
        let lower = q.to_lowercase();
        let mut words = lower.split_whitespace();
        let verb = words.next().unwrap_or("");
        let arg: Vec<&str> = words.collect();
        let mut rows: Vec<Row> = Vec::new();

        // Commands first, as typed.
        match verb {
            "gen" | "generate" => {
                let n = arg.first().and_then(|a| a.parse::<usize>().ok()).unwrap_or(20).clamp(generator::PASSWORD_MIN, generator::PASSWORD_MAX);
                rows.push(row_of(&format!("Generate a password of {n} characters and copy it"), "gen", Hit::Generate(n)));
            }
            "find" | "f" if !arg.is_empty() => {
                let rest = q.split_whitespace().skip(1).collect::<Vec<_>>().join(" ");
                rows.push(row_of(&format!("Find \u{ab}{rest}\u{bb} in passwords"), "find", Hit::Find(rest)));
            }
            "sound" => {
                for (word, on) in [("on", true), ("off", false)] {
                    if arg.first().map_or(true, |a| word.starts_with(a)) {
                        let hint = if self.settings.sound == on { "now" } else { "" };
                        rows.push(row_of(&format!("Sound {word}"), hint, Hit::Sound(on)));
                    }
                }
            }
            "volume" | "vol" => {
                let now = (self.settings.volume * 100.0).round() as u32;
                match arg.first().and_then(|a| a.trim_end_matches('%').parse::<u32>().ok()) {
                    Some(n) => rows.push(row_of(&format!("Volume {}%", n.min(100)), "", Hit::Volume(n.min(100)))),
                    None => {
                        for n in [30, 50, 70, 85, 100] {
                            rows.push(row_of(&format!("Volume {n}%"), if n == now { "now" } else { "" }, Hit::Volume(n)));
                        }
                    }
                }
            }
            "autolock" | "lock-after" => {
                let now = self.autolock_now();
                match arg.first().and_then(|a| Self::parse_autolock(a)) {
                    Some(n) => rows.push(row_of(&format!("Auto-lock {}", Self::autolock_label(n)), "", Hit::Autolock(n))),
                    None => {
                        for (n, l) in Self::AUTOLOCK {
                            rows.push(row_of(&format!("Auto-lock {l}"), if n == now { "now" } else { "" }, Hit::Autolock(n)));
                        }
                    }
                }
            }
            "theme" => {
                let q = arg.join(" ");
                for n in self.theme_names() {
                    if q.is_empty() || n.to_lowercase().contains(&q) {
                        let hint = if self.settings.theme.eq_ignore_ascii_case(&n) { "now" } else { "" };
                        rows.push(row_of(&format!("Theme {n}"), hint, Hit::Theme(n)));
                    }
                }
            }
            "party" | "rave" | "house" | "chaos" => {
                rows.push(row_of("Party  (any key leaves)", "120 BPM", Hit::Party));
            }
            "sort" => {
                use elba_app::settings::Sort;
                for m in [Sort::Name, Sort::Changed, Sort::Created] {
                    if arg.first().map_or(true, |a| m.name().starts_with(a)) {
                        let hint = if self.settings.sort == m { "now" } else { "" };
                        rows.push(row_of(&format!("Sort passwords by {}", m.name()), hint, Hit::SortBy(m)));
                    }
                }
            }
            "splash" => {
                use elba_app::settings::Splash;
                for m in [Splash::Full, Splash::Short, Splash::Off] {
                    if arg.first().map_or(true, |a| m.name().starts_with(a)) {
                        let hint = if self.settings.splash == m { "now" } else { "" };
                        rows.push(row_of(&format!("Splash {}", m.name()), hint, Hit::SplashMode(m)));
                    }
                }
            }
            _ => {}
        }

        let actions = [
            ("New password", "\u{2318}N", "new", Hit::NewPassword),
            ("New note", "", "note", Hit::NewNote),
            ("Go to passwords", "\u{2318}1", "passwords", Hit::GoPasswords),
            ("Go to notes", "\u{2318}2", "notes", Hit::GoNotes),
            ("Go to files", "\u{2318}3", "files", Hit::GoFiles),
            ("Go to audit", "\u{2318}4", "audit", Hit::GoAudit),
            ("Settings and themes", "\u{2318},", "settings", Hit::Settings),
            ("Lock", "\u{2318}L", "lock", Hit::Lock),
        ];
        for (label, hint, word, hit) in actions {
            if lower.is_empty() || verb == word || label.to_lowercase().contains(&lower) {
                rows.push(row_of(label, hint, hit));
            }
        }

        if !lower.is_empty() {
            let mut notes: Vec<_> = self.items.iter().filter(|i| i.kind == ItemKind::Note).cloned().collect();
            entries::order_notes(&mut notes);
            let mut found = Vec::new();
            for i in self.items.iter().filter(|i| i.kind == ItemKind::Credential && entries::matches(i, q)) {
                found.push(row_of(&i.name, "password", Hit::Entry(i.id)));
            }
            for i in notes.iter().filter(|i| entries::matches(i, q)) {
                found.push(row_of(&i.name, "note", Hit::Note(i.id)));
            }
            rows.extend(found);
        }
        rows.truncate(if verb == "theme" { 16 } else { MAX_HITS });
        rows
    }

    pub(super) fn palette_toggle(&mut self) {
        if self.screen != Screen::Vault {
            return;
        }
        self.palette = if self.palette.is_some() { None } else { Some(Palette { query: String::new(), sel: 0 }) };
        self.focus_pending = true;
    }

    pub(super) fn palette_move(&mut self, d: i32) {
        let n = self.palette.as_ref().map_or(0, |p| self.palette_rows(&p.query).len());
        if let Some(p) = &mut self.palette {
            if n > 0 {
                p.sel = (p.sel as i32 + d).rem_euclid(n as i32) as usize;
            }
        }
    }

    pub(super) fn palette_query(&mut self, q: String) {
        if let Some(p) = &mut self.palette {
            p.query = q;
            p.sel = 0;
        }
    }

    /// Run the highlighted row (or row `i` when clicked).
    pub(super) fn palette_run(&mut self, i: Option<usize>) -> Task<Message> {
        let Some(p) = self.palette.take() else { return Task::none() };
        let rows = self.palette_rows(&p.query);
        let Some(row) = rows.into_iter().nth(i.unwrap_or(p.sel)) else { return Task::none() };
        match row.hit {
            Hit::NewPassword => {
                self.switch_section(Section::Passwords);
                return self.update(Message::NewEntry);
            }
            Hit::NewNote => {
                self.switch_section(Section::Notes);
                self.new_note();
            }
            Hit::GoPasswords => self.switch_section(Section::Passwords),
            Hit::GoNotes => self.switch_section(Section::Notes),
            Hit::GoFiles => self.switch_section(Section::Files),
            Hit::GoAudit => self.switch_section(Section::Audit),
            Hit::Lock => return self.update(Message::LockNow),
            Hit::Settings => {
                self.settings_open = true;
                return Task::none();
            }
            Hit::Party => {
                self.party_start();
                return Task::none();
            }
            Hit::Sound(on) => self.set_sound(on),
            Hit::Volume(n) => self.set_volume(n),
            Hit::Autolock(n) => self.set_autolock(n),
            Hit::Theme(n) => self.set_theme(&n),
            Hit::SortBy(m) => {
                self.set_sort(m);
                self.switch_section(Section::Passwords);
            }
            Hit::SplashMode(m) => self.set_splash(m),
            Hit::Generate(n) => {
                let pw = generator::generate(n, Charset::default());
                match self.guard.copy(self.clip.as_mut(), &pw, Instant::now()) {
                    Ok(()) => self.say(Kind::Ok, format!("New password copied. It leaves the clipboard in {CLIP_SECS} s. It is not saved anywhere.")),
                    Err(e) => self.say(Kind::Err, format!("Cannot copy: {e}")),
                }
            }
            Hit::Find(q) => {
                self.switch_section(Section::Passwords);
                self.search = q;
            }
            Hit::Entry(id) => {
                self.switch_section(Section::Passwords);
                return self.update(Message::Select(id));
            }
            Hit::Note(id) => {
                self.switch_section(Section::Notes);
                self.open_note(id);
            }
        }
        self.focus_pending = true;
        Task::none()
    }

    /// The box drawn over the vault.
    pub(super) fn palette_view<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        let Some(p) = &self.palette else { return base };
        let input = text_input("Type a command, or search  (new, note, gen 24, find x, theme, sort, volume, autolock, lock)", &p.query)
            .id(FieldId::new("palette"))
            .on_input(Message::PaletteQuery)
            .size(16)
            .padding([10, 12])
            .style(|_, status| {
                let focused = matches!(status, text_input::Status::Focused { .. });
                text_input::Style {
                    background: theme::surface().into(),
                    border: Border { color: if focused { blue() } else { theme::line() }, width: 1.0, radius: 0.0.into() },
                    icon: a3(),
                    placeholder: theme::mix(bg(), a3(), 0.6),
                    value: a4(),
                    selection: blue(),
                }
            });
        let mut list = column![].spacing(1);
        let rows = self.palette_rows(&p.query);
        if rows.is_empty() {
            list = list.push(text("Nothing found.").size(14).color(a3()));
        }
        for (i, r) in rows.iter().enumerate() {
            let on = i == p.sel;
            list = list.push(
                button(row![
                    text(r.label.clone()).size(15).color(if on { a4() } else { a1() }),
                    container(text("")).width(Length::Fill),
                    text(r.hint.clone()).size(12).color(if on { theme::mix(blue(), a4(), 0.6) } else { a3() }),
                ])
                .width(Length::Fill)
                .padding([7, 12])
                .on_press(Message::PaletteRun(i))
                .style(move |_, status| {
                    let hover = matches!(status, button::Status::Hovered);
                    button::Style {
                        background: if on { Some(blue().into()) } else if hover { Some(theme::surface().into()) } else { None },
                        text_color: a4(),
                        border: Border::default(),
                        ..Default::default()
                    }
                }),
            );
        }
        let panel = container(column![row![text("ELBA/CMD ~E").size(12).color(lav())], input, list].spacing(8))
            .padding(14)
            .width(Length::Fixed(620.0))
            .style(|_| container::Style {
                background: Some(bg().into()),
                border: Border { color: mint(), width: 1.0, radius: 0.0.into() },
                ..Default::default()
            });
        let overlay = mouse_area(
            container(opaque(panel))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .padding(iced::Padding { top: 90.0, ..Default::default() })
                .style(|_| container::Style { background: Some(iced::Color { a: 0.55, ..bg() }.into()), ..Default::default() }),
        )
        .on_press(Message::PaletteClose);
        iced::widget::stack![base, overlay].into()
    }
}
