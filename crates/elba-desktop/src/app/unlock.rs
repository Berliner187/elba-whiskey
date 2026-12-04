//! The terminal show while the vault opens: the key derivation bar runs from 0 to 100 %, then
//! the checks and the entry count line up and the vault appears. The show only paces the wait:
//! the vault is opened by the engine as before, and a key or click skips the end of it.
use super::{Elba, Kind, Message, Screen};
use crate::theme::{a1, lav, mint};
use elba_app::settings::Splash;
use elba_app::{art, UnlockInfo};
use iced::widget::{column, container, text};
use iced::{Element, Length};
use std::time::Instant;

/// Rows of the screen; it always has all of them so the picture does not jump.
const ROWS: usize = 10;

pub struct Unlocking {
    started: Instant,
    /// Seconds after `started` when the engine answered.
    done_at: Option<f32>,
    items: usize,
    /// The opened vault, waiting for the show to end.
    info: Option<UnlockInfo>,
}

impl Elba {
    /// Full pace, or quicker for the short splash.
    fn unlock_speed(&self) -> f32 {
        if self.settings.splash == Splash::Full { 1.0 } else { 2.5 }
    }

    /// The password was sent: start the show (not when the splash is off).
    pub(super) fn unlock_begin(&mut self) {
        if self.settings.splash != Splash::Off {
            self.unlocking = Some(Unlocking { started: Instant::now(), done_at: None, items: 0, info: None });
        }
    }

    /// The engine opened the vault. Without a show the info comes straight back; with one it is
    /// kept until the show ends, and the time this unlock took paces the next one.
    pub(super) fn unlock_done(&mut self, info: UnlockInfo) -> Option<UnlockInfo> {
        let Some(u) = self.unlocking.as_mut() else { return Some(info) };
        let took = u.started.elapsed().as_secs_f32();
        u.done_at = Some(took);
        u.items = info.items.len();
        u.info = Some(info);
        let ms = ((took * 1000.0) as u32).clamp(100, 10_000);
        if ms.abs_diff(self.settings.unlock_ms) > 100 {
            let mut s = self.settings.clone();
            s.unlock_ms = ms;
            self.set_settings(s);
        }
        None
    }

    /// Show over (or skipped): open the vault.
    pub(super) fn unlock_finish(&mut self) {
        if let Some(Unlocking { info: Some(info), .. }) = self.unlocking.take() {
            self.enter_vault(info);
            self.say(Kind::Ok, "Unlocked.");
        }
    }

    /// A key or a click: once the vault is open it ends the show.
    pub(super) fn unlock_skip(&mut self) {
        if self.unlocking.as_ref().map_or(false, |u| u.info.is_some()) {
            self.unlock_finish();
        }
    }

    /// Time check: end the show when its last line has been up for a moment.
    pub(super) fn unlock_poll(&mut self) {
        let over = self.unlocking.as_ref().map_or(false, |u| {
            u.info.is_some() && u.done_at.map_or(false, |d| u.started.elapsed().as_secs_f32() >= d + art::unlock_after(self.unlock_speed()) + 0.3)
        });
        if over {
            self.unlock_finish();
        }
    }

    pub fn unlock_running(&self) -> bool {
        self.unlocking.is_some()
    }

    /// Tests: the lines on the screen now.
    pub fn unlock_text(&self) -> Option<Vec<String>> {
        self.unlocking.as_ref().map(|u| self.unlock_lines(u))
    }

    fn unlock_lines(&self, u: &Unlocking) -> Vec<String> {
        let est = self.settings.unlock_ms as f32 / 1000.0;
        art::unlock_lines(u.started.elapsed().as_secs_f32(), est, u.done_at, u.items, self.unlock_speed())
    }

    pub(super) fn view_unlock(&self) -> Element<'_, Message> {
        let mut lines = self.unlocking.as_ref().map(|u| self.unlock_lines(u)).unwrap_or_default();
        lines.resize(ROWS.max(lines.len()), String::new());
        let mut col = column![].spacing(2);
        for (i, l) in lines.into_iter().enumerate() {
            let color = if i == 0 { lav() } else if l.starts_with('[') || l.starts_with("ACCESS") { mint() } else { a1() };
            col = col.push(text(if l.is_empty() { " ".to_string() } else { l }).size(15).color(color));
        }
        debug_assert!(self.screen == Screen::Login);
        self.centered(container(col).width(Length::Fixed(540.0)).into())
    }
}
