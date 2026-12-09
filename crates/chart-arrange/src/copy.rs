//! The copy arrangement (`cp`): lanes copied from hand-made charts, a piece
//! at a time, after Time-based Chart Partitioning (Hanzen, Halina and
//! Guzdial, AIIDE 2025; `docs/specs/chart_generation_research.md`).
//!
//! The library is a set of hand-made charts at 4, 6 and 8 lanes, each a list
//! of groups (bar, place in the bar, lanes hit). The crate holds no charts:
//! the caller reads a library (`Library::parse`) and hands it over once
//! (`install`); without one, `cp` lays the chart out as `pat` does.
//!
//! Each bar of the chart is matched whole against the library's bars: the
//! same places in the bar and the same number of notes at each. A bar with
//! no match is split in halves, then quarters, then eighths; a piece with no
//! match at an eighth takes lanes note by note. Of a piece's matches, the
//! one that goes on from where the last piece's copy ended (the same chart,
//! the next place) is taken first, so long stretches of one hand-made chart
//! come through whole; then one whose lanes move as the chart's own lanes do
//! (a keyboard chart's `origin`, B40). A match that hits a lane sooner than
//! the jack time, or a lane a long note holds, is not taken. A piece whose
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
/// An eighth of a bar, in slots.
const EIGHTH: i64 = BAR_SLOTS as i64 / 8;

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
        let mut chart: Vec<(u32, u16, u8)> = Vec::new();
        let mut lanes = 0usize;
        let mut id = 0u32;
        for line in text.lines().chain(std::iter::once("@ 0 end")) {
            let mut f = line.split_ascii_whitespace();
            match f.next() {
                Some("@") => {
                    if lanes > 0 && !chart.is_empty() {
                        lib.add(lanes, id, &chart);
                        lib.charts[lanes] += 1;
                        id += 1;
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
        lib
    }

    /// How many charts of `lanes` lanes it has.
    pub fn charts(&self, lanes: u8) -> usize {
        self.charts.get(lanes as usize).copied().unwrap_or(0)
    }

    fn add(&mut self, lanes: usize, chart: u32, groups: &[(u32, u16, u8)]) {
        let base = self.masks.len() as u32;
        self.masks.extend(groups.iter().map(|g| g.2));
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
                    self.pieces
                        .entry(shape_key(lanes, span, phase, &shape))
                        .or_default()
                        .push(Piece {
                            chart,
                            start: bar * BAR_SLOTS as u32 + phase as u32,
                            span,
                            at: base + s as u32,
                            len: (t - s) as u16,
                        });
                    s = t;
                }
            }
            i = e;
        }
    }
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

/// The note's sound, for telling repeated pieces.
fn sound(kind: Source, n: &crate::Note) -> u32 {
    match kind {
        Source::Drums => n.origin as u32,
        _ => n.key as u32 | (n.origin as u32) << 16,
    }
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
    rng: SplitMix64,
    kind: Source,
    /// The last piece copied: its chart and where it ended.
    prev: Option<(u32, u32)>,
}

