//! `dbl` (B54 accent doubles): 8K keyboard charts get second notes.
//!
//! DJMAX 8B puts two notes or more in half its groups; an IIDX chart
//! arranged note for note keeps its own third (B54, B55). The gap is widest
//! off the beat: on the bar's first beat 78% against 63%, other beats 68%
//! against 49%, eighth off-beats 51% against 28%, the rest 25% against 10%.
//! So a single note gets a second one, with no sound of its own, by chance
//! by where it is in the bar, the stronger places more. The second note
//! takes the mirrored origin, so the two land apart (often on two hands, or
//! a trigger and a main lane).
//!
//! A group right after a quick one (a sixteenth or less) that has two notes
//! stays single, and so does a note off the beat inside a run of sixteenths:
//! the run keeps the figure `voc` lays it as. Without that, on IIDX
//! `pat+tl+voc` the stairs fell from 14% of the groups to 8% (DJMAX 12%);
//! with it they are 10%, jumpstreams 32% (DJMAX 34%), and 45% of the groups
//! have two notes or more (DJMAX 50%: on the beats within a point, off them
//! 45% and 15% against 51% and 25%).
//!
//! The groups the trigger plan puts on both triggers (`trigger::both_hits`,
//! `Style::Both`) get the notes they lack: one for the second trigger, and
//! one or two for what the run lays on the main lanes under it (`under`).

use crate::{Group, Note, SplitMix64, BAR_SLOTS};

/// The chance a single note gets a second one: on the bar's first beat, on
/// another beat, on an eighth off-beat, elsewhere.
const DBL_CHANCE: [f64; 4] = [0.45, 0.4, 0.32, 0.15];
/// Two groups this close (beats) are a sixteenth apart or less.
const QUICK_BEATS: f64 = 0.27;

fn beats(g: &Group) -> f64 {
    g.bar as f64 * 4.0 + g.slot as f64 * 4.0 / BAR_SLOTS as f64
}

/// Where a slot is: 0 the bar's first beat, 1 another beat, 2 an eighth
/// off-beat, 3 elsewhere.
fn place(slot: u16) -> usize {
    let beat = BAR_SLOTS / 4;
    if slot == 0 {
        0
    } else if slot.is_multiple_of(beat) {
        1
    } else if slot.is_multiple_of(beat / 2) {
        2
    } else {
        3
    }
}

