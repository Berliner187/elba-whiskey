//! The hidden show (`party` in the palette): a looping animation with a house track that is
//! synthesised in memory while the first picture is already on the screen. Any key or click
//! leaves. Nothing is saved; the sound stops with the show.
use super::{Elba, Kind, Message, Screen};
use crate::theme::{self, a1, a3, a4, bg, blue, lav, mint};
use elba_app::party::{self, Tone};
use iced::Element;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// What runs while the show is on.
pub struct Party {
    /// Real time of the start; a key pressed in the first moments (the release of the Enter
    /// that started it) does not end it.
    pub(super) started: Instant,
    /// When the music began, and so the picture: with no sound it is the start.
    clock: Arc<Mutex<Option<Instant>>>,
    _audio: Option<Audio>,
}

struct Audio {
    cancelled: Arc<AtomicBool>,
    handle: Arc<Mutex<Option<elba_platform::audio::Loop>>>,
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if let Ok(mut h) = self.handle.lock() {
            h.take(); // dropping the handle stops the loop
        }
    }
}

impl Party {
    /// Seconds into the loop, or None while the track is still being made.
    pub fn t(&self, now: Instant) -> Option<f32> {
        let at = (*self.clock.lock().ok()?)?;
        Some(now.saturating_duration_since(at).as_secs_f32())
    }
}

fn color(t: Tone) -> iced::Color {
    match t {
        Tone::Bg => bg(),
        Tone::Dim => theme::mix(a3(), bg(), 0.35),
        Tone::Text => a1(),
        Tone::White => a4(),
        Tone::Mint => mint(),
        Tone::Lav => lav(),
        Tone::Blue => blue(),
        Tone::Mix(k) => theme::mix(a4(), mint(), k),
    }
}

impl Elba {
    pub fn party_running(&self) -> bool {
        self.party.is_some()
    }

    pub(super) fn party_start(&mut self) {
        if self.screen != Screen::Vault {
            return;
        }
        let now = Instant::now();
        self.now = now;
        let clock: Arc<Mutex<Option<Instant>>> = Arc::default();
        let mut audio = None;
        if self.sink.is_some() && self.settings.sound {
            let cancelled = Arc::new(AtomicBool::new(false));
            let handle: Arc<Mutex<Option<elba_platform::audio::Loop>>> = Arc::default();
            let (c, h, k, volume) = (cancelled.clone(), handle.clone(), clock.clone(), self.settings.volume);
            let _ = std::thread::Builder::new().name("elba-party".into()).spawn(move || {
                let samples = elba_sound::party::render(volume);
                if c.load(Ordering::Relaxed) {
                    return;
                }
                let lp = elba_platform::audio::play_loop(samples, elba_sound::RATE);
                if let Ok(mut slot) = h.lock() {
                    *slot = Some(lp);
                }
                if let Ok(mut at) = k.lock() {
                    *at = Some(Instant::now());
                }
                if c.load(Ordering::Relaxed) {
                    if let Ok(mut slot) = h.lock() {
                        slot.take();
                    }
                }
            });
            audio = Some(Audio { cancelled, handle });
        } else {
            // No sound: the picture starts at once.
            if let Ok(mut at) = clock.lock() {
                *at = Some(now);
            }
        }
        self.party = Some(Party { started: now, clock, _audio: audio });
        self.say(Kind::Info, "Party. Any key leaves.");
    }

    pub(super) fn party_stop(&mut self) {
        if self.party.take().is_some() {
            self.say(Kind::Info, "Party over.");
        }
    }

    /// Tests: the show is running and what it draws at `t` seconds.
    pub fn party_text(&self, t: f32) -> String {
        party::frame(t, self.year()).iter().map(|r| r.iter().map(|c| c.0).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    fn year(&self) -> i32 {
        elba_platform::time::local((self.clock)() as i64).year
    }

    pub(super) fn party_view(&self) -> Element<'_, Message> {
        let Some(p) = &self.party else { return self.centered(iced::widget::text("").into()) };
        let frame = match p.t(self.now) {
            Some(t) => party::frame(t, self.year()),
            None => {
                // The track is being made: the frame at t = 0, so there is no black flash.
                party::frame(0.0, self.year())
            }
        };
        let painted: Vec<Vec<(char, iced::Color)>> = frame.into_iter().map(|r| r.into_iter().map(|(ch, t)| (ch, color(t))).collect()).collect();
        self.centered(self.art_view(painted))
    }
}