impl Lay<'_> {
    /// Whether `masks` can go on `gs` (group indices) as they stand.
    fn fits(&self, groups: &[Group], gs: &[usize], masks: &[u8]) -> bool {
        let mut last = self.last;
        for (&gi, &m) in gs.iter().zip(masks) {
            let g = &groups[gi];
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

    /// Each note of `g` that `m` gives a lane, and the lane: by original
    /// lane, onto the mask's lanes left to right.
    fn place(&self, g: &Group, m: u8) -> Vec<(usize, u8)> {
        let lanes = (0..self.n as u8).filter(|l| m & (1 << l) != 0);
        let mut order: Vec<usize> = (0..g.notes.len()).collect();
        order.sort_by_key(|&i| (g.notes[i].origin, i));
        order.into_iter().zip(lanes).collect()
    }

    /// How many lanes `masks` hits again an eighth or sooner after another
    /// sound.
    fn jacks8(&self, groups: &[Group], gs: &[usize], masks: &[u8]) -> usize {
        let (mut at, mut key) = (self.at, self.key);
        let mut count = 0;
        for (&gi, &m) in gs.iter().zip(masks) {
            let g = &groups[gi];
            let t = place_at(g);
            for (i, l) in self.place(g, m) {
                let (l, k) = (l as usize, sound(self.kind, &g.notes[i]));
                count += (t - at[l] <= EIGHTH && key[l] != k) as usize;
                at[l] = t;
                key[l] = k;
            }
        }
        count
    }

    /// Puts `masks` on `gs`; notes past a group's lanes play by themselves.
    fn put(&mut self, groups: &[Group], gs: &[usize], masks: &[u8], out: &mut [Vec<Option<u8>>]) {
        for (&gi, &m) in gs.iter().zip(masks) {
            let g = &groups[gi];
            for (i, l) in self.place(g, m) {
                out[gi][i] = Some(l);
                self.last[l as usize] = g.ms;
                self.at[l as usize] = place_at(g);
                self.key[l as usize] = sound(self.kind, &g.notes[i]);
                let hold = g.notes[i].hold_ms;
                if hold > 0 {
                    self.held[l as usize] = g.ms + hold as i64 + 1;
                }
            }
        }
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
    ) -> Option<(Piece, Vec<u8>)> {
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
        if let Some((chart, end)) = self.prev {
            look.extend(all.iter().filter(|p| p.chart == chart && p.start == end));
        }
        if all.len() <= LOOK {
            look.extend(all.iter());
        } else {
            for _ in 0..LOOK {
                look.push(&all[(self.rng.next_u64() % all.len() as u64) as usize]);
            }
        }
        let mut best: Option<(f64, Piece)> = None;
        for p in look {
            let masks = &self.lib.masks[p.at as usize..p.at as usize + p.len as usize];
            if !self.fits(groups, gs, masks) {
                continue;
            }
            let mut score = self.rng.next_unit() * NOISE;
            if let Some((chart, end)) = self.prev {
                if p.chart == chart {
                    score += if p.start == end { GO_ON } else { SAME_CHART };
                }
            }
            if keys {
                score += MOTION * self.motion(groups, gs, masks);
            }
            score -= JACK8 * self.jacks8(groups, gs, masks) as f64;
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, *p));
            }
        }
        let (_, p) = best?;
        let masks = self.lib.masks[p.at as usize..p.at as usize + p.len as usize].to_vec();
        Some((p, masks))
    }

    /// Lanes for one group with no match: free lanes (not hit within the jack
    /// time, not held), the hand the last group did not use first.
    fn single(&mut self, groups: &[Group], gi: usize, out: &mut [Vec<Option<u8>>]) {
        let g = &groups[gi];
        let want = g.notes.len().min(self.n);
        let mut free: Vec<(f64, u8)> = (0..self.n as u8)
            .filter(|&l| g.ms >= self.held[l as usize])
            .map(|l| {
                let since = (g.ms - self.last[l as usize]) as f64;
                let soon = if since < self.jack { 100.0 } else { 0.0 }
                    + if place_at(g) - self.at[l as usize] <= EIGHTH {
                        JACK8
                    } else {
                        0.0
                    };
                (soon - since.min(2000.0) / 1000.0 + self.rng.next_unit(), l)
            })
            .collect();
        free.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut mask = 0u8;
        for &(_, l) in free.iter().take(want) {
            mask |= 1 << l;
        }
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
) -> Option<Vec<Vec<Option<u8>>>> {
    run(a, kind, jack_ms, groups, &mut Stats::default())
}

/// How `arrange` lays `groups` out, for measuring.
pub fn stats(a: &Arrange, kind: Source, jack_ms: f64, groups: &[Group]) -> Option<Stats> {
    let mut st = Stats::default();
    run(a, kind, jack_ms, groups, &mut st)?;
    Some(st)
}

fn run(
    a: &Arrange,
    kind: Source,
    jack_ms: f64,
    groups: &[Group],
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
        rng: SplitMix64::new(a.seed ^ 0x636f_7079),
        kind,
        prev: None,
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
            if let Some((p, masks)) = lay.pick(groups, &gs, span, phase, keys) {
                lay.put(groups, &gs, &masks, &mut out);
                if lay.prev == Some((p.chart, p.start)) {
                    st.went_on += gs.len();
                }
                let level = LENGTHS.iter().position(|&l| l == span).unwrap_or(0);
                st.copied[level] += gs.len();
                lay.prev = Some((p.chart, p.start + p.span as u32));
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
        let out = arrange(&a, Source::Keys { lanes: 8 }, 100.0, &gs).unwrap();
        assert_eq!(
            out,
            vec![vec![Some(0)], vec![Some(1)], vec![Some(2)], vec![Some(3)]]
        );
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
