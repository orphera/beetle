//! What a key sound is like: how loud it hits, how bright it is, how much of
//! it is low, how long it rings (for the neural arrangement, B41), and which
//! note it plays and how clearly (for the intent arrangement, B58: a sound
//! with a clear pitch is in the scale, one without is a drum). The app
//! measures each key sound once from its decoded samples; the training
//! script measures the training charts' sounds with this same function
//! (scratch/nn/keyfeat, which reads the first four).

/// Measures of one sound: see `measure`.
pub type Sound = [f32; 6];
/// The measures of a chart's key sounds, by key.
pub type Sounds = std::collections::HashMap<u16, Sound>;
/// `Sound` index of the pitch, a MIDI note number (0 when it has none).
pub const PITCH: usize = 4;
/// `Sound` index of how clearly the sound has its pitch, 0..1.
pub const CLARITY: usize = 5;

/// `stereo`: interleaved left/right samples at `rate` Hz. Gives
/// - the loudest 10 ms (RMS) in the first half second, dB (-100..0);
/// - zero crossings a second where it is loud (above a tenth of that peak,
///   first 200 ms), log2: higher is brighter or higher pitched;
/// - the share of the energy below about 200 Hz (first 200 ms), 0..1;
/// - how long until it falls 40 dB under its peak, log2 of seconds;
/// - its pitch and how clearly it has one (`tone`).
pub fn measure(stereo: &[f32], rate: u32) -> Sound {
    let rate = rate.max(1) as f64;
    let mono: Vec<f64> = stereo
        .chunks(2)
        .map(|c| c.iter().map(|&v| v as f64).sum::<f64>() / c.len() as f64)
        .collect();
    let win = ((rate * 0.01) as usize).max(1);
    let rms: Vec<f64> = mono
        .chunks(win)
        .map(|c| (c.iter().map(|v| v * v).sum::<f64>() / c.len() as f64).sqrt())
        .collect();
    let head = rms.len().min(50);
    let peak = rms[..head].iter().cloned().fold(0.0, f64::max);
    let loud = 20.0 * peak.max(1e-5).log10();
    // Ring: the last window still within 40 dB of the peak.
    let floor = peak * 0.01;
    let last = rms
        .iter()
        .rposition(|&r| r >= floor && peak > 0.0)
        .unwrap_or(0);
    let secs = (last + 1) as f64 * win as f64 / rate;
    let n = mono.len().min((rate * 0.2) as usize);
    let part = &mono[..n];
    let amp = part.iter().map(|v| v.abs()).fold(0.0, f64::max);
    let mut crossings = 0usize;
    let mut loud_len = 0usize;
    for w in part.windows(2) {
        if w[0].abs().max(w[1].abs()) >= amp * 0.1 {
            loud_len += 1;
            if (w[0] < 0.0) != (w[1] < 0.0) {
                crossings += 1;
            }
        }
    }
    let zcr = crossings as f64 / (loud_len.max(1) as f64 / rate);
    // One-pole low pass at 200 Hz.
    let a = 1.0 - (-2.0 * std::f64::consts::PI * 200.0 / rate).exp();
    let (mut lp, mut low, mut all) = (0.0, 0.0, 0.0);
    for &v in part {
        lp += a * (v - lp);
        low += lp * lp;
        all += v * v;
    }
    let low_share = if all > 0.0 { (low / all).min(1.0) } else { 0.0 };
    let (pitch, clarity) = tone(&mono, rate);
    [
        loud.clamp(-100.0, 0.0) as f32,
        (zcr + 1.0).log2() as f32,
        low_share as f32,
        secs.max(0.001).log2() as f32,
        pitch as f32,
        clarity as f32,
    ]
}

/// Lowest and highest pitch `tone` looks for, Hz.
const TONE_LOW_HZ: f64 = 55.0;
const TONE_HIGH_HZ: f64 = 1600.0;
/// Where `tone` listens: windows this long starting this far in (past the
/// attack, and later, where a sung vowel or a held note settles); the
/// clearest wins.
const TONE_FROM_S: [f64; 3] = [0.03, 0.1, 0.17];
const TONE_LEN_S: f64 = 0.064;
/// A sound too short for the first window (a sixteenth sliced out of a
/// synth line, AXION's are 0.1 s) is listened to here instead, from
/// just past its click, over a shorter window.
const TONE_SHORT_S: (f64, f64) = (0.008, 0.024);
const TONE_SHORT_TRUST: f64 = 0.75;
/// A later window counts only while the sound is still this loud against
/// the first (energy).
const TONE_TAIL: f64 = 0.01;
/// The rate `tone` works at, about (the samples are averaged down to it).
const TONE_RATE: f64 = 16000.0;
/// YIN's threshold: the first lag whose normalized difference falls under it.
const YIN_THRESHOLD: f64 = 0.15;

/// The pitch of `mono` (at `rate` Hz) as a MIDI note number, and how
/// clearly it has one (0..1, one minus YIN's normalized difference at the
/// period; de Cheveigne and Kawahara 2002), in the clearest of its windows.
/// (0, 0) when it is too short or silent.
pub fn tone(mono: &[f64], rate: f64) -> (f64, f64) {
    let down = (rate / TONE_RATE).floor().max(1.0) as usize;
    let r = rate / down as f64;
    let x: Vec<f64> = mono
        .chunks(down)
        .map(|c| c.iter().sum::<f64>() / c.len() as f64)
        .collect();
    let mut best = (0.0, 0.0);
    let mut first_energy = None;
    let at = |from: f64| x.get((from * r) as usize..).unwrap_or(&[]);
    for from in TONE_FROM_S {
        let Some((midi, clarity, energy)) = yin(at(from), r, TONE_LEN_S) else {
            if first_energy.is_none() {
                best = short_tone(&at, r);
            }
            break;
        };
        let first = *first_energy.get_or_insert(energy);
        if energy < first * TONE_TAIL {
            break;
        }
        if clarity > best.1 {
            best = (midi, clarity);
        }
    }
    best
}

