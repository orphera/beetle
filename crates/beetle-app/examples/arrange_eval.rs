//! Checks 8-lane arrangements of keyboard charts for the defects a player
//! feels at once (`docs/plans/2026-12-10-arrange-eval-criteria.md`, part 1):
//! one-hand trills, trigger trills, another sound hit again on a lane, anchors,
//! chords one hand cannot hold, a crowded opening, notes with no sound. (A
//! quick pair on one hand while the other rests is not one: DJMAX's 8B
//! charts have 65 in 1000 notes, and the arrangements players disliked fewer.) Each chart is arranged as the app arranges it (`arrange_chart`,
//! with its key sounds decoded and measured), once for each preset.
//!
//! `cargo run --release -p beetle-app --example arrange_eval -- <chart>...`
//!
//! - `PRESETS=auto,flow,int` picks the arrangements (default: auto, flow, cp,
//!   pat, nn, orig, int). Two more check the checks, both made from `flow`:
//!   `rand` lays each time's notes on random lanes, `mirror` mirrors bars at
//!   random.
//! - `PRESETS=chart` checks an 8K chart as it is (a hand-made one: the
//!   DJMAX 8B charts `scratch/eval/ez_to_bms.py` writes, with no sounds).
//! - `BARS=1` lists the bars of each defect; `QUIET=1` prints the sums only.

#[allow(dead_code)]
#[path = "../src/arrange_chart.rs"]
mod arrange_chart;

use beetle_audio::SampleBank;
use beetle_core::{BmsChart, NoteType, PlayMode, TimingModel};
use chart_arrange::sound::{CLARITY, PITCH};
use chart_arrange::{Arrange, Preset};
use std::collections::BTreeMap;
use std::path::Path;

/// A sixteenth and an eighth, in beats.
const B16: f64 = 0.25;
const B8: f64 = 0.5;
const EPS: f64 = 1e-4;
/// Notes from which an alternation is a trill, and a run on one lane an
/// anchor (more than this many).
const TRILL_MIN: usize = 6;
const ANCHOR_MAX: usize = 4;
/// How clearly a sound has its pitch for it to be a tone, not a drum
/// (`intent.rs`'s `TONE`).
const TONE: f32 = 0.5;
/// The share of the song that is its opening, and how much busier than
/// the rest it may be (notes, triggers a beat; about DJMAX's 90th
/// percentile).
const EARLY: f64 = 0.25;
const OPEN_NOTES: f64 = 1.15;
const OPEN_TRIGGERS: f64 = 2.0;

/// A placed note: beat, bar, lane (0 the left trigger, 1 to 6 the keys, 7
/// the right trigger) and sound (0 for none).
#[derive(Clone, Copy)]
struct P {
    beat: f64,
    bar: u32,
    lane: u8,
    wav: u16,
}

fn hand(lane: u8) -> usize {
    (lane >= 4) as usize
}

fn is_trigger(lane: u8) -> bool {
    lane == 0 || lane == 7
}

/// The chart's playable notes on the 8 lanes, by beat then lane.
fn placed(chart: &BmsChart, timing: &TimingModel) -> Vec<P> {
    let lanes = PlayMode::Keys8.restricted_lanes().unwrap_or(&[]);
    let mut out: Vec<P> = chart
        .notes
        .iter()
        .filter(|n| matches!(n.note_type, NoteType::Tap | NoteType::LongNoteStart))
        .filter_map(|n| {
            Some(P {
                beat: timing.beat_position(n.measure, n.fraction),
                bar: n.measure,
                lane: lanes.iter().position(|&l| l == n.lane)? as u8,
                wav: n.wav_id.map_or(0, |w| w.0),
            })
        })
        .collect();
    out.sort_by(|a, b| a.beat.total_cmp(&b.beat).then(a.lane.cmp(&b.lane)));
    out
}

/// The notes in groups of one time each.
fn times(ps: &[P]) -> Vec<&[P]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < ps.len() {
        let n = ps[i..]
            .iter()
            .take_while(|p| p.beat - ps[i].beat < EPS)
            .count();
        out.push(&ps[i..i + n]);
        i += n;
    }
    out
}

/// What was found: each defect's count and its bars.
#[derive(Default)]
struct Found {
    notes: usize,
    triggers: usize,
    defects: BTreeMap<&'static str, Vec<u32>>,
    /// The opening against the rest: triggers and notes per beat.
    early: [f64; 2],
}

