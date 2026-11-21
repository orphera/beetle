//! What a key sound is like, for the neural arrangement (B41): how loud it
//! hits, how bright it is, how much of it is low, how long it rings. The app
//! measures each key sound once from its decoded samples; the training
//! script measures the training charts' sounds with this same function
//! (scratch/nn/keyfeat).

/// Measures of one sound: see `measure`.
pub type Sound = [f32; 4];

/// `stereo`: interleaved left/right samples at `rate` Hz. Gives
/// - the loudest 10 ms (RMS) in the first half second, dB (-100..0);
/// - zero crossings a second where it is loud (above a tenth of that peak,
///   first 200 ms), log2: higher is brighter or higher pitched;
/// - the share of the energy below about 200 Hz (first 200 ms), 0..1;
/// - how long until it falls 40 dB under its peak, log2 of seconds.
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
    [
        loud.clamp(-100.0, 0.0) as f32,
        (zcr + 1.0).log2() as f32,
        low_share as f32,
        secs.max(0.001).log2() as f32,
    ]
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
}
