//! The hidden show: a loop of 56 seconds (28 bars at 120 BPM) that goes through the POST
//! screen, HELLO, the ELBA logo, an old DOS terminal, a spectrum, and the credits, forever.
//! The picture is a pure function of the time, so it can be tested and never drifts from the
//! music (`elba_sound::party` has the same length).
use crate::art;

pub const COLS: usize = 100;
pub const ROWS: usize = 30;
pub const BPM: f32 = 120.0;
pub const BEAT: f32 = 60.0 / BPM;
pub const BAR: f32 = 4.0 * BEAT;
pub const BARS: usize = 28;
pub const LOOP_SECS: f32 = BARS as f32 * BAR;
pub const AUTHOR: &str = "Berliner187";

/// How a cell should look; the window picks the colours of the current theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Bg,
    Dim,
    Text,
    White,
    Mint,
    Lav,
    Blue,
    /// From white (0.0) to mint (1.0).
    Mix(f32),
}

pub type Cell = (char, Tone);

struct Canvas {
    cells: Vec<Vec<Cell>>,
}

impl Canvas {
    fn new() -> Canvas {
        Canvas { cells: vec![vec![(' ', Tone::Bg); COLS]; ROWS] }
    }

    fn put(&mut self, x: i32, y: i32, s: &str, tone: Tone) {
        if y < 0 || y >= ROWS as i32 {
            return;
        }
        for (i, ch) in s.chars().enumerate() {
            let xx = x + i as i32;
            if xx >= 0 && xx < COLS as i32 {
                self.cells[y as usize][xx as usize] = (ch, tone);
            }
        }
    }

    fn center(&mut self, y: i32, s: &str, tone: Tone) {
        let w = s.chars().count() as i32;
        self.put((COLS as i32 - w) / 2, y, s, tone);
    }

    /// Blit a laser frame (rows of art cells) with its top-left corner at x, y.
    fn blit(&mut self, x: i32, y: i32, frame: &[Vec<art::Cell>], pulse: f32) {
        for (j, row) in frame.iter().enumerate() {
            for (i, c) in row.iter().enumerate() {
                let tone = match c.tone {
                    art::Tone::Blank => continue,
                    art::Tone::Ghost => Tone::Dim,
                    art::Tone::Head | art::Tone::White => Tone::White,
                    art::Tone::Cool(k) => Tone::Mix(k),
                    // Settled letters flash white on every kick and cool back to mint.
                    art::Tone::Accent => Tone::Mix(1.0 - pulse),
                };
                let (xx, yy) = (x + i as i32, y + j as i32);
                if xx >= 0 && yy >= 0 && (xx as usize) < COLS && (yy as usize) < ROWS {
                    self.cells[yy as usize][xx as usize] = (c.ch, tone);
                }
            }
        }
    }

    fn centered_frame(&mut self, y: i32, frame: &[Vec<art::Cell>], pulse: f32) {
        let w = frame.first().map_or(0, |r| r.len()) as i32;
        self.blit((COLS as i32 - w) / 2, y, frame, pulse);
    }
}

fn hash(a: u32, b: u32) -> u32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 12)
}

/// 1.0 at the instant of a beat, fading fast: the kick.
fn pulse(t: f32) -> f32 {
    let phase = (t / BEAT).fract();
    (-phase * 6.0).exp()
}

/// The text typed so far: `cps` characters per second, `lines` one after another with a short
/// pause after each. Returns the visible lines.
fn typed(lines: &[&str], t: f32, cps: f32, pause: f32) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0.0f32;
    for l in lines {
        let len = l.chars().count() as f32;
        if t < start {
            break;
        }
        let vis = (((t - start) * cps) as usize).min(l.chars().count());
        out.push(l.chars().take(vis).collect());
        start += len / cps + pause;
    }
    out
}

