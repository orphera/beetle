//! The intent arrangement (`int`, B58): lanes laid by a few rules a player
//! can notice and that hold through the song, learnt from a chart written
//! by hand from an intent plan and played (Poppin' Shower, 2026-12-10,
//! `docs/plans/2026-12-10-intent-arrange-plan.md`). A placement beats a
//! random one when the player can feel why the notes are where they are.
//!
//! On 8 lanes (two triggers outside six keys), for keyboard charts:
//!
//! 0. The keys call, the triggers answer. The keys play what has a pitch
//!    (`sound::CLARITY`, or less clearly when most of its instrument's hits
//!    do: a line stays a line), in the scale; the triggers are outside it and
//!    answer between the call's notes: sounds with no clear pitch, and low
//!    stabs between a melody's notes. A bar's first half answers on the left
//!    trigger, its second on the right, a couplet. A sound that keeps the beat
//!    (`pulse`) is not an answer: it goes under the calls (rule 9), and calls
//!    with them in bars where little else does.
//! 1. Higher is further right: the keys follow the pitch against the bar's
//!    middle pitch, so the melody's shape is drawn as it is (by the order of
//!    the pitches when there are more than the keys).
//! 2. A drum that rolls (four hits or more, an eighth apart or closer)
//!    trills between the triggers.
//! 3. The scratch is always a trigger.
//! 4. A melody that runs up or down walks the keys that way (stairs).
//! 6. The same sound in the same place: each bar is laid from its own
//!    sounds, so a bar that comes back looks the same.
//! 7. The answers grow through the song: early on, and where the keys
//!    already move in sixteenths, a roll trills only on the eighths.
//! 8. A stream of single notes quicker than eighths goes hand to hand,
//!    each hand by pitch over its own three keys (`hands`).
//! 9. Nothing the original asks to hit is dropped for the rules above: the
//!    beat, answers at the same time as a call and answers past a half bar's
//!    share go on the keys the calls leave, one key an instrument, the
//!    instruments that take turns on different hands (`want_fills`), where
//!    they find their key free without moving a call (`fill`).
//!
//! (Rule 5 of the plan, both triggers on a phrase's first crash, is left out:
//! it needs a note of no sound.) Other lane counts and GFDM parts are not
//! laid here (`None`): the caller lays them as `auto`.

use crate::sound::{Sound, CLARITY, PITCH};
use crate::{Group, Sounds, Source, BAR_SLOTS};

const LT: u8 = 0;
const RT: u8 = 7;
const KEYS: [u8; 6] = [1, 2, 3, 4, 5, 6];
/// How clearly a sound has its pitch for it to be in the scale (a call).
/// Tuned on Poppin' Shower's key sounds: leads, pianos and basses 0.66 and
/// up, cymbals, hats, claps and breaks 0.45 and under.
const TONE: f32 = 0.5;
/// How clearly a sound has its pitch to be in the scale when most of its
/// instrument's hits are (a synth line sliced into sixteenths, AXION).
const TONE_LINE: f32 = 0.3;
/// An eighth of a bar, in bars.
const EIGHTH: f64 = 0.125;
const EPS: f64 = 1e-6;
/// Hits from which a quick stream is a roll (rule 2) or a melody a stair
/// (rule 4, five on eighths).
const ROLL_MIN: usize = 4;
const STAIR_MIN: usize = 5;
/// Semitones between a bar's low and high notes from which the low ones are
/// a voice of their own, and the share of the high ones' count up to which
/// that low voice is stabs that answer (rule 0).
const SPLIT: f64 = 7.0;
const STAB_SHARE: f64 = 0.8;
/// Semitones a key apart in an unheard chart, where the original lane
/// stands for the pitch.
const STEP: f64 = 2.0;
/// The share of the song in which answers stay on eighths (rule 7).
const EARLY: f64 = 0.25;
/// Answers a half bar keeps at most, early and later (rule 7): the rest
/// go on the keys (rule 9).
const ANSWERS: [usize; 2] = [2, 3];
/// Hits of one instrument a bar, on eighths, no further apart than a
/// quarter and through the bar, from which it keeps the beat when the next
/// or last bar has much the same rhythm (`PULSE_SAME`; a build-up that
/// quickens does not).
const PULSE_MIN: usize = 4;
/// The share of hits two bars' rhythms have in common above which they
/// keep the same beat.
const PULSE_SAME: f64 = 0.75;
/// Calls a bar (distinct times) under which the beat joins them.
const FEW: usize = 6;
/// Single calls quicker than an eighth from which they go hand to hand
/// (rule 8).
const STREAM_MIN: usize = 4;
/// Lanes a time holds at most with a fill on it (rule 9).
const FILL_KEYS: u32 = 3;
/// Bars an instrument answers from one side.
const PHRASE: u32 = 4;
/// Slots of an eighth.
const SLOT8: u16 = BAR_SLOTS / 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Call,
    Stair,
    Answer,
    Roll,
    Pulse,
    /// An answer at the same time as a call: it goes with the beat on the
    /// keys (`want_fills`), as a pulse does.
    With,
    /// Plays by itself.
    Sound,
}

#[derive(Debug, Clone)]
struct N {
    g: usize,
    i: usize,
    /// Bars from the start, with the place in the bar.
    t: f64,
    ms: i64,
    bar: u32,
    slot: u16,
    /// Its instrument: sounds alike but for their pitch (`instruments`).
    inst: u16,
    /// Its pitch when it has a clear one (a call).
    pitch: Option<f64>,
    /// Where it sorts among the keys when it has no pitch: its brightness.
    bright: f64,
    loud: f64,
    scratch: bool,
    hold: u32,
    role: Role,
    want: u8,
}

