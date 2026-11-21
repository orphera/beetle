//! The neural arrangement (`nn`): a small network trained on hand-made 4K,
//! 6K and 8K charts (docs/plans/2026-11-21-arrange-nn-plan.md) picks each
//! note's lane in time order. For every free lane it reads 36 features of
//! what was placed so far (when the lane was last hit, the last groups'
//! lanes, the lanes one, two, four and eight beats back, the hands' load,
//! where in the beat the note is); one network scores each lane, and the lane
//! is drawn from the scores' softmax with the arrangement's seed, so the same
//! key always gives the same chart.
//!
//! The features and the draw follow the training script exactly
//! (scratch/nn/nnfeat.py, export_nn.py); the tests compare with its output.

use crate::{Group, SplitMix64, BAR_SLOTS};
use std::collections::HashMap;

#[path = "nn_weights.rs"]
mod weights;
use weights::{B1, B2, B3, FEATURES, HIDDEN, W1, W2, W3};

const MAX_LANES: usize = 8;
/// Gaps are read up to this long, ms.
const GAP_CAP: f64 = 4000.0;
/// Sampling temperature: 1 keeps the network's odds (the most human-like
/// patterns in the evaluation; picking the best lane repeats shapes).
const TEMPERATURE: f64 = 1.0;

/// Each group's lanes, as `crate::arrange` gives them: `None` for a note
/// that plays by itself (another part's note, or no lane free).
pub fn arrange(lanes: u8, seed: u64, groups: &[Group]) -> Vec<Vec<Option<u8>>> {
    let n = (lanes as usize).clamp(2, MAX_LANES);
    let mut st = State::new(n);
    let mut rng = SplitMix64::new(seed);
    let mut out = Vec::with_capacity(groups.len());
    for g in groups {
        if g.borrowed() {
            out.push(vec![None; g.notes.len()]);
            continue;
        }
        let t = g.ms as f64;
        let beat = g.bar as f64 * 4.0 + g.slot as f64 * 4.0 / BAR_SLOTS as f64;
        let mut chosen: Vec<usize> = Vec::new();
        let mut row = Vec::with_capacity(g.notes.len());
        let mut placed: Vec<(usize, f64)> = Vec::new();
        for (i, note) in g.notes.iter().enumerate() {
            let hold = note.hold_ms as f64;
            let (x, mask) = st.features(t, beat, g.notes.len(), i, hold, &chosen);
            if !mask.iter().any(|&m| m) {
                row.push(None);
                continue;
            }
            let mut s = [f64::NEG_INFINITY; MAX_LANES];
            for l in 0..MAX_LANES {
                if mask[l] {
                    s[l] = score(&x[l]) as f64;
                }
            }
            let l = draw(&s, &mask, &mut rng);
            chosen.push(l);
            row.push(Some(l as u8));
            placed.push((l, hold));
        }
        st.place(t, beat, &placed);
        out.push(row);
    }
    out
}

/// Rule costs mixed into the network's scores (`rule`, B39).
#[derive(Debug, Clone, Copy)]
pub struct Rules {
    /// The shortest time between two hits on one lane, ms.
    pub jack_ms: f64,
}

/// Paths kept from group to group.
const BEAM: usize = 4;
/// Ways kept per path while a group's notes are placed one by one.
const WIDTH: usize = 3;
/// A lane hit again sooner than `jack_ms`: this, and up to as much again
/// the sooner it is.
const JACK: f64 = 2.0;
/// Quick groups (closer than `RUN_MS`) on one hand: free up to `RUN_FREE`,
/// then this much for each more.
const RUN: f64 = 0.7;
const RUN_FREE: u32 = 2;
const RUN_MS: f64 = 200.0;
/// 8K: a trigger on the same outer lane as the last one costs this; one on
/// the other side (or the first) gains `TRIG_OTHER`, as the search would
/// otherwise keep the network's likelier inner lanes and drop triggers.
const TRIG_SAME: f64 = 0.8;
const TRIG_OTHER: f64 = 0.4;

