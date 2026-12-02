//! Drawing of the password section: list, details, history, the edit form, delete confirmation.
use super::draft::{Draft, DraftEdit, GenKind, GenSet};
use super::{Elba, Message, Mode, CLIP_SECS};
use crate::secret_input::secret_input;
use crate::theme::{self, A1, A3, A4, BG, BLUE, ERR, LAV, MINT};
use elba_app::entries;
use elba_app::totp;
use elba_core::items::{Credential, HISTORY_MAX};
use iced::widget::Id as FieldId;
use iced::widget::{button, column, container, row, scrollable, text, text_editor, text_input};
use iced::{Alignment, Border, Color, Element, Length};

const MASK: &str = "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}";
const LABEL_W: f32 = 96.0;
/// Keep in step with `HISTORY_MAX` (a test checks it).
const HISTORY_TITLE: &str = "PASSWORD HISTORY  last 5";

fn dim() -> Color {
    theme::mix(BG, A3, 0.6)
}

fn input_style(status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: theme::surface().into(),
        border: Border { color: if focused { BLUE } else { theme::line() }, width: 1.0, radius: 0.0.into() },
        icon: A3,
        placeholder: dim(),
        value: A4,
        selection: BLUE,
    }
}

impl Elba {
    pub(super) fn view_vault(&self) -> Element<'_, Message> {
        let sidebar = column![
            self.section_label("01", "PASSWORDS"),
            text("notes/   soon").size(14).color(dim()),
            text("files/   soon").size(14).color(dim()),
            container(text("")).height(Length::Fill),
            self.action("New entry  \u{2318}N", Message::NewEntry, true),
            self.action("Lock  \u{2318}L", Message::LockNow, false),
        ]
        .spacing(10)
        .width(Length::Fixed(176.0))
        .height(Length::Fill);

        let search = text_input("Search  \u{2318}F", &self.search)
            .id(FieldId::new("search"))
            .on_input(Message::Search)
            .size(15)
            .padding([6, 8])
            .style(|_, status| input_style(status));

        let mut list = column![].spacing(2);
        let mut shown = 0;
        for it in self.items.iter().filter(|i| entries::matches(i, &self.search)) {
            shown += 1;
            let selected = self.selected == Some(it.id);
            let id = it.id;
            let fav = entries::is_favorite(&it.tags);
            let tags = entries::user_tags(&it.tags).iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ");
            let name_color = if selected { A4 } else { A1 };
            let mut label = column![row![
                text(if fav { "\u{2605} " } else { "  " }).size(15).color(if selected { A4 } else { MINT }),
                text(it.name.clone()).size(15).color(name_color)
            ]];
            if !tags.is_empty() {
                label = label.push(text(format!("  {tags}")).size(12).color(if selected { theme::mix(BLUE, A4, 0.6) } else { A3 }));
            }
            list = list.push(
                button(label)
                    .width(Length::Fill)
                    .padding([6, 10])
                    .on_press(Message::Select(id))
                    .style(move |_, status| {
                        let hover = matches!(status, button::Status::Hovered);
                        button::Style {
                            background: if selected { Some(BLUE.into()) } else if hover { Some(theme::surface().into()) } else { None },
                            text_color: A4,
                            border: Border::default(),
                            ..Default::default()
                        }
                    }),
            );
        }
        if self.items.is_empty() {
            list = list.push(text("No passwords yet. \u{2318}N adds one.").size(14).color(A3));
        } else if shown == 0 {
            list = list.push(text("Nothing matches.").size(14).color(A3));
        }
        let middle = column![self.section_label("", "SERVICES"), search, scrollable(list).height(Length::Fill)]
            .spacing(10)
            .width(Length::Fixed(310.0))
            .height(Length::Fill);

