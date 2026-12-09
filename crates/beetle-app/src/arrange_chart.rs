//! A parsed chart laid out again on 4, 6 or 8 lanes (`chart-arrange`, B29):
//! BMS, IIDX and pop'n charts at another key count. GFDM charts are
//! arranged where their BMS is made (the disc reader), not here.
//!
//! A double play chart (10K, 14K) is one wide chart to the arranger: the
//! first side's scratch and keys, then the second side's keys and scratch,
//! left to right as the cabinet has them. Both sides' notes go onto the one
//! set of lanes.
//!
//! The notes keep their times and sounds; only their lanes change. A long
//! note keeps one lane from its start to its end. A note that gets no lane
//! (more notes at once than free lanes, or thinned) plays by itself, and
//! mines go. The scratch is a lane like the others.
//!
//! The arranged chart is its own chart for records: its id is made from the
//! original's id and the notes as arranged (`arranged_id`), so a change in
//! the arranger's rules gives a new id, as it does for GFDM charts.

use beetle_core::{
    BmsChart, ChartId, Lane, NoteEvent, NoteType, PlayMode, SongMetadata, TimingModel,
};
use chart_arrange::{Arrange, Group, Note, Source, BAR_SLOTS};

/// The lanes of a chart of `mode`, left to right, as the arranger sees
/// them.
fn source_lanes(mode: PlayMode) -> Option<&'static [Lane]> {
    const DOUBLE_5: [Lane; 12] = [
        Lane::Scratch,
        Lane::Key1,
        Lane::Key2,
        Lane::Key3,
        Lane::Key4,
        Lane::Key5,
        Lane::P2Key1,
        Lane::P2Key2,
        Lane::P2Key3,
        Lane::P2Key4,
        Lane::P2Key5,
        Lane::P2Scratch,
    ];
    const DOUBLE_7: [Lane; 16] = [
        Lane::Scratch,
        Lane::Key1,
        Lane::Key2,
        Lane::Key3,
        Lane::Key4,
        Lane::Key5,
        Lane::Key6,
        Lane::Key7,
        Lane::P2Key1,
        Lane::P2Key2,
        Lane::P2Key3,
        Lane::P2Key4,
        Lane::P2Key5,
        Lane::P2Key6,
        Lane::P2Key7,
        Lane::P2Scratch,
    ];
    const KEYS: [Lane; 10] = [
        Lane::Scratch,
        Lane::Key1,
        Lane::Key2,
        Lane::Key3,
        Lane::Key4,
        Lane::Key5,
        Lane::Key6,
        Lane::Key7,
        Lane::Key8,
        Lane::Key9,
    ];
    match mode {
        PlayMode::Keys5 => Some(&KEYS[..6]),
        PlayMode::Keys7 => Some(&KEYS[..8]),
        PlayMode::Keys9 => Some(&KEYS[1..]),
        PlayMode::Keys4 | PlayMode::Keys6 | PlayMode::Keys8 => mode.restricted_lanes(),
        PlayMode::Keys10 => Some(&DOUBLE_5),
        PlayMode::Keys14 => Some(&DOUBLE_7),
    }
}

/// The key mode an arrangement of `lanes` lanes plays in.
pub fn arranged_mode(lanes: u8) -> PlayMode {
    match lanes {
        4 => PlayMode::Keys4,
        8 => PlayMode::Keys8,
        _ => PlayMode::Keys6,
    }
}

/// The shortest time between two hits on one lane, by the chart's
/// `#DIFFICULTY`, when the arrangement has none (`j`), ms.
fn default_jack_ms(difficulty: Option<u32>) -> u16 {
    match difficulty {
        Some(1 | 2) => 250,
        Some(3) => 180,
        _ => 125,
    }
}

/// `chart` (of `mode`) arranged by `a`: the same chart with its notes on the
/// lanes of the arrangement's key mode. `None` when the mode is not
/// arranged.
/// Each key sound of `chart` measured from `bank` for the neural
/// arrangement (B41), by its id (`Note::key`).
pub fn measure_sounds(chart: &BmsChart, bank: &beetle_audio::SampleBank) -> chart_arrange::Sounds {
    chart
        .header
        .wav_table
        .keys()
        .filter_map(|&id| {
            let pcm = bank.get(id)?;
            let s = &pcm.samples[pcm.offset..pcm.offset + pcm.length];
            Some((id.0, chart_arrange::sound::measure(s, pcm.sample_rate)))
        })
        .collect()
}

