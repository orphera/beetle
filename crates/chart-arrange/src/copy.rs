//! The copy arrangement (`cp`): lanes copied from hand-made charts, a piece
//! at a time, after Time-based Chart Partitioning (Hanzen, Halina and
//! Guzdial, AIIDE 2025; `docs/specs/chart_generation_research.md`).
//!
//! The library is a set of hand-made charts at 4, 6 and 8 lanes, each a list
//! of groups (bar, place in the bar, lanes hit). The crate holds no charts,
//! only a model of them (`MODEL`, `export_model`): the pieces three charts
//! or more share, as often as charts have them, and the chain's common
//! steps. `load_default` installs it, or a library's text for measuring
//! (`BEETLE_COPY_DB`); without a library, `cp` lays the chart out as `pat`
//! does.
//!
//! Each bar of the chart is matched whole against the library's bars: the
//! same places in the bar and the same number of notes at each. A bar with
//! no match is split in halves, then quarters, then eighths; a piece with no
//! match at an eighth takes lanes note by note. Of a piece's matches, the
//! one that goes on from where the last piece's copy ended (the same chart,
//! the next place) is taken first, so long stretches of one hand-made chart
//! come through whole; then one whose lanes move as the chart's own lanes do
//! (a keyboard chart's `origin`, B40). A match that hits a lane sooner than
//! the jack time, or a lane a long note holds, is not taken. Each match is
//! also tried mirrored and moved sideways (its shape kept, a little score
//! taken off for each lane moved), and a match scores for each note whose sound goes on
//! the lane that sound took lately (`VOICE`): hand-made charts keep a sound
//! on its lane, unless it comes again a 16th later (then it mostly moves).
//! A piece whose
//! sounds came before (same places, same sounds) takes that piece's lanes
//! again.

use crate::{Arrange, Group, Source, SplitMix64, BAR_SLOTS, MAX_LANES};
use std::collections::HashMap;
use std::sync::OnceLock;

/// Places in a bar are compared on a grid this fine (a 192nd of a bar).
const GRID: u16 = 5;
/// Piece lengths tried, longest first, in slots.
const LENGTHS: [u16; 4] = [BAR_SLOTS, BAR_SLOTS / 2, BAR_SLOTS / 4, BAR_SLOTS / 8];
/// The most matches of a piece looked at (the rest by the seed).
const LOOK: usize = 300;
/// Score of a match that goes on from the last piece's copy.
const GO_ON: f64 = 10.0;
/// Score of a match from the same chart as the last piece's copy.
const SAME_CHART: f64 = 2.0;
/// Score, at most, of a match whose lanes move as the original's do.
const MOTION: f64 = 3.0;
/// Seeded noise in the scores.
const NOISE: f64 = 0.5;
/// Score taken off a match for each lane it hits again an eighth of a bar
/// or sooner after a note of another sound (a jack hand-made charts keep
/// for a sound played again): IIDX 8.7% of notes, `cp` without it 12.2%.
const JACK8: f64 = 2.5;
/// Keyboard charts: jacks of other voices weigh this (an instrument's pitch,
/// `intent::voices`; hand-made charts with key sounds jack mostly one sound,
/// and 6K copies had 73% of their eighth jacks of two: 2.5 to 10 took them
/// from 59.3 to 47.1 a thousand notes).
const JACK8_KEYS: f64 = 10.0;
/// 6K keyboard charts: a chord of four notes or fewer with one hand on all
/// three of its keys counts this against a piece (copies had 14.7 such
/// chords a thousand notes, hand-made 6B as dense about 5.5; 10 took them
/// to 12.3 and more did no better, the rest being chords of five or six).
const FULL_HAND: f64 = 10.0;
/// Keyboard charts: a lane hit this recently (about a 24th at 150 BPM) is
/// not jacked even where no piece fits.
const QUICK_JACK_MS: i64 = 70;
/// 6K and 8K keyboard charts: a step of the single notes the way the
/// original's lanes go counts this for a piece, the other way against it.
/// Copies went the original's way 66% of the time and laid stairs and
/// trills the music had not (play-test 2026-12-11, 6K); `auto` goes it 93%.
/// Not on 4K, where copies go it 60% and played best.
const CONTOUR: f64 = 10.0;
/// 4K keyboard charts: hits on a lane an eighth or less one after another
/// make an anchor; past this many in a row, each hit of another sound counts
/// against a piece this much. Copies had 1.4 times the anchors of DJMAX 4B
/// charts as dense; on 6K and 8K they have fewer than hand-made charts, and
/// the cost only brought more jacks.
const ANCHOR_FREE: u8 = 4;
const ANCHOR: f64 = 10.0;
/// An eighth of a bar, in slots.
const EIGHTH: i64 = BAR_SLOTS as i64 / 8;
/// Score for each nat of how likely a piece's first groups follow the lanes
/// laid just before (`Library::follow`, a Markov chain over the library's
/// groups).
const JOIN: f64 = 1.0;
/// A piece's first groups the chain scores.
const JOIN_GROUPS: usize = 2;
/// Smoothing of the chain: counts it takes from the shorter context.
const BACKOFF: f64 = 5.0;
/// Score for each nat of how likely a note's lane is, by its sound's last
/// lane (`VOICE_SAME`): half the log odds for a note on that lane, minus half
/// for one on another.
const VOICE: f64 = 3.0;
/// Drums on 8 lanes: score for each point of how fit the notes a match puts
/// on the triggers are (`drum_fit`): DJMAX's triggers go with loud bars and
/// drum rolls and fills, not with the beat kept under them.
const TRIG_FIT: f64 = 2.0;
/// A fill: this many groups or more in a row with a snare or tom, each
/// an eighth or less after the last.
const FILL_GROUPS: usize = 4;
/// Score taken off a match for each lane its main lanes are moved by
/// (`Turn`): a move keeps the piece's shape but not where its maker put it.
const SHIFT: f64 = 0.5;
/// Score for each nat of how likely a note's hand and lane are by its
/// sound's role (`Lay::roles`): hand-made charts keep a sound on one hand
/// (94%) and mostly one lane (86%) through four bars, and on that hand
/// into the next four (89%, IIDX SP).
const ROLE: f64 = 5.0;
/// Of `ROLE`, the weight of the lane within the hand.
const ROLE_LANE: f64 = 0.5;
/// A role's window, in slots (four bars); counts of the windows before
/// weigh half for each window back.
const ROLE_SPAN: i64 = 4 * BAR_SLOTS as i64;

/// Whether `BEETLE_CP_OFF` (comma-separated: role, voice, shift,
/// for trying the copy without them) turns `what` off.
fn off(what: &str) -> bool {
    static OFF: OnceLock<String> = OnceLock::new();
    OFF.get_or_init(|| std::env::var("BEETLE_CP_OFF").unwrap_or_default())
        .split(',')
        .any(|w| w.trim() == what)
}
/// How long a sound keeps its lane, in slots (two bars).
const VOICE_SPAN: i64 = 2 * BAR_SLOTS as i64;
/// How often a note goes on the lane its sound took last, in IIDX SP
/// charts, by how long ago that was (`VOICE_GAPS`): a sound played again a
/// 16th later mostly moves (a trill or a split), from an 8th on it mostly
/// stays, less so after a bar.
const VOICE_SAME: [f64; 6] = [0.20, 0.80, 0.90, 0.83, 0.80, 0.71];
/// Upper ends of the gaps of `VOICE_SAME`, in slots: a 16th, an 8th, a
/// quarter, a half, a bar, two bars.
const VOICE_GAPS: [i64; 6] = [
    BAR_SLOTS as i64 / 16,
    BAR_SLOTS as i64 / 8,
    BAR_SLOTS as i64 / 4,
    BAR_SLOTS as i64 / 2,
    BAR_SLOTS as i64,
    VOICE_SPAN,
];