#[derive(Clone)]
struct Path {
    st: State,
    /// The network's log odds less the rule costs, with the draw's noise.
    score: f64,
    node: usize,
    /// The hand of the last group (0 left, 1 right, 2 both) and its ms.
    hand: u8,
    hand_ms: f64,
    /// Quick groups in a row on that hand.
    run: u32,
    /// The outer lane of the last trigger played alone.
    trig: Option<usize>,
}

fn hand_of(lanes: impl Iterator<Item = usize>, half: usize) -> u8 {
    let (mut left, mut right) = (false, false);
    for l in lanes {
        left |= l < half;
        right |= l >= half;
    }
    match (left, right) {
        (true, false) => 0,
        (false, true) => 1,
        _ => 2,
    }
}

/// `arrange` with the rules: a beam search where each lane's score is the
/// network's log odds less the rule costs, plus Gumbel noise from the seed
/// (with one path this is the plain draw from those odds).
pub fn arrange_mixed(lanes: u8, seed: u64, groups: &[Group], rules: Rules) -> Vec<Vec<Option<u8>>> {
    let n = (lanes as usize).clamp(2, MAX_LANES);
    let half = n / 2;
    let mut rng = SplitMix64::new(seed);
    let mut gumbel = || -(-(rng.next_unit().max(1e-300)).ln()).ln();
    // (parent, row), a node per group a path went through.
    let mut nodes: Vec<(usize, Vec<Option<u8>>)> = Vec::with_capacity(groups.len() * BEAM);
    let mut beam = vec![Path {
        st: State::new(n),
        score: 0.0,
        node: usize::MAX,
        hand: 2,
        hand_ms: f64::NEG_INFINITY,
        run: 0,
        trig: None,
    }];
    for g in groups {
        if g.borrowed() {
            for p in beam.iter_mut() {
                nodes.push((p.node, vec![None; g.notes.len()]));
                p.node = nodes.len() - 1;
            }
            continue;
        }
        let t = g.ms as f64;
        let beat = g.bar as f64 * 4.0 + g.slot as f64 * 4.0 / BAR_SLOTS as f64;
        // (score, path, lanes)
        let mut cands: Vec<(f64, usize, Vec<Option<u8>>)> = Vec::new();
        for (pi, p) in beam.iter().enumerate() {
            let mut parts: Vec<(f64, Vec<Option<u8>>)> = vec![(p.score, Vec::new())];
            for (i, note) in g.notes.iter().enumerate() {
                let hold = note.hold_ms as f64;
                let mut grown = Vec::new();
                for (sc, row) in &parts {
                    let chosen: Vec<usize> = row.iter().flatten().map(|&l| l as usize).collect();
                    let (x, mask) = p.st.features(t, beat, g.notes.len(), i, hold, &chosen);
                    if !mask.iter().any(|&m| m) {
                        let mut r = row.clone();
                        r.push(None);
                        grown.push((*sc, r));
                        continue;
                    }
                    let mut s = [f64::NEG_INFINITY; MAX_LANES];
                    for l in 0..MAX_LANES {
                        if mask[l] {
                            s[l] = score(&x[l]) as f64 / TEMPERATURE;
                        }
                    }
                    let mx = s.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                    let lse = mx
                        + s.iter()
                            .filter(|v| v.is_finite())
                            .map(|v| (v - mx).exp())
                            .sum::<f64>()
                            .ln();
                    let outer_taken = chosen.iter().any(|&c| c == 0 || c == n - 1);
                    for l in (0..MAX_LANES).filter(|&l| mask[l]) {
                        let mut cost = 0.0;
                        if let Some(lt) = p.st.last_t[l] {
                            let dt = t - lt;
                            if dt < rules.jack_ms {
                                cost += JACK * (2.0 - dt / rules.jack_ms);
                            }
                        }
                        if n == 8 && (l == 0 || l == n - 1) && !outer_taken {
                            match p.trig {
                                Some(o) if o == l => cost += TRIG_SAME,
                                _ => cost -= TRIG_OTHER,
                            }
                        }
                        let mut r = row.clone();
                        r.push(Some(l as u8));
                        grown.push((sc + s[l] - lse - cost + gumbel(), r));
                    }
                }
                grown.sort_by(|a, b| b.0.total_cmp(&a.0));
                grown.truncate(WIDTH);
                parts = grown;
            }
            for (mut sc, row) in parts {
                let hand = hand_of(row.iter().flatten().map(|&l| l as usize), half);
                if hand < 2 && hand == p.hand && t - p.hand_ms < RUN_MS && p.run + 1 > RUN_FREE {
                    sc -= RUN * (p.run + 1 - RUN_FREE) as f64;
                }
                cands.push((sc, pi, row));
            }
        }
        cands.sort_by(|a, b| b.0.total_cmp(&a.0));
        cands.truncate(BEAM);
        beam = cands
            .into_iter()
            .map(|(sc, pi, row)| {
                let mut p = beam[pi].clone();
                let placed: Vec<(usize, f64)> = row
                    .iter()
                    .zip(&g.notes)
                    .filter_map(|(l, nt)| l.map(|l| (l as usize, nt.hold_ms as f64)))
                    .collect();
                p.st.place(t, beat, &placed);
                if !placed.is_empty() {
                    let hand = hand_of(placed.iter().map(|&(l, _)| l), half);
                    p.run = if hand < 2 && hand == p.hand && t - p.hand_ms < RUN_MS {
                        p.run + 1
                    } else {
                        1
                    };
                    p.hand = hand;
                    p.hand_ms = t;
                }
                let mut outs = placed
                    .iter()
                    .map(|&(l, _)| l)
                    .filter(|&l| n == 8 && (l == 0 || l == n - 1));
                if let (Some(l), None) = (outs.next(), outs.next()) {
                    p.trig = Some(l);
                }
                p.score = sc;
                nodes.push((p.node, row));
                p.node = nodes.len() - 1;
                p
            })
            .collect();
    }
    let mut out = Vec::with_capacity(groups.len());
    let mut at = beam[0].node;
    while at != usize::MAX {
        let (parent, row) = std::mem::take(&mut nodes[at]);
        out.push(row);
        at = parent;
    }
    out.reverse();
    out
}

