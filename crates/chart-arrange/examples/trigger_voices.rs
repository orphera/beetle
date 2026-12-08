//! Shows the sound each phrase's 8K triggers would follow (`trigger::voices`,
//! B54 T2) for a folder of BMS charts: a summary over all of them, then each
//! phrase of the first few charts with the voice's rhythm in its first bar.
//!
//! `cargo run --release -p chart-arrange --example trigger_voices -- <dir> <iidx|dm|gf|bass> [max] [shown]`
//!
//! - `iidx`: `*_sp_hyper|another*.bms` (`cs-disc`'s `chart_bms_dump`), the
//!   scratch as lane 0.
//! - `dm`, `gf`, `bass`: `gfdm_<id>_<part><d>.bms` (`cs-disc`'s `gfdm_bms`
//!   without an arrangement); drums on channels 11 12 13 15 18 19 (HH SD BD
//!   HT LT CY), guitar and bass frets on 11 12 14 and open picks on 15.

use chart_arrange::trigger::{voices, Phrase, Voice, VoiceId};
use chart_arrange::{Group, Note, Source, BAR_SLOTS};
use std::collections::BTreeMap;

fn b36(s: &str) -> u16 {
    u16::from_str_radix(s, 36).unwrap_or(0)
}

/// The chart's groups: `lane` maps a channel to the note's lane in its own
/// chart. Times assume one tempo (only the order matters here).
fn read(text: &str, lane: impl Fn(&str) -> Option<u8>) -> Option<(String, Vec<Group>)> {
    let mut title = String::new();
    let mut len: BTreeMap<u32, f64> = BTreeMap::new();
    let mut notes: Vec<(u32, f64, u8, u16)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("#TITLE ") {
            title = v.to_string();
            continue;
        }
        let b = line.as_bytes();
        if b.len() < 8 || b[0] != b'#' || b[6] != b':' || !b[1..4].iter().all(u8::is_ascii_digit) {
            continue;
        }
        let bar: u32 = line[1..4].parse().ok()?;
        let ch = &line[4..6];
        let data = &line[7..];
        if ch == "02" {
            len.insert(bar, data.parse().ok()?);
            continue;
        }
        let Some(origin) = lane(ch) else { continue };
        let k = data.len() / 2;
        for i in 0..k {
            let s = &data[2 * i..2 * i + 2];
            if s != "00" {
                notes.push((bar, i as f64 / k as f64, origin, b36(s)));
            }
        }
    }
    let top = notes.iter().map(|n| n.0).max()? + 1;
    let mut start = vec![0.0f64; top as usize + 1];
    for m in 0..top as usize {
        start[m + 1] = start[m] + 4.0 * len.get(&(m as u32)).copied().unwrap_or(1.0);
    }
    notes.sort_by(|a, b| (a.0, a.1, a.2).partial_cmp(&(b.0, b.1, b.2)).unwrap());
    let mut out: Vec<Group> = Vec::new();
    for (bar, at, origin, key) in notes {
        let beats = start[bar as usize] + 4.0 * len.get(&bar).copied().unwrap_or(1.0) * at;
        let slot = (at * BAR_SLOTS as f64).round() as u16;
        let note = Note {
            origin,
            key,
            ticks: 0,
            hold_ms: 0,
            from: None,
        };
        match out.last_mut() {
            Some(g) if g.bar == bar && g.slot == slot => {
                if !g.notes.iter().any(|n| n.origin == origin) {
                    g.notes.push(note)
                }
            }
            _ => out.push(Group {
                ms: (beats * 500.0) as i64,
                bar,
                slot,
                accent: 0,
                notes: vec![note],
            }),
        }
    }
    Some((title, out))
}

fn name(kind: Source, id: VoiceId) -> String {
    match (kind, id) {
        (Source::Drums, VoiceId::Lane(d)) => {
            ["HH", "SD", "BD", "HT", "LT", "CY"][d.min(5) as usize].to_string()
        }
        (Source::Keys { .. }, VoiceId::Lane(_)) => "scratch".to_string(),
        (_, VoiceId::Key(k)) => format!("key {k}"),
        (_, VoiceId::Lane(l)) => format!("lane {l}"),
    }
}