/// The score of a note `gap` slots after its sound's last note, on that
/// note's lane or not (`VOICE_SAME`, half the log odds); none past
/// `VOICE_SPAN` or at no gap.
fn voice_score(gap: i64, same: bool) -> f64 {
    let Some(i) = VOICE_GAPS
        .iter()
        .position(|&e| gap <= e)
        .filter(|_| gap > 0)
    else {
        return 0.0;
    };
    let p = VOICE_SAME[i];
    let half = 0.5 * (p / (1.0 - p)).ln();
    if same {
        half
    } else {
        -half
    }
}

/// How far apart two groups are, in four steps: a 16th or less, an 8th, a
/// quarter, more.
fn gap_step(d: i64) -> u64 {
    match d {
        _ if d <= BAR_SLOTS as i64 / 16 => 0,
        _ if d <= BAR_SLOTS as i64 / 8 => 1,
        _ if d <= BAR_SLOTS as i64 / 4 => 2,
        _ => 3,
    }
}

/// A key of the chain: lane count, the context and (`u64::MAX` for the
/// context's total) the next lanes.
fn chain_key(lanes: usize, ctx: &[u64], next: u64) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ lanes as u64;
    for &x in ctx.iter().chain(std::iter::once(&next)) {
        h = (h ^ x).wrapping_mul(0x0100_0000_01b3);
        h ^= h >> 29;
    }
    h
}

/// Where a match was in the library: its chart, its start (bar * BAR_SLOTS
/// + slot) and length, and its groups' lanes (`masks[at..at + len]`).
#[derive(Debug, Clone, Copy)]
struct Piece {
    chart: u32,
    start: u32,
    span: u16,
    at: u32,
    len: u16,
}

/// Hand-made charts to copy from, by lane count.
#[derive(Debug, Default)]
pub struct Library {
    /// Each group's lanes, as a mask; pieces point into it.
    masks: Vec<u8>,
    /// Pieces by lane count and shape (`shape_key`).
    pieces: HashMap<u64, Vec<Piece>>,
    /// The charts read, by lane count.
    charts: [usize; MAX_LANES + 1],
    /// The Markov chain: how often lanes followed one or two groups' lanes
    /// (with how far apart), and each context's total (`chain_key`).
    chain: HashMap<u64, u32>,
}

fn snap(slot: u16) -> u16 {
    ((slot + GRID / 2) / GRID * GRID).min(BAR_SLOTS - GRID)
}

/// A piece's shape: lane count, length, where it starts in the bar, and each
/// group's place in it and size.
fn shape_key(lanes: usize, span: u16, phase: u16, groups: &[(u16, u8)]) -> u64 {
    // FNV-1a.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |x: u64| {
        for b in x.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    eat(lanes as u64);
    eat(span as u64);
    eat(phase as u64);
    for &(at, size) in groups {
        eat(((at as u64) << 8) | size as u64);
    }
    h
}

impl Library {
    /// Reads a library: a line `@ <lanes> <name>` starts a chart, then a line
    /// `<bar> <slot> <mask>` for each group in time order, `slot` in
    /// 1/`BAR_SLOTS` of the bar, `mask` the lanes hit (bit 0 the leftmost).
    /// Lines it does not understand are passed over.
    pub fn parse(text: &str) -> Library {
        let mut lib = Library::default();
        for (id, (lanes, chart)) in read_charts(text).iter().enumerate() {
            lib.add(*lanes, id as u32, chart);
            lib.charts[*lanes] += 1;
        }
        lib
    }

    /// How many charts of `lanes` lanes it has.
    pub fn charts(&self, lanes: u8) -> usize {
        self.charts.get(lanes as usize).copied().unwrap_or(0)
    }

    fn add(&mut self, lanes: usize, chart: u32, groups: &[(u32, u16, u8)]) {
        let base = self.masks.len() as u32;
        self.masks.extend(groups.iter().map(|g| g.2));
        chain_steps(groups, |ctx, next| {
            *self.chain.entry(chain_key(lanes, ctx, next)).or_default() += 1;
        });
        pieces_in(groups, |span, phase, shape, s, t| {
            self.pieces
                .entry(shape_key(lanes, span, phase, shape))
                .or_default()
                .push(Piece {
                    chart,
                    start: groups[s].0 * BAR_SLOTS as u32 + phase as u32,
                    span,
                    at: base + s as u32,
                    len: (t - s) as u16,
                });
        });
    }

    /// Reads a model `export_model` wrote: its common pieces, each as often
    /// as charts have it, tied to no chart (so no copy goes on from one).
    /// `None` when `bytes` is not one.
    pub fn from_model(bytes: &[u8]) -> Option<Library> {
        let mut r = Reader { bytes, at: 0 };
        if r.take(4)? != MODEL_MAGIC {
            return None;
        }
        let mut lib = Library::default();
        for c in lib.charts.iter_mut() {
            *c = r.varint()? as usize;
        }
        for _ in 0..r.varint()? {
            let lanes = r.byte()? as usize;
            let sp = r.byte()?;
            let span = *LENGTHS.get((sp >> 4) as usize)?;
            let phase = (sp & 15) as u16 * span;
            let len = r.byte()? as usize;
            let ats: Vec<u16> = r.take(len)?.iter().map(|&a| a as u16 * GRID).collect();
            for _ in 0..r.varint()? {
                let weight = r.varint()?;
                let masks = r.take(len)?;
                // Places are shared; the notes at each come from the lanes.
                let shape: Vec<(u16, u8)> = ats
                    .iter()
                    .zip(masks)
                    .map(|(&a, &m)| (a, m.count_ones() as u8))
                    .collect();
                let key = shape_key(lanes, span, phase, &shape);
                let at = lib.masks.len() as u32;
                lib.masks.extend_from_slice(masks);
                let piece = Piece {
                    chart: NO_CHART,
                    start: 0,
                    span,
                    at,
                    len: len as u16,
                };
                let list = lib.pieces.entry(key).or_default();
                list.extend(std::iter::repeat_n(piece, weight as usize));
            }
        }
        for _ in 0..r.varint()? {
            let head = r.byte()?;
            let lanes = (head & 7) as usize + 1;
            let long = head & 8 != 0;
            let mut ctx: Vec<u64> = Vec::with_capacity(4);
            if long {
                ctx.push(r.byte()? as u64);
                ctx.push((head >> 6) as u64);
            }
            ctx.push(r.byte()? as u64);
            ctx.push((head >> 4 & 3) as u64);
            let total = r.varint()?;
            lib.chain.insert(chain_key(lanes, &ctx, u64::MAX), total);
            for _ in 0..r.varint()? {
                let next = r.byte()? as u64;
                let count = r.varint()?;
                lib.chain.insert(chain_key(lanes, &ctx, next), count);
            }
        }
        (r.at == bytes.len()).then_some(lib)
    }
}

