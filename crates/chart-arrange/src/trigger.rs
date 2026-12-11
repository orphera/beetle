//! The 8K trigger layer (B54), step T2: for each phrase, the sound the
//! triggers follow (its "voice").
//!
//! DJMAX 8B charts play the triggers as a layer of their own: a third of the
//! note groups, mostly in stretches of eight bars or more, 43% between the
//! beats (docs/plans/2026-12-08-trigger-layer-plan.md). A charter gives the
//! triggers one sound that comes back in a steady rhythm for a bar or a
//! phrase. Here that sound is found per phrase (`PHRASE_BARS` bars): the
//! candidates are the chart's sounds (a keyboard chart's key sound, and its
//! scratch lane as a whole; a drum; a guitar or bass pitch), and the one
//! picked is in most of the phrase's bars, in about the same places each
//! bar, often enough to be a layer but not so much of the phrase that the
//! main lanes go empty, and rather between the beats than on them. A phrase with no such sound has no voice: its
//! triggers stay off.
//!
//! Nothing here places a note yet: `voices` only says what the layer would
//! follow, for the later steps (patterns, accents, main lanes) to use.

use crate::{Group, Source, BAR_SLOTS, PHRASE_BARS};
use std::collections::BTreeMap;

/// A sound the triggers can follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VoiceId {
    /// One sound: a keyboard chart's key sound, a guitar or bass pitch.
    Key(u16),
    /// A lane of the chart's own: a drum (0 HH, 1 SD, 2 BD, 3 HT, 4 LT,
    /// 5 CY), or a keyboard chart's scratch (0).
    Lane(u8),
}

/// How a sound sits in one phrase.
#[derive(Debug, Clone, PartialEq)]
pub struct Voice {
    pub id: VoiceId,
    /// The groups it sounds in, indices into the chart's groups.
    pub groups: Vec<usize>,
    /// Its groups a bar.
    pub per_bar: f64,
    /// The share of the phrase's bars it is in.
    pub cover: f64,
    /// How alike its rhythm is from bar to bar (0..1): each bar's places
    /// against those of the bar before or two before, whichever is nearer.
    pub regular: f64,
    /// The share of the phrase's groups that are this sound alone: moved to
    /// the triggers, they leave the main lanes nothing there.
    pub share: f64,
    /// The share of its hits between the beats (off the quarter notes).
    pub off: f64,
    /// All of the above in one number; the higher, the better a voice.
    pub score: f64,
}

/// One phrase and the voice its triggers follow.
#[derive(Debug, Clone, PartialEq)]
pub struct Phrase {
    pub first_bar: u32,
    pub bars: u32,
    /// The groups of the phrase (the arranged part's own), in time order.
    pub groups: Vec<usize>,
    /// `None`: no sound fits, the triggers stay off here.
    pub voice: Option<Voice>,
    /// The best candidates, best first (the voice among them), for looking
    /// at what was picked.
    pub candidates: Vec<Voice>,
}

/// A voice needs at least this score.
pub const MIN_SCORE: f64 = 0.35;
/// A voice that was the phrase before's counts this much more: a charter
/// keeps a layer going.
const KEEP: f64 = 1.25;
/// Places in a bar the rhythm is compared on: sixteenths and their
/// triplets.
const GRID: u32 = 48;
/// What a voice all on the beats counts for against one with half or more
/// of its hits between them: the triggers should ride the off-beats (43% of
/// DJMAX 8B triggers are between the beats; a kick on every beat as the
/// layer only marks time).
const ON_BEAT: f64 = 0.4;
/// Candidates kept for looking at.
const SHOWN: usize = 4;

/// How fit `per_bar` groups a bar are for a trigger layer (0..1): DJMAX 8B
/// has about three trigger groups a bar, sixteenth trills at most.
fn density(per_bar: f64) -> f64 {
    match per_bar {
        x if x < 1.5 => 0.0,
        x if x < 3.0 => (x - 1.5) / 1.5,
        x if x <= 16.0 => 1.0,
        x if x < 24.0 => (24.0 - x) / 8.0,
        _ => 0.0,
    }
}

/// How fit a voice that is `share` of the phrase's groups by itself is
/// (0..1): when it is most of them, the main lanes would have little left.
fn spare(share: f64) -> f64 {
    if share <= 0.5 {
        1.0
    } else {
        (1.0 - share) * 2.0
    }
}

/// How fit a voice with `off` of its hits between the beats is (0..1).
fn off_beat(off: f64) -> f64 {
    ON_BEAT + (1.0 - ON_BEAT) * (off / 0.5).min(1.0)
}

/// A candidate voice in one phrase: its groups, how many of them are it
/// alone, and its places in each bar of the phrase.
type Heard = (Vec<usize>, usize, Vec<Vec<u32>>);

/// The voices a note of the chart can be heard as.
fn ids(kind: Source, origin: u8, key: u16, out: &mut Vec<VoiceId>) {
    out.clear();
    match kind {
        Source::Drums => out.push(VoiceId::Lane(origin)),
        Source::Strings => out.push(VoiceId::Key(key & 0xff)),
        Source::Keys { .. } => {
            out.push(VoiceId::Key(key));
            if origin == 0 {
                out.push(VoiceId::Lane(0));
            }
        }
    }
}

