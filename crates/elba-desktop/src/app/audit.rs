//! The audit section: weak, repeated and old passwords, with a jump to each entry.
//! Everything is computed on the vault thread; the report holds names, never passwords.
use super::{Elba, Kind, Message, Purpose, Section};
use crate::theme::{self, a1, a3, a4, blue, err, mint};
use elba_app::audit::Report;
use elba_app::Command;
use elba_core::ItemId;
use iced::widget::{button, column, container, row, scrollable, text};
use iced::{Border, Element, Length};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditTab {
    Weak,
    Repeated,
    Duplicates,
    Old,
}

impl Elba {
    pub fn audit_report(&self) -> Option<&Report> {
        self.audit.as_ref()
    }

    pub fn audit_tab(&self) -> AuditTab {
        self.audit_tab
    }

    /// Ask for a fresh report (on entering the section).
    pub(super) fn audit_request(&mut self) {
        self.audit = None;
        self.send(Command::Audit { old_days: self.settings.old_days }, Purpose::Audit);
    }

    pub(super) fn audit_got(&mut self, r: Report) {
        let n = r.problems();
        self.audit = Some(r);
        let quiet = std::mem::take(&mut self.audit_quiet);
        if self.section == Section::Audit && !quiet {
            self.say(Kind::Info, if n == 0 { "Nothing to fix.".to_string() } else { if n == 1 { "1 thing to look at.".to_string() } else { format!("{n} things to look at.") } });
        }
    }

    /// The user said yes: merge the group that was asked about into its newest entry.
    pub(super) fn merge_do(&mut self) {
        let Some(g) = self.merge_ask.and_then(|i| self.audit.as_ref().and_then(|r| r.duplicates.get(i)).cloned()) else {
            self.merge_ask = None;
            return;
        };
        let keep = g.members[0].0;
        let remove: Vec<ItemId> = g.members.iter().skip(1).map(|m| m.0).collect();
        let n = g.members.len();
        self.send(Command::Merge { keep, remove }, Purpose::Merge(n));
    }

    pub(super) fn audit_set_tab(&mut self, t: AuditTab) {
        self.audit_tab = t;
        self.merge_ask = None;
    }

    /// Jump from a finding to the entry itself.
    pub(super) fn audit_open(&mut self, id: ItemId) {
        self.switch_section(Section::Passwords);
        let _ = self.update(Message::Select(id));
    }

    pub(super) fn audit_middle(&self) -> Element<'_, Message> {
        let mut col = column![self.section_label("", "AUDIT")].spacing(10).width(Length::Fixed(310.0)).height(Length::Fill);
        let Some(r) = &self.audit else {
            return col.push(text("Checking...").size(14).color(a3())).into();
        };
        col = col.push(text(format!("{} passwords checked", r.checked)).size(14).color(a1()));
        let tab = |label: &str, n: usize, t: AuditTab| -> Element<'_, Message> {
            let on = self.audit_tab == t;
            let colr = if n == 0 { mint() } else { err() };
            button(row![text(label.to_string()).size(15).color(if on { a4() } else { a1() }), container(text("")).width(Length::Fill), text(n.to_string()).size(15).color(if on { a4() } else { colr })])
                .width(Length::Fill)
                .padding([8, 10])
                .on_press(Message::AuditTab(t))
                .style(move |_, status| {
                    let hover = matches!(status, button::Status::Hovered);
                    button::Style {
                        background: if on { Some(blue().into()) } else if hover { Some(theme::surface().into()) } else { None },
                        text_color: a4(),
                        border: Border::default(),
                        ..Default::default()
                    }
                })
                .into()
        };
        col = col.push(tab("Weak", r.weak.len(), AuditTab::Weak));
        col = col.push(tab("Repeated", r.repeated.iter().map(|g| g.members.len()).sum(), AuditTab::Repeated));
        col = col.push(tab("Duplicates", r.duplicates.iter().map(|g| g.members.len()).sum(), AuditTab::Duplicates));
        col = col.push(tab("Old", r.old.len(), AuditTab::Old));
        col = col.push(container(text("")).height(Length::Fill));
        col = col.push(
            text(format!(
                "Strength is an estimate. Old means not changed for {} days. Whether a password has leaked cannot be checked: Elba never goes online.",
                self.settings.old_days
            ))
            .size(12)
            .color(a3()),
        );
        col.into()
    }

    pub(super) fn audit_pane(&self) -> Element<'_, Message> {
        let Some(r) = &self.audit else {
            return column![self.section_label("", "DETAILS")].into();
        };
        let (title, hint) = match self.audit_tab {
            AuditTab::Weak => ("WEAK", "Easy to guess. Change these first: open one, then Edit and Generate."),
            AuditTab::Repeated => ("REPEATED", "The same password on several services: one leak opens them all."),
            AuditTab::Duplicates => ("DUPLICATES", "One account saved more than once: the same site, login and password. Merge keeps the newest entry and moves everything useful from the others into it."),
            AuditTab::Old => ("OLD", "Not changed for a long time."),
        };
        let mut list = column![].spacing(2);
        let link = |id: ItemId, name: &str, detail: &str| -> Element<'_, Message> {
            button(row![text(name.to_string()).size(15).color(a1()), container(text("")).width(Length::Fill), text(detail.to_string()).size(12).color(a3())])
                .width(Length::Fill)
                .padding([7, 10])
                .on_press(Message::AuditOpen(id))
                .style(|_, status| {
                    let hover = matches!(status, button::Status::Hovered);
                    button::Style { background: if hover { Some(theme::surface().into()) } else { None }, text_color: a4(), border: Border::default(), ..Default::default() }
                })
                .into()
        };
        let mut empty = true;
        match self.audit_tab {
            AuditTab::Weak => {
                for f in &r.weak {
                    empty = false;
                    list = list.push(link(f.id, &f.name, &f.detail));
                }
            }
            AuditTab::Old => {
                for f in &r.old {
                    empty = false;
                    let on = self.day(f.when);
                    list = list.push(link(f.id, &f.name, &format!("{}  \u{b7}  {on}", f.detail)));
                }
            }
            AuditTab::Duplicates => {
                for (i, g) in r.duplicates.iter().enumerate() {
                    empty = false;
                    list = list.push(text(format!("Saved {} times", g.members.len())).size(13).color(mint()));
                    for (id, name) in &g.members {
                        list = list.push(link(*id, name, ""));
                    }
                    if self.merge_ask == Some(i) {
                        let keep = &g.members[0].1;
                        list = list.push(text(format!("Merge {} entries into \u{ab}{keep}\u{bb}? The others are deleted; their old passwords, notes, fields and tags move into it. This cannot be undone.", g.members.len())).size(13).color(a4()));
                        list = list.push(row![self.action("Merge", Message::MergeDo, true), self.action("Cancel", Message::MergeCancel, false)].spacing(10));
                    } else {
                        list = list.push(self.action(format!("Merge into \u{ab}{}\u{bb}", g.members[0].1), Message::MergeAsk(i), false));
                    }
                    list = list.push(text("").size(8));
                }
            }
            AuditTab::Repeated => {
                for g in &r.repeated {
                    empty = false;
                    list = list.push(text(format!("Same password on {} services", g.members.len())).size(13).color(mint()));
                    for (id, name) in &g.members {
                        list = list.push(link(*id, name, ""));
                    }
                    list = list.push(text("").size(8));
                }
            }
        }
        if empty {
            list = list.push(text("Nothing here.").size(15).color(mint()));
        }
        column![self.section_label("", title), text(hint).size(14).color(a3()), scrollable(list).height(Length::Fill)].spacing(10).height(Length::Fill).into()
    }
}