/// The charts of a library's text (`Library::parse`): lane count and groups
/// (bar, slot on the grid, lanes).
fn read_charts(text: &str) -> Vec<(usize, Vec<(u32, u16, u8)>)> {
    let mut out = Vec::new();
    let mut chart: Vec<(u32, u16, u8)> = Vec::new();
    let mut lanes = 0usize;
    for line in text.lines().chain(std::iter::once("@ 0 end")) {
        let mut f = line.split_ascii_whitespace();
        match f.next() {
            Some("@") => {
                if lanes > 0 && !chart.is_empty() {
                    out.push((lanes, std::mem::take(&mut chart)));
                }
                chart.clear();
                lanes = f
                    .next()
                    .and_then(|s| s.parse().ok())
                    .filter(|&n: &usize| n <= MAX_LANES)
                    .unwrap_or(0);
            }
            Some(bar) => {
                let (Ok(bar), Some(Ok(slot)), Some(Ok(mask))) = (
                    bar.parse::<u32>(),
                    f.next().map(str::parse::<u16>),
                    f.next().map(str::parse::<u8>),
                ) else {
                    continue;
                };
                if mask != 0 && slot < BAR_SLOTS {
                    chart.push((bar, snap(slot), mask));
                }
            }
            None => {}
        }
    }
    out
}

/// Each step of the chain in a chart's groups: the context (one group's
/// lanes and the gap after it, or two groups' and gaps) and the next lanes,
/// then the same context with `u64::MAX` (its total).
fn chain_steps(groups: &[(u32, u16, u8)], mut f: impl FnMut(&[u64], u64)) {
    let at = |g: &(u32, u16, u8)| g.0 as i64 * BAR_SLOTS as i64 + g.1 as i64;
    for k in 1..groups.len() {
        let (b, c) = (&groups[k - 1], &groups[k]);
        let short = [b.2 as u64, gap_step(at(c) - at(b))];
        let mut ctxs = vec![short.to_vec()];
        if k >= 2 {
            let a = &groups[k - 2];
            ctxs.push(vec![
                a.2 as u64,
                gap_step(at(b) - at(a)),
                short[0],
                short[1],
            ]);
        }
        for ctx in ctxs {
            for next in [c.2 as u64, u64::MAX] {
                f(&ctx, next);
            }
        }
    }
}

/// Each piece of a chart's groups: a bar, its halves, quarters and eighths
/// that have groups, as (span, phase, shape, first group, end).
fn pieces_in(groups: &[(u32, u16, u8)], mut f: impl FnMut(u16, u16, &[(u16, u8)], usize, usize)) {
    let mut i = 0;
    while i < groups.len() {
        let bar = groups[i].0;
        let mut e = i;
        while e < groups.len() && groups[e].0 == bar {
            e += 1;
        }
        for &span in &LENGTHS {
            let mut s = i;
            while s < e {
                let phase = groups[s].1 / span * span;
                let mut t = s;
                while t < e && groups[t].1 / span * span == phase {
                    t += 1;
                }
                let shape: Vec<(u16, u8)> = groups[s..t]
                    .iter()
                    .map(|g| (g.1 - phase, g.2.count_ones() as u8))
                    .collect();
                f(span, phase, &shape, s, t);
                s = t;
            }
        }
        i = e;
    }
}

/// A piece that comes from a model, not from one chart.
const NO_CHART: u32 = u32::MAX;

const MODEL_MAGIC: &[u8] = b"BCP1";

/// The model built into the crate (`examples/copy_export.rs` writes it from
/// a library): the pieces that three charts or more share and the chain's
/// steps that came five times or more, so no chart's own lanes are in it.
static MODEL: &[u8] = include_bytes!("copy_model.bin");

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.bytes.get(self.at..self.at + n)?;
        self.at += n;
        Some(s)
    }
    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn varint(&mut self) -> Option<u32> {
        let mut v: u32 = 0;
        for shift in (0..35).step_by(7) {
            let b = self.byte()?;
            v |= ((b & 127) as u32) << shift;
            if b < 128 {
                return Some(v);
            }
        }
        None
    }
}

fn put_varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 128 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}

/// A model of the library in `text` (`Library::parse`), for
/// `Library::from_model`: the pieces (shape and lanes) that `min_charts`
/// charts or more have, with how many, and the chain's steps (`follow`)
/// that came `min_steps` times or more, with each kept context's total.
pub fn export_model(text: &str, min_charts: u32, min_steps: u32) -> Vec<u8> {
    use std::collections::BTreeMap;
    let charts = read_charts(text);
    // Shape (lanes, span, phase, places) -> lanes -> (charts, last chart).
    type Shape = (u8, u8, u8, Vec<u8>);
    let mut pieces: BTreeMap<Shape, BTreeMap<Vec<u8>, (u32, usize)>> = BTreeMap::new();
    // Context (lanes, context) -> (total, next -> count).
    type Ctx = (u8, Vec<u8>);
    let mut chain: BTreeMap<Ctx, (u32, BTreeMap<u8, u32>)> = BTreeMap::new();
    let mut count = [0u32; MAX_LANES + 1];
    for (id, (lanes, groups)) in charts.iter().enumerate() {
        count[*lanes] += 1;
        pieces_in(groups, |span, phase, shape, s, t| {
            let level = LENGTHS.iter().position(|&l| l == span).unwrap_or(0) as u8;
            let key = (
                *lanes as u8,
                level,
                (phase / span) as u8,
                shape.iter().map(|&(a, _)| (a / GRID) as u8).collect(),
            );
            let masks: Vec<u8> = groups[s..t].iter().map(|g| g.2).collect();
            let e = pieces
                .entry(key)
                .or_default()
                .entry(masks)
                .or_insert((0, usize::MAX));
            if e.1 != id {
                *e = (e.0 + 1, id);
            }
        });
        chain_steps(groups, |ctx, next| {
            let e = chain
                .entry((*lanes as u8, ctx.iter().map(|&x| x as u8).collect()))
                .or_default();
            if next == u64::MAX {
                e.0 += 1;
            } else {
                *e.1.entry(next as u8).or_default() += 1;
            }
        });
    }
    let mut out = MODEL_MAGIC.to_vec();
    for c in count {
        put_varint(&mut out, c);
    }
    let shapes: Vec<(&Shape, Vec<(&Vec<u8>, u32)>)> = pieces
        .iter()
        .map(|(k, v)| {
            let kept = v
                .iter()
                .filter(|(_, e)| e.0 >= min_charts)
                .map(|(m, e)| (m, e.0))
                .collect();
            (k, kept)
        })
        .filter(|(_, v): &(_, Vec<_>)| !v.is_empty())
        .collect();
    put_varint(&mut out, shapes.len() as u32);
    for ((lanes, level, phase, ats), kept) in shapes {
        out.extend([*lanes, level << 4 | phase, ats.len() as u8]);
        out.extend(ats);
        put_varint(&mut out, kept.len() as u32);
        for (masks, weight) in kept {
            put_varint(&mut out, weight);
            out.extend(masks);
        }
    }
    let ctxs: Vec<_> = chain
        .iter()
        .filter(|(_, (total, _))| *total >= min_steps)
        .collect();
    put_varint(&mut out, ctxs.len() as u32);
    for ((lanes, ctx), (total, nexts)) in ctxs {
        // Lanes - 1, long or not, the gaps; then the context's lanes.
        let (m, g) = (ctx[ctx.len() - 2], ctx[ctx.len() - 1]);
        let mut head = (lanes - 1) | g << 4;
        if ctx.len() == 4 {
            head |= 8 | ctx[1] << 6;
            out.extend([head, ctx[0], m]);
        } else {
            out.extend([head, m]);
        }
        put_varint(&mut out, *total);
        let kept: Vec<_> = nexts.iter().filter(|(_, &c)| c >= min_steps).collect();
        put_varint(&mut out, kept.len() as u32);
        for (&next, &c) in kept {
            out.push(next);
            put_varint(&mut out, c);
        }
    }
    out
}

