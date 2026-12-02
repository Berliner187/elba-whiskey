//! The hidden track: house at 120 BPM, 28 bars (56 seconds) that loop without a seam.
//! Four on the floor, an off-beat sub bass, dark hats, claps, stabbed chords in A minor and an
//! arpeggio, with the whole band ducking under the kick. Synthesized in memory like every other
//! sound here; nothing is stored. Unlike the interface sounds it is not limited to the deep
//! bass (a track needs a body), but it stays dark: nothing above a few kilohertz.
use crate::{lowpass, normalise, RATE};
use std::f32::consts::TAU;

pub const BPM: f32 = 120.0;
pub const BEAT_SECS: f32 = 60.0 / BPM;
pub const BARS: usize = 28;
pub const LOOP_SECS: f32 = BARS as f32 * 4.0 * BEAT_SECS;

fn secs_to_i(s: f32) -> usize {
    (s * RATE as f32) as usize
}

/// A little deterministic noise (no randomness crate, the same every time).
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }
}

/// Add `src` into `dst` starting at `at` seconds, wrapping around the end (so tails of the
/// last notes continue into the first bar and the loop has no seam).
fn add(dst: &mut [f32], at: f32, src: &[f32], gain: f32) {
    let n = dst.len();
    let start = secs_to_i(at) % n;
    for (i, s) in src.iter().enumerate() {
        dst[(start + i) % n] += s * gain;
    }
}

fn kick() -> Vec<f32> {
    let n = secs_to_i(0.38);
    let mut out = vec![0.0; n];
    let mut phase = 0.0f32;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let f = 44.0 + 110.0 * (-t * 30.0).exp();
        phase += TAU * f / RATE as f32;
        let env = (-t * 8.5).exp() * (t / 0.002).min(1.0);
        *o = phase.sin() * env;
    }
    out
}

fn bass(f: f32, len: f32) -> Vec<f32> {
    let n = secs_to_i(len);
    let mut out = vec![0.0; n];
    let mut phase = 0.0f32;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        phase += TAU * f / RATE as f32;
        let env = (t / 0.006).min(1.0) * (-t * 7.0).exp() * ((len - t) / 0.02).clamp(0.0, 1.0);
        *o = env * (phase.sin() + 0.35 * (2.0 * phase).sin() + 0.12 * (3.0 * phase).sin());
    }
    lowpass(&mut out, 260.0);
    out
}

/// Noise between two cut-off frequencies, with an exponential decay.
fn noise_burst(len: f32, lo: f32, hi: f32, decay: f32, seed: u32) -> Vec<f32> {
    let n = secs_to_i(len);
    let mut g = Noise(seed);
    let mut a: Vec<f32> = (0..n).map(|_| g.next()).collect();
    let mut b = a.clone();
    lowpass(&mut a, hi);
    lowpass(&mut b, lo);
    a.iter().zip(&b).enumerate().map(|(i, (x, y))| (x - y) * (-(i as f32 / RATE as f32) * decay).exp()).collect()
}

fn clap(seed: u32) -> Vec<f32> {
    let mut out = vec![0.0; secs_to_i(0.3)];
    for (k, at) in [0.0, 0.011, 0.023].iter().enumerate() {
        let b = noise_burst(0.05, 350.0, 1800.0, 55.0, seed + k as u32);
        add(&mut out, *at, &b, 1.0);
    }
    let tail = noise_burst(0.25, 350.0, 1500.0, 14.0, seed + 9);
    add(&mut out, 0.023, &tail, 0.8);
    out
}

fn stab(freqs: &[f32], len: f32, decay: f32) -> Vec<f32> {
    let n = secs_to_i(len);
    let mut out = vec![0.0; n];
    for f in freqs {
        let mut phase = 0.0f32;
        for (i, o) in out.iter_mut().enumerate() {
            let t = i as f32 / RATE as f32;
            phase += TAU * f / RATE as f32;
            let env = (t / 0.01).min(1.0) * (-t * decay).exp() * ((len - t) / 0.05).clamp(0.0, 1.0);
            *o += env * (phase.sin() + 0.4 * (2.0 * phase).sin() + 0.15 * (3.0 * phase).sin()) / freqs.len() as f32;
        }
    }
    lowpass(&mut out, 1100.0);
    out
}