/// The lanes of `groups` laid by intent, or `None` when this does not lay
/// the chart (not 8 lanes, or not a keyboard chart).
pub(crate) fn arrange(
    lanes: u8,
    kind: Source,
    jack: f64,
    groups: &[Group],
    sounds: Option<&Sounds>,
) -> Option<Vec<Vec<Option<u8>>>> {
    let Source::Keys { lanes: from } = kind else {
        return None;
    };
    if lanes != 8 {
        return None;
    }
    let mut ns = notes(from, groups, sounds);
    if ns.is_empty() {
        return Some(groups.iter().map(|g| vec![None; g.notes.len()]).collect());
    }
    pulses(&mut ns);
    rolls(&mut ns);
    stabs(&mut ns);
    stairs(&mut ns);
    for n in ns.iter_mut().filter(|n| n.role == Role::Call) {
        if n.pitch.is_none() || n.scratch {
            n.role = Role::Answer;
        }
    }
    beat_calls(&mut ns);
    between(&mut ns);
    let span = (ns[ns.len() - 1].ms - ns[0].ms).max(1) as f64;
    let first = ns[0].ms;
    let early = |n: &N| ((n.ms - first) as f64 / span) < EARLY;
    let busy = busy_halves(&ns);
    // Rule 7: a roll trills on the eighths early and over busy keys.
    for n in ns.iter_mut().filter(|n| n.role == Role::Roll) {
        let half = (n.bar, n.slot >= BAR_SLOTS / 2);
        if n.slot % SLOT8 != 0 && (early(n) || busy.contains(&half)) {
            n.role = Role::Sound;
        }
    }
    budget(&mut ns, early);
    want_triggers(&mut ns);
    want_keys(&mut ns);
    want_fills(&mut ns);
    Some(lay(&ns, jack, groups))
}

/// The arranged part's notes, in time order.
fn notes(from: u8, groups: &[Group], sounds: Option<&Sounds>) -> Vec<N> {
    let first_bar = groups.first().map_or(0, |g| g.bar);
    let inst = sounds.map(instruments).unwrap_or_default();
    let inst_of = |key: u16| inst.get(&key).copied().unwrap_or(key);
    let clear = |s: &Sound| s[CLARITY] >= TONE && s[PITCH] > 0.0;
    // The instruments most of whose hits have a clear pitch: their other
    // hits, heard less clearly, are of the same line.
    let mut hits: std::collections::HashMap<u16, (usize, usize)> = Default::default();
    for nt in groups.iter().flat_map(|g| &g.notes) {
        if let Some(s) = sounds.and_then(|m| m.get(&nt.key)) {
            let e = hits.entry(inst_of(nt.key)).or_default();
            e.0 += clear(s) as usize;
            e.1 += 1;
        }
    }
    let line = |key: u16| hits.get(&inst_of(key)).is_some_and(|&(p, n)| p * 2 > n);
    let mut out = Vec::new();
    for (gi, g) in groups.iter().enumerate() {
        let low_origin = g
            .notes
            .iter()
            .filter(|n| n.from.is_none())
            .map(|n| n.origin)
            .min();
        for (i, nt) in g.notes.iter().enumerate() {
            if nt.from.is_some() {
                continue;
            }
            // A scratch: the group has one (`accent` 2) and this is the
            // chart's first or (double play) last lane.
            let s: Option<&Sound> = sounds.and_then(|m| m.get(&nt.key));
            // Unheard, a scratch stands for a scratch sound; heard, a sound
            // with no clear pitch answers anyway, and one with a pitch on the
            // scratch lane is a note like any other.
            let scratch = sounds.is_none()
                && g.accent == 2
                && (nt.origin == 0 && low_origin == Some(0)
                    || matches!(from, 12 | 16) && nt.origin == from - 1);
            let pitch = match (sounds, s) {
                // Not heard: the original lane stands for the pitch.
                (None, _) => Some(nt.origin as f64 * STEP),
                (Some(_), Some(s)) if clear(s) => Some(s[PITCH] as f64),
                (Some(_), Some(s)) if s[CLARITY] >= TONE_LINE && s[PITCH] > 0.0 && line(nt.key) => {
                    Some(s[PITCH] as f64)
                }
                _ => None,
            };
            out.push(N {
                g: gi,
                i,
                t: (g.bar - first_bar) as f64 + g.slot as f64 / BAR_SLOTS as f64,
                ms: g.ms,
                bar: g.bar,
                slot: g.slot,
                inst: inst_of(nt.key),
                pitch,
                bright: s.map_or(nt.origin as f64, |s| s[1] as f64),
                loud: s.map_or(0.0, |s| s[0] as f64),
                scratch,
                hold: nt.hold_ms,
                role: Role::Call,
                want: 0,
            });
        }
    }
    out
}

/// Sounds alike but for their pitch: within these of each other in
/// loudness (dB), brightness, low share and length (log seconds).
const ALIKE: [f32; 4] = [4.0, 1.0, 0.12, 0.8];

/// Each key's instrument: the first key (in key order) its sound is like.
fn instruments(sounds: &Sounds) -> std::collections::HashMap<u16, u16> {
    let mut keys: Vec<u16> = sounds.keys().copied().collect();
    keys.sort_unstable();
    let mut heads: Vec<(u16, Sound)> = Vec::new();
    let mut out = std::collections::HashMap::new();
    for k in keys {
        let s = sounds[&k];
        let like = |h: &Sound| (0..4).all(|m| (h[m] - s[m]).abs() <= ALIKE[m]);
        let head = match heads.iter().find(|(_, h)| like(h)) {
            Some(&(h, _)) => h,
            None => {
                heads.push((k, s));
                k
            }
        };
        out.insert(k, head);
    }
    out
}

/// Each key sound's voice: keys of one instrument (`instruments`) and, for
/// a clear pitch, the same semitone share one, so slices of a sampled line
/// count as the sound they are.
pub(crate) fn voices(sounds: &Sounds) -> std::collections::HashMap<u16, u32> {
    let inst = instruments(sounds);
    sounds
        .iter()
        .map(|(&k, s)| {
            let clear = s[CLARITY] >= TONE && s[PITCH] > 0.0;
            let pitch = if clear {
                s[PITCH].round().clamp(0.0, 254.0) as u32
            } else {
                0xff
            };
            (k, (inst[&k] as u32) << 8 | pitch)
        })
        .collect()
}

/// Runs of times an eighth apart or closer, at least `min` long, among the
/// notes `pick` takes (`gap` the widest step).
fn runs(ns: &[N], pick: impl Fn(&N) -> bool, gap: f64, min: usize) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut times = 0usize;
    let mut last_t = f64::NEG_INFINITY;
    let flush = |cur: &mut Vec<usize>, times: usize, out: &mut Vec<Vec<usize>>| {
        if times >= min {
            out.push(std::mem::take(cur));
        } else {
            cur.clear();
        }
    };
    for (k, n) in ns.iter().enumerate() {
        if !pick(n) {
            continue;
        }
        if n.t - last_t > gap + EPS {
            flush(&mut cur, times, &mut out);
            times = 0;
        }
        if n.t - last_t > EPS {
            times += 1;
        }
        cur.push(k);
        last_t = n.t;
    }
    flush(&mut cur, times, &mut out);
    out
}

