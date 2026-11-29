//! Pattern arrangement (`pat`, B47): the song in half-bar chunks, each laid
//! out as a whole, not note by note. A chunk whose sounds came before
//! repeats that chunk's lanes; one with a rhythm seen just before moves that
//! chunk's shape; a new one takes a pattern (chords between the hands,
//! stairs, a zigzag, a trill). Rules then mend what cannot be played: a lane
//! hit again too soon, a lane a long note holds, two very quick notes on one
//! hand. On 8K the outer lanes take only triggers.
//!
//! The rates come from hand-made charts measured chunk by chunk
//! (`docs/plans/2026-11-22-chart-learning-plan.md` 4절).

use crate::{trig_ok, trig_pref, Arrange, Group, Note, Source, SplitMix64, BAR_SLOTS, MAX_LANES};

/// How far back a chunk looks for one to repeat, bars.
const REPEAT_BARS: u32 = 16;
/// How far back a chunk looks for a rhythm to take the shape of, bars.
const SHAPE_BARS: u32 = 4;
/// Two notes closer than this on one hand are a forced 따닥이.
const DDADAK_MS: i64 = 90;
/// 8K: the most triggers, as a share of the groups.
const TRIG_SHARE: f64 = 0.2;
/// 8K: the shortest time between two triggers.
const TRIG_GAP_MS: i64 = 250;
/// 8K: how often a trigger goes to the other side from the last.
const TRIG_TURN: f64 = 0.7;

/// What a note sounds like: its key sound, drum or pitch.
fn sound(kind: Source, n: &Note) -> u32 {
    match n.from.unwrap_or(kind) {
        Source::Drums => n.origin as u32,
        Source::Strings => 0x100 | (n.key & 0xff) as u32,
        Source::Keys { .. } if n.key != 0 => 0x1_0000 | n.key as u32,
        Source::Keys { .. } => 0x200 | n.origin as u32,
    }
}

/// One note of a chunk: its group, its place in the group, its place in
/// the chunk and its sound.
#[derive(Clone, Copy)]
struct Item {
    g: usize,
    i: usize,
    at: u16,
    sound: u32,
}

/// A chunk laid out: where it started, its notes (sorted by place, then
/// sound) and their lanes (`None`: off the lanes).
struct Done {
    bar: u32,
    items: Vec<(u16, u32)>,
    lanes: Vec<Option<u8>>,
    /// The places of its groups (its rhythm).
    rhythm: Vec<u16>,
    /// 8K: its triggers' places, sounds and lanes.
    trig: Vec<((u16, u32), u8)>,
}

/// How alike two chunks' sounds are: shared notes over all notes.
fn likeness(a: &[(u16, u32)], b: &[(u16, u32)]) -> f64 {
    let (mut i, mut j, mut both) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Equal => {
                both += 1;
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
        }
    }
    let all = a.len() + b.len() - both;
    if all == 0 {
        0.0
    } else {
        both as f64 / all as f64
    }
}

/// How often a chunk this alike to one before repeats its lanes as they
/// were (IIDX, 2026-11-22 4.2절).
fn repeat_rate(like: f64) -> f64 {
    match () {
        _ if like > 0.9 => 0.75,
        _ if like >= 0.75 => 0.5,
        _ if like >= 0.5 => 0.25,
        _ => 0.0,
    }
}

struct Lay {
    n: usize,
    /// The lanes patterns use: all of them, or the inner six on 8K.
    inner: Vec<u8>,
    jack: f64,
    last: [i64; MAX_LANES],
    held: [i64; MAX_LANES],
    rng: SplitMix64,
}

impl Lay {
    fn hand(&self, lane: u8) -> u8 {
        (lane as usize * 2 >= self.n) as u8
    }

    /// Whether `lane` is free at `ms`: not held, not hit too soon.
    fn free(&self, lane: u8, ms: i64) -> bool {
        let l = lane as usize;
        self.held[l] < ms && (ms - self.last[l]) as f64 >= self.jack
    }

    /// The inner lane nearest `want` that is free at `ms` and not in
    /// `taken`, the same hand first.
    fn nearest(&self, want: u8, ms: i64, taken: u16) -> Option<u8> {
        let ok = |l: u8| taken & (1 << l) == 0 && self.free(l, ms);
        let mut by: Vec<u8> = self.inner.iter().copied().filter(|&l| ok(l)).collect();
        by.sort_by_key(|&l| {
            let d = (l as i32 - want as i32).unsigned_abs();
            (
                d + if self.hand(l) == self.hand(want) {
                    0
                } else {
                    1
                },
                l,
            )
        });
        by.first().copied()
    }
}