impl Library {
    /// How likely (log) lanes `next` come at `t` after the groups `hist`
    /// (oldest first: where, lanes), on `lanes` lanes: the two groups'
    /// counts smoothed toward the last one's, and that toward even odds.
    fn follow(&self, lanes: usize, hist: &[(i64, u8)], t: i64, next: u8) -> f64 {
        let count = |ctx: &[u64], n: u64| {
            self.chain
                .get(&chain_key(lanes, ctx, n))
                .copied()
                .unwrap_or(0) as f64
        };
        let even = 1.0 / ((1u32 << lanes) - 1) as f64;
        let Some(&(tb, mb)) = hist.last() else {
            return even.ln();
        };
        let short = [mb as u64, gap_step(t - tb)];
        let p1 =
            (count(&short, next as u64) + BACKOFF * even) / (count(&short, u64::MAX) + BACKOFF);
        let p = match hist.len() {
            n if n >= 2 => {
                let (ta, ma) = hist[n - 2];
                let long = [ma as u64, gap_step(tb - ta), short[0], short[1]];
                (count(&long, next as u64) + BACKOFF * p1) / (count(&long, u64::MAX) + BACKOFF)
            }
            _ => p1,
        };
        p.ln()
    }
}

/// How likely, on average per group (log), the library's chain finds the
/// lanes `lanes` gives `groups` (each note's lane, as `arrange` gives them),
/// on `n` lanes: how much each group of lanes follows the two before as in
/// the library's charts. `None` without a library.
pub fn likelihood(n: u8, groups: &[Group], lanes: &[Vec<Option<u8>>]) -> Option<f64> {
    let lib = library()?;
    let n = n.clamp(1, MAX_LANES as u8) as usize;
    let mut hist: Vec<(i64, u8)> = Vec::new();
    let (mut sum, mut count) = (0.0, 0usize);
    for (g, l) in groups.iter().zip(lanes) {
        let m = l.iter().flatten().fold(0u8, |m, &x| m | 1 << x);
        if m == 0 {
            continue;
        }
        let t = place_at(g);
        if !hist.is_empty() {
            sum += lib.follow(n, &hist[hist.len().saturating_sub(2)..], t, m);
            count += 1;
        }
        hist.push((t, m));
    }
    Some(sum / count.max(1) as f64)
}

static LIBRARY: OnceLock<Library> = OnceLock::new();

/// Hands the library to `cp` arrangements, once; later calls are passed
/// over. Returns whether this one was taken.
pub fn install(lib: Library) -> bool {
    LIBRARY.set(lib).is_ok()
}

/// The library `install` took, if any.
pub fn library() -> Option<&'static Library> {
    LIBRARY.get()
}

/// Installs the library, once, unless one is installed already: the one
/// `BEETLE_COPY_DB` names (a library's text, for measuring), else the model
/// built into the crate (`MODEL`). The app and the disc plugin (a library
/// loaded into the app, with its own copy of this crate) both call it.
pub fn load_default() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if library().is_some() {
            return;
        }
        let text = std::env::var_os("BEETLE_COPY_DB").and_then(|p| std::fs::read_to_string(p).ok());
        let lib = match text {
            Some(text) => Library::parse(&text),
            None => match Library::from_model(MODEL) {
                Some(lib) => lib,
                None => return,
            },
        };
        install(lib);
    });
}

/// The note's sound, for telling repeated pieces.
fn sound(kind: Source, n: &crate::Note) -> u32 {
    match kind {
        Source::Drums => n.origin as u32,
        _ => n.key as u32 | (n.origin as u32) << 16,
    }
}

/// The drums (`Note::origin`), as `drum_lanes` numbers them.
const HH: u8 = 0;
const SD: u8 = 1;
const BD: u8 = 2;
const HT: u8 = 3;
const LT_DRUM: u8 = 4;
const CY: u8 = 5;

/// How fit each drum note is for a trigger, by the group's place (`ms`):
/// a cymbal and the snares and toms of a fill +1, a kick on the bar's first
/// beat with another drum +0.5, a hi-hat -1 (it keeps the beat), the rest
/// -0.3 (with them the triggers were a third of the notes, DJMAX's a
/// quarter).
fn drum_fit(groups: &[Group]) -> HashMap<i64, Vec<f64>> {
    let own: Vec<&Group> = groups.iter().filter(|g| !g.borrowed()).collect();
    let hits = |g: &Group| {
        g.notes
            .iter()
            .any(|n| matches!(n.origin, SD | HT | LT_DRUM))
    };
    let mut fill = vec![false; own.len()];
    let mut i = 0;
    while i < own.len() {
        let mut e = i;
        while e < own.len()
            && hits(own[e])
            && (e == i || place_at(own[e]) - place_at(own[e - 1]) <= EIGHTH)
        {
            e += 1;
        }
        if e - i >= FILL_GROUPS {
            let toms = own[i..e]
                .iter()
                .any(|g| g.notes.iter().any(|n| matches!(n.origin, HT | LT_DRUM)));
            let hats = own[i..e]
                .iter()
                .filter(|g| g.notes.iter().any(|n| n.origin == HH))
                .count();
            // A run of toms, or a snare roll without the hi-hat under it.
            if toms || hats * 2 <= e - i {
                fill[i..e].iter_mut().for_each(|f| *f = true);
            }
        }
        i = e.max(i + 1);
    }
    own.iter()
        .zip(fill)
        .map(|(g, f)| {
            let fit = g
                .notes
                .iter()
                .map(|n| match n.origin {
                    CY => 1.0,
                    SD | HT | LT_DRUM if f => 1.0,
                    BD if g.slot == 0 && g.notes.len() > 1 => 0.5,
                    HH => -1.0,
                    _ => -0.3,
                })
                .collect();
            (g.ms, fit)
        })
        .collect()
}

/// The note's sound, for keeping a sound on its lane; `None` for no sound.
fn voice(kind: Source, n: &crate::Note) -> Option<u32> {
    match kind {
        Source::Drums => Some(n.origin as u32),
        _ => (n.key != 0).then_some(n.key as u32),
    }
}

/// `m` mirrored over `n` lanes.
fn mirror(m: u8, n: usize) -> u8 {
    (0..n)
        .filter(|l| m & (1 << l) != 0)
        .fold(0, |r, l| r | 1 << (n - 1 - l))
}

/// How a piece's lanes are turned: mirrored or not, then its main lanes
/// moved this many lanes (to the right if more than 0).
type Turn = (bool, i8);

/// The main lanes of `n`: all of them, but the two triggers on 8 lanes.
fn main_lanes(n: usize) -> (u8, u8) {
    if n == 8 {
        (1, 6)
    } else {
        (0, n as u8 - 1)
    }
}

/// The moves a piece of `masks` can take on `n` lanes: those that keep its
/// main lanes main lanes.
fn moves(masks: &[u8], n: usize) -> std::ops::RangeInclusive<i8> {
    let (lo, hi) = main_lanes(n);
    let keep: u8 = if n == 8 { 0x81 } else { 0 };
    let all = masks.iter().fold(0, |a, &m| a | m) & !keep;
    if all == 0 {
        return 0..=0;
    }
    let (a, b) = (all.trailing_zeros() as i8, 7 - all.leading_zeros() as i8);
    (lo as i8 - a)..=(hi as i8 - b)
}