/// The copy arrangement's library of hand-made charts (`cp`), read once
/// from `BEETLE_COPY_DB`, else `copy_db.txt` beside the executable or in the
/// working folder. The library is not part of Beetle: without it `cp`
/// arranges as `pat`.
fn load_copy_library() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mut paths: Vec<std::path::PathBuf> = Vec::new();
        if let Some(p) = std::env::var_os("BEETLE_COPY_DB") {
            paths.push(p.into());
        }
        if let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.to_path_buf()))
        {
            paths.push(dir.join("copy_db.txt"));
        }
        paths.push("copy_db.txt".into());
        if let Some(text) = paths.iter().find_map(|p| std::fs::read_to_string(p).ok()) {
            chart_arrange::copy::install(chart_arrange::copy::Library::parse(&text));
        }
    });
}

pub fn arrange_chart(
    chart: &BmsChart,
    timing: &TimingModel,
    mode: PlayMode,
    difficulty: Option<u32>,
    a: &Arrange,
    sounds: Option<&chart_arrange::Sounds>,
) -> Option<BmsChart> {
    let source = source_lanes(mode)?;
    if a.copy {
        load_copy_library();
    }
    let target_mode = arranged_mode(a.lanes);
    let target = target_mode.restricted_lanes()?;
    let ms_of =
        |n: &NoteEvent| (timing.beat_to_time_seconds(n.measure, n.fraction) * 1000.0).round();

    // The notes that take part, by index: taps and long note starts on the
    // mode's lanes, each start with its end.
    let mut open: [Option<usize>; Lane::ALL.len()] = [None; Lane::ALL.len()];
    let mut end_of: Vec<Option<usize>> = vec![None; chart.notes.len()];
    let lane_at = |lane: Lane| Lane::ALL.iter().position(|&l| l == lane).unwrap_or(0);
    for (i, n) in chart.notes.iter().enumerate() {
        match n.note_type {
            NoteType::LongNoteStart => open[lane_at(n.lane)] = Some(i),
            NoteType::LongNoteEnd => {
                if let Some(start) = open[lane_at(n.lane)].take() {
                    end_of[start] = Some(i);
                }
            }
            _ => {}
        }
    }
    struct Item {
        index: usize,
        ms: i64,
        note: Note,
        scratch: bool,
    }
    let mut items: Vec<Item> = Vec::new();
    // Notes that play by themselves from the start: on a lane the mode
    // does not have.
    let mut auto: Vec<usize> = Vec::new();
    for (i, n) in chart.notes.iter().enumerate() {
        let start = match n.note_type {
            NoteType::Tap => true,
            // A start without an end is not a long note the judge pairs.
            NoteType::LongNoteStart => end_of[i].is_some(),
            NoteType::LongNoteEnd | NoteType::Landmine => false,
        };
        if !start {
            continue;
        }
        let Some(origin) = source.iter().position(|&l| l == n.lane) else {
            auto.push(i);
            continue;
        };
        let ms = ms_of(n) as i64;
        let hold_ms = end_of[i]
            .map(|e| (ms_of(&chart.notes[e]) as i64 - ms).max(1) as u32)
            .unwrap_or(0);
        items.push(Item {
            index: i,
            ms,
            note: Note {
                origin: origin as u8,
                key: n.wav_id.map_or(0, |w| w.0),
                ticks: 0,
                hold_ms,
                from: None,
            },
            scratch: matches!(n.lane, Lane::Scratch | Lane::P2Scratch),
        });
    }
    items.sort_by_key(|it| (it.ms, it.note.origin, it.index));

    // Notes at one time are one group.
    let mut groups: Vec<Group> = Vec::new();
    let mut members: Vec<Vec<Option<usize>>> = Vec::new();
    for it in &items {
        if groups.last().is_none_or(|g| g.ms != it.ms) {
            let n = &chart.notes[it.index];
            groups.push(Group {
                ms: it.ms,
                bar: n.measure,
                slot: ((n.fraction * BAR_SLOTS as f64) as u16).min(BAR_SLOTS - 1),
                accent: 0,
                notes: Vec::new(),
            });
            members.push(Vec::new());
        }
        let (Some(g), Some(m)) = (groups.last_mut(), members.last_mut()) else {
            continue;
        };
        if it.scratch {
            g.accent = 2;
        }
        g.notes.push(it.note);
        m.push(Some(it.index));
    }

    let kind = Source::Keys {
        lanes: source.len() as u8,
    };
    // `dbl`: second notes with no sound join their groups (`None` members).
    let added = chart_arrange::added_notes(a, kind, &groups);
    for ((g, m), add) in groups.iter_mut().zip(&mut members).zip(added) {
        for n in add {
            g.notes.push(n);
            m.push(None);
        }
    }
    let (lanes, sides) = chart_arrange::arrange_with_sides_and_sounds(
        a,
        kind,
        default_jack_ms(difficulty),
        &groups,
        sounds,
    );
    // Long triggers (`Side`): where each one's note lets go.
    let mut side_end: Vec<Option<(u32, f64)>> = vec![None; chart.notes.len()];
    for sd in &sides {
        let (g, until) = (&groups[sd.group], &groups[sd.until]);
        let ms = g.ms as f64 + (until.ms - g.ms) as f64 * sd.frac;
        if let Some(i) = members[sd.group][sd.note] {
            side_end[i] = Some(timing.time_to_beat(ms / 1000.0));
        }
    }

    // Each note's new lane; `None` plays by itself.
    let mut placed: Vec<Option<Lane>> = vec![None; chart.notes.len()];
    // The second notes that got a lane: where (a note of their group) and
    // on which lane.
    let mut added: Vec<(usize, Lane)> = Vec::new();
    for (m, lanes) in members.iter().zip(&lanes) {
        for (&i, lane) in m.iter().zip(lanes) {
            let lane = lane.and_then(|l| target.get(l as usize).copied());
            match (i, lane) {
                (Some(i), _) => placed[i] = lane,
                (None, Some(lane)) => added.extend(m[0].map(|first| (first, lane))),
                (None, None) => {}
            }
        }
    }
    let mut out = chart.clone();
    out.notes.clear();
    for (first, lane) in added {
        out.notes.push(NoteEvent {
            lane,
            note_type: NoteType::Tap,
            wav_id: None,
            ..chart.notes[first].clone()
        });
    }
    for (i, n) in chart.notes.iter().enumerate() {
        match n.note_type {
            NoteType::Landmine => {}
            NoteType::LongNoteEnd => {}
            NoteType::Tap | NoteType::LongNoteStart => match (placed[i], end_of[i]) {
                (Some(lane), _) if side_end[i].is_some() => {
                    let Some((measure, fraction)) = side_end[i] else {
                        continue;
                    };
                    let start = NoteEvent {
                        lane,
                        note_type: NoteType::LongNoteStart,
                        ..n.clone()
                    };
                    out.notes.push(NoteEvent {
                        measure,
                        fraction,
                        note_type: NoteType::LongNoteEnd,
                        ..start.clone()
                    });
                    out.notes.push(start);
                }
                (Some(lane), end) => {
                    out.notes.push(NoteEvent { lane, ..n.clone() });
                    if let Some(e) = end {
                        out.notes.push(NoteEvent {
                            lane,
                            ..chart.notes[e].clone()
                        });
                    }
                }
                (None, _) => {
                    if let Some(wav) = n.wav_id {
                        out.bgm_notes.push((n.measure, n.fraction, wav));
                    }
                }
            },
        }
    }
    let by_place = |am: u32, af: f64, bm: u32, bf: f64| am.cmp(&bm).then(af.total_cmp(&bf));
    out.notes
        .sort_by(|x, y| by_place(x.measure, x.fraction, y.measure, y.fraction));
    out.bgm_notes.sort_by(|x, y| by_place(x.0, x.1, y.0, y.1));
    out.header.declared_mode = Some(target_mode);
    out.header.player = 1;
    out.total_notes_count = out.notes.len();
    out.has_scratch = out.notes.iter().any(|n| n.lane == Lane::Scratch);
    out.has_k67 = out
        .notes
        .iter()
        .any(|n| matches!(n.lane, Lane::Key6 | Lane::Key7));
    out.has_2p_dp = false;
    out.has_2p_key1 = false;
    out.has_pms_ch = false;
    Some(out)
}

