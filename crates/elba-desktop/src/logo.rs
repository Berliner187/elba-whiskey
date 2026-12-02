//! The ELBA logo and the HELLO greeting. The artwork and the laser maths are shared with the
//! terminal version (`elba_app::art`); this file only chooses colours.
use crate::theme::{mix, a3, a4, bg, mint};
use elba_app::art::{self, Tone};
use iced::Color;

pub use elba_app::art::{HELLO_SECS, LOGO, SWEEP_SECS};

/// One cell: the character to draw and its colour.
pub type Cell = (char, Color);

fn paint(frame: Vec<Vec<art::Cell>>) -> Vec<Vec<Cell>> {
    let ghost = mix(a3(), bg(), 0.55);
    frame
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|c| {
                    let col = match c.tone {
                        Tone::Blank => bg(),
                        Tone::Ghost => ghost,
                        Tone::Head | Tone::White => a4(),
                        Tone::Cool(k) => mix(a4(), mint(), k),
                        Tone::Accent => mint(),
                    };
                    (c.ch, col)
                })
                .collect()
        })
        .collect()
}

/// Logo at `t` seconds. Letters are lit in reading order by a laser head; unlit cells are
/// faint dots, lit cells cool from white to mint. At `t >= SWEEP_SECS + 1.0` it is final.
pub fn frame(t: f32) -> Vec<Vec<Cell>> {
    paint(art::logo(t))
}

/// HELLO at `t` seconds since the first-start intro began: drawn, held, then wiped away.
pub fn hello_frame(t: f32) -> Vec<Vec<Cell>> {
    paint(art::hello(t))
}

pub fn is_done(t: f32) -> bool {
    art::logo_done(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(f: &[Vec<Cell>]) -> Vec<String> {
        f.iter().map(|r| r.iter().map(|c| c.0).collect()).collect()
    }

    #[test]
    fn final_frame_is_the_exact_logo() {
        assert_eq!(text(&frame(SWEEP_SECS + 1.0)), LOGO.map(String::from));
    }

    #[test]
    fn first_frame_shows_no_letters() {
        let all: String = text(&frame(0.0)).concat();
        assert!(!all.contains(['E', 'L', 'B', 'A']));
    }

    #[test]
    fn hello_has_the_same_height_as_the_logo() {
        assert_eq!(hello_frame(SWEEP_SECS).len(), LOGO.len());
        assert!(text(&hello_frame(SWEEP_SECS)).concat().contains('H'));
        assert!(text(&hello_frame(HELLO_SECS)).concat().trim().is_empty());
    }
}