/// A lane drawn from the softmax of `s` over the free lanes.
fn draw(s: &[f64; MAX_LANES], mask: &[bool; MAX_LANES], rng: &mut SplitMix64) -> usize {
    let mx = (0..MAX_LANES)
        .filter(|&l| mask[l])
        .map(|l| s[l])
        .fold(f64::NEG_INFINITY, f64::max);
    let mut p = [0.0f64; MAX_LANES];
    let mut total = 0.0;
    for l in 0..MAX_LANES {
        if mask[l] {
            p[l] = ((s[l] - mx) / TEMPERATURE).exp();
            total += p[l];
        }
    }
    let u = rng.next_unit() * total;
    let mut acc = 0.0;
    let mut pick = 0;
    for l in 0..MAX_LANES {
        if mask[l] {
            acc += p[l];
            pick = l;
            if u < acc {
                break;
            }
        }
    }
    pick
}

/// The network's score for one lane's features.
fn score(x: &[f32; FEATURES]) -> f32 {
    let mut h1 = [0.0f32; HIDDEN];
    for (j, h) in h1.iter_mut().enumerate() {
        let mut a = B1[j];
        for (f, &v) in x.iter().enumerate() {
            a += v * W1[f * HIDDEN + j];
        }
        *h = a.max(0.0);
    }
    let mut out = B3;
    for j in 0..HIDDEN {
        let mut a = B2[j];
        for (i, &v) in h1.iter().enumerate() {
            a += v * W2[i * HIDDEN + j];
        }
        out += a.max(0.0) * W3[j];
    }
    out
}