/// The notes each group gets, for a keyboard chart of `lanes` origins: a
/// single note a second by chance; a group `want` names (the trigger plan's
/// L+R, `trigger::both_hits`) as many as it lacks of that.
pub(crate) fn doubles(seed: u64, lanes: u8, groups: &[Group], want: &[u8]) -> Vec<Vec<Note>> {
    let mut out = vec![Vec::new(); groups.len()];
    // The last group with notes, and whether it had two or more.
    let mut last: Option<(f64, bool)> = None;
    for (i, g) in groups.iter().enumerate() {
        if g.notes.is_empty() || g.borrowed() {
            continue;
        }
        let at = beats(g);
        let quick_after_chord = last.is_some_and(|(b, two)| two && at - b <= QUICK_BEATS + 1e-6);
        // The chance by the rhythm of the group's half bar and its place in
        // it, not by the group: a rhythm that comes back gets its second
        // notes where it got them before, whatever its sounds (a roll per
        // group left 83% of the half bars of IIDX `pat+tl+voc+dbl` unlike
        // any before them, 71% without `dbl`).
        let same_half =
            |h: &Group| h.bar == g.bar && h.slot / (BAR_SLOTS / 2) == g.slot / (BAR_SLOTS / 2);
        let from = (0..i)
            .rev()
            .take_while(|&j| same_half(&groups[j]))
            .last()
            .unwrap_or(i);
        let mut z = SplitMix64::new(seed ^ 0x6462_6c00 ^ (g.slot as u64) << 32).next_u64();
        for h in groups[from..].iter().take_while(|h| same_half(h)) {
            if !h.notes.is_empty() {
                z = SplitMix64::new(z ^ h.slot as u64).next_u64();
            }
        }
        let roll = (z >> 11) as f64 / (1u64 << 53) as f64;
        let mut two = g.notes.len() >= 2;
        // Off the beat inside a run of sixteenths: the run's figure stays.
        let near = |j: usize| {
            groups[j].notes.is_empty() || (beats(&groups[j]) - at).abs() <= QUICK_BEATS + 1e-6
        };
        let in_run = (0..i)
            .rev()
            .find(|&j| !groups[j].notes.is_empty())
            .is_some_and(near)
            && (i + 1..groups.len())
                .find(|&j| !groups[j].notes.is_empty())
                .is_some_and(near);
        let p = place(g.slot);
        let by_chance = !(quick_after_chord || in_run && p >= 2) && roll < DBL_CHANCE[p];
        let size = match want[i] {
            0 if g.notes.len() == 1 && by_chance => 2,
            0 => 0,
            w => w as usize,
        };
        let n = g.notes[0];
        let mut o = lanes.saturating_sub(1).saturating_sub(n.origin);
        for _ in g.notes.len()..size.min(lanes as usize) {
            // Not on an origin the group has: the mirrored one, else the
            // next up.
            while g.notes.iter().chain(&out[i]).any(|m| m.origin == o) {
                o = if o + 1 < lanes { o + 1 } else { 0 };
            }
            out[i].push(Note {
                origin: o,
                ticks: 0,
                hold_ms: 0,
                from: None,
                ..n
            });
            two = true;
        }
        last = Some((at, two));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn strong_places_get_more_second_notes() {
        // A bar of quarter notes, over many seeds (one rhythm draws once).
        let groups: Vec<Group> = (0..4u16)
            .map(|k| group(0, k * BAR_SLOTS / 4, &[2]))
            .collect();
        let (mut first, mut others) = (0, 0);
        for seed in 0..400 {
            let got = doubles(seed, 8, &groups, &[0; 4]);
            first += !got[0].is_empty() as usize;
            others += got[1..].iter().filter(|d| !d.is_empty()).count();
            for (g, d) in groups.iter().zip(&got) {
                assert!(d.len() <= 1);
                for d in d {
                    assert_eq!(d.origin, 5);
                    assert_eq!(d.key, g.notes[0].key);
                }
            }
        }
        let (first, others) = (first as f64 / 400.0, others as f64 / 1200.0);
        assert!((first - 0.45).abs() < 0.07, "{first}");
        assert!((others - 0.4).abs() < 0.05, "{others}");
        // A group the trigger plan wants bigger gets what it lacks, each on
        // an origin of its own.
        let mut want = vec![0; groups.len()];
        want[0] = 4;
        want[1] = 1;
        let got = doubles(1, 8, &groups, &want);
        let mut o: Vec<u8> = got[0].iter().map(|n| n.origin).chain([2]).collect();
        o.sort_unstable();
        assert_eq!(o, [2, 5, 6, 7]);
        assert!(got[1].is_empty());
    }

    #[test]
    fn dbl_is_for_8k_keyboard_charts_and_comes_through_added_notes() {
        use crate::{accents, added_notes, Accent, Arrange, Source};
        let a = Arrange::parse("8k+pat+tl+voc+dbl+s3").unwrap();
        let keys = Source::Keys { lanes: 8 };
        assert_eq!(a.for_part(keys).key(), "8k+pat+tl+voc+dbl+s3");
        assert!(!a.for_part(Source::Strings).dbl);
        assert!(!Arrange::parse("6k+pat+dbl").unwrap().for_part(keys).dbl);
        assert!(!Arrange::parse("8k+hand+dbl").unwrap().for_part(keys).dbl);
        let groups: Vec<Group> = (0..100).map(|b| group(b, 0, &[1])).collect();
        let got: Vec<Vec<Note>> = (1..20)
            .flat_map(|s| added_notes(&Arrange { seed: s, ..a }, keys, &groups))
            .collect();
        assert!(got.iter().flatten().any(|n| n.origin == 6));
        assert!(accents(&a, keys, &groups)
            .iter()
            .all(|x| *x == Accent::Keep));
        let plain = Arrange::parse("8k+pat+tl+voc+s3").unwrap();
        assert!(added_notes(&plain, keys, &groups).iter().all(Vec::is_empty));
    }

    #[test]
    fn a_passage_that_comes_back_gets_the_same_second_notes() {
        // Eight sounds a bar, the bar played 40 times.
        let mut groups = Vec::new();
        for bar in 0..40 {
            for k in 0..8u16 {
                let mut g = group(bar, k * BAR_SLOTS / 8, &[(k % 7) as u8 + 1]);
                g.notes[0].key = k + 1;
                groups.push(g);
            }
        }
        let got = doubles(2, 8, &groups, &vec![0; groups.len()]);
        let first: Vec<usize> = got[8..16].iter().map(Vec::len).collect();
        assert!(first.iter().any(|&n| n > 0));
        for bar in got.chunks(8).skip(1) {
            assert_eq!(bar.iter().map(Vec::len).collect::<Vec<_>>(), first);
        }
    }

    #[test]
    fn a_sixteenth_run_does_not_turn_into_chords() {
        let groups: Vec<Group> = (0..4000u32)
            .map(|i| {
                group(
                    i / 16,
                    (i % 16) as u16 * BAR_SLOTS / 16,
                    &[(i % 7) as u8 + 1],
                )
            })
            .collect();
        let mut any = false;
        for seed in 0..20 {
            let got = doubles(seed, 8, &groups, &vec![0; groups.len()]);
            any |= got.iter().any(|d| !d.is_empty());
            for w in got.windows(2) {
                assert!(w[0].is_empty() || w[1].is_empty());
            }
            // Inside the run only the beats get one.
            for (g, d) in groups.iter().zip(&got).skip(1).take(groups.len() - 2) {
                assert!(d.is_empty() || place(g.slot) <= 1);
            }
        }
        assert!(any);
        // A chord leaves the group after it single, and none gets a third.
        let chords = vec![
            group(0, 0, &[1, 6]),
            group(0, 60, &[3]),
            group(0, 120, &[1, 2]),
        ];
        for _ in 0..50 {
            assert_eq!(doubles(7, 8, &chords, &[0; 3]), vec![Vec::new(); 3]);
        }
        // The middle origin of an odd chart goes beside itself.
        let mid: Vec<Group> = (0..200).map(|b| group(b, 0, &[3])).collect();
        let got = doubles(5, 7, &mid, &[0; 200]);
        assert!(got.iter().flatten().all(|n| n.origin == 4));
    }
}