/// A new chunk's lanes, note by note (indices into `inner`), by pattern.
/// `sizes` are the chunk's groups' note counts; `origin` the notes' own
/// lanes (keyboard charts), else `None`.
fn new_pattern(lay: &mut Lay, sizes: &[usize], origin: Option<&[u8]>) -> Vec<u8> {
    let k = lay.inner.len();
    let total: usize = sizes.iter().sum();
    let mut out = Vec::with_capacity(total);
    // A keyboard chart's own shape: its lanes ranked, spread over ours.
    if let Some(o) = origin {
        let lo = *o.iter().min().unwrap_or(&0) as i32;
        let hi = *o.iter().max().unwrap_or(&0) as i32;
        let span = (hi - lo).max(1);
        let width = (span as usize + 1).min(k) as i32;
        let start = lay.rng.next_u64() as usize % (k - width as usize + 1);
        for &l in o {
            let at = ((l as i32 - lo) * (width - 1) + span / 2) / span;
            out.push((start as i32 + at) as u8);
        }
        return out;
    }
    let chords = sizes.iter().filter(|&&s| s >= 2).count() * 2 >= sizes.len();
    if chords {
        // Chords between the hands: left-leaning, then right-leaning.
        let mut side = (lay.rng.next_u64() & 1) as usize;
        for &s in sizes {
            let half = k / 2;
            let mut lanes: Vec<u8> = Vec::new();
            for j in 0..s.min(k) {
                // Fill the leaning hand first, then the other.
                let (h, idx) = if j < half {
                    (side, j)
                } else {
                    (1 - side, j - half)
                };
                let pick = (lay.rng.next_u64() as usize + idx) % half;
                let mut l = if h == 0 { pick } else { half + pick };
                while lanes.contains(&(l as u8)) {
                    l = (l + 1) % k;
                }
                lanes.push(l as u8);
            }
            out.extend(lanes);
            side = 1 - side;
        }
        return out;
    }
    // Single notes: a figure by how many there are.
    let r = lay.rng.next_unit();
    let start = lay.rng.next_u64() as usize % k;
    let mut walk = |step: &dyn Fn(usize) -> usize| {
        let mut j = 0;
        for &s in sizes {
            for _ in 0..s {
                out.push(step(j) as u8 % k as u8);
                j += 1;
            }
        }
    };
    if sizes.len() >= 6 {
        match () {
            // Stairs, up or down, turning back at the edge.
            _ if r < 0.45 => {
                let up = lay.rng.next_u64() & 1 == 0;
                walk(&|j| {
                    let p = (start + j) % (2 * k - 2);
                    let p = if p < k { p } else { 2 * k - 2 - p };
                    if up {
                        p
                    } else {
                        k - 1 - p
                    }
                });
            }
            // A zigzag between the hands.
            _ if r < 0.75 => {
                let a = start % (k / 2);
                walk(&|j| {
                    if j % 2 == 0 {
                        a + j / 2 % 2
                    } else {
                        k - 1 - a - j / 2 % 2
                    }
                });
            }
            // A trill on two lanes, one per hand when it can.
            _ => {
                let a = start % (k / 2);
                let b = a + k / 2;
                walk(&|j| if j % 2 == 0 { a } else { b });
            }
        }
    } else {
        // Few notes: near the middle, the hands taking turns.
        let mid = k / 2;
        walk(&|j| {
            if j % 2 == 0 {
                mid - 1 - (start + j / 2) % 2
            } else {
                mid + (start + j / 2) % 2
            }
        });
    }
    out
}