/// What was placed so far.
#[derive(Clone)]
struct State {
    n: usize,
    last_t: [Option<f64>; MAX_LANES],
    /// When each lane's long note ends (free from then).
    end: [f64; MAX_LANES],
    /// Each lane's hits in the last second.
    hits: [Vec<f64>; MAX_LANES],
    /// The last two groups: (ms, lanes), newest last.
    prev: Vec<(f64, Vec<usize>)>,
    /// Lanes of the group at each beat (in 1/48 beat).
    beats: HashMap<i64, Vec<usize>>,
    /// The last 16 lanes placed.
    recent: Vec<usize>,
    pos: [f64; MAX_LANES],
    side: [f64; MAX_LANES],
}

impl State {
    fn new(n: usize) -> Self {
        let mut pos = [0.0; MAX_LANES];
        let mut side = [0.0; MAX_LANES];
        for l in 0..n {
            pos[l] = (l as f64 / (n - 1) as f64) * 2.0 - 1.0;
            side[l] = if pos[l] < 0.0 { -1.0 } else { 1.0 };
        }
        State {
            n,
            last_t: [None; MAX_LANES],
            end: [f64::NEG_INFINITY; MAX_LANES],
            hits: Default::default(),
            prev: Vec::new(),
            beats: HashMap::new(),
            recent: Vec::new(),
            pos,
            side,
        }
    }

    fn features(
        &self,
        t: f64,
        beat: f64,
        gsize: usize,
        idx: usize,
        hold: f64,
        chosen: &[usize],
    ) -> ([[f32; FEATURES]; MAX_LANES], [bool; MAX_LANES]) {
        let n = self.n;
        let nf = n as f64;
        let mut xs = [[0.0f32; FEATURES]; MAX_LANES];
        let mut mask = [false; MAX_LANES];
        let log_gap = |d: f64| d.min(GAP_CAP).ln_1p() / GAP_CAP.ln_1p();
        let p1 = self.prev.last();
        let p2 = if self.prev.len() > 1 {
            self.prev.get(self.prev.len() - 2)
        } else {
            None
        };
        let dt1 = p1.map_or(1.0, |p| log_gap(t - p.0));
        let dt2 = match (p1, p2) {
            (Some(a), Some(b)) => log_gap(a.0 - b.0),
            _ => 1.0,
        };
        let b48 = (beat * 48.0).round() as i64;
        let empty: Vec<usize> = Vec::new();
        let back: Vec<&Vec<usize>> = [1i64, 2, 4, 8]
            .iter()
            .map(|k| self.beats.get(&(b48 - k * 48)).unwrap_or(&empty))
            .collect();
        let rep4 = if back[2].is_empty() { 0.0 } else { 1.0 };
        let rep8 = if back[3].is_empty() { 0.0 } else { 1.0 };
        let fr = beat.rem_euclid(1.0);
        let q4 = (fr.abs() < 1e-3 || (fr - 1.0).abs() < 1e-3) as u8 as f64;
        let q8 = ((fr - 0.5).abs() < 1e-3) as u8 as f64;
        let q16 = ((fr - 0.25).abs() < 1e-3 || (fr - 0.75).abs() < 1e-3) as u8 as f64;
        let pl: &[usize] = p1.map_or(&[], |p| &p.1);
        let pmean = (!pl.is_empty()).then(|| pl.iter().sum::<usize>() as f64 / pl.len() as f64);
        let pside: f64 = pl.iter().map(|&q| self.side[q]).sum();
        let (mut load, mut tot) = (0.0, 0usize);
        for l in 0..n {
            let c = self.hits[l].iter().filter(|&&h| t - h < 1000.0).count();
            load += c as f64 * self.side[l];
            tot += c;
        }
        let load = load / (tot + 1) as f64;
        let rc = self.recent.len().max(1) as f64;
        for l in 0..n {
            if chosen.contains(&l) || self.end[l] > t {
                continue;
            }
            mask[l] = true;
            let s = self.side[l];
            let mut x = [0.0f64; FEATURES];
            x[0] = self.pos[l];
            x[1] = s;
            x[2] = (l == 0 || l == n - 1) as u8 as f64;
            x[3] = (n == 8 && l == 0) as u8 as f64;
            x[4] = (n == 4) as u8 as f64;
            x[5] = (n == 6) as u8 as f64;
            x[6] = (n == 8) as u8 as f64;
            match self.last_t[l] {
                None => {
                    x[7] = 1.0;
                    x[8] = 1.0;
                }
                Some(lt) => x[7] = log_gap(t - lt),
            }
            let hs = &self.hits[l];
            x[9] = hs.iter().filter(|&&h| t - h < 500.0).count() as f64 / 4.0;
            x[10] = hs.iter().filter(|&&h| t - h < 1000.0).count() as f64 / 8.0;
            x[11] = pl.contains(&l) as u8 as f64;
            x[12] = p2.is_some_and(|p| p.1.contains(&l)) as u8 as f64;
            if let Some(pm) = pmean {
                let d = pl.iter().map(|&q| q.abs_diff(l)).min().unwrap_or(0);
                x[13] = d as f64 / nf;
                x[14] = (l as f64 - pm) / nf;
                x[15] = (s * pside > 0.0) as u8 as f64;
                x[16] = (d == 1) as u8 as f64;
            } else {
                x[13] = 1.0;
            }
            x[17] = dt1;
            x[18] = dt2;
            x[19] = gsize as f64 / 4.0;
            x[20] = idx as f64 / 4.0;
            x[21] = (hold > 0.0) as u8 as f64;
            x[22] = hold.ln_1p() / 10.0;
            for k in 0..4 {
                x[23 + k] = back[k].contains(&l) as u8 as f64;
            }
            x[27] = rep4;
            x[28] = rep8;
            if chosen.is_empty() {
                x[30] = 1.0;
            } else {
                x[29] = chosen.iter().filter(|&&c| self.side[c] == s).count() as f64 / 3.0;
                x[30] = chosen.iter().map(|&c| c.abs_diff(l)).min().unwrap_or(0) as f64 / nf;
            }
            x[31] = q4;
            x[32] = q8;
            x[33] = q16;
            x[34] = load * s;
            x[35] = self.recent.iter().filter(|&&r| r == l).count() as f64 / rc;
            xs[l] = x.map(|v| v as f32);
        }
        (xs, mask)
    }