impl Found {
    fn add(&mut self, name: &'static str, bar: u32) {
        self.defects.entry(name).or_default().push(bar);
    }
}

const NAMES: [&str; 9] = [
    "1hand-trill",
    "trig-trill",
    "trig-trill-early",
    "roll-notes",
    "jack-other",
    "anchor",
    "4-lane-hand",
    "silent",
    "crowded-open",
];

/// Alternations of two lanes, a sixteenth apart or closer, `TRILL_MIN`
/// notes or more: each one's first bar and its notes.
fn trills(seq: &[P]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut s = 0;
    while s + 1 < seq.len() {
        let mut e = s + 1;
        while e < seq.len()
            && seq[e].beat - seq[e - 1].beat <= B16 + EPS
            && seq[e].lane != seq[e - 1].lane
            && (e < s + 2 || seq[e].lane == seq[e - 2].lane)
        {
            e += 1;
        }
        if e - s >= TRILL_MIN {
            out.push((s, e));
            s = e;
        } else {
            s += 1;
        }
    }
    out
}

/// How far two hits of one instrument may differ in loudness (dB),
/// brightness, low share and length (`intent.rs`'s `ALIKE`).
const ALIKE: [f32; 4] = [4.0, 1.0, 0.12, 0.8];

/// Are `a` and `b` the same sound to the ear: one key, or one instrument on
/// one note (a line sliced into a file a hit, AXION)? `None` when the chart
/// has no sounds to hear.
fn same(sounds: &chart_arrange::Sounds, a: u16, b: u16) -> Option<bool> {
    if a == b {
        return Some(true);
    }
    let (x, y) = (sounds.get(&a)?, sounds.get(&b)?);
    let alike = (0..4).all(|m| (x[m] - y[m]).abs() <= ALIKE[m]);
    let tone = |s: &chart_arrange::sound::Sound| s[CLARITY] >= TONE;
    let pitch = match (tone(x), tone(y)) {
        (true, true) => (x[PITCH] - y[PITCH]).abs() < 0.5,
        (false, false) => true,
        _ => false,
    };
    Some(alike && pitch)
}

fn check(ps: &[P], sounds: &chart_arrange::Sounds) -> Found {
    // A chart with no sounds (a DJMAX chart from its pattern page): what
    // needs them is not checked, and an anchor is one whatever it plays.
    let heard = !sounds.is_empty();
    let mut f = Found {
        notes: ps.len(),
        triggers: ps.iter().filter(|p| is_trigger(p.lane)).count(),
        ..Found::default()
    };
    let ts = times(ps);
    let (first, last) = match (ps.first(), ps.last()) {
        (Some(a), Some(b)) => (a.beat, b.beat),
        _ => return f,
    };
    let early_end = first + (last - first) * EARLY;
    let tone = |p: &P| sounds.get(&p.wav).is_some_and(|s| s[CLARITY] >= TONE);

    // One-hand trills: each hand's single notes on its keys.
    for h in 0..2 {
        let seq: Vec<P> = ts
            .iter()
            .filter_map(|t| {
                let mine: Vec<&P> = t.iter().filter(|p| hand(p.lane) == h).collect();
                (mine.len() == 1).then(|| *mine[0])
            })
            .collect();
        // A hand's notes on the trigger break its key trill.
        for run in seq.split(|p| is_trigger(p.lane)) {
            for (s, _) in trills(run) {
                f.add("1hand-trill", run[s].bar);
            }
        }
    }
    // Trigger trills: fine on a drum roll after the opening.
    let trig: Vec<P> = ps.iter().filter(|p| is_trigger(p.lane)).copied().collect();
    for (s, e) in trills(&trig) {
        let drums = heard && trig[s..e].iter().filter(|p| !tone(p)).count() * 2 > e - s;
        if trig[s].beat < early_end {
            f.add("trig-trill-early", trig[s].bar);
        } else if !drums {
            f.add("trig-trill", trig[s].bar);
        } else {
            // Not a defect, but counted (notes): DJMAX's 8B charts have none,
            // and an arranger that hears a line as drums makes many.
            for p in &trig[s..e] {
                f.add("roll-notes", p.bar);
            }
        }
    }
    // Each lane: another sound an eighth or sooner after with nothing of
    // the hand between (a jack, not a trill), and anchors.
    for lane in 0..8u8 {
        let seq: Vec<&P> = ps.iter().filter(|p| p.lane == lane).collect();
        for w in seq.windows(2) {
            let (a, b) = (w[0], w[1]);
            let between = ps.iter().any(|p| {
                hand(p.lane) == hand(lane) && p.beat > a.beat + EPS && p.beat < b.beat - EPS
            });
            if b.beat - a.beat <= B8 + EPS && !between && same(sounds, a.wav, b.wav) == Some(false)
            {
                f.add("jack-other", b.bar);
            }
        }
        let mut s = 0;
        while s < seq.len() {
            let mut e = s + 1;
            while e < seq.len() && seq[e].beat - seq[e - 1].beat <= B8 + EPS {
                e += 1;
            }
            let one_sound = heard
                && seq[s..e]
                    .iter()
                    .all(|p| same(sounds, seq[s].wav, p.wav) == Some(true));
            if e - s > ANCHOR_MAX && !one_sound {
                f.add("anchor", seq[s].bar);
            }
            s = e;
        }
    }
    // One hand on all four of its lanes at once.
    for t in &ts {
        for h in 0..2 {
            if t.iter().filter(|p| hand(p.lane) == h).count() >= 4 {
                f.add("4-lane-hand", t[0].bar);
            }
        }
    }
    for p in ps.iter().filter(|p| heard && p.wav == 0) {
        f.add("silent", p.bar);
    }
    // The opening against the rest: triggers and notes per beat, as a
    // ratio. DJMAX's 8B charts: notes 0.92 at the median and 1.12 at the
    // 90th percentile, triggers about 0.3 and 2.
    let rate = |a: f64, b: f64| {
        let (mut notes, mut trig) = (0.0, 0.0);
        for p in ps.iter().filter(|p| p.beat >= a && p.beat < b) {
            notes += 1.0;
            trig += is_trigger(p.lane) as u8 as f64;
        }
        let beats = (b - a).max(1.0);
        (trig / beats, notes / beats)
    };
    let (et, en) = rate(first, early_end);
    let (lt, ln) = rate(early_end, last + EPS);
    let ratio = |e: f64, l: f64| {
        if l > 0.0 {
            e / l
        } else if e > 0.0 {
            9.0
        } else {
            0.0
        }
    };
    f.early = [ratio(et, lt), ratio(en, ln)];
    if f.early[1] > OPEN_NOTES || f.early[0] > OPEN_TRIGGERS && et >= 0.25 {
        f.add("crowded-open", ps[0].bar);
    }
    f
}