/// Rule 2: unpitched hits that roll (an eighth apart or closer, a third of
/// the steps closer), or one instrument on one pitch hit in sixteenths.
fn rolls(ns: &mut [N]) {
    let mut marks = Vec::new();
    let free = |n: &N| n.role == Role::Call;
    for r in runs(
        ns,
        |n| free(n) && (n.pitch.is_none() || n.scratch),
        EIGHTH,
        ROLL_MIN,
    ) {
        // A groove of eighths is not a roll: it must go quicker in places.
        let mut ts: Vec<f64> = r.iter().map(|&k| ns[k].t).collect();
        ts.dedup_by(|a, b| (*a - *b).abs() < EPS);
        let steps = ts.len() - 1;
        let quick = ts.windows(2).filter(|w| w[1] - w[0] < EIGHTH - EPS).count();
        if quick >= 2 && quick * 3 >= steps {
            marks.extend(r);
        }
    }
    let mut insts: Vec<u16> = ns
        .iter()
        .filter(|n| n.pitch.is_some())
        .map(|n| n.inst)
        .collect();
    insts.sort_unstable();
    insts.dedup();
    let mono = one_pitch(ns);
    for inst in insts {
        let one = |n: &N| {
            free(n) && n.pitch.is_some() && n.inst == inst && mono.contains(&(n.inst, n.bar))
        };
        for r in runs(ns, one, EIGHTH / 2.0, ROLL_MIN) {
            marks.extend(r);
        }
    }
    for k in marks {
        ns[k].role = Role::Roll;
    }
}

/// Whether two bars' rhythms (sorted slots) are mostly the same: more
/// than `PULSE_SAME` of the hits of either are in both.
fn alike(a: &[u16], b: &[u16]) -> bool {
    let both = a.iter().filter(|x| b.contains(x)).count();
    let any = a.len() + b.len() - both;
    both as f64 > PULSE_SAME * any as f64
}

/// The instruments that keep to one pitch through a bar: (instrument, bar).
fn one_pitch(ns: &[N]) -> std::collections::HashSet<(u16, u32)> {
    let mut first = std::collections::HashMap::new();
    let mut mixed = std::collections::HashSet::new();
    for n in ns {
        let p = n.pitch.map_or(-1, |p| p.round() as i64);
        if *first.entry((n.inst, n.bar)).or_insert(p) != p {
            mixed.insert((n.inst, n.bar));
        }
    }
    first.into_keys().filter(|k| !mixed.contains(k)).collect()
}

/// Rule 0: an instrument that keeps the beat (`PULSE_MIN` hits a bar on the
/// eighths, at most two pitches) plays by itself.
fn pulses(ns: &mut [N]) {
    use std::collections::HashMap;
    let mut by: HashMap<(u16, u32), (Vec<u16>, Vec<i64>)> = HashMap::new();
    for n in ns.iter().filter(|n| n.role == Role::Call) {
        let e = by.entry((n.inst, n.bar)).or_default();
        e.0.push(n.slot);
        e.1.push(n.pitch.map_or(-1, |p| p.round() as i64));
    }
    let rhythm = |(slots, pitches): &(Vec<u16>, Vec<i64>)| -> Option<Vec<u16>> {
        let mut s = slots.clone();
        s.sort_unstable();
        s.dedup();
        let mut p = pitches.clone();
        p.sort_unstable();
        p.dedup();
        let steady = p.len() <= 2
            && s.len() >= PULSE_MIN
            && s.iter().all(|&x| x % SLOT8 == 0)
            && s.windows(2).all(|w| w[1] - w[0] <= 2 * SLOT8)
            && s[0] <= 2 * SLOT8
            && s[s.len() - 1] >= 6 * SLOT8;
        steady.then_some(s)
    };
    let pulse: std::collections::HashSet<(u16, u32)> = by
        .iter()
        .filter(|&(&(inst, bar), hits)| {
            let Some(r) = rhythm(hits) else {
                return false;
            };
            [bar.wrapping_sub(1), bar + 1].iter().any(|&b| {
                by.get(&(inst, b))
                    .and_then(rhythm)
                    .is_some_and(|o| alike(&r, &o))
            })
        })
        .map(|(&k, _)| k)
        .collect();
    for n in ns.iter_mut() {
        if n.role == Role::Call && pulse.contains(&(n.inst, n.bar)) {
            n.role = Role::Pulse;
        }
    }
}

/// Rule 0: a bar's low voice, when it is a few notes between a melody's
/// (never with them), answers.
fn stabs(ns: &mut [N]) {
    let mut start = 0;
    while start < ns.len() {
        let bar = ns[start].bar;
        let end = start + ns[start..].iter().take_while(|n| n.bar == bar).count();
        let calls: Vec<usize> = (start..end)
            .filter(|&k| ns[k].role == Role::Call && ns[k].pitch.is_some() && !ns[k].scratch)
            .collect();
        let mut ps: Vec<f64> = calls.iter().filter_map(|&k| ns[k].pitch).collect();
        ps.sort_by(f64::total_cmp);
        ps.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        let cut = ps
            .windows(2)
            .map(|w| (w[1] - w[0], (w[0] + w[1]) / 2.0))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((gap, cut)) = cut.filter(|c| c.0 >= SPLIT) {
            let _ = gap;
            let (lo, hi): (Vec<usize>, Vec<usize>) = calls
                .iter()
                .partition(|&&k| ns[k].pitch.is_some_and(|p| p < cut));
            let together = lo
                .iter()
                .any(|&a| hi.iter().any(|&b| (ns[a].t - ns[b].t).abs() < EPS));
            if !together && (lo.len() as f64) <= STAB_SHARE * hi.len() as f64 {
                for k in lo {
                    ns[k].role = Role::Answer;
                }
            }
        }
        start = end;
    }
}

