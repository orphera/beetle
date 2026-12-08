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
}
