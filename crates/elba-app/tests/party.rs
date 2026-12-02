use elba_app::party::*;

fn text(f: &[Vec<Cell>]) -> String {
    f.iter().map(|r| r.iter().map(|c| c.0).collect::<String>()).collect::<Vec<_>>().join("\n")
}

#[test]
fn every_frame_has_the_same_size_and_the_show_loops() {
    let mut t = -3.0f32;
    while t < LOOP_SECS * 2.0 + 3.0 {
        let f = frame(t, 2026);
        assert_eq!(f.len(), ROWS);
        assert!(f.iter().all(|r| r.len() == COLS), "t = {t}");
        t += 0.37;
    }
    for t in [0.0, 5.3, 17.0, 33.3, 51.1] {
        assert_eq!(frame(t, 2026), frame(t + LOOP_SECS, 2026), "t = {t}");
    }
    assert_eq!(frame(f32::NAN, 2026), frame(0.0, 2026));
    assert_eq!(LOOP_SECS, elba_sound::party::LOOP_SECS);
}

#[test]
fn the_scenes_come_one_after_another() {
    let at = |bar: f32, into: f32| text(&frame(bar * BAR + into, 2026));
    assert!(at(2.0, 0.0).contains("ELBA/POST"));
    assert!(at(4.0, 1.0).contains('\u{2588}') || at(4.0, 1.0).contains("HH"));
    assert!(at(8.0, 0.5).contains("Your data is kept confidential"));
    let term = at(12.0, 0.0);
    assert!(term.contains("IBM Personal Computer DOS") && term.contains("A>"), "{term}");
    assert!(at(16.0, 1.0).contains("##"));
    assert!(at(22.5, 0.0).contains("HOLD ON"));
    let credits = at(27.0, 0.0);
    assert!(credits.contains(AUTHOR) && credits.contains("2026") && credits.contains("ELBA 3.0"), "{credits}");
    assert!(at(0.0, 0.1).contains("BPM") && at(0.0, 0.1).contains("BAR 01/28"));
}

#[test]
fn the_picture_is_plain_enough_for_the_font() {
    // Only ASCII and the full block (the cursor and the laser head) are used.
    for bar in 0..BARS {
        for k in 0..4 {
            let f = frame(bar as f32 * BAR + k as f32 * 0.5 + 0.2, 2026);
            assert!(f.iter().flatten().all(|c| c.0.is_ascii() || c.0 == '\u{2588}' || c.0 == '\u{b7}'), "bar {bar}");
        }
    }
}