/// Each phrase of the chart and the sound its triggers follow. `groups` in
/// time order; another part's groups (`mix`) are left out.
pub fn voices(kind: Source, groups: &[Group]) -> Vec<Phrase> {
    let own: Vec<usize> = (0..groups.len())
        .filter(|&i| !groups[i].borrowed() && !groups[i].notes.is_empty())
        .collect();
    let Some(&first) = own.first() else {
        return Vec::new();
    };
    let b0 = groups[first].bar;
    let last = groups[*own.last().unwrap()].bar;
    let mut by_phrase: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for &gi in &own {
        by_phrase
            .entry((groups[gi].bar - b0) / PHRASE_BARS)
            .or_default()
            .push(gi);
    }
    let count = (last - b0) / PHRASE_BARS + 1;
    let mut out = Vec::with_capacity(count as usize);
    let mut before: Option<VoiceId> = None;
    let mut found = Vec::new();
    for p in 0..count {
        let first_bar = b0 + p * PHRASE_BARS;
        let bars = PHRASE_BARS.min(last + 1 - first_bar);
        let members = by_phrase.remove(&p).unwrap_or_default();
        let mut cand: BTreeMap<VoiceId, Heard> = BTreeMap::new();
        for &gi in &members {
            let g = &groups[gi];
            let bar = (g.bar - first_bar) as usize;
            let place = (g.slot as u32 * GRID + BAR_SLOTS as u32 / 2) / BAR_SLOTS as u32;
            // Each voice of the group, and how many of its notes it is.
            let mut seen: Vec<(VoiceId, usize)> = Vec::new();
            for n in &g.notes {
                ids(kind, n.origin, n.key, &mut found);
                for &id in &found {
                    match seen.iter_mut().find(|s| s.0 == id) {
                        Some(s) => s.1 += 1,
                        None => seen.push((id, 1)),
                    }
                }
            }
            for (id, notes) in seen {
                let (gs, alone, places) = cand
                    .entry(id)
                    .or_insert_with(|| (Vec::new(), 0, vec![Vec::new(); bars as usize]));
                gs.push(gi);
                *alone += (notes == g.notes.len()) as usize;
                places[bar].push(place);
            }
        }
        let mut scored: Vec<Voice> = cand
            .into_iter()
            .map(|(id, (gs, alone, places))| {
                let used = places.iter().filter(|p| !p.is_empty()).count();
                let cover = used as f64 / bars as f64;
                let per_bar = gs.len() as f64 / bars as f64;
                let share = alone as f64 / members.len().max(1) as f64;
                let regular = regularity(&places);
                let between = places
                    .iter()
                    .flatten()
                    .filter(|&&x| x % (GRID / 4) != 0)
                    .count();
                let off = between as f64 / gs.len() as f64;
                let mut score = cover * regular * density(per_bar) * spare(share) * off_beat(off);
                if before == Some(id) {
                    score *= KEEP;
                }
                Voice {
                    id,
                    groups: gs,
                    per_bar,
                    cover,
                    regular,
                    share,
                    off,
                    score,
                }
            })
            .collect();
        scored.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
        scored.truncate(SHOWN);
        let voice = scored.first().filter(|v| v.score >= MIN_SCORE).cloned();
        before = voice.as_ref().map(|v| v.id);
        out.push(Phrase {
            first_bar,
            bars,
            groups: members,
            voice,
            candidates: scored,
        });
    }
    out
}

/// How alike a sound's places are from bar to bar (0..1): for each bar
/// after the first it is in, the likeness (shared places over all places)
/// to the bar before or the one two before, the nearer; their mean. A sound
/// in one bar only is not regular.
fn regularity(places: &[Vec<u32>]) -> f64 {
    let like = |a: &[u32], b: &[u32]| {
        if a.is_empty() || b.is_empty() {
            return 0.0;
        }
        let both = a.iter().filter(|x| b.contains(x)).count();
        let a_only = a.len() - both;
        let b_only = b.iter().filter(|x| !a.contains(x)).count();
        both as f64 / (both + a_only + b_only) as f64
    };
    let mut sum = 0.0;
    let mut n = 0;
    for (i, p) in places.iter().enumerate() {
        if p.is_empty() || places[..i].iter().all(|q| q.is_empty()) {
            continue;
        }
        let one = i.checked_sub(1).map_or(0.0, |j| like(p, &places[j]));
        let two = i.checked_sub(2).map_or(0.0, |j| like(p, &places[j]));
        sum += one.max(two);
        n += 1;
    }
    if n == 0 {
        0.0
    } else {
        sum / n as f64
    }
}

// T3: the trigger patterns, laid over the lanes the other features chose.

/// The left and right trigger lanes on 8K.
const LEFT: u8 = 0;
const RIGHT: u8 = 7;
/// Voice hits at most this many beats apart are one stream.
const STREAM_BEATS: f64 = 1.0;
/// A stream of three hits or more at most this many beats apart is a
/// trigger trill (DJMAX: sixteenths 72%, eighths 17%).
const TRILL_BEATS: f64 = 0.5;
/// Same-hand stairs: the trill's main note on the trigger's hand moves one
/// lane at a time (DJMAX: by one lane 47%, the same lane 44%), outer lane
/// first: `L+1 R+6 L+2 R+5 L+3 R+4 L+2 R+5`.
const STAIR: [usize; 4] = [0, 1, 2, 1];

/// How a trigger trill's groups are played (DJMAX 8B: trigger alone 41%,
/// with a main note on the same hand 41%, on the other hand 14%).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// The main notes stay where they were.
    Alone,
    /// One main note goes on the trigger's own hand, in stairs.
    SameHand,
    /// One main note goes on the other hand, by the middle.
    OtherHand,
    /// Both triggers on each hit (`dbl`): the voice's note on one, another
    /// note of the group on the other, and on the main lanes these (0 none,
    /// `under`).
    Both([u8; 2]),
}

/// With `dbl`: the share (percent) of slow voice streams (every step an
/// eighth or more, a lone hit on a beat) played on both triggers. DJMAX 8B
/// has 30% of its trigger groups on both triggers, 58% of them a beat or
/// less from another (steps of a beat 50%, of an eighth 34%), 48% on a beat
/// other than the bar's first; `tl` put them only on the bar's first beat
/// (11%, 92% of them there).
const BOTH: u64 = 60;

/// What an L+R run lays on the main lanes, in percent: nothing, a chord of
/// one note a hand, a single note in stairs (DJMAX 8B: runs all empty 37%,
/// all chords 18%, mixed 36%; a lone L+R empty 57%, a chord 25%, one note
/// 16%).
const UNDER_EMPTY: u64 = 45;
const UNDER_CHORD: u64 = 35;
/// The chords under L+R and how often each starts a run (DJMAX: 25 51%,
/// 16 14%, 34 13%, 36 8%, 14 7%).
const UNDER_PAIRS: [([u8; 2], u64); 5] = [
    ([2, 5], 50),
    ([1, 6], 15),
    ([3, 4], 15),
    ([3, 6], 10),
    ([1, 4], 10),
];
/// From one L+R to the next a chord stays (DJMAX 52%), goes to another
/// that mirrors itself (21%, mostly back to 25), or moves a lane (18%), in
/// percent.
const UNDER_SAME: u64 = 55;
const UNDER_MIRROR: u64 = 25;
/// The single notes' stairs.
const UNDER_STAIRS: [u8; 8] = [2, 3, 4, 5, 6, 5, 4, 3];

