//! The settings panel (`⌘,`): theme, sound, volume, splash, list order. Everything here is also
//! reachable from the palette (`theme`, `sound`, `volume`, `splash`, `sort`).
use super::{Elba, Kind, Message};
use crate::theme::{self, a1, a3, a4, bg, blue, lav, mint};
use elba_app::settings::{DateFormat, Sort, Splash};
use elba_app::{Command};
use iced::widget::{button, column, container, mouse_area, opaque, row, scrollable, text};
use iced::{Border, Element, Length};

const SITE: &str = "https://berliner187.github.io";
const PROMO: &str = "https://berliner187.github.io/works/programming/elba/about";

impl Elba {
    pub fn settings_open(&self) -> bool {
        self.settings_open
    }

    pub(super) fn settings_toggle(&mut self) {
        if self.screen == super::Screen::Vault {
            self.settings_open = !self.settings_open;
            self.palette = None;
        }
    }

    pub(crate) fn set_sound(&mut self, on: bool) {
        let mut st = self.settings.clone();
        st.sound = on;
        self.set_settings(st);
        if on {
            self.beep(elba_sound::Event::Done);
        }
        self.say(Kind::Ok, if on { "Sound is on." } else { "Sound is off." });
    }

    pub(crate) fn set_volume(&mut self, n: u32) {
        let mut st = self.settings.clone();
        st.volume = n.min(100) as f32 / 100.0;
        st.sound = n > 0;
        self.set_settings(st);
        self.beep(elba_sound::Event::Done);
        self.say(Kind::Ok, format!("Volume {}%.", n.min(100)));
    }

    pub(crate) fn set_splash(&mut self, m: Splash) {
        let mut st = self.settings.clone();
        st.splash = m;
        self.set_settings(st);
        let note = match m {
            Splash::Full => "Splash: the logo is drawn at full pace.",
            Splash::Short => "Splash: a quick logo. The first start always plays the whole intro.",
            Splash::Off => "Splash is off.",
        };
        self.say(Kind::Ok, note);
    }

    pub(crate) fn set_group(&mut self, on: bool) {
        let mut st = self.settings.clone();
        st.group = on;
        self.set_settings(st);
        self.say(Kind::Ok, if on { "Accounts of one site are folded into one row." } else { "Every entry has its own row." });
    }

    pub(crate) fn set_segments(&mut self, on: bool) {
        let mut st = self.settings.clone();
        st.segments = on;
        self.set_settings(st);
        self.say(Kind::Ok, if on { "The list has titles." } else { "The list has no titles." });
    }

    pub(crate) fn set_sort(&mut self, m: Sort) {
        let mut st = self.settings.clone();
        st.sort = m;
        self.set_settings(st);
        self.resort();
        self.say(Kind::Ok, format!("Passwords are sorted by {}.", m.name()));
    }

