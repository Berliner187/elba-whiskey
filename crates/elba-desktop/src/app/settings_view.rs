//! The settings panel (`⌘,`): theme, sound, volume, splash, list order. Everything here is also
//! reachable from the palette (`theme`, `sound`, `volume`, `splash`, `sort`).
use super::{Elba, Kind, Message};
use crate::theme::{self, a1, a3, a4, bg, blue, lav, mint};
use elba_app::settings::{Sort, Splash};
use iced::widget::{button, column, container, mouse_area, opaque, row, scrollable, text};
use iced::{Border, Element, Length};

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

    pub(crate) fn set_sort(&mut self, m: Sort) {
        let mut st = self.settings.clone();
        st.sort = m;
        self.set_settings(st);
        self.resort();
        self.say(Kind::Ok, format!("Passwords are sorted by {}.", m.name()));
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
                text("THEME").size(12).color(a3()),
                scrollable(themes).height(Length::Fixed(210.0)),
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
                text("Own themes: *.theme files in the \"themes\" folder next to the vault.").size(12).color(a3()),
            ]
            .spacing(10),
        )
        .padding(16)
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
                .padding(iced::Padding { top: 50.0, ..Default::default() })
                .style(|_| container::Style { background: Some(iced::Color { a: 0.55, ..bg() }.into()), ..Default::default() }),
        )
        .on_press(Message::SettingsToggle);
        iced::widget::stack![base, overlay].into()
    }
}
