//! The password list: one row per site (several accounts fold into it), with titles between
//! the rows. Only the drawing changes; every entry is still its own entry in the vault.
use super::{Elba, Message};
use crate::theme::{self, a1, a3, a4, blue, mint};
use elba_app::group::{self, Line};
use elba_app::{entries, settings::Sort};
use elba_core::{ItemId, ItemInfo, ItemKind};
use iced::widget::{button, column, container, row, text};
use iced::{Border, Element, Length};

impl Elba {
    /// The seconds the local time is east of UTC now.
    fn tz_offset(&self, now: i64) -> i64 {
        let l = elba_platform::time::local(now);
        let u = elba_platform::time::utc(now);
        let mut d = (l.hour * 60 + l.minute) as i64 - (u.hour * 60 + u.minute) as i64;
        if d > 12 * 60 {
            d -= 1440;
        } else if d < -12 * 60 {
            d += 1440;
        }
        d * 60
    }

    fn now_secs(&self) -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
    }

    /// The entries the search lets through, as the grouping wants them.
    fn list_entries(&self) -> Vec<group::Entry> {
        self.items
            .iter()
            .filter(|i| i.kind == ItemKind::Credential && entries::matches(i, &self.search))
            .map(|i| group::Entry {
                id: i.id,
                name: i.name.clone(),
                key: self.sites.get(&i.id).map(|s| s.key.clone()).unwrap_or_else(|| group::site_key("", &i.name)),
                favorite: entries::is_favorite(&i.tags),
                created: i.created,
                modified: i.modified,
            })
            .collect()
    }

    fn list_lines(&self) -> Vec<Line> {
        let now = self.now_secs();
        group::layout(&self.list_entries(), self.settings.sort, self.settings.group, self.settings.segments, now, self.tz_offset(now))
    }

    /// Tests: the list as text. `# TITLE`, `name`, `site (n)` for a folded site and `  name`
    /// for its entries when it is open.
    pub fn list_text(&self) -> Vec<String> {
        let mut out = Vec::new();
        for l in self.list_lines() {
            match l {
                Line::Header(h) => out.push(format!("# {h}")),
                Line::Single(id) => out.push(self.name_of(id)),
                Line::Group { key, members } => {
                    out.push(format!("{key} ({})", members.len()));
                    if self.group_open(&key, &members) {
                        out.extend(members.iter().map(|id| format!("  {}", self.name_of(*id))));
                    }
                }
            }
        }
        out
    }

    fn name_of(&self, id: ItemId) -> String {
        self.items.iter().find(|i| i.id == id).map(|i| i.name.clone()).unwrap_or_default()
    }

    /// A site is open when the user opened it, when the open entry is in it, or while searching.
    fn group_open(&self, key: &str, members: &[ItemId]) -> bool {
        !self.search.trim().is_empty() || self.expanded.contains(key) || self.selected.map_or(false, |s| members.contains(&s))
    }

    pub(super) fn toggle_group(&mut self, key: String) {
        if !self.expanded.remove(&key) {
            self.expanded.insert(key);
        }
    }

    fn info(&self, id: ItemId) -> Option<&ItemInfo> {
        self.items.iter().find(|i| i.id == id)
    }

    /// One entry. `indent`: it sits inside an open site, and shows its login.
    fn entry_row(&self, id: ItemId, indent: bool) -> Option<Element<'_, Message>> {
        let it = self.info(id)?;
        let selected = self.selected == Some(id);
        let fav = entries::is_favorite(&it.tags);
        let tags = entries::user_tags(&it.tags).iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ");
        let name_color = if selected { a4() } else { a1() };
        let mark = if indent { "    " } else if fav { "\u{2605} " } else { "  " };
        let mut label = column![row![
            text(mark).size(15).color(if selected { a4() } else { mint() }),
            text(it.name.clone()).size(15).color(name_color)
        ]];
        let date: String = match self.settings.sort {
            Sort::Name => String::new(),
            Sort::Changed => self.day(it.modified),
            Sort::Created => self.day(it.created),
        };
        let login = if indent { self.sites.get(&id).map(|s| s.login.clone()).unwrap_or_default() } else { String::new() };
        let sub = [login, date, tags].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ");
        if !sub.is_empty() {
            let pad = if indent { "      " } else { "  " };
            label = label.push(text(format!("{pad}{sub}")).size(12).color(if selected { theme::mix(blue(), a4(), 0.6) } else { a3() }));
        }
        Some(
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
                })
                .into(),
        )
    }

    fn group_row(&self, key: &str, members: &[ItemId]) -> Element<'_, Message> {
        let open = self.group_open(key, members);
        let has_sel = self.selected.map_or(false, |s| members.contains(&s));
        button(row![
            text(if open { "\u{25BE} " } else { "\u{25B8} " }).size(15).color(mint()),
            text(key.to_string()).size(15).color(a1()),
            container(text("")).width(Length::Fill),
            text(format!("{} accounts", members.len())).size(12).color(a3()),
        ])
        .width(Length::Fill)
        .padding([6, 10])
        .on_press(Message::GroupToggle(key.to_string()))
        .style(move |_, status| {
            let hover = matches!(status, button::Status::Hovered);
            button::Style {
                background: if hover { Some(theme::surface().into()) } else if has_sel { Some(theme::mix(theme::bg(), blue(), 0.25).into()) } else { None },
                text_color: a4(),
                border: Border::default(),
                ..Default::default()
            }
        })
        .into()
    }

    pub(super) fn password_list(&self) -> Element<'_, Message> {
        let mut list = column![].spacing(2);
        let lines = self.list_lines();
        for l in lines {
            match l {
                Line::Header(h) => {
                    list = list.push(container(text(h).size(11).color(a3())).padding(iced::Padding { top: 8.0, right: 10.0, bottom: 2.0, left: 10.0 }));
                }
                Line::Single(id) => {
                    if let Some(r) = self.entry_row(id, false) {
                        list = list.push(r);
                    }
                }
                Line::Group { key, members } => {
                    list = list.push(self.group_row(&key, &members));
                    if self.group_open(&key, &members) {
                        for id in members {
                            if let Some(r) = self.entry_row(id, true) {
                                list = list.push(r);
                            }
                        }
                    }
                }
            }
        }
        if !self.items.iter().any(|i| i.kind == ItemKind::Credential) {
            list = list.push(text("No passwords yet. \u{2318}N adds one.").size(14).color(a3()));
        } else if self.list_entries().is_empty() {
            list = list.push(text("Nothing matches.").size(14).color(a3()));
        }
        iced::widget::scrollable(list).height(Length::Fill).into()
    }
}
