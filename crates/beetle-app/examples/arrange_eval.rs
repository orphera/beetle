//! Checks 4-, 6- and 8-lane arrangements of keyboard and GFDM charts for the defects a player
//! feels at once (`docs/plans/2026-12-10-arrange-eval-criteria.md`, part 1):
//! one-hand trills, trigger trills, another sound hit again on a lane, anchors,
//! chords one hand cannot hold, a crowded opening, notes with no sound. (A
//! quick pair on one hand while the other rests is not one: DJMAX's 8B
//! //! charts have 65 in 1000 notes, and the arrangements players disliked
//! fewer.) Each chart is arranged as the app arranges it (`arrange_chart`, or
//! the disc plugin for GFDM, with its key sounds decoded and measured), once
//! for each preset.
//!
//! `cargo run --release -p beetle-app --example arrange_eval -- <chart>...`
//!
//! - `PRESETS=auto,cp,int` picks the arrangements (default: auto, cp, orig,
//!   int; `flow` is auto's rules as they are). Two more check the checks,
//!   both made from `flow`:
//!   `rand` lays each time's notes on random lanes, `mirror` mirrors bars at
//!   random.
//! - `PRESETS=chart` checks an 8K chart as it is (a hand-made one: the
//!   DJMAX 8B charts `scratch/eval/ez_to_bms.py` writes, with no sounds).
//! - `LANES=4` or `6` checks those arrangements (default 8). Triggers, and
//!   one hand on all its lanes, are only where a hand has three lanes or more.
//! - `GFDM=<disc image>` checks GFDM charts arranged by the disc plugin
//!   (`gfdm`).
//! - `src` (8 lanes) is the original's own lanes, scratch and seven keys.
//! - `HASH=1` prints a hash of each preset's laid notes for each chart.
//! - `DUMP_WAV=1` adds the original's key sounds to `DUMP`.
//! - `SOUNDS=0K,0L` prints those key sounds as measured.
//! - `BARS=1` lists the bars of each defect; `QUIET=1` prints the sums only;
//!   `DUMP=34-36` prints those bars note by note, the original beside each
//!   arrangement.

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
/// the rest it may be in triggers a beat (about DJMAX's 90th percentile).
const EARLY: f64 = 0.25;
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

/// The lane count checked (`LANES`, 4, 6 or 8).
fn lane_count() -> u8 {
    static LANES: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *LANES.get_or_init(|| {
        std::env::var("LANES")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|n| [4, 6, 8].contains(n))
            .unwrap_or(8)
    })
}

fn mode() -> PlayMode {
    arrange_chart::arranged_mode(lane_count())
}

/// The left hand (0) has the lanes' left half, the trigger with it on 8.
fn hand(lane: u8) -> usize {
    (lane >= lane_count() / 2) as usize
}

fn is_trigger(lane: u8) -> bool {
    lane_count() == 8 && (lane == 0 || lane == 7)
}

/// The chart's playable notes on the lanes, by beat then lane.
fn placed(chart: &BmsChart, timing: &TimingModel) -> Vec<P> {
    let lanes = mode().restricted_lanes().unwrap_or(&[]);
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
    /// Notes per beat over the chart.
    density: f64,
}

impl Found {
    fn add(&mut self, name: &'static str, bar: u32) {
        self.defects.entry(name).or_default().push(bar);
    }
}

