//! Long triggers from DJMAX side tracks (B42). DJMAX charts have side tracks
//! apart from the 8B triggers: about ten a song, mostly 0.75 beat long, a
//! quarter of them on both sides at once, held through a rest with no key
//! notes under them. Beetle has no side tracks, so in an 8K neural
//! arrangement a few groups put a note on an outer lane as a long note held
//! most of the way to the next group.
//!
//! Where: a logistic model over each group (scratch/nn8k/side.py, trained on
//! DJMAX groups where a side track starts; on the test split its top 2% of
//! groups start one 22 times as often as a group at random). The draw uses
//! the arrangement's seed, so the same key gives the same chart.

use crate::{Group, SplitMix64, BAR_SLOTS};

/// A note turned into a long trigger: `groups[group].notes[note]`, now on an
/// outer lane (set in the lanes `sides` was given), held until `frac` of the
/// way from its group to `groups[until]`, the next group of the part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Side {
    pub group: usize,
    pub note: usize,
    pub until: usize,
    pub frac: f64,
}

/// The model's weights: bias, log2 gap before and after (beats), chord size,
/// long note, bar / half / beat / off-beat, density behind and ahead
/// (relative to the chart's), their difference, the gaps of a beat or more.
const W: [f64; 14] = [
    -4.00786, 0.337705, 0.337194, -3.0894, 1.48828, 1.21692, 0.74554, 0.377123, -0.948774,
    0.107233, -0.108088, -0.221172, 0.679487, -0.465563,
];
/// The model counts side tracks that start on a key note, 39% of them; the
/// app can only start one on a note, so it draws them this much more often.
const RATE: f64 = 3.0;
/// How often a side starts on both sides, where the group has two notes.
const BOTH: f64 = 0.25;
/// How far towards the next group a side is held (DJMAX's median).
const HOLD: f64 = 0.83;

