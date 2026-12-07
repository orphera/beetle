//! Records and replays of arranged charts, found from the song list.
//!
//! An arranged chart's records are kept under its own id (`arrange_chart::
//! arranged_id`), which is known only once the chart is arranged: too late
//! for the song list, which would have to arrange every row. So a play that
//! is recorded also writes which arranged chart the original chart and the
//! arrangement made, in `arranged.dat`; the song list looks the chart up
//! there, under the arrangement the option has now.
//!
//! A change in the arranger's rules gives another id: the old records stay
//! in `scores.dat`, and the list shows the new chart's once it is played.

use std::collections::HashMap;

use beetle_core::{ChartId, ChartKey, LnOption, LnRule, Ruleset, ScoreStore, SongMetadata};

pub const FILE: &str = "arranged.dat";

/// The chart an arrangement made of an original chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arranged {
    pub id: ChartId,
    /// Whether it has long notes (and so a record for each long note rule).
    pub has_ln: bool,
}

impl Arranged {
    /// The long note rule its record and replay are kept under for `song`
    /// (the original chart, whose `#LNMODE` the arranged chart keeps).
    pub fn rule(&self, song: &SongMetadata, option: LnOption) -> Option<LnRule> {
        self.has_ln
            .then(|| Ruleset::resolve(song.ln_mode, option).ln)
    }
}

/// Original chart and arrangement key → the arranged chart.
#[derive(Debug, Default, Clone)]
pub struct ArrangedIndex {
    map: HashMap<(ChartId, String), Arranged>,
}

impl ArrangedIndex {
    pub fn load() -> Self {
        std::fs::read_to_string(FILE)
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = beetle_core::write_atomic(FILE, self.to_text().as_bytes());
    }

    /// One line a chart: original id, arranged id, `ln` or `-`, key.
    pub fn parse(text: &str) -> Self {
        let mut map = HashMap::new();
        for line in text.lines() {
            let mut f = line.split('\t');
            let (Some(orig), Some(id), Some(ln), Some(key)) =
                (f.next(), f.next(), f.next(), f.next())
            else {
                continue;
            };
            let (Some(orig), Some(id)) = (ChartId::from_hex(orig), ChartId::from_hex(id)) else {
                continue;
            };
            map.insert(
                (orig, key.to_string()),
                Arranged {
                    id,
                    has_ln: ln == "ln",
                },
            );
        }
        Self { map }
    }

    pub fn to_text(&self) -> String {
        let mut lines: Vec<String> = self
            .map
            .iter()
            .map(|((orig, key), a)| {
                let ln = if a.has_ln { "ln" } else { "-" };
                format!("{}\t{}\t{}\t{}\n", orig.to_hex(), a.id.to_hex(), ln, key)
            })
            .collect();
        lines.sort();
        lines.concat()
    }

    pub fn get(&self, original: ChartId, key: &str) -> Option<Arranged> {
        self.map.get(&(original, key.to_string())).copied()
    }

    /// Notes what `original` arranged by `key` made; true when it changed.
    pub fn record(&mut self, original: ChartId, key: &str, arranged: Arranged) -> bool {
        self.map.insert((original, key.to_string()), arranged) != Some(arranged)
    }

    /// The records of the charts `key` made, filed under the original
    /// charts' ids, as the song list looks them up. A chart without long
    /// notes made from one with them shows its one record under any rule.
    pub fn records(&self, key: &str, scores: &ScoreStore) -> ScoreStore {
        const RULES: [Option<LnRule>; 3] = [None, Some(LnRule::Ln), Some(LnRule::Cn)];
        let mut out = ScoreStore::new();
        for ((orig, k), a) in &self.map {
            if k != key {
                continue;
            }
            for rule in RULES {
                let Some(rec) = scores.get_for(a.id, rule) else {
                    continue;
                };
                let under: &[Option<LnRule>] = if a.has_ln { &[rule] } else { &RULES };
                for &ln in under {
                    let mut rec = rec.clone();
                    rec.chart = ChartKey::Id(*orig);
                    rec.ln = ln;
                    out.insert(rec);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> ChartId {
        ChartId::of_bytes(&[n])
    }

    #[test]
    fn the_index_reads_back_what_it_writes() {
        let mut index = ArrangedIndex::default();
        let a = Arranged {
            id: id(2),
            has_ln: true,
        };
        assert!(index.record(id(1), "6k+flow", a));
        assert!(!index.record(id(1), "6k+flow", a));
        let back = ArrangedIndex::parse(&index.to_text());
        assert_eq!(back.get(id(1), "6k+flow"), Some(a));
        assert_eq!(back.get(id(1), "8k+flow"), None);
    }

    #[test]
    fn records_are_shown_under_the_original_for_the_current_key() {
        let mut scores = ScoreStore::new();
        let mut rec = beetle_core::ScoreRecord::default();
        rec.chart = ChartKey::Id(id(2));
        rec.ex_score = 123;
        scores.insert(rec);
        let mut index = ArrangedIndex::default();
        index.record(
            id(1),
            "6k",
            Arranged {
                id: id(2),
                has_ln: false,
            },
        );
        let view = index.records("6k", &scores);
        assert_eq!(view.get(id(1)).map(|r| r.ex_score), Some(123));
        assert_eq!(
            view.get_for(id(1), Some(LnRule::Cn)).map(|r| r.ex_score),
            Some(123)
        );
        assert!(index.records("8k", &scores).get(id(1)).is_none());
    }
}
