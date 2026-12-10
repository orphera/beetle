//! The neural arrangement (`nn`): a small network trained on hand-made 4K,
//! 6K and 8K charts (docs/plans/2026-11-21-arrange-nn-plan.md) picks each
//! note's lane in time order. For every free lane it reads 62 features of
//! what was placed so far (when the lane was last hit, the last groups'
//! lanes, the lanes one, two, four and eight beats back, the hands' load,
//! where in the beat the note is), of the original chart (B40: where the
//! note's original lane is, which way it moved from the last group, its
//! order in a chord) and of the song (the lanes the same rhythm, and the
//! same rhythm with the same original lanes, took last time; how far into
//! the song and how dense it is there) and, at 4K and 6K, of its key sound
//! (B41: how loud, bright, low and long among the chart's sounds, where the
//! same sound went last time); one network scores each lane, and the lane
//! is drawn from the scores' softmax with the arrangement's seed, so the same
//! key always gives the same chart.
//!
//! The features and the draw follow the training script exactly
//! (scratch/nn/nnfeat.py, export_nn.py); the tests compare with its output.

use crate::sound::Sound;
use crate::{Group, Source, SplitMix64, BAR_SLOTS};

/// Each key sound's measures (`sound::measure`), by `Note::key`.
pub type Sounds = HashMap<u16, Sound>;
use std::collections::HashMap;

#[path = "nn_weights.rs"]
mod weights;
use weights::{B1, B2, B3, FEATURES, HIDDEN, W1, W2, W3};

const MAX_LANES: usize = 8;
/// Gaps are read up to this long, ms.
const GAP_CAP: f64 = 4000.0;
/// Sampling temperature. Below 1 the likelier lanes win more often: with
/// the phrase memory (B40) that keeps returning phrases as they were, as
/// hand-made charts do (0.5: a phrase comes back with the same lanes about
/// as often as in them; at 1 half as often).
const TEMPERATURE: f64 = 0.5;
/// 8K: taken off the outer lanes' scores. At `TEMPERATURE` the network puts
/// twice the triggers of hand-made charts; with this, about as many (21%).
const OUTER: f32 = 0.75;
/// 8K GFDM: the outer lanes raised instead, for the notes `trig_ok` lets
/// through (snares, cymbals, strong kicks; guitar accents). The network
/// learned triggers from DJMAX key charts and seldom gives them to drums.
/// Only while the triggers so far are under `GFDM_SHARE` of the notes: in
/// an easy chart nearly every note is on a beat and would be one.
const OUTER_GFDM: f32 = -2.0;
const GFDM_SHARE: f64 = 0.2;
/// 8K: the outer lanes raised this much for the notes that are triggers by
/// nature (`crate::trig_pref`: a cymbal, a keyboard chart's scratch), always.
const PREF: f32 = -3.0;
/// GFDM: a drum or guitar stream keeps one rhythm bar after bar, so the
/// phrase memory (B40) would hand every note the lanes of the last and lock
/// it into a short loop. GFDM charts go without it, drawn hotter.
const GFDM_TEMPERATURE: f64 = 0.8;