/// Rule 4: a melody running one way, single notes an eighth apart or
/// closer, five or more.
fn stairs(ns: &mut [N]) {
    let single = |ns: &[N], k: usize| {
        let t = ns[k].t;
        ns.iter()
            .filter(|m| (m.t - t).abs() < EPS && m.role == Role::Call && m.pitch.is_some())
            .count()
            == 1
    };
    let idx: Vec<usize> = (0..ns.len())
        .filter(|&k| ns[k].role == Role::Call && ns[k].pitch.is_some() && single(ns, k))
        .collect();
    let mut a = 0;
    while a < idx.len() {
        let mut b = a + 1;
        let mut dir = 0.0f64;
        while b < idx.len() {
            let (p, q) = (&ns[idx[b - 1]], &ns[idx[b]]);
            let d = q.pitch.unwrap_or(0.0) - p.pitch.unwrap_or(0.0);
            if q.t - p.t > EIGHTH + EPS || d.abs() < 0.5 || (dir != 0.0 && d.signum() != dir) {
                break;
            }
            dir = d.signum();
            b += 1;
        }
        if b - a >= STAIR_MIN {
            for &k in &idx[a..b] {
                ns[k].role = Role::Stair;
            }
            // The keys from the end the stair starts at, one a note.
            let order: Vec<u8> = if dir > 0.0 {
                KEYS.to_vec()
            } else {
                KEYS.iter().rev().copied().collect()
            };
            for (j, &k) in idx[a..b].iter().enumerate() {
                ns[k].want = order[j % order.len()];
            }
            a = b;
        } else {
            a += 1;
        }
    }
}

/// Rule 0: in a bar with few calls (fewer than `FEW` times), the beat calls
/// with them.
fn beat_calls(ns: &mut [N]) {
    let mut start = 0;
    while start < ns.len() {
        let bar = ns[start].bar;
        let end = start + ns[start..].iter().take_while(|n| n.bar == bar).count();
        let mut times: Vec<u16> = ns[start..end]
            .iter()
            .filter(|n| matches!(n.role, Role::Call | Role::Stair))
            .map(|n| n.slot)
            .collect();
        times.dedup();
        if times.len() < FEW {
            // The beat: the instrument that keeps it most on the quarters.
            let mut on: Vec<(u16, usize, f64)> = Vec::new();
            for n in ns[start..end].iter().filter(|n| n.role == Role::Pulse) {
                let q = (n.slot % (2 * SLOT8) == 0) as usize;
                let h = n.pitch.unwrap_or(n.bright * 6.0);
                match on.iter_mut().find(|o| o.0 == n.inst) {
                    Some(o) => o.1 += q,
                    None => on.push((n.inst, q, h)),
                }
            }
            on.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.total_cmp(&b.2)));
            if let Some(&(beat, _, _)) = on.first() {
                for n in &mut ns[start..end] {
                    if n.role == Role::Pulse && n.inst == beat {
                        n.role = Role::Call;
                    }
                }
            }
        }
        start = end;
    }
}

/// Rule 0: an answer comes between the calls; one at the same time as a
/// call plays by itself.
fn between(ns: &mut [N]) {
    let mut k = 0;
    while k < ns.len() {
        let t = ns[k].t;
        let end = k + ns[k..].iter().take_while(|n| (n.t - t).abs() < EPS).count();
        let called = ns[k..end]
            .iter()
            .any(|n| matches!(n.role, Role::Call | Role::Stair));
        if called {
            for n in &mut ns[k..end] {
                if n.role == Role::Answer {
                    n.role = Role::With;
                }
            }
        }
        k = end;
    }
}

/// The half bars whose keys move in sixteenths (rule 7).
fn busy_halves(ns: &[N]) -> std::collections::HashSet<(u32, bool)> {
    let mut out = std::collections::HashSet::new();
    let mut last: Option<&N> = None;
    for n in ns
        .iter()
        .filter(|n| matches!(n.role, Role::Call | Role::Stair))
    {
        if let Some(p) = last {
            let d = n.t - p.t;
            if d > EPS && d < EIGHTH - EPS {
                out.insert((n.bar, n.slot >= BAR_SLOTS / 2));
            }
        }
        last = Some(n);
    }
    out
}

/// Rule 7: a half bar keeps its strongest answers (`ANSWERS`).
fn budget(ns: &mut [N], early: impl Fn(&N) -> bool) {
    use std::collections::HashMap;
    let mut halves: HashMap<(u32, bool), Vec<usize>> = HashMap::new();
    for (k, n) in ns.iter().enumerate() {
        if n.role == Role::Answer {
            halves
                .entry((n.bar, n.slot >= BAR_SLOTS / 2))
                .or_default()
                .push(k);
        }
    }
    for ks in halves.values_mut() {
        let cap = ANSWERS[!early(&ns[ks[0]]) as usize];
        // Distinct times, the strongest first: on the beat, then loud.
        let mut times: Vec<(f64, f64)> = Vec::new();
        for &k in ks.iter() {
            let n = &ns[k];
            let strength = strength(n.slot) as f64 * 100.0 + n.loud;
            match times.iter_mut().find(|t| (t.0 - n.t).abs() < EPS) {
                Some(t) => t.1 = t.1.max(strength),
                None => times.push((n.t, strength)),
            }
        }
        times.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.total_cmp(&b.0)));
        let keep: Vec<f64> = times.iter().take(cap).map(|t| t.0).collect();
        for &k in ks.iter() {
            if !keep.iter().any(|&t| (t - ns[k].t).abs() < EPS) {
                ns[k].role = Role::With;
            }
        }
    }
}

/// How strong a place in the bar is: as `Group::strength`.
fn strength(slot: u16) -> u8 {
    match () {
        _ if slot == 0 => 4,
        _ if slot.is_multiple_of(4 * SLOT8) => 3,
        _ if slot.is_multiple_of(2 * SLOT8) => 2,
        _ if slot.is_multiple_of(SLOT8) => 1,
        _ => 0,
    }
}

