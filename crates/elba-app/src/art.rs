//! First-start artwork shared by every front-end: the ELBA logo, the HELLO greeting, the
//! laser-sweep animation and the four `ELBA/SAY` lines. Pure data and time maths, no drawing:
//! a front-end maps each [`Tone`] to a colour of its own theme.
//!
//! First-start timeline (seconds since the intro began):
//!
//! 1. `0 .. HELLO_SWEEP_SECS`: the laser draws HELLO.
//! 2. a short pause, then HELLO is wiped away from left to right (`HELLO_SECS` in total).
//! 3. the laser draws ELBA (`SWEEP_SECS`), then the four SAY lines are typed.

/// The logo, character for character from the terminal version.
pub const LOGO: [&str; 11] = [
    "EEEEEEEEEEEEEE    LL                 BBBBBBBBBB           AAAAAAAAAAAAA ",
    "                  LL                          BB         AA           AA",
    "                  LL                           BB                       ",
    "                  LL                          BB                        ",
    "EEEEEEEEEEEEEE    LL                 BBBBBBBBBB          AAAAAAAAAAAAAAA",
    "                  LL                 BB       BB         AA           AA",
    "                  LL                 BB        BB        AA           AA",
    "                  LL                 BB          BB      AA           AA",
    "                  LL                 BB           BB     AA           AA",
    "                  LL                 BB          BB      AA           AA",
    "EEEEEEEEEEEEEE    LLLLLLLLLLLLLLL    BBBBBBBBBBBB        AA           AA",
];

/// The greeting, the same height as the logo so nothing jumps when one replaces the other.
pub const HELLO: [&str; 11] = [
    "HH       HH   EEEEEEEEEEE   LL            LL              OOOOOOO  ",
    "HH       HH   EE            LL            LL             OO     OO ",
    "HH       HH   EE            LL            LL            OO       OO",
    "HH       HH   EE            LL            LL            OO       OO",
    "HH       HH   EE            LL            LL            OO       OO",
    "HHHHHHHHHHH   EEEEEEEE      LL            LL            OO       OO",
    "HH       HH   EE            LL            LL            OO       OO",
    "HH       HH   EE            LL            LL            OO       OO",
    "HH       HH   EE            LL            LL            OO       OO",
    "HH       HH   EE            LL            LL             OO     OO ",
    "HH       HH   EEEEEEEEEEE   LLLLLLLLLLL   LLLLLLLLLLL     OOOOOOO  ",
];

/// The four first-start lines, in order.
pub const SAY: [&str; 4] = [
    "Your data is kept confidential through Elba.",
    "Only you know your service passwords.",
    "Your notes will remain secret.",
    "The files will be hidden under lock and key.",
];

pub const SAY_PREFIX: &str = " ELBA/SAY ~E ";

/// How long the laser takes to draw a word.
pub const SWEEP_SECS: f32 = 1.8;
/// The laser has drawn and cooled everything this long after it started.
pub const SETTLE_SECS: f32 = SWEEP_SECS + 1.0;
/// HELLO stays whole for this long after it is drawn.
pub const HELLO_HOLD_SECS: f32 = 0.9;
/// HELLO is wiped away over this long.
pub const HELLO_WIPE_SECS: f32 = 0.35;
/// The whole HELLO phase. ELBA starts when it ends.
pub const HELLO_SECS: f32 = SWEEP_SECS + HELLO_HOLD_SECS + HELLO_WIPE_SECS;

const CPS: f32 = 38.0; // typed characters per second
const PAUSE: f32 = 0.55;

/// How a cell should look. The front-end picks the actual colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    /// Nothing to draw.
    Blank,
    /// Faint dot: the laser has not reached this cell yet.
    Ghost,
    /// The laser head: a bright block.
    Head,
    /// Freshly lit, white.
    White,
    /// Cooling from white to the accent; the number runs 0.0 (white) to 1.0 (accent).
    Cool(f32),
    /// Settled: the accent colour.
    Accent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub ch: char,
    pub tone: Tone,
}

/// Width of the widest row in characters.
pub fn width(rows: &[&str]) -> usize {
    rows.iter().map(|r| r.chars().count()).max().unwrap_or(0)
}

