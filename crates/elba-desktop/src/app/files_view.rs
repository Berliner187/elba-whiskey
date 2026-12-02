//! Drawing of the files section: the list, the detail pane, the viewer, the progress line.
use super::files::{human, Body, JobKind};
use super::{Elba, Message};
use crate::md_highlight::{self, MdHighlighter};
use crate::theme::{self, a1, a3, a4, bg, blue, err, mint};
use elba_app::view::{self, Kind as Viewable};
use elba_core::ItemKind;
use iced::widget::text_editor;
use iced::widget::Id as FieldId;
use iced::widget::{button, column, container, progress_bar, row, scrollable, text, text_editor as editor_widget, text_input};
use iced::{Alignment, Border, ContentFit, Element, Length};

fn dim() -> iced::Color {
    theme::mix(bg(), a3(), 0.6)
}

impl Elba {
    /// Middle column: search, the list, the option about originals.
    pub(super) fn files_middle(&self) -> Element<'_, Message> {
        let search = text_input("Search  \u{2318}F", &self.search)
            .id(FieldId::new("search"))
            .on_input(Message::Search)
            .size(15)
            .padding([6, 8])
            .style(|_, status| {
                let focused = matches!(status, text_input::Status::Focused { .. });
                text_input::Style {
                    background: theme::surface().into(),
                    border: Border { color: if focused { blue() } else { theme::line() }, width: 1.0, radius: 0.0.into() },
                    icon: a3(),
                    placeholder: dim(),
                    value: a4(),
                    selection: blue(),
                }
            });
        let all = self.items.iter().filter(|i| matches!(i.kind, ItemKind::File | ItemKind::Folder)).count();
        let shown = self.visible_files();
        let mut list = column![].spacing(2);
        for it in &shown {
            let selected = self.selected == Some(it.id);
            let id = it.id;
            let name = if it.kind == ItemKind::Folder { format!("{}/", it.name) } else { it.name.clone() };
            let date: String = elba_platform::time::local(it.modified).format().chars().take(10).collect();
            let label = column![
                text(name).size(15).color(if selected { a4() } else { a1() }),
                text(format!("{}  {}", human(it.size), date)).size(12).color(if selected { theme::mix(blue(), a4(), 0.6) } else { a3() }),
            ];
            list = list.push(button(label).width(Length::Fill).padding([6, 10]).on_press(Message::Select(id)).style(move |_, status| {
                let hover = matches!(status, button::Status::Hovered);
                button::Style {
                    background: if selected { Some(blue().into()) } else if hover { Some(theme::surface().into()) } else { None },
                    text_color: a4(),
                    border: Border::default(),
                    ..Default::default()
                }
            }));
        }
        if all == 0 {
            list = list.push(text("Nothing here yet. Drop files or folders on this window.").size(14).color(a3()));
        } else if shown.is_empty() {
            list = list.push(text("Nothing matches.").size(14).color(a3()));
        }
        let remove = self.chip(
            if self.files.remove_originals { "Delete originals after import: on" } else { "Delete originals after import: off" },
            self.files.remove_originals,
            Message::FileToggleRemove,
        );
        let mut col = column![self.section_label("", "FILES"), search, scrollable(list).height(Length::Fill), remove];
        if self.files.remove_originals {
            col = col.push(
                text("Originals are overwritten, then deleted. On an SSD or APFS the old bytes may survive; this is not a secure wipe.")
                    .size(12)
                    .color(a3()),
            );
        }
        col.spacing(10).width(Length::Fixed(310.0)).height(Length::Fill).into()
    }

    /// The one line that shows a running job, with its progress and a Cancel.
    fn job_line(&self) -> Option<Element<'_, Message>> {
        let job = self.files.job.as_ref()?;
        let verb = match job.kind {
            JobKind::Import => "Encrypting",
            JobKind::Export => "Exporting",
            JobKind::Read => "Reading",
            JobKind::Open => "Making a RAM copy of",
            JobKind::Sync => "Saving",
        };
        let p = self.engine.progress();
        let bar = progress_bar(0.0..=1.0, if job.kind == JobKind::Read { 0.0 } else { p.fraction() })
            .length(Length::Fill)
            .girth(Length::Fixed(6.0))
            .style(|_| progress_bar::Style {
                background: theme::surface().into(),
                bar: blue().into(),
                border: Border { color: theme::line(), width: 1.0, radius: 0.0.into() },
            });
        let pct = if job.kind == JobKind::Read { String::new() } else { format!("  {:>3.0}%", p.fraction() * 100.0) };
        let queued = self.files.queue.len();
        let more = if queued > 0 { format!("  (+{queued} waiting)") } else { String::new() };
        Some(
            column![
                row![
                    text(format!("{verb} {}{pct}{more}", job.label)).size(14).color(a1()),
                    container(text("")).width(Length::Fill),
                    self.chip("Cancel", false, Message::FileCancel),
                ]
                .align_y(Alignment::Center),
                bar,
            ]
            .spacing(6)
            .into(),
        )
    }

    /// Right pane of the files section.
    pub(super) fn files_pane(&self) -> Element<'_, Message> {
        let mut col = column![].spacing(12).height(Length::Fill);
        if let Some(ram) = &self.files.ram {
            if self.files.job.is_none() {
                col = col.push(
                    column![
                        text(format!("\u{ab}{}\u{bb} is open from a RAM copy.", ram.name)).size(14).color(mint()),
                        text("Edits in the other program are written back when you save and close.").size(12).color(a3()),
                        self.chip("Save and close", true, Message::FileSync),
                    ]
                    .spacing(6),
                );
            }
        }
        if let Some(j) = self.job_line() {
            col = col.push(j);
        }
        let Some(it) = self.selected_file() else {
            return col
                .push(self.section_label("", "FILE"))
                .push(text("Drop files, archives or folders anywhere on this window.").size(15).color(a1()))
                .push(text("They are encrypted as they are read. Select one here to look at it, open it or export it.").size(14).color(a3()))
                .into();
        };
        if self.files.confirm_delete {
            return col
                .push(text("ELBA/DELETE").size(18).color(err()))
                .push(text(format!("Delete \u{ab}{}\u{bb}?", it.name)).size(20).color(a4()))
                .push(text("It is removed from the vault. This cannot be undone.").size(14).color(a3()))
                .push(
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
                )
                .into();
        }
        let folder = it.kind == ItemKind::Folder;
        let kind = if folder { Viewable::Other } else { view::kind_of(&it.name) };
        let date = elba_platform::time::local(it.modified).format();
        let mut actions = row![].spacing(8);
        if kind != Viewable::Other {
            actions = actions.push(self.chip("View", self.files.shown.is_some(), Message::FileView));
        }
        actions = actions
            .push(self.chip("Open", false, Message::FileOpen))
            .push(self.chip("Export", false, Message::FileExport))
            .push(self.chip("Delete  \u{2318}\u{232b}", false, Message::AskDelete));
        col = col
            .push(text(if folder { format!("{}/", it.name) } else { it.name.clone() }).size(20).color(a4()))
            .push(text(format!("{}   {}   {}", if folder { "folder" } else { "file" }, human(it.size), date)).size(13).color(a3()))
            .push(actions);

        match &self.files.shown {
            Some(s) if Some(s.id) == self.selected => {
                col = col.push(self.viewer(&s.body));
            }
            _ => {
                let hint = match kind {
                    Viewable::Other if folder => "View shows nothing for a folder. Open makes a RAM copy; Export writes it to Downloads.",
                    Viewable::Other => "Elba shows text, Markdown and pictures. Open makes a RAM copy for another program; Export writes a plain copy to Downloads.",
                    _ => "View decrypts it into memory only. Nothing is written to disk.",
                };
                col = col.push(text(hint).size(14).color(a3()));
            }
        }
        col.into()
    }

    fn viewer<'a>(&'a self, body: &'a Body) -> Element<'a, Message> {
        match body {
            Body::Refused(why) => text(format!("Cannot show it: {why}.")).size(14).color(err()).into(),
            Body::Picture { handle, note } => column![
                iced::widget::image(handle.clone()).content_fit(ContentFit::Contain).width(Length::Fill).height(Length::Fill),
                text(format!("{note}   held in memory only")).size(12).color(a3()),
            ]
            .spacing(8)
            .height(Length::Fill)
            .into(),
            Body::Text { content, markdown } => {
                let style = |_: &iced::Theme, status: text_editor::Status| {
                    let focused = matches!(status, text_editor::Status::Focused { .. });
                    text_editor::Style {
                        background: theme::surface().into(),
                        border: Border { color: if focused { blue() } else { theme::line() }, width: 1.0, radius: 0.0.into() },
                        placeholder: dim(),
                        value: a1(),
                        selection: blue(),
                    }
                };
                let ed = editor_widget(content).on_action(Message::FileViewAction).height(Length::Fill).size(14).padding(12);
                let ed: Element<Message> = if *markdown {
                    ed.highlight_with::<MdHighlighter>(md_highlight::Settings, md_highlight::format).style(style).into()
                } else {
                    ed.style(style).into()
                };
                column![ed, text("read only   held in memory only").size(12).color(a3())].spacing(8).height(Length::Fill).into()
            }
        }
    }
}