/// The voice's rhythm in the first bar it is in, on sixteenths (`x` a hit
/// on the sixteenth, `,` one between them).
fn rhythm(groups: &[Group], v: &Voice) -> String {
    let Some(&first) = v.groups.first() else {
        return String::new();
    };
    let bar = groups[first].bar;
    let mut s: Vec<char> = vec!['.'; 16];
    for &gi in v.groups.iter().filter(|&&gi| groups[gi].bar == bar) {
        let x = groups[gi].slot as u32 * 16;
        let i = (x / BAR_SLOTS as u32) as usize;
        s[i.min(15)] = if x.is_multiple_of(BAR_SLOTS as u32) {
            'x'
        } else {
            ','
        };
    }
    s.chunks(4)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

fn line(kind: Source, groups: &[Group], v: &Voice) -> String {
    format!(
        "{:<9} {:5.1}/bar cover {:.2} regular {:.2} alone {:.2} off {:.2} score {:.2}  [{}]",
        name(kind, v.id),
        v.per_bar,
        v.cover,
        v.regular,
        v.share,
        v.off,
        v.score,
        rhythm(groups, v)
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = args.get(1).expect("a folder of BMS charts");
    let mode = args.get(2).map(String::as_str).unwrap_or("iidx");
    let max: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(300);
    let shown: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(3);
    let (kind, pick): (Source, fn(&str) -> bool) = match mode {
        "iidx" => (Source::Keys { lanes: 8 }, |n| {
            n.contains("_sp_") && (n.contains("another") || n.contains("hyper"))
        }),
        "dm" => (Source::Drums, |n| n.contains("_dm")),
        "gf" => (Source::Strings, |n| n.contains("_gf")),
        "bass" => (Source::Strings, |n| n.contains("_bass")),
        _ => panic!("iidx, dm, gf or bass"),
    };
    let lane = move |ch: &str| -> Option<u8> {
        match (kind, ch) {
            (Source::Keys { .. }, "16") => Some(0),
            (Source::Keys { .. }, "11" | "12" | "13" | "14" | "15") => {
                Some(ch.as_bytes()[1] - b'0')
            }
            (Source::Keys { .. }, "18" | "19") => Some(ch.as_bytes()[1] - b'0' - 2),
            (Source::Drums, "11") => Some(0),
            (Source::Drums, "12") => Some(1),
            (Source::Drums, "13") => Some(2),
            (Source::Drums, "15") => Some(3),
            (Source::Drums, "18") => Some(4),
            (Source::Drums, "19") => Some(5),
            (Source::Strings, "11") => Some(0),
            (Source::Strings, "12") => Some(1),
            (Source::Strings, "14") => Some(2),
            (Source::Strings, "15") => Some(3),
            _ => None,
        }
    };
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| pick(&p.file_name().unwrap().to_string_lossy()))
        .collect();
    files.sort();
    let mut phrases = 0usize;
    let mut voiced = 0usize;
    let mut kept = 0usize;
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut per_bar = Vec::new();
    let mut runs: Vec<usize> = Vec::new();
    let mut charts = 0;
    let (mut hits, mut on_beat) = (0usize, 0usize);
    for p in files.iter() {
        let bytes = std::fs::read(p).unwrap();
        let Some((title, groups)) = read(&String::from_utf8_lossy(&bytes), lane) else {
            continue;
        };
        if groups.len() < 100 {
            continue;
        }
        charts += 1;
        let ps: Vec<Phrase> = voices(kind, &groups);
        let mut run = 0;
        let mut before = None;
        for ph in &ps {
            phrases += 1;
            match &ph.voice {
                Some(v) => {
                    voiced += 1;
                    per_bar.push(v.per_bar);
                    hits += v.groups.len();
                    on_beat += v
                        .groups
                        .iter()
                        // On a quarter, to the nearest 1/48 bar (GFDM notes
                        // sit a little off the BMS grid).
                        .filter(|&&gi| {
                            ((groups[gi].slot as u32 * 48 + BAR_SLOTS as u32 / 2)
                                / BAR_SLOTS as u32)
                                .is_multiple_of(12)
                        })
                        .count();
                    let k = match (kind, v.id) {
                        (Source::Drums, id) => name(kind, id),
                        (_, VoiceId::Lane(_)) => "scratch".into(),
                        (_, VoiceId::Key(_)) => "one sound".into(),
                    };
                    *kinds.entry(k).or_default() += 1;
                    if before == Some(v.id) {
                        kept += 1;
                        run += 1;
                    } else {
                        if run > 0 {
                            runs.push(run);
                        }
                        run = 1;
                    }
                    before = Some(v.id);
                }
                None => {
                    if run > 0 {
                        runs.push(run);
                    }
                    run = 0;
                    before = None;
                }
            }
        }
        if run > 0 {
            runs.push(run);
        }
        if charts <= shown {
            println!(
                "\n== {} ({})",
                title,
                p.file_name().unwrap().to_string_lossy()
            );
            for ph in &ps {
                match &ph.voice {
                    Some(v) => println!("bar {:3}  {}", ph.first_bar, line(kind, &groups, v)),
                    None => println!("bar {:3}  (no voice)", ph.first_bar),
                }
                for c in ph
                    .candidates
                    .iter()
                    .skip(ph.voice.is_some() as usize)
                    .take(2)
                {
                    println!("            or {}", line(kind, &groups, c));
                }
            }
        }
        if charts >= max {
            break;
        }
    }
    per_bar.sort_by(f64::total_cmp);
    let pct = |a: usize, b: usize| 100.0 * a as f64 / b.max(1) as f64;
    println!("\n{charts} charts, {phrases} phrases");
    println!("phrases with a voice: {:.0}%", pct(voiced, phrases));
    println!(
        "voice kept from the phrase before: {:.0}% of voiced phrases",
        pct(kept, voiced)
    );
    println!(
        "same voice for 8+ bars: {:.0}% of voiced phrases",
        pct(runs.iter().filter(|&&r| r >= 2).sum(), voiced)
    );
    println!(
        "voice hits on a beat: {:.0}% (DJMAX triggers: 57%)",
        pct(on_beat, hits)
    );
    if !per_bar.is_empty() {
        println!(
            "voice groups a bar: median {:.1}, tenth {:.1}, ninth tenth {:.1}",
            per_bar[per_bar.len() / 2],
            per_bar[per_bar.len() / 10],
            per_bar[per_bar.len() * 9 / 10]
        );
    }
    for (k, v) in kinds {
        println!("  {k}: {:.0}%", pct(v, voiced));
    }
}