/// `rows` at `t` seconds into the laser sweep. The laser lights the letters in reading order;
/// faint dots mark the cells still to come. Every row is padded to the same width.
pub fn laser(rows: &[&str], t: f32) -> Vec<Vec<Cell>> {
    let w = width(rows);
    let total: usize = rows.iter().map(|r| r.chars().filter(|c| *c != ' ').count()).sum();
    // 0.25 s of ghost dots first, then the laser; +40 cells lets the last ones cool down.
    let p = ((t - 0.25).max(0.0) / (SWEEP_SECS - 0.25) * (total as f32 + 40.0)).max(0.0);
    let mut n = 0usize;
    rows.iter()
        .map(|row| {
            row.chars()
                .chain(std::iter::repeat(' '))
                .take(w)
                .map(|ch| {
                    if ch == ' ' {
                        return Cell { ch: ' ', tone: Tone::Blank };
                    }
                    let age = p - n as f32;
                    n += 1;
                    if age < 0.0 {
                        if t > 0.12 {
                            Cell { ch: '\u{b7}', tone: Tone::Ghost }
                        } else {
                            Cell { ch: ' ', tone: Tone::Blank }
                        }
                    } else if age < 1.5 {
                        Cell { ch: '\u{2588}', tone: Tone::Head }
                    } else if age < 6.0 {
                        Cell { ch, tone: Tone::White }
                    } else if age < 40.0 {
                        Cell { ch, tone: Tone::Cool((age - 6.0) / 34.0) }
                    } else {
                        Cell { ch, tone: Tone::Accent }
                    }
                })
                .collect()
        })
        .collect()
}

/// The ELBA logo at `t` seconds into its sweep.
pub fn logo(t: f32) -> Vec<Vec<Cell>> {
    laser(&LOGO, t)
}

/// HELLO at `t` seconds since the intro began: drawn by the laser, held, then wiped away
/// from left to right. After `HELLO_SECS` nothing is left.
pub fn hello(t: f32) -> Vec<Vec<Cell>> {
    let mut frame = laser(&HELLO, t.min(SETTLE_SECS));
    let wipe_from = SWEEP_SECS + HELLO_HOLD_SECS;
    if t > wipe_from {
        let w = width(&HELLO);
        let gone = (((t - wipe_from) / HELLO_WIPE_SECS).min(1.0) * w as f32).ceil() as usize;
        for row in frame.iter_mut() {
            for cell in row.iter_mut().take(gone) {
                *cell = Cell { ch: ' ', tone: Tone::Blank };
            }
        }
    }
    frame
}

/// Plain text of a frame, one string per row.
pub fn text(frame: &[Vec<Cell>]) -> Vec<String> {
    frame.iter().map(|r| r.iter().map(|c| c.ch).collect()).collect()
}

/// The ELBA logo is final this long after its sweep started.
pub fn logo_done(t: f32) -> bool {
    t >= SETTLE_SECS
}

/// How much of each SAY line is visible `t` seconds after the lines start.
/// Returns (visible char count, active) per line.
pub fn say_progress(t: f32) -> Vec<(usize, bool)> {
    let mut start = 0.0f32;
    let mut out = Vec::new();
    for line in SAY.iter() {
        let len = line.chars().count();
        let type_start = start + PAUSE;
        let dur = len as f32 / CPS;
        let vis = if t <= type_start { 0 } else { (((t - type_start) * CPS) as usize).min(len) };
        let active = t > start && vis < len;
        out.push((vis, active));
        start = type_start + dur;
    }
    out
}

/// Seconds until all four SAY lines are typed.
pub fn say_total() -> f32 {
    let mut start = 0.0f32;
    for line in SAY.iter() {
        start += PAUSE + line.chars().count() as f32 / CPS;
    }
    start + 0.4
}

/// How long the power-on self-test screen is shown (before HELLO).
pub const POST_SECS: f32 = 2.6;
/// A new check line appears this often.
const POST_STEP: f32 = 0.3;
/// The memory counter runs while its line is the last one.
const POST_MEM_MAX: u32 = 640;

/// The power-on self-test, in the manner of an old workstation: a header, then one check per
/// line, the memory count running up before it says OK. `t` is seconds since it started.
/// Only lines that have appeared are returned.
pub fn post_lines(t: f32) -> Vec<String> {
    let checks: [(&str, &str); 6] = [
        ("PROCESSOR", "OK"),
        ("MEMORY", ""),
        ("VAULT ENGINE", "OK"),
        ("CIPHER  XCHACHA20-POLY1305", "OK"),
        ("KEY DERIVATION  ARGON2ID", "OK"),
        ("NETWORK", "NONE (BY DESIGN)"),
    ];
    let mut out = vec!["ELBA/POST  REV 3.0".to_string(), String::new()];
    for (i, (name, state)) in checks.iter().enumerate() {
        let appear = POST_STEP * (i as f32 + 1.0);
        if t < appear {
            break;
        }
        let dots = ".".repeat(34usize.saturating_sub(name.chars().count()));
        if *name == "MEMORY" {
            let k = (((t - appear) / (POST_STEP * 1.5)).clamp(0.0, 1.0) * POST_MEM_MAX as f32) as u32;
            let done = k >= POST_MEM_MAX;
            let tail = if done { "OK" } else { "" };
            out.push(format!("{name} {dots} {k:04}K {tail}"));
        } else {
            out.push(format!("{name} {dots} {state}"));
        }
    }
    out
}