/// `ps` (as laid by `flow`) broken on purpose, to check the checks:
/// `rand` puts each time's notes on random lanes, `mirror` mirrors whole
/// bars at random. The same seed each run.
fn broken(ps: &[P], how: &str) -> Vec<P> {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut out: Vec<P> = Vec::with_capacity(ps.len());
    match how {
        "rand" => {
            for t in times(ps) {
                let mut lanes: Vec<u8> = (0..8).collect();
                for i in (1..lanes.len()).rev() {
                    lanes.swap(i, next() as usize % (i + 1));
                }
                for (p, &l) in t.iter().zip(&lanes) {
                    out.push(P { lane: l, ..*p });
                }
            }
        }
        _ => {
            let mut flip: BTreeMap<u32, bool> = BTreeMap::new();
            for p in ps {
                let m = *flip.entry(p.bar).or_insert_with(|| next() % 2 == 0);
                out.push(P {
                    lane: if m { 7 - p.lane } else { p.lane },
                    ..*p
                });
            }
        }
    }
    out.sort_by(|a, b| a.beat.total_cmp(&b.beat).then(a.lane.cmp(&b.lane)));
    out
}

fn arrangement(name: &str) -> Option<Arrange> {
    if name == "auto" {
        return Some(Arrange {
            lanes: 8,
            auto: true,
            ..Default::default()
        });
    }
    Preset::parse(name).map(|p| p.arrange(8))
}