/// `m` turned by `t` on `n` lanes (the triggers stay).
fn turn(m: u8, n: usize, t: Turn) -> u8 {
    let m = if t.0 { mirror(m, n) } else { m };
    if t.1 == 0 {
        return m;
    }
    let keep: u8 = if n == 8 { 0x81 } else { 0 };
    let main = m & !keep;
    let moved = if t.1 > 0 { main << t.1 } else { main >> -t.1 };
    (m & keep) | moved
}

/// Where `g` is in the chart, in slots.
fn place_at(g: &Group) -> i64 {
    g.bar as i64 * BAR_SLOTS as i64 + g.slot as i64
}

struct Lay<'a> {
    lib: &'a Library,
    n: usize,
    jack: f64,
    /// When each lane was last hit, and until when a long note holds it.
    last: [i64; MAX_LANES],
    held: [i64; MAX_LANES],
    /// Where in the chart (bar * `BAR_SLOTS` + slot) each lane was last hit,
    /// and with which sound.
    at: [i64; MAX_LANES],
    key: [u32; MAX_LANES],
    /// Each lane's hits in a row, each an eighth or less after the last.
    run: [u8; MAX_LANES],
    /// Each lane's last voice (`voice`), for jacks.
    vkey: [u32; MAX_LANES],
    /// Keyboard charts: the last single note laid: where, its lane and its
    /// original lane (`contour`).
    single_at: Option<(i64, u8, u8)>,
    /// Keyboard charts: each key sound's voice (`intent::voices`), when the
    /// key sounds were measured.
    vox: HashMap<u16, u32>,
    rng: SplitMix64,
    kind: Source,
    /// The last two groups laid, oldest first: where (`place_at`) and lanes.
    hist: [(i64, u8); 2],
    /// The last piece copied: its chart, where it ended, and how turned.
    prev: Option<(u32, u32, Turn)>,
    /// The sounds laid lately, newest last: sound, lane, where.
    voices: Vec<(u32, u8, i64)>,
    /// Drums on 8 lanes: each group's notes' fitness for a trigger, by its
    /// `ms` (`drum_fit`); empty otherwise.
    fit: HashMap<i64, Vec<f64>>,
    /// Each sound's role: its notes per lane, and the window (`ROLE_SPAN`)
    /// they were counted in.
    roles: HashMap<u32, ([f64; MAX_LANES], i64)>,
}

