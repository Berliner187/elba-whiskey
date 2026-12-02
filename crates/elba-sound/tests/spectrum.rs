use elba_sound::*;

const ALL: [Event; 9] = [
    Event::FirstRun,
    Event::Startup,
    Event::Unlock,
    Event::Lock,
    Event::Copy,
    Event::Added,
    Event::Deleted,
    Event::Error,
    Event::Done,
];

/// Energy (sum of squared magnitudes) in a frequency band, by a plain DFT of the whole sound
/// at a handful of probe frequencies. Slow but exact enough for a test.
fn band_energy(x: &[f32], lo: f32, hi: f32, step: f32) -> f64 {
    let mut e = 0.0f64;
    let mut f = lo;
    while f < hi {
        let w = std::f64::consts::TAU * f as f64 / RATE as f64;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, s) in x.iter().enumerate() {
            let a = w * i as f64;
            re += *s as f64 * a.cos();
            im += *s as f64 * a.sin();
        }
        e += re * re + im * im;
        f += step;
    }
    e
}

#[test]
fn every_sound_is_bass_only() {
    for e in ALL {
        let s = render(e, 1.0);
        // Decimate for speed: the content is below 200 Hz, so 441 Hz sampling is plenty for
        // the low band; for the high band keep full rate on a short slice.
        let x: Vec<f32> = s.iter().map(|v| *v as f32 / i16::MAX as f32).collect();
        let n = x.len().min(RATE as usize / 2); // first half second, where the attacks are
        // A Hann window, so cutting the slice does not itself create high frequencies.
        let windowed: Vec<f32> = x[..n].iter().enumerate().map(|(i, v)| v * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())).collect();
        let slice = &windowed[..];
        let low = band_energy(slice, 20.0, 200.0, 10.0);
        let high = band_energy(slice, 400.0, 6000.0, 100.0);
        let ratio_db = 10.0 * ((high + 1e-12) / (low + 1e-12)).log10();
        assert!(ratio_db < -45.0, "{e:?}: too much above 400 Hz: {ratio_db:.1} dB relative to the bass");
    }
}

#[test]
fn no_clipping_no_clicks_sensible_lengths() {
    for e in ALL {
        let s = render(e, 1.0);
        let peak = s.iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!(peak < 31_000 && peak > 2_000, "{e:?}: peak {peak}");
        assert!(s.first().unwrap().abs() < 40 && s.last().unwrap().abs() < 40, "{e:?} must start and end at silence");
        let secs = s.len() as f32 / RATE as f32;
        let want = match e {
            Event::FirstRun => 5.0..8.0,
            Event::Startup => 0.5..1.5,
            Event::Copy => 0.1..0.4,
            Event::Unlock => 1.5..2.2, // the disk spins up first
            _ => 0.3..1.0,
        };
        assert!(want.contains(&secs), "{e:?}: {secs} s");
    }
}

#[test]
fn volume_scales_and_zero_is_silence() {
    let loud = render(Event::Unlock, 1.0);
    let soft = render(Event::Unlock, 0.25);
    let pl = loud.iter().map(|v| v.unsigned_abs()).max().unwrap() as f32;
    let ps = soft.iter().map(|v| v.unsigned_abs()).max().unwrap() as f32;
    assert!((ps / pl - 0.25).abs() < 0.02);
    assert!(render(Event::Unlock, 0.0).iter().all(|v| *v == 0));
}