fn main() {
    let charts: Vec<String> = std::env::args().skip(1).collect();
    if charts.is_empty() {
        eprintln!("usage: arrange_eval <chart>...");
        std::process::exit(2);
    }
    let presets: Vec<String> = std::env::var("PRESETS")
        .unwrap_or_else(|_| "auto,flow,cp,pat,nn,orig,int".into())
        .split(',')
        .map(str::to_owned)
        .collect();
    let bars = std::env::var("BARS").is_ok();
    let quiet = std::env::var("QUIET").is_ok();
    // Sums over the charts, by preset, and each chart's rates.
    let mut total: BTreeMap<String, (usize, [usize; 9], Vec<[f64; 9]>)> = BTreeMap::new();

    for path in &charts {
        let path = Path::new(path);
        let Ok(bytes) = std::fs::read(path) else {
            eprintln!("{}: unreadable", path.display());
            continue;
        };
        let text = beetle_core::decode_bms_text(&bytes);
        let Ok(chart) = beetle_core::parse_bms_with_seed(&text, 0) else {
            eprintln!("{}: not a chart", path.display());
            continue;
        };
        let timing = TimingModel::from_chart(&chart);
        let is_pms = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pms"));
        let mode = chart.detect_play_mode_with_hint(is_pms);
        let dir = path.parent().unwrap_or(Path::new("."));
        let (bank, _) = SampleBank::load_chart_soundbank(&chart, dir);
        let sounds = arrange_chart::measure_sounds(&chart, &bank);
        let name = path
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned());
        if !quiet {
            println!(
                "== {} ({}, {} notes)",
                name, chart.header.title, chart.total_notes_count
            );
        }
        if !quiet || std::ptr::eq(path, Path::new(&charts[0])) {
            println!(
                "{:<8} {:>5} {:>5}  {}  open t n",
                "preset",
                "notes",
                "trig",
                NAMES.map(|n| format!("{n:>6.6}")).join(" ")
            );
        }
        let lay = |a: &Arrange| {
            arrange_chart::arrange_chart(
                &chart,
                &timing,
                mode,
                chart.header.difficulty,
                a,
                Some(&sounds),
            )
            .map(|c| placed(&c, &timing))
        };
        let flow = presets
            .iter()
            .any(|p| p == "rand" || p == "mirror")
            .then(|| arrangement("flow").and_then(|a| lay(&a)))
            .flatten();
        for preset in &presets {
            let ps = match preset.as_str() {
                "chart" => (mode == PlayMode::Keys8).then(|| placed(&chart, &timing)),
                "rand" | "mirror" => flow.as_ref().map(|ps| broken(ps, preset)),
                _ => arrangement(preset).and_then(|a| lay(&a)),
            };
            let Some(ps) = ps else {
                if !quiet {
                    println!("{preset:<8} (not arranged)");
                }
                continue;
            };
            let f = check(&ps, &sounds);
            let counts = NAMES.map(|n| f.defects.get(n).map_or(0, Vec::len));
            if !quiet {
                println!(
                    "{:<8} {:>5} {:>4}%  {}  {:.2} {:.2}",
                    preset,
                    f.notes,
                    f.triggers * 100 / f.notes.max(1),
                    counts.map(|c| format!("{c:>6}")).join(" "),
                    f.early[0],
                    f.early[1],
                );
            }
            if bars && !quiet {
                for (n, bs) in &f.defects {
                    let mut bs = bs.clone();
                    bs.dedup();
                    let list: Vec<String> = bs.iter().take(24).map(u32::to_string).collect();
                    println!("    {n}: {}", list.join(" "));
                }
            }
            let t = total.entry(preset.clone()).or_default();
            t.0 += f.notes;
            for (sum, c) in t.1.iter_mut().zip(counts) {
                *sum += c;
            }
            t.2.push(counts.map(|c| c as f64 * 1000.0 / f.notes.max(1) as f64));
        }
    }
    // Per 1000 notes over all the charts, then the median and the 90th
    // percentile of the charts' own rates.
    println!(
        "== {} charts, per 1000 notes: all, chart p50, chart p90",
        charts.len()
    );
    for preset in &presets {
        let Some((notes, counts, rates)) = total.get(preset) else {
            continue;
        };
        let all = counts.map(|c| c as f64 * 1000.0 / (*notes).max(1) as f64);
        let pct = |q: f64| {
            std::array::from_fn::<f64, 9, _>(|k| {
                let mut v: Vec<f64> = rates.iter().map(|r| r[k]).collect();
                v.sort_by(f64::total_cmp);
                v[((v.len() - 1) as f64 * q).round() as usize]
            })
        };
        for (label, row) in [("", all), ("p50", pct(0.5)), ("p90", pct(0.9))] {
            if !label.is_empty() && rates.len() < 2 {
                continue;
            }
            println!(
                "{:<8} {:>6}        {}",
                if label.is_empty() {
                    preset.as_str()
                } else {
                    label
                },
                if label.is_empty() {
                    notes.to_string()
                } else {
                    String::new()
                },
                row.map(|x| format!("{x:>6.1}")).join(" ")
            );
        }
    }
}