impl Lay<'_> {
    /// Whether `masks` can go on `gs` (group indices) as they stand.
    fn fits(&self, groups: &[Group], gs: &[usize], masks: &[u8]) -> bool {
        let mut last = self.last;
        for (&gi, &m) in gs.iter().zip(masks) {
            let g = &groups[gi];
            if crate::hides(self.n, m as u16, self.busy(g.ms)) {
                return false;
            }
            for l in 0..self.n {
                if m & (1 << l) != 0 {
                    if ((g.ms - last[l]) as f64) < self.jack || g.ms < self.held[l] {
                        return false;
                    }
                    last[l] = g.ms;
                }
            }
        }
        true
    }

    /// The lanes long notes hold at `ms`.
    fn busy(&self, ms: i64) -> u16 {
        (0..self.n)
            .filter(|&l| ms < self.held[l])
            .fold(0, |b, l| b | 1 << l)
    }

    /// Each note of `g` that `m` gives a lane, and the lane: by original
    /// lane, onto the mask's lanes left to right. Drums on 8 lanes: the
    /// triggers take the notes fittest for them (`drum_fit`) first.
    fn place(&self, g: &Group, m: u8) -> Vec<(usize, u8)> {
        let lanes = (0..self.n as u8).filter(|l| m & (1 << l) != 0);
        let mut order: Vec<usize> = (0..g.notes.len()).collect();
        order.sort_by_key(|&i| (g.notes[i].origin, i));
        let Some(fit) = self.fit.get(&g.ms) else {
            return order.into_iter().zip(lanes).collect();
        };
        let trig = |l: u8| l == 0 || l == self.n as u8 - 1;
        let (tl, ml): (Vec<u8>, Vec<u8>) = lanes.partition(|&l| trig(l));
        let mut by_fit = order.clone();
        by_fit.sort_by(|&a, &b| {
            let f = |i: usize| fit.get(i).copied().unwrap_or(0.0);
            f(b).total_cmp(&f(a))
                .then(g.notes[b].origin.cmp(&g.notes[a].origin))
        });
        let mut on_trig: Vec<usize> = by_fit.into_iter().take(tl.len()).collect();
        on_trig.sort_by_key(|&i| (g.notes[i].origin, i));
        let rest: Vec<usize> = order.into_iter().filter(|i| !on_trig.contains(i)).collect();
        on_trig
            .into_iter()
            .zip(tl)
            .chain(rest.into_iter().zip(ml))
            .collect()
    }

    /// How fit the notes `masks` puts on the triggers are (`drum_fit`).
    fn trig_fit(&self, groups: &[Group], gs: &[usize], masks: &[u8]) -> f64 {
        if self.fit.is_empty() {
            return 0.0;
        }
        let mut sum = 0.0;
        for (&gi, &m) in gs.iter().zip(masks) {
            let g = &groups[gi];
            let Some(fit) = self.fit.get(&g.ms) else {
                continue;
            };
            for (i, l) in self.place(g, m) {
                if l == 0 || l as usize == self.n - 1 {
                    sum += fit.get(i).copied().unwrap_or(0.0);
                }
            }
        }
        sum
    }

    /// A note's voice for jacks: on a keyboard chart with measured key
    /// sounds its instrument and pitch (a sliced line is one sound), else
    /// its sound.
    fn voice(&self, n: &crate::Note) -> u32 {
        self.vox
            .get(&n.key)
            .map_or(sound(self.kind, n), |&v| 0x8000_0000 | v)
    }

    /// How many lanes `masks` hits again an eighth or sooner after another
    /// voice.
    fn jacks8(&self, groups: &[Group], gs: &[usize], masks: &[u8]) -> usize {
        let (mut at, mut key) = (self.at, self.vkey);
        let mut count = 0;
        for (&gi, &m) in gs.iter().zip(masks) {
            let g = &groups[gi];
            let t = place_at(g);
            for (i, l) in self.place(g, m) {
                let (l, k) = (l as usize, self.voice(&g.notes[i]));
                count += (t - at[l] <= EIGHTH && key[l] != k) as usize;
                at[l] = t;
                key[l] = k;
            }
        }
        count
    }

    /// 6K keyboard charts: the groups of four notes or fewer that `masks`
    /// lays with one hand on all three of its keys (a chord of five or six
    /// cannot help it).
    fn full_hands(&self, groups: &[Group], gs: &[usize], masks: &[u8]) -> usize {
        if self.n != 6 || !matches!(self.kind, Source::Keys { .. }) {
            return 0;
        }
        gs.iter()
            .zip(masks)
            .filter(|&(&gi, &m)| {
                groups[gi].notes.len() <= 4
                    && (m & 0b000111 == 0b000111 || m & 0b111000 == 0b111000)
            })
            .count()
    }

    /// 6K and 8K keyboard charts: how the single notes `masks` lays move against how
    /// the original's lanes move, each a quarter or less after the last:
    /// one for each step the same way, minus one for each the other way.
    fn contour(&self, groups: &[Group], gs: &[usize], masks: &[u8]) -> f64 {
        if self.n < 6 || !matches!(self.kind, Source::Keys { .. }) {
            return 0.0;
        }
        let mut prev = self.single_at;
        let mut sum = 0i32;
        for (&gi, &m) in gs.iter().zip(masks) {
            let g = &groups[gi];
            let placed = self.place(g, m);
            if g.notes.len() != 1 || placed.len() != 1 {
                continue;
            }
            let (t, l, o) = (place_at(g), placed[0].1, g.notes[0].origin);
            if let Some((pt, pl, po)) = prev {
                if t - pt <= 2 * EIGHTH {
                    let a = (l as i32 - pl as i32).signum();
                    let b = (o as i32 - po as i32).signum();
                    if a != 0 && b != 0 {
                        sum += if a == b { 1 } else { -1 };
                    }
                }
            }
            prev = Some((t, l, o));
        }
        sum as f64
    }

    /// `jacks8` as a score, against a piece.
    fn jack_score(&self, groups: &[Group], gs: &[usize], masks: &[u8]) -> f64 {
        let w = if matches!(self.kind, Source::Keys { .. }) {
            JACK8_KEYS
        } else {
            JACK8
        };
        -w * self.jacks8(groups, gs, masks) as f64
    }

    /// 4K keyboard charts: hits `masks` lays that go on to an anchor (more
    /// than `ANCHOR_FREE` an eighth or less apart) with another sound.
    fn anchors(&self, groups: &[Group], gs: &[usize], masks: &[u8]) -> usize {
        if self.n != 4 || !matches!(self.kind, Source::Keys { .. }) {
            return 0;
        }
        let (mut at, mut key, mut run) = (self.at, self.key, self.run);
        let mut count = 0;
        for (&gi, &m) in gs.iter().zip(masks) {
            let g = &groups[gi];
            let t = place_at(g);
            for (i, l) in self.place(g, m) {
                let (l, k) = (l as usize, sound(self.kind, &g.notes[i]));
                run[l] = if t - at[l] <= EIGHTH {
                    run[l].saturating_add(1)
                } else {
                    1
                };
                count += (run[l] > ANCHOR_FREE && key[l] != k) as usize;
                at[l] = t;
                key[l] = k;
            }
        }
        count
    }

    /// How well `masks` lays sounds as hand-made charts do by the lanes they
    /// took lately (`voice_score` for each note).
    fn voicing(&self, groups: &[Group], gs: &[usize], masks: &[u8]) -> f64 {
        let mut recent: Vec<(u32, u8, i64)> = Vec::new();
        let mut score = 0.0;
        for (&gi, &m) in gs.iter().zip(masks) {
            let g = &groups[gi];
            let t = place_at(g);
            for (i, l) in self.place(g, m) {
                let Some(v) = voice(self.kind, &g.notes[i]) else {
                    continue;
                };
                let last = recent
                    .iter()
                    .rev()
                    .chain(self.voices.iter().rev())
                    .find(|x| x.0 == v)
                    .filter(|x| t - x.2 <= VOICE_SPAN);
                if let Some(x) = last {
                    score += voice_score(t - x.2, x.1 == l);
                }
                recent.push((v, l, t));
            }
        }
        score
    }

    /// A sound's role counts as seen in window `w`.
    fn role_at(&self, v: u32, w: i64) -> [f64; MAX_LANES] {
        match self.roles.get(&v) {
            Some((c, at)) => {
                let k = 0.5f64.powi((w - at).clamp(0, 30) as i32);
                c.map(|x| x * k)
            }
            None => [0.0; MAX_LANES],
        }
    }

    /// How well `masks` keeps each sound on the hand and lane of its role
    /// (log odds against an even hand, and lane within the hand).
    fn role(&self, groups: &[Group], gs: &[usize], masks: &[u8]) -> f64 {
        let half = self.n / 2;
        let mut added: Vec<(u32, u8, i64)> = Vec::new();
        let mut score = 0.0;
        for (&gi, &m) in gs.iter().zip(masks) {
            let g = &groups[gi];
            let w = place_at(g).div_euclid(ROLE_SPAN);
            for (i, l) in self.place(g, m) {
                let Some(v) = voice(self.kind, &g.notes[i]) else {
                    continue;
                };
                let mut c = self.role_at(v, w);
                for a in added.iter().filter(|a| a.0 == v) {
                    c[a.1 as usize] += 0.5f64.powi((w - a.2).clamp(0, 30) as i32);
                }
                added.push((v, l, w));
                let all: f64 = c[..self.n].iter().sum();
                if all < 1.0 {
                    continue;
                }
                let (lo, hi) = if (l as usize) < half {
                    (0, half)
                } else {
                    (half, self.n)
                };
                let hand: f64 = c[lo..hi].iter().sum();
                let p_hand = (hand + 0.5) / (all + 1.0);
                let p_lane = (c[l as usize] + 0.25) / (hand + 0.25 * (hi - lo) as f64);
                score += (2.0 * p_hand).ln() + ROLE_LANE * (p_lane * (hi - lo) as f64).ln();
            }
        }
        score
    }

    /// Puts `masks` on `gs`; notes past a group's lanes play by themselves.
    fn put(&mut self, groups: &[Group], gs: &[usize], masks: &[u8], out: &mut [Vec<Option<u8>>]) {
        for (&gi, &m) in gs.iter().zip(masks) {
            let g = &groups[gi];
            if m != 0 {
                self.hist = [self.hist[1], (place_at(g), m)];
            }
            for (i, l) in self.place(g, m) {
                if let Some(v) = voice(self.kind, &g.notes[i]) {
                    self.voices.push((v, l, place_at(g)));
                    let w = place_at(g).div_euclid(ROLE_SPAN);
                    let mut c = self.role_at(v, w);
                    c[l as usize] += 1.0;
                    self.roles.insert(v, (c, w));
                }
                out[gi][i] = Some(l);
                self.last[l as usize] = g.ms;
                let r = &mut self.run[l as usize];
                *r = if place_at(g) - self.at[l as usize] <= EIGHTH {
                    r.saturating_add(1)
                } else {
                    1
                };
                self.at[l as usize] = place_at(g);
                self.key[l as usize] = sound(self.kind, &g.notes[i]);
                self.vkey[l as usize] = self.voice(&g.notes[i]);
                if g.notes.len() == 1 {
                    self.single_at = Some((place_at(g), l, g.notes[i].origin));
                }
                let hold = g.notes[i].hold_ms;
                if hold > 0 {
                    self.held[l as usize] = g.ms + hold as i64 + 1;
                }
            }
        }
    }

    /// Drops sounds laid longer ago than `VOICE_SPAN` before `t`.
    fn forget(&mut self, t: i64) {
        let keep = self
            .voices
            .iter()
            .position(|x| t - x.2 <= VOICE_SPAN)
            .unwrap_or(self.voices.len());
        self.voices.drain(..keep);
    }

    /// How likely (log) `masks`' first groups follow the lanes laid before.
    fn join(&self, groups: &[Group], gs: &[usize], masks: &[u8]) -> f64 {
        let mut hist = self.hist.to_vec();
        hist.retain(|h| h.1 != 0);
        let mut sum = 0.0;
        for (&gi, &m) in gs.iter().zip(masks).take(JOIN_GROUPS) {
            let t = place_at(&groups[gi]);
            sum += self.lib.follow(self.n, &hist, t, m);
            hist.push((t, m));
        }
        sum
    }

    /// How well `masks` follows the original lanes' moves: 1 all the way.
    fn motion(&self, groups: &[Group], gs: &[usize], masks: &[u8]) -> f64 {
        let mid = |m: u8| {
            let (s, c) = (0..8)
                .filter(|l| m & (1 << l) != 0)
                .fold((0, 0), |(s, c), l| (s + l, c + 1));
            s as f64 / c.max(1) as f64
        };
        let orig = |gi: usize| {
            let ns = &groups[gi].notes;
            ns.iter().map(|n| n.origin as f64).sum::<f64>() / ns.len().max(1) as f64
        };
        let (mut agree, mut steps) = (0, 0);
        for k in 1..gs.len() {
            let a = (orig(gs[k]) - orig(gs[k - 1])).signum();
            let b = (mid(masks[k]) - mid(masks[k - 1])).signum();
            steps += 1;
            agree += (a == b) as usize;
        }
        if steps == 0 {
            0.5
        } else {
            agree as f64 / steps as f64
        }
    }

    /// The best match for `gs`, a piece `span` long at `phase` in its bar.
    fn pick(
        &mut self,
        groups: &[Group],
        gs: &[usize],
        span: u16,
        phase: u16,
        keys: bool,
    ) -> Option<(Piece, Vec<u8>, Turn)> {
        let shape: Vec<(u16, u8)> = gs
            .iter()
            .map(|&gi| {
                let g = &groups[gi];
                (snap(g.slot) - phase, g.notes.len().min(self.n) as u8)
            })
            .collect();
        let all = self
            .lib
            .pieces
            .get(&shape_key(self.n, span, phase, &shape))?;
        let mut look: Vec<&Piece> = Vec::new();
        if let Some((chart, end, _)) = self.prev {
            look.extend(all.iter().filter(|p| p.chart == chart && p.start == end));
        }
        if all.len() <= LOOK {
            // A model's piece comes as often as charts have it, in a row:
            // once is enough here.
            look.extend(all.iter().enumerate().filter_map(|(i, p)| {
                (i == 0 || all[i - 1].at != p.at || p.chart != NO_CHART).then_some(p)
            }));
        } else {
            for _ in 0..LOOK {
                look.push(&all[(self.rng.next_u64() % all.len() as u64) as usize]);
            }
        }
        let mut best: Option<(f64, Piece, Turn)> = None;
        for p in look {
            let own = &self.lib.masks[p.at as usize..p.at as usize + p.len as usize];
            let turns = [false, true].into_iter().flat_map(|flip| {
                let flipped: Vec<u8> = own.iter().map(|&m| turn(m, self.n, (flip, 0))).collect();
                moves(&flipped, self.n).map(move |s| (flip, s))
            });
            for t in turns {
                let masks: Vec<u8> = own.iter().map(|&m| turn(m, self.n, t)).collect();
                if !self.fits(groups, gs, &masks) {
                    continue;
                }
                if off("shift") && t.1 != 0 {
                    continue;
                }
                let mut score = self.rng.next_unit() * NOISE - SHIFT * t.1.unsigned_abs() as f64;
                if let Some((chart, end, was)) = self.prev {
                    if p.chart == chart && was == t {
                        score += if p.start == end { GO_ON } else { SAME_CHART };
                    }
                }
                if keys {
                    score += MOTION * self.motion(groups, gs, &masks);
                }
                score += self.jack_score(groups, gs, &masks);
                score += CONTOUR * self.contour(groups, gs, &masks);
                score -= FULL_HAND * self.full_hands(groups, gs, &masks) as f64;
                score -= ANCHOR * self.anchors(groups, gs, &masks) as f64;
                score += JOIN * self.join(groups, gs, &masks);
                if !off("voice") {
                    score += VOICE * self.voicing(groups, gs, &masks);
                }
                if !off("role") {
                    score += ROLE * self.role(groups, gs, &masks);
                }
                score += TRIG_FIT * self.trig_fit(groups, gs, &masks);
                if best.as_ref().is_none_or(|b| score > b.0) {
                    best = Some((score, *p, t));
                }
            }
        }
        let (_, p, t) = best?;
        let masks = self.lib.masks[p.at as usize..p.at as usize + p.len as usize]
            .iter()
            .map(|&m| turn(m, self.n, t))
            .collect();
        Some((p, masks, t))
    }

    /// Lanes for one group with no match: of the lane sets of its size that
    /// break no jack time or held lane, the one the chain (`follow`) likes
    /// best after the lanes before, eighth jacks of another sound costing as
    /// in `pick`; with none free, the lanes left longest.
    fn single(&mut self, groups: &[Group], gi: usize, out: &mut [Vec<Option<u8>>]) {
        let g = &groups[gi];
        let want = g.notes.len().min(self.n) as u32;
        let mut hist = self.hist.to_vec();
        hist.retain(|h| h.1 != 0);
        let mut best: Option<(f64, u8)> = None;
        for m in 1..(1u16 << self.n) {
            let m = m as u8;
            if m.count_ones() != want || !self.fits(groups, &[gi], &[m]) {
                continue;
            }
            let score = JOIN * self.lib.follow(self.n, &hist, place_at(g), m)
                + self.jack_score(groups, &[gi], &[m])
                + CONTOUR * self.contour(groups, &[gi], &[m])
                - FULL_HAND * self.full_hands(groups, &[gi], &[m]) as f64
                - ANCHOR * self.anchors(groups, &[gi], &[m]) as f64
                + if off("voice") {
                    0.0
                } else {
                    VOICE * self.voicing(groups, &[gi], &[m])
                }
                + if off("role") {
                    0.0
                } else {
                    ROLE * self.role(groups, &[gi], &[m])
                }
                + TRIG_FIT * self.trig_fit(groups, &[gi], &[m])
                + self.rng.next_unit() * NOISE;
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, m));
            }
        }
        let mask = match best {
            Some((_, m)) => m,
            None => {
                // A keyboard chart leaves a note to play by itself rather than
                // jack a lane hit a moment before (a 4K chord of four right
                // after a fast roll, Cross Galaxy 77).
                let keys = matches!(self.kind, Source::Keys { .. });
                let mut free: Vec<(i64, u8)> = (0..self.n as u8)
                    .filter(|&l| g.ms >= self.held[l as usize])
                    .filter(|&l| !keys || g.ms - self.last[l as usize] >= QUICK_JACK_MS)
                    .map(|l| (self.last[l as usize], l))
                    .collect();
                free.sort_unstable();
                let busy = self.busy(g.ms);
                let mut m = 0u8;
                for &(_, l) in &free {
                    let more = m | 1 << l;
                    if m.count_ones() < want && !crate::hides(self.n, more as u16, busy) {
                        m = more;
                    }
                }
                m
            }
        };
        self.put(groups, &[gi], &[mask], out);
        self.prev = None;
    }
}