fn pluck(f: f32, len: f32) -> Vec<f32> {
    let n = secs_to_i(len);
    let mut out = vec![0.0; n];
    let mut phase = 0.0f32;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        phase += TAU * f / RATE as f32;
        *o = (t / 0.004).min(1.0) * (-t * 9.0).exp() * (phase.sin() + 0.3 * (2.0 * phase).sin());
    }
    lowpass(&mut out, 1600.0);
    out
}

/// One chord per bar, A minor: Am, F, C, G (root for the bass, notes for the stabs).
const CHORDS: [(f32, [f32; 4]); 4] = [
    (55.0, [220.0, 261.63, 329.63, 392.0]),
    (43.65, [174.61, 220.0, 261.63, 329.63]),
    (65.41, [196.0, 246.94, 261.63, 329.63]),
    (49.0, [146.83, 196.0, 246.94, 293.66]),
];

fn in_break(bar: usize) -> bool {
    (22..24).contains(&bar)
}

/// The track as 16-bit mono samples at [`RATE`].
pub fn render(volume: f32) -> Vec<i16> {
    let n = secs_to_i(LOOP_SECS);
    let mut drums = vec![0.0f32; n];
    let mut music = vec![0.0f32; n];
    let step = BEAT_SECS / 4.0;
    let k = kick();
    let hat_c = noise_burst(0.06, 700.0, 2200.0, 60.0, 11);
    let hat_o = noise_burst(0.22, 700.0, 2200.0, 14.0, 23);
    let clap_a = clap(101);
    for bar in 0..BARS {
        let t0 = bar as f32 * 4.0 * BEAT_SECS;
        let (root, notes) = CHORDS[bar % 4];
        let brk = in_break(bar);
        for beat in 0..4 {
            let tb = t0 + beat as f32 * BEAT_SECS;
            if !brk {
                add(&mut drums, tb, &k, 1.0);
            }
            if bar >= 2 && !brk {
                // Closed hat on the beat's last sixteenth, open hat on the off-beat.
                add(&mut music, tb + step * 2.0, &hat_o, 0.16);
                add(&mut music, tb + step * 3.0, &hat_c, 0.10);
            }
            if bar >= 12 && !brk && beat % 2 == 1 {
                add(&mut drums, tb, &clap_a, 0.42);
            }
            if bar >= 4 && !brk {
                // Off-beat sub bass, jumping an octave on the last one of the bar.
                let f = if beat == 3 { root * 2.0 } else { root };
                add(&mut music, tb + step * 2.0, &bass(f, step * 1.7), 0.95);
            }
        }
        if bar >= 8 {
            // Syncopated stabs on sixteenths 3, 6, 11 (counted from 0 .. 15).
            let long = brk;
            for s in if long { vec![0usize] } else { vec![3, 6, 11, 14] } {
                let len = if long { 4.0 * BEAT_SECS * 0.98 } else { step * 2.2 };
                let decay = if long { 1.2 } else { 9.0 };
                add(&mut music, t0 + s as f32 * step, &stab(&notes, len, decay), if long { 0.45 } else { 0.5 });
            }
        }
        let lead_on = (14..22).contains(&bar) || bar >= 24 || brk;
        if lead_on {
            // An arpeggio over the chord, an octave up in the second half of each pair of bars.
            let oct = if bar % 2 == 1 { 2.0 } else { 1.0 };
            let order = [0usize, 2, 1, 3, 2, 1, 3, 2];
            for s in 0..8 {
                let f = notes[order[s]] * oct;
                add(&mut music, t0 + s as f32 * step * 2.0, &pluck(f, step * 3.0), if brk { 0.22 } else { 0.30 });
            }
        }
        if bar == 23 {
            // A build into the drop: claps tightening over the last two beats.
            for i in 0..8 {
                let at = t0 + 2.0 * BEAT_SECS + i as f32 * (BEAT_SECS / 4.0);
                add(&mut drums, at, &clap_a, 0.15 + 0.05 * i as f32);
            }
        }
    }
    // The pump: everything but the drums ducks under every kick and swells back.
    let beat_n = secs_to_i(BEAT_SECS);
    for (i, m) in music.iter_mut().enumerate() {
        let tb = (i % beat_n) as f32 / RATE as f32;
        *m *= 1.0 - 0.75 * (-tb * 9.0).exp();
    }
    let mut mix: Vec<f32> = drums.iter().zip(&music).map(|(d, m)| d * 0.9 + m).collect();
    lowpass(&mut mix, 5000.0);
    normalise(&mut mix, 0.9);
    let v = volume.clamp(0.0, 1.0);
    mix.iter().map(|s| (s * v * i16::MAX as f32) as i16).collect()
}