/// The triggers (rules 0, 2, 3): rolls trill side to side; a bar's first
/// half answers on the left, its second on the right; inside a half bar hits
/// closer than an eighth change sides.
fn want_triggers(ns: &mut [N]) {
    let mut side = LT;
    let flip = |s: u8| if s == LT { RT } else { LT };
    // Rolls, each run going on from the last's side.
    for r in runs(ns, |n| n.role == Role::Roll, EIGHTH, 1) {
        let mut last_t = f64::NEG_INFINITY;
        for k in r {
            if ns[k].t - last_t > EPS {
                side = flip(side);
                last_t = ns[k].t;
            }
            ns[k].want = side;
        }
    }
    // Each instrument answers from one side for a phrase of `PHRASE` bars:
    // the one answering most from the phrase's side (left, then right the
    // next phrase), the next from the other, and so on. A sound that goes
    // to and fro by the half bar is heard as random (AXION's snare on two
    // and four, play-test 2026-12-11). Answers an eighth apart turn.
    let first_bar = ns[0].bar;
    let phrase = |n: &N| (n.bar - first_bar) / PHRASE;
    let mut start = 0;
    while start < ns.len() {
        let p = phrase(&ns[start]);
        let end = start + ns[start..].iter().take_while(|n| phrase(n) == p).count();
        let mut count: Vec<(u16, usize, usize)> = Vec::new();
        for (k, n) in ns[start..end].iter().enumerate() {
            if n.role != Role::Answer {
                continue;
            }
            match count.iter_mut().find(|c| c.0 == n.inst) {
                Some(c) => c.1 += 1,
                None => count.push((n.inst, 1, k)),
            }
        }
        count.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
        let base = if p % 2 == 0 { LT } else { RT };
        let side_of = |inst: u16| {
            let i = count.iter().position(|c| c.0 == inst).unwrap_or(0);
            if i % 2 == 0 {
                base
            } else {
                flip(base)
            }
        };
        let mut last: Option<(f64, u8)> = None;
        for n in ns[start..end].iter_mut().filter(|n| n.role == Role::Answer) {
            let mut g = side_of(n.inst);
            if let Some((t, s)) = last {
                if (n.t - t).abs() < EPS {
                    g = flip(s);
                } else if n.t - t < EIGHTH - EPS && s == g {
                    g = flip(g);
                }
            }
            last = Some((n.t, g));
            n.want = g;
        }
        start = end;
    }
}

/// The keys (rule 1): each bar's calls by pitch against its middle pitch;
/// a bar of beats called (no pitch) by brightness. A bar of two voices (a
/// gap of `SPLIT` between them) plays the low one with the left hand and
/// the high one with the right, each by pitch against its own middle.
fn want_keys(ns: &mut [N]) {
    let height = |n: &N| n.pitch.unwrap_or(n.bright * 6.0);
    let mut start = 0;
    while start < ns.len() {
        let bar = ns[start].bar;
        let end = start + ns[start..].iter().take_while(|n| n.bar == bar).count();
        let calls: Vec<usize> = (start..end).filter(|&k| ns[k].role == Role::Call).collect();
        let mut hs: Vec<f64> = calls.iter().map(|&k| height(&ns[k])).collect();
        hs.sort_by(f64::total_cmp);
        hs.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        let cut = hs
            .windows(2)
            .map(|w| (w[1] - w[0], (w[0] + w[1]) / 2.0))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|c| c.0 >= SPLIT);
        match cut {
            Some((_, cut)) => {
                let (lo, hi): (Vec<usize>, Vec<usize>) =
                    calls.iter().partition(|&&k| height(&ns[k]) < cut);
                spread(ns, &lo, &KEYS[..3]);
                spread(ns, &hi, &KEYS[3..]);
            }
            None => spread(ns, &calls, &KEYS),
        }
        hands(ns, start, end);
        start = end;
    }
}

/// Rule 8: a stream of single calls a sixteenth apart (`STREAM_MIN` or
/// more) goes hand to hand, each hand taking its notes by pitch over its
/// three keys. One hand never plays the whole stream: a low pedal would
/// otherwise want one key and trill with its neighbour (AXION, 2026-12-10).
/// The stream starts on the hand more of its notes want already.
fn hands(ns: &mut [N], start: usize, end: usize) {
    // The calls' times: the call when it is alone, else none (a chord keeps
    // its keys, and the hands go on alternating past it).
    let mut times: Vec<(f64, Option<usize>)> = Vec::new();
    for k in (start..end).filter(|&k| ns[k].role == Role::Call) {
        match times.last_mut() {
            Some(last) if (ns[k].t - last.0).abs() < EPS => last.1 = None,
            _ => times.push((ns[k].t, Some(k))),
        }
    }
    let mut a = 0;
    while a < times.len() {
        let mut b = a + 1;
        while b < times.len() && times[b].0 - times[b - 1].0 < EIGHTH - EPS {
            b += 1;
        }
        let run = &times[a..b];
        let singles: Vec<(usize, usize)> = run
            .iter()
            .enumerate()
            .filter_map(|(j, t)| t.1.map(|k| (j, k)))
            .collect();
        if run.len() >= STREAM_MIN {
            let right = |k: usize| ns[k].want >= 4;
            let agree = singles
                .iter()
                .filter(|&&(j, k)| right(k) == (j % 2 == 1))
                .count();
            let first_right = agree * 2 < singles.len();
            let (mut lo, mut hi) = (Vec::new(), Vec::new());
            for &(j, k) in &singles {
                if (j % 2 == 1) != first_right {
                    hi.push(k);
                } else {
                    lo.push(k);
                }
            }
            spread(ns, &lo, &KEYS[..3]);
            spread(ns, &hi, &KEYS[3..]);
        }
        a = b;
    }
}

