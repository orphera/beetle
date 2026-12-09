//! The original's lanes, carried over (`orig`): a 7 key chart (IIDX, BMS)
//! goes onto 6 or 8 lanes, and a 5 key chart onto 6, each key keeping its
//! place among the others. Hand-made charts keep a sound on its lane, run
//! stairs and trills and come back to their phrases; carried over lane for
//! lane, all of that stays (in IIDX charts 99% of notes go over with no
//! clash, `docs/plans/2026-12-09-original-arrange-plan.md`).
//!
//! One map for the whole chart, so the hands stay where they were: neighbour
//! keys share a lane, the pair chosen for the fewest clashes and the most
//! even hands (`choose`). A note that clashes (its lane taken in its group,
//! held by a long note, or hit sooner than the jack time) moves to the
//! nearest free lane, on its own hand first, or plays by itself.
//!
//! On 8 lanes the keys go onto the six main lanes and the triggers are a
//! layer of their own, as DJMAX charts have them (a quarter of the notes,
//! both sides in a phrase, both at once on strong chords): the scratch, on
//! the side away from the keys it is played with, or alone on the side of
//! the phrase's quieter hand; a chord's outermost key on its side's trigger;
//! a big chord on a strong beat on both.

use crate::{Arrange, Group, Source, MAX_LANES};

/// Score taken off a map for each part of the notes the left hand plays
/// away from half (times the notes): hands kept even.
const HAND: f64 = 0.5;
/// A phrase, in bars: the scratch played alone keeps one trigger in it.
const PHRASE: u32 = 4;
/// Notes in a group from which its outermost key goes to its side's
/// trigger.
const EDGE_CHORD: usize = 2;
/// Notes in a group on a strong beat (`Group::strength` 3 or more) from
/// which both triggers are hit.
const BIG_CHORD: usize = 3;
/// The 8 lane triggers.
const LT: u8 = 0;
const RT: u8 = 7;

/// The lanes of `groups` carried over from the original, or `None` when the
/// chart is not one this carries over (the caller lays it another way).
pub(crate) fn arrange(
    a: &Arrange,
    kind: Source,
    jack: f64,
    groups: &[Group],
) -> Option<Vec<Vec<Option<u8>>>> {
    let Source::Keys { lanes: from } = kind else {
        return None;
    };
    let maps = maps(from, a.lanes)?;
    let map = choose(&maps, from, a.lanes, jack, groups);
    Some(lay(&map, from, a.lanes, jack, groups, true))
}

/// The maps of a chart of `from` lanes (the scratch first) onto `to` lanes:
/// each original lane to a lane, in order; on 8 lanes the keys to the main
/// lanes and the scratch to no lane (the trigger layer places it).
fn maps(from: u8, to: u8) -> Option<Vec<Vec<Option<u8>>>> {
    match (from, to) {
        // 7 keys: two neighbour keys share a main lane.
        (8, 8) => Some(
            (1..=6u8)
                .map(|pair| {
                    let mut m = vec![None];
                    m.extend((1..=7u8).map(|k| Some(if k <= pair { k } else { k - 1 })));
                    m
                })
                .collect(),
        ),
        // Scratch and 7 keys onto 6: two pairs share (or three keys one).
        (8, 6) => Some(onto(8, 6)),
        // Scratch and 5 keys: one each.
        (6, 6) => Some(vec![(0..6).map(Some).collect()]),
        _ => None,
    }
}

/// Every map of `n` lanes onto `k`, in order, each of the `k` taken.
fn onto(n: u8, k: u8) -> Vec<Vec<Option<u8>>> {
    let mut out = Vec::new();
    // Where each new lane starts: k-1 of the n-1 places between lanes.
    let mut cuts: Vec<u8> = (1..k).collect();
    loop {
        let mut m = Vec::new();
        let mut lane = 0u8;
        for s in 0..n {
            if (lane as usize) < cuts.len() && s == cuts[lane as usize] {
                lane += 1;
            }
            m.push(Some(lane));
        }
        out.push(m);
        // The next set of cuts.
        let mut i = cuts.len();
        loop {
            if i == 0 {
                return out;
            }
            i -= 1;
            if cuts[i] < n - (cuts.len() - i) as u8 {
                cuts[i] += 1;
                for j in i + 1..cuts.len() {
                    cuts[j] = cuts[j - 1] + 1;
                }
                break;
            }
        }
    }
}

