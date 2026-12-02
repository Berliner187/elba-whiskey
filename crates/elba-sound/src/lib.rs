//! Elba's sounds. Everything is synthesized from a few sine waves at the moment it is needed,
//! in memory, and handed over as samples: nothing is read from or written to disk, and the
//! crate knows nothing about secrets (it only gets the name of an event).
//!
//! The character is low and warm, like a large machine waking up: every sound lives below
//! about 200 Hz. That is enforced, not hoped for: the pitches are low, and the mix passes
//! through a steep low-pass filter at the end, and a test checks the spectrum.
#![forbid(unsafe_code)]

use std::f32::consts::TAU;

pub mod party;

/// Samples per second of everything rendered here.
pub const RATE: u32 = 44_100;
/// Nothing in the output may carry meaningful energy above this.
pub const CEILING_HZ: f32 = 200.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Event {
    /// First start: the long power-on sequence under the POST screen.
    FirstRun,
    /// Every later start.
    Startup,
    Unlock,
    Lock,
    /// A password, a code or a login went to the clipboard.
    Copy,
    Added,
    Deleted,
    Error,
    /// A long job (import, export) finished.
    Done,
}

/// A sound as 16-bit mono samples at [`RATE`].
pub fn render(e: Event, volume: f32) -> Vec<i16> {
    let mut mix = match e {
        Event::FirstRun => first_run(),
        Event::Startup => startup(),
        Event::Unlock => unlock(),
        Event::Lock => lock(),
        Event::Copy => copy(),
        Event::Added => added(),
        Event::Deleted => deleted(),
        Event::Error => error(),
        Event::Done => done(),
    };
    // Two one-pole stages in a row, three times: a steep wall above the ceiling.
    for _ in 0..3 {
        lowpass(&mut mix, 150.0);
        lowpass(&mut mix, 150.0);
    }
    normalise(&mut mix, 0.9);
    let v = volume.clamp(0.0, 1.0);
    // Start and end at zero, so there is never a click.
    let n = mix.len();
    let fade = 400.min(n / 4);
    for i in 0..fade {
        let g = i as f32 / fade as f32;
        mix[i] *= g;
        mix[n - 1 - i] *= g;
    }
    mix.iter().map(|s| (s * v * i16::MAX as f32) as i16).collect()
}

/// Length of a sound in seconds.
pub fn seconds(e: Event) -> f32 {
    render(e, 0.0).len() as f32 / RATE as f32
}

// ---------------------------------------------------------------- building blocks

fn buf(secs: f32) -> Vec<f32> {
    vec![0.0; (secs * RATE as f32) as usize]
}

/// Add a sine that glides from `f0` to `f1`, with an attack, an exponential decay and an
/// optional slow vibrato. `at` is the start in seconds.
#[allow(clippy::too_many_arguments)]
fn tone(out: &mut [f32], at: f32, len: f32, f0: f32, f1: f32, amp: f32, attack: f32, decay: f32) {
    let start = (at * RATE as f32) as usize;
    let n = (len * RATE as f32) as usize;
    let mut phase = 0.0f32;
    for i in 0..n {
        let Some(slot) = out.get_mut(start + i) else { break };
        let t = i as f32 / n as f32;
        let f = f0 + (f1 - f0) * t;
        phase += TAU * f / RATE as f32;
        let secs = i as f32 / RATE as f32;
        let a = if secs < attack { secs / attack } else { 1.0 };
        let d = (-secs * decay).exp();
        // A little second harmonic gives body on small speakers; the filter keeps it low.
        *slot += amp * a * d * (phase.sin() + 0.25 * (2.0 * phase).sin());
    }
}

/// A soft low "thump": a sine that drops in pitch, like a muffled floppy drive.
fn thump(out: &mut [f32], at: f32, f: f32, amp: f32) {
    tone(out, at, 0.22, f * 1.6, f * 0.7, amp, 0.004, 14.0);
}

/// A swell: slow attack, long tail.
fn swell(out: &mut [f32], at: f32, len: f32, f: f32, amp: f32, attack: f32) {
    let start = (at * RATE as f32) as usize;
    let n = (len * RATE as f32) as usize;
    let mut phase = 0.0f32;
    for i in 0..n {
        let Some(slot) = out.get_mut(start + i) else { break };
        let secs = i as f32 / RATE as f32;
        let a = (secs / attack).min(1.0);
        let r = ((len - secs) / (len * 0.45)).clamp(0.0, 1.0);
        // Slow vibrato, a few cents.
        let f = f * (1.0 + 0.004 * (TAU * 0.35 * secs).sin());
        phase += TAU * f / RATE as f32;
        *slot += amp * a * a * r * (phase.sin() + 0.2 * (2.0 * phase).sin());
    }
}