// ---------------------------------------------------------------- unlocking

/// Width of the progress bar, in `#` cells.
const BAR: usize = 30;
/// The bar runs from 95% to 100% over this long once the key is really derived.
const FILL_SECS: f32 = 0.25;
/// The lines after the bar appear within this long (at normal pace).
const UNLOCK_TAIL_SECS: f32 = 1.1;

/// How far the key derivation bar is, in percent, `t` seconds after the password was sent.
/// The derivation has no progress of its own, so the bar follows the clock against the time the
/// last unlock took (`est`), holds at 95% until the work is really done (`done_at`), then fills.
pub fn unlock_percent(t: f32, est: f32, done_at: Option<f32>, speed: f32) -> u32 {
    let run = |x: f32| 0.95 * (x / est.max(0.05)).clamp(0.0, 1.0);
    let p = match done_at {
        None => run(t),
        Some(d) => {
            let p0 = run(d);
            p0 + (1.0 - p0) * ((t - d) * speed / FILL_SECS).clamp(0.0, 1.0)
        }
    };
    (p * 100.0).round() as u32
}

/// Seconds after `done_at` when the whole unlock show is over.
pub fn unlock_after(speed: f32) -> f32 {
    (FILL_SECS + UNLOCK_TAIL_SECS) / speed.max(0.1)
}

/// The terminal screen shown while the vault opens. `t` is seconds since the password was sent,
/// `done_at` the second the vault really opened (None while it is still working), `items` how
/// many entries it holds. `speed` 1.0 is the full show, larger is quicker.
pub fn unlock_lines(t: f32, est: f32, done_at: Option<f32>, items: usize, speed: f32) -> Vec<String> {
    let pct = unlock_percent(t, est, done_at, speed);
    let filled = (pct as usize * BAR + 50) / 100;
    let bar: String = "#".repeat(filled) + &"-".repeat(BAR - filled);
    let mut out = vec![
        "ELBA/UNLOCK".to_string(),
        String::new(),
        "KEY DERIVATION  ARGON2ID".to_string(),
        format!("[{bar}] {pct:>3}%"),
    ];
    let Some(d) = done_at else { return out };
    // Seconds into the tail, at normal pace.
    let u = ((t - d) * speed - FILL_SECS).max(0.0);
    if pct < 100 {
        return out;
    }
    out.push(String::new());
    let line = |name: &str, tail: &str| format!("{name} {} {tail}", ".".repeat(34usize.saturating_sub(name.chars().count() + tail.chars().count())));
    out.push(line("DECRYPTING VAULT", "OK"));
    if u >= 0.15 {
        out.push(line("VERIFYING INTEGRITY", "OK"));
    }
    if u >= 0.3 {
        let k = ((u - 0.3) / 0.4).clamp(0.0, 1.0);
        let n = (k * items as f32).round() as usize;
        out.push(line("ENTRIES", &format!("{n:04}")));
    }
    if u >= 0.8 {
        out.push(String::new());
        out.push("ACCESS GRANTED".to_string());
    }
    out
}

/// The terminal intro (no self-test screen): HELLO, ELBA, SAY lines.
pub fn cli_intro_total() -> f32 {
    HELLO_SECS + SWEEP_SECS + say_total()
}

