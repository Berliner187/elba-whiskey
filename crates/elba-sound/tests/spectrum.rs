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

#[test]
fn the_party_track_is_a_minute_of_dark_music_that_loops() {
    let s = party::render(1.0);
    let secs = s.len() as f32 / RATE as f32;
    assert!((secs - party::LOOP_SECS).abs() < 0.01 && secs > 50.0 && secs <= 60.0, "{secs} s");
    assert_eq!(party::BPM, 120.0);
    let x: Vec<f32> = s.iter().map(|v| *v as f32 / i16::MAX as f32).collect();
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.85 && peak <= 0.91, "peak {peak}");
    let rms = (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    assert!(rms > 0.12, "too quiet: {rms}");
    // Dark: the first difference of a signal that lives below a few kHz is small next to it.
    let d = (x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>() / x.len() as f32).sqrt();
    assert!(d / rms < 0.30, "too bright: {}", d / rms);
    // The seam: the last and the first samples are close, no click when it repeats.
    assert!((x[0] - x[x.len() - 1]).abs() < 0.05, "seam {} {}", x[0], x[x.len() - 1]);
    // The kick lands exactly on every beat, so bar 1 and bar 9 start the same way.
    let beat = (party::BEAT_SECS * RATE as f32) as usize;
    let e = |from: usize| x[from..from + beat / 4].iter().map(|v| v * v).sum::<f32>();
    assert!(e(0) > 0.5 * e(8 * 4 * beat), "the beat is missing");
    // Quiet intro, full middle: the middle has more energy than the first bars.
    let bar = 4 * beat;
    let en = |b: usize| x[b * bar..(b + 1) * bar].iter().map(|v| v * v).sum::<f32>();
    assert!(en(16) > en(0) * 1.3, "no build-up");
    assert_eq!(party::render(0.0).iter().filter(|v| **v != 0).count(), 0);
}