/// A short sound's pitch (`TONE_SHORT_S`), its clearness trusted less
/// (`TONE_SHORT_TRUST`): a short window hears a pitch in a slice of a drum
/// loop too (Poppin' Shower's amen 0.6, AXION's synth slices 0.62 to 0.94).
fn short_tone<'a>(at: &impl Fn(f64) -> &'a [f64], r: f64) -> (f64, f64) {
    let (from, len) = TONE_SHORT_S;
    yin(at(from), r, len).map_or((0.0, 0.0), |(p, c, _)| (p, c * TONE_SHORT_TRUST))
}

/// YIN over one window at the start of `x` (at `r` Hz): the pitch, how
/// clear it is, and the window's energy; `None` when `x` is too short or
/// silent.
fn yin(x: &[f64], r: f64, len: f64) -> Option<(f64, f64, f64)> {
    let w = (len * r) as usize;
    let (min_lag, max_lag) = ((r / TONE_HIGH_HZ) as usize, (r / TONE_LOW_HZ) as usize);
    if min_lag < 2 || x.len() < w + max_lag + 2 {
        return None;
    }
    let energy: f64 = x[..w].iter().map(|v| v * v).sum::<f64>() / w as f64;
    if energy < 1e-8 {
        return None;
    }
    // Cumulative mean normalized difference for lags 1..=max_lag + 1.
    let mut cmnd = vec![1.0; max_lag + 2];
    let mut sum = 0.0;
    for t in 1..=max_lag + 1 {
        let d: f64 = (0..w).map(|j| (x[j] - x[j + t]).powi(2)).sum();
        sum += d;
        cmnd[t] = if sum > 0.0 { d * t as f64 / sum } else { 1.0 };
    }
    let mut found = None;
    let mut t = min_lag;
    while t <= max_lag {
        if cmnd[t] < YIN_THRESHOLD {
            while t < max_lag && cmnd[t + 1] < cmnd[t] {
                t += 1;
            }
            found = Some(t);
            break;
        }
        t += 1;
    }
    let t = found.unwrap_or_else(|| {
        (min_lag..=max_lag)
            .min_by(|&a, &b| cmnd[a].total_cmp(&cmnd[b]))
            .unwrap_or(min_lag)
    });
    // A parabola through the dip and its neighbours.
    let (a, b, c) = (cmnd[t - 1], cmnd[t], cmnd[t + 1]);
    let den = a - 2.0 * b + c;
    let shift = if den.abs() > 1e-12 {
        (0.5 * (a - c) / den).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let hz = r / (t as f64 + shift);
    let midi = 69.0 + 12.0 * (hz / 440.0).log2();
    Some((midi, (1.0 - b).clamp(0.0, 1.0), energy))
}

#[cfg(test)]
mod tests {
    use super::measure;

    fn tone(hz: f64, secs: f64, amp: f64) -> Vec<f32> {
        let rate = 44100.0;
        (0..(rate * secs) as usize)
            .flat_map(|i| {
                let t = i as f64 / rate;
                let v =
                    (amp * (2.0 * std::f64::consts::PI * hz * t).sin() * (-t * 4.0).exp()) as f32;
                [v, v]
            })
            .collect()
    }

    #[test]
    fn a_low_loud_long_tone_measures_so() {
        let low = measure(&tone(80.0, 1.0, 0.9), 44100);
        let high = measure(&tone(3000.0, 0.3, 0.1), 44100);
        assert!(low[0] > high[0], "loudness {low:?} {high:?}");
        assert!(low[1] < high[1], "brightness");
        assert!(low[2] > 0.5 && high[2] < 0.1, "low share");
        assert!(low[3] > high[3], "length");
        assert_eq!(measure(&[], 44100)[0], -100.0);
    }

    #[test]
    fn a_tone_has_its_pitch_and_a_noise_has_none() {
        use super::{CLARITY, PITCH};
        for (hz, midi) in [(110.0, 45.0), (440.0, 69.0), (987.77, 83.0)] {
            let m = measure(&tone(hz, 0.5, 0.5), 44100);
            assert!((m[PITCH] - midi).abs() < 0.3, "{hz} Hz: {m:?}");
            assert!(m[CLARITY] > 0.9, "{hz} Hz: {m:?}");
        }
        let mut rng = crate::SplitMix64::new(7);
        let noise: Vec<f32> = (0..22050)
            .flat_map(|_| {
                let v = (rng.next_unit() * 2.0 - 1.0) as f32 * 0.5;
                [v, v]
            })
            .collect();
        let m = measure(&noise, 44100);
        assert!(m[CLARITY] < 0.5, "noise: {m:?}");
        // A sixteenth's slice is heard from its start; a click is too short.
        let m = measure(&tone(440.0, 0.06, 0.5), 44100);
        assert!((m[PITCH] - 69.0).abs() < 0.3 && m[CLARITY] > 0.7, "{m:?}");
        assert_eq!(measure(&tone(440.0, 0.02, 0.5), 44100)[CLARITY], 0.0);
    }
}