/// A frame of the show at `t` seconds. `year` is the year to print in the credits.
pub fn frame(t: f32, year: i32) -> Vec<Vec<Cell>> {
    let t = if t.is_finite() { t.rem_euclid(LOOP_SECS) } else { 0.0 };
    let bar = ((t / BAR) as usize).min(BARS - 1);
    let tb = t - bar as f32 * BAR; // seconds into the bar
    let beat_in_bar = ((tb / BEAT) as usize).min(3);
    let p = pulse(t);
    let mut c = Canvas::new();

    // The frame: corners flash on the kick; a beat counter and the bar number on top.
    let edge = if p > 0.5 { Tone::White } else { Tone::Dim };
    c.put(0, 0, &format!("+{}+", "=".repeat(COLS - 2)), edge);
    c.put(0, ROWS as i32 - 1, &format!("+{}+", "=".repeat(COLS - 2)), edge);
    for y in 1..ROWS as i32 - 1 {
        c.put(0, y, "|", Tone::Dim);
        c.put(COLS as i32 - 1, y, "|", Tone::Dim);
    }
    c.put(2, 1, "ELBA/PARTY ~E", Tone::Lav);
    let beats: String = (0..4).map(|i| if i == beat_in_bar { "[#]" } else { "[ ]" }).collect::<Vec<_>>().join("");
    c.put(COLS as i32 - 2 - 12 - 20, 1, &format!("{} BPM  {}", BPM as u32, beats), Tone::Text);
    c.put(COLS as i32 - 2 - 12, 1, &format!("BAR {:02}/{:02}", bar + 1, BARS), Tone::Dim);
    c.put(1, 2, &"-".repeat(COLS - 2), Tone::Dim);
    c.put(1, ROWS as i32 - 3, &"-".repeat(COLS - 2), Tone::Dim);

    // The scrolling line at the bottom.
    let marquee = "  IBM 5150 .. LISA .. A> .. ELBA 3.0 .. EVERYTHING STAYS ON THIS MACHINE .. 120 BPM .. NO NETWORK .. ";
    let m: Vec<char> = marquee.chars().collect();
    let off = (t * 14.0) as usize;
    let line: String = (0..COLS - 4).map(|i| m[(i + off) % m.len()]).collect();
    c.put(2, ROWS as i32 - 2, &line, Tone::Dim);

    let area_top = 4;
    match bar {
        0..=3 => {
            // POST. Lines appear a little faster than in the first-start intro.
            let lines = art::post_lines(t * 1.25);
            for (i, l) in lines.iter().enumerate() {
                c.put(14, area_top + 3 + i as i32, l, if i == 0 { Tone::Lav } else { Tone::Text });
            }
            if (t * 2.0) as u32 % 2 == 0 {
                c.put(14, area_top + 3 + lines.len() as i32, "_", Tone::Mint);
            }
        }
        4..=5 => {
            let tl = t - 4.0 * BAR;
            c.centered_frame(area_top + 6, &art::hello(tl), p);
        }
        6..=9 => {
            let tl = t - 6.0 * BAR;
            let settled = tl > art::SETTLE_SECS;
            c.centered_frame(area_top + 4, &art::logo(tl), if settled { p } else { 0.0 });
            let say = typed(&["Your data is kept confidential through Elba."], (tl - 3.0).max(0.0), 30.0, 0.0);
            if let Some(s) = say.first() {
                c.center(area_top + 17, s, Tone::Text);
            }
        }
        10..=13 => {
            let tl = t - 10.0 * BAR;
            let script = [
                "A>VER",
                "IBM Personal Computer DOS Version 1.10",
                "A>DIR",
                " ELBA     EXE   128000  12-02-26",
                " VAULT    ELB     4096  12-02-26",
                "A>ELBA /UNLOCK",
                "LISA OFFICE SYSTEM  READY",
                "KEY DERIVATION ARGON2ID ........ OK",
                "CIPHER XCHACHA20-POLY1305 ...... OK",
                "NETWORK ........................ NONE",
                "A>",
            ];
            let lines = typed(&script, tl, 26.0, 0.18);
            let n = lines.len();
            for (i, l) in lines.iter().enumerate() {
                let tone = if l.starts_with("A>") { Tone::Mint } else { Tone::Text };
                c.put(12, area_top + 2 + i as i32, l, tone);
            }
            if (t * 2.0) as u32 % 2 == 0 {
                let x = 12 + lines.last().map_or(0, |l| l.chars().count()) as i32;
                c.put(x, area_top + 2 + n as i32 - 1, "\u{2588}", Tone::Mint);
            }
        }
        14..=21 => {
            let tl = t - 14.0 * BAR;
            let with_logo = bar >= 18;
            let top_h = if with_logo { 8 } else { 16 };
            if with_logo {
                c.centered_frame(area_top, &art::logo(art::SETTLE_SECS + 1.0), p);
            }
            // The spectrum: bars that follow the kick, the lowest ones the most.
            let base_y = ROWS as i32 - 6;
            let nb = 40;
            for k in 0..nb {
                let kf = k as f32;
                let wob = (0.5 + 0.5 * (tl * (1.3 + kf * 0.21) + kf * 1.7).sin()) * (0.5 + 0.5 * (tl * 0.9 + kf).cos().abs());
                let low = 1.0 - kf / nb as f32 * 0.55;
                let jitter = (hash(k as u32, (tl * 12.0) as u32) % 100) as f32 / 400.0;
                let level = ((0.12 + 0.88 * wob * low) * (0.55 + 0.45 * p) + jitter).clamp(0.0, 1.0);
                let h = (level * top_h as f32).round() as i32;
                let x = 10 + k as i32 * 2;
                for j in 0..h {
                    let tone = if j >= top_h - 2 {
                        Tone::White
                    } else if j * 2 >= top_h {
                        Tone::Mint
                    } else {
                        Tone::Lav
                    };
                    c.put(x, base_y - j, "##", tone);
                }
            }
            c.put(10, base_y + 1, &"~".repeat(80), Tone::Dim);
        }
        22..=23 => {
            let tl = t - 22.0 * BAR;
            c.center(area_top + 8, "HOLD ON", if bar == 23 && p > 0.4 { Tone::White } else { Tone::Dim });
            // A bar that fills over the break and the build, then drops.
            let fill = ((tl / (2.0 * BAR)) * 60.0) as usize;
            let s: String = (0..60).map(|i| if i < fill { '#' } else { '.' }).collect();
            c.center(area_top + 11, &format!("[{s}]"), Tone::Mint);
            let secs = (2.0 * BAR - tl).max(0.0);
            c.center(area_top + 13, &format!("{secs:4.1}"), Tone::Text);
        }
        _ => {
            // The credits, on top of falling digits.
            let tl = t - 24.0 * BAR;
            for x in (3..COLS as i32 - 3).step_by(2) {
                let speed = 4.0 + (hash(x as u32, 7) % 8) as f32;
                let y = ((tl * speed + (hash(x as u32, 3) % 40) as f32) as i32).rem_euclid(ROWS as i32 - 8) + 4;
                if (20..80).contains(&x) && (area_top + 3..area_top + 15).contains(&y) {
                    continue; // keep the letters clear
                }
                let ch = if hash(x as u32, (tl * 6.0) as u32) % 2 == 0 { "0" } else { "1" };
                c.put(x, y, ch, Tone::Dim);
            }
            let big = tl > 0.3;
            c.centered_frame(area_top + 3, &art::logo(art::SETTLE_SECS + 1.0), if big { p } else { 0.0 });
            let author = format!("written by {AUTHOR}");
            let lines = typed(&["ELBA 3.0", &author, &format!("{year}"), "everything stays on this machine"], (tl - 0.8).max(0.0), 22.0, 0.25);
            for (i, l) in lines.iter().enumerate() {
                let tone = match i {
                    0 => Tone::White,
                    1 => Tone::Mix(1.0 - p),
                    2 => Tone::Lav,
                    _ => Tone::Dim,
                };
                c.center(area_top + 15 + i as i32 * 2, l, tone);
            }
        }
    }
    c.cells
}