/// The map with the fewest clashes and the most even hands (the
/// triggers, as laid, counted with their hands).
fn choose(
    maps: &[Vec<Option<u8>>],
    from: u8,
    to: u8,
    jack: f64,
    groups: &[Group],
) -> Vec<Option<u8>> {
    let mut best: Option<(f64, &Vec<Option<u8>>)> = None;
    let eight = to == 8;
    for m in maps {
        let lanes = lay(m, from, to, jack, groups, true);
        let mut clashes = 0usize;
        let (mut left, mut all) = (0usize, 0usize);
        let half = if eight { 4 } else { to / 2 };
        for (g, ls) in groups.iter().zip(&lanes) {
            for (n, l) in g.notes.iter().zip(ls) {
                if n.from.is_some() {
                    continue;
                }
                let Some(l) = *l else {
                    clashes += 1;
                    continue;
                };
                left += (l < half) as usize;
                all += 1;
                let main = !(eight && (l == LT || l == RT));
                if let Some(want) = m.get(n.origin as usize).copied().flatten() {
                    clashes += (main && l != want) as usize;
                }
            }
        }
        let even = (left as f64 / all.max(1) as f64 - 0.5).abs() * all as f64;
        let cost = clashes as f64 + HAND * even;
        if best.as_ref().is_none_or(|b| cost < b.0) {
            best = Some((cost, m));
        }
    }
    best.map(|b| b.1.clone()).unwrap_or_default()
}

/// What each lane holds while the groups are laid.
struct Lanes {
    n: usize,
    jack: f64,
    /// When each lane was last hit (ms), and until when a long note holds it.
    last: [i64; MAX_LANES],
    held: [i64; MAX_LANES],
}

impl Lanes {
    /// Whether `l` can take a note at `ms` beside the lanes `taken` (a mask).
    fn free(&self, l: u8, ms: i64, taken: u16) -> bool {
        let i = l as usize;
        i < self.n
            && taken & (1 << l) == 0
            && self.held[i] < ms
            && (ms - self.last[i]) as f64 >= self.jack
    }

    /// Whether the group's lanes `mask` leave a trigger hiding all three of
    /// its keys (`crate::hides`).
    fn hides(&self, mask: u16, ms: i64) -> bool {
        let busy = (0..self.n)
            .filter(|&l| self.held[l] >= ms)
            .fold(0u16, |b, l| b | 1 << l);
        crate::hides(self.n, mask, busy)
    }

    fn put(&mut self, l: u8, ms: i64, hold_ms: u32) {
        self.last[l as usize] = ms;
        if hold_ms > 0 {
            self.held[l as usize] = ms + hold_ms as i64;
        }
    }
}

/// The lanes of `groups` by `map`, clashes moved; on 8 lanes with
/// `triggers` the trigger layer too (`from` the original's lane count).
fn lay(
    map: &[Option<u8>],
    from: u8,
    to: u8,
    jack: f64,
    groups: &[Group],
    triggers: bool,
) -> Vec<Vec<Option<u8>>> {
    let n = to as usize;
    let eight = to == 8;
    let triggers = triggers && eight && from == 8;
    let mut st = Lanes {
        n,
        jack,
        last: [i64::MIN / 2; MAX_LANES],
        held: [i64::MIN / 2; MAX_LANES],
    };
    let sides = if triggers {
        phrase_sides(map, groups)
    } else {
        Vec::new()
    };
    let first_bar = groups.first().map_or(0, |g| g.bar);
    let mut out = Vec::with_capacity(groups.len());
    for g in groups {
        let mut want: Vec<Option<u8>> = g
            .notes
            .iter()
            .map(|nt| {
                if nt.from.is_some() {
                    return None;
                }
                map.get(nt.origin as usize).copied().flatten()
            })
            .collect();
        if triggers {
            let phrase = ((g.bar - first_bar) / PHRASE) as usize;
            let side = sides.get(phrase).copied().unwrap_or(LT);
            to_triggers(g, &mut want, side);
        }
        let mut taken = 0u16;
        let mut lanes = vec![None; g.notes.len()];
        // Notes on the triggers first, then the keys left to right.
        let mut order: Vec<usize> = (0..g.notes.len()).filter(|&i| want[i].is_some()).collect();
        order.sort_by_key(|&i| {
            let w = want[i].unwrap_or(0);
            (!(eight && (w == LT || w == RT)), g.notes[i].origin)
        });
        for i in order {
            let Some(w) = want[i] else { continue };
            let lane = place(&st, w, g.ms, taken, eight)
                .or_else(|| {
                    // A note moved to a trigger that cannot take it goes back
                    // to its key's lane.
                    let own = map.get(g.notes[i].origin as usize).copied().flatten()?;
                    (own != w)
                        .then(|| place(&st, own, g.ms, taken, eight))
                        .flatten()
                })
                .filter(|&l| !st.hides(taken | 1 << l, g.ms));
            if let Some(l) = lane {
                taken |= 1 << l;
                lanes[i] = Some(l);
            }
        }
        for (i, l) in lanes.iter().enumerate() {
            if let Some(l) = l {
                st.put(*l, g.ms, g.notes[i].hold_ms);
            }
        }
        out.push(lanes);
    }
    out
}

