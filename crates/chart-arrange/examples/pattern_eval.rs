//! Measures arrangements of IIDX single play BMS charts against the charts
//! themselves, chunk by chunk (B47): how often a chunk whose sounds came
//! back (likeness over 0.9, within 8 bars) keeps its lanes, how often a
//! re-laned chunk with the same rhythm keeps the shape of the one just
//! before, quick notes on one hand (forced 따닥이), and lanes hit too soon.
//!
//! `cargo run --release -p chart-arrange --example pattern_eval -- <dir> [max]`
//! with `<dir>` holding `*_sp_*.bms` (`cs-disc`'s `chart_bms_dump`). With
//! `BEETLE_COPY_DB` naming a copy library (`copy::Library`), the copy
//! arrangement (`cp`) is measured too.

use chart_arrange::{arrange, Arrange, Group, Note, Preset, Source, BAR_SLOTS};
use std::collections::BTreeMap;

fn b36(s: &str) -> u16 {
    u16::from_str_radix(s, 36).unwrap_or(0)
}

/// The chart's groups (7 keys and the scratch as origin 0), or `None` when
/// its tempo changes.
fn read(text: &str) -> Option<Vec<Group>> {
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
    // A scratch is the leftmost note of its group.
    for g in &mut out {
        g.notes.sort_by_key(|n| n.origin);
    }
    Some(out)
}

#[derive(Default)]
struct Tally {
    back: usize,
    kept: usize,
    relaned: usize,
    shaped: usize,
    notes: usize,
    ddadak: usize,
    jack: usize,
    /// A lane hit again an eighth (of a 4/4 bar) or sooner, with another sound.
    jack8: usize,
    /// The copy library's chain likelihood (`copy::likelihood`), summed over
    /// charts.
    chain: f64,
    charts: usize,
    /// Single notes on the lane of the single note one (two) before, by
    /// whether the sound is the same: [same, of; other, of] for one and two back.
    sound_lane: [[usize; 4]; 2],
    /// Single notes whose sound is the single note before's, on its lane:
    /// [on it, of] by the gap: a 16th or less, an 8th, a quarter, more.
    by_gap: [[usize; 2]; 4],
    /// Notes with no lane (they play by themselves), of all.
    unplaced: usize,
    all: usize,
    /// Per chart: the left hand's share of the notes (triggers by side), the busiest main
    /// lane's share, the triggers' share of the notes (8 lanes).
    left: Vec<f64>,
    busiest: Vec<f64>,
    trig: Vec<f64>,
    /// 8 lanes: four-bar windows with trigger notes, and those with both.
    windows: usize,
    both_sides: usize,
    /// Notes on a lane hit an eighth or sooner before (all placed notes,
    /// as `scratch/review/djmax_modes.py` counts them).
    near_jacks: usize,
    /// Roles: per four-bar window, each sound with 4 or more placed notes there.
    /// [notes on its main hand, its main lane, of] summed over those sounds.
    role: [usize; 3],
    /// Sounds in two windows in a row (4+ notes in each): main hand kept, of.
    role_kept: [usize; 2],
    /// 8 lanes: groups that hit a trigger and all three keys beside it.
    hidden: usize,
}