        let right: Element<Message> = match &self.mode {
            Mode::View => self.detail_view(),
            Mode::Edit(d) => self.edit_view(d),
            Mode::ConfirmDelete => self.confirm_delete_view(),
        };
        row![
            container(sidebar).padding(20),
            container(middle).padding([20, 10]),
            container(right).padding(20).width(Length::Fill),
        ]
        .height(Length::Fill)
        .into()
    }

    fn confirm_delete_view(&self) -> Element<'_, Message> {
        let name = self.detail.as_ref().map(|c| c.service.clone()).unwrap_or_default();
        column![
            text("ELBA/DELETE").size(18).color(ERR),
            text(format!("Delete \u{ab}{name}\u{bb}?")).size(20).color(A4),
            text("The entry and its password history are removed from the vault. This cannot be undone.").size(14).color(A3),
            row![
                button(text("Delete").size(15).color(A4)).padding([8, 20]).on_press(Message::ConfirmDelete).style(|_, status| {
                    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: Some(if hover { theme::mix(ERR, A4, 0.12) } else { ERR }.into()),
                        text_color: A4,
                        border: Border { color: ERR, width: 1.0, radius: 0.0.into() },
                        ..Default::default()
                    }
                }),
                self.action("Cancel  Esc", Message::CancelEdit, false),
            ]
            .spacing(12),
        ]
        .spacing(14)
        .into()
    }

    fn chip<'a>(&self, label: &'a str, on: bool, msg: Message) -> Element<'a, Message> {
        button(text(label).size(13).color(A4))
            .padding([4, 10])
            .on_press(msg)
            .style(move |_, status| {
                let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if on { Some(BLUE.into()) } else if hover { Some(theme::surface().into()) } else { None },
                    text_color: A4,
                    border: Border { color: if on { BLUE } else { theme::line() }, width: 1.0, radius: 0.0.into() },
                    ..Default::default()
                }
            })
            .into()
    }

    pub(super) fn detail_view(&self) -> Element<'_, Message> {
        let Some(c) = &self.detail else {
            return column![self.section_label("", "DETAILS"), text("Select a service.").size(14).color(A3)].spacing(10).into();
        };
        let revealed = self.reveal_until.is_some();
        let field = |label: &str, value: String| -> Element<'_, Message> {
            row![text(format!("{label:<10}")).size(15).color(A3), text(value).size(15).color(A4)].spacing(8).into()
        };
        let tags = self
            .selected
            .and_then(|id| self.items.iter().find(|i| i.id == id))
            .map(|i| entries::user_tags(&i.tags))
            .unwrap_or_default();
        let fav = c.favorite;
        let mut col = column![
            row![
                text(if fav { "\u{2605} " } else { "" }).size(26).color(MINT),
                text(c.service.clone()).size(26).color(A4)
            ],
            container(text("")).height(Length::Fixed(6.0)),
            field("Login", c.login.clone()),
            field("Password", if revealed { c.password.clone() } else { MASK.to_string() }),
        ]
        .spacing(8);
        if !c.url.is_empty() {
            col = col.push(field("URL", c.url.clone()));
        }
        if !tags.is_empty() {
            col = col.push(field("Tags", tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ")));
        }
        for f in &c.fields {
            let v = if f.hidden && !revealed { MASK.to_string() } else { f.value.clone() };
            let name: String = f.name.chars().take(10).collect();
            col = col.push(field(&name, v));
        }
        if let Some(t) = &c.totp {
            col = col.push(self.code_row(t));
        }
        if !c.notes.is_empty() {
            col = col.push(field("Notes", c.notes.clone()));
        }
        col = col.push(container(text("")).height(Length::Fixed(10.0)));
        col = col.push(
            row![
                self.action(if revealed { "Hide" } else { "Reveal 10 s" }, Message::Reveal, false),
                self.action("Copy password", Message::CopyPassword, true),
                self.action("Copy login", Message::CopyLogin, false),
            ]
            .spacing(10),
        );
        if c.totp.is_some() {
            col = col.push(self.action("Copy code  \u{2318}\u{21E7}O", Message::CopyCode, true));
        }
        col = col.push(
            row![self.action("Edit", Message::EditEntry, false), self.action("Delete  \u{2318}\u{232b}", Message::AskDelete, false)]
                .spacing(10),
        );
        col = col.push(
            text(if c.totp.is_some() {
                "\u{2318}\u{21E7}C password   \u{2318}\u{21E7}L login   \u{2318}\u{21E7}O code"
            } else {
                "\u{2318}\u{21E7}C copy password    \u{2318}\u{21E7}L copy login"
            })
            .size(13)
            .color(A3),
        );
        col = col.push(text(format!("What you copy leaves the clipboard after {CLIP_SECS} s.")).size(13).color(A3));
        col = col.push(container(text("")).height(Length::Fixed(6.0)));
        col = col.push(self.history_view(c));
        scrollable(container(col).padding(iced::Padding { right: 18.0, ..Default::default() })).into()
    }

    /// "2FA  123 456  23 s" and a bar that runs down with the seconds.
    fn code_row<'a>(&self, t: &elba_core::items::Totp) -> Element<'a, Message> {
        let unix = (self.clock)();
        let left = totp::seconds_left(t, unix);
        let period = t.period.max(1);
        let code = totp::grouped(&totp::code(t, unix));
        const BAR: u32 = 24;
        let on = ((left * BAR + period - 1) / period).min(BAR) as usize;
        let urgent = left <= 5;
        let bar = format!("{}{}", "\u{2588}".repeat(on), "\u{2591}".repeat(BAR as usize - on));
        column![
            row![
                text(format!("{:<10}", "2FA")).size(15).color(A3),
                text(code).size(24).color(if urgent { ERR } else { MINT }),
                text(format!("  {left} s")).size(14).color(if urgent { ERR } else { A3 }),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            row![text(format!("{:<10}", "")).size(15), text(bar).size(12).color(if urgent { ERR } else { theme::mix(BG, MINT, 0.5) })].spacing(8),
        ]
        .spacing(2)
        .into()
    }

    fn history_view<'a>(&'a self, c: &'a Credential) -> Element<'a, Message> {
        let mut col = column![self.section_label("", HISTORY_TITLE)].spacing(6);
        if c.history.is_empty() {
            col = col.push(text("No earlier passwords. When this one changes, the old one is kept here.").size(13).color(A3));
        }
        for (i, h) in c.history.iter().enumerate().take(HISTORY_MAX) {
            let shown = matches!(self.hist_shown, Some((n, until)) if n == i && until > std::time::Instant::now());
            let when = elba_platform::time::local(h.replaced).format();
            col = col.push(
                row![
                    text(when).size(13).color(A3),
                    container(text(if shown { h.password.clone() } else { MASK.to_string() }).size(14).color(A4)).width(Length::Fill),
                    self.chip(if shown { "Hide" } else { "Show" }, false, Message::ShowHistory(i)),
                    self.chip("Copy", false, Message::CopyHistory(i)),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
        }
        col.into()
    }

    fn form_row<'a>(&self, label: &'a str, input: Element<'a, Message>) -> Element<'a, Message> {
        row![container(text(label).size(15).color(A1)).width(Length::Fixed(LABEL_W)), input]
            .spacing(12)
            .align_y(Alignment::Center)
            .into()
    }

    fn line_input<'a>(&self, placeholder: &'a str, value: &'a str, id: &'static str, f: fn(String) -> DraftEdit) -> Element<'a, Message> {
        text_input(placeholder, value)
            .id(FieldId::new(id))
            .on_input(move |s| Message::Draft(f(s)))
            .on_submit(Message::SaveEntry)
            .size(15)
            .padding([6, 8])
            .width(Length::Fill)
            .style(|_, status| input_style(status))
            .into()
    }

    /// The one-time-code box of the edit form: paste a key or link, or drop a QR picture.
    fn totp_box<'a>(&self, d: &'a Draft) -> Element<'a, Message> {
        let stored = d.base.totp.is_some() && !d.totp_remove;
        let input = text_input("key or otpauth:// link", &d.totp_input)
            .id(FieldId::new("f_totp"))
            .on_input(|s| Message::Draft(DraftEdit::Totp(s)))
            .on_submit(Message::SaveEntry)
            .secure(true)
            .size(14)
            .padding([6, 8])
            .width(Length::Fill)
            .style(|_, status| input_style(status));
        let mut top = row![input].spacing(8).align_y(Alignment::Center);
        if stored || d.totp_new.is_some() {
            top = top.push(self.chip("remove", false, Message::Draft(DraftEdit::TotpRemove)));
        }
        let note: Element<'a, Message> = match d.totp_check() {
            Some(Ok(p)) => text(format!("\u{2713} {} {}", p.issuer, p.account).trim_end().to_string()).size(12).color(MINT).into(),
            Some(Err(e)) => text(e).size(12).color(ERR).into(),
            None if d.totp_new.is_some() => text("\u{2713} taken from the picture").size(12).color(MINT).into(),
            None if stored => text("\u{2713} set. Paste a new key to replace it.").size(12).color(MINT).into(),
            None if d.totp_remove => text("Will be removed when you save.").size(12).color(A3).into(),
            None => text("Or drop a QR screenshot (PNG) on this window.").size(12).color(A3).into(),
        };
        column![top, note].spacing(4).width(Length::Fill).into()
    }

    pub(super) fn edit_view<'a>(&'a self, d: &'a Draft) -> Element<'a, Message> {
        let g = d.gen;
        let title = if d.id.is_some() { "ELBA/EDIT-ENTRY" } else { "ELBA/NEW-ENTRY" };

        let password = row![
            secret_input(!d.password.is_empty(), |e| Message::Draft(DraftEdit::Password(e)))
                .id(FieldId::new("f_pw"))
                .on_submit(Message::SaveEntry)
                .width(Length::Fixed(180.0)),
            self.action("Generate", Message::Draft(DraftEdit::Generate), true),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        // Two short rows rather than one long one: the pane is narrow, and a row wider than
        // the pane would push the whole form out of view.
        let mut gen_row = row![
            self.chip("Password", g.kind == GenKind::Password, Message::Draft(DraftEdit::GenKind(GenKind::Password))),
            self.chip("Phrase", g.kind == GenKind::Phrase, Message::Draft(DraftEdit::GenKind(GenKind::Phrase))),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let mut gen_row2 = row![].spacing(6).align_y(Alignment::Center);
        match g.kind {
            GenKind::Password => {
                gen_row = gen_row
                    .push(self.chip("\u{2212}", false, Message::Draft(DraftEdit::GenLen(-1))))
                    .push(text(format!("{} chars", g.len)).size(13).color(A1))
                    .push(self.chip("+", false, Message::Draft(DraftEdit::GenLen(1))));
                gen_row2 = gen_row2
                    .push(self.chip("a-z", g.cs.lower, Message::Draft(DraftEdit::GenSet(GenSet::Lower))))
                    .push(self.chip("A-Z", g.cs.upper, Message::Draft(DraftEdit::GenSet(GenSet::Upper))))
                    .push(self.chip("0-9", g.cs.digits, Message::Draft(DraftEdit::GenSet(GenSet::Digits))))
                    .push(self.chip("#?!", g.cs.symbols, Message::Draft(DraftEdit::GenSet(GenSet::Symbols))));
            }
            GenKind::Phrase => {
                gen_row = gen_row
                    .push(self.chip("\u{2212}", false, Message::Draft(DraftEdit::GenWords(-1))))
                    .push(text(format!("{} words", g.words)).size(13).color(A1))
                    .push(self.chip("+", false, Message::Draft(DraftEdit::GenWords(1))));
                gen_row2 = gen_row2.push(self.chip("Capitalize", g.capitalize, Message::Draft(DraftEdit::GenCapitalize)));
            }
        }
        gen_row2 = gen_row2.push(text(format!("\u{2248} {:.0} bits", g.bits())).size(13).color(A3));

        let mut form = column![
            text(title).size(18).color(LAV),
            self.form_row("Service", self.line_input("GitHub", &d.service, "f_service", DraftEdit::Service)),
            self.form_row("Login", self.line_input("name or e-mail", &d.login, "f_login", DraftEdit::Login)),
            self.form_row("Password", password.into()),
            self.form_row("", gen_row.into()),
            self.form_row("", gen_row2.into()),
        ]
        .spacing(10);
        if let Some(p) = &d.shown {
            form = form.push(self.form_row(
                "",
                row![text(p.as_str()).size(15).color(MINT), text("  shown for 10 s").size(12).color(A3)].into(),
            ));
        }
        form = form
            .push(self.form_row("URL", self.line_input("https://", &d.url, "f_url", DraftEdit::Url)))
            .push(self.form_row("Tags", self.line_input("work, mail", &d.tags, "f_tags", DraftEdit::Tags)))
            .push(self.form_row(
                "Favorite",
                self.chip(if d.favorite { "\u{2605} on" } else { "\u{2606} off" }, d.favorite, Message::Draft(DraftEdit::ToggleFavorite)),
            ))
            .push(self.form_row("2FA", self.totp_box(d)))
            .push(self.form_row(
                "Notes",
                text_editor(&d.notes)
                    .on_action(|a| Message::Draft(DraftEdit::Notes(a)))
                    .height(Length::Fixed(84.0))
                    .size(14)
                    .padding(8)
                    .style(|_, status| {
                        let focused = matches!(status, text_editor::Status::Focused { .. });
                        text_editor::Style {
                            background: theme::surface().into(),
                            border: Border { color: if focused { BLUE } else { theme::line() }, width: 1.0, radius: 0.0.into() },
                            placeholder: dim(),
                            value: A4,
                            selection: BLUE,
                        }
                    })
                    .into(),
            ));
        for (i, f) in d.fields.iter().enumerate() {
            let name = text_input("name", &f.name)
                .on_input(move |s| Message::Draft(DraftEdit::FieldName(i, s)))
                .size(14)
                .padding([6, 8])
                .width(Length::FillPortion(2))
                .style(|_, status| input_style(status));
            let value = text_input("value", &f.value)
                .on_input(move |s| Message::Draft(DraftEdit::FieldValue(i, s)))
                .secure(f.hidden)
                .size(14)
                .padding([6, 8])
                .width(Length::FillPortion(3))
                .style(|_, status| input_style(status));
            form = form.push(
                row![
                    container(text(if i == 0 { "Fields" } else { "" }).size(15).color(A1)).width(Length::Fixed(LABEL_W)),
                    name,
                    value,
                    self.chip("hide", f.hidden, Message::Draft(DraftEdit::FieldHidden(i))),
                    self.chip("\u{d7}", false, Message::Draft(DraftEdit::RemoveField(i))),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        form = form.push(self.form_row("", self.chip("+ Add field", false, Message::Draft(DraftEdit::AddField))));
        form = form.push(container(text("")).height(Length::Fixed(6.0)));
        form = form.push(
            row![self.action("Save  \u{2318}S", Message::SaveEntry, true), self.action("Cancel  Esc", Message::CancelEdit, false)]
                .spacing(12),
        );
        form = form.push(
            text("A changed password moves to the history (the last 5 are kept). Hidden fields are masked in the details.")
                .size(12)
                .color(A3),
        );
        // Room on the right for the scroll bar.
        scrollable(container(form).padding(iced::Padding { right: 18.0, ..Default::default() })).into()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_history_title_names_the_real_limit() {
        assert!(super::HISTORY_TITLE.ends_with(&format!("last {}", elba_core::items::HISTORY_MAX)));
    }
}