/// The lane for a note that wants `w`: `w` if free, else the nearest free
/// main lane on its hand, then on the other, then (8 lanes, a main note)
/// its side's trigger. A trigger note takes only its trigger or the other.
fn place(st: &Lanes, w: u8, ms: i64, taken: u16, eight: bool) -> Option<u8> {
    if st.free(w, ms, taken) {
        return Some(w);
    }
    if eight && (w == LT || w == RT) {
        let other = if w == LT { RT } else { LT };
        return st.free(other, ms, taken).then_some(other);
    }
    let (lo, hi) = if eight { (1, 6) } else { (0, st.n as u8 - 1) };
    let half = (lo + hi + 1) / 2;
    let hand = |l: u8| l >= half;
    let mut tries: Vec<u8> = (lo..=hi).filter(|&l| l != w).collect();
    tries.sort_by_key(|&l| (hand(l) != hand(w), l.abs_diff(w)));
    if let Some(l) = tries.into_iter().find(|&l| st.free(l, ms, taken)) {
        return Some(l);
    }
    if eight {
        let side = if hand(w) { RT } else { LT };
        if st.free(side, ms, taken) {
            return Some(side);
        }
    }
    None
}

/// Which trigger the scratch played alone takes in each phrase: the side of
/// the hand with fewer key notes in it (the other side then, on a tie).
fn phrase_sides(map: &[Option<u8>], groups: &[Group]) -> Vec<u8> {
    let first_bar = groups.first().map_or(0, |g| g.bar);
    let mut load: Vec<[usize; 2]> = Vec::new();
    for g in groups {
        let p = ((g.bar - first_bar) / PHRASE) as usize;
        if load.len() <= p {
            load.resize(p + 1, [0, 0]);
        }
        for nt in &g.notes {
            if let Some(Some(l)) = map.get(nt.origin as usize) {
                load[p][(*l >= 4) as usize] += 1;
            }
        }
    }
    let mut out = Vec::with_capacity(load.len());
    let mut last = RT;
    for [l, r] in load {
        let side = match l.cmp(&r) {
            std::cmp::Ordering::Less => LT,
            std::cmp::Ordering::Greater => RT,
            std::cmp::Ordering::Equal => {
                if last == LT {
                    RT
                } else {
                    LT
                }
            }
        };
        last = side;
        out.push(side);
    }
    out
}

