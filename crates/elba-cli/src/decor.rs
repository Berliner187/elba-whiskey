//! Decorative "encryption" animation. The bytes shown are random cosmetic values from a
//! private generator: they are NOT key material, plaintext or real ciphertext. Only the
//! progress numbers shown next to it (bytes, blocks, speed) come from the real operation.
use crate::theme::{blend, ThemeCtx};
use ratatui::text::{Line, Span};

pub struct Decor {
    rng: u64,
    rows: Vec<(u64, [u8; 16])>,
    serial: u64,
    frac: f32,
    phase: u32,
}

impl Decor {
    pub fn new() -> Decor {
        let mut seed = [0u8; 8];
        let _ = getrandom::getrandom(&mut seed);
        Decor::with_seed(u64::from_le_bytes(seed) | 1)
    }

    pub fn with_seed(seed: u64) -> Decor {
        Decor { rng: seed | 1, rows: Vec::new(), serial: 0, frac: 0.0, phase: 0 }
    }

    fn next(&mut self) -> u64 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        x
    }

    /// Advance by `dt` seconds, scrolling at `rows_per_sec`.
    pub fn step(&mut self, dt: f32, rows_per_sec: f32) {
        self.phase = self.phase.wrapping_add(1);
        self.frac += dt * rows_per_sec;
        while self.frac >= 1.0 {
            self.frac -= 1.0;
            let a = self.next().to_le_bytes();
            let b = self.next().to_le_bytes();
            let mut row = [0u8; 16];
            row[..8].copy_from_slice(&a);
            row[8..].copy_from_slice(&b);
            self.serial += 1;
            self.rows.push((self.serial, row));
            if self.rows.len() > 96 {
                self.rows.remove(0);
            }
        }
    }

    /// `base` is the real byte offset reached so far; it only labels the address column.
    pub fn lines(&self, th: &ThemeCtx, width: usize, height: usize, base: u64) -> Vec<Line<'static>> {
        let show_ascii = width >= 78;
        let take = height.min(self.rows.len());
        let slice = &self.rows[self.rows.len() - take..];
        let mut out = Vec::new();
        for (i, (serial, row)) in slice.iter().enumerate() {
            let recency = (i + 1) as f32 / take.max(1) as f32; // 0 (old) .. 1 (new)
            let col = blend(th.pal.bg, th.pal.a5, 0.15 + 0.85 * recency);
            let addr = (base & !0xF).wrapping_add(i as u64 * 16);
            let mut spans = vec![Span::styled(format!(" 0x{addr:08X}  "), th.s(blend(th.pal.bg, th.pal.a3, 0.5 + 0.5 * recency)))];
            for (c, b) in row.iter().enumerate() {
                let flick = (serial.wrapping_mul(31).wrapping_add(c as u64 * 17).wrapping_add((self.phase / 2) as u64)) % 13 == 0;
                let st = if flick && recency > 0.5 { th.s(th.pal.a4) } else { th.s(col) };
                spans.push(Span::styled(format!("{b:02x}"), st));
                spans.push(Span::raw(if c == 7 { "  " } else { " " }));
            }
            if show_ascii {
                let ascii: String = row.iter().map(|b| if (0x21..0x7f).contains(b) { *b as char } else { '.' }).collect();
                spans.push(Span::styled(format!(" \u{2502}{ascii}\u{2502}"), th.s(blend(th.pal.bg, th.pal.a3, 0.4 + 0.4 * recency))));
            }
            out.push(Line::from(spans));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{preset, ThemeCtx};

    fn text(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect()
    }

    #[test]
    fn rows_scroll_with_speed_and_are_hex_dump_shaped() {
        let th = ThemeCtx::new(preset("Mint"), true);
        let mut d = Decor::with_seed(42);
        d.step(0.5, 20.0);
        let l = text(&d.lines(&th, 100, 8, 0x1000));
        assert_eq!(l.len(), 8);
        assert!(l[0].starts_with(" 0x00001000  ") && l[7].contains('\u{2502}'));
        let before = d.serial;
        d.step(1.0, 10.0);
        assert!(d.serial >= before + 9);
    }

    #[test]
    fn deterministic_per_seed_and_different_across_seeds() {
        let th = ThemeCtx::new(preset("Mint"), true);
        let run = |s| {
            let mut d = Decor::with_seed(s);
            d.step(1.0, 10.0);
            text(&d.lines(&th, 100, 10, 0))
        };
        assert_eq!(run(5), run(5));
        assert_ne!(run(5), run(6));
    }
}