    fn place(&mut self, t: f64, beat: f64, placed: &[(usize, f64)]) {
        let mut lanes = Vec::with_capacity(placed.len());
        for &(l, hold) in placed {
            self.last_t[l] = Some(t);
            self.end[l] = if hold > 0.0 {
                t + hold + 1.0
            } else {
                f64::NEG_INFINITY
            };
            let hs = &mut self.hits[l];
            hs.push(t);
            hs.retain(|&h| t - h < 1000.0);
            self.recent.push(l);
            lanes.push(l);
        }
        if self.recent.len() > 16 {
            self.recent.drain(..self.recent.len() - 16);
        }
        self.prev.push((t, lanes.clone()));
        if self.prev.len() > 2 {
            self.prev.remove(0);
        }
        let b48 = (beat * 48.0).round() as i64;
        // Only eight beats back are read.
        self.beats.retain(|&k, _| k >= b48 - 8 * 48);
        self.beats.insert(b48, lanes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Note;

    /// export_nn.py's sample chart: 120 BPM sixteenths, a chord every
    /// eighth group, a 600 ms long note, a rest.
    fn sample() -> Vec<Group> {
        let mut gs = Vec::new();
        for i in 0..64u32 {
            if (40..44).contains(&i) {
                continue;
            }
            let (bar, slot) = (i * 60 / 960, (i * 60 % 960) as u16);
            let holds: Vec<u32> = match i {
                20 => vec![600],
                _ if i % 8 == 0 => vec![0, 0],
                _ => vec![0],
            };
            gs.push(Group {
                ms: i as i64 * 125,
                bar,
                slot,
                accent: 0,
                notes: holds
                    .into_iter()
                    .map(|h| Note {
                        origin: 0,
                        key: 0,
                        ticks: 0,
                        hold_ms: h,
                        from: None,
                    })
                    .collect(),
            });
        }
        gs
    }

    fn lanes_text(out: &[Vec<Option<u8>>]) -> String {
        out.iter()
            .flatten()
            .map(|l| l.map_or('-', |l| (b'0' + l) as char))
            .collect()
    }

    /// The same lanes as the training script for the same seed
    /// (scratch/nn/export_nn.py, seed 7).
    #[test]
    fn matches_the_training_script() {
        let gs = sample();
        let want = [
            (
                4,
                "1032102102132132103210123103123021201310231001231231012120321121212",
            ),
            (
                6,
                "2053213203154343421351235401525032420521352001244342023230432332333",
            ),
            (
                8,
                "3063424324065453523542436614626134520723463112354362143342632453435",
            ),
        ];
        for (lanes, want) in want {
            assert_eq!(lanes_text(&arrange(lanes, 7, &gs)), want, "{lanes}K");
        }
    }

    #[test]
    fn a_long_note_holds_its_lane_and_chords_split() {
        let gs = sample();
        for lanes in [4u8, 6, 8] {
            for seed in 0..20 {
                let out = arrange(lanes, seed, &gs);
                for (g, row) in gs.iter().zip(&out) {
                    let mut seen = Vec::new();
                    for l in row.iter().flatten() {
                        assert!(*l < lanes && !seen.contains(l));
                        seen.push(*l);
                    }
                    let _ = g;
                }
                // The long note at group 20 (600 ms) keeps its lane through
                // the next four sixteenths.
                let ln = out[20][0].unwrap();
                for row in &out[21..25] {
                    assert!(!row.contains(&Some(ln)), "{lanes}K seed {seed}");
                }
            }
        }
    }

    #[test]
    fn seeds_change_the_chart_and_repeat_it() {
        let gs = sample();
        assert_eq!(arrange(6, 3, &gs), arrange(6, 3, &gs));
        assert_ne!(arrange(6, 3, &gs), arrange(6, 4, &gs));
    }

    /// 8K sixteenths, one note each: the plain network often hits a lane
    /// again a sixteenth later and keeps its triggers on one side; the rules
    /// cut both down, and the same seed still gives the same chart.
    #[test]
    fn rules_cut_quick_repeats_and_one_sided_triggers() {
        let gs: Vec<Group> = (0..256u32)
            .map(|i| Group {
                ms: i as i64 * 125,
                bar: i / 16,
                slot: (i % 16 * 60) as u16,
                accent: 0,
                notes: vec![Note {
                    origin: 0,
                    key: 0,
                    ticks: 0,
                    hold_ms: 0,
                    from: None,
                }],
            })
            .collect();
        let rules = Rules { jack_ms: 250.0 };
        let stats = |out: &[Vec<Option<u8>>]| {
            let lanes: Vec<u8> = out.iter().map(|r| r[0].unwrap()).collect();
            let jacks = lanes.windows(2).filter(|w| w[0] == w[1]).count();
            let trigs: Vec<u8> = lanes
                .iter()
                .copied()
                .filter(|&l| l == 0 || l == 7)
                .collect();
            let same = trigs.windows(2).filter(|w| w[0] == w[1]).count();
            (jacks, same, trigs.len())
        };
        let (mut plain, mut mixed) = ((0, 0), (0, 0));
        for seed in 0..8 {
            let a = stats(&arrange(8, seed, &gs));
            let m = arrange_mixed(8, seed, &gs, rules);
            assert_eq!(m, arrange_mixed(8, seed, &gs, rules));
            let b = stats(&m);
            assert!(b.2 > 0);
            plain = (plain.0 + a.0, plain.1 + a.1);
            mixed = (mixed.0 + b.0, mixed.1 + b.1);
        }
        assert!(mixed.0 * 2 < plain.0, "{plain:?} {mixed:?}");
        assert!(mixed.1 < plain.1, "{plain:?} {mixed:?}");
    }
}