/// The id of `arranged`, made from the original chart's id: records of an
/// arranged chart are its own, and another arrangement's are another's.
pub fn arranged_id(original: ChartId, arranged: &BmsChart) -> ChartId {
    let mut bytes = Vec::with_capacity(48 + arranged.notes.len() * 16);
    bytes.extend_from_slice(b"chart-arrange\0");
    bytes.extend_from_slice(original.as_bytes());
    for n in &arranged.notes {
        bytes.extend_from_slice(&n.measure.to_le_bytes());
        bytes.extend_from_slice(&n.fraction.to_bits().to_le_bytes());
        let lane = Lane::ALL.iter().position(|&l| l == n.lane).unwrap_or(0) as u8;
        let kind = match n.note_type {
            NoteType::Tap => 0u8,
            NoteType::LongNoteStart => 1,
            NoteType::LongNoteEnd => 2,
            NoteType::Landmine => 3,
        };
        bytes.extend_from_slice(&[lane, kind]);
        bytes.extend_from_slice(&n.wav_id.map_or(u16::MAX, |w| w.0).to_le_bytes());
    }
    ChartId::of_bytes(&bytes)
}

/// `song` as its arranged chart: its own id, key mode and note counts.
pub fn arranged_metadata(song: &SongMetadata, arranged: &BmsChart) -> SongMetadata {
    let id = arranged_id(song.id, arranged);
    let digest = id.as_bytes();
    let mut md5 = [0u8; 16];
    md5.copy_from_slice(&digest[16..]);
    let mut legacy = [0u8; 8];
    legacy.copy_from_slice(&digest[..8]);
    SongMetadata {
        id,
        md5,
        legacy_hash: u64::from_le_bytes(legacy),
        notes_count: arranged.playable_notes_len(),
        ln_count: arranged
            .notes
            .iter()
            .filter(|n| n.note_type == NoteType::LongNoteEnd)
            .count() as u32,
        play_mode: arranged.header.declared_mode.unwrap_or(song.play_mode),
        ..song.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beetle_core::parse_bms;
    use std::collections::BTreeMap;

    /// A 7 key chart: scratch and keys, chords, two long notes (one on the
    /// scratch, under a run of quick notes) and a mine.
    const CHART: &str = "\
#PLAYER 1
#BPM 150
#LNTYPE 1
#WAV01 a.wav
#WAV02 b.wav
#WAV03 c.wav
#WAV04 d.wav
#WAV05 e.wav
#00111:01020102
#00112:00010001
#00113:02000200
#00114:03030303
#00115:04040404
#00116:05000000
#00118:01020304
#00119:04030201
#00211:0102030401020304
#00212:0403020104030201
#00213:0101010101010101
#00214:02020202
#00215:03000300
#00218:0405
#00219:0504
#00256:0101000000000000
#002D3:0A00
#00311:01
#00312:02
#00313:03
#00314:04
#00315:05
#00316:01
#00318:02
#00319:03
#00355:0002020000000000
";

    fn sounds(chart: &BmsChart) -> BTreeMap<u16, usize> {
        let mut out = BTreeMap::new();
        let played = chart
            .notes
            .iter()
            .filter(|n| matches!(n.note_type, NoteType::Tap | NoteType::LongNoteStart))
            .filter_map(|n| n.wav_id);
        for w in played.chain(chart.bgm_notes.iter().map(|b| b.2)) {
            *out.entry(w.0).or_insert(0) += 1;
        }
        out
    }

    #[test]
    fn an_iidx_scratch_becomes_the_8_key_trigger() {
        // 16 bars of 7K eighths, a scratch on every half bar.
        let mut text = String::from("#BPM 150\n#WAV01 a.wav\n");
        for bar in 1..=16 {
            for (k, ch) in ["11", "12", "13", "14", "15", "18", "19"]
                .iter()
                .enumerate()
            {
                let cells: String = (0..8)
                    .map(|i| if i % 7 == k { "01" } else { "00" })
                    .collect();
                text += &format!("#{bar:03}{ch}:{cells}\n");
            }
            text += &format!("#{bar:03}16:0100\n");
        }
        let chart = parse_bms(&text).unwrap();
        let timing = TimingModel::from_chart(&chart);
        let mode = chart.detect_play_mode();
        let lanes = arranged_mode(8).restricted_lanes().unwrap();
        let outer = [lanes[0], lanes[7]];
        let at = |n: &NoteEvent| (n.measure, (n.fraction * 8.0).round() as u32);
        let scratch: Vec<_> = chart
            .notes
            .iter()
            .filter(|n| matches!(n.lane, Lane::Scratch))
            .map(at)
            .collect();
        let (mut hit, mut stray, mut others) = (0, 0, 0);
        for seed in 0..5 {
            let a = Arrange::parse(&format!("8k+nn7+s{seed}")).unwrap();
            let out = arrange_chart(&chart, &timing, mode, Some(4), &a, None).unwrap();
            for n in &out.notes {
                let on_scratch = scratch.contains(&at(n));
                let is_outer = outer.contains(&n.lane);
                match (on_scratch, is_outer) {
                    (true, true) => hit += 1,
                    (false, true) => stray += 1,
                    (false, false) => others += 1,
                    _ => {}
                }
            }
        }
        // Each scratch takes an outer lane; nothing else does (but long
        // triggers, which may start on any note).
        assert!(
            hit >= scratch.len() * 5 * 9 / 10,
            "{hit} of {}",
            scratch.len() * 5
        );
        assert!(stray * 20 < others, "{stray} stray of {others}");
    }

    #[test]
    fn dbl_adds_soundless_notes_beside_single_notes() {
        // 16 bars of 7K quarter notes, one at a time.
        let mut text = String::from("#BPM 150\n#WAV01 a.wav\n");
        for bar in 1..=16 {
            for (k, ch) in ["11", "12", "13", "14", "15", "18", "19"]
                .iter()
                .enumerate()
            {
                let cells: String = (0..4)
                    .map(|i| if (i + bar) % 7 == k { "01" } else { "00" })
                    .collect();
                text += &format!("#{bar:03}{ch}:{cells}\n");
            }
        }
        let chart = parse_bms(&text).unwrap();
        let timing = TimingModel::from_chart(&chart);
        let mode = chart.detect_play_mode();
        let plain = Arrange::parse("8k+pat+tl+voc+s1").unwrap();
        let dbl = Arrange::parse("8k+pat+tl+voc+dbl+s1").unwrap();
        let before = arrange_chart(&chart, &timing, mode, Some(4), &plain, None).unwrap();
        let after = arrange_chart(&chart, &timing, mode, Some(4), &dbl, None).unwrap();
        assert_eq!(before.notes.len(), chart.notes.len());
        let added: Vec<&NoteEvent> = after.notes.iter().filter(|n| n.wav_id.is_none()).collect();
        assert!(added.len() >= 10, "{}", added.len());
        assert_eq!(after.notes.len(), chart.notes.len() + added.len());
        assert_eq!(after.total_notes_count, after.notes.len());
        // Each beside a sounding note, on a lane of its own; the sounds are
        // the chart's.
        for n in &added {
            assert_eq!(n.note_type, NoteType::Tap);
            let at = |m: &&NoteEvent| m.measure == n.measure && m.fraction == n.fraction;
            assert_eq!(after.notes.iter().filter(at).count(), 2);
        }
        assert_eq!(sounds(&after), sounds(&chart));
    }

    #[test]
    fn an_8_key_neural_arrangement_makes_no_long_notes() {
        // 32 bars of 7K eighths with a rest at the end of every other bar.
        let mut text = String::from(
            "#BPM 150
#WAV01 a.wav
",
        );
        for bar in 1..=32 {
            for (k, ch) in ["11", "12", "13", "14", "15", "18", "19"]
                .iter()
                .enumerate()
            {
                let mut cells = String::new();
                for i in 0..8 {
                    let on = i % 7 == k && !(bar % 2 == 0 && i >= 5);
                    cells += if on { "01" } else { "00" };
                }
                text += &format!(
                    "#{bar:03}{ch}:{cells}
"
                );
            }
        }
        let chart = parse_bms(&text).unwrap();
        let timing = TimingModel::from_chart(&chart);
        let mode = chart.detect_play_mode();
        let lanes = arranged_mode(8).restricted_lanes().unwrap();
        let outer = [lanes[0], lanes[7]];
        let mut long = 0;
        for seed in 0..10 {
            let a = Arrange::parse(&format!("8k+nn7+s{seed}")).unwrap();
            let out = arrange_chart(&chart, &timing, mode, Some(4), &a, None).unwrap();
            assert_eq!(sounds(&out), sounds(&chart));
            for &lane in lanes {
                let mut held = false;
                for n in out.notes.iter().filter(|n| n.lane == lane) {
                    match n.note_type {
                        NoteType::LongNoteStart => {
                            assert!(!held && outer.contains(&lane));
                            held = true;
                            long += 1;
                        }
                        NoteType::LongNoteEnd => {
                            assert!(held);
                            held = false;
                        }
                        _ => assert!(!held, "a note under a long trigger"),
                    }
                }
                assert!(!held);
            }
        }
        // Its long triggers are off (B45).
        assert_eq!(long, 0);
    }

    #[test]
    fn a_7_key_chart_arranges_onto_each_key_count() {
        let chart = parse_bms(CHART).unwrap();
        let timing = TimingModel::from_chart(&chart);
        let mode = chart.detect_play_mode();
        assert_eq!(mode, PlayMode::Keys7);
        let mut ids = Vec::new();
        for key in ["4k+auto", "6k+auto", "8k+auto", "4k+bal+hand+d250"] {
            let a = Arrange::parse(key).unwrap();
            let out = arrange_chart(&chart, &timing, mode, Some(4), &a, None).unwrap();
            let target = arranged_mode(a.lanes);
            assert_eq!(out.detect_play_mode(), target, "{key}");
            let lanes = target.restricted_lanes().unwrap();
            assert!(out.notes.iter().all(|n| lanes.contains(&n.lane)), "{key}");
            assert!(
                out.notes.iter().all(|n| n.note_type != NoteType::Landmine),
                "{key}"
            );
            // No sound is lost or made.
            assert_eq!(sounds(&out), sounds(&chart), "{key}");
            // A long note's end is on its start's lane, and nothing else is
            // on that lane between them; no two notes share a place.
            let ms = |n: &NoteEvent| {
                (timing.beat_to_time_seconds(n.measure, n.fraction) * 1000.0).round() as i64
            };
            let mut long = 0;
            for &lane in lanes {
                let on: Vec<&NoteEvent> = out.notes.iter().filter(|n| n.lane == lane).collect();
                let mut held = false;
                for pair in on.windows(2) {
                    assert!(ms(pair[0]) < ms(pair[1]), "{key}: two notes at one place");
                }
                for n in on {
                    match n.note_type {
                        NoteType::LongNoteStart => {
                            assert!(!held, "{key}: a start under a long note");
                            held = true;
                            long += 1;
                        }
                        NoteType::LongNoteEnd => {
                            assert!(held, "{key}: an end without a start");
                            held = false;
                        }
                        _ => assert!(!held, "{key}: a note under a long note"),
                    }
                }
                assert!(!held, "{key}: a long note without an end");
            }
            if a.thin_ms.is_none() {
                assert_eq!(long, 2, "{key}: both long notes play");
            }
            // The same chart and arrangement give the same chart and id.
            let again = arrange_chart(&chart, &timing, mode, Some(4), &a, None).unwrap();
            let id = arranged_id(ChartId::of_bytes(CHART.as_bytes()), &out);
            assert_eq!(
                id,
                arranged_id(ChartId::of_bytes(CHART.as_bytes()), &again),
                "{key}"
            );
            ids.push(id);
        }
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 4, "each arrangement is its own chart");
    }

    #[test]
    fn a_9_button_chart_arranges() {
        let pms = "\
#BPM 120
#WAV01 a.wav
#00111:01000000
#00112:00010000
#00113:00000100
#00114:00000001
#00115:01000000
#00122:00010000
#00123:00000100
#00124:00000001
#00125:01000000
";
        let chart = parse_bms(pms).unwrap();
        let timing = TimingModel::from_chart(&chart);
        assert_eq!(chart.detect_play_mode(), PlayMode::Keys9);
        let a = Arrange::parse("6k").unwrap();
        let out = arrange_chart(&chart, &timing, PlayMode::Keys9, None, &a, None).unwrap();
        assert_eq!(out.detect_play_mode(), PlayMode::Keys6);
        assert_eq!(out.notes.len(), 9);
        // The first three notes are buttons 1, 5 and 9 together: the first
        // is on the left edge, the last on the right.
        let first: Vec<Lane> = out.notes[..3].iter().map(|n| n.lane).collect();
        assert!(first.contains(&Lane::Key1) && first.contains(&Lane::Key7));
    }

    /// A 14K chart: a long note and keys on the first side, keys and the
    /// scratch on the second.
    const DOUBLE: &str = "\
#PLAYER 3
#BPM 150
#LNTYPE 1
#WAV01 a.wav
#WAV02 b.wav
#WAV03 c.wav
#00111:01000100
#00113:00020002
#00116:03000000
#00119:00000200
#00121:02000200
#00125:00010001
#00126:00000300
#00129:01000000
#00151:0101
#00211:01020102
#00221:02010201
#00222:01010101
#00226:0003
";

    #[test]
    fn a_double_play_chart_arranges_both_sides_onto_one_set_of_lanes() {
        // 10K: the same without keys 6 and 7.
        let ten = DOUBLE
            .replace("#00119:00000200\n", "")
            .replace("#00129:01000000\n", "");
        for (text, mode) in [(DOUBLE, PlayMode::Keys14), (&ten[..], PlayMode::Keys10)] {
            let chart = parse_bms(text).unwrap();
            let timing = TimingModel::from_chart(&chart);
            assert_eq!(chart.detect_play_mode(), mode);
            let first_side = chart
                .notes
                .iter()
                .filter(|n| source_lanes(PlayMode::Keys7).unwrap().contains(&n.lane))
                .count();
            for key in ["4k+auto", "6k+auto", "8k+auto"] {
                let a = Arrange::parse(key).unwrap();
                let out = arrange_chart(&chart, &timing, mode, Some(3), &a, None).unwrap();
                let target = arranged_mode(a.lanes);
                assert_eq!(out.detect_play_mode(), target, "{mode:?} {key}");
                assert_eq!(out.header.player, 1);
                let lanes = target.restricted_lanes().unwrap();
                assert!(out.notes.iter().all(|n| lanes.contains(&n.lane)), "{key}");
                // No sound is lost, and the second side's notes are played:
                // more notes are on the lanes than the first side has.
                assert_eq!(sounds(&out), sounds(&chart), "{mode:?} {key}");
                assert!(out.notes.len() > first_side, "{mode:?} {key}");
                let ends = out
                    .notes
                    .iter()
                    .filter(|n| n.note_type == NoteType::LongNoteEnd)
                    .count();
                assert_eq!(ends, 1, "{mode:?} {key}: the long note plays");
            }
        }
    }

    #[test]
    fn arranged_metadata_is_its_own_chart() {
        let chart = parse_bms(CHART).unwrap();
        let timing = TimingModel::from_chart(&chart);
        let song = SongMetadata::from_bytes("D:/BMS/x.bms", CHART.as_bytes()).unwrap();
        let a = Arrange::parse("4k+auto").unwrap();
        let out =
            arrange_chart(&chart, &timing, song.play_mode, song.difficulty, &a, None).unwrap();
        let meta = arranged_metadata(&song, &out);
        assert_ne!(meta.id, song.id);
        assert_eq!(meta.play_mode, PlayMode::Keys4);
        assert_eq!(meta.file_path, song.file_path);
        assert_eq!(meta.ln_count, 2);
        assert_eq!(meta.notes_count, out.notes.len());
    }
}