/// The window's first-start intro: POST, then the same as the terminal's.
pub fn intro_total() -> f32 {
    POST_SECS + cli_intro_total()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_is_rectangular_and_as_tall_as_the_logo() {
        assert_eq!(HELLO.len(), LOGO.len());
        let w = width(&HELLO);
        assert!(HELLO.iter().all(|r| r.chars().count() == w));
        assert!(w <= width(&LOGO), "HELLO must fit where ELBA fits");
    }

    #[test]
    fn hello_spells_hello() {
        // The middle row crosses the H bar, the E bar and the two sides of the O.
        let rows: String = HELLO.concat();
        for ch in ['H', 'E', 'L', 'O'] {
            assert!(rows.contains(ch));
        }
        assert!(!rows.contains(['B', 'A', '0']));
    }

    #[test]
    fn unlock_bar_follows_the_clock_holds_then_fills_to_a_hundred() {
        // Still working: never reaches 100 and never goes backwards.
        let mut last = 0;
        for i in 0..40 {
            let p = unlock_percent(i as f32 * 0.1, 1.0, None, 1.0);
            assert!(p >= last && p <= 95, "{p}");
            last = p;
        }
        assert_eq!(unlock_percent(10.0, 1.0, None, 1.0), 95);
        // Done early: it fills from where it was.
        assert!(unlock_percent(0.2, 1.0, Some(0.2), 1.0) < 25);
        assert_eq!(unlock_percent(0.2 + FILL_SECS, 1.0, Some(0.2), 1.0), 100);
        assert_eq!(unlock_percent(5.0, 1.0, Some(0.2), 1.0), 100);
    }

    #[test]
    fn unlock_screen_grows_line_by_line_and_ends_granted() {
        let a = unlock_lines(0.5, 1.0, None, 12, 1.0);
        assert_eq!(a[0], "ELBA/UNLOCK");
        assert!(a[3].starts_with('[') && a[3].ends_with('%'));
        assert!(a.len() == 4);
        let end = 0.3 + unlock_after(1.0);
        let z = unlock_lines(end, 1.0, Some(0.3), 12, 1.0);
        let all = z.join("\n");
        assert!(all.contains("100%") && all.contains("ENTRIES") && all.contains("0012") && all.ends_with("ACCESS GRANTED"));
        // Every row has the same width, so the bar does not wobble.
        let w = |l: &Vec<String>| l[3].chars().count();
        assert_eq!(w(&a), w(&z));
        // Quicker pace ends sooner.
        assert!(unlock_after(2.5) < unlock_after(1.0));
        // Empty vault.
        assert!(unlock_lines(end, 1.0, Some(0.3), 0, 1.0).join("").contains("0000"));
    }

    #[test]
    fn laser_starts_empty_then_shows_ghosts_then_letters() {
        let first = text(&laser(&HELLO, 0.0)).concat();
        assert!(!first.contains(['H', 'E', 'L', 'O']), "no letters before the laser arrives");
        let ghosts = text(&laser(&HELLO, 0.2)).concat();
        assert!(ghosts.contains('\u{b7}') && !ghosts.contains('H'));
        let done = text(&laser(&HELLO, SETTLE_SECS));
        assert_eq!(done, HELLO.map(String::from));
    }

    #[test]
    fn logo_final_frame_is_the_exact_logo() {
        let w = width(&LOGO);
        for (got, want) in text(&logo(SETTLE_SECS)).iter().zip(LOGO.iter()) {
            assert_eq!(got, &format!("{want:<w$}"));
        }
    }

    #[test]
    fn hello_is_held_whole_then_wiped_to_nothing() {
        let held = text(&hello(SWEEP_SECS + HELLO_HOLD_SECS * 0.5));
        let w = width(&HELLO);
        for (got, want) in held.iter().zip(HELLO.iter()) {
            assert_eq!(got, &format!("{want:<w$}"));
        }
        let half = text(&hello(SWEEP_SECS + HELLO_HOLD_SECS + HELLO_WIPE_SECS * 0.5)).concat();
        assert!(half.contains('H') || half.contains('O'), "half wiped: something is still there");
        assert!(half.chars().filter(|c| *c != ' ').count() < HELLO.concat().chars().filter(|c| *c != ' ').count());
        assert!(text(&hello(HELLO_SECS)).concat().trim().is_empty());
    }

    #[test]
    fn say_lines_are_typed_in_order() {
        assert_eq!(SAY.len(), 4);
        let mid = say_progress(say_total() / 2.0);
        assert!(mid[0].0 == SAY[0].len() && mid[3].0 == 0);
        let end = say_progress(say_total());
        assert!(end.iter().zip(SAY.iter()).all(|((v, a), s)| *v == s.len() && !*a));
    }

    #[test]
    fn intro_phases_add_up() {
        assert!((intro_total() - (POST_SECS + HELLO_SECS + SWEEP_SECS + say_total())).abs() < 1e-6);
        assert!(HELLO_SECS < intro_total());
    }

    #[test]
    fn post_lines_appear_one_by_one_and_memory_counts_up() {
        assert_eq!(post_lines(0.0).len(), 2);
        let a = post_lines(POST_STEP * 3.0).len();
        let b = post_lines(POST_SECS).len();
        assert!(a < b);
        let full = post_lines(POST_SECS);
        assert!(full.iter().any(|l| l.starts_with("MEMORY") && l.ends_with("0640K OK")), "{full:?}");
        assert!(full.last().unwrap().contains("NETWORK"));
        let early = post_lines(POST_STEP * 2.0 + 0.05);
        let mem = early.iter().find(|l| l.starts_with("MEMORY")).unwrap();
        assert!(!mem.ends_with("OK"), "{mem}");
        // Plain ASCII, so it draws in any font.
        assert!(full.concat().is_ascii());
    }
}