/// Where the lanes go, against DJMAX's hand-made charts (`scratch/review`).
fn layout(t: &mut Tally, groups: &[Group], lanes: &[Vec<Option<u8>>], n: u8) {
    let trig = |l: u8| n == 8 && (l == 0 || l == 7);
    let half = if n == 8 { 4 } else { n / 2 };
    let mut per = [0usize; 8];
    let (mut tr, mut placed, mut left) = (0usize, 0usize, 0usize);
    let mut last = [i64::MIN / 2; 8];
    let mut win: std::collections::BTreeMap<u32, [bool; 2]> = Default::default();
    let first = groups.first().map_or(0, |g| g.bar);
    for (g, ls) in groups.iter().zip(lanes) {
        let at = g.bar as i64 * BAR_SLOTS as i64 + g.slot as i64;
        let m = ls.iter().flatten().fold(0u16, |m, &l| m | 1 << l);
        if n == 8 && (m & 0b1111 == 0b1111 || m & 0b1111_0000 == 0b1111_0000) {
            t.hidden += 1;
        }
        for l in ls {
            t.all += 1;
            let Some(l) = *l else {
                t.unplaced += 1;
                continue;
            };
            placed += 1;
            left += (l < half) as usize;
            t.near_jacks += (at - last[l as usize] <= BAR_SLOTS as i64 / 8) as usize;
            if trig(l) {
                tr += 1;
                let w = win.entry((g.bar - first) / 4).or_default();
                w[(l == 7) as usize] = true;
            } else {
                per[l as usize] += 1;
            }
            last[l as usize] = at;
        }
    }
    roles(t, groups, lanes, half);
    let main: usize = per.iter().sum();
    if main > 0 {
        t.left.push(left as f64 / placed as f64);
        t.busiest
            .push(*per.iter().max().unwrap_or(&0) as f64 / main as f64);
    }
    if n == 8 && placed > 0 {
        t.trig.push(tr as f64 / placed as f64);
        t.windows += win.len();
        t.both_sides += win.values().filter(|w| w[0] && w[1]).count();
    }
}

/// Does a sound keep its hand and lane through a four-bar window, and its
/// hand into the next window? Triggers count by their side.
fn roles(t: &mut Tally, groups: &[Group], lanes: &[Vec<Option<u8>>], half: u8) {
    use std::collections::BTreeMap;
    let first = groups.first().map_or(0, |g| g.bar);
    // window -> sound -> notes per lane
    let mut win: BTreeMap<u32, BTreeMap<u16, [usize; 8]>> = BTreeMap::new();
    for (g, ls) in groups.iter().zip(lanes) {
        let w = win.entry((g.bar - first) / 4).or_default();
        for (note, l) in g.notes.iter().zip(ls) {
            if let Some(l) = *l {
                w.entry(note.key).or_default()[l as usize] += 1;
            }
        }
    }
    let mut prev: Option<(u32, BTreeMap<u16, u8>)> = None;
    for (&w, sounds) in &win {
        let mut hands = BTreeMap::new();
        for (&k, per) in sounds {
            let all: usize = per.iter().sum();
            if all < 4 {
                continue;
            }
            let left: usize = per[..half as usize].iter().sum();
            t.role[0] += left.max(all - left);
            t.role[1] += per.iter().max().unwrap();
            t.role[2] += all;
            hands.insert(k, (left * 2 < all) as u8);
        }
        if let Some((pw, ph)) = &prev {
            if *pw + 1 == w {
                for (k, h) in &hands {
                    if let Some(p) = ph.get(k) {
                        t.role_kept[0] += (p == h) as usize;
                        t.role_kept[1] += 1;
                    }
                }
            }
        }
        prev = Some((w, hands));
    }
}

/// The 10th, 50th and 90th percentiles of `v`, in percent.
fn spread(v: &[f64]) -> (f64, f64, f64) {
    if v.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let mut v = v.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| 100.0 * v[((v.len() - 1) as f64 * q).round() as usize];
    (at(0.1), at(0.5), at(0.9))
}

