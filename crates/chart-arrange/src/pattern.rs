//! Pattern arrangement (`pat`, B47): the song in half-bar chunks, each laid
//! out as a whole, not note by note. A chunk whose sounds came before
//! repeats that chunk's lanes; one with a rhythm seen just before moves that
//! chunk's shape; a new one takes a pattern (chords between the hands,
//! stairs, a zigzag, a trill). Rules then mend what cannot be played: a lane
//! hit again too soon, a lane a long note holds, two very quick notes on one
//! hand, and on keyboard charts a one-hand trill gone on too long (the note
//! to the other hand; on 4K a pair split between the hands to one hand) and,
//! with three keys a hand (6K, 8K's inner six), a hand on all three at once
//! (the key nearest the middle to the other hand); on a keyboard chart a
//! note goes back to the lane its own sound hit an eighth before, keeps off
//! one another sound hit so, and does not go on to an anchor. On 8K the
//! outer lanes take only triggers.
//!
//! The rates come from hand-made charts measured chunk by chunk
//! (`docs/plans/2026-11-22-chart-learning-plan.md` 4절).

use crate::{
    hand_trills, trig_ok, trig_pref, Arrange, Group, Note, Source, SplitMix64, BAR_SLOTS,
    MAX_LANES, TRILL_FREE,
};

/// How far back a chunk looks for one to repeat, bars.
const REPEAT_BARS: u32 = 16;
/// How far back a chunk looks for a rhythm to take the shape of, bars.
const SHAPE_BARS: u32 = 4;
/// Keyboard charts: hits on a lane this close one after another (about an
/// eighth) make an anchor; this many in a row are fine (DJMAX: five or
/// more 6.1 a thousand notes on 6B), and a lane that would go on is that
/// many lanes further away to `Lay::nearest`.
const ANCHOR_GAP_MS: i64 = 230;
const ANCHOR_FREE: u8 = 4;
const ANCHOR_AWAY: i32 = 3;
const JACK_AWAY: i32 = 1;
const SAME_PULL: i32 = 3;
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
    /// `voc`: figures of the vocabulary for busy chunks.
    voc: bool,
    /// `voc`: the half bar being laid, and the chord figure the last one
    /// laid with `vocab` was (to go on with in the next half bar).
    at: u32,
    fig: Option<Fig>,
    /// A keyboard chart: no one-hand trill longer than `TRILL_FREE`, and
    /// on 4K chords quickly in turn mostly one hand each (12 34).
    keys: bool,
    /// Each hand's trill so far (`crate::hand_trills`).
    trill: [(i64, u8, u8, u8); 2],
    /// Keyboard charts: each lane's hits in a row, each `ANCHOR_GAP_MS` or
    /// less after the last (an anchor when it goes on).
    run: [u8; MAX_LANES],
    /// Each lane's last sound (`sound`).
    snd: [u32; MAX_LANES],
}

/// `voc`: a chord figure under way: split stairs (where the pair is and
/// which way it goes) or a jumptrill (its one-hand set and the side next).
#[derive(Clone)]
struct Fig {
    split: bool,
    step: usize,
    up: bool,
    hand: Vec<usize>,
    side: usize,
    /// The half bar it was last laid in.
    at: u32,
}

impl Lay {
    /// Records a hit on `lane` at `ms`.
    fn hit(&mut self, lane: u8, ms: i64, snd: u32) {
        let l = lane as usize;
        self.snd[l] = snd;
        self.run[l] = if ms - self.last[l] <= ANCHOR_GAP_MS {
            self.run[l].saturating_add(1)
        } else {
            1
        };
        self.last[l] = ms;
    }

    fn hand(&self, lane: u8) -> u8 {
        (lane as usize * 2 >= self.n) as u8
    }

    /// Whether `lane` is free at `ms`: not held, not hit too soon.
    fn free(&self, lane: u8, ms: i64) -> bool {
        let l = lane as usize;
        self.held[l] < ms && (ms - self.last[l]) as f64 >= self.jack
    }