/// How a copy arrangement laid its groups out (`stats`).
#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    /// Groups copied in pieces a bar, half, quarter and eighth long.
    pub copied: [usize; 4],
    /// Of those, groups in a piece that went on from the last piece's copy.
    pub went_on: usize,
    /// Groups that took the lanes of a piece with the same sounds before.
    pub repeated: usize,
    /// Groups laid one by one, with no match.
    pub single: usize,
}

/// `groups` laid out by copying (`cp`); `None` without a library or one with
/// no charts of `a.lanes` lanes.
pub(crate) fn arrange(
    a: &Arrange,
    kind: Source,
    jack_ms: f64,
    groups: &[Group],
    sounds: Option<&crate::Sounds>,
) -> Option<Vec<Vec<Option<u8>>>> {
    run(a, kind, jack_ms, groups, sounds, &mut Stats::default())
}

/// How `arrange` lays `groups` out, for measuring.
pub fn stats(a: &Arrange, kind: Source, jack_ms: f64, groups: &[Group]) -> Option<Stats> {
    let mut st = Stats::default();
    run(a, kind, jack_ms, groups, None, &mut st)?;
    Some(st)
}

fn run(
    a: &Arrange,
    kind: Source,
    jack_ms: f64,
    groups: &[Group],
    sounds: Option<&crate::Sounds>,
    st: &mut Stats,
) -> Option<Vec<Vec<Option<u8>>>> {
    let lib = library()?;
    let n = a.lanes.clamp(1, MAX_LANES as u8) as usize;
    if lib.charts(n as u8) == 0 {
        return None;
    }
    let keys = matches!(kind, Source::Keys { .. });
    let mut out: Vec<Vec<Option<u8>>> = groups.iter().map(|g| vec![None; g.notes.len()]).collect();
    let mut lay = Lay {
        lib,
        n,
        jack: jack_ms,
        last: [i64::MIN / 4; MAX_LANES],
        held: [i64::MIN / 4; MAX_LANES],
        at: [i64::MIN / 4; MAX_LANES],
        key: [0; MAX_LANES],
        run: [0; MAX_LANES],
        vkey: [0; MAX_LANES],
        single_at: None,
        vox: match (kind, sounds) {
            (Source::Keys { .. }, Some(s)) => crate::intent::voices(s),
            _ => HashMap::new(),
        },
        rng: SplitMix64::new(a.seed ^ 0x636f_7079),
        kind,
        hist: [(0, 0); 2],
        prev: None,
        voices: Vec::new(),
        roles: HashMap::new(),
        fit: if kind == Source::Drums && n == 8 {
            drum_fit(groups)
        } else {
            HashMap::new()
        },
    };
    // Pieces laid before, by their sounds: the lanes they took.
    let mut seen: HashMap<u64, Vec<u8>> = HashMap::new();
    let own: Vec<usize> = (0..groups.len())
        .filter(|&g| groups[g].notes.first().is_some_and(|n| n.from.is_none()))
        .collect();
    // The pieces of each bar to lay, longest first: (groups, span, phase).
    let mut todo: Vec<(Vec<usize>, u16, u16)> = Vec::new();
    let mut i = 0;
    while i < own.len() {
        let bar = groups[own[i]].bar;
        let mut e = i;
        while e < own.len() && groups[own[e]].bar == bar {
            e += 1;
        }
        todo.push((own[i..e].to_vec(), BAR_SLOTS, 0));
        i = e;
        while let Some((gs, span, phase)) = todo.pop() {
            if let Some(&first) = gs.first() {
                lay.forget(place_at(&groups[first]));
            }
            // Sounds of the piece, for a repeat.
            let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ ((span as u64) << 32 | phase as u64);
            for &gi in &gs {
                let g = &groups[gi];
                let mut ss: Vec<u32> = g.notes.iter().map(|x| sound(kind, x)).collect();
                ss.sort_unstable();
                for x in std::iter::once((snap(g.slot) - phase) as u32).chain(ss) {
                    h = (h ^ x as u64).wrapping_mul(0x0100_0000_01b3);
                }
            }
            if let Some(masks) = seen.get(&h).cloned() {
                if lay.fits(groups, &gs, &masks) {
                    lay.put(groups, &gs, &masks, &mut out);
                    lay.prev = None;
                    st.repeated += gs.len();
                    continue;
                }
            }
            if let Some((p, masks, t)) = lay.pick(groups, &gs, span, phase, keys) {
                lay.put(groups, &gs, &masks, &mut out);
                if lay.prev == Some((p.chart, p.start, t)) {
                    st.went_on += gs.len();
                }
                let level = LENGTHS.iter().position(|&l| l == span).unwrap_or(0);
                st.copied[level] += gs.len();
                lay.prev = (p.chart != NO_CHART).then_some((p.chart, p.start + p.span as u32, t));
                seen.insert(h, masks);
                continue;
            }
            if span > *LENGTHS.last().unwrap_or(&BAR_SLOTS) {
                // Halves, the later pushed first so the earlier comes off first.
                let half = span / 2;
                let (a, b): (Vec<usize>, Vec<usize>) = gs
                    .iter()
                    .partition(|&&gi| snap(groups[gi].slot) - phase < half);
                if !b.is_empty() {
                    todo.push((b, half, phase + half));
                }
                if !a.is_empty() {
                    todo.push((a, half, phase));
                }
                continue;
            }
            st.single += gs.len();
            for gi in gs {
                lay.single(groups, gi, &mut out);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Note;

    fn group(bar: u32, slot: u16, origins: &[u8]) -> Group {
        Group {
            ms: (bar as i64 * BAR_SLOTS as i64 + slot as i64) * 2,
            bar,
            slot,
            accent: 0,
            notes: origins
                .iter()
                .map(|&o| Note {
                    origin: o,
                    key: o as u16 + 1,
                    ticks: 0,
                    hold_ms: 0,
                    from: None,
                })
                .collect(),
        }
    }

    #[test]
    fn a_bar_with_a_match_is_copied_whole() {
        let lib = Library::parse("@ 4 a\n1 0 1\n1 240 2\n1 480 4\n1 720 8\n@ 4 b\n1 0 8\n");
        let a = Arrange {
            lanes: 4,
            ..Default::default()
        };
        let gs: Vec<Group> = [0, 240, 480, 720]
            .iter()
            .map(|&s| group(3, s, &[5]))
            .collect();
        let _ = install(lib);
        let out = arrange(&a, Source::Keys { lanes: 8 }, 100.0, &gs, None).unwrap();
        assert_eq!(
            out,
            vec![vec![Some(0)], vec![Some(1)], vec![Some(2)], vec![Some(3)]]
        );
    }

    #[test]
    fn a_model_keeps_what_charts_share() {
        // Three charts share the first bar's lanes; one has a bar of its own.
        let shared = "1 0 1
1 240 2
1 480 4
1 720 8
";
        let text = format!(
            "@ 4 a
{shared}@ 4 b
{shared}@ 4 c
{shared}2 0 3
2 480 12
@ 6 d
1 0 1
"
        );
        let lib = Library::from_model(&export_model(&text, 3, 1)).unwrap();
        assert_eq!((lib.charts(4), lib.charts(6)), (3, 1));
        let key = |shape: &[(u16, u8)]| shape_key(4, BAR_SLOTS, 0, shape);
        let whole = &lib.pieces[&key(&[(0, 1), (240, 1), (480, 1), (720, 1)])];
        // Once for each chart that has it.
        assert_eq!(whole.len(), 3);
        let p = whole[0];
        assert_eq!(&lib.masks[p.at as usize..][..p.len as usize], &[1, 2, 4, 8]);
        assert!(!lib.pieces.contains_key(&key(&[(0, 2), (480, 2)])));
        assert!(Library::from_model(b"nope").is_none());
    }

    #[test]
    fn the_built_in_model_reads() {
        let lib = Library::from_model(MODEL).unwrap();
        assert!(lib.charts(4) > 0 && lib.charts(6) > 0 && lib.charts(8) > 0);
    }

    #[test]
    fn shapes_tell_sizes_apart() {
        assert_ne!(
            shape_key(4, 960, 0, &[(0, 1)]),
            shape_key(4, 960, 0, &[(0, 2)])
        );
        assert_ne!(
            shape_key(4, 480, 0, &[(0, 1)]),
            shape_key(4, 480, 480, &[(0, 1)])
        );
    }
}