pub(crate) fn arrange(
    a: &Arrange,
    kind: Source,
    jack_ms: f64,
    groups: &[Group],
) -> Vec<Vec<Option<u8>>> {
    let n = a.lanes.clamp(1, MAX_LANES as u8) as usize;
    let mut out: Vec<Vec<Option<u8>>> = groups.iter().map(|g| vec![None; g.notes.len()]).collect();
    let inner: Vec<u8> = if n == 8 {
        (1..7).collect()
    } else {
        (0..n as u8).collect()
    };
    let mut lay = Lay {
        n,
        inner,
        jack: jack_ms,
        last: [i64::MIN / 4; MAX_LANES],
        held: [i64::MIN / 4; MAX_LANES],
        rng: SplitMix64::new(a.seed ^ 0x7061_7474),
    };
    let half = BAR_SLOTS / 2;
    let own: Vec<usize> = (0..groups.len())
        .filter(|&g| groups[g].notes.first().is_some_and(|n| n.from.is_none()))
        .collect();
    let mut triggers = if n == 8 {
        pick_triggers(kind, groups, &own, &mut lay.rng)
    } else {
        vec![None; groups.len()]
    };
    let mut done: Vec<Done> = Vec::new();
    let mut c = 0;
    while c < own.len() {
        let g0 = &groups[own[c]];
        let (bar, part) = (g0.bar, g0.slot / half);
        let mut e = c;
        while e < own.len() && groups[own[e]].bar == bar && groups[own[e]].slot / half == part {
            e += 1;
        }
        let chunk = &own[c..e];
        c = e;
        // The chunk's notes, a trigger taken out.
        let mut items: Vec<Item> = Vec::new();
        for &gi in chunk {
            let g = &groups[gi];
            for (i, note) in g.notes.iter().enumerate() {
                if triggers[gi].is_some_and(|t| t.0 == i) {
                    continue;
                }
                items.push(Item {
                    g: gi,
                    i,
                    at: g.slot - part * half,
                    sound: sound(kind, note),
                });
            }
        }
        let trig_key = |gi: usize, ti: usize| {
            (
                groups[gi].slot - part * half,
                sound(kind, &groups[gi].notes[ti]),
            )
        };
        let mut key: Vec<(u16, u32)> = items.iter().map(|t| (t.at, t.sound)).collect();
        key.sort_unstable();
        let rhythm: Vec<u16> = chunk
            .iter()
            .map(|&gi| groups[gi].slot - part * half)
            .collect();
        let at_bar = bar * 2 + part as u32;

        // 1. A chunk before with these sounds: its lanes, note for note.
        let mut want: Vec<Option<u8>> = vec![None; items.len()];
        let best = done
            .iter()
            .rev()
            .take_while(|d| at_bar - d.bar <= REPEAT_BARS * 2)
            .map(|d| (likeness(&key, &d.items), d))
            .fold(None::<(f64, &Done)>, |b, x| match b {
                Some(b) if b.0 >= x.0 => Some(b),
                _ => Some(x),
            });
        let mut placed = false;
        if let Some((like, d)) = best {
            if lay.rng.next_unit() < repeat_rate(like) {
                let mut used = vec![false; d.items.len()];
                for (t, w) in items.iter().zip(want.iter_mut()) {
                    if let Some(j) =
                        (0..d.items.len()).find(|&j| !used[j] && d.items[j] == (t.at, t.sound))
                    {
                        used[j] = true;
                        *w = d.lanes[j];
                    }
                }
                placed = true;
                // Its triggers on the same sides.
                for &gi in chunk {
                    if let Some((ti, l)) = triggers[gi] {
                        let k = trig_key(gi, ti);
                        let side = d.trig.iter().find(|x| x.0 == k).map_or(l, |x| x.1);
                        triggers[gi] = Some((ti, side));
                    }
                }
            }
        }
        for &gi in chunk {
            if let Some((ti, l)) = triggers[gi] {
                out[gi][ti] = Some(l);
            }
        }
        // 2. A rhythm just before: its shape moved or turned over.
        if !placed && !items.is_empty() && lay.rng.next_unit() < 0.5 {
            if let Some(d) = done
                .iter()
                .rev()
                .take_while(|d| at_bar - d.bar <= SHAPE_BARS * 2)
                .find(|d| {
                    d.rhythm == rhythm
                        && d.items.len() == items.len()
                        && d.lanes.iter().all(Option::is_some)
                })
            {
                let k = lay.inner.len() as i32;
                let first = lay.inner[0] as i32;
                let idx: Vec<i32> = d.lanes.iter().map(|l| l.unwrap() as i32 - first).collect();
                let (lo, hi) = (*idx.iter().min().unwrap(), *idx.iter().max().unwrap());
                let flip = lay.rng.next_unit() < 0.25;
                let room = k - 1 - (hi - lo);
                let shift = if room > 0 {
                    (lay.rng.next_u64() % (room as u64 + 1)) as i32
                } else {
                    0
                };
                // Items are in the same order as the earlier chunk's (place, sound).
                let mut order: Vec<usize> = (0..items.len()).collect();
                order.sort_by_key(|&j| (items[j].at, items[j].sound));
                for (o, &j) in order.iter().enumerate() {
                    let v = if flip { hi - idx[o] } else { idx[o] - lo };
                    want[j] = Some((first + shift + v) as u8);
                }
            }
        }
        // 3. A new pattern for the notes still without a lane.
        let fresh: Vec<usize> = (0..items.len()).filter(|&j| want[j].is_none()).collect();
        if !fresh.is_empty() {
            let mut sizes: Vec<usize> = Vec::new();
            let mut prev = usize::MAX;
            for &j in &fresh {
                if items[j].g != prev {
                    sizes.push(0);
                    prev = items[j].g;
                }
                *sizes.last_mut().unwrap() += 1;
            }
            let origin: Option<Vec<u8>> = matches!(kind, Source::Keys { .. }).then(|| {
                fresh
                    .iter()
                    .map(|&j| groups[items[j].g].notes[items[j].i].origin)
                    .collect()
            });
            let lanes = new_pattern(&mut lay, &sizes, origin.as_deref());
            for (&j, l) in fresh.iter().zip(lanes) {
                want[j] = Some(lay.inner[l as usize]);
            }
        }

        // 4. The rules: group by group.
        let mut got: Vec<Option<u8>> = vec![None; items.len()];
        let mut s = 0;
        while s < items.len() {
            let gi = items[s].g;
            let mut t = s;
            while t < items.len() && items[t].g == gi {
                t += 1;
            }
            let g = &groups[gi];
            let mut taken: u16 = 0;
            let mut trig_lane = None;
            if let Some((ti, l)) = triggers[gi] {
                out[gi][ti] = Some(l);
                taken |= 1 << l;
                trig_lane = Some(l);
            }
            // 따닥이: the hand of the group just before, if very quick.
            let quick_hand = (0..n)
                .filter(|&l| g.ms - lay.last[l] < DDADAK_MS && g.ms > lay.last[l])
                .map(|l| lay.hand(l as u8))
                .next();
            for j in s..t {
                let mut w = want[j].unwrap_or(lay.inner[0]);
                if t - s == 1 && quick_hand == Some(lay.hand(w)) {
                    // Over to the mirror lane on the other hand.
                    w = (n - 1 - w as usize) as u8;
                }
                if let Some(l) = lay.nearest(w, g.ms, taken) {
                    // 8K: an outer lane with all three keys beside it hides.
                    if let Some(tl) = trig_lane {
                        let side: u16 = if tl == 0 { 0b1110 } else { 0b0111_0000 };
                        if (taken | 1 << l) & side == side {
                            continue;
                        }
                    }
                    taken |= 1 << l;
                    got[j] = Some(l);
                }
            }
            for j in s..t {
                if let Some(l) = got[j] {
                    let note = &g.notes[items[j].i];
                    lay.last[l as usize] = g.ms;
                    if note.hold_ms > 0 {
                        lay.held[l as usize] = g.ms + note.hold_ms as i64;
                    }
                    out[gi][items[j].i] = Some(l);
                }
            }
            s = t;
        }
        let mut v: Vec<((u16, u32), Option<u8>)> = items
            .iter()
            .zip(&got)
            .map(|(t, &l)| ((t.at, t.sound), l))
            .collect();
        v.sort_by_key(|x| x.0);
        done.push(Done {
            bar: at_bar,
            items: v.iter().map(|x| x.0).collect(),
            lanes: v.iter().map(|x| x.1).collect(),
            rhythm,
            trig: chunk
                .iter()
                .filter_map(|&gi| triggers[gi].map(|(ti, l)| (trig_key(gi, ti), l)))
                .collect(),
        });
    }
    out
}