/// The beat under the calls (rule 9): what keeps the beat and what sounds
/// with a call is not dropped (the chart would lose a third of its notes,
/// 2026-12-10) but goes on the keys the bar's calls use least, one key an
/// instrument, the lower ones to the left, so it reads as a layer of its
/// own. `fill` lays it where it is free.
fn want_fills(ns: &mut [N]) {
    let height = |n: &N| n.pitch.unwrap_or(n.bright * 6.0);
    let mut start = 0;
    while start < ns.len() {
        let bar = ns[start].bar;
        let end = start + ns[start..].iter().take_while(|n| n.bar == bar).count();
        let mut used = [0usize; 8];
        // Each fill instrument: its lowest height and its hits' slots.
        let mut insts: Vec<(u16, f64, Vec<u16>)> = Vec::new();
        for n in &ns[start..end] {
            match n.role {
                Role::Call | Role::Stair => used[n.want as usize] += 1,
                Role::Pulse | Role::With => match insts.iter_mut().find(|x| x.0 == n.inst) {
                    Some(x) => {
                        x.1 = x.1.min(height(n));
                        x.2.push(n.slot);
                    }
                    None => insts.push((n.inst, height(n), vec![n.slot])),
                },
                _ => {}
            }
        }
        if !insts.is_empty() {
            insts.sort_by(|a, b| a.1.total_cmp(&b.1));
            insts.truncate(KEYS.len());
            // The hands: instruments that hit together share a hand, ones
            // that take turns (a kick on the beat, a hat off it) go hand to
            // hand and never trill in one. The lowest starts on the left.
            let mut hand = vec![false; insts.len()];
            let (mut on_l, mut on_r): (Vec<u16>, Vec<u16>) = (insts[0].2.clone(), Vec::new());
            for (i, x) in insts.iter().enumerate().skip(1) {
                let share = |on: &[u16]| x.2.iter().filter(|s| on.contains(s)).count();
                let right =
                    share(&on_r) > share(&on_l) || on_r.is_empty() && share(&on_l) * 2 < x.2.len();
                hand[i] = right;
                if right { &mut on_r } else { &mut on_l }.extend(&x.2);
            }
            // One hand only: the one the calls use less.
            if !hand.contains(&true) {
                let l: usize = used[1..4].iter().sum();
                let r: usize = used[4..7].iter().sum();
                hand.fill(r < l);
            }
            // Each instrument its own key, the one the calls use least on
            // its hand, the lower instruments further left.
            let mut keys = vec![0u8; insts.len()];
            for side in [false, true] {
                let from = if side { &KEYS[3..] } else { &KEYS[..3] };
                let who: Vec<usize> = (0..insts.len()).filter(|&i| hand[i] == side).collect();
                let mut ks: Vec<u8> = from.to_vec();
                ks.sort_by_key(|&k| (used[k as usize], k));
                ks.truncate(who.len().min(3));
                ks.sort_unstable();
                for (r, &i) in who.iter().enumerate() {
                    keys[i] = ks[r.min(ks.len() - 1)];
                }
            }
            for n in &mut ns[start..end] {
                if matches!(n.role, Role::Pulse | Role::With) {
                    if let Some(i) = insts.iter().position(|x| x.0 == n.inst) {
                        n.want = keys[i];
                    }
                }
            }
        }
        start = end;
    }
}

/// Lays `idx` over `keys` by pitch: the lowest to the first key, the
/// highest to the last. Pitches no more than the keys go at least a
/// semitone a key around the middle of their range, by how far apart they
/// are; more pitches than keys go by their order, so that a wide line is
/// not pressed onto its end keys (which then trill, AXION 2026-12-10).
fn spread(ns: &mut [N], idx: &[usize], keys: &[u8]) {
    let height = |n: &N| n.pitch.unwrap_or(n.bright * 6.0);
    let hs: Vec<f64> = idx.iter().map(|&k| height(&ns[k])).collect();
    let mut ps = hs.clone();
    ps.sort_by(f64::total_cmp);
    ps.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    let (Some(&lo), Some(&hi)) = (ps.first(), ps.last()) else {
        return;
    };
    let last = (keys.len() - 1) as f64;
    let by_order = ps.len() > keys.len();
    let step = ((hi - lo) / last).max(1.0);
    let mid = (lo + hi) / 2.0;
    for (&k, h) in idx.iter().zip(hs) {
        let x = if by_order {
            let rank = ps.iter().take_while(|&&p| p < h - 0.5).count();
            rank as f64 * last / (ps.len() - 1) as f64
        } else {
            last / 2.0 + (h - mid) / step
        };
        let i = (x + 0.5).floor().clamp(0.0, last) as usize;
        ns[k].want = keys[i];
    }
}

/// Hits on a key this close one after another (about an eighth) make an
/// anchor; past this many in a row, a call of another sound moves to a
/// key beside it (DJMAX 8B: anchors 4.4 a thousand notes).
const ANCHOR_MS: i64 = 230;
const ANCHOR_FREE: u8 = 4;

/// A note's sound for anchors: its instrument and pitch.
type Voice = (u16, Option<i64>);

fn voice(n: &N) -> Voice {
    (n.inst, n.pitch.map(|p| p.round() as i64))
}

/// What each lane holds while the groups are laid.
struct Lanes {
    jack: f64,
    last: [i64; 8],
    held: [i64; 8],
    /// Each lane's hits in a row, each `ANCHOR_MS` or less after the last,
    /// and the sound of its last.
    run: [u8; 8],
    voice: [Voice; 8],
}

impl Lanes {
    fn free(&self, l: u8, ms: i64, taken: u16) -> bool {
        let i = l as usize;
        i < 8
            && taken & (1 << l) == 0
            && self.held[i] < ms
            && (ms - self.last[i]) as f64 >= self.jack
    }

    /// Whether a hit of `v` on `l` at `ms` goes on to an anchor of more
    /// than one sound.
    fn anchors(&self, l: u8, ms: i64, v: Voice) -> bool {
        let i = l as usize;
        self.run[i] >= ANCHOR_FREE && ms - self.last[i] <= ANCHOR_MS && self.voice[i] != v
    }

    /// Whether another sound than `v` hit key `l` about an eighth before
    /// `ms`: a hit of `v` there would be a jack of two sounds.
    fn jacks(&self, l: u8, ms: i64, v: Voice) -> bool {
        let i = l as usize;
        KEYS.contains(&l) && ms - self.last[i] <= ANCHOR_MS && self.voice[i] != v
    }

    fn hides(&self, mask: u16, ms: i64) -> bool {
        let busy = (0..8)
            .filter(|&l| self.held[l] >= ms)
            .fold(0u16, |b, l| b | 1 << l);
        crate::hides(8, mask, busy)
    }
}