fn measure(t: &mut Tally, groups: &[Group], lanes: &[Vec<Option<u8>>], n: u8) {
    layout(t, groups, lanes, n);
    if let Some(c) = chart_arrange::copy::likelihood(n, groups, lanes) {
        t.chain += c;
        t.charts += 1;
    }
    let placed: Vec<(u8, u16, i64)> = groups
        .iter()
        .zip(lanes)
        .filter(|(g, _)| g.notes.len() == 1)
        .filter_map(|(g, l)| {
            l[0].map(|x| {
                (
                    x,
                    g.notes[0].key,
                    g.bar as i64 * BAR_SLOTS as i64 + g.slot as i64,
                )
            })
        })
        .collect();
    for w in placed.windows(2) {
        let ((l1, k1, t1), (l0, k0, t0)) = (w[0], w[1]);
        if k0 == k1 {
            let gap = t0 - t1;
            let b = BAR_SLOTS as i64;
            let i = [b / 16, b / 8, b / 4]
                .iter()
                .position(|&x| gap <= x)
                .unwrap_or(3);
            t.by_gap[i][0] += (l0 == l1) as usize;
            t.by_gap[i][1] += 1;
        }
    }
    let singles: Vec<(u8, u16)> = placed.iter().map(|&(l, k, _)| (l, k)).collect();
    for w in singles.windows(3) {
        let ((l2, k2), (l1, k1), (l0, k0)) = (w[0], w[1], w[2]);
        let s = &mut t.sound_lane[0];
        let i = if k0 == k1 { 0 } else { 2 };
        s[i] += (l0 == l1) as usize;
        s[i + 1] += 1;
        if k0 != k1 {
            let s = &mut t.sound_lane[1];
            let i = if k0 == k2 { 0 } else { 2 };
            s[i] += (l0 == l2) as usize;
            s[i + 1] += 1;
        }
    }
    let half = BAR_SLOTS / 2;
    type Chunk = (u32, Vec<(u16, u16)>, Vec<(u16, Option<u8>)>);
    let mut chunks: Vec<Chunk> = Vec::new();
    for (g, l) in groups.iter().zip(lanes) {
        let c = g.bar * 2 + (g.slot / half) as u32;
        if chunks.last().map(|x| x.0) != Some(c) {
            chunks.push((c, Vec::new(), Vec::new()));
        }
        let ch = chunks.last_mut().unwrap();
        let at = g.slot % half;
        for (note, &lane) in g.notes.iter().zip(l) {
            ch.1.push((at, note.key));
            ch.2.push((at, lane));
        }
    }
    for ch in &mut chunks {
        ch.1.sort_unstable();
        ch.2.sort_unstable();
    }
    let like = |a: &[(u16, u16)], b: &[(u16, u16)]| {
        let both = a.iter().filter(|x| b.contains(x)).count();
        both as f64 / (a.len() + b.len() - both).max(1) as f64
    };
    let shape = |v: &[(u16, Option<u8>)]| -> Vec<i32> {
        v.windows(2)
            .map(|w| match (w[0].1, w[1].1) {
                (Some(a), Some(b)) => (b as i32 - a as i32).signum(),
                _ => 9,
            })
            .collect()
    };
    for i in 0..chunks.len() {
        let (c, ref k, ref l) = chunks[i];
        let back = (0..i)
            .rev()
            .take_while(|&j| c - chunks[j].0 <= 16)
            .find(|&j| like(k, &chunks[j].1) > 0.9);
        if let Some(j) = back {
            t.back += 1;
            t.kept += (chunks[j].2 == *l) as usize;
        }
        // The chunk just before with the same rhythm but other lanes.
        let rhythm = |v: &[(u16, Option<u8>)]| v.iter().map(|x| x.0).collect::<Vec<_>>();
        if let Some(j) = (0..i)
            .rev()
            .take_while(|&j| c - chunks[j].0 <= 8)
            .find(|&j| rhythm(&chunks[j].2) == rhythm(l))
        {
            if chunks[j].2 != *l && l.len() >= 3 {
                t.relaned += 1;
                let (a, b) = (shape(&chunks[j].2), shape(l));
                let neg: Vec<i32> = a.iter().map(|x| if *x == 9 { 9 } else { -x }).collect();
                t.shaped += (a == b || neg == b) as usize;
            }
        }
    }
    let mut hit: [(i64, u16); 16] = [(i64::MIN / 4, 0); 16];
    for (g, l) in groups.iter().zip(lanes) {
        let at = g.bar as i64 * BAR_SLOTS as i64 + g.slot as i64;
        for (note, lane) in g.notes.iter().zip(l) {
            if let Some(x) = *lane {
                let (t0, k0) = hit[x as usize];
                if at - t0 <= BAR_SLOTS as i64 / 8 && k0 != note.key {
                    t.jack8 += 1;
                }
                hit[x as usize] = (at, note.key);
            }
        }
    }
    let hand = |x: u8| (x as usize * 2 >= n as usize) as u8;
    let mut last = [i64::MIN / 4; 16];
    let mut prev: Option<(i64, u8)> = None;
    for (g, l) in groups.iter().zip(lanes) {
        let on: Vec<u8> = l.iter().flatten().copied().collect();
        t.notes += on.len();
        for &x in &on {
            if g.ms - last[x as usize] < 120 {
                t.jack += 1;
            }
            last[x as usize] = g.ms;
        }
        if on.len() == 1 {
            if let Some((ms, h)) = prev {
                if g.ms - ms < 90 && h == hand(on[0]) && on[0] != 0 && on[0] + 1 != n {
                    t.ddadak += 1;
                }
            }
            prev = Some((g.ms, hand(on[0])));
        } else if !on.is_empty() {
            prev = None;
        }
    }
}