/// The trigger layer of one group (8 lanes, a 7 key original): the notes
/// that go to the triggers get `LT` or `RT` in `want`.
fn to_triggers(g: &Group, want: &mut [Option<u8>], phrase_side: u8) {
    let own: Vec<usize> = (0..g.notes.len())
        .filter(|&i| g.notes[i].from.is_none())
        .collect();
    let keys: Vec<usize> = own
        .iter()
        .copied()
        .filter(|&i| g.notes[i].origin != 0)
        .collect();
    let scratch = own.iter().copied().find(|&i| g.notes[i].origin == 0);
    let mut used = None;
    if let Some(s) = scratch {
        // Away from the keys it is played with; alone, the phrase's side.
        let (l, r) = keys.iter().fold((0, 0), |(l, r), &i| match want[i] {
            Some(x) if x < 4 => (l + 1, r),
            Some(_) => (l, r + 1),
            None => (l, r),
        });
        let side = match l.cmp(&r) {
            std::cmp::Ordering::Greater => RT,
            std::cmp::Ordering::Less => LT,
            std::cmp::Ordering::Equal => phrase_side,
        };
        want[s] = Some(side);
        used = Some(side);
    }
    if own.len() < EDGE_CHORD || keys.is_empty() {
        return;
    }
    let lowest = keys.iter().copied().min_by_key(|&i| g.notes[i].origin);
    let highest = keys.iter().copied().max_by_key(|&i| g.notes[i].origin);
    // A chord's outermost key goes to its side's trigger: key 1 left, key 7
    // right; on a strong beat a big chord's outermost keys both.
    let big = own.len() >= BIG_CHORD && g.strength() >= 3;
    if let Some(i) = lowest {
        if used != Some(LT) && (g.notes[i].origin == 1 || big) {
            want[i] = Some(LT);
        }
    }
    if let Some(i) = highest {
        if used != Some(RT) && want[i] != Some(LT) && (g.notes[i].origin == 7 || big) {
            want[i] = Some(RT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Note;

    fn group(ms: i64, bar: u32, slot: u16, origins: &[u8]) -> Group {
        Group {
            ms,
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
    fn maps_onto_six_take_every_lane_in_order() {
        let ms = onto(8, 6);
        assert_eq!(ms.len(), 21);
        for m in &ms {
            let ls: Vec<u8> = m.iter().map(|l| l.unwrap()).collect();
            assert_eq!(ls[0], 0);
            assert_eq!(ls[7], 5);
            assert!(ls.windows(2).all(|w| w[1] == w[0] || w[1] == w[0] + 1));
        }
    }

    #[test]
    fn a_run_of_keys_keeps_its_order_and_the_scratch_is_a_trigger() {
        // Keys 1..7 up and down, an eighth apart, a scratch alone each bar.
        let mut groups = Vec::new();
        let mut ms = 0;
        for bar in 0..8u32 {
            groups.push(group(ms, bar, 0, &[0]));
            ms += 250;
            for (i, k) in [1u8, 2, 3, 4, 5, 6, 7].iter().enumerate() {
                groups.push(group(ms, bar, 120 * (i as u16 + 1), &[*k]));
                ms += 250;
            }
        }
        let a = Arrange {
            lanes: 8,
            orig: true,
            ..Default::default()
        };
        let lanes = arrange(&a, Source::Keys { lanes: 8 }, 125.0, &groups).unwrap();
        for (g, l) in groups.iter().zip(&lanes) {
            let l = l[0].expect("every note has a lane");
            if g.notes[0].origin == 0 {
                assert!(l == LT || l == RT);
            } else {
                assert!((1..=6).contains(&l));
            }
        }
        // Each bar's run goes up the lanes.
        for bar in lanes.chunks(8) {
            let run: Vec<u8> = bar[1..].iter().map(|l| l[0].unwrap()).collect();
            assert!(run.windows(2).all(|w| w[1] >= w[0]), "{run:?}");
        }
    }

    #[test]
    fn a_chord_on_one_lane_moves_to_a_free_one() {
        // Keys 3 and 4 together: some maps put them on one lane.
        let groups: Vec<Group> = (0..16)
            .map(|i| group(i * 300, i as u32 / 4, 0, &[3, 4]))
            .collect();
        for m in maps(8, 8).unwrap() {
            let lanes = lay(&m, 8, 8, 125.0, &groups, true);
            for l in &lanes {
                assert!(l[0].is_some() && l[1].is_some());
                assert_ne!(l[0], l[1]);
            }
        }
    }

    #[test]
    fn other_charts_are_not_carried_over() {
        let a = Arrange {
            lanes: 4,
            orig: true,
            ..Default::default()
        };
        assert!(arrange(&a, Source::Keys { lanes: 8 }, 125.0, &[]).is_none());
        let a = Arrange { lanes: 8, ..a };
        assert!(arrange(&a, Source::Keys { lanes: 9 }, 125.0, &[]).is_none());
        assert!(arrange(&a, Source::Drums, 125.0, &[]).is_none());
    }
}