/// 8K: which note of each group is a trigger and its outer lane. A group
/// whose note may be one (`trig_ok`, a cymbal or scratch first) on a beat,
/// not too soon after the last, while triggers stay under a fifth of the
/// groups; the side turns from the last most of the time.
fn pick_triggers(
    kind: Source,
    groups: &[Group],
    own: &[usize],
    rng: &mut SplitMix64,
) -> Vec<Option<(usize, u8)>> {
    let mut out = vec![None; groups.len()];
    let cap = (own.len() as f64 * TRIG_SHARE) as usize;
    let (mut count, mut last_ms, mut side) = (0, i64::MIN / 4, (rng.next_u64() & 1) as u8);
    for &gi in own {
        let g = &groups[gi];
        if count >= cap || g.ms - last_ms < TRIG_GAP_MS {
            continue;
        }
        let pref = (0..g.notes.len()).find(|&i| trig_pref(kind, g, i));
        let pick = pref.or_else(|| {
            (g.strength() >= 2)
                .then(|| (0..g.notes.len()).find(|&i| trig_ok(kind, g, i, None)))
                .flatten()
        });
        let Some(i) = pick else { continue };
        if rng.next_unit() < TRIG_TURN {
            side = 1 - side;
        }
        out[gi] = Some((i, if side == 0 { 0 } else { 7 }));
        count += 1;
        last_ms = g.ms;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Preset;

    /// A keyboard chart: a bar of eight sixteenths on rising lanes with key
    /// sounds `base..`, then chords; the same two bars again.
    fn chart() -> Vec<Group> {
        let mut out = Vec::new();
        for rep in 0..4u32 {
            for k in 0..16u16 {
                let bar = rep * 2 + (k / 8) as u32;
                let slot = (k % 8) * (BAR_SLOTS / 8);
                let ms = bar as i64 * 2000 + slot as i64 * 2000 / BAR_SLOTS as i64;
                let notes = if k < 8 {
                    vec![Note {
                        origin: (k % 7) as u8,
                        key: 10 + k,
                        ticks: 0,
                        hold_ms: 0,
                        from: None,
                    }]
                } else {
                    (0..2)
                        .map(|j| Note {
                            origin: (k % 3 + j * 3) as u8,
                            key: 30 + k * 2 + j,
                            ticks: 0,
                            hold_ms: 0,
                            from: None,
                        })
                        .collect()
                };
                out.push(Group {
                    ms,
                    bar,
                    slot,
                    accent: 0,
                    notes,
                });
            }
        }
        out
    }

    fn run(lanes: u8, seed: u64, groups: &[Group]) -> Vec<Vec<Option<u8>>> {
        let a = Arrange {
            lanes,
            pat: true,
            seed,
            ..Default::default()
        };
        crate::arrange(&a, Source::Keys { lanes: 8 }, 120, groups)
    }

    #[test]
    fn same_seed_same_lanes() {
        let g = chart();
        assert_eq!(run(6, 3, &g), run(6, 3, &g));
    }

    #[test]
    fn no_lane_hit_too_soon_and_none_twice_in_a_group() {
        let g = chart();
        for lanes in [4, 6, 8] {
            for seed in 0..20 {
                let out = run(lanes, seed, &g);
                let mut last = [i64::MIN / 4; 8];
                for (gr, l) in g.iter().zip(&out) {
                    let mut seen = 0u16;
                    for &x in l.iter().flatten() {
                        assert!(seen & (1 << x) == 0, "lane twice in a group");
                        seen |= 1 << x;
                        assert!(
                            gr.ms - last[x as usize] >= 120,
                            "{lanes}K seed {seed}: lane {x} too soon"
                        );
                        last[x as usize] = gr.ms;
                    }
                }
            }
        }
    }

    #[test]
    fn repeats_keep_lanes_often() {
        // Most later copies of a chunk play as the first time.
        let g = chart();
        let mut same = 0;
        let mut all = 0;
        for seed in 0..30 {
            let out = run(6, seed, &g);
            let per = 16;
            for rep in 1..4 {
                for k in 0..per {
                    all += 1;
                    same += (out[rep * per + k] == out[k]) as usize;
                }
            }
        }
        assert!(same * 2 > all, "{same}/{all}");
    }

    #[test]
    fn outer_lanes_only_triggers_8k() {
        let g = chart();
        for seed in 0..20 {
            let out = run(8, seed, &g);
            let trig: usize = out
                .iter()
                .filter(|l| l.iter().any(|&x| x == Some(0) || x == Some(7)))
                .count();
            assert!(trig * 5 <= g.len(), "seed {seed}: {trig} triggers");
            for l in &out {
                assert!(l.iter().filter(|&&x| x == Some(0) || x == Some(7)).count() <= 1);
            }
        }
    }

    #[test]
    fn key_round_trips() {
        let a = Preset::Pattern.arrange(8);
        let a = Arrange { seed: 5, ..a };
        assert_eq!(a.key(), "8k+pat+s5");
        assert_eq!(Arrange::parse(&a.key()), Some(a.for_part(Source::Drums)));
    }
}