/// `f` over each chart, on all the cores, in the charts' order.
fn par_map<T: Send>(charts: &[Vec<Group>], f: impl Fn(usize, &Vec<Group>) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<(usize, T)> = std::thread::scope(|s| {
        let hands: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(g) = charts.get(i) else { break };
                        mine.push((i, f(i, g)));
                    }
                    mine
                })
            })
            .collect();
        hands.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    out.sort_by_key(|x| x.0);
    out.into_iter().map(|x| x.1).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = args.get(1).expect("a folder of BMS charts");
    let max: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(300);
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
        let text = String::from_utf8_lossy(&bytes);
        if let Some(g) = read(&text) {
            if g.len() >= 200 {
                charts.push(g);
            }
        }
        if charts.len() >= max {
            break;
        }
    }
    println!("{} charts", charts.len());
    let pct = |a: usize, b: usize| 100.0 * a as f64 / b.max(1) as f64;
    let report = |name: &str, t: &Tally| {
        let [a, b] = t.sound_lane;
        println!(
            "{:16} same lane as the note before: same sound {:5.1}%  other {:5.1}%   as two before (other between): same sound {:5.1}%  other {:5.1}%",
            "",
            pct(a[0], a[1]),
            pct(a[2], a[3]),
            pct(b[0], b[1]),
            pct(b[2], b[3])
        );
        let (l10, l50, l90) = spread(&t.left);
        let (_, b50, _) = spread(&t.busiest);
        let (t10, t50, t90) = spread(&t.trig);
        println!(
            "{:16} no lane {:4.2}%  left hand {:.0}% ({:.0}-{:.0})  busiest main lane {:.1}%  jacks <=8th {:.1}%  triggers {:.1}% ({:.1}-{:.1}), both sides in {:.0}% of 4-bar windows, hidden trigger chords {}",
            "",
            pct(t.unplaced, t.all),
            l50,
            l10,
            l90,
            b50,
            pct(t.near_jacks, t.all - t.unplaced),
            t50,
            t10,
            t90,
            pct(t.both_sides, t.windows),
            t.hidden
        );
        println!(
            "{:16} roles in 4 bars: sound on its main hand {:5.1}%  on its main lane {:5.1}%   main hand kept into the next 4 bars {:5.1}%",
            "",
            pct(t.role[0], t.role[2]),
            pct(t.role[1], t.role[2]),
            pct(t.role_kept[0], t.role_kept[1])
        );
        let g = t.by_gap;
        println!(
            "{:16} same sound, same lane by gap: 16th {:5.1}%  8th {:5.1}%  quarter {:5.1}%  longer {:5.1}%",
            "",
            pct(g[0][0], g[0][1]),
            pct(g[1][0], g[1][1]),
            pct(g[2][0], g[2][1]),
            pct(g[3][0], g[3][1])
        );
        println!(
            "{name:<16} sounds back, same lanes {:5.1}%   re-laned, shape kept {:5.1}%   ddadak {:5.2}%   jack {:5.2}%   jack8 {:5.2}%   chain {:6.3}",
            pct(t.kept, t.back),
            pct(t.shaped, t.relaned),
            pct(t.ddadak, t.notes),
            pct(t.jack, t.notes),
            pct(t.jack8, t.notes),
            t.chain / t.charts.max(1) as f64
        );
    };
    if let Ok(path) = std::env::var("BEETLE_COPY_DB") {
        let lib = chart_arrange::copy::Library::parse(&std::fs::read_to_string(path).unwrap());
        println!(
            "copy library: {} / {} / {} charts at 4 / 6 / 8 lanes",
            lib.charts(4),
            lib.charts(6),
            lib.charts(8)
        );
        chart_arrange::copy::install(lib);
    } else if let Ok(path) = std::env::var("COPY_MODEL") {
        // A model `copy_export` wrote, in place of the one built in.
        let bytes = std::fs::read(path).unwrap();
        chart_arrange::copy::install(chart_arrange::copy::Library::from_model(&bytes).unwrap());
    } else {
        // The model built into the crate.
        chart_arrange::copy::load_default();
    }
    let mut human = Tally::default();
    for g in &charts {
        let own: Vec<Vec<Option<u8>>> = g
            .iter()
            .map(|g| g.notes.iter().map(|n| Some(n.origin)).collect())
            .collect();
        measure(&mut human, g, &own, 8);
    }
    report("IIDX (human)", &human);
    // `LANES=8` and `PRESETS=copy,flow` measure only those.
    let only = |var: &str, x: &str| {
        std::env::var(var).map_or(true, |v| v.split(',').any(|w| w.trim() == x))
    };
    for lanes in [6u8, 8] {
        if !only("LANES", &lanes.to_string()) {
            continue;
        }
        for (name, preset) in [
            ("flow", Preset::Flow),
            ("nn+rule", Preset::NeuralRule),
            ("pattern", Preset::Pattern),
            ("copy", Preset::Copy),
            ("orig", Preset::Original),
        ] {
            if !only("PRESETS", name) {
                continue;
            }
            let mut t = Tally::default();
            let outs = par_map(&charts, |i, g| {
                let a = Arrange {
                    seed: i as u64 + 1,
                    ..preset.arrange(lanes)
                };
                let one = std::time::Instant::now();
                let out = arrange(&a, Source::Keys { lanes: 8 }, 120, g);
                (out, one.elapsed())
            });
            let mut slowest = std::time::Duration::ZERO;
            let mut total = std::time::Duration::ZERO;
            for (g, (out, took)) in charts.iter().zip(&outs) {
                slowest = slowest.max(*took);
                total += *took;
                measure(&mut t, g, out, lanes);
            }
            report(&format!("{lanes}K {name}"), &t);
            println!(
                "{:16} arranging: {:.0} ms a chart on average, {:.0} ms the slowest",
                "",
                total.as_secs_f64() * 1000.0 / charts.len().max(1) as f64,
                slowest.as_secs_f64() * 1000.0
            );
            if preset == Preset::Copy && chart_arrange::copy::library().is_some() {
                let mut sum = chart_arrange::copy::Stats::default();
                let stats = par_map(&charts, |i, g| {
                    let a = Arrange {
                        seed: i as u64 + 1,
                        ..preset.arrange(lanes)
                    };
                    chart_arrange::copy::stats(&a, Source::Keys { lanes: 8 }, 120.0, g)
                });
                for st in stats.into_iter().flatten() {
                    for k in 0..4 {
                        sum.copied[k] += st.copied[k];
                    }
                    sum.went_on += st.went_on;
                    sum.repeated += st.repeated;
                    sum.single += st.single;
                }
                let all = sum.copied.iter().sum::<usize>() + sum.repeated + sum.single;
                println!(
                    "{:16} copied bar {:4.1}%  half {:4.1}%  quarter {:4.1}%  eighth {:4.1}%   (went on {:4.1}%)   repeated {:4.1}%   single {:4.1}%",
                    "",
                    pct(sum.copied[0], all),
                    pct(sum.copied[1], all),
                    pct(sum.copied[2], all),
                    pct(sum.copied[3], all),
                    pct(sum.went_on, all),
                    pct(sum.repeated, all),
                    pct(sum.single, all)
                );
            }
        }
    }
}