/// The lanes, clashes moved: a trigger to the other trigger (never both
/// at once), a key to the nearest free key on its hand, then the other;
/// else it plays by itself. A call on a key another sound hit an eighth
/// before steps to the key beside it on the hand, the way the pitch goes
/// (hand to hand streams pressed several pitches onto one key of three,
/// AXION 2026-12-11).
fn lay(ns: &[N], jack: f64, groups: &[Group]) -> Vec<Vec<Option<u8>>> {
    let mut out: Vec<Vec<Option<u8>>> = groups.iter().map(|g| vec![None; g.notes.len()]).collect();
    let mut st = Lanes {
        jack,
        last: [i64::MIN / 2; 8],
        held: [i64::MIN / 2; 8],
        run: [0; 8],
        voice: [(u16::MAX, None); 8],
    };
    let mut k = 0;
    while k < ns.len() {
        let g = ns[k].g;
        let end = k + ns[k..].iter().take_while(|n| n.g == g).count();
        let ms = ns[k].ms;
        let mut order: Vec<usize> = (k..end)
            .filter(|&j| !matches!(ns[j].role, Role::Sound | Role::Pulse | Role::With))
            .collect();
        // Triggers first, then stairs, then the calls low to high.
        order.sort_by_key(|&j| {
            let n = &ns[j];
            let rank = match n.role {
                Role::Roll | Role::Answer => 0,
                Role::Stair => 1,
                _ => 2,
            };
            (rank, n.want)
        });
        let mut taken = 0u16;
        for j in order {
            let n = &ns[j];
            let lane =
                pick(&st, n.want, ms, taken, voice(n)).filter(|&l| !st.hides(taken | 1 << l, ms));
            if let Some(l) = lane {
                taken |= 1 << l;
                out[n.g][n.i] = Some(l);
            }
        }
        for j in k..end {
            if let Some(l) = out[ns[j].g][ns[j].i] {
                let i = l as usize;
                st.run[i] = if ms - st.last[i] <= ANCHOR_MS {
                    st.run[i].saturating_add(1)
                } else {
                    1
                };
                st.voice[i] = voice(&ns[j]);
                st.last[l as usize] = ms;
                if ns[j].hold > 0 {
                    st.held[l as usize] = ms + ns[j].hold as i64;
                }
            }
        }
        k = end;
    }
    fill(ns, jack, &mut out);
    out
}

/// The fills (`want_fills`) where they find their key free with the calls
/// laid: no jack on either side, the time's keys not hidden, else they
/// play by themselves. They never move a call.
fn fill(ns: &[N], jack: f64, out: &mut [Vec<Option<u8>>]) {
    let mut times: [Vec<i64>; 8] = Default::default();
    let mut held: Vec<(i64, i64)> = Vec::new();
    for n in ns {
        if let Some(l) = out[n.g][n.i] {
            times[l as usize].push(n.ms);
            if n.hold > 0 {
                held.push((n.ms, n.ms + n.hold as i64));
            }
        }
    }
    let mask =
        |out: &[Vec<Option<u8>>], g: usize| out[g].iter().flatten().fold(0u16, |m, &l| m | 1 << l);
    for n in ns
        .iter()
        .filter(|n| matches!(n.role, Role::Pulse | Role::With))
    {
        let l = n.want;
        if !KEYS.contains(&l) || held.iter().any(|&(a, b)| a <= n.ms && n.ms <= b) {
            continue;
        }
        let ts = &mut times[l as usize];
        let at = ts.partition_point(|&t| t < n.ms);
        let near = |t: Option<&i64>| t.is_some_and(|&t| ((t - n.ms).abs() as f64) < jack);
        if near(at.checked_sub(1).and_then(|p| ts.get(p))) || near(ts.get(at)) {
            continue;
        }
        let taken = mask(out, n.g) | 1 << l;
        if crate::hides(8, taken, 0) || taken.count_ones() > FILL_KEYS {
            continue;
        }
        ts.insert(at, n.ms);
        out[n.g][n.i] = Some(l);
    }
}