/// Picks the long triggers of an 8K arrangement and moves their notes in
/// `lanes` onto the outer lanes 0 and 7.
pub fn sides(seed: u64, groups: &[Group], lanes: &mut [Vec<Option<u8>>]) -> Vec<Side> {
    let own: Vec<usize> = (0..groups.len())
        .filter(|&i| !groups[i].borrowed() && !groups[i].notes.is_empty())
        .collect();
    if own.len() < 20 {
        return Vec::new();
    }
    let beat =
        |i: usize| groups[i].bar as f64 * 4.0 + groups[i].slot as f64 * 4.0 / BAR_SLOTS as f64;
    let beats: Vec<f64> = own.iter().map(|&i| beat(i)).collect();
    let sizes: Vec<f64> = own.iter().map(|&i| groups[i].notes.len() as f64).collect();
    let span = (beats[beats.len() - 1] - beats[0]).max(1.0);
    let mean = (sizes.iter().sum::<f64>() / span).max(0.1);
    // Notes in [lo, hi) beats, by a running window.
    let prefix: Vec<f64> = std::iter::once(0.0)
        .chain(sizes.iter().scan(0.0, |s, &n| {
            *s += n;
            Some(*s)
        }))
        .collect();
    let count = |lo: f64, hi: f64| {
        let a = beats.partition_point(|&b| b < lo);
        let b = beats.partition_point(|&b| b < hi);
        prefix[b] - prefix[a]
    };

    let mut rng = SplitMix64::new(seed ^ 0x5157_4e44_5349_4445);
    // When each lane is free again (ms), from long notes placed so far.
    let mut free = [i64::MIN; 8];
    let mut last_side = 7usize;
    let mut busy_until = f64::NEG_INFINITY;
    let mut out = Vec::new();
    for (k, &gi) in own.iter().enumerate() {
        let g = &groups[gi];
        let b = beats[k];
        let next = own.get(k + 1).copied();
        let prev = if k > 0 { b - beats[k - 1] } else { 16.0 };
        let gap = next.map_or(16.0, |_| beats[k + 1] - b);
        let pick = match next {
            Some(n) if gap >= 0.5 && b >= busy_until => {
                let s = g.strength();
                let has_long = g.notes.iter().any(|n| n.hold_ms > 0);
                let back = count(b - 4.0, b) / 4.0 / mean;
                let ahead = count(b + 1e-6, b + 4.0 + 1e-6) / 4.0 / mean;
                let x = [
                    1.0,
                    (prev.min(16.0) + 0.125).log2(),
                    (gap.min(16.0) + 0.125).log2(),
                    g.notes.len().min(4) as f64 / 4.0,
                    has_long as u8 as f64,
                    (s == 4) as u8 as f64,
                    (s == 3) as u8 as f64,
                    (s == 2) as u8 as f64,
                    (s <= 1) as u8 as f64,
                    back,
                    ahead,
                    ahead - back,
                    (gap >= 1.0) as u8 as f64,
                    (prev >= 1.0) as u8 as f64,
                ];
                let z: f64 = x.iter().zip(W).map(|(a, w)| a * w).sum();
                let p = (RATE / (1.0 + (-z).exp())).min(1.0);
                (rng.next_unit() < p).then_some(n)
            }
            _ => None,
        };
        if let Some(until) = pick {
            // Held to a quarter beat, most of the way to the next group.
            let held = ((gap * HOLD * 4.0).floor() / 4.0)
                .max(0.25)
                .min(gap - 0.125);
            let frac = held / gap;
            let end_ms = g.ms + ((groups[until].ms - g.ms) as f64 * frac) as i64;
            let taps: Vec<usize> = (0..g.notes.len())
                .filter(|&j| g.notes[j].hold_ms == 0 && lanes[gi][j].is_some())
                .collect();
            let both = taps.len() >= 2 && rng.next_unit() < BOTH;
            let wanted: Vec<usize> = if both {
                vec![0, 7]
            } else {
                last_side = 7 - last_side;
                vec![last_side]
            };
            let mut moved = Vec::new();
            for &outer in &wanted {
                if free[outer] > g.ms {
                    continue;
                }
                // The note nearest that side takes the lane; a note already
                // there swaps to the lane it leaves.
                let Some(&j) = taps
                    .iter()
                    .filter(|j| !moved.contains(*j))
                    .min_by_key(|&&j| lanes[gi][j].map_or(9, |l| (l as i32 - outer as i32).abs()))
                else {
                    continue;
                };
                let from = lanes[gi][j];
                if let Some(other) =
                    (0..g.notes.len()).find(|&o| o != j && lanes[gi][o] == Some(outer as u8))
                {
                    lanes[gi][other] = from;
                }
                lanes[gi][j] = Some(outer as u8);
                moved.push(j);
                free[outer] = end_ms + 1;
                out.push(Side {
                    group: gi,
                    note: j,
                    until,
                    frac,
                });
            }
            if !moved.is_empty() {
                busy_until = b + held + 1.0;
            }
        }
        for (j, n) in g.notes.iter().enumerate() {
            if let (Some(l), true) = (lanes[gi][j], n.hold_ms > 0) {
                free[l as usize] = free[l as usize].max(g.ms + n.hold_ms as i64 + 1);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::{arrange, arrange_with_sides, Group, Note, Preset, Source};

    /// 32 bars: eighths with a rest of a beat or two now and then, a chord
    /// on each bar's start.
    fn chart() -> Vec<Group> {
        let mut gs = Vec::new();
        for i in 0..256u32 {
            if i % 16 >= 13 || (i % 32 >= 9 && i % 32 < 11) {
                continue;
            }
            gs.push(Group {
                ms: i as i64 * 250,
                bar: i / 8,
                slot: (i % 8 * 120) as u16,
                accent: 0,
                notes: (0..if i % 8 == 0 { 2 } else { 1 })
                    .map(|k| Note {
                        origin: k,
                        key: i as u16,
                        ticks: 0,
                        hold_ms: 0,
                        from: None,
                    })
                    .collect(),
            });
        }
        gs
    }

    #[test]
    fn eight_key_neural_arrangements_get_long_triggers_on_the_outer_lanes() {
        let gs = chart();
        let kind = Source::Keys { lanes: 7 };
        let mut seen = 0;
        for seed in 0..20u64 {
            let mut a = Preset::Neural.arrange(8);
            a.seed = seed;
            // Off in the arrangement since B45; the function still works.
            assert!(arrange_with_sides(&a, kind, 125, &gs).1.is_empty());
            let mut lanes = arrange(&a, kind, 125, &gs);
            let sides = super::sides(seed, &gs, &mut lanes);
            seen += sides.len();
            for s in &sides {
                let l = lanes[s.group][s.note];
                assert!(matches!(l, Some(0) | Some(7)), "{l:?}");
                assert!(s.until > s.group && s.frac > 0.0 && s.frac < 1.0);
                // Nothing else on that lane before it lets go.
                let end = gs[s.group].ms as f64 + (gs[s.until].ms - gs[s.group].ms) as f64 * s.frac;
                for (g, row) in gs.iter().zip(&lanes).skip(s.group + 1) {
                    if g.ms as f64 > end {
                        break;
                    }
                    assert!(!row.contains(&l));
                }
                // Each group still has its notes on different lanes.
                let row: Vec<_> = lanes[s.group].iter().flatten().collect();
                let mut uniq = row.clone();
                uniq.dedup();
                uniq.sort();
                uniq.dedup();
                assert_eq!(uniq.len(), row.len());
            }
        }
        assert!(seen > 0);
        // Other key counts and arrangements have none.
        let a = Preset::Neural.arrange(6);
        assert!(arrange_with_sides(&a, kind, 125, &gs).1.is_empty());
        let a = Preset::Flow.arrange(8);
        let (lanes, sides) = arrange_with_sides(&a, kind, 125, &gs);
        assert!(sides.is_empty());
        assert_eq!(lanes, arrange(&a, kind, 125, &gs));
    }
}
