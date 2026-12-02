//! Drawing of the sidebar and the notes section: list, editor, footer.
use super::{Elba, Message, Section};
use crate::md_highlight::{self, MdHighlighter};
use crate::theme::{self, a1, a3, a4, bg, blue, err, lav, mint};
use elba_app::entries;
use elba_core::ItemKind;
use iced::widget::text_editor::{self, Binding};
use iced::widget::Id as FieldId;
use iced::widget::{button, column, container, row, scrollable, text, text_editor as editor_widget, text_input};
use iced::{Alignment, Border, Element, Length};

fn dim() -> iced::Color {
    theme::mix(bg(), a3(), 0.6)
}

fn input_style(status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: theme::surface().into(),
        border: Border { color: if focused { blue() } else { theme::line() }, width: 1.0, radius: 0.0.into() },
        icon: a3(),
        placeholder: dim(),
        value: a4(),
        selection: blue(),
    }
}

impl Elba {
    /// Left column: the sections, then New and Lock.
    pub(super) fn sidebar(&self) -> Element<'_, Message> {
        let new_label = match self.section {
            Section::Notes => "New note  \u{2318}N",
            Section::Files => "Add files  \u{2318}N",
            Section::Audit => "Lock  \u{2318}L",
            Section::Passwords => "New entry  \u{2318}N",
        };
        column![
            self.nav_item("01", "PASSWORDS", self.section == Section::Passwords, Message::Section(Section::Passwords)),
            self.nav_item("02", "NOTES", self.section == Section::Notes, Message::Section(Section::Notes)),
            self.nav_item("03", "FILES", self.section == Section::Files, Message::Section(Section::Files)),
            self.nav_item("04", "AUDIT", self.section == Section::Audit, Message::Section(Section::Audit)),
            self.nav_item("05", "SETTINGS", self.settings_open, Message::SettingsToggle),
            container(text("")).height(Length::Fill),
            if self.section == Section::Audit { container(text("")).height(Length::Fixed(0.0)).into() } else { self.action(new_label, Message::NewEntry, true) },
            self.action("Lock  \u{2318}L", Message::LockNow, false),
        ]
        .spacing(10)
        .width(Length::Fixed(176.0))
        .height(Length::Fill)
        .into()
    }

    fn nav_item<'a>(&self, n: &'a str, name: &'a str, on: bool, msg: Message) -> Element<'a, Message> {
        button(row![text(n).size(13).color(lav()), text(name).size(13).color(if on { a4() } else { a3() })].spacing(12))
            .width(Length::Fill)
            .padding([6, 8])
            .on_press(msg)
            .style(move |_, status| {
                let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if on { Some(theme::surface().into()) } else if hover { Some(theme::mix(bg(), a3(), 0.04).into()) } else { None },
                    text_color: a4(),
                    border: Border { color: if on { blue() } else { iced::Color::TRANSPARENT }, width: if on { 1.0 } else { 0.0 }, radius: 0.0.into() },
                    ..Default::default()
                }
            })
            .into()
    }

    /// Middle column of the notes section: search and the list.
    pub(super) fn notes_middle(&self) -> Element<'_, Message> {
        let search = text_input("Search  \u{2318}F", &self.search)
            .id(FieldId::new("search"))
            .on_input(Message::Search)
            .size(15)
            .padding([6, 8])
            .style(|_, status| input_style(status));
        let mut notes: Vec<_> = self.items.iter().filter(|i| i.kind == ItemKind::Note).cloned().collect();
        entries::order_notes(&mut notes);
        let mut list = column![].spacing(2);
        let mut shown = 0;
        let open = self.note.as_ref().and_then(|n| n.id).or(self.selected);
        for it in notes.iter().filter(|i| entries::matches(i, &self.search)) {
            shown += 1;
            let selected = open == Some(it.id);
            let id = it.id;
            let pinned = entries::is_pinned(&it.tags);
            let date: String = elba_platform::time::local(it.modified).format().chars().take(10).collect();
            let tags = entries::user_tags(&it.tags).iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ");
            let sub = if tags.is_empty() { date } else { format!("{date}  {tags}") };
            let label = column![
                row![
                    text(if pinned { "\u{25B2} " } else { "  " }).size(14).color(if selected { a4() } else { mint() }),
                    text(it.name.clone()).size(15).color(if selected { a4() } else { a1() })
                ],
                text(format!("  {sub}")).size(12).color(if selected { theme::mix(blue(), a4(), 0.6) } else { a3() }),
            ];
            list = list.push(
                button(label)
                    .width(Length::Fill)
                    .padding([6, 10])
                    .on_press(Message::Select(id))
                    .style(move |_, status| {
                        let hover = matches!(status, button::Status::Hovered);
                        button::Style {
                            background: if selected { Some(blue().into()) } else if hover { Some(theme::surface().into()) } else { None },
                            text_color: a4(),
                            border: Border::default(),
                            ..Default::default()
                        }
                    }),
            );
        }
        if notes.is_empty() {
            list = list.push(text("No notes yet. \u{2318}N writes one.").size(14).color(a3()));
        } else if shown == 0 {
            list = list.push(text("Nothing matches.").size(14).color(a3()));
        }
        column![self.section_label("", "NOTES"), search, scrollable(list).height(Length::Fill)]
            .spacing(10)
            .width(Length::Fixed(310.0))
            .height(Length::Fill)
            .into()
    }

    /// Right pane of the notes section: the editor.
    pub(super) fn notes_pane(&self) -> Element<'_, Message> {
        if self.note_confirm_delete {
            let name = self.note.as_ref().map(|n| elba_app::markdown::title_of(&n.text()).unwrap_or_default()).unwrap_or_default();
            return column![
                text("ELBA/DELETE").size(18).color(err()),
                text(format!("Delete \u{ab}{name}\u{bb}?")).size(20).color(a4()),
                text("The note is removed from the vault. This cannot be undone.").size(14).color(a3()),
                row![
                    button(text("Delete").size(15).color(a4())).padding([8, 20]).on_press(Message::ConfirmDelete).style(|_, status| {
                        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                        button::Style {
                            background: Some(if hover { theme::mix(err(), a4(), 0.12) } else { err() }.into()),
                            text_color: a4(),
                            border: Border { color: err(), width: 1.0, radius: 0.0.into() },
                            ..Default::default()
                        }
                    }),
                    self.action("Cancel  Esc", Message::CancelEdit, false),
                ]
                .spacing(12),
            ]
            .spacing(14)
            .into();
        }
        let Some(n) = &self.note else {
            let msg = if self.selected.is_some() { "Opening..." } else { "Select a note, or \u{2318}N for a new one." };
            return column![self.section_label("", "NOTE"), text(msg).size(14).color(a3())].spacing(10).into();
        };

        let tags = text_input("tags: work, ideas", &n.tags)
            .id(FieldId::new("note_tags"))
            .on_input(Message::NoteTags)
            .size(14)
            .padding([6, 8])
            .width(Length::Fill)
            .style(|_, status| input_style(status));
        let top = row![
            tags,
            self.chip(if n.pinned { "\u{25B2} pinned" } else { "\u{25B3} pin" }, n.pinned, Message::NotePin),
            self.chip("Delete  \u{2318}\u{232b}", false, Message::AskDelete),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let editor = editor_widget(&n.content)
            .id(FieldId::new("note"))
            .placeholder("Start typing. The first line is the title.")
            .on_action(Message::NoteEdit)
            .key_binding(|kp| {
                use iced::keyboard::{key::Named, Key};
                if matches!(kp.status, text_editor::Status::Focused { .. }) && matches!(kp.key.as_ref(), Key::Named(Named::Enter)) {
                    return Some(if kp.modifiers.command() {
                        Binding::Custom(Message::NoteCheck)
                    } else if kp.modifiers.shift() {
                        Binding::Enter
                    } else {
                        Binding::Custom(Message::NoteEnter)
                    });
                }
                Binding::from_key_press(kp)
            })
            .highlight_with::<MdHighlighter>(md_highlight::Settings, md_highlight::format)
            .height(Length::Fill)
            .size(15)
            .padding(12)
            .style(|_, status| {
                let focused = matches!(status, text_editor::Status::Focused { .. });
                text_editor::Style {
                    background: theme::surface().into(),
                    border: Border { color: if focused { blue() } else { theme::line() }, width: 1.0, radius: 0.0.into() },
                    placeholder: dim(),
                    value: a1(),
                    selection: blue(),
                }
            });

        let (words, chars) = n.counts();
        let state = if n.dirty() || n.inflight > 0 { "saving..." } else { "saved" };
        let footer = row![
            text(format!("{words} words  {chars} chars")).size(12).color(a3()),
            container(text("")).width(Length::Fill),
            text("\u{2318}\u{23ce} check box   \u{2318}S save now").size(12).color(a3()),
            text(format!("   {state}")).size(12).color(if state == "saved" { mint() } else { a3() }),
        ];
        column![top, editor, footer].spacing(10).height(Length::Fill).into()
    }
}
