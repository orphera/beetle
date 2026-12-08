//! Arranges IIDX single play BMS charts to 8K with each preset and writes
//! the result for `scratch/charts/trigger_stats.py`, which measures the 8K
//! triggers (outer lanes) against DJMAX 8B charts.
//!
//! `cargo run --release -p chart-arrange --example trigger_dump -- <dir> <out dir> [max]`
//! with `<dir>` holding `*_sp_*.bms` (`cs-disc`'s `chart_bms_dump`). Writes
//! `<out dir>/<preset>.txt` and `human.txt` (the charts themselves, scratch as
//! the left trigger): one line a group, `<chart> <beat> <lanes>`, lanes
//! 0..7 comma separated.

use chart_arrange::{accents, arrange, Accent, Group, Note, Preset, Source, BAR_SLOTS};
use std::collections::BTreeMap;
use std::fmt::Write as _;

fn b36(s: &str) -> u16 {
    u16::from_str_radix(s, 36).unwrap_or(0)
}

/// The chart's groups (7 keys and the scratch as origin 0) and its tempo, or
/// `None` when its tempo changes.
fn read(text: &str) -> Option<(Vec<Group>, f64)> {
    let mut bpm = 0.0f64;
    let mut len: BTreeMap<u32, f64> = BTreeMap::new();
    let mut notes: Vec<(u32, f64, u8, u16)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("#BPM ") {
            bpm = v.trim().parse().ok()?;
            continue;
        }
        let b = line.as_bytes();
        if b.len() < 8 || b[0] != b'#' || b[6] != b':' || !b[1..4].iter().all(u8::is_ascii_digit) {
            continue;
        }
        let bar: u32 = line[1..4].parse().ok()?;
        let ch = &line[4..6];
        let data = &line[7..];
        match ch {
            "02" => {
                len.insert(bar, data.parse().ok()?);
            }
            "03" | "08" => return None,
            _ => {
                let origin = match ch {
                    "16" => 0,
                    "11" | "12" | "13" | "14" | "15" => ch.as_bytes()[1] - b'0',
                    "18" | "19" => ch.as_bytes()[1] - b'0' - 2,
                    _ => continue,
                };
                let k = data.len() / 2;
                for i in 0..k {
                    let s = &data[2 * i..2 * i + 2];
                    if s != "00" {
                        notes.push((bar, i as f64 / k as f64, origin, b36(s)));
                    }
                }
            }
        }
    }
    if bpm <= 0.0 || notes.is_empty() {
        return None;
    }
    let top = notes.iter().map(|n| n.0).max()? + 1;
    let mut start = vec![0.0f64; top as usize + 1];
    for m in 0..top as usize {
        start[m + 1] = start[m] + 4.0 * len.get(&(m as u32)).copied().unwrap_or(1.0);
    }
    notes.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap());
    let mut out: Vec<Group> = Vec::new();
    for (bar, at, origin, key) in notes {
        let beats = start[bar as usize] + 4.0 * len.get(&bar).copied().unwrap_or(1.0) * at;
        let ms = (beats * 60000.0 / bpm).round() as i64;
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
                ms,
                bar,
                slot,
                accent: (origin == 0) as u8 * 2,
                notes: vec![note],
            }),
        }
    }
    for g in &mut out {
        g.notes.sort_by_key(|n| n.origin);
    }
    Some((out, bpm))
}

fn write(out: &mut String, chart: usize, bpm: f64, groups: &[Group], lanes: &[Vec<Option<u8>>]) {
    for (g, l) in groups.iter().zip(lanes) {
        let on: Vec<String> = l.iter().flatten().map(|x| x.to_string()).collect();
        if !on.is_empty() {
            let beat = g.ms as f64 * bpm / 60000.0;
            writeln!(out, "{chart} {beat:.4} {}", on.join(",")).unwrap();
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = args.get(1).expect("a folder of BMS charts");
    let out_dir = std::path::Path::new(args.get(2).expect("an output folder"));
    let max: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(300);
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy().to_string();
            n.contains("_sp_") && (n.contains("another") || n.contains("hyper"))
        })
        .collect();
    files.sort();
    let mut charts = Vec::new();
    for p in files {
        let bytes = std::fs::read(&p).unwrap();
        if let Some((g, bpm)) = read(&String::from_utf8_lossy(&bytes)) {
            if g.len() >= 200 {
                charts.push((g, bpm));
            }
        }
        if charts.len() >= max {
            break;
        }
    }
    println!("{} charts", charts.len());
    std::fs::create_dir_all(out_dir).unwrap();
    let mut human = String::new();
    for (i, (g, bpm)) in charts.iter().enumerate() {
        // The scratch as the left trigger, keys 1-7 on lanes 1-6 and 7 (the
        // right trigger): only for scale, IIDX has no right trigger.
        let own: Vec<Vec<Option<u8>>> = g
            .iter()
            .map(|g| g.notes.iter().map(|n| Some(n.origin)).collect())
            .collect();
        write(&mut human, i, *bpm, g, &own);
    }
    std::fs::write(out_dir.join("human.txt"), human).unwrap();
    // Each preset, and some with the trigger layer (`tl`, B54) and the
    // vocabulary (`voc`, B55). A fourth argument names the runs to write
    // (`pat,pat+tl+voc`), else all.
    let only: Option<Vec<String>> = args
        .get(4)
        .map(|s| s.split(',').map(str::to_string).collect());
    let runs = [
        (Preset::Flow, false, false),
        (Preset::Song, false, false),
        (Preset::Neural, false, false),
        (Preset::NeuralRule, false, false),
        (Preset::Pattern, false, false),
        (Preset::Flow, true, false),
        (Preset::NeuralRule, true, false),
        (Preset::Pattern, true, false),
        (Preset::Pattern, false, true),
        (Preset::Pattern, true, true),
    ]
    .map(|(p, tl, voc)| (p, tl, voc, false))
    .into_iter()
    .chain([(Preset::Pattern, true, true, true)]);
    for (preset, tl, voc, dbl) in runs {
        let name = format!(
            "{}{}{}{}",
            preset.name(),
            if tl { "+tl" } else { "" },
            if voc { "+voc" } else { "" },
            if dbl { "+dbl" } else { "" }
        );
        if only.as_ref().is_some_and(|o| !o.contains(&name)) {
            continue;
        }
        let mut text = String::new();
        for (i, (g, bpm)) in charts.iter().enumerate() {
            let a = chart_arrange::Arrange {
                seed: i as u64 + 1,
                tl,
                voc,
                dbl,
                ..preset.arrange(8)
            };
            let kind = Source::Keys { lanes: 8 };
            // `dbl`: the second notes join their groups (they have no sound).
            let acc = accents(&a, kind, g);
            let mut g = g.clone();
            for (g, acc) in g.iter_mut().zip(acc) {
                if let Accent::Double(n) = acc {
                    g.notes.push(n);
                }
            }
            let lanes = arrange(&a, kind, 120, &g);
            write(&mut text, i, *bpm, &g, &lanes);
        }
        std::fs::write(out_dir.join(format!("{name}.txt")), text).unwrap();
        println!("{name}");
    }
}