    /// The inner lane nearest `want` that is free at `ms` and not in
    /// `taken`, the same hand first. On a keyboard chart, a lane `snd` hit an
    /// eighth or less before is nearer (hand-made charts with key sounds
    /// jack one sound far more than two: 37% of their eighth jacks are of
    /// another sound), and one another sound hit so, or that would go on to
    /// an anchor, further.
    fn nearest(&self, want: u8, ms: i64, taken: u16, snd: u32) -> Option<u8> {
        let ok = |l: u8| taken & (1 << l) == 0 && self.free(l, ms);
        let mut by: Vec<u8> = self.inner.iter().copied().filter(|&l| ok(l)).collect();
        by.sort_by_key(|&l| {
            let i = l as usize;
            let d = (l as i32 - want as i32).abs() + (self.hand(l) != self.hand(want)) as i32;
            let recent = self.keys && ms - self.last[i] <= ANCHOR_GAP_MS;
            let same = recent && self.snd[i] == snd;
            let anchor = recent && !same && self.run[i] >= ANCHOR_FREE;
            let by_sound = if same {
                -SAME_PULL
            } else if recent {
                JACK_AWAY
            } else {
                0
            };
            (d + by_sound + if anchor { ANCHOR_AWAY } else { 0 }, l)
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
    // `voc`: a busy chunk whose original is scattered takes a figure.
    let chordy = sizes.iter().filter(|&&s| s >= 2).count() * 2 >= sizes.len();
    let busy = if chordy { VOC_BUSY_CHORDS } else { VOC_BUSY };
    if lay.voc && sizes.len() >= busy && !origin.is_some_and(|o| shaped(sizes, o)) {
        return vocab(lay, sizes);
    }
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
        return lean(lay, sizes);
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

/// Chords between the hands: left-leaning, then right-leaning.
fn lean(lay: &mut Lay, sizes: &[usize]) -> Vec<u8> {
    let k = lay.inner.len();
    let mut out = Vec::new();
    let mut side = (lay.rng.next_u64() & 1) as usize;
    for &s in sizes {
        let half = k / 2;
        // How many the leaning hand takes: all it can, or on a keyboard
        // chart with three lanes a hand, about half (a hand on all three of
        // its keys at once is rare in hand-made charts: DJMAX 6B 6.6 a
        // thousand notes).
        let lean_n = if lay.keys && half >= 3 {
            s.div_ceil(2).max(s.saturating_sub(half))
        } else {
            half
        };
        let mut lanes: Vec<u8> = Vec::new();
        for j in 0..s.min(k) {
            // Fill the leaning hand first, then the other.
            let (h, idx) = if j < lean_n {
                (side, j)
            } else {
                (1 - side, j - lean_n)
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
    out
}

/// `voc`: a chunk with this many groups or more (eight a bar) is busy.
const VOC_BUSY: usize = 4;
/// `voc`: a chunk mostly of chords takes a figure from this many groups (a
/// chord on each quarter): DJMAX lays split stairs and jumptrills in bars of
/// four to seven groups as much as in busier ones (5% and 3%, B55 M2).
const VOC_BUSY_CHORDS: usize = 2;
/// `voc`: how a busy chunk of chords is laid: split stairs, a jumptrill,
/// else chords between the hands (`lean`). DJMAX 8B: the two together are
/// 8% of main-lane groups, ours 0.3-1.7% (B55 M1); in half bars mostly of
/// chords, 18.7% of the groups, IIDX `pat+voc` 17.1% with these shares.
const VOC_SPLIT: f64 = 0.45;
const VOC_JUMPTRILL: f64 = 0.45;
/// The same on 4K keyboard charts, where split stairs can only go back and
/// forth (13 24 13): both hands trill. DJMAX 4B lays 70% of quick chord
/// runs one hand each in turn (12 34), 30% split.
const VOC_SPLIT_4K: f64 = 0.15;
const VOC_JUMPTRILL_4K: f64 = 0.75;
/// `voc`: how a busy chunk of single notes is laid, in turn: stairs, a
/// bent stair, a trill, a zigzag, else an anchor. DJMAX 8B, bars of twelve
/// groups or more: stairs 19%, trills 12%, two-hand runs 10% (B55 M2).
const VOC_SINGLES: [f64; 4] = [0.35, 0.5, 0.7, 0.92];
/// `voc`: how often a chunk that repeats one before is played mirrored, and
/// a rhythm that comes back takes the shape before mirrored. DJMAX 8B: a
/// rhythm that comes back is 22% the same lanes, 11% mirrored (B55 M2).
const VOC_MIRROR_REPEAT: f64 = 0.2;
const VOC_MIRROR_SHAPE: f64 = 0.35;

/// Whether a keyboard chunk's own lanes have a shape worth keeping: one or
/// two lanes, steps of a lane at most, or one way all along. A chunk mostly
/// of chords has none (it takes split stairs or a jumptrill).
fn shaped(sizes: &[usize], origin: &[u8]) -> bool {
    if sizes.iter().filter(|&&s| s >= 2).count() * 2 >= sizes.len() {
        return false;
    }
    let mut leads = Vec::with_capacity(sizes.len());
    let mut at = 0;
    for &s in sizes {
        leads.push(*origin[at..at + s].iter().min().unwrap() as i32);
        at += s;
    }
    let mut lanes = leads.clone();
    lanes.sort_unstable();
    lanes.dedup();
    let steps: Vec<i32> = leads.windows(2).map(|w| w[1] - w[0]).collect();
    lanes.len() <= 2
        || steps.iter().all(|s| s.abs() <= 1)
        || steps.iter().all(|&s| s >= 0)
        || steps.iter().all(|&s| s <= 0)
}

/// Back and forth over `0..m`: 0 1 2 1 0 1 2 ...
fn bounce(i: usize, m: usize) -> usize {
    if m <= 1 {
        return 0;
    }
    let p = i % (2 * m - 2);
    if p < m {
        p
    } else {
        2 * m - 2 - p
    }
}

/// A group of `s` notes on `want`'s lanes (those under `k`), then the free
/// lanes nearest the first.
fn push_set(out: &mut Vec<u8>, want: &[usize], s: usize, k: usize) {
    let mut lanes: Vec<usize> = Vec::new();
    for &l in want {
        if l < k && !lanes.contains(&l) && lanes.len() < s {
            lanes.push(l);
        }
    }
    let first = want.first().copied().unwrap_or(0) as i32;
    let mut rest: Vec<usize> = (0..k).filter(|l| !lanes.contains(l)).collect();
    rest.sort_by_key(|&l| ((l as i32 - first).abs(), l));
    lanes.extend(rest.into_iter().take(s.min(k).saturating_sub(lanes.len())));
    out.extend(lanes.into_iter().map(|l| l as u8));
}

/// `voc`: a busy chunk's lanes (indices into `inner`) as a figure of the
/// vocabulary (`docs/specs/arrange_pattern_vocabulary.md`).
fn vocab(lay: &mut Lay, sizes: &[usize]) -> Vec<u8> {
    let k = lay.inner.len();
    let half = (k / 2).max(1);
    let mut out = Vec::new();
    let r = lay.rng.next_unit();
    let chords = sizes.iter().filter(|&&s| s >= 2).count() * 2 >= sizes.len();
    if chords && k >= 4 {
        let span = k - 2;
        // A figure the chunk just before was laid as goes on (DJMAX split
        // stairs run 3.8 groups, often over a half bar's edge); else a new
        // one.
        let going = lay.fig.take().filter(|f| f.at + 1 == lay.at);
        let (split, jumptrill) = if lay.keys && k == 4 {
            (VOC_SPLIT_4K, VOC_JUMPTRILL_4K)
        } else {
            (VOC_SPLIT, VOC_JUMPTRILL)
        };
        let fig = match going {
            Some(f) => Some(f),
            None if r < split => Some(Fig {
                split: true,
                step: lay.rng.next_u64() as usize % span,
                up: lay.rng.next_u64() & 1 == 0,
                hand: Vec::new(),
                side: 0,
                at: 0,
            }),
            None if r < split + jumptrill => {
                let mut hand: Vec<usize> = if half == 3 {
                    vec![0, 2, 1]
                } else {
                    (0..half).collect()
                };
                let turn = lay.rng.next_u64() as usize % half;
                hand.rotate_left(turn);
                Some(Fig {
                    split: false,
                    step: 0,
                    up: false,
                    hand,
                    side: (lay.rng.next_u64() & 1) as usize,
                    at: 0,
                })
            }
            None => None,
        };
        if let Some(mut f) = fig {
            for &s in sizes {
                if f.split {
                    // Split stairs: a pair two lanes apart stepping one
                    // lane at a time, turning at the edges (13 24 35 46 35).
                    let p = bounce(f.step, span);
                    let p = if f.up { p } else { span - 1 - p };
                    push_set(&mut out, &[p, p + 2, p + 4], s, k);
                    f.step += 1;
                } else {
                    // A jumptrill: a set on one hand, then its mirror on
                    // the other.
                    let mirror = |set: &[usize]| set.iter().map(|&l| k - 1 - l).collect();
                    let (mut set, other): (Vec<usize>, Vec<usize>) = if f.side == 0 {
                        (f.hand.clone(), mirror(&f.hand))
                    } else {
                        (mirror(&f.hand), f.hand.clone())
                    };
                    if lay.keys && half >= 3 && s >= 3 {
                        // A keyboard chart: two keys of the hand, the rest
                        // from the other hand (not all three of one hand at
                        // once), first the key its next set leaves out, so
                        // no key there is hit every time.
                        set = set[..2]
                            .iter()
                            .chain(&other[2..])
                            .chain(&other[..2])
                            .chain(&set[2..])
                            .copied()
                            .collect();
                    }
                    push_set(&mut out, &set, s, k);
                    f.side = 1 - f.side;
                }
            }
            f.at = lay.at;
            lay.fig = Some(f);
            return out;
        }
        return lean(lay, sizes);
    }
    let start = lay.rng.next_u64() as usize % k;
    let walk = |step: &dyn Fn(usize) -> usize| -> Vec<u8> {
        let mut out = Vec::new();
        let mut j = 0;
        for &s in sizes {
            for _ in 0..s {
                out.push((step(j) % k) as u8);
                j += 1;
            }
        }
        out
    };
    match () {
        // Stairs, turning back at the edges.
        _ if r < VOC_SINGLES[0] => {
            let up = lay.rng.next_u64() & 1 == 0;
            walk(&|j| {
                let p = bounce(start + j, k);
                if up {
                    p
                } else {
                    k - 1 - p
                }
            })
        }
        // A bent stair: up three, back two (1234 32 3456 ...).
        _ if r < VOC_SINGLES[1] && k >= 4 => {
            const BENT: [usize; 6] = [0, 1, 2, 3, 2, 1];
            let base = lay.rng.next_u64() as usize % (k - 3);
            let up = lay.rng.next_u64() & 1 == 0;
            walk(&|j| {
                let p = BENT[j % BENT.len()];
                base + if up { p } else { 3 - p }
            })
        }
        // A trill, one lane on each hand.
        _ if r < VOC_SINGLES[2] => {
            let a = start % half;
            walk(&|j| if j % 2 == 0 { a } else { a + half })
        }
        // A zigzag between the hands.
        _ if r < VOC_SINGLES[3] => {
            let a = start % half;
            walk(&|j| {
                if j % 2 == 0 {
                    a + j / 2 % 2
                } else {
                    k - 1 - a - j / 2 % 2
                }
            })
        }
        // An anchor: one lane every other note, the other hand stepping
        // between (1 4 1 5 1 6 1 5).
        _ => {
            let left = start < half;
            let a = if left {
                start % half
            } else {
                half + start % half
            };
            let other = if left { half } else { 0 };
            walk(&|j| {
                if j % 2 == 0 {
                    a
                } else {
                    other + bounce(j / 2, k - half)
                }
            })
        }
    }
}

pub(crate) fn arrange(
    a: &Arrange,
    kind: Source,
    jack_ms: f64,
    groups: &[Group],
    fixed: Option<&[Vec<Option<u8>>]>,
    sounds: Option<&crate::Sounds>,
) -> Vec<Vec<Option<u8>>> {
    let n = a.lanes.clamp(1, MAX_LANES as u8) as usize;
    // A keyboard chart's notes by voice for the lanes' memory (`Lay::snd`):
    // the key sound's instrument and pitch when measured, else the sound.
    let voices = match (kind, sounds) {
        (Source::Keys { .. }, Some(s)) => crate::intent::voices(s),
        _ => Default::default(),
    };
    let voice_of = |note: &Note| {
        voices
            .get(&note.key)
            .map_or(sound(kind, note), |&v| 0x8000_0000 | v)
    };
    // Notes whose lane is decided already (the trigger layer's plan): kept,
    // and the rest laid around them; no triggers of its own then.
    let fixed_at = |gi: usize, i: usize| fixed.and_then(|f| f[gi][i]);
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
        voc: a.voc,
        at: 0,
        fig: None,
        keys: matches!(kind, Source::Keys { .. }),
        trill: [(i64::MIN / 4, u8::MAX, u8::MAX, 0); 2],
        run: [0; MAX_LANES],
        snd: [u32::MAX; MAX_LANES],
    };
    let half = BAR_SLOTS / 2;
    let own: Vec<usize> = (0..groups.len())
        .filter(|&g| groups[g].notes.first().is_some_and(|n| n.from.is_none()))
        .collect();
    let mut triggers = if n == 8 && fixed.is_none() {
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
                if triggers[gi].is_some_and(|t| t.0 == i) || fixed_at(gi, i).is_some() {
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
        lay.at = at_bar;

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
                // `voc`: now and then the whole chunk mirrored.
                let mirror = lay.voc && lay.rng.next_unit() < VOC_MIRROR_REPEAT;
                let turn = |l: u8| {
                    if mirror {
                        (n - 1 - l as usize) as u8
                    } else {
                        l
                    }
                };
                for w in want.iter_mut() {
                    *w = w.map(turn);
                }
                // Its triggers on the same sides (mirrored: the other).
                for &gi in chunk {
                    if let Some((ti, l)) = triggers[gi] {
                        let k = trig_key(gi, ti);
                        let side = d.trig.iter().find(|x| x.0 == k).map_or(l, |x| turn(x.1));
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
                // Items are in the same order as the earlier chunk's (place, sound).
                let mut order: Vec<usize> = (0..items.len()).collect();
                order.sort_by_key(|&j| (items[j].at, items[j].sound));
                if lay.voc && lay.rng.next_unit() < VOC_MIRROR_SHAPE {
                    // `voc`: the shape mirrored across the lanes.
                    for (o, &j) in order.iter().enumerate() {
                        want[j] = d.lanes[o].map(|l| (n - 1 - l as usize) as u8);
                    }
                } else {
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
                    for (o, &j) in order.iter().enumerate() {
                        let v = if flip { hi - idx[o] } else { idx[o] - lo };
                        want[j] = Some((first + shift + v) as u8);
                    }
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
        for &gi in chunk {
            let mut t = s;
            while t < items.len() && items[t].g == gi {
                t += 1;
            }
            let g = &groups[gi];
            let mut taken: u16 = 0;
            // 8K: the keys beside a trigger in this group, which may not
            // all be taken (an outer lane with all three beside it hides).
            let mut hide: Vec<u16> = Vec::new();
            let side_of = |tl: u8| -> u16 {
                if tl == 0 {
                    0b1110
                } else {
                    0b0111_0000
                }
            };
            if let Some((ti, l)) = triggers[gi] {
                out[gi][ti] = Some(l);
                taken |= 1 << l;
                hide.push(side_of(l));
            }
            // 따닥이: the hand of the group just before, if very quick.
            let quick_hand = (0..n)
                .filter(|&l| g.ms - lay.last[l] < DDADAK_MS && g.ms > lay.last[l])
                .map(|l| lay.hand(l as u8))
                .next();
            for (i, (slot, note)) in out[gi].iter_mut().zip(&g.notes).enumerate() {
                if let Some(l) = fixed_at(gi, i) {
                    *slot = Some(l);
                    taken |= 1 << l;
                    if n == 8 && (l == 0 || l == 7) {
                        hide.push(side_of(l));
                    } else {
                        lay.hit(l, g.ms, voice_of(note));
                        if note.hold_ms > 0 {
                            lay.held[l as usize] = g.ms + note.hold_ms as i64;
                        }
                    }
                }
            }
            if lay.keys && lay.inner.len() == 6 && (3..6).contains(&(t - s)) {
                // Three keys a hand: a hand on all three at once gives the
                // one nearest the middle to the other hand, on its key
                // rested longest.
                for h in 0..2 {
                    let keys = &lay.inner[h * 3..h * 3 + 3];
                    let on = |l: u8| (s..t).any(|j| want[j] == Some(l));
                    if !keys.iter().all(|&l| on(l)) {
                        continue;
                    }
                    let (inner, other) = if h == 0 {
                        (keys[2], &lay.inner[3..])
                    } else {
                        (keys[0], &lay.inner[..3])
                    };
                    let to = other
                        .iter()
                        .copied()
                        .filter(|&l| !on(l))
                        .min_by_key(|&l| lay.last[l as usize]);
                    if let Some(to) = to {
                        let j = (s..t).find(|&j| want[j] == Some(inner)).unwrap();
                        want[j] = Some(to);
                    }
                }
            }
            if t - s == 2 && lay.keys && n == 4 {
                // 4K: two notes split between the hands that keep both
                // hands trilling go on one hand, the one rested longer.
                let w = |j: usize| want[j].unwrap_or(0);
                let mask = 1u16 << w(s) | 1 << w(s + 1);
                let next = hand_trills(&lay.trill, mask, g.ms, n / 2);
                if lay.hand(w(s)) != lay.hand(w(s + 1)) && next.iter().any(|t| t.3 > TRILL_FREE) {
                    let h = if lay.trill[0].0 <= lay.trill[1].0 {
                        0
                    } else {
                        2
                    };
                    want[s] = Some(h);
                    want[s + 1] = Some(h + 1);
                }
            }
            for j in s..t {
                let mut w = want[j].unwrap_or(lay.inner[0]);
                if t - s == 1 && quick_hand == Some(lay.hand(w)) {
                    // Over to the mirror lane on the other hand.
                    w = (n - 1 - w as usize) as u8;
                }
                if t - s == 1 && lay.keys {
                    // A hand's trill gone on too long: the other hand.
                    let h = lay.hand(w) as usize;
                    if hand_trills(&lay.trill, 1 << w, g.ms, n / 2)[h].3 > TRILL_FREE {
                        w = (n - 1 - w as usize) as u8;
                    }
                }
                let v = voice_of(&g.notes[items[j].i]);
                if let Some(l) = lay.nearest(w, g.ms, taken, v) {
                    if hide.iter().any(|&side| (taken | 1 << l) & side == side) {
                        continue;
                    }
                    taken |= 1 << l;
                    got[j] = Some(l);
                }
            }
            if lay.keys {
                let mask = out[gi]
                    .iter()
                    .enumerate()
                    .filter_map(|(i, l)| {
                        let item = (s..t).find(|&j| items[j].i == i);
                        item.map_or(*l, |j| got[j])
                    })
                    .fold(0u16, |m, l| m | 1 << l);
                lay.trill = hand_trills(&lay.trill, mask, g.ms, n / 2);
            }
            for j in s..t {
                if let Some(l) = got[j] {
                    let note = &g.notes[items[j].i];
                    lay.hit(l, g.ms, voice_of(note));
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

    fn lay(k: u8, seed: u64) -> Lay {
        Lay {
            n: k as usize,
            inner: (0..k).collect(),
            jack: 0.0,
            last: [0; MAX_LANES],
            held: [0; MAX_LANES],
            rng: SplitMix64::new(seed),
            voc: true,
            at: 0,
            fig: None,
            keys: false,
            trill: [(i64::MIN / 4, u8::MAX, u8::MAX, 0); 2],
            run: [0; MAX_LANES],
            snd: [u32::MAX; MAX_LANES],
        }
    }

    /// Splits `out` into groups of `sizes`.
    fn by_group(out: &[u8], sizes: &[usize]) -> Vec<Vec<u8>> {
        let mut at = 0;
        sizes
            .iter()
            .map(|&s| {
                let g = out[at..at + s].to_vec();
                at += s;
                g
            })
            .collect()
    }

    #[test]
    fn busy_chords_become_split_stairs_or_jumptrills() {
        let sizes = [2usize; 8];
        let (mut split, mut jumptrill) = (0, 0);
        for seed in 0..60 {
            let out = vocab(&mut lay(6, seed), &sizes);
            let gs = by_group(&out, &sizes);
            for g in &gs {
                assert!(g.iter().all(|&l| l < 6) && g[0] != g[1]);
            }
            let sorted: Vec<Vec<u8>> = gs
                .iter()
                .map(|g| {
                    let mut g = g.clone();
                    g.sort();
                    g
                })
                .collect();
            if sorted.windows(2).all(|w| {
                let d = w[1][0] as i32 - w[0][0] as i32;
                d.abs() == 1 && w[1][1] as i32 - w[0][1] as i32 == d
            }) {
                split += 1;
            }
            if sorted
                .windows(3)
                .all(|w| w[0] == w[2] && w[0].iter().all(|l| !w[1].contains(l)))
            {
                jumptrill += 1;
            }
        }
        assert!(
            split >= 10 && jumptrill >= 10,
            "split {split}, jumptrill {jumptrill}"
        );
    }

    #[test]
    fn a_chord_figure_goes_on_into_the_next_half_bar() {
        // Two chords a half bar, twice: one split stair or jumptrill of four.
        let sizes = [2usize; 2];
        let mut whole = 0;
        for seed in 0..60 {
            let mut l = lay(6, seed);
            let mut out = vocab(&mut l, &sizes);
            l.at = 1;
            out.extend(vocab(&mut l, &sizes));
            let gs: Vec<Vec<u8>> = by_group(&out, &[2; 4])
                .into_iter()
                .map(|mut g| {
                    g.sort();
                    g
                })
                .collect();
            let split = gs.windows(2).all(|w| {
                let d = w[1][0] as i32 - w[0][0] as i32;
                d.abs() == 1 && w[1][1] as i32 - w[0][1] as i32 == d
            });
            let trill = gs
                .windows(3)
                .all(|w| w[0] == w[2] && w[0].iter().all(|x| !w[1].contains(x)));
            whole += (split || trill) as usize;
        }
        // Lean chords (a quarter of new figures) need not.
        assert!(whole >= 35, "{whole}/60");
    }

    #[test]
    fn busy_singles_take_figures() {
        // Stairs, bent stairs, trills, zigzags and anchors all come out.
        let sizes = [1usize; 8];
        let mut kinds = std::collections::BTreeSet::new();
        for seed in 0..80 {
            let out = vocab(&mut lay(6, seed), &sizes);
            let steps: Vec<i32> = out.windows(2).map(|w| w[1] as i32 - w[0] as i32).collect();
            let two = {
                let mut l = out.clone();
                l.sort();
                l.dedup();
                l.len() == 2
            };
            kinds.insert(match () {
                _ if two => "trill",
                _ if steps.iter().all(|s| s.abs() == 1)
                    && steps[..3].iter().all(|&s| s == steps[0]) =>
                {
                    if steps[3] == steps[0]
                        || steps.windows(2).filter(|w| w[0] != w[1]).count() <= 1
                    {
                        "stairs"
                    } else {
                        "bent"
                    }
                }
                _ if out.iter().step_by(2).all(|&l| l == out[0]) => "anchor",
                _ => "zigzag",
            });
        }
        assert_eq!(kinds.len(), 5, "{kinds:?}");
    }

    #[test]
    fn a_keyboard_chunk_keeps_its_own_shape_unless_scattered() {
        assert!(shaped(&[1; 6], &[0, 1, 2, 3, 4, 5]));
        assert!(shaped(&[1; 6], &[2, 5, 2, 5, 2, 5]));
        assert!(shaped(&[1; 6], &[0, 2, 3, 5, 6, 6]));
        assert!(!shaped(&[1; 6], &[0, 4, 1, 6, 2, 3]));
        assert!(!shaped(&[2; 4], &[0, 1, 2, 3, 4, 5, 6, 0]));
    }

    fn run_voc(lanes: u8, seed: u64, groups: &[Group]) -> Vec<Vec<Option<u8>>> {
        let a = Arrange {
            lanes,
            pat: true,
            voc: true,
            seed,
            ..Default::default()
        };
        crate::arrange(&a, Source::Keys { lanes: 8 }, 120, groups)
    }

    #[test]
    fn voc_keeps_the_rules_and_mirrors_some_repeats() {
        let g = chart();
        let mut mirrored = 0;
        for lanes in [4, 6, 8] {
            for seed in 0..20 {
                let out = run_voc(lanes, seed, &g);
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
                let flip = |v: &Vec<Option<u8>>| -> Vec<Option<u8>> {
                    v.iter().map(|l| l.map(|l| lanes - 1 - l)).collect()
                };
                for rep in 1..4 {
                    let a = &out[rep * 16..rep * 16 + 8];
                    mirrored += (a.iter().zip(&out[..8]).all(|(x, y)| *x == flip(y))
                        && a != &out[..8]) as usize;
                }
            }
        }
        assert!(mirrored > 0);
    }

    #[test]
    fn voc_is_its_own_key() {
        let a = Arrange {
            lanes: 8,
            pat: true,
            voc: true,
            ..Default::default()
        };
        assert_eq!(a.key(), "8k+pat+voc");
        assert_eq!(
            Arrange::parse("8k+hand+voc").map(|a| a.for_part(Source::Drums).voc),
            Some(false)
        );
    }

    #[test]
    fn key_round_trips() {
        let a = Arrange {
            lanes: 8,
            pat: true,
            seed: 5,
            ..Default::default()
        };
        assert_eq!(a.key(), "8k+pat+s5");
        assert_eq!(Arrange::parse(&a.key()), Some(a.for_part(Source::Drums)));
    }
}