const NAMES: [&str; 12] = [
    "1hand-trill",
    "jumptrill",
    "trig-trill",
    "trig-trill-early",
    "roll-notes",
    "jack-other",
    "jack8",
    "jack16",
    "anchor",
    "full-hand",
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

    // One-hand trills: each hand's single notes on its keys. Where the other
    // hand hits with most of them, both hands trill together (a jumptrill,
    // as a stream of two-note chords on 4 lanes must be): counted apart.
    let both = |beat: f64, h: usize| {
        ps.iter()
            .any(|p| hand(p.lane) != h && (p.beat - beat).abs() < EPS)
    };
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
            for (s, e) in trills(run) {
                let with = run[s..e].iter().filter(|p| both(p.beat, h)).count();
                if with * 2 > e - s {
                    // One count for the two hands' trill.
                    if h == 0 {
                        f.add("jumptrill", run[s].bar);
                    }
                } else {
                    f.add("1hand-trill", run[s].bar);
                }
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
    for lane in 0..lane_count() {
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
            // The same without the sounds, to set beside hand-made charts
            // (which have none): an eighth or sooner, and a sixteenth or sooner.
            if b.beat - a.beat <= B8 + EPS && !between {
                f.add("jack8", b.bar);
                if b.beat - a.beat <= B16 + EPS {
                    f.add("jack16", b.bar);
                }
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
    // One hand on all its lanes at once, where it has three or more.
    let per_hand = lane_count() as usize / 2;
    for t in &ts {
        for h in 0..2 {
            if per_hand >= 3 && t.iter().filter(|p| hand(p.lane) == h).count() >= per_hand {
                f.add("full-hand", t[0].bar);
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
    if let (Some(a), Some(b)) = (ps.first(), ps.last()) {
        f.density = ps.len() as f64 / (b.beat - a.beat).max(1.0);
    }
    // Only the triggers count: an arrangement keeps the notes, so how busy
    // the opening is in notes is the song's, not the arranger's.
    if f.early[0] > OPEN_TRIGGERS && et >= 0.25 {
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
                let mut lanes: Vec<u8> = (0..lane_count()).collect();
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
                    lane: if m { lane_count() - 1 - p.lane } else { p.lane },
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
            lanes: lane_count(),
            auto: true,
            ..Default::default()
        });
    }
    // An arrangement key (`4k+hand+split...`) as it is.
    if name.contains('+') {
        return Arrange::parse(name);
    }
    Preset::parse(name).map(|p| p.arrange(lane_count()))
}

/// The notes of bars `from` to `to`, a line a time: the original's lanes
/// (scratch then keys, by the key's number), then each arrangement's.
fn dump(from: u32, to: u32, original: Option<&[P]>, laid: &[(String, Vec<P>)]) {
    let pick = |ps: &[P]| -> Vec<P> {
        ps.iter()
            .filter(|p| p.bar >= from && p.bar <= to)
            .copied()
            .collect()
    };
    let orig = original.map(pick).unwrap_or_default();
    let sets: Vec<Vec<P>> = laid.iter().map(|(_, ps)| pick(ps)).collect();
    let mut beats: Vec<(f64, u32)> = orig
        .iter()
        .chain(sets.iter().flatten())
        .map(|p| (p.beat, p.bar))
        .collect();
    beats.sort_by(|a, b| a.0.total_cmp(&b.0));
    beats.dedup_by(|a, b| (a.0 - b.0).abs() < EPS);
    let row = |ps: &[P], beat: f64, width: u8, mark: &dyn Fn(u8) -> char| -> String {
        (0..width)
            .map(|l| {
                if ps
                    .iter()
                    .any(|p| p.lane == l && (p.beat - beat).abs() < EPS)
                {
                    mark(l)
                } else {
                    '.'
                }
            })
            .collect()
    };
    let head: Vec<String> = laid
        .iter()
        .map(|(n, _)| format!("{n:<w$}", w = lane_count() as usize))
        .collect();
    println!("  bar  beat  orig      {}", head.join(" "));
    for (beat, bar) in beats {
        let o = row(&orig, beat, 8, &|l| {
            if l == 0 {
                'S'
            } else {
                (b'0' + l) as char
            }
        });
        let a: Vec<String> = sets
            .iter()
            .map(|ps| row(ps, beat, lane_count(), &|_| 'x'))
            .collect();
        // `DUMP_WAV=1`: the original's key sounds at the end, base 36.
        let wavs: String = if std::env::var("DUMP_WAV").is_ok() {
            orig.iter()
                .filter(|p| (p.beat - beat).abs() < EPS)
                .map(|p| format!(" {}", base36(p.wav)))
                .collect()
        } else {
            String::new()
        };
        println!("  {bar:>3} {beat:>6.2}  {o}  {}{wavs}", a.join(" "));
    }
}

/// A key sound's id as the chart writes it.
fn base36(v: u16) -> String {
    let d = |x: u16| char::from_digit(x as u32, 36).unwrap().to_ascii_uppercase();
    format!("{}{}", d(v / 36 % 36), d(v % 36))
}

/// The sums over the charts, by preset, and how to print.
struct Report {
    /// `DUMP=from-to`: the bars to print note by note.
    dump: Option<(u32, u32)>,
    presets: Vec<String>,
    bars: bool,
    quiet: bool,
    headed: bool,
    charts: usize,
    total: BTreeMap<String, (usize, [usize; 12], Vec<[f64; 12]>)>,
}

impl Report {
    /// Checks one chart in each preset `lay` lays it by (`None`: not
    /// arranged). `rand` and `mirror` break `flow`.
    fn chart(
        &mut self,
        title: &str,
        sounds: &chart_arrange::Sounds,
        original: Option<Vec<P>>,
        lay: &dyn Fn(&str) -> Option<Vec<P>>,
    ) {
        let mut laid: Vec<(String, Vec<P>)> = Vec::new();
        self.charts += 1;
        if !self.quiet {
            println!("== {title}");
        }
        if !self.quiet || !self.headed {
            self.headed = true;
            println!(
                "{:<8} {:>5} {:>5}  {}  open t n  n/beat",
                "preset",
                "notes",
                "trig",
                NAMES.map(|n| format!("{n:>6.6}")).join(" ")
            );
        }
        let broken_ones = self.presets.iter().any(|p| p == "rand" || p == "mirror");
        let flow = if broken_ones { lay("flow") } else { None };
        for preset in self.presets.clone() {
            let ps = match preset.as_str() {
                "rand" | "mirror" => flow.as_ref().map(|ps| broken(ps, &preset)),
                _ => lay(&preset),
            };
            let Some(ps) = ps else {
                if !self.quiet {
                    println!("{preset:<8} (not arranged)");
                }
                continue;
            };
            // `HASH=1`: a hash of the laid notes, to see an arrangement is
            // laid as before to the byte.
            if std::env::var("HASH").is_ok() {
                let mut h: u64 = 0xcbf2_9ce4_8422_2325;
                for p in &ps {
                    for x in [p.beat.to_bits(), p.lane as u64, p.wav as u64] {
                        h = (h ^ x).wrapping_mul(0x100_0000_01b3);
                    }
                }
                println!("hash {preset} {title} {h:016x}");
            }
            let f = check(&ps, sounds);
            let counts = NAMES.map(|n| f.defects.get(n).map_or(0, Vec::len));
            if self.dump.is_some() {
                laid.push((preset.clone(), ps.clone()));
            }
            if !self.quiet {
                println!(
                    "{:<8} {:>5} {:>4}%  {}  {:.2} {:.2}  {:.2}",
                    preset,
                    f.notes,
                    f.triggers * 100 / f.notes.max(1),
                    counts.map(|c| format!("{c:>6}")).join(" "),
                    f.early[0],
                    f.early[1],
                    f.density,
                );
                if self.bars {
                    for (n, bs) in &f.defects {
                        let mut bs = bs.clone();
                        bs.dedup();
                        let list: Vec<String> = bs.iter().take(24).map(u32::to_string).collect();
                        println!("    {n}: {}", list.join(" "));
                    }
                }
            }
            let t = self.total.entry(preset.clone()).or_default();
            t.0 += f.notes;
            for (sum, c) in t.1.iter_mut().zip(counts) {
                *sum += c;
            }
            t.2.push(counts.map(|c| c as f64 * 1000.0 / f.notes.max(1) as f64));
        }
        if let Some((from, to)) = self.dump {
            dump(from, to, original.as_deref(), &laid);
        }
    }

    /// Per 1000 notes over all the charts, then the median and the 90th
    /// percentile of the charts' own rates.
    fn sums(&self) {
        println!(
            "== {} charts, {} lanes, per 1000 notes: all, chart p50, chart p90",
            self.charts,
            lane_count()
        );
        for preset in &self.presets {
            let Some((notes, counts, rates)) = self.total.get(preset) else {
                continue;
            };
            let all = counts.map(|c| c as f64 * 1000.0 / (*notes).max(1) as f64);
            let pct = |q: f64| {
                std::array::from_fn::<f64, 12, _>(|k| {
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
}

/// A BMS chart file, arranged as the app arranges it.
fn bms_file(report: &mut Report, path: &Path) {
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("{}: unreadable", path.display());
        return;
    };
    let text = beetle_core::decode_bms_text(&bytes);
    let Ok(chart) = beetle_core::parse_bms_with_seed(&text, 0) else {
        eprintln!("{}: not a chart", path.display());
        return;
    };
    let timing = TimingModel::from_chart(&chart);
    let is_pms = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pms"));
    let mode = chart.detect_play_mode_with_hint(is_pms);
    let dir = path.parent().unwrap_or(Path::new("."));
    let (bank, _) = SampleBank::load_chart_soundbank(&chart, dir);
    let sounds = arrange_chart::measure_sounds(&chart, &bank);
    // `SOUNDS=0K,0L`: those key sounds as measured (loudness, brightness,
    // low share, length, pitch, clarity).
    if let Ok(ids) = std::env::var("SOUNDS") {
        for id in ids.split(',') {
            if let Ok(k) = u16::from_str_radix(id.trim(), 36) {
                println!("sound {id}: {:?}", sounds.get(&k));
            }
        }
    }
    let name = path
        .file_name()
        .map_or(String::new(), |n| n.to_string_lossy().into_owned());
    let title = format!(
        "{} ({}, {} notes)",
        name, chart.header.title, chart.total_notes_count
    );
    // The original's lanes as 8 (scratch, keys 1 to 7), for `DUMP`.
    let original = {
        let all = PlayMode::Keys8.restricted_lanes().unwrap_or(&[]);
        let mut ps: Vec<P> = chart
            .notes
            .iter()
            .filter(|n| matches!(n.note_type, NoteType::Tap | NoteType::LongNoteStart))
            .filter_map(|n| {
                Some(P {
                    beat: timing.beat_position(n.measure, n.fraction),
                    bar: n.measure,
                    lane: all.iter().position(|&l| l == n.lane)? as u8,
                    wav: n.wav_id.map_or(0, |w| w.0),
                })
            })
            .collect();
        ps.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        ps
    };
    let lay = |preset: &str| {
        if preset == "chart" {
            return (mode == self::mode()).then(|| placed(&chart, &timing));
        }
        // The original's own lanes on 8 (scratch and seven keys), a
        // hand-made chart with its key sounds.
        if preset == "src" {
            return (lane_count() == 8).then(|| original.clone());
        }
        let a = arrangement(preset)?;
        arrange_chart::arrange_chart(
            &chart,
            &timing,
            mode,
            chart.header.difficulty,
            &a,
            Some(&sounds),
        )
        .map(|c| placed(&c, &timing))
    };
    report.chart(&title, &sounds, Some(original.clone()), &lay);
}

/// The GFDM charts of the disc image `iso`, arranged by the disc plugin
/// (`beetle_disc.dll`, as the app finds it), with their sounds from it.
/// `GFDM_PARTS` (`dm,gf,bass`, default all) and `GFDM_EVERY` (every n-th
/// song, default 10) pick the charts.
fn gfdm(report: &mut Report, iso: &str) {
    use source_api::plugin::Plugin;
    use source_api::SourceReader;
    let dir = std::env::var_os("BEETLE_PLUGIN_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let exe = std::env::current_exe().ok()?;
            Some(exe.parent()?.parent()?.to_path_buf())
        })
        .unwrap_or_default();
    let plugin: &'static Plugin = match Plugin::load(&dir.join("beetle_disc.dll")) {
        Ok(p) => Box::leak(Box::new(p)),
        Err(e) => {
            eprintln!("{}: no disc plugin ({e:?})", dir.display());
            return;
        }
    };
    if SourceReader::arrange_stamp(&plugin) != Some(chart_arrange::SOURCE_STAMP) {
        eprintln!("the disc plugin was built with other arranging code: rebuild it first");
        return;
    }
    let reader: &dyn SourceReader = &plugin;
    let Ok(mut source) = reader.open(iso) else {
        eprintln!("{iso}: the plugin cannot open it");
        return;
    };
    let parts: Vec<String> = std::env::var("GFDM_PARTS")
        .unwrap_or_default()
        .split(',')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    let every: u32 = std::env::var("GFDM_EVERY")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10)
        .max(1);
    let mut songs: Vec<u32> = Vec::new();
    for listed in source.charts() {
        if !songs.contains(&listed.song_id) {
            songs.push(listed.song_id);
        }
        let nth = songs.iter().position(|&s| s == listed.song_id).unwrap_or(0) as u32;
        let part_ok = parts.is_empty() || parts.iter().any(|p| listed.key.contains(p.as_str()));
        if nth % every != 0 || !part_ok {
            continue;
        }
        let key = listed.key.clone();
        let open = |preset: &str| -> Option<(BmsChart, Box<dyn source_api::SourceChart>)> {
            let a = arrangement(preset)?;
            let arranged = reader.arranged_key(&key, &a.key())?;
            let mut chart = reader.open_chart(iso, &arranged).ok()?;
            let text = chart.bms().ok()?;
            Some((beetle_core::parse_bms_with_seed(&text, 0).ok()?, chart))
        };
        // The sounds, from one arrangement: every one plays the same ones.
        let mut sounds = chart_arrange::Sounds::new();
        if let Some((chart, mut src)) = open("flow") {
            let names: Vec<(u16, String)> = chart
                .header
                .wav_table
                .iter()
                .map(|(id, name)| (id.0, name.clone()))
                .collect();
            let wanted: Vec<(u16, &str)> = names.iter().map(|(i, n)| (*i, n.as_str())).collect();
            for (id, pcm) in src.sounds(&wanted, &mut |_| {}) {
                let left = &pcm.channels[0];
                let right = pcm.channels.get(1).unwrap_or(left);
                let stereo: Vec<f32> = left
                    .iter()
                    .zip(right)
                    .flat_map(|(&l, &r)| [l as f32 / 32768.0, r as f32 / 32768.0])
                    .collect();
                sounds.insert(id, chart_arrange::sound::measure(&stereo, pcm.rate));
            }
        }
        let lay = |preset: &str| {
            let (chart, _) = open(preset)?;
            let timing = TimingModel::from_chart(&chart);
            Some(placed(&chart, &timing))
        };
        report.chart(&format!("{key} ({})", listed.song_id), &sounds, None, &lay);
    }
}

fn main() {
    let charts: Vec<String> = std::env::args().skip(1).collect();
    let iso = std::env::var("GFDM").ok();
    if charts.is_empty() && iso.is_none() {
        eprintln!("usage: arrange_eval <chart>...   (or GFDM=<disc image>)");
        std::process::exit(2);
    }
    let mut report = Report {
        dump: std::env::var("DUMP").ok().and_then(|v| {
            let (a, b) = v.split_once('-').unwrap_or((&v, &v));
            Some((a.parse().ok()?, b.parse().ok()?))
        }),
        presets: std::env::var("PRESETS")
            .unwrap_or_else(|_| "auto,cp,orig,int".into())
            .split(',')
            .map(str::to_owned)
            .collect(),
        bars: std::env::var("BARS").is_ok(),
        quiet: std::env::var("QUIET").is_ok(),
        headed: false,
        charts: 0,
        total: BTreeMap::new(),
    };
    for path in &charts {
        bms_file(&mut report, Path::new(path));
    }
    if let Some(iso) = iso {
        gfdm(&mut report, &iso);
    }
    report.sums();
}