fn mix(h: u64, x: u64) -> u64 {
    let mut z = h ^ x.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The main lanes under each of an L+R run's `n` hits, from the run's hash.
fn under(h: u64, n: usize) -> Vec<[u8; 2]> {
    let mode = mix(h, 1) % 100;
    if mode < UNDER_EMPTY {
        return vec![[0, 0]; n];
    }
    if mode >= UNDER_EMPTY + UNDER_CHORD {
        let start = (mix(h, 2) % 8) as usize;
        return (0..n).map(|s| [UNDER_STAIRS[(start + s) % 8], 0]).collect();
    }
    let mut r = mix(h, 2) % 100;
    let mut pair = UNDER_PAIRS[0].0;
    for (p, w) in UNDER_PAIRS {
        if r < w {
            pair = p;
            break;
        }
        r -= w;
    }
    let mirrored = [[2u8, 5], [3, 4], [1, 6]];
    let mut out = Vec::with_capacity(n);
    for s in 0..n {
        if s > 0 {
            let r = mix(h, 3 + s as u64);
            match r % 100 {
                x if x < UNDER_SAME => {}
                x if x < UNDER_SAME + UNDER_MIRROR => {
                    // Mostly back to 25 (DJMAX: half the chords).
                    pair = if pair != mirrored[0] && (r >> 8) % 100 < 70 {
                        mirrored[0]
                    } else {
                        let i = mirrored.iter().position(|&m| m == pair).unwrap_or(2);
                        mirrored[(i + 1 + (r >> 16) as usize % 2) % 3]
                    };
                }
                _ => {
                    let d: i8 = if (r >> 8).is_multiple_of(2) { 1 } else { -1 };
                    let (a, b) = (pair[0] as i8 + d, pair[1] as i8 + d);
                    if (1..=3).contains(&a) && (4..=6).contains(&b) {
                        pair = [a as u8, b as u8];
                    }
                }
            }
        }
        out.push(pair);
    }
    out
}

/// Whether a slow voice stream is played on both triggers: the run's hash
/// if so.
fn both_triggers(groups: &[Group], run: &[(usize, usize)], rhythm: u64) -> Option<u64> {
    let slow = run
        .windows(2)
        .all(|w| beats(&groups[w[1].0]) - beats(&groups[w[0].0]) >= TRILL_BEATS - 1e-6);
    let first = &groups[run[0].0];
    let lone_on_beat = run.len() > 1 || first.slot.is_multiple_of(BAR_SLOTS / 4);
    if !slow || !lone_on_beat {
        return None;
    }
    let mut h = rhythm;
    for b in [first.slot as u64, run.len() as u64] {
        h = (h ^ b).wrapping_mul(0x100_0000_01b3);
    }
    ((h >> 7) % 100 < BOTH).then_some(h)
}

/// A phrase's trill style, from its voice's rhythm: a phrase whose rhythm
/// comes back is played the same way. Same-hand stairs a little more often
/// than DJMAX has them: they are the part players like.
fn style(rhythm: u64) -> Style {
    match rhythm % 100 {
        0..=49 => Style::SameHand,
        50..=84 => Style::Alone,
        _ => Style::OtherHand,
    }
}

/// The voice's places in the phrase, as one number (FNV-1a).
fn rhythm(groups: &[Group], ph: &Phrase, v: &Voice) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &gi in &v.groups {
        let g = &groups[gi];
        let place = (g.slot as u32 * GRID + BAR_SLOTS as u32 / 2) / BAR_SLOTS as u32;
        for b in [g.bar - ph.first_bar, place] {
            for byte in b.to_le_bytes() {
                h = (h ^ byte as u64).wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    h
}

/// Where a group is, in beats (four to a bar).
fn beats(g: &Group) -> f64 {
    g.bar as f64 * 4.0 + g.slot as f64 * 4.0 / BAR_SLOTS as f64
}

fn other(side: u8) -> u8 {
    if side == LEFT {
        RIGHT
    } else {
        LEFT
    }
}

/// A trigger's hand's main lanes, outer first.
fn hand(side: u8) -> [u8; 3] {
    if side == LEFT {
        [1, 2, 3]
    } else {
        [6, 5, 4]
    }
}

/// The lanes the group's notes other than `but` are on.
fn used(lanes: &[Option<u8>], but: usize) -> u16 {
    lanes
        .iter()
        .enumerate()
        .filter(|&(k, _)| k != but)
        .filter_map(|(_, l)| *l)
        .fold(0, |m, l| m | 1 << l)
}

/// Note `k` to a free main lane, the nearest to `toward` first; with none
/// free it leaves the lanes and plays by itself.
fn move_in(lanes: &mut [Option<u8>], k: usize, toward: u8) {
    let busy = used(lanes, k);
    lanes[k] = (1..=6u8)
        .filter(|&l| busy & 1 << l == 0)
        .min_by_key(|&l| ((l as i32 - toward as i32).abs(), l));
}

/// Lays the trigger layer (`tl`) over an 8K arrangement's `lanes`: in each
/// phrase with a voice (`voices`), the voice's notes go to the triggers and
/// the other notes leave them.
///
/// - Voice hits within `STREAM_BEATS` of each other are a stream. Three or
///   more within `TRILL_BEATS` are a trigger trill, side to side, played by
///   the phrase's `Style`. A slower stream whose gaps other groups of the
///   phrase can fill (`fill`) is filled into a trill of `FILL_MIN` hits or
///   more; otherwise it goes in pairs, `L L R R`.
/// - A voice hit on a bar's first beat with another note there is both
///   triggers together: that note takes the other side.
/// - Each stream starts on the side the last trigger was not on.
///
/// Phrases with no voice keep no trigger: their notes on the outer lanes
/// move in (or, with no lane free, play by themselves).
pub fn lay(kind: Source, groups: &[Group], lanes: &mut [Vec<Option<u8>>]) {
    let phrases = voices(kind, groups);
    for ph in &phrases {
        for &gi in &ph.groups {
            for k in 0..lanes[gi].len() {
                match lanes[gi][k] {
                    Some(LEFT) => move_in(&mut lanes[gi], k, 1),
                    Some(RIGHT) => move_in(&mut lanes[gi], k, 6),
                    _ => {}
                }
            }
        }
    }
    walk(kind, groups, &phrases, false, |gi, k, side, trill| {
        place(&groups[gi], &mut lanes[gi], k, side, trill)
    });
    lend_to_runs(groups, lanes);
}

/// The trigger layer decided before the main lanes are (B54 T4, with
/// `voc`): for each group, the lane of each note the layer takes (the
/// voice's note on its trigger, and the note that goes with it: the other
/// trigger on a bar's first beat, the stair or other-hand lane in a trill),
/// `None` for the notes left to the main-lane arrangement. Laid after the
/// layer (`lay`) the trigger notes pull notes out of the main lanes' figures
/// and scatter them (B55 M3: scattered streams 12% of main groups on IIDX
/// `pat+voc`, 23% with `tl`).
///
/// `both` (`dbl`): some slow streams are played on both triggers
/// (`Style::Both`).
pub fn plan(kind: Source, groups: &[Group], both: bool) -> Vec<Vec<Option<u8>>> {
    let phrases = voices(kind, groups);
    let mut fixed: Vec<Vec<Option<u8>>> =
        groups.iter().map(|g| vec![None; g.notes.len()]).collect();
    let keys = matches!(kind, Source::Keys { .. });
    let mut accents = Vec::new();
    walk(kind, groups, &phrases, both, |gi, k, side, trill| {
        plan_one(&groups[gi], &mut fixed[gi], k, side, trill);
        if keys && groups[gi].slot == 0 && !matches!(trill, Some((Style::Both(_), _))) {
            accents.push((gi, other(side)));
        }
    });
    if keys {
        unjack_accents(groups, &mut fixed, &accents);
    }
    fixed
}

/// A keyboard chart's bar-start accents (`plan_one`: the voice's partner on
/// the other trigger) where that trigger plays another sound an eighth or
/// less before or after go back to the main lanes: the accent made jacks of
/// two sounds on the triggers, 31.8 a thousand notes on IIDX `pat` against
/// 10.9 on the originals' own scratch (2026-12-11).
fn unjack_accents(groups: &[Group], fixed: &mut [Vec<Option<u8>>], accents: &[(usize, u8)]) {
    // Each trigger's hits: when, and the sound.
    let hits = |fixed: &[Vec<Option<u8>>], side: u8| -> Vec<(usize, f64, u16)> {
        let mut out = Vec::new();
        for (gi, ls) in fixed.iter().enumerate() {
            for (k, l) in ls.iter().enumerate() {
                if *l == Some(side) {
                    out.push((gi, beats(&groups[gi]), groups[gi].notes[k].key));
                }
            }
        }
        out
    };
    let by_side = [hits(fixed, LEFT), hits(fixed, RIGHT)];
    for &(gi, side) in accents {
        let Some(q) = fixed[gi].iter().position(|&l| l == Some(side)) else {
            continue;
        };
        let (t, key) = (beats(&groups[gi]), groups[gi].notes[q].key);
        let near = by_side[(side == RIGHT) as usize]
            .iter()
            .any(|&(g, b, k)| g != gi && (b - t).abs() <= TRILL_BEATS + 1e-6 && k != key);
        if near {
            fixed[gi][q] = None;
        }
    }
}

/// The notes each group `plan` with `both` puts on both triggers wants (two
/// triggers and the main lanes under them), 0 for the others: `dbl` gives
/// the groups that have fewer the notes they lack.
pub(crate) fn both_hits(kind: Source, groups: &[Group]) -> Vec<u8> {
    let mut out = vec![0; groups.len()];
    walk(
        kind,
        groups,
        &voices(kind, groups),
        true,
        |gi, _, _, trill| {
            if let Some((Style::Both(u), _)) = trill {
                out[gi] = 2 + u.iter().filter(|&&l| l != 0).count() as u8;
            }
        },
    );
    out
}

/// `place` for a plan: note `k` to the trigger `side`, and its partner (on
/// the side's hand by pitch: the lowest note for the left, the highest for
/// the right) where `place` would put it.
fn plan_one(
    g: &Group,
    fixed: &mut [Option<u8>],
    k: usize,
    side: u8,
    trill: Option<(Style, usize)>,
) {
    fixed[k] = Some(side);
    let pitch = |q: usize| g.notes[q].origin as i32 * if side == LEFT { -1 } else { 1 };
    let Some(p) = (0..fixed.len())
        .filter(|&q| fixed[q].is_none())
        .max_by_key(|&q| (pitch(q), std::cmp::Reverse(q)))
    else {
        return;
    };
    if let Some((Style::Both(u), _)) = trill {
        fixed[p] = Some(other(side));
        // The main lanes under it, low lane to the lowest note.
        for l in u.into_iter().filter(|&l| l != 0) {
            let Some(q) = (0..fixed.len())
                .filter(|&q| fixed[q].is_none())
                .min_by_key(|&q| (g.notes[q].origin, q))
            else {
                return;
            };
            fixed[q] = Some(l);
        }
        return;
    }
    fixed[p] = if g.slot == 0 {
        Some(other(side))
    } else {
        match trill {
            Some((Style::SameHand, n)) => Some(hand(side)[STAIR[n % STAIR.len()]]),
            Some((Style::OtherHand, n)) => Some(hand(other(side))[2 - n % 2]),
            _ => None,
        }
    };
}

/// Walks the phrases' voice hits in time: for each, its group, the voice's
/// note there, its trigger side and (in a trill) the trill's style and how
/// many hits this side has had in it.
///
/// - Voice hits within `STREAM_BEATS` of each other are a stream. Three or
///   more within `TRILL_BEATS` are a trigger trill. A slower stream whose
///   gaps other groups of the phrase can fill (`fill`) is filled into a
///   trill of `FILL_MIN` hits or more; otherwise it goes in pairs, `L L R R`.
/// - Each stream starts on the side the last trigger was not on.
/// - With `both`, some slow streams go on both triggers (`both_triggers`).
fn walk(
    kind: Source,
    groups: &[Group],
    phrases: &[Phrase],
    both: bool,
    mut put: impl FnMut(usize, usize, u8, Option<(Style, usize)>),
) {
    let mut found = Vec::new();
    let mut last = RIGHT;
    for ph in phrases {
        let Some(v) = &ph.voice else { continue };
        let rh = rhythm(groups, ph, v);
        let st = style(rh);
        // Each hit's group and the voice's note in it.
        let hits: Vec<(usize, usize)> = v
            .groups
            .iter()
            .filter_map(|&gi| {
                let k = groups[gi].notes.iter().position(|n| {
                    ids(kind, n.origin, n.key, &mut found);
                    found.contains(&v.id)
                })?;
                Some((gi, k))
            })
            .collect();
        let mut i = 0;
        while i < hits.len() {
            let mut j = i;
            while j + 1 < hits.len()
                && beats(&groups[hits[j + 1].0]) - beats(&groups[hits[j].0]) <= STREAM_BEATS + 1e-6
            {
                j += 1;
            }
            let quick = |run: &[(usize, usize)]| {
                run.len() >= 3
                    && run.windows(2).all(|w| {
                        beats(&groups[w[1].0]) - beats(&groups[w[0].0]) <= TRILL_BEATS + 1e-6
                    })
            };
            let filled;
            let mut run = &hits[i..=j];
            if !quick(run) {
                if let Some(f) = fill(groups, &ph.groups, run).filter(|f| f.len() >= FILL_MIN) {
                    filled = f;
                    run = &filled;
                }
            }
            let trill = quick(run);
            if let Some(h) = both
                .then(|| both_triggers(groups, run, rh))
                .flatten()
                .filter(|_| !trill)
            {
                for ((s, &(gi, k)), u) in run.iter().enumerate().zip(under(h, run.len())) {
                    let side = other(last);
                    put(gi, k, side, Some((Style::Both(u), s)));
                    last = side;
                }
                i = j + 1;
                continue;
            }
            let mut steps = [0usize; 2];
            for (s, &(gi, k)) in run.iter().enumerate() {
                let side = if trill || s % 2 == 0 {
                    other(last)
                } else {
                    last
                };
                let n = &mut steps[(side == RIGHT) as usize];
                put(gi, k, side, if trill { Some((st, *n)) } else { None });
                *n += 1;
                last = side;
            }
            i = j + 1;
        }
    }
}

/// Two groups this close (beats) are a sixteenth apart or less.
const QUICK_BEATS: f64 = 0.27;

/// With `voc` (B55): a main note on the lane the group just before hit, a
/// sixteenth or less before, moves to the nearest lane of its hand that
/// neither that group nor the one just after uses; with none it stays. The
/// layer's moves (`move_in`, the stairs of `place`) made such jacks: 2.7 a
/// hundred main groups on IIDX `pat+tl`, against 1.6 on DJMAX 8B and 0.3 on
/// `pat` (B55 M2).
pub fn unjack(groups: &[Group], lanes: &mut [Vec<Option<u8>>]) {
    let own: Vec<usize> = (0..lanes.len())
        .filter(|&i| lanes[i].iter().any(|l| l.is_some()))
        .collect();
    let quick = |a: usize, b: usize| beats(&groups[b]) - beats(&groups[a]) <= QUICK_BEATS + 1e-6;
    for w in 1..own.len() {
        let (a, b) = (own[w - 1], own[w]);
        if !quick(a, b) {
            continue;
        }
        let before = used(&lanes[a], usize::MAX);
        let after = own
            .get(w + 1)
            .filter(|&&c| quick(b, c))
            .map_or(0, |&c| used(&lanes[c], usize::MAX));
        for k in 0..lanes[b].len() {
            let Some(l) = lanes[b][k] else { continue };
            if l == LEFT || l == RIGHT || before & 1 << l == 0 {
                continue;
            }
            let busy = used(&lanes[b], k) | before | after;
            let mine = if l <= 3 { hand(LEFT) } else { hand(RIGHT) };
            if let Some(x) = mine
                .iter()
                .copied()
                .filter(|&x| busy & 1 << x == 0)
                .min_by_key(|&x| ((x as i32 - l as i32).abs(), x))
            {
                lanes[b][k] = Some(x);
            }
        }
    }
}

/// A two-hand run has at least this many groups.
const RUN_MIN: usize = 6;

/// The hand a group's notes on the main lanes are all on: `Some(LEFT)` for
/// lanes 1-3, `Some(RIGHT)` for 4-6; `None` with no main note, both hands,
/// or a trigger already.
fn one_hand(lanes: &[Option<u8>]) -> Option<u8> {
    let on: Vec<u8> = lanes.iter().flatten().copied().collect();
    if on.is_empty() || on.iter().any(|&l| l == LEFT || l == RIGHT) {
        return None;
    }
    if on.iter().all(|&l| l <= 3) {
        Some(LEFT)
    } else if on.iter().all(|&l| l >= 4) {
        Some(RIGHT)
    } else {
        None
    }
}

/// Two-hand runs get triggers on the hand that plays (DJMAX 8B: 60% of
/// rolls and fills of six groups or more, each at most half a beat after
/// the last, with the hand changing every group, carry triggers, and 79% of
/// those are on the hand playing that group: `R+5 L+2 R+5 L+2`). In such a
/// run each group with two notes or more on its hand lends the one on the
/// outermost lane to that hand's trigger. A group with one note keeps it:
/// a trigger needs a note of its own (not yet: B54 T3).
pub(crate) fn lend_to_runs(groups: &[Group], lanes: &mut [Vec<Option<u8>>]) {
    let own: Vec<usize> = (0..groups.len())
        .filter(|&i| !groups[i].borrowed() && lanes[i].iter().any(|l| l.is_some()))
        .collect();
    let mut i = 0;
    while i < own.len() {
        let mut j = i;
        while j + 1 < own.len() {
            let (a, b) = (own[j], own[j + 1]);
            let (ha, hb) = (one_hand(&lanes[a]), one_hand(&lanes[b]));
            if ha.is_none()
                || hb.is_none()
                || ha == hb
                || beats(&groups[b]) - beats(&groups[a]) > TRILL_BEATS + 1e-6
            {
                break;
            }
            j += 1;
        }
        if j + 1 - i >= RUN_MIN {
            for &gi in &own[i..=j] {
                let side = one_hand(&lanes[gi]).unwrap();
                let l = &mut lanes[gi];
                if l.iter().flatten().count() < 2 {
                    continue;
                }
                let outer = |x: u8| if side == LEFT { x } else { 7 - x };
                if let Some(k) = (0..l.len())
                    .filter(|&k| l[k].is_some())
                    .min_by_key(|&k| (outer(l[k].unwrap()), k))
                {
                    l[k] = Some(side);
                }
            }
        }
        i = j + 1;
    }
}

/// A filled trill has at least this many hits.
const FILL_MIN: usize = 4;

/// A voice stream too slow for a trill, filled into one: between two voice
/// hits more than `TRILL_BEATS` apart, groups of the phrase in between (the
/// latest that is within `TRILL_BEATS` of the last, again and again) lend a
/// note each, so every step is a trill's. `None` when a gap cannot be filled
/// so. The note lent is the group's right-most in its own chart (the
/// highest pitch, or the drum furthest right).
fn fill(groups: &[Group], phrase: &[usize], run: &[(usize, usize)]) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![run[0]];
    for w in run.windows(2) {
        let (a, b) = (w[0].0, w[1].0);
        let mut at = a;
        while beats(&groups[b]) - beats(&groups[at]) > TRILL_BEATS + 1e-6 {
            let from = phrase.partition_point(|&g| g <= at);
            let next = phrase[from..]
                .iter()
                .take_while(|&&g| {
                    g < b && beats(&groups[g]) - beats(&groups[at]) <= TRILL_BEATS + 1e-6
                })
                .last()
                .copied()?;
            let k =
                (0..groups[next].notes.len()).max_by_key(|&k| (groups[next].notes[k].origin, k))?;
            out.push((next, k));
            at = next;
        }
        out.push(w[1]);
    }
    Some(out)
}

/// Puts note `k` (the voice's) of group `g` on the trigger `side`; `trill`
/// its trill's style and how many hits this side has had in it.
fn place(g: &Group, lanes: &mut [Option<u8>], k: usize, side: u8, trill: Option<(Style, usize)>) {
    lanes[k] = Some(side);
    // The main note that goes with it: one on the trigger's hand if any.
    let mine = hand(side);
    let partner = (0..lanes.len()).filter(|&q| q != k).max_by_key(|&q| {
        (
            lanes[q].is_some_and(|l| mine.contains(&l)),
            lanes[q].is_some(),
            std::cmp::Reverse(q),
        )
    });
    let Some(p) = partner else { return };
    if g.slot == 0 || matches!(trill, Some((Style::Both(_), _))) {
        lanes[p] = Some(other(side));
        return;
    }
    let target = match trill {
        Some((Style::SameHand, n)) => mine[STAIR[n % STAIR.len()]],
        Some((Style::OtherHand, n)) => hand(other(side))[2 - n % 2],
        _ => return,
    };
    if lanes[p] != Some(target) {
        if let Some(q) = (0..lanes.len()).find(|&q| q != p && lanes[q] == Some(target)) {
            lanes[q] = lanes[p];
            if lanes[q].is_none() {
                move_in(lanes, q, hand(other(side))[1]);
            }
        }
        lanes[p] = Some(target);
    }
    // The trigger hidden under all three keys of its hand: one goes to the
    // other hand.
    let busy = used(lanes, usize::MAX);
    if crate::hides(8, busy, 0) {
        if let Some(q) = (0..lanes.len())
            .find(|&q| q != p && q != k && lanes[q].is_some_and(|l| mine.contains(&l)))
        {
            move_in(lanes, q, hand(other(side))[2]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Note;

    fn note(origin: u8, key: u16) -> Note {
        Note {
            origin,
            key,
            ticks: 0,
            hold_ms: 0,
            from: None,
        }
    }

    /// Groups from (bar, sixteenth, notes), one bar a second.
    fn chart(notes: &[(u32, u16, Vec<Note>)]) -> Vec<Group> {
        notes
            .iter()
            .map(|(bar, s, ns)| Group {
                ms: *bar as i64 * 1000 + *s as i64 * 1000 / 16,
                bar: *bar,
                slot: *s * BAR_SLOTS / 16,
                accent: 0,
                notes: ns.clone(),
            })
            .collect()
    }

    #[test]
    fn a_steady_sound_is_the_voice_and_a_wandering_melody_is_not() {
        // Eight bars: key 9 on every off-beat eighth, a melody of new keys
        // that moves around each bar.
        let mut n = Vec::new();
        for bar in 0..8u32 {
            for s in 0..16u16 {
                let mut ns = Vec::new();
                if s % 4 == 2 {
                    ns.push(note(3, 9));
                }
                if (s as u32 + bar).is_multiple_of(3) {
                    ns.push(note(5, 100 + (bar * 16 + s as u32) as u16));
                }
                if !ns.is_empty() {
                    n.push((bar, s, ns));
                }
            }
        }
        let p = voices(Source::Keys { lanes: 8 }, &chart(&n));
        assert_eq!(p.len(), 2);
        for ph in &p {
            let v = ph.voice.as_ref().expect("a voice");
            assert_eq!(v.id, VoiceId::Key(9));
            assert_eq!(v.per_bar, 4.0);
            assert_eq!(v.cover, 1.0);
            assert_eq!(v.regular, 1.0);
        }
    }

    #[test]
    fn a_phrase_with_only_scattered_sounds_has_no_voice() {
        // Every note a new key: nothing comes back.
        let n: Vec<_> = (0..4u32)
            .flat_map(|bar| {
                (0..8u16).map(move |s| (bar, s * 2, vec![note(2, (bar * 8 + s as u32) as u16)]))
            })
            .collect();
        let p = voices(Source::Keys { lanes: 8 }, &chart(&n));
        assert_eq!(p.len(), 1);
        assert!(p[0].voice.is_none());
    }

    #[test]
    fn a_sound_in_nearly_every_group_leaves_the_main_lanes_something() {
        // One key in every group: moving it all to the triggers would empty
        // the main lanes, so it scores low.
        let n: Vec<_> = (0..4u32)
            .flat_map(|bar| (0..8u16).map(move |s| (bar, s * 2, vec![note(1, 7)])))
            .collect();
        let p = voices(Source::Keys { lanes: 8 }, &chart(&n));
        assert!(p[0].voice.is_none());
        assert_eq!(p[0].candidates[0].share, 1.0);
    }

    #[test]
    fn a_drum_chart_hears_its_hi_hat() {
        // Hi-hat eighths, kick on 1 and 3, snare on 2 and 4.
        let mut n = Vec::new();
        for bar in 0..4u32 {
            for s in (0..16u16).step_by(2) {
                let mut ns = vec![note(0, 42)];
                if s % 8 == 0 {
                    ns.push(note(2, 36));
                }
                if s % 8 == 4 {
                    ns.push(note(1, 38));
                }
                n.push((bar, s, ns));
            }
        }
        let p = voices(Source::Drums, &chart(&n));
        // The hi-hat is in every group, alone in half of them: the kick and
        // snare stay on the main lanes.
        let v = p[0].voice.as_ref().expect("a voice");
        assert_eq!(v.id, VoiceId::Lane(0));
        assert_eq!(v.per_bar, 8.0);
        assert_eq!(v.share, 0.5);
    }

    #[test]
    fn an_off_beat_sound_beats_a_kick_on_every_beat() {
        // A kick on the beats and a hat on the off-beat eighths, as steady
        // and as many: the hat is the voice.
        let mut n = Vec::new();
        for bar in 0..4u32 {
            for s in (0..16u16).step_by(2) {
                let ns = if s % 4 == 0 {
                    vec![note(2, 1)]
                } else {
                    vec![note(0, 2)]
                };
                n.push((bar, s, ns));
            }
        }
        let p = voices(Source::Keys { lanes: 8 }, &chart(&n));
        let v = p[0].voice.as_ref().expect("a voice");
        assert_eq!(v.id, VoiceId::Key(2));
        assert_eq!(v.off, 1.0);
        let kick = p[0]
            .candidates
            .iter()
            .find(|c| c.id == VoiceId::Key(1))
            .unwrap();
        assert_eq!(kick.off, 0.0);
        assert!(kick.score < v.score);
        // With the kick alone, it still makes a layer.
        let only: Vec<_> = n.into_iter().filter(|x| x.1 % 4 == 0).collect();
        let p = voices(Source::Keys { lanes: 8 }, &chart(&only));
        assert_eq!(
            p[0].voice.as_ref().map(|v| v.id),
            None,
            "a kick alone in every group leaves the main lanes nothing"
        );
    }

    #[test]
    fn a_layer_keeps_its_sound_from_phrase_to_phrase() {
        // Two sounds just as steady; the one picked first stays.
        let mut n = Vec::new();
        for bar in 0..8u32 {
            for s in 0..16u16 {
                let mut ns = Vec::new();
                if s % 4 == 1 {
                    ns.push(note(2, 5));
                }
                if s % 4 == 3 {
                    ns.push(note(4, 6));
                }
                if s % 2 == 0 {
                    ns.push(note(6, 50 + s));
                }
                if !ns.is_empty() {
                    n.push((bar, s, ns));
                }
            }
        }
        let p = voices(Source::Keys { lanes: 8 }, &chart(&n));
        let a = p[0].voice.as_ref().unwrap().id;
        assert_eq!(p[1].voice.as_ref().unwrap().id, a);
    }

    /// Eight bars: key 9 on the off-beat sixteenths (a trill's rhythm), a
    /// melody note with each and on the beats.
    fn trill_chart() -> Vec<Group> {
        let mut n = Vec::new();
        for bar in 0..8u32 {
            for s in 0..16u16 {
                let mut ns = Vec::new();
                if s % 2 == 1 {
                    ns.push(note(3, 9));
                }
                ns.push(note(5, 100 + s));
                n.push((bar, s, ns));
            }
        }
        chart(&n)
    }

    /// Lanes as a plain arrangement might give: the melody across the main
    /// lanes, key 9 on lane 4, the bar's first group on the left trigger.
    fn base(groups: &[Group]) -> Vec<Vec<Option<u8>>> {
        groups
            .iter()
            .map(|g| {
                g.notes
                    .iter()
                    .map(|n| match n.key {
                        9 => Some(4),
                        _ if g.slot == 0 => Some(0),
                        k => Some(1 + (k % 3) as u8),
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_sixteenth_voice_becomes_a_trigger_trill() {
        let groups = trill_chart();
        let mut lanes = base(&groups);
        lay(Source::Keys { lanes: 8 }, &groups, &mut lanes);
        let mut sides = Vec::new();
        for (g, l) in groups.iter().zip(&lanes) {
            // No two notes on one lane.
            let on: Vec<u8> = l.iter().flatten().copied().collect();
            let mut d = on.clone();
            d.sort_unstable();
            d.dedup();
            assert_eq!(d.len(), on.len(), "{l:?}");
            for (n, lane) in g.notes.iter().zip(l) {
                if n.key == 9 {
                    assert!(matches!(lane, Some(0) | Some(7)), "the voice on a trigger");
                    sides.push(lane.unwrap());
                } else {
                    // The melody keeps off the triggers.
                    assert!(lane.is_some_and(|x| (1..=6).contains(&x)), "{l:?}");
                }
            }
        }
        // Side to side within each bar's trill.
        for w in sides.chunks(8) {
            assert!(w.windows(2).all(|p| p[0] != p[1]), "{w:?}");
        }
        // The same rhythm in both phrases: the same style, the same lanes.
        assert_eq!(lanes[..64], lanes[64..]);
    }

    #[test]
    fn same_hand_stairs_go_with_the_trigger() {
        let groups = trill_chart();
        let mut lanes = base(&groups);
        // Every trill step's main note on the trigger's hand, in stairs.
        let mut pairs = Vec::new();
        for (gi, g) in groups.iter().enumerate() {
            if g.notes.len() == 2 {
                let mut l = lanes[gi].clone();
                place(
                    g,
                    &mut l,
                    0,
                    if pairs.len() % 2 == 0 { LEFT } else { RIGHT },
                    Some((Style::SameHand, pairs.len() / 2)),
                );
                pairs.push((l[0].unwrap(), l[1].unwrap()));
                lanes[gi] = l;
            }
            if pairs.len() == 8 {
                break;
            }
        }
        assert_eq!(
            pairs,
            vec![
                (0, 1),
                (7, 6),
                (0, 2),
                (7, 5),
                (0, 3),
                (7, 4),
                (0, 2),
                (7, 5)
            ]
        );
    }

    #[test]
    fn a_phrase_without_a_voice_has_no_triggers() {
        // Scattered keys: no voice; the base's outer notes move in.
        let n: Vec<_> = (0..4u32)
            .flat_map(|bar| {
                (0..8u16).map(move |s| (bar, s * 2, vec![note(2, (bar * 8 + s as u32) as u16)]))
            })
            .collect();
        let groups = chart(&n);
        let mut lanes: Vec<Vec<Option<u8>>> = groups.iter().map(|_| vec![Some(7)]).collect();
        lay(Source::Keys { lanes: 8 }, &groups, &mut lanes);
        assert!(lanes
            .iter()
            .flatten()
            .all(|l| l.is_some_and(|x| (1..=6).contains(&x))));
    }

    #[test]
    fn slow_voices_go_in_pairs_and_bars_open_on_both_triggers() {
        // Key 9 on the off-beat eighths (a beat apart: pairs), with a melody
        // note on each beat; the bar's first beat has the melody and key 9.
        let mut n = Vec::new();
        for bar in 0..4u32 {
            for s in (0..16u16).step_by(2) {
                let mut ns = vec![note(5, 100 + s)];
                if s % 4 == 2 || s == 0 {
                    ns.push(note(3, 9));
                }
                n.push((bar, s, ns));
            }
        }
        let groups = chart(&n);
        let mut lanes = base(&groups);
        lay(Source::Keys { lanes: 8 }, &groups, &mut lanes);
        let first = &lanes[0];
        let mut both: Vec<u8> = first.iter().flatten().copied().collect();
        both.sort_unstable();
        assert_eq!(both, vec![0, 7], "both triggers on the bar's first beat");
    }

    #[test]
    fn a_slow_voice_is_filled_into_a_trill_by_the_notes_between() {
        // Key 9 on the off-beat eighths (a beat apart), a melody note on
        // every beat between: the melody fills the gaps, an eighth trill.
        let mut n = Vec::new();
        for bar in 0..4u32 {
            for s in (0..16u16).step_by(2) {
                let ns = if s % 4 == 2 {
                    vec![note(3, 9)]
                } else {
                    vec![note(5, 100 + s), note(1, 200 + s)]
                };
                n.push((bar, s, ns));
            }
        }
        let groups = chart(&n);
        let mut lanes = base(&groups);
        lay(Source::Keys { lanes: 8 }, &groups, &mut lanes);
        // One trigger in every group but a bar's first (both triggers), side
        // to side.
        for bar in lanes.chunks(8) {
            let sides: Vec<u8> = bar[1..]
                .iter()
                .map(|l| {
                    let t: Vec<u8> = l
                        .iter()
                        .flatten()
                        .copied()
                        .filter(|&x| x == 0 || x == 7)
                        .collect();
                    assert_eq!(t.len(), 1, "{l:?}");
                    t[0]
                })
                .collect();
            assert!(sides.windows(2).all(|p| p[0] != p[1]), "{sides:?}");
        }
        // The lent note is the right-most of its group (origin 5); the other
        // stays on a main lane.
        for (g, l) in groups.iter().zip(&lanes) {
            if g.notes.len() == 2 && g.slot != 0 {
                assert!(matches!(l[0], Some(0) | Some(7)));
                assert!(l[1].is_some_and(|x| (1..=6).contains(&x)));
            }
        }
    }

    #[test]
    fn a_gap_with_nothing_to_fill_it_stays_in_pairs() {
        // Key 9 alone on the off-beat eighths, a beat apart: nothing between.
        let mut n = Vec::new();
        for bar in 0..4u32 {
            for s in (2..16u16).step_by(4) {
                n.push((bar, s, vec![note(3, 9)]));
            }
            n.push((bar, 0, vec![note(5, 50 + bar as u16)]));
        }
        n.sort_by_key(|x| (x.0, x.1));
        let groups = chart(&n);
        let p = voices(Source::Keys { lanes: 8 }, &groups);
        assert!(p[0].voice.is_some());
        let run: Vec<(usize, usize)> = (0..groups.len())
            .filter(|&i| groups[i].slot != 0)
            .map(|i| (i, 0))
            .collect();
        assert_eq!(fill(&groups, &p[0].groups, &run[..4]), None);
    }

    /// Sixteenths from the start of bar 0, two notes each.
    fn sixteenths(count: u16) -> Vec<Group> {
        let n: Vec<_> = (0..count)
            .map(|s| (0u32, s, vec![note(1, 10 + s), note(2, 50 + s)]))
            .collect();
        chart(&n)
    }

    #[test]
    fn a_two_hand_run_lends_its_outer_notes_to_the_playing_hands_trigger() {
        let groups = sixteenths(8);
        let mut lanes: Vec<Vec<Option<u8>>> = (0..8)
            .map(|i| {
                if i % 2 == 0 {
                    vec![Some(2), Some(1)]
                } else {
                    vec![Some(5), Some(6)]
                }
            })
            .collect();
        lend_to_runs(&groups, &mut lanes);
        for (i, l) in lanes.iter().enumerate() {
            if i % 2 == 0 {
                assert_eq!(l, &vec![Some(2), Some(0)]);
            } else {
                assert_eq!(l, &vec![Some(5), Some(7)]);
            }
        }
    }

    #[test]
    fn short_runs_one_hand_runs_and_single_notes_lend_nothing() {
        // Five groups: too short.
        let groups = sixteenths(5);
        let mut lanes: Vec<Vec<Option<u8>>> = (0..5)
            .map(|i| {
                if i % 2 == 0 {
                    vec![Some(2), Some(1)]
                } else {
                    vec![Some(5), Some(6)]
                }
            })
            .collect();
        let before = lanes.clone();
        lend_to_runs(&groups, &mut lanes);
        assert_eq!(lanes, before);
        // Eight groups on one hand: no hand changes.
        let groups = sixteenths(8);
        let mut lanes: Vec<Vec<Option<u8>>> = (0..8).map(|_| vec![Some(2), Some(1)]).collect();
        let before = lanes.clone();
        lend_to_runs(&groups, &mut lanes);
        assert_eq!(lanes, before);
        // A two-hand run of single notes (the second note off the lanes).
        let mut lanes: Vec<Vec<Option<u8>>> = (0..8)
            .map(|i| {
                if i % 2 == 0 {
                    vec![Some(2), None]
                } else {
                    vec![Some(5), None]
                }
            })
            .collect();
        let before = lanes.clone();
        lend_to_runs(&groups, &mut lanes);
        assert_eq!(lanes, before);
    }

    #[test]
    fn the_layer_is_a_feature_of_8k_only() {
        let a = crate::Arrange::parse("8k+pat+tl").unwrap();
        assert_eq!(a.for_part(Source::Keys { lanes: 8 }).key(), "8k+pat+tl");
        let a = crate::Arrange::parse("6k+pat+tl").unwrap();
        assert_eq!(a.for_part(Source::Keys { lanes: 8 }).key(), "6k+pat");
        // Without it the arrangement is as before.
        let groups = trill_chart();
        let plain = crate::arrange(
            &crate::Arrange::parse("8k+pat").unwrap(),
            Source::Keys { lanes: 8 },
            120,
            &groups,
        );
        let layered = crate::arrange(
            &crate::Arrange::parse("8k+pat+tl").unwrap(),
            Source::Keys { lanes: 8 },
            120,
            &groups,
        );
        assert_ne!(plain, layered);
        let mut again = plain.clone();
        lay(Source::Keys { lanes: 8 }, &groups, &mut again);
        assert_eq!(again, layered);
    }

    #[test]
    fn with_dbl_slow_streams_go_on_both_triggers() {
        // A voice (key 9) on the off-beat eighths, a beat apart, with a note
        // beside it; each phrase leaves out a different hit, so the phrases'
        // rhythms differ.
        let mut rows = Vec::new();
        for bar in 0..40u32 {
            for (b, s) in [2u16, 6, 10, 14].into_iter().enumerate() {
                if bar % PHRASE_BARS == 1 && b == (bar / PHRASE_BARS) as usize % 4 {
                    continue;
                }
                rows.push((bar, s, vec![note((bar % 6) as u8 + 1, 1), note(0, 9)]));
            }
        }
        let groups = chart(&rows);
        let kind = Source::Keys { lanes: 8 };
        let both = both_hits(kind, &groups);
        assert!(both.iter().any(|&b| b > 0) && !both.iter().all(|&b| b > 0));
        let lr = |f: &[Option<u8>]| f.contains(&Some(LEFT)) && f.contains(&Some(RIGHT));
        for ((g, f), &b) in groups.iter().zip(plan(kind, &groups, true)).zip(&both) {
            assert_eq!(lr(&f), b > 0, "{f:?}");
            if b > 0 {
                let k = g.notes.iter().position(|n| n.key == 9).unwrap();
                assert!(matches!(f[k], Some(LEFT | RIGHT)));
            }
        }
        // Without it no L+R off the bar's first beat.
        assert!(plan(kind, &groups, false).iter().all(|f| !lr(f)));
    }

    #[test]
    fn the_plan_takes_the_same_notes_the_layer_does() {
        // The plan puts the voice on the triggers where the layer would, and
        // fixes nothing else on the outer lanes.
        let groups = trill_chart();
        let mut lanes = base(&groups);
        lay(Source::Keys { lanes: 8 }, &groups, &mut lanes);
        let fixed = plan(Source::Keys { lanes: 8 }, &groups, false);
        for ((g, l), f) in groups.iter().zip(&lanes).zip(&fixed) {
            for (k, n) in g.notes.iter().enumerate() {
                if n.key == 9 {
                    assert_eq!(f[k], l[k], "the voice's trigger");
                } else {
                    assert!(
                        f[k].is_none_or(|x| (1..=6).contains(&x)) || g.slot == 0,
                        "{f:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn with_voc_the_main_lanes_are_laid_around_the_plan() {
        let groups = trill_chart();
        let a = crate::Arrange::parse("8k+pat+tl+voc+s3").unwrap();
        let out = crate::arrange(&a, Source::Keys { lanes: 8 }, 120, &groups);
        let fixed = plan(Source::Keys { lanes: 8 }, &groups, false);
        let mut last = [i64::MIN / 4; 8];
        for ((g, l), f) in groups.iter().zip(&out).zip(&fixed) {
            let on: Vec<u8> = l.iter().flatten().copied().collect();
            let mut d = on.clone();
            d.sort_unstable();
            d.dedup();
            assert_eq!(d.len(), on.len(), "{l:?}");
            for (k, n) in g.notes.iter().enumerate() {
                if n.key == 9 {
                    assert_eq!(l[k], f[k], "the voice stays on its trigger");
                } else if f[k].is_none() {
                    // The rest only on the main lanes (or lent to a run's trigger).
                    assert!(l[k].is_none_or(|x| (1..=6).contains(&x)) || g.notes.len() > 1);
                }
            }
            // No main lane hit again within 120 ms but by the plan's stairs.
            for (k, x) in l.iter().enumerate() {
                if let Some(x) = *x {
                    if (1..=6).contains(&x) && f[k].is_none() {
                        assert!(g.ms - last[x as usize] >= 120 || f.contains(&Some(x)));
                    }
                    last[x as usize] = g.ms;
                }
            }
        }
    }
}
