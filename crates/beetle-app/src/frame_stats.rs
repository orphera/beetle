//! `BEETLE_FRAME_STATS=1`: every 5 s of gameplay, prints where the frames'
//! time went, phase by phase, and which phase led the slow frames (B37).
//! Render thread only; off, each call is one cached flag check.

use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub enum Phase {
    /// Input, judging and the play's tick (includes `Video`).
    Tick,
    /// The BGA videos' `update` (frames handed over by their decoders).
    Video,
    /// BGA textures: premultiplying and uploading changed video frames.
    Upload,
    /// Building the frame's UI.
    Draw,
    /// Submitting the UI to Direct3D.
    Submit,
    /// Presenting the backbuffer (waits for vsync when it is on).
    Present,
}

const PHASES: usize = 6;
const NAMES: [&str; PHASES] = ["tick", "video", "upload", "draw", "submit", "present"];
/// A frame this long after the one before is slow (60 fps is 16.7 ms).
const SLOW: Duration = Duration::from_millis(25);
const REPORT: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Stats {
    started: Option<Instant>,
    last_frame: Option<Instant>,
    frames: u64,
    interval_total: Duration,
    interval_max: Duration,
    slow: u64,
    /// For each phase, the slow frames in which it took the longest.
    slow_led: [u64; PHASES],
    current: [Duration; PHASES],
    total: [Duration; PHASES],
    max: [Duration; PHASES],
}

thread_local! {
    static STATS: RefCell<Stats> = RefCell::new(Stats::default());
}

pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BEETLE_FRAME_STATS").is_some_and(|v| v != "0"))
}

/// Adds `elapsed` to `phase` of the frame being made.
pub fn add(phase: Phase, elapsed: Duration) {
    if enabled() {
        STATS.with(|s| s.borrow_mut().current[phase as usize] += elapsed);
    }
}

/// Runs `f`, counting its time to `phase`.
pub fn time<T>(phase: Phase, f: impl FnOnce() -> T) -> T {
    if !enabled() {
        return f();
    }
    let started = Instant::now();
    let out = f();
    add(phase, started.elapsed());
    out
}

/// Ends a gameplay frame (after it is presented).
pub fn frame_end() {
    if !enabled() {
        return;
    }
    STATS.with(|s| {
        let mut s = s.borrow_mut();
        let now = Instant::now();
        let current = std::mem::take(&mut s.current);
        let interval = s.last_frame.map(|t| now - t);
        s.last_frame = Some(now);
        // The first frame of a play has no frame before it.
        let Some(interval) = interval.filter(|i| *i < Duration::from_secs(1)) else {
            return;
        };
        s.started.get_or_insert(now);
        s.frames += 1;
        s.interval_total += interval;
        s.interval_max = s.interval_max.max(interval);
        for p in 0..PHASES {
            s.total[p] += current[p];
            s.max[p] = s.max[p].max(current[p]);
        }
        if interval >= SLOW {
            s.slow += 1;
            // Video is part of Tick; name it when it is most of it.
            let mut led = (0..PHASES)
                .filter(|&p| p != Phase::Video as usize)
                .max_by_key(|&p| current[p])
                .unwrap_or(0);
            if led == Phase::Tick as usize && current[Phase::Video as usize] * 2 > current[led] {
                led = Phase::Video as usize;
            }
            s.slow_led[led] += 1;
        }
        if now - s.started.unwrap_or(now) >= REPORT {
            println!("{}", report(&s));
            *s = Stats {
                last_frame: s.last_frame,
                ..Stats::default()
            };
        }
    });
}

fn report(s: &Stats) -> String {
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let n = s.frames.max(1) as f64;
    let mut out = format!(
        "[frame] frames={} interval_avg_ms={:.2} interval_max_ms={:.2} slow={}",
        s.frames,
        ms(s.interval_total) / n,
        ms(s.interval_max),
        s.slow
    );
    for p in 0..PHASES {
        out += &format!(
            " | {} avg={:.2} max={:.2}",
            NAMES[p],
            ms(s.total[p]) / n,
            ms(s.max[p])
        );
        if s.slow_led[p] > 0 {
            out += &format!(" led={}", s.slow_led[p]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_names_each_phase_and_the_slow_frames_it_led() {
        let mut s = Stats {
            frames: 2,
            interval_total: Duration::from_millis(50),
            interval_max: Duration::from_millis(33),
            slow: 1,
            ..Stats::default()
        };
        s.total[Phase::Upload as usize] = Duration::from_millis(20);
        s.max[Phase::Upload as usize] = Duration::from_millis(18);
        s.slow_led[Phase::Upload as usize] = 1;
        let r = report(&s);
        assert!(
            r.starts_with("[frame] frames=2 interval_avg_ms=25.00 interval_max_ms=33.00 slow=1")
        );
        assert!(r.contains("| upload avg=10.00 max=18.00 led=1"), "{r}");
        assert!(
            r.contains("| present avg=0.00 max=0.00 |") || r.ends_with("present avg=0.00 max=0.00")
        );
    }
}