    /// The idle times offered, in seconds (0 = never), with their labels.
    pub(crate) const AUTOLOCK: [(u32, &'static str); 6] =
        [(60, "1 min"), (300, "5 min"), (600, "10 min"), (1800, "30 min"), (3600, "1 hour"), (0, "Never")];

    /// What the user typed: `5`, `5m`, `90s`, `2h`, `never`. Fifteen seconds to a day.
    pub(crate) fn parse_autolock(w: &str) -> Option<u32> {
        let w = w.trim().to_lowercase();
        if matches!(w.as_str(), "never" | "off" | "0") {
            return Some(0);
        }
        let (num, mult) = if let Some(n) = w.strip_suffix('h') {
            (n, 3600)
        } else if let Some(n) = w.strip_suffix('s') {
            (n, 1)
        } else {
            (w.strip_suffix("min").or_else(|| w.strip_suffix('m')).unwrap_or(&w), 60)
        };
        let secs = num.trim().parse::<u32>().ok()?.checked_mul(mult)?;
        (15..=86_400).contains(&secs).then_some(secs)
    }

    pub(crate) fn autolock_label(secs: u32) -> String {
        Self::AUTOLOCK.iter().find(|(s, _)| *s == secs).map(|(_, l)| l.to_string()).unwrap_or_else(|| format!("{secs} s"))
    }

    /// What is in force now (the engine starts with 5 minutes).
    pub(crate) fn autolock_now(&self) -> u32 {
        self.settings.autolock.unwrap_or(300)
    }

    pub(crate) fn set_autolock(&mut self, secs: u32) {
        let mut st = self.settings.clone();
        st.autolock = Some(secs);
        self.set_settings(st);
        self.engine.send(Command::SetAutoLock(secs));
        let note = if secs == 0 {
            "Auto-lock is off: the vault stays open until you lock it. It still locks when the computer sleeps or the screen locks.".to_string()
        } else {
            let label = Self::autolock_label(secs);
            format!("The vault locks after {label} without activity.")
        };
        self.say(if secs == 0 { Kind::Info } else { Kind::Ok }, note);
    }

    /// Seconds on the clipboard, seconds on screen, days until old: the offered values.
    pub(crate) const CLIP_CHOICES: [(u32, &'static str); 4] = [(10, "10 s"), (20, "20 s"), (30, "30 s"), (60, "1 min")];
    pub(crate) const REVEAL_CHOICES: [(u32, &'static str); 4] = [(5, "5 s"), (10, "10 s"), (30, "30 s"), (60, "1 min")];
    pub(crate) const OLD_CHOICES: [(u32, &'static str); 3] = [(180, "180 days"), (365, "365 days"), (730, "730 days")];

    pub(crate) fn set_clip(&mut self, secs: u32) {
        let mut st = self.settings.clone();
        st.clip_secs = secs.clamp(5, 300);
        self.set_settings(st);
        self.say(Kind::Ok, format!("A copied secret leaves the clipboard after {} s.", secs.clamp(5, 300)));
    }

    pub(crate) fn set_reveal(&mut self, secs: u32) {
        let mut st = self.settings.clone();
        st.reveal_secs = secs.clamp(3, 300);
        self.set_settings(st);
        self.say(Kind::Ok, format!("A shown password hides itself after {} s.", secs.clamp(3, 300)));
    }

    pub(crate) fn set_dates(&mut self, f: DateFormat) {
        let mut st = self.settings.clone();
        st.dates = f;
        self.set_settings(st);
        let now = self.day((self.clock)() as i64);
        self.say(Kind::Ok, format!("Dates look like this: {now}."));
    }

    pub(crate) fn set_old_days(&mut self, days: u32) {
        let mut st = self.settings.clone();
        st.old_days = days.clamp(30, 3650);
        self.set_settings(st);
        if self.section == super::Section::Audit {
            self.audit_request();
        }
        self.say(Kind::Ok, format!("The audit calls a password old after {} days.", days.clamp(30, 3650)));
    }

    /// A link of the About block.
    pub(super) fn open_link(&mut self, url: &'static str) {
        if (self.url_launcher)(url) {
            self.say(Kind::Ok, "Opened in the browser.");
        } else {
            self.say(Kind::Err, "Could not start the browser.");
        }
    }

    fn link<'a>(&self, label: &'a str, url: &'static str) -> Element<'a, Message> {
        button(text(label).size(13).color(blue()))
            .padding([2, 0])
            .on_press(Message::LinkOpen(url))
            .style(|_, status| button::Style {
                background: None,
                text_color: if matches!(status, button::Status::Hovered | button::Status::Pressed) { a4() } else { blue() },
                ..Default::default()
            })
            .into()
    }

    fn setting_row<'a>(&self, label: &'a str, chips: Vec<Element<'a, Message>>) -> Element<'a, Message> {
        let mut r = row![container(text(label).size(14).color(a3())).width(Length::Fixed(90.0))].spacing(8).align_y(iced::Alignment::Center);
        for c in chips {
            r = r.push(c);
        }
        r.into()
    }

    /// The box drawn over the vault.
    pub(super) fn settings_view<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        if !self.settings_open {
            return base;
        }
        let st = &self.settings;
        let on = |b: bool| b;
        let mut themes = column![].spacing(2);
        for name in self.theme_names() {
            let sel = name.eq_ignore_ascii_case(&st.theme);
            let pal = self.theme_palette(&name);
            let mut sw = row![].spacing(2);
            if let Some(p) = pal {
                for c in [p.bg, p.a1, p.a3, p.mint, p.lav, p.blue] {
                    sw = sw.push(container(text("")).width(Length::Fixed(16.0)).height(Length::Fixed(14.0)).style(move |_| container::Style {
                        background: Some(c.into()),
                        border: Border { color: theme::line(), width: 1.0, radius: 0.0.into() },
                        ..Default::default()
                    }));
                }
            }
            let n = name.clone();
            themes = themes.push(
                button(row![text(if sel { "\u{25B6} " } else { "  " }).size(14).color(mint()), text(name).size(15).color(if sel { a4() } else { a1() }), container(text("")).width(Length::Fill), sw].spacing(6).align_y(iced::Alignment::Center))
                    .width(Length::Fill)
                    .padding([4, 10])
                    .on_press(Message::ThemeSet(n))
                    .style(move |_, status| {
                        let hover = matches!(status, button::Status::Hovered);
                        button::Style {
                            background: if sel { Some(blue().into()) } else if hover { Some(theme::surface().into()) } else { None },
                            text_color: a4(),
                            border: Border::default(),
                            ..Default::default()
                        }
                    }),
            );
        }
        let vol = (st.volume * 100.0).round() as u32;
        let panel = container(
            column![
                text("ELBA/SETTINGS ~E").size(12).color(lav()),
                scrollable(column![
                text("THEME").size(12).color(a3()),
                scrollable(themes).height(Length::Fixed(120.0)),
                self.setting_row("Sound", vec![self.chip("On", on(st.sound), Message::SoundSet(true)), self.chip("Off", !st.sound, Message::SoundSet(false))]),
                self.setting_row(
                    "Volume",
                    [30u32, 50, 70, 85, 100].into_iter().map(|n| self.chip(format!("{n}%"), st.sound && vol == n, Message::VolumeSet(n))).collect()
                ),
                self.setting_row(
                    "Splash",
                    [Splash::Full, Splash::Short, Splash::Off].into_iter().map(|m| self.chip(m.name(), st.splash == m, Message::SplashSet(m))).collect()
                ),
                self.setting_row(
                    "Sort",
                    [Sort::Name, Sort::Changed, Sort::Created].into_iter().map(|m| self.chip(m.name(), st.sort == m, Message::SortSet(m))).collect()
                ),
                self.setting_row("Fold sites", vec![self.chip("On", st.group, Message::GroupSet(true)), self.chip("Off", !st.group, Message::GroupSet(false))]),
                self.setting_row("Titles", vec![self.chip("On", st.segments, Message::SegmentsSet(true)), self.chip("Off", !st.segments, Message::SegmentsSet(false))]),
                self.setting_row(
                    "Auto-lock",
                    Self::AUTOLOCK.iter().map(|&(n, l)| self.chip(l, self.autolock_now() == n, Message::AutolockSet(n))).collect()
                ),
                self.setting_row(
                    "Clipboard",
                    Self::CLIP_CHOICES.iter().map(|&(n, l)| self.chip(l, st.clip_secs == n, Message::ClipSet(n))).collect()
                ),
                self.setting_row(
                    "Show pw",
                    Self::REVEAL_CHOICES.iter().map(|&(n, l)| self.chip(l, st.reveal_secs == n, Message::RevealSet(n))).collect()
                ),
                self.setting_row(
                    "Dates",
                    [DateFormat::Iso, DateFormat::Long].into_iter().map(|f| self.chip(f.name(), st.dates == f, Message::DatesSet(f))).collect()
                ),
                self.setting_row(
                    "Old after",
                    Self::OLD_CHOICES.iter().map(|&(n, l)| self.chip(l, st.old_days == n, Message::OldDaysSet(n))).collect()
                ),
                text("Own themes: *.theme files in the \"themes\" folder next to the vault.").size(12).color(a3()),
                container(text("")).height(Length::Fixed(1.0)).width(Length::Fill).style(|_| container::Style { background: Some(theme::line().into()), ..Default::default() }),
                text("ELBA/ABOUT ~E").size(12).color(lav()),
                text("Elba keeps your passwords, notes and files in one encrypted file on this computer. It has no network code at all.").size(13).color(a1()),
                text(concat!("Elba ", env!("CARGO_PKG_VERSION"))).size(13).color(a4()),
                text("Design & Dev by Kozak  \u{b7}  since 2021").size(13).color(a4()),
                row![self.link("berliner187.github.io", SITE), text("  \u{b7}  ").size(13).color(a3()), self.link("About Elba", PROMO)].align_y(iced::Alignment::Center),
                ]
                .spacing(10)
                .padding(iced::Padding { right: 14.0, ..Default::default() }))
                .height(Length::Fill),
            ]
            .spacing(10),
        )
        .padding(16)
        .height(Length::Fill)
        .width(Length::Fixed(560.0))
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
                .padding(iced::Padding { top: 40.0, bottom: 40.0, ..Default::default() })
                .style(|_| container::Style { background: Some(iced::Color { a: 0.55, ..bg() }.into()), ..Default::default() }),
        )
        .on_press(Message::SettingsToggle);
        iced::widget::stack![base, overlay].into()
    }
}