/// Each group's lanes, as `crate::arrange` gives them: `None` for a note
/// that plays by itself (another part's note, or no lane free).
pub fn arrange(
    lanes: u8,
    seed: u64,
    groups: &[Group],
    kind: Source,
    sounds: Option<&Sounds>,
) -> Vec<Vec<Option<u8>>> {
    let n = (lanes as usize).clamp(2, MAX_LANES);
    let mut st = State::new(n);
    let mut rng = SplitMix64::new(seed);
    let mut out = Vec::with_capacity(groups.len());
    let ctx = Context::new(groups, kind, sounds);
    st.memory = !ctx.gfdm;
    for (gi, g) in groups.iter().enumerate() {
        if g.borrowed() {
            out.push(vec![None; g.notes.len()]);
            continue;
        }
        let t = g.ms as f64;
        let beat = g.bar as f64 * 4.0 + g.slot as f64 * 4.0 / BAR_SLOTS as f64;
        st.begin(t, beat, ctx.origins(gi), ctx.at[gi], &ctx.keys[gi]);
        let mut chosen: Vec<usize> = Vec::new();
        let mut chosen_idx: Vec<usize> = Vec::new();
        let mut row = Vec::with_capacity(g.notes.len());
        let mut placed: Vec<(usize, f64, usize)> = Vec::new();
        for (i, note) in g.notes.iter().enumerate() {
            let hold = note.hold_ms as f64;
            let (x, mut mask) = st.features(t, beat, g.notes.len(), i, hold, &chosen, &chosen_idx);
            gate(&mut mask, ctx.trig_ok[gi][i], n);
            if !mask.iter().any(|&m| m) {
                row.push(None);
                continue;
            }
            let mut s = [f64::NEG_INFINITY; MAX_LANES];
            for l in 0..MAX_LANES {
                if mask[l] {
                    s[l] = lane_score(&x[l], l, n, ctx.outer(&st, gi, i)) as f64 / ctx.temperature;
                }
            }
            trig_sides(&mut s, &mask, st.last_trig, n);
            let l = draw(&s, &mask, &mut rng);
            chosen.push(l);
            chosen_idx.push(i);
            row.push(Some(l as u8));
            placed.push((l, hold, i));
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
pub fn arrange_mixed(
    lanes: u8,
    seed: u64,
    groups: &[Group],
    kind: Source,
    sounds: Option<&Sounds>,
    rules: Rules,
) -> Vec<Vec<Option<u8>>> {
    let ctx = Context::new(groups, kind, sounds);
    let n = (lanes as usize).clamp(2, MAX_LANES);
    let half = n / 2;
    let mut rng = SplitMix64::new(seed);
    let mut gumbel = || -(-(rng.next_unit().max(1e-300)).ln()).ln();
    // (parent, row), a node per group a path went through.
    let mut nodes: Vec<(usize, Vec<Option<u8>>)> = Vec::with_capacity(groups.len() * BEAM);
    let mut beam = vec![Path {
        st: State {
            memory: !ctx.gfdm,
            ..State::new(n)
        },
        score: 0.0,
        node: usize::MAX,
        hand: 2,
        hand_ms: f64::NEG_INFINITY,
        run: 0,
    }];
    for (gi, g) in groups.iter().enumerate() {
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
        for p in beam.iter_mut() {
            p.st.begin(t, beat, ctx.origins(gi), ctx.at[gi], &ctx.keys[gi]);
        }
        for (pi, p) in beam.iter().enumerate() {
            let mut parts: Vec<(f64, Vec<Option<u8>>)> = vec![(p.score, Vec::new())];
            for (i, note) in g.notes.iter().enumerate() {
                let hold = note.hold_ms as f64;
                let mut grown = Vec::new();
                for (sc, row) in &parts {
                    let chosen: Vec<usize> = row.iter().flatten().map(|&l| l as usize).collect();
                    let chosen_idx: Vec<usize> =
                        (0..row.len()).filter(|&j| row[j].is_some()).collect();
                    let (x, mut mask) =
                        p.st.features(t, beat, g.notes.len(), i, hold, &chosen, &chosen_idx);
                    gate(&mut mask, ctx.trig_ok[gi][i], n);
                    if !mask.iter().any(|&m| m) {
                        let mut r = row.clone();
                        r.push(None);
                        grown.push((*sc, r));
                        continue;
                    }
                    let mut s = [f64::NEG_INFINITY; MAX_LANES];
                    for l in 0..MAX_LANES {
                        if mask[l] {
                            s[l] = lane_score(&x[l], l, n, ctx.outer(&p.st, gi, i)) as f64
                                / ctx.temperature;
                        }
                    }
                    trig_sides(&mut s, &mask, p.st.last_trig, n);
                    let mx = s.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                    let lse = mx
                        + s.iter()
                            .filter(|v| v.is_finite())
                            .map(|v| (v - mx).exp())
                            .sum::<f64>()
                            .ln();
                    for l in (0..MAX_LANES).filter(|&l| mask[l]) {
                        let mut cost = 0.0;
                        if let Some(lt) = p.st.last_t[l] {
                            let dt = t - lt;
                            if dt < rules.jack_ms {
                                cost += JACK * (2.0 - dt / rules.jack_ms);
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
                let placed: Vec<(usize, f64, usize)> = row
                    .iter()
                    .zip(&g.notes)
                    .enumerate()
                    .filter_map(|(i, (l, nt))| l.map(|l| (l as usize, nt.hold_ms as f64, i)))
                    .collect();
                p.st.place(t, beat, &placed);
                if !placed.is_empty() {
                    let hand = hand_of(placed.iter().map(|&(l, _, _)| l), half);
                    p.run = if hand < 2 && hand == p.hand && t - p.hand_ms < RUN_MS {
                        p.run + 1
                    } else {
                        1
                    };
                    p.hand = hand;
                    p.hand_ms = t;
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

/// A lane drawn from the softmax of `s` (scores after the temperature) over
/// the free lanes.
fn draw(s: &[f64; MAX_LANES], mask: &[bool; MAX_LANES], rng: &mut SplitMix64) -> usize {
    let mx = (0..MAX_LANES)
        .filter(|&l| mask[l])
        .map(|l| s[l])
        .fold(f64::NEG_INFINITY, f64::max);
    let mut p = [0.0f64; MAX_LANES];
    let mut total = 0.0;
    for l in 0..MAX_LANES {
        if mask[l] {
            p[l] = (s[l] - mx).exp();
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

/// 8K: a note that may not be a trigger keeps off the outer lanes, unless
/// they are all that is free.
fn gate(mask: &mut [bool; MAX_LANES], ok: bool, n: usize) {
    if n == 8 && !ok && (1..7).any(|l| mask[l]) {
        mask[0] = false;
        mask[7] = false;
    }
}

/// DJMAX 8B: a trigger is on the other side from the last one this often.
const TRIG_ALT: f64 = 0.7;

/// 8K: the network says whether a note is a trigger, not which side: the
/// outer lanes' odds are pooled and split, the other side from the last
/// trigger taking `TRIG_ALT` (half each before the first). At a low
/// temperature the network otherwise keeps to one side. `z`: scores after
/// the temperature (nnfeat.trig_sides).
fn trig_sides(z: &mut [f64; MAX_LANES], mask: &[bool; MAX_LANES], last: Option<usize>, n: usize) {
    if n != 8 || !(mask[0] && mask[7]) {
        return;
    }
    let m = z[0].max(z[7]);
    let t = m + ((z[0] - m).exp() + (z[7] - m).exp()).ln();
    match last {
        None => {
            z[0] = t + 0.5f64.ln();
            z[7] = z[0];
        }
        Some(l) => {
            z[7 - l] = t + TRIG_ALT.ln();
            z[l] = t + (1.0 - TRIG_ALT).ln();
        }
    }
}

/// The network's score for lane `l` of `n`, outer lanes of 8K lowered by
/// `outer`.
fn lane_score(x: &[f32; FEATURES], l: usize, n: usize, outer: f32) -> f32 {
    let s = score(x);
    if n == 8 && (l == 0 || l == 7) {
        s - outer
    } else {
        s
    }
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
    /// The last group times, newest last.
    times: Vec<f64>,
    /// The original lanes of the last group (0..1), when all were known.
    prev_o: Option<Vec<f64>>,
    /// Phrase memory: the lanes a group took last time, by its rhythm, and
    /// by its rhythm and original lanes; with the beat it was at.
    mem_r: HashMap<Vec<i64>, (f64, Vec<usize>)>,
    mem_o: HashMap<Vec<i64>, (f64, Vec<usize>)>,
    cur: Cur,
    /// 8K: the outer lane of the last trigger alone.
    last_trig: Option<usize>,
    /// The key sounds of the last group, and where each sound went last
    /// (beat, lane).
    prev_keys: Vec<u16>,
    key_lane: HashMap<u16, (f64, usize)>,
    /// Notes placed, and of them on the outer lanes of 8K.
    placed: usize,
    outer: usize,
    /// Whether the phrase memory is read (not for GFDM).
    memory: bool,
}

/// A key sound's last lane is remembered this many beats.
const KEY_BEATS: f64 = 32.0;

/// The group being placed (`State::begin`).
#[derive(Clone, Default)]
struct Cur {
    origins: Vec<Option<f64>>,
    prog: f64,
    dens: f64,
    kr: Vec<i64>,
    ko: Option<Vec<i64>>,
    mr: Option<Vec<usize>>,
    mo: Option<Vec<usize>>,
    keys: Vec<NoteKey>,
}

/// The phrase memory reaches this many beats back.
const MEM_BEATS: f64 = 128.0;

/// Per chart: each note's original lane (0..1) and each group's place in
/// the song (progress 0..1, density around it).
struct Context {
    origins: Vec<Vec<Option<f64>>>,
    at: Vec<(f64, f64)>,
    keys: Vec<Vec<NoteKey>>,
    /// 8K: each note may be a trigger (`crate::trig_ok`).
    trig_ok: Vec<Vec<bool>>,
    /// A GFDM chart (`OUTER_GFDM`).
    gfdm: bool,
    /// 8K: the notes that are triggers by nature (`crate::trig_pref`).
    trig_pref: Vec<Vec<bool>>,
    temperature: f64,
}

/// A note's key sound (B41): its id (0 none), its measures' ranks among the
/// chart's sounds (loud, bright, low, long; 0..1) when measured, and how
/// common it is in the chart (log1p of its notes over log1p of all).
type NoteKey = (u16, Option<[f64; 4]>, f64);

/// Each sound's measures ranked among the chart's sounds, 0..1 (by value,
/// then key; one sound 0.5): nnfeat.ranks.
fn ranks(snd: &[(u16, Sound)]) -> HashMap<u16, [f64; 4]> {
    let mut out: HashMap<u16, [f64; 4]> = snd.iter().map(|&(k, _)| (k, [0.5; 4])).collect();
    if snd.len() > 1 {
        for m in 0..4 {
            let mut ids: Vec<&(u16, Sound)> = snd.iter().collect();
            ids.sort_by(|a, b| a.1[m].total_cmp(&b.1[m]).then(a.0.cmp(&b.0)));
            for (r, (k, _)) in ids.into_iter().enumerate() {
                out.get_mut(k).unwrap()[m] = r as f64 / (snd.len() - 1) as f64;
            }
        }
    }
    out
}

impl Context {
    /// `from`: the original chart's lane count, when its notes' `origin`
    /// are lanes (a keyboard chart); otherwise no original lanes.
    /// A keyboard chart's notes keep their original lanes in `origin`, and
    /// its key sounds mean something by themselves; in a GFDM chart the same
    /// sound is the same drum or fret, hit over and over, so it has neither.
    fn new(groups: &[Group], kind: Source, sounds: Option<&Sounds>) -> Self {
        let from = match kind {
            Source::Keys { lanes } => Some(lanes),
            _ => None,
        };
        let origins = groups
            .iter()
            .map(|g| {
                g.notes
                    .iter()
                    .map(|nt| match from {
                        Some(m) if nt.from.is_none() => {
                            Some(nt.origin as f64 / (m.max(2) - 1) as f64)
                        }
                        _ => None,
                    })
                    .collect()
            })
            .collect();
        // Progress and density over the arranged groups (not the borrowed).
        let own: Vec<usize> = (0..groups.len())
            .filter(|&i| !groups[i].borrowed())
            .collect();
        let ts: Vec<f64> = own.iter().map(|&i| groups[i].ms as f64).collect();
        let mut at = vec![(0.0, 0.0); groups.len()];
        if let (Some(&t0), Some(&t1)) = (ts.first(), ts.last()) {
            let span = (t1 - t0).max(1.0);
            let total: usize = own.iter().map(|&i| groups[i].notes.len()).sum();
            let mean = (total as f64 / (span / 1000.0).max(1.0)).max(0.1);
            let mut pre = vec![0usize];
            for &i in &own {
                pre.push(pre[pre.len() - 1] + groups[i].notes.len());
            }
            for (k, &i) in own.iter().enumerate() {
                let t = ts[k];
                let a = ts.partition_point(|&x| x < t - 2000.0);
                let b = ts.partition_point(|&x| x <= t + 2000.0);
                let d = (pre[b] - pre[a]) as f64 / 4.0 / mean;
                at[i] = ((t - t0) / span, (d / 3.0).min(1.0));
            }
        }
        // Key sounds over the arranged groups.
        let mut cnt: HashMap<u16, usize> = HashMap::new();
        let mut total = 0usize;
        for &i in &own {
            for nt in &groups[i].notes {
                total += 1;
                if nt.key != 0 && from.is_some() {
                    *cnt.entry(nt.key).or_default() += 1;
                }
            }
        }
        let mut snd: Vec<(u16, Sound)> = sounds
            .map(|m| {
                cnt.keys()
                    .filter_map(|k| m.get(k).map(|v| (*k, *v)))
                    .collect()
            })
            .unwrap_or_default();
        snd.sort_by_key(|&(k, _)| k);
        let rk = ranks(&snd);
        let lt = (total.max(1) as f64).ln_1p();
        let keys = groups
            .iter()
            .map(|g| {
                g.notes
                    .iter()
                    .map(|nt| {
                        let k = if from.is_some() { nt.key } else { 0 };
                        let c = cnt.get(&k).copied().unwrap_or(0) as f64;
                        let k_rk = if k != 0 { rk.get(&k).copied() } else { None };
                        (k, k_rk, if k != 0 { c.ln_1p() / lt } else { 0.0 })
                    })
                    .collect()
            })
            .collect();
        let trig_pref: Vec<Vec<bool>> = groups
            .iter()
            .map(|g| {
                (0..g.notes.len())
                    .map(|i| crate::trig_pref(kind, g, i))
                    .collect()
            })
            .collect();
        // A keyboard chart with a scratch: the scratch is its trigger.
        let scratch = from.is_some() && trig_pref.iter().flatten().any(|&p| p);
        let trig_ok = groups
            .iter()
            .zip(&keys)
            .zip(&trig_pref)
            .map(|((g, ks), pref): ((&Group, &Vec<NoteKey>), &Vec<bool>)| {
                (0..g.notes.len())
                    .map(|i| {
                        pref[i] || (!scratch && crate::trig_ok(kind, g, i, ks[i].1.map(|r| r[0])))
                    })
                    .collect()
            })
            .collect();
        Context {
            origins,
            at,
            keys,
            trig_ok,
            gfdm: from.is_none(),
            trig_pref,
            temperature: if from.is_some() {
                TEMPERATURE
            } else {
                GFDM_TEMPERATURE
            },
        }
    }

    /// 8K: what is taken off the outer lanes' scores now.
    fn outer(&self, st: &State, gi: usize, i: usize) -> f32 {
        if self.trig_pref[gi][i] {
            PREF
        } else if self.gfdm && (st.outer as f64) < GFDM_SHARE * st.placed.max(1) as f64 {
            OUTER_GFDM
        } else {
            OUTER
        }
    }

    fn origins(&self, gi: usize) -> &[Option<f64>] {
        &self.origins[gi]
    }
}

/// Python's `round` (half to even), so keys match the training script.
fn pyround(v: f64) -> i64 {
    v.round_ties_even() as i64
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
            times: Vec::new(),
            prev_o: None,
            mem_r: HashMap::new(),
            mem_o: HashMap::new(),
            cur: Cur::default(),
            last_trig: None,
            prev_keys: Vec::new(),
            key_lane: HashMap::new(),
            placed: 0,
            outer: 0,
            memory: true,
        }
    }

    /// The context of the group about to be placed (nnfeat.State.begin).
    fn begin(
        &mut self,
        t: f64,
        beat: f64,
        origins: &[Option<f64>],
        (prog, dens): (f64, f64),
        keys: &[NoteKey],
    ) {
        let mut kr: Vec<i64> = Vec::new();
        let mut last = t;
        let k = self.times.len().min(4);
        kr.push(k as i64);
        for &pt in self.times[self.times.len() - k..].iter().rev() {
            kr.push(pyround(((last - pt).max(20.0) / 1000.0).log2() * 3.0));
            last = pt;
        }
        kr.push(origins.len() as i64);
        kr.push(pyround(beat.rem_euclid(4.0) * 4.0).rem_euclid(16));
        let mut ko = None;
        if !origins.is_empty() && origins.iter().all(|o| o.is_some()) {
            let mut q: Vec<i64> = origins.iter().map(|o| pyround(o.unwrap() * 8.0)).collect();
            q.sort();
            let mut key = kr.clone();
            key.push(q.len() as i64);
            key.extend(q);
            match &self.prev_o {
                Some(p) => {
                    let mut pq: Vec<i64> = p.iter().map(|&o| pyround(o * 8.0)).collect();
                    pq.sort();
                    key.push(pq.len() as i64);
                    key.extend(pq);
                }
                None => key.push(-1),
            }
            ko = Some(key);
        }
        let look = |mem: &HashMap<Vec<i64>, (f64, Vec<usize>)>, k: Option<&Vec<i64>>| {
            k.and_then(|k| mem.get(k))
                .filter(|(b, _)| beat - b <= MEM_BEATS)
                .map(|(_, lanes)| lanes.clone())
        };
        let mr = if self.memory {
            look(&self.mem_r, Some(&kr))
        } else {
            None
        };
        let mo = look(&self.mem_o, ko.as_ref());
        self.cur = Cur {
            origins: origins.to_vec(),
            prog,
            dens,
            kr,
            ko,
            mr,
            mo,
            keys: keys.to_vec(),
        };
    }

    #[allow(clippy::too_many_arguments)]
    fn features(
        &self,
        t: f64,
        beat: f64,
        gsize: usize,
        idx: usize,
        hold: f64,
        chosen: &[usize],
        chosen_idx: &[usize],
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
        let os = &self.cur.origins;
        let o = os.get(idx).copied().flatten();
        let ks = &self.cur.keys;
        let (key, snd, freq) = if n == 8 {
            // 8K is learned from DJMAX alone, which has no key sounds.
            (0, None, 0.0)
        } else {
            ks.get(idx).copied().unwrap_or((0, None, 0.0))
        };
        let kl = (key != 0)
            .then(|| self.key_lane.get(&key))
            .flatten()
            .filter(|(b, _)| beat - b <= KEY_BEATS);
        let key_prev = key != 0 && self.prev_keys.contains(&key);
        let mut louder = 0.0;
        if let Some(sn) = snd {
            let others: Vec<f64> = ks
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != idx)
                .filter_map(|(_, k)| k.1.map(|r| r[0]))
                .collect();
            if !others.is_empty() {
                let mx = others.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                louder = if sn[0] >= mx { 1.0 } else { -1.0 };
            }
        }
        let po = self
            .prev_o
            .as_ref()
            .map(|p| p.iter().sum::<f64>() / p.len() as f64);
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
            if let Some(o) = o {
                let op = o * 2.0 - 1.0;
                x[36] = 1.0;
                x[37] = op;
                x[38] = (op - self.pos[l]).abs();
                if let (Some(po), Some(prev)) = (po, &self.prev_o) {
                    let d = o - po;
                    x[39] = (d * 2.0).clamp(-1.0, 1.0);
                    if let Some(pm) = pmean {
                        if d.abs() > 1e-6 && (l as f64 - pm).abs() > 1e-6 {
                            x[40] = if (d > 0.0) == (l as f64 > pm) {
                                1.0
                            } else {
                                -1.0
                            };
                        }
                    }
                    let same = prev.iter().any(|q| (o - q).abs() < 1e-6);
                    x[41] = same as u8 as f64;
                    x[42] = (same && pl.contains(&l)) as u8 as f64;
                }
                let (mut agree, mut cnt) = (0.0, 0);
                for (&c, &ci) in chosen.iter().zip(chosen_idx) {
                    let Some(oc) = os.get(ci).copied().flatten() else {
                        continue;
                    };
                    if (oc - o).abs() < 1e-6 {
                        continue;
                    }
                    agree += if (o > oc) == (l > c) { 1.0 } else { -1.0 };
                    cnt += 1;
                }
                if cnt > 0 {
                    x[43] = agree / cnt as f64;
                }
            }
            if let Some(mr) = &self.cur.mr {
                x[44] = mr.contains(&l) as u8 as f64;
                x[45] = mr.contains(&(n - 1 - l)) as u8 as f64;
                x[46] = 1.0;
            }
            if let Some(mo) = &self.cur.mo {
                x[47] = mo.contains(&l) as u8 as f64;
                x[48] = 1.0;
            }
            x[49] = self.cur.prog;
            x[50] = self.cur.dens;
            if let Some(sn) = snd {
                x[51] = 1.0;
                x[52..56].copy_from_slice(&sn);
                x[61] = louder;
            }
            if key != 0 {
                x[56] = 1.0;
                x[57] = freq;
                x[58] = key_prev as u8 as f64;
                x[59] = (key_prev && pl.contains(&l)) as u8 as f64;
                if let Some(&(_, kl)) = kl {
                    x[60] = if kl == l { 1.0 } else { -1.0 };
                }
            }
            xs[l] = x.map(|v| v as f32);
        }
        (xs, mask)
    }

    /// `placed`: (lane, hold ms, the note's index in the group).
    fn place(&mut self, t: f64, beat: f64, placed: &[(usize, f64, usize)]) {
        let mut lanes = Vec::with_capacity(placed.len());
        self.placed += placed.len();
        if self.n == 8 {
            self.outer += placed.iter().filter(|p| p.0 == 0 || p.0 == 7).count();
        }
        for &(l, hold, _) in placed {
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
        self.beats.insert(b48, lanes.clone());
        let cur = std::mem::take(&mut self.cur);
        self.mem_r.insert(cur.kr, (beat, lanes.clone()));
        if let Some(ko) = cur.ko {
            self.mem_o.insert(ko, (beat, lanes));
        }
        self.prev_keys = cur.keys.iter().map(|k| k.0).filter(|&k| k != 0).collect();
        for &(l, _, i) in placed {
            if let Some(&(k, _, _)) = cur.keys.get(i) {
                if k != 0 {
                    self.key_lane.insert(k, (beat, l));
                }
            }
        }
        let os = &cur.origins;
        self.prev_o = (!os.is_empty() && os.iter().all(|o| o.is_some()))
            .then(|| os.iter().map(|o| o.unwrap()).collect());
        self.times.push(t);
        if self.times.len() > 5 {
            self.times.remove(0);
        }
        if self.n == 8 {
            let mut outs = placed
                .iter()
                .map(|&(l, _, _)| l)
                .filter(|&l| l == 0 || l == 7);
            match (outs.next(), outs.next()) {
                (Some(l), None) => self.last_trig = Some(l),
                (Some(_), Some(_)) => self.last_trig = None,
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Note, Source};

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
            // Original lanes climbing a 7-key chart; a chord, that lane and
            // three up.
            let origins = [(i % 7) as u8, ((i + 3) % 7) as u8];
            gs.push(Group {
                ms: i as i64 * 125,
                bar,
                slot,
                accent: 0,
                notes: holds
                    .into_iter()
                    .zip(origins)
                    .enumerate()
                    .map(|(j, (h, origin))| Note {
                        origin,
                        key: (i % 5 + 1) as u16 + j as u16,
                        ticks: 0,
                        hold_ms: h,
                        from: None,
                    })
                    .collect(),
            });
        }
        gs
    }

    /// export_nn.py's SOUNDS.
    fn sounds() -> Sounds {
        [
            (1, [-6.0, 7.5, 0.8, -1.0, 0.0, 0.0]),
            (2, [-12.0, 10.0, 0.2, -2.5, 0.0, 0.0]),
            (3, [-9.0, 9.0, 0.4, -1.5, 0.0, 0.0]),
            (4, [-20.0, 11.5, 0.05, -3.0, 0.0, 0.0]),
            (5, [-3.0, 6.0, 0.9, 0.5, 0.0, 0.0]),
            (6, [-15.0, 12.0, 0.1, -2.0, 0.0, 0.0]),
        ]
        .into_iter()
        .collect()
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
                "0123102301232103210321203212303102130312130122132031212012311021312",
            ),
            (
                6,
                "0134250314552354525323525435425234250423250233253200243202452323423",
            ),
            (
                8,
                "2052435324535453425634353424636253425734253424345213425342352435342",
            ),
        ];
        for (lanes, want) in want {
            assert_eq!(
                lanes_text(&arrange(
                    lanes,
                    7,
                    &gs,
                    Source::Keys { lanes: 7 },
                    Some(&sounds())
                )),
                want,
                "{lanes}K"
            );
        }
    }

    #[test]
    fn a_long_note_holds_its_lane_and_chords_split() {
        let gs = sample();
        for lanes in [4u8, 6, 8] {
            for seed in 0..20 {
                let out = arrange(lanes, seed, &gs, Source::Keys { lanes: 7 }, Some(&sounds()));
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
        assert_eq!(
            arrange(6, 3, &gs, Source::Keys { lanes: 7 }, Some(&sounds())),
            arrange(6, 3, &gs, Source::Keys { lanes: 7 }, Some(&sounds()))
        );
        assert_ne!(
            arrange(6, 3, &gs, Source::Keys { lanes: 7 }, Some(&sounds())),
            arrange(6, 4, &gs, Source::Keys { lanes: 7 }, Some(&sounds()))
        );
    }

    /// 8K sixteenths, one note each: the rules add no quick repeats or
    /// one-sided triggers, and the same seed still gives the same chart.
    #[test]
    fn rules_add_no_quick_repeats_or_one_sided_triggers() {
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
        let (mut plain, mut mixed, mut trigs) = ((0, 0), (0, 0), 0);
        for seed in 0..8 {
            let a = stats(&arrange(8, seed, &gs, Source::Keys { lanes: 7 }, None));
            let m = arrange_mixed(8, seed, &gs, Source::Keys { lanes: 7 }, None, rules);
            assert_eq!(
                m,
                arrange_mixed(8, seed, &gs, Source::Keys { lanes: 7 }, None, rules)
            );
            let b = stats(&m);
            plain = (plain.0 + a.0, plain.1 + a.1);
            mixed = (mixed.0 + b.0, mixed.1 + b.1);
            trigs += b.2;
        }
        assert!(trigs > 0);
        assert!(mixed.0 <= plain.0, "{plain:?} {mixed:?}");
        assert!(mixed.1 <= plain.1 + 1, "{plain:?} {mixed:?}");
    }
}