fn pick(st: &Lanes, w: u8, ms: i64, taken: u16, v: Voice) -> Option<u8> {
    let key = KEYS.contains(&w);
    let hand = |l: u8| l >= 4;
    if st.free(w, ms, taken) && !(key && st.anchors(w, ms, v)) {
        if key && st.jacks(w, ms, v) {
            // Another sound just hit this key: the key beside it on the
            // hand, the way the pitch goes from that sound.
            let up = match (v.1, st.voice[w as usize].1) {
                (Some(a), Some(b)) => a >= b,
                _ => true,
            };
            let side = [w + 1, w - 1];
            let order = if up { side } else { [side[1], side[0]] };
            let ok = |l: u8| {
                KEYS.contains(&l)
                    && hand(l) == hand(w)
                    && st.free(l, ms, taken)
                    && !st.jacks(l, ms, v)
                    && !st.anchors(l, ms, v)
            };
            if let Some(l) = order.into_iter().find(|&l| ok(l)) {
                return Some(l);
            }
        }
        return Some(w);
    }
    if w == LT || w == RT {
        // One trigger at a time: a second answer at once plays by itself.
        let other = if w == LT { RT } else { LT };
        let none_yet = taken & (1 << LT | 1 << RT) == 0;
        return (none_yet && st.free(other, ms, taken)).then_some(other);
    }
    let mut tries: Vec<u8> = KEYS.iter().copied().filter(|&l| l != w).collect();
    tries.sort_by_key(|&l| {
        (
            st.anchors(l, ms, v),
            st.jacks(l, ms, v),
            hand(l) != hand(w),
            l.abs_diff(w),
        )
    });
    // A key that would go on to an anchor only if nothing else is free; the
    // wanted key before the others then.
    let moved = tries.iter().copied().find(|&l| st.free(l, ms, taken));
    match moved {
        Some(l) if !st.anchors(l, ms, v) => Some(l),
        _ if st.free(w, ms, taken) => Some(w),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Note;

    const SLOT16: u16 = BAR_SLOTS / 16;

    fn group(bar: u32, slot: u16, keys: &[(u16, u8)]) -> Group {
        Group {
            ms: (bar as i64 * 2000) + slot as i64 * 2000 / BAR_SLOTS as i64,
            bar,
            slot,
            accent: 0,
            notes: keys
                .iter()
                .map(|&(key, origin)| Note {
                    origin,
                    key,
                    ticks: 0,
                    hold_ms: 0,
                    from: None,
                })
                .collect(),
        }
    }

    /// Key 1..=12 a scale from C4, 50 a drum with no pitch, 60 a low C2.
    fn sounds() -> Sounds {
        let mut m: Sounds = (1..=12u16)
            .map(|k| (k, [-10.0, 10.0, 0.1, -1.0, 59.0 + k as f32, 0.9]))
            .collect();
        m.insert(50, [-6.0, 13.0, 0.0, -2.0, 0.0, 0.1]);
        m.insert(60, [-8.0, 8.0, 0.6, -2.5, 36.0, 0.9]);
        m
    }

    fn lay_out(groups: &[Group]) -> Vec<Vec<Option<u8>>> {
        arrange(8, Source::Keys { lanes: 8 }, 100.0, groups, Some(&sounds())).unwrap()
    }

    #[test]
    fn a_melody_calls_on_the_keys_by_pitch_and_a_drum_answers() {
        // Eighths: C D E F, then a drum hit between, high notes right.
        let s = SLOT8;
        let groups = vec![
            group(0, 0, &[(1, 1)]),
            group(0, s, &[(3, 2)]),
            group(0, 2 * s, &[(50, 3)]),
            group(0, 3 * s, &[(8, 4)]),
            group(0, 4 * s, &[(12, 5)]),
        ];
        let out = lay_out(&groups);
        let lane = |g: usize| out[g][0].unwrap();
        assert!(
            lane(0) < lane(1) && lane(1) < lane(3) && lane(3) < lane(4),
            "{out:?}"
        );
        assert!((1..=6).contains(&lane(0)) && (1..=6).contains(&lane(4)));
        assert!(lane(2) == LT || lane(2) == RT, "the drum answers: {out:?}");
    }

    #[test]
    fn low_stabs_between_a_melody_answer_from_one_side() {
        // A melody on the eighths with a low C2 stab at 2/8 and 6/8.
        let s = SLOT8;
        let groups: Vec<Group> = (0..8u16)
            .map(|e| {
                let key = if e == 2 || e == 6 { 60 } else { 5 + e % 3 };
                group(0, e * s, &[(key, 1)])
            })
            .collect();
        let out = lay_out(&groups);
        assert!(out[2][0] == Some(LT) || out[2][0] == Some(RT), "{out:?}");
        assert_eq!(out[2][0], out[6][0], "{out:?}");
        assert!(out[0][0].is_some_and(|l| (1..=6).contains(&l)));
    }

    #[test]
    fn a_drum_roll_trills_and_a_beat_keeps_one_key_under_the_melody() {
        // Bars 0..4 a drum on every quarter (a beat) under a melody in
        // eighths; bar 12 a sixteenth roll of the drum.
        let mut groups = Vec::new();
        for bar in 0..4u32 {
            for e in 0..8u16 {
                let drum: &[(u16, u8)] = if e % 2 == 0 { &[(50, 1)] } else { &[] };
                let mut keys = drum.to_vec();
                keys.push((1 + e % 4, 3));
                groups.push(group(bar, e * SLOT8, &keys));
            }
        }
        // Late in the song (rule 7 lets sixteenths through): bars 8..
        for bar in 8..12u32 {
            for q in 0..4u16 {
                groups.push(group(bar, q * 2 * SLOT8, &[(1 + q, 3)]));
            }
        }
        for x in 0..8u16 {
            groups.push(group(12, x * SLOT16, &[(50, 1)]));
        }
        let out = lay_out(&groups);
        // The beat (bars 0..4) is not dropped: it keeps one key of its own
        // (not a trigger), and the melody keeps its keys.
        let beat: Vec<Option<u8>> = (0..16).map(|q| out[2 * q][0]).collect();
        assert!(
            beat.iter()
                .all(|&l| l == beat[0] && l.is_some_and(|l| KEYS.contains(&l))),
            "{beat:?}"
        );
        let melody: Vec<u8> = (0..32)
            .map(|e| out[e][if e % 2 == 0 { 1 } else { 0 }].unwrap())
            .collect();
        assert!(melody.iter().all(|&l| Some(l) != beat[0]), "{melody:?}");
        // The roll trills between the triggers.
        let roll: Vec<Option<u8>> = out[out.len() - 8..].iter().map(|l| l[0]).collect();
        for w in roll.windows(2) {
            assert!(
                w[0] != w[1] && w.iter().all(|l| matches!(l, Some(LT) | Some(RT))),
                "{roll:?}"
            );
        }
    }

    #[test]
    fn a_running_melody_walks_up_the_keys() {
        let groups: Vec<Group> = (0..6u16)
            .map(|e| group(0, e * SLOT8, &[(1 + 2 * e, 1)]))
            .collect();
        let out = lay_out(&groups);
        let lanes: Vec<u8> = out.iter().map(|l| l[0].unwrap()).collect();
        assert_eq!(lanes, vec![1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn a_sixteenth_stream_over_a_pedal_goes_hand_to_hand() {
        // A low pedal (key 1) between higher notes, in sixteenths: every
        // pedal note wants the lowest key, and one hand would trill it.
        let groups: Vec<Group> = (0..16u16)
            .map(|x| {
                let key = if x % 2 == 0 {
                    1
                } else {
                    [5, 8, 12, 10][(x / 2 % 4) as usize]
                };
                group(0, x * SLOT16, &[(key, 1)])
            })
            .collect();
        let out = lay_out(&groups);
        let lanes: Vec<u8> = out.iter().map(|l| l[0].unwrap()).collect();
        let right = |l: u8| l >= 4;
        for w in lanes.windows(2) {
            assert!(
                (1..=6).contains(&w[0]) && right(w[0]) != right(w[1]),
                "{lanes:?}"
            );
        }
    }

    #[test]
    fn a_bar_that_comes_back_looks_the_same() {
        let bar = |b: u32| -> Vec<Group> {
            [(0, 3), (2, 7), (4, 5), (5, 60), (6, 9)]
                .iter()
                .map(|&(e, k)| group(b, e * SLOT8, &[(k, 1)]))
                .collect()
        };
        // Bars of the same place in their phrase: all the same. Bars of the
        // next phrase: the keys the same, the answer from the other side.
        let mut groups = bar(4);
        groups.extend(bar(9));
        groups.extend(bar(12));
        let out = lay_out(&groups);
        assert_eq!(out[..5], out[10..]);
        for k in [0, 1, 2, 4] {
            assert_eq!(out[k], out[5 + k]);
        }
        assert!(out[3][0] == Some(LT) || out[3][0] == Some(RT), "{out:?}");
        assert!(out[8][0] == Some(LT) || out[8][0] == Some(RT), "{out:?}");
        assert_ne!(out[3], out[8]);
    }

    #[test]
    fn other_lane_counts_and_parts_are_not_laid_here() {
        let groups = vec![group(0, 0, &[(1, 1)])];
        assert!(arrange(6, Source::Keys { lanes: 8 }, 100.0, &groups, None).is_none());
        assert!(arrange(8, Source::Drums, 100.0, &groups, None).is_none());
    }
}