pub(crate) fn lowpass(x: &mut [f32], cutoff: f32) {
    let rc = 1.0 / (TAU * cutoff);
    let dt = 1.0 / RATE as f32;
    let a = dt / (rc + dt);
    let mut y = 0.0;
    for s in x.iter_mut() {
        y += a * (*s - y);
        *s = y;
    }
}

pub(crate) fn normalise(x: &mut [f32], peak: f32) {
    let m = x.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if m > 0.0 {
        let g = peak / m;
        for s in x.iter_mut() {
            *s *= g;
        }
    }
}

// Notes (Hz): A1 55.0, E2 82.4, A2 110.0, C#3 138.6, G1 49.0, C2 65.4, D2 73.4.

// ---------------------------------------------------------------- the sounds

fn first_run() -> Vec<f32> {
    let mut o = buf(7.0);
    // Power on: a deep thump, then the machine spinning up under the memory count.
    thump(&mut o, 0.05, 48.0, 1.0);
    tone(&mut o, 0.3, 3.0, 36.0, 98.0, 0.35, 1.2, 0.25); // the drone climbs
    // Disk-drive clunks while the test lines go by.
    for (t, f) in [(0.9, 62.0), (1.45, 70.0), (1.95, 62.0), (2.5, 78.0), (2.95, 70.0)] {
        thump(&mut o, t, f, 0.6);
    }
    // The system is up: a low open chord that blooms, then fades.
    swell(&mut o, 3.4, 3.4, 55.0, 0.8, 0.9);
    swell(&mut o, 3.5, 3.3, 82.4, 0.55, 1.0);
    swell(&mut o, 3.7, 3.1, 110.0, 0.4, 1.1);
    swell(&mut o, 3.9, 2.9, 138.6, 0.22, 1.2);
    o
}

fn startup() -> Vec<f32> {
    let mut o = buf(1.3);
    thump(&mut o, 0.02, 52.0, 0.9);
    swell(&mut o, 0.1, 1.15, 55.0, 0.7, 0.3);
    swell(&mut o, 0.15, 1.1, 82.4, 0.45, 0.35);
    o
}

/// A disk drive spinning up: a low rumble that climbs and settles, wobbling at the speed of
/// the platter, then the head settles with a thump and a soft chord.
fn unlock() -> Vec<f32> {
    let mut o = buf(1.9);
    let spin = 1.1;
    let mut phase = 0.0f32;
    let mut wob = 0.0f32;
    for (i, s) in o.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        if t >= spin + 0.25 {
            break;
        }
        let rise = 1.0 - (-t * 2.6).exp(); // 0 -> 1, fast then slow
        let f = 26.0 + 44.0 * rise;
        phase += std::f32::consts::TAU * f / RATE as f32;
        wob += std::f32::consts::TAU * (4.0 + 13.0 * rise) / RATE as f32;
        let env = (t / 0.12).min(1.0) * if t > spin { (1.0 - (t - spin) / 0.25).max(0.0) } else { 1.0 };
        *s += 0.55 * env * (1.0 + 0.35 * wob.sin()) * (phase.sin() + 0.3 * (2.0 * phase).sin());
    }
    thump(&mut o, spin, 52.0, 0.9);
    tone(&mut o, spin + 0.08, 0.7, 82.4, 82.4, 0.45, 0.05, 3.2);
    tone(&mut o, spin + 0.2, 0.55, 110.0, 110.0, 0.35, 0.05, 3.8);
    o
}

fn lock() -> Vec<f32> {
    let mut o = buf(0.8);
    tone(&mut o, 0.0, 0.7, 110.0, 44.0, 0.8, 0.01, 3.2);
    thump(&mut o, 0.28, 46.0, 0.9);
    o
}

fn copy() -> Vec<f32> {
    let mut o = buf(0.25);
    thump(&mut o, 0.0, 78.0, 0.8);
    o
}

fn added() -> Vec<f32> {
    let mut o = buf(0.4);
    thump(&mut o, 0.0, 68.0, 0.7);
    thump(&mut o, 0.11, 88.0, 0.6);
    o
}

fn deleted() -> Vec<f32> {
    let mut o = buf(0.45);
    tone(&mut o, 0.0, 0.4, 95.0, 46.0, 0.8, 0.008, 6.0);
    o
}

fn error() -> Vec<f32> {
    let mut o = buf(0.7);
    tone(&mut o, 0.0, 0.3, 65.4, 65.4, 0.8, 0.01, 4.5);
    tone(&mut o, 0.2, 0.45, 49.0, 49.0, 0.9, 0.01, 4.0);
    o
}

fn done() -> Vec<f32> {
    let mut o = buf(0.8);
    thump(&mut o, 0.0, 62.0, 0.6);
    tone(&mut o, 0.08, 0.7, 55.0, 55.0, 0.5, 0.04, 3.5);
    tone(&mut o, 0.14, 0.64, 82.4, 82.4, 0.4, 0.04, 3.8);
    o
}
