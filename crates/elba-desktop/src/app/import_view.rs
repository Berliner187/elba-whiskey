//! Drawing of the import wizard (right pane of the passwords section).
use super::import::{FORMATS, SLOTS};
use super::{Elba, Message};
use crate::theme::{self, a1, a3, a4, blue, err, mint};
use elba_app::import::{Dup, Format};
use iced::widget::{column, container, row, scrollable, text};
use iced::{Element, Length};

impl Elba {
    pub(super) fn import_view(&self) -> Element<'_, Message> {
        let Some(w) = self.wizard.as_ref() else {
            return column![self.section_label("", "IMPORT"), text("Reading...").size(14).color(a3())].spacing(10).into();
        };
        let file = w.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut col = column![
            text("ELBA/IMPORT").size(18).color(mint()),
            text(file).size(14).color(a3()),
            row![
                text("Format").size(14).color(a3()),
                self.chip(w.format.name(), false, Message::ImportFormat),
                text(if FORMATS.contains(&w.format) { "click to change" } else { "" }).size(12).color(a3()),
            ]
            .spacing(10)
            .align_y(iced::Alignment::Center),
        ]
        .spacing(10);

        if w.format == Format::Generic {
            col = col.push(text("Which column holds what:").size(13).color(a3()));
            for (i, name) in SLOTS.iter().enumerate() {
                let label = match w.slot_value(i) {
                    Some(c) => w.table.header.get(c).cloned().unwrap_or_default(),
                    None => "(none)".to_string(),
                };
                col = col.push(
                    row![container(text(*name).size(13).color(a1())).width(Length::Fixed(90.0)), self.chip(label, w.slot_value(i).is_some(), Message::ImportMap(i))]
                        .spacing(8)
                        .align_y(iced::Alignment::Center),
                );
            }
        }

        let dups = w.dups();
        let mut summary = format!("{} entries, {} to import", w.cands.len(), w.to_add());
        if dups > 0 {
            summary.push_str(&format!(", {dups} already there"));
        }
        if w.skipped > 0 {
            summary.push_str(&format!(", {} rows skipped", w.skipped));
        }
        col = col.push(text(summary).size(15).color(a4()));
        if w.totp_bad > 0 {
            col = col.push(text(format!("{} one-time codes could not be read; those entries are imported without one.", w.totp_bad)).size(12).color(err()));
        }

        let mut list = column![].spacing(2);
        for c in w.cands.iter().take(40) {
            let flag = match c.dup {
                Dup::No => "",
                Dup::InVault => "  in vault",
                Dup::InFile => "  repeated",
            };
            let dim = c.dup != Dup::No && !w.include_dups;
            let colr = if dim { a3() } else { a1() };
            list = list.push(
                row![
                    container(text(c.cred.service.clone()).size(14).color(colr)).width(Length::Fixed(190.0)),
                    container(text(c.cred.login.clone()).size(14).color(colr)).width(Length::Fixed(190.0)),
                    text(if c.cred.password.is_empty() { "" } else { "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}" }).size(14).color(a3()),
                    text(flag).size(12).color(err()),
                ]
                .spacing(8),
            );
        }
        if w.cands.len() > 40 {
            list = list.push(text(format!("... and {} more", w.cands.len() - 40)).size(12).color(a3()));
        }
        if w.cands.is_empty() {
            list = list.push(text("Nothing usable in this file. Try another format above.").size(14).color(err()));
        }
        col = col.push(
            container(scrollable(list).height(Length::Fill))
                .padding(10)
                .height(Length::Fill)
                .width(Length::Fill)
                .style(|_| container::Style {
                    background: Some(theme::surface().into()),
                    border: iced::Border { color: theme::line(), width: 1.0, radius: 0.0.into() },
                    ..Default::default()
                }),
        );

        let mut opts = row![self.chip(
            if w.include_dups { "Import duplicates too: on" } else { "Import duplicates too: off" },
            w.include_dups,
            Message::ImportDups
        )]
        .spacing(8);
        opts = opts.push(self.chip(
            if w.remove_original { "Delete the file afterwards: on" } else { "Delete the file afterwards: off" },
            w.remove_original,
            Message::ImportRemove,
        ));
        col = col.push(opts);
        col = col.push(
            text(if w.remove_original {
                "The file is overwritten, then deleted. On an SSD or APFS the old bytes may survive; this is not a secure wipe."
            } else {
                "The CSV holds every password in the clear. Delete it after the import."
            })
            .size(12)
            .color(a3()),
        );
        col = col.push(
            row![
                self.action(format!("Import {}", w.to_add()), Message::ImportRun, true),
                self.action("Cancel  Esc", Message::CancelEdit, false)
            ]
            .spacing(12),
        );
        let _ = blue();
        col.height(Length::Fill).into()
    }
}
