//! Keyboard arrangements of charts (B29): the same song with the notes on
//! lanes chosen again so a keyboard can play them at another key count
//! (`docs/plans/2026-11-10-gfdm-keyboard-arrange-plan.md`). It began with
//! GuitarFreaks & DrumMania charts (`Source::Drums`, `Source::Strings`) and
//! takes any keyboard chart too (`Source::Keys`: BMS, IIDX, pop'n).
//!
//! The crate has no dependencies and knows no chart format: the caller
//! hands it notes in groups (`Group`, `Note`) and gets a lane for each back
//! (`arrange`), which it writes into its own chart.
//!
//! An arrangement is a lane count (4, 6 or 8) and a set of features, each a
//! rule that can be switched on or off, plus a seed. The lanes come from a
//! search over the notes in time order (a beam over the lowest cost
//! placements); the costs are a lane hit again too soon, the part's liked
//! lanes, lanes and hands used unevenly, and seeded noise. The same chart,
//! features and seed always give the same lanes.
//!
//! On eight lanes the two outer lanes are drawn as bars over the three keys
//! beside them, so an outer lane never plays together with all three of its
//! keys (`hides`): one of the four notes leaves the lanes.
//!
//! No sound is lost: a note taken off the lanes (thinned, or more at once
//! than there are lanes) still plays, by itself. Notes of the other parts
//! (which play by themselves in the original) can be brought onto the lanes
//! (`mix`); their times and sounds are those of the other part's own chart.
//!
//! The arrangement is written into chart keys as `@<N>k[+<feature>...]`:
//!
//! | feature | meaning |
//! |---|---|
//! | `auto` | the features are chosen for the chart (`auto`): by its part, lane count and how dense it is. Written alone |
//! | `pitch` | guitar and bass: low notes to the left, high to the right, within a phrase. Without it, the frets spread over the lanes |
//! | `home` | drums: each drum has its own lane (a table per lane count). Without it, no drum likes a lane |
//! | `stick` | drums: a drum hit again quickly goes between its lane and the one next to it |
//! | `trill` | a sound or drum hit again quickly goes to a lane next to the last one |
//! | `bal` | lanes and hands used unevenly cost more |
//! | `hand` | quick notes that stay on one hand cost more the longer they do: fast runs go between the hands |
//! | `vary` | a bar that comes back as it was gets its lanes laid out differently (by the seed) |
//! | `edge` | 8K: the two outer lanes take only accents (cymbals, kicks and long or chord notes on strong beats), seldom |
//! | `split` | two notes together go one to each hand, and (6K, 8K) not on lanes side by side; on 4K keyboard charts not in a quick run of pairs |
//! | `jj` | a sound hit twice quickly stays on its lane (a double); a third hit moves |
//! | `fig` | a sound hit four times or more quickly is laid out as a figure a beat long (stairs, a bent stair, a zigzag, a trill), one figure a bar |
//! | `motif` | a bar that comes back is played with the same hands as the first time; the lanes may differ |
//! | `acc` | guitar and bass: two notes together where the drums hit hard, one where nothing does |
//! | `even` | guitar and bass: notes together are sized so the keys a second stay level: one note where the notes come fastest, never two quick groups of notes together in a row, and two notes on the beats of a slow passage |
//! | `trig` | 8K: the two outer lanes take the accents on the beat (snares and cymbals; long or hard-hit low notes), side to side. Instead of `edge` |
//! | `pat` | the song in half-bar chunks (B47, `pattern`): a chunk whose sounds came before keeps their lanes, one whose rhythm came just before moves that shape, a new one takes a pattern (chords between the hands, stairs, a zigzag, a trill); then rules mend lanes hit too soon, held lanes and two very quick notes on one hand; 8K outer lanes are triggers only. The others but `j<ms>` and `s<seed>` mean nothing with it |
//! | `nn7` | the neural arrangement: a network trained on hand-made charts picks the lanes, reading the original lanes of a keyboard chart and (4K, 6K) its key sounds (`nn` to `nn6` read as it); the others below mean nothing with it but `rule` and `j<ms>` |
//! | `rule` | with `nn7`: a beam search mixes rule costs into the network's odds: a lane hit again sooner than `j<ms>`, more than two quick groups on one hand |
//! | `sect` | the song in phrases of four bars (B45): drums are not searched: each drum keeps its own lane through the song and the one beside it for a quick hit again (`sect_drums`); 8K cymbals are triggers (`trig`) only on a phrase's first beat in its calmest phrases, on the half bars in the middle ones, everywhere in the loudest; other parts get the triggers so, through the search; a drum fill at a phrase's end runs across the lanes left to right. Returning bars are not turned (`vary`) |
//! | `flip` | the sound that keeps the beat in a bar (the kick) goes to the other side of the lanes every other time its places in a bar come back; the bar's other notes stay |
//! | `tl` | 8K: the triggers as a layer of their own (B54, `trigger`), over the lanes the other features chose: each phrase's steady off-beat sound goes to the triggers as trills (filled out by other notes between its hits; alone, with a note on the same hand in stairs, or on the other hand), pairs, or both triggers together on a bar's first beat; the other notes leave the outer lanes |
//! | `voc` | with `pat`: a busy chunk (four groups or more in half a bar) whose keyboard original is scattered is laid as a figure of the vocabulary (B55, `docs/specs/arrange_pattern_vocabulary.md`): stairs, a bent stair, a trill, a zigzag, an anchor; chords as split stairs (`13 24 35`) or a jumptrill (`14 25 14 25`), from two groups of chords and on into the next half bar; a rhythm or chunk that comes back is sometimes played mirrored; with `tl`, the trigger layer's notes are decided first (`trigger::plan`) and the chunks laid around them, and a main note on the lane hit a sixteenth before moves within its hand |
//! | `dbl` | with `pat`, 8K keyboard charts: a single note sometimes gets a second note with no sound of its own (B54, `double`, through `added_notes`, which the caller adds to the group), more on the stronger places of the bar; never two quick groups in a row. With `tl` and `voc`, some slow trigger streams (an eighth or more apart, not fillable into a trill) go on both triggers, each hit given a second note for the other trigger and, by run, nothing, a chord of one note a hand (25, 16, 34...) or a one-note stair on the main lanes under it |
//! | `orig` | the original's lanes carried over (`orig`): a 7 key chart onto 6 or 8 lanes, a 5 key chart onto 6, each key keeping its place among the others, under one map for the chart (neighbour keys share a lane); a clash moves to the nearest free lane. On 8 lanes the triggers are a layer: the scratch, a chord's outermost key, both on a big chord on a strong beat. Other charts and 4 lanes are laid as `cp`. The others but `j<ms>` and `s<seed>` mean nothing with it |
//! | `int` | the intent arrangement (B58, `intent`), 8K keyboard charts: the keys call, the triggers answer. Sounds with a clear pitch go on the keys, higher further right against the bar's middle pitch, a melody running one way as stairs; sounds without one, and a few low stabs between a melody's notes, answer on the triggers, a bar's first half left and second half right; a roll trills between the triggers, the scratch is a trigger; a sound that keeps the beat plays by itself (on the keys only where nothing else calls); early in the song and over keys moving in sixteenths, rolls trill on the eighths. Other lane counts and GFDM parts are laid as `auto`. The others but `j<ms>` mean nothing with it |
//! | `cp` | lanes copied from hand-made charts a bar, half, quarter or eighth at a time (`copy`, after TCP): the piece with the same places and note counts, going on from the last copy where it can; needs a library (`copy::install`), else laid as `pat`. The others but `j<ms>` and `s<seed>` mean nothing with it |
//! | `j<ms>` | the shortest time between two hits on one lane (default by difficulty) |
//! | `run<2-6>` | with `hand`: this many quick notes may stay on one hand before it costs |
//! | `d<ms>` | the shortest time between two played notes: denser notes leave the lanes (and play by themselves), weak beats first |
//! | `mix<1-9>` | brings the other parts' notes onto the lanes where the part rests; more the higher |
//! | `r<0-9>` | how much seeded noise goes into the costs; 0 none |
//! | `s<seed>` | the seed (decimal); means nothing without `r` or `vary` |
//!
//! Keyboard charts are searched with four more costs, always on: a hand's
//! single notes going back and forth between two lanes about a sixteenth
//! apart cost after four (a one-hand trill, `hand_trills`); a lane hit about
//! every eighth costs after four hits (an anchor; not one sound kept on its
//! lane); and on 4K two notes together split between the hands right after
//! another quick pair split so (both hands trilling: 13 24 13) cost more
//! than one hand each in turn (12 34), as hand-made 4K charts lay it; and
//! a lane hit about an eighth before costs for another sound and less than
//! nothing for the same one (an instrument's pitch, `intent::voices`): a
//! jack of one sound is how hand-made charts with key sounds jack.

/// The 8K neural arrangement's long triggers (`side`, B42); off since B45.
const SIDES_ON: bool = false;

/// Lane counts an arrangement can have.
pub const LANE_COUNTS: [u8; 3] = [4, 6, 8];
/// The most noise an arrangement takes (`r`).
pub const MAX_NOISE: u8 = 9;
/// The most of the other parts an arrangement brings in (`mix`).
pub const MAX_MIX: u8 = 9;
/// The longest one-hand run `run` lets through.
pub const MAX_RUN: u8 = 6;
/// Places in a bar `Group::slot` counts.
pub const BAR_SLOTS: u16 = 960;
/// A hash of this crate's sources, made when it is built (`build.rs`). A
/// reader plugin built with other arranging code reports another stamp
/// (`source_api::SourceReader::arrange_stamp`).
pub const SOURCE_STAMP: u64 = include!(concat!(env!("OUT_DIR"), "/stamp.rs"));

pub mod copy;
mod double;
mod intent;
mod nn;
mod orig;
mod pattern;
mod side;
pub mod sound;
pub mod trigger;
pub use nn::Sounds;
pub use side::Side;

/// How a chart is laid out again. Two arrangements that are equal give the
/// same lanes; `key` writes each in one way only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Arrange {
    /// 4, 6 or 8.
    pub lanes: u8,
    /// The features are chosen for each chart (`auto`); the others here
    /// mean nothing.
    pub auto: bool,
    pub pitch: bool,
    pub home: bool,
    pub stick: bool,
    pub trill: bool,
    pub bal: bool,
    pub hand: bool,
    pub vary: bool,
    pub edge: bool,
    pub split: bool,
    pub jj: bool,
    pub fig: bool,
    pub motif: bool,
    pub acc: bool,
    pub trig: bool,
    pub even: bool,
    pub flip: bool,
    /// The song in phrases (`sect`, B45).
    pub sect: bool,
    /// The song laid out chunk by chunk (B47, `pattern`).
    pub pat: bool,
    /// The neural arrangement (`nn`): a network trained on hand-made 4K, 6K
    /// and 8K charts places the notes, drawn with `seed`; the other
    /// features mean nothing with it.
    pub nn: bool,
    /// With `nn`: the rule costs (a lane hit again too soon, long runs on
    /// one hand) mixed into the network's scores
    /// in a beam search (`rule`, B39).
    pub rule: bool,
    /// Guitar and bass: a note whose sound is held long becomes a long note
    /// (`ln`); `auto` turns it on for them.
    pub ln: bool,
    /// 8K: the triggers are a layer of their own (`tl`, B54, `trigger`):
    /// laid over the other features' lanes.
    pub tl: bool,
    /// With `pat`: busy chunks laid as figures of the vocabulary, mirrored
    /// repeats, and (with `tl`) no quick jacks (`voc`, B55).
    pub voc: bool,
    /// With `pat`, 8K keyboard charts: single notes sometimes get a second,
    /// soundless note (`dbl`, B54, `added_notes`).
    pub dbl: bool,
    /// Lanes copied from hand-made charts (`cp`, `copy`).
    pub copy: bool,
    /// The original's lanes carried over (`orig`, `orig`): 7 keys to 6 or
    /// 8 lanes, 5 keys to 6; other charts are copied (`copy`).
    pub orig: bool,
    /// The keys call, the triggers answer (`int`, B58, `intent`): 8K
    /// keyboard charts; others are laid as `auto`.
    pub intent: bool,
    /// With `hand`: how many quick groups may stay on one hand at no cost
    /// (2..=`MAX_RUN`); 0 the plain `hand` (one).
    pub run: u8,
    /// The shortest time between two hits on one lane, ms; `None` the
    /// difficulty's default (`default_jack_ms`).
    pub jack_ms: Option<u16>,
    /// The shortest time between two played notes, ms; `None` keeps all.
    pub thin_ms: Option<u16>,
    /// How much of the other parts comes onto the lanes, 0..=`MAX_MIX`.
    pub mix: u8,
    /// Noise in the costs, 0..=`MAX_NOISE`.
    pub noise: u8,
    pub seed: u64,
}

/// Which kind of part an arrangement is for: features of the other kind
/// mean nothing and are dropped (`Arrange::for_part`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// GuitarFreaks & DrumMania drums.
    Drums,
    /// GuitarFreaks & DrumMania guitar or bass.
    Strings,
    /// A keyboard chart of this many lanes (BMS, IIDX, pop'n): a note's
    /// `origin` is its lane from the left, the scratch lane with the keys.
    /// A double play chart is one chart of both sides' lanes (12 or 16).
    Keys { lanes: u8 },
}

impl Arrange {
    /// The arrangement with only what changes the lanes of `kind` kept: so
    /// two keys that give the same chart are one key.
    pub fn for_part(mut self, kind: Source) -> Self {
        if self.auto {
            return Arrange {
                lanes: self.lanes,
                auto: true,
                ..Default::default()
            };
        }
        if self.intent {
            return Arrange {
                lanes: self.lanes,
                intent: true,
                jack_ms: self.jack_ms,
                ..Default::default()
            };
        }
        if self.orig {
            return Arrange {
                lanes: self.lanes,
                orig: true,
                jack_ms: self.jack_ms,
                seed: self.seed,
                ..Default::default()
            };
        }
        if self.copy {
            return Arrange {
                lanes: self.lanes,
                copy: true,
                jack_ms: self.jack_ms,
                seed: self.seed,
                ..Default::default()
            };
        }
        if self.pat {
            return Arrange {
                lanes: self.lanes,
                pat: true,
                tl: self.tl && self.lanes == 8,
                voc: self.voc,
                dbl: self.dbl && self.lanes == 8 && matches!(kind, Source::Keys { .. }),
                jack_ms: self.jack_ms,
                seed: self.seed,
                ..Default::default()
            };
        }
        if self.nn {
            return Arrange {
                lanes: self.lanes,
                nn: true,
                rule: self.rule,
                tl: self.tl && self.lanes == 8,
                jack_ms: self.jack_ms.filter(|_| self.rule),
                seed: self.seed,
                ..Default::default()
            };
        }
        self.voc = false;
        self.dbl = false;
        if kind != Source::Strings {
            self.ln = false;
        }
        match kind {
            Source::Drums => {
                self.pitch = false;
                self.acc = false;
                self.even = false;
            }
            Source::Strings => {
                self.home = false;
                self.stick = false;
            }
            Source::Keys { .. } => {
                self.pitch = false;
                self.home = false;
                self.stick = false;
                self.acc = false;
                self.even = false;
            }
        }
        if self.lanes != 8 {
            self.edge = false;
            self.trig = false;
            self.tl = false;
        }
        if self.trig {
            self.edge = false;
        }
        if self.sect {
            self.vary = false;
        }
        if !self.hand || self.run < 2 {
            self.run = 0;
        }
        if self.noise == 0 && !self.vary && !self.fig && !self.nn {
            self.seed = 0;
        }
        self
    }

    /// `<N>k[+feature...]`, the features in a fixed order (without the `@`).
    pub fn key(&self) -> String {
        let mut out = format!("{}k", self.lanes);
        if self.auto {
            return out + "+auto";
        }
        for (on, name) in [
            (self.intent, "int"),
            (self.orig, "orig"),
            (self.copy, "cp"),
            (self.pat, "pat"),
            (self.nn, "nn7"),
            (self.rule, "rule"),
            (self.pitch, "pitch"),
            (self.home, "home"),
            (self.stick, "stick"),
            (self.trill, "trill"),
            (self.bal, "bal"),
            (self.hand, "hand"),
            (self.vary, "vary"),
            (self.edge, "edge"),
            (self.split, "split"),
            (self.jj, "jj"),
            (self.fig, "fig"),
            (self.motif, "motif"),
            (self.acc, "acc"),
            (self.trig, "trig"),
            (self.even, "even"),
            (self.flip, "flip"),
            (self.sect, "sect"),
            (self.ln, "ln"),
            (self.tl, "tl"),
            (self.voc, "voc"),
            (self.dbl, "dbl"),
        ] {
            if on {
                out += "+";
                out += name;
            }
        }
        if let Some(j) = self.jack_ms {
            out += &format!("+j{j}");
        }
        if let Some(d) = self.thin_ms {
            out += &format!("+d{d}");
        }
        if self.run >= 2 {
            out += &format!("+run{}", self.run);
        }
        if self.mix > 0 {
            out += &format!("+mix{}", self.mix);
        }
        if self.noise > 0 {
            out += &format!("+r{}", self.noise);
        }
        if self.seed != 0
            && (self.noise > 0
                || self.vary
                || self.fig
                || self.nn
                || self.pat
                || self.copy
                || self.orig)
        {
            out += &format!("+s{}", self.seed);
        }
        out
    }

    /// The arrangement `key` writes (without the `@`), features in any order.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('+');
        let lanes: u8 = parts.next()?.strip_suffix('k')?.parse().ok()?;
        if !LANE_COUNTS.contains(&lanes) {
            return None;
        }
        let mut a = Arrange {
            lanes,
            ..Default::default()
        };
        let number = |s: &str| -> Option<u64> {
            (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                .then(|| s.parse().ok())
                .flatten()
        };
        for p in parts {
            match p {
                "auto" => a.auto = true,
                // "nn" to "nn4" are earlier models (before B38, B40, B41, B43), read
                // as today's.
                "nn" | "nn2" | "nn3" | "nn4" | "nn5" | "nn6" | "nn7" => a.nn = true,
                "rule" => a.rule = true,
                "pat" => a.pat = true,
                "cp" => a.copy = true,
                "orig" => a.orig = true,
                "int" => a.intent = true,
                "pitch" => a.pitch = true,
                "home" => a.home = true,
                "stick" => a.stick = true,
                "trill" => a.trill = true,
                "bal" => a.bal = true,
                "hand" => a.hand = true,
                "vary" => a.vary = true,
                "edge" => a.edge = true,
                "split" => a.split = true,
                "jj" => a.jj = true,
                "fig" => a.fig = true,
                "motif" => a.motif = true,
                "acc" => a.acc = true,
                "trig" => a.trig = true,
                "even" => a.even = true,
                "flip" => a.flip = true,
                "sect" => a.sect = true,
                "ln" => a.ln = true,
                "tl" => a.tl = true,
                "voc" => a.voc = true,
                "dbl" => a.dbl = true,
                _ => {
                    if let Some(m) = p.strip_prefix("run") {
                        a.run = number(m).filter(|m| (2..=MAX_RUN as u64).contains(m))? as u8;
                        continue;
                    }
                    if let Some(m) = p.strip_prefix("mix") {
                        a.mix = number(m).filter(|&m| m <= MAX_MIX as u64)? as u8;
                        continue;
                    }
                    let (head, num) = p.split_at(p.char_indices().nth(1)?.0);
                    let num = number(num)?;
                    let ms = || u16::try_from(num).ok().filter(|&v| v > 0);
                    match head {
                        "j" => a.jack_ms = Some(ms()?),
                        "d" => a.thin_ms = Some(ms()?),
                        "r" => a.noise = (num <= MAX_NOISE as u64).then_some(num as u8)?,
                        "s" => a.seed = num,
                        _ => return None,
                    }
                }
            }
        }
        Some(a)
    }
}

/// A named set of features.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Preset {
    /// Like a hand-made keyboard chart: a few quick notes may stay on one
    /// hand, two notes together go to both hands, doubles stay on a lane,
    /// the kick changes sides when its bar comes back,
    /// quick repeats make figures, returning bars keep their hands, and
    /// guitar chords follow the drums' accents and keep the load level.
    Flow,
    /// Quick notes go strictly between the hands, no lane is hit twice
    /// quickly.
    Alternate,
    /// `Flow` with notes closer than 150 ms thinned to sounds.
    Easy,
    /// `Flow` with the other parts' notes brought in where the part rests.
    Session,
    /// `Flow` laid out by the song's phrases (`sect`): one drum layout,
    /// triggers where the song is loud, fills across the lanes.
    Song,
    /// The neural arrangement (`nn`).
    Neural,
    /// The neural arrangement with the rule costs mixed in (`nn+rule`).
    NeuralRule,
    /// Chunk by chunk (`pat`, B47): repeated sounds keep their lanes, new
    /// ones take a pattern, busy ones a figure of the vocabulary (`voc`,
    /// B55); on 8K the trigger layer and accent doubles (`tl`, `dbl`, B54).
    Pattern,
    /// Lanes copied from hand-made charts (`cp`).
    Copy,
    /// The original's lanes carried over (`orig`).
    Original,
    /// The keys call, the triggers answer (`int`, B58).
    Intent,
}

impl Preset {
    pub const ALL: [Preset; 11] = [
        Preset::Intent,
        Preset::Original,
        Preset::Copy,
        Preset::Pattern,
        Preset::Flow,
        Preset::Song,
        Preset::Alternate,
        Preset::Easy,
        Preset::Session,
        Preset::Neural,
        Preset::NeuralRule,
    ];

    /// The name in `config.dat`.
    pub fn name(self) -> &'static str {
        match self {
            Preset::Flow => "flow",
            Preset::Alternate => "alt",
            Preset::Easy => "easy",
            Preset::Session => "session",
            Preset::Song => "song",
            Preset::Neural => "nn",
            Preset::NeuralRule => "nnr",
            Preset::Pattern => "pat",
            Preset::Copy => "cp",
            Preset::Original => "orig",
            Preset::Intent => "int",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }

    /// The preset's features at `lanes` (for both kinds of part; a chart
    /// keeps its own, `Arrange::for_part`).
    pub fn arrange(self, lanes: u8) -> Arrange {
        let base = Arrange {
            lanes,
            pitch: true,
            home: true,
            stick: true,
            bal: true,
            hand: true,
            vary: true,
            edge: true,
            ..Default::default()
        };
        // One-hand runs: three on four lanes, two on more (measured against
        // hand-made charts, `docs/plans/2026-11-11-gfdm-arrange-djmax-plan.md`).
        let flow = Arrange {
            split: true,
            jj: true,
            fig: true,
            motif: true,
            acc: true,
            even: true,
            flip: true,
            run: if lanes <= 4 { 3 } else { 2 },
            ..base
        };
        match self {
            Preset::Flow => flow,
            Preset::Alternate => base,
            Preset::Easy => Arrange {
                thin_ms: Some(150),
                ..flow
            },
            Preset::Session => Arrange { mix: 5, ..flow },
            Preset::Song => Arrange {
                sect: true,
                vary: false,
                edge: false,
                trig: true,
                ..flow
            },
            Preset::Neural => Arrange {
                lanes,
                nn: true,
                ..Default::default()
            },
            Preset::NeuralRule => Arrange {
                lanes,
                nn: true,
                rule: true,
                ..Default::default()
            },
            Preset::Copy => Arrange {
                lanes,
                copy: true,
                ..Default::default()
            },
            Preset::Original => Arrange {
                lanes,
                orig: true,
                ..Default::default()
            },
            Preset::Intent => Arrange {
                lanes,
                intent: true,
                ..Default::default()
            },
            Preset::Pattern => Arrange {
                lanes,
                pat: true,
                tl: true,
                voc: true,
                dbl: true,
                ..Default::default()
            },
        }
    }
}

/// Drum charts with more notes a second than this keep no doubles (`auto`):
/// with them, such charts have more doubles than hand-made ones.
const AUTO_DENSE_DRUMS: f64 = 8.0;

/// The features `auto` chooses for a chart of `kind` with these `groups`:
/// `Preset::Flow`, without doubles for a dense drum or keyboard chart.
pub fn auto(lanes: u8, kind: Source, groups: &[Group]) -> Arrange {
    let mut a = Preset::Flow.arrange(lanes);
    if kind != Source::Strings && density(groups) >= AUTO_DENSE_DRUMS {
        a.jj = false;
    }
    // Guitar and bass hold their long sounds.
    a.ln = kind == Source::Strings;
    a
}

/// The part's own notes a second.
fn density(groups: &[Group]) -> f64 {
    let own = || groups.iter().filter(|g| !g.borrowed());
    let notes: usize = own().map(|g| g.notes.len()).sum();
    let span = match (own().next(), own().last()) {
        (Some(first), Some(last)) => (last.ms - first.ms) as f64 / 1000.0,
        _ => 0.0,
    };
    if span > 0.0 {
        notes as f64 / span
    } else {
        0.0
    }
}

/// The features `a` stands for on this chart: those `auto` chooses, or its
/// own; only the ones that mean something for `kind`.
pub fn resolve(a: &Arrange, kind: Source, groups: &[Group]) -> Arrange {
    if a.auto {
        auto(a.lanes, kind, groups)
    } else {
        *a
    }
    .for_part(kind)
}

/// SplitMix64: a small seeded generator (Steele, Lea and Flood 2014).
#[derive(Debug, Clone)]
pub struct SplitMix64(u64);

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in [0, 1).
    pub fn next_unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// One note to place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note {
    /// Its lane in its own chart: the drum (0 HH, 1 SD, 2 BD, 3 HT, 4 LT,
    /// 5 CY), the fret (0 R, 1 G, 2 B) or 3 for an open pick; a keyboard
    /// chart's lane from the left.
    pub origin: u8,
    /// Its sound key (GFDM `Event::a` low 16 bits; a keyboard chart's key
    /// sound). For guitar and bass the low byte is the note's pitch; drum
    /// keys are about General MIDI drums.
    pub key: u16,
    /// Its length in 1/300 s (guitar and bass; `Event::a >> 16`): how long
    /// the sound is, not a key held down.
    pub ticks: u16,
    /// A long note: how long its lane is held, ms. 0 for a tap. No other
    /// note goes on the lane until it ends.
    pub hold_ms: u32,
    /// `None` for a note of the arranged part; for another part's note
    /// (`mix`), that part's kind.
    pub from: Option<Source>,
}

/// Notes at one place in the chart, played together. The notes of a group
/// are all of the arranged part, or all of one other part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// Ms from the start.
    pub ms: i64,
    pub bar: u32,
    /// Where in the bar, in 1/`BAR_SLOTS` of it.
    pub slot: u16,
    /// How hard the drums hit here, for a guitar or bass group: 2 a snare
    /// or cymbal, 1 a kick, 0 nothing (or a drum chart's own group). For a
    /// keyboard chart, 2 where the group has a scratch.
    pub accent: u8,
    pub notes: Vec<Note>,
}

impl Group {
    fn borrowed(&self) -> bool {
        self.notes.first().is_some_and(|n| n.from.is_some())
    }

    /// How strong the group's beat is: 4 the bar's start, 3 its half, 2 a
    /// quarter, 1 an eighth, 0 anything else.
    pub fn strength(&self) -> u8 {
        let s = self.slot as u32 * 8;
        let q = BAR_SLOTS as u32;
        match () {
            _ if self.slot == 0 => 4,
            _ if s % (q * 4) == 0 => 3,
            _ if s % (q * 2) == 0 => 2,
            _ if s % q == 0 => 1,
            _ => 0,
        }
    }
}

/// Each drum's own lane and the lane it shares quick hits with (`stick`),
/// by lane count, indexed by drum (HH, SD, BD, HT, LT, CY).
fn drum_lanes(lanes: u8) -> ([u8; 6], [u8; 6]) {
    match lanes {
        // HH and CY / SD / BD / toms.
        4 => ([0, 1, 2, 3, 3, 0], [1, 0, 3, 2, 2, 1]),
        // The original order.
        6 => ([0, 1, 2, 3, 4, 5], [1, 0, 3, 2, 5, 4]),
        // A spare lane by HH (left) and by SD (right) for quick hits.
        _ => ([1, 2, 4, 5, 6, 7], [0, 3, 5, 6, 5, 6]),
    }
}

// Costs. A hit on a lane sooner than the shortest repeat costs `JACK_BASE`
// and up to `JACK` more the sooner it is.
const JACK_BASE: f64 = 300.0;
const JACK: f64 = 700.0;
/// A lane away from a liked lane.
const PREFER: f64 = 100.0;
/// Each lane further than next to the last lane of a quick repeat (`trill`).
const TRILL: f64 = 150.0;
/// Each recent hit (decayed over `LOAD_HALF_LIFE_MS`) on a lane, and each
/// more on one hand than the other (`bal`).
const LANE_LOAD: f64 = 30.0;
const HAND_LOAD: f64 = 15.0;
const LOAD_HALF_LIFE_MS: f64 = 1000.0;
/// Noise at `r1`.
const NOISE: f64 = 40.0;
/// A rest this long ends a phrase (`pitch`).
const PHRASE_GAP_MS: i64 = 750;
/// `hand`: notes this close are one quick run; each more of a run on one
/// hand costs `HAND_RUN` times its place in the run.
const FAST_MS: i64 = 220;
const HAND_RUN: f64 = 70.0;
/// `split`: two notes together on one hand, and (6 lanes or more) on lanes
/// side by side.
const SPLIT_HAND: f64 = 120.0;
const SPLIT_NEXT: f64 = 80.0;
/// `split`, 4K keyboard charts: a quick two-note group split between the
/// hands right after another.
const JUMP_TRILL: f64 = 150.0;
/// Keyboard charts: a hand's single notes this close are one trill when they
/// go back and forth between two lanes (about a sixteenth); this many in a
/// row are free, and each more costs `HAND_TRILL`.
const TRILL_MS: i64 = 140;
pub(crate) const TRILL_FREE: u8 = 4;
/// Keyboard charts: hits on a lane this close one after another (about an
/// eighth) make an anchor; this many in a row are free, and each more costs
/// `ANCHOR`, the same each time: a cost growing with the anchor came to more
/// than a jack, and dense 4K chords took jacks a sixteenth apart instead.
const ANCHOR_MS: i64 = 230;
const ANCHOR_FREE: u8 = 4;
const ANCHOR: f64 = 100.0;
/// Keyboard charts: a lane another sound hit `ANCHOR_MS` or less before
/// costs this, and one the same sound hit that close this less.
const OTHER_SOUND: f64 = 100.0;
const SAME_SOUND: f64 = 50.0;
const HAND_TRILL: f64 = 30.0;

/// Each hand's trill (`State::trill`) after a group on the lanes `mask` at
/// `ms`: a hand with one note goes on or starts again, a hand with two
/// starts again, a hand with none keeps its own.
pub(crate) fn hand_trills(
    was: &[(i64, u8, u8, u8); 2],
    mask: u16,
    ms: i64,
    half: usize,
) -> [(i64, u8, u8, u8); 2] {
    let mut out = *was;
    for (h, t) in out.iter_mut().enumerate() {
        let mine = (mask >> (h * half)) & ((1 << half) - 1);
        match mine.count_ones() {
            0 => {}
            1 => {
                let lane = (mine.trailing_zeros() as usize + h * half) as u8;
                let quick = ms - t.0 <= TRILL_MS;
                let count = if !quick || lane == t.1 || t.1 == u8::MAX {
                    1
                } else if t.3 >= 2 && lane == t.2 || t.3 == 1 {
                    t.3 + 1
                } else {
                    2
                };
                *t = (ms, lane, t.1, count);
            }
            _ => *t = (ms, u8::MAX, u8::MAX, 0),
        }
    }
    out
}
/// `jj`: a double may be this much of the shortest repeat apart.
const DOUBLE: f64 = 0.75;
/// `fig`: a lane away from a figure's lane; the figures (lanes from the
/// figure's left edge, a beat of four) and how often each is picked of 11.
const FIG: f64 = 150.0;
const FIGURES: [([u8; 4], u64); 6] = [
    ([0, 1, 2, 3], 2),
    ([3, 2, 1, 0], 2),
    ([0, 1, 2, 1], 2),
    ([3, 2, 1, 2], 2),
    ([0, 2, 1, 3], 2),
    ([0, 1, 0, 1], 1),
];
/// `motif`: a group of a returning bar on other hands than the first time.
const MOTIF: f64 = 90.0;
/// `motif`: under this many notes a second a returning bar keeps its lanes
/// too, three times of four.
const MOTIF_CALM: f64 = 5.0;
/// `trig`: the pull an accent has to an outer lane, and an outer hit on
/// the side of the last one within `EDGE_GAP_MS`.
const TRIG_ACCENT: f64 = 250.0;
const TRIG_SAME: f64 = 80.0;
/// `vary`: the most a lane's bias in a returning bar costs.
const VARY: f64 = 160.0;
/// `edge`: an outer note that is not an accent, one sooner than
/// `EDGE_GAP_MS` after the last outer note, and the pull an accent has.
const EDGE_PLAIN: f64 = 600.0;
const EDGE_SOON: f64 = 500.0;
const EDGE_GAP_MS: i64 = 700;
const EDGE_ACCENT: f64 = 120.0;
/// `edge`: a guitar or bass note this long (1/300 s) is an accent.
const LONG_TICKS: u16 = 90;
/// `mix`: another part's note comes in when the arranged part has no note
/// within `MIX_GAP_MS - MIX_STEP_MS * mix` of it.
const MIX_GAP_MS: i64 = 600;
const MIX_STEP_MS: i64 = 50;
/// A note left off the lanes because long notes hold them.
const DROP: f64 = 400.0;
/// Keyboard charts: a jack this quick (about a 24th at 150 BPM) is one a
/// group may leave a note to play by itself to stay off.
const QUICK_JACK_MS: i64 = 70;
/// 8K: an outer lane and the three keys beside it, as lane masks.
const SIDES: [u16; 2] = [0x0f, 0xf0];
/// Placements kept at each group.
const BEAM: usize = 48;
/// Lane counts go up to this.
const MAX_LANES: usize = 8;
/// Recent sounds or drums kept for repeats.
const RECENT: usize = 8;

#[derive(Clone)]
struct State {
    /// Ms of each lane's last hit (`i64::MIN / 4`: never).
    last: [i64; MAX_LANES],
    /// Ms each lane is held to by a long note (`i64::MIN / 4`: not held).
    held: [i64; MAX_LANES],
    /// Hits on each lane, decayed to `load_ms`.
    load: [f64; MAX_LANES],
    load_ms: i64,
    /// Recent notes by identity: (identity, lane, ms, on the lane its sound
    /// was last on), newest first.
    recent: [(u16, u8, i64, bool); RECENT],
    /// The last group's time and hand (0 left, 1 right, 2 both), and how
    /// many quick groups in a row stayed on that hand (`hand`).
    group_ms: i64,
    side: u8,
    run: u16,
    /// The last group's lanes.
    mask: u16,
    /// Keyboard charts, each hand: its last single note's ms and lane, the
    /// lane before, and how many quick single notes in a row went back and
    /// forth between those two (a one-hand trill).
    trill: [(i64, u8, u8, u8); 2],
    /// Keyboard charts: each lane's hits in a row, each `ANCHOR_MS` or less
    /// after the last.
    streak: [u8; MAX_LANES],
    /// Keyboard charts: each lane's last sound (`voice_of`).
    snd: [u32; MAX_LANES],
    /// The last outer-lane hit (`edge`, `trig`) and its side (0 left, 1
    /// right, 2 both).
    edge_ms: i64,
    edge_side: u8,
    cost: f64,
    /// This placement's node in the history.
    node: u32,
}

/// 8K: whether the lanes `mask` hits, with the lanes `busy` long notes hold,
/// fill an outer lane and all three keys beside it. The player draws an
/// outer lane's note as a bar over those keys, under their notes: with all
/// three on it, it cannot be seen.
pub(crate) fn hides(n: usize, mask: u16, busy: u16) -> bool {
    n == 8
        && SIDES
            .iter()
            .any(|&side| (mask | busy) & side == side && mask & side != 0)
}

/// What a quick repeat is a repeat of: the drum, the pitch, or the lane of
/// a keyboard chart.
fn identity(kind: Source, n: &Note) -> u16 {
    match n.from.unwrap_or(kind) {
        Source::Drums => n.origin as u16,
        Source::Strings => 0x100 | (n.key & 0xff),
        Source::Keys { .. } => 0x200 | n.origin as u16,
    }
}

/// Whether note `i` is the leftmost of its group in its own chart.
fn leftmost(g: &Group, i: usize) -> bool {
    let n = &g.notes[i];
    g.notes.iter().all(|m| m.origin >= n.origin)
        && g.notes.iter().position(|m| m.origin == n.origin) == Some(i)
}

/// Whether note `i` of `g` is an accent (`edge`): a cymbal, a kick on a
/// strong beat; a long note, or a chord's lowest note on a beat; a keyboard
/// chart's scratch or long note; anything on a bar's first beat.
fn accent(kind: Source, g: &Group, i: usize) -> bool {
    let n = &g.notes[i];
    let strength = g.strength();
    if strength == 4 {
        return true;
    }
    match n.from.unwrap_or(kind) {
        Source::Drums => n.origin == 5 || (n.origin == 2 && strength >= 3),
        Source::Strings => {
            let lowest = g.notes.iter().all(|m| (m.key & 0xff) >= (n.key & 0xff));
            n.ticks >= LONG_TICKS || (g.notes.len() > 1 && lowest && strength >= 2)
        }
        Source::Keys { .. } => n.hold_ms > 0 || (g.accent >= 2 && leftmost(g, i)),
    }
}

/// How much a group is kept when notes are too dense (`d`, `mix`): strong
/// beats, chords, kicks, snares and cymbals, a change of pitch, long notes;
/// another part's notes least.
fn priority(kind: Source, g: &Group, last_pitch: Option<u16>) -> i32 {
    let mut p = 2 * g.strength() as i32;
    if g.notes.len() > 1 {
        p += 2;
    }
    for n in &g.notes {
        match n.from.unwrap_or(kind) {
            Source::Drums => {
                p += match n.origin {
                    1 | 2 | 5 => 2,
                    3 | 4 => 1,
                    _ => 0,
                }
            }
            Source::Strings => {
                if last_pitch.is_some_and(|l| l != n.key & 0xff) {
                    p += 2;
                }
                if n.ticks >= 60 {
                    p += 1;
                }
            }
            Source::Keys { .. } => {
                if n.hold_ms > 0 {
                    p += 1;
                }
            }
        }
    }
    if matches!(kind, Source::Keys { .. }) {
        p += g.accent as i32;
    }
    if g.borrowed() {
        p -= 3;
    }
    p
}

/// Of `order` (group indices in time order), those kept when no two may be
/// closer than `gap` ms: of two too close, the lower `prio` goes (the later
/// on a tie).
fn thin(order: &[usize], groups: &[Group], prio: &[i32], gap: i64) -> Vec<usize> {
    let mut kept: Vec<usize> = Vec::with_capacity(order.len());
    'next: for &g in order {
        while let Some(&top) = kept.last() {
            if groups[g].ms - groups[top].ms >= gap {
                break;
            }
            if prio[g] > prio[top] {
                kept.pop();
            } else {
                continue 'next;
            }
        }
        kept.push(g);
    }
    kept
}

/// The groups that take lanes (in time order): the arranged part's, other
/// parts' where the part rests (`mix`), then thinned (`d`).
fn played(a: &Arrange, kind: Source, groups: &[Group]) -> Vec<usize> {
    let mut last_pitch = None;
    let prio: Vec<i32> = groups
        .iter()
        .map(|g| {
            let p = priority(kind, g, last_pitch);
            if !g.borrowed() && kind == Source::Strings {
                last_pitch = g.notes.first().map(|n| n.key & 0xff);
            }
            p
        })
        .collect();
    let main_ms: Vec<i64> = groups
        .iter()
        .filter(|g| !g.borrowed())
        .map(|g| g.ms)
        .collect();
    let mut order: Vec<usize> = (0..groups.len())
        .filter(|&i| !groups[i].borrowed())
        .collect();
    if a.mix > 0 {
        let gap = MIX_GAP_MS - MIX_STEP_MS * a.mix as i64;
        let free: Vec<usize> = (0..groups.len())
            .filter(|&i| groups[i].borrowed())
            .filter(|&i| {
                let ms = groups[i].ms;
                let at = main_ms.partition_point(|&m| m < ms);
                let before = at.checked_sub(1).map(|j| ms - main_ms[j]);
                let after = main_ms.get(at).map(|m| m - ms);
                before.into_iter().chain(after).all(|d| d >= gap)
            })
            .collect();
        order.extend(thin(&free, groups, &prio, gap / 2));
        order.sort_by_key(|&i| (groups[i].ms, groups[i].borrowed(), i));
    }
    match a.thin_ms {
        Some(d) => thin(&order, groups, &prio, d as i64),
        None => order,
    }
}

/// How a returning bar is laid out again (`vary`): its liked lanes turned
/// (1 mirrored, 2 moved one lane right, 3 mirrored and moved left) and a
/// small lane bias.
#[derive(Debug, Clone, Copy)]
struct Turn {
    how: u8,
    bias: [f64; MAX_LANES],
}

impl Turn {
    fn apply(&self, t: f64, top: f64) -> f64 {
        match self.how {
            1 => top - t,
            2 => (t + 1.0).min(top),
            4 => (t - 1.0).max(0.0),
            _ => (top - t - 1.0).max(0.0),
        }
    }
}

/// A bar as the part plays it: places and sounds (FNV-1a).
fn bar_hash(kind: Source, bar: &[Group]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |v: u64| {
        for b in v.to_le_bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
    };
    for g in bar.iter().filter(|g| !g.borrowed()) {
        eat(g.slot as u64);
        for note in &g.notes {
            eat(identity(kind, note) as u64);
        }
    }
    h
}

/// Each group's bar's `bar_hash`.
fn bar_hashes(kind: Source, groups: &[Group]) -> Vec<u64> {
    let mut out = vec![0; groups.len()];
    let mut start = 0;
    while start < groups.len() {
        let bar = groups[start].bar;
        let mut end = start;
        while end < groups.len() && groups[end].bar == bar {
            end += 1;
        }
        let h = bar_hash(kind, &groups[start..end]);
        out[start..end].fill(h);
        start = end;
    }
    out
}

/// `fig`: lays each quick run of one sound (four groups or more, each one
/// note or two of that sound) out as a figure, by changing the liked lane
/// of each group's first note; says which groups are in
/// one. The figure is picked by the bar and the seed, so a bar that comes
/// back gets the same, and it turns with the beat: its first lane falls on
/// the run's first quarter beat.
fn figures(
    a: &Arrange,
    kind: Source,
    n: usize,
    groups: &[Group],
    liked: &mut [Vec<Option<f64>>],
) -> Vec<bool> {
    let mut out = vec![false; groups.len()];
    if !a.fig || n < 4 {
        return out;
    }
    let hashes = bar_hashes(kind, groups);
    let own: Vec<usize> = (0..groups.len())
        .filter(|&i| !groups[i].borrowed())
        .collect();
    let id_of = |i: usize| identity(kind, &groups[own[i]].notes[0]);
    // One sound: a single note, or two of one sound (`acc`'s second note).
    let single = |i: usize| {
        let notes = &groups[own[i]].notes;
        notes.len() <= 2 && notes.iter().all(|n| identity(kind, n) == id_of(i))
    };
    let mut s = 0;
    while s < own.len() {
        if !single(s) {
            s += 1;
            continue;
        }
        let id = id_of(s);
        let mut e = s + 1;
        while e < own.len()
            && single(e)
            && id_of(e) == id
            && groups[own[e]].ms - groups[own[e - 1]].ms < FAST_MS
        {
            e += 1;
        }
        if e - s >= 4 {
            let beat = (s..e)
                .position(|i| groups[own[i]].strength() >= 2)
                .unwrap_or(0);
            for j in 0..e - s {
                let gi = own[s + j];
                let mut pick =
                    SplitMix64::new(a.seed ^ hashes[gi] ^ id as u64 ^ 0x66_6967).next_u64() % 11;
                let mut cell = FIGURES[0].0;
                for (lanes, weight) in FIGURES {
                    if pick < weight {
                        cell = lanes;
                        break;
                    }
                    pick -= weight;
                }
                let at = liked[gi][0].unwrap_or((n - 1) as f64 / 2.0);
                let left = (at - 1.5).round().clamp(0.0, (n - 4) as f64);
                let step = (j + 4 - beat % 4) % 4;
                liked[gi][0] = Some(left + cell[step] as f64);
                out[gi] = true;
            }
        }
        s = e;
    }
    out
}

/// `motif`: the hands (0 left, 1 right, 2 both) each group of a returning
/// bar should be on: those of the group at its place the first time the bar
/// came, in the placement `masks`. `None` for the rest.
fn motif_hands(kind: Source, n: usize, groups: &[Group], masks: &[u16]) -> Vec<Option<u8>> {
    let half = n / 2;
    let side_of = |mask: u16| -> u8 {
        let left = mask & ((1 << half) - 1) != 0;
        let right = mask >> half != 0;
        match (left, right) {
            (true, false) => 0,
            (false, true) => 1,
            _ => 2,
        }
    };
    let hashes = bar_hashes(kind, groups);
    // By bar hash: the bar it first came in, and its hands by slot.
    let mut first: std::collections::HashMap<u64, (u32, Vec<(u16, u8)>)> =
        std::collections::HashMap::new();
    let mut out = vec![None; groups.len()];
    for (gi, g) in groups.iter().enumerate() {
        if g.borrowed() || masks[gi] == 0 {
            continue;
        }
        let entry = first.entry(hashes[gi]).or_insert((g.bar, Vec::new()));
        if entry.0 == g.bar {
            entry.1.push((g.slot, side_of(masks[gi])));
        } else {
            out[gi] = entry
                .1
                .iter()
                .find(|(slot, _)| *slot == g.slot)
                .map(|p| p.1);
        }
    }
    out
}

/// `flip`: which notes go to the other side of the lanes, by group and note.
///
/// Hand-made charts put a kick on one side and, when the bar or the phrase
/// comes again, on the other, with the rest left where it was. Each bar has
/// one sound that keeps its beat: the bass drum of a drum chart; in other
/// charts the pitch (guitar, bass) or key sound (keyboard charts) with the
/// most notes on the beats, at least two. Every other time that sound's
/// places in a bar are those of a bar before, its notes are flipped: their
/// liked lanes are mirrored. The bar's other notes are not.
fn flips(a: &Arrange, kind: Source, groups: &[Group]) -> Vec<Vec<bool>> {
    let mut out: Vec<Vec<bool>> = groups.iter().map(|g| vec![false; g.notes.len()]).collect();
    if !a.flip {
        return out;
    }
    // The sound a note is, or `None` for one that keeps no beat.
    let sound = |n: &Note| -> Option<u32> {
        match kind {
            Source::Drums => (n.origin == 2).then_some(2),
            Source::Strings => Some((n.key & 0xff) as u32),
            Source::Keys { .. } => (n.key != 0).then_some(n.key as u32),
        }
    };
    let mut seen: std::collections::HashMap<u64, u32> = std::collections::HashMap::new();
    let mut start = 0;
    while start < groups.len() {
        let bar = groups[start].bar;
        let mut end = start;
        while end < groups.len() && groups[end].bar == bar {
            end += 1;
        }
        let own = || (start..end).filter(|&i| !groups[i].borrowed());
        // By sound: how much of the beat it is on, and its notes.
        let mut sounds: Vec<(u32, u32, u32)> = Vec::new();
        for i in own() {
            for id in groups[i].notes.iter().filter_map(sound) {
                let at = match sounds.iter().position(|s| s.0 == id) {
                    Some(at) => at,
                    None => {
                        sounds.push((id, 0, 0));
                        sounds.len() - 1
                    }
                };
                sounds[at].1 += groups[i].strength() as u32;
                sounds[at].2 += 1;
            }
        }
        // The most on the beat; of two alike, the lower sound.
        let beat = sounds
            .iter()
            .filter(|s| s.1 > 0 && s.2 >= 2)
            .max_by_key(|s| (s.1, std::cmp::Reverse(s.0)))
            .map(|s| s.0);
        if let Some(id) = beat {
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            let mut eat = |v: u64| {
                for b in v.to_le_bytes() {
                    h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
                }
            };
            eat(id as u64);
            for i in own() {
                if groups[i].notes.iter().any(|n| sound(n) == Some(id)) {
                    eat(groups[i].slot as u64);
                }
            }
            let count = seen.entry(h).or_insert(0);
            let flipped = *count % 2 == 1;
            *count += 1;
            if flipped {
                for i in own() {
                    for (f, n) in out[i].iter_mut().zip(&groups[i].notes) {
                        *f = sound(n) == Some(id);
                    }
                }
            }
        }
        start = end;
    }
    out
}

/// `sect`: where a group is in the song's phrases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sect {
    /// 0 the calmest phrases (fewest notes, the bottom three tenths), 1
    /// the middle, 2 the loudest (the top three tenths).
    tier: u8,
    /// In a drum fill: a bar of snare and tom hits unlike the one before.
    fill: bool,
    /// The first beat of a phrase, or of the bar after a fill.
    start: bool,
}

/// Bars a phrase has (`sect`).
const PHRASE_BARS: u32 = 4;

/// `sect`: each group's place in the phrases. Without `sect`, every group is
/// in a loud phrase and no fill (the arrangement is as before).
fn sections(a: &Arrange, kind: Source, groups: &[Group]) -> Vec<Sect> {
    let plain = Sect {
        tier: 2,
        fill: false,
        start: false,
    };
    let mut out = vec![plain; groups.len()];
    let own: Vec<usize> = (0..groups.len())
        .filter(|&i| !groups[i].borrowed())
        .collect();
    let Some(&first) = own.first() else {
        return out;
    };
    if !a.sect {
        return out;
    }
    let b0 = groups[first].bar;
    let phrase = |gi: usize| (groups[gi].bar.saturating_sub(b0) / PHRASE_BARS) as usize;
    let count = phrase(*own.last().unwrap()) + 1;
    let mut notes = vec![0usize; count];
    for &gi in &own {
        notes[phrase(gi)] += groups[gi].notes.len();
    }
    // A phrase's rank: the share of the phrases with fewer notes.
    let tier: Vec<u8> = notes
        .iter()
        .map(|&c| {
            let below = notes.iter().filter(|&&o| o < c).count() as f64;
            let r = below / count.max(2).saturating_sub(1) as f64;
            match () {
                _ if c == 0 || r < 0.3 => 0,
                _ if r >= 0.7 => 2,
                _ => 1,
            }
        })
        .collect();
    let hashes = bar_hashes(kind, groups);
    let is_fill_drum = |n: &Note| n.from.is_none() && matches!(n.origin, 1 | 3 | 4);
    for &gi in &own {
        let g = &groups[gi];
        let p = phrase(gi);
        let start = g.bar == b0 + p as u32 * PHRASE_BARS && g.slot == 0;
        out[gi] = Sect {
            tier: tier[p],
            fill: false,
            start,
        };
    }
    if kind != Source::Drums {
        return out;
    }
    // A fill: a bar with four snare and tom hits or more, two of them toms,
    // seven tenths of its hits or more, no hi-hat, unlike the bar before it. The bar after it starts a phrase.
    let mut i = 0;
    while i < own.len() {
        let bar = groups[own[i]].bar;
        let mut e = i;
        while e < own.len() && groups[own[e]].bar == bar {
            e += 1;
        }
        let hits = || own[i..e].iter().flat_map(|&gi| groups[gi].notes.iter());
        let drums = hits().filter(|n| is_fill_drum(n)).count();
        let toms = hits().filter(|n| is_fill_drum(n) && n.origin != 1).count();
        let before = own[..i]
            .iter()
            .rev()
            .find(|&&gi| groups[gi].bar + 1 == bar)
            .map(|&gi| hashes[gi]);
        let all = hits().count();
        let hat = hits().any(|n| n.origin == 0);
        if drums >= 4
            && toms >= 2
            && drums * 10 >= all * 7
            && !hat
            && before != Some(hashes[own[i]])
        {
            for &gi in &own[i..e] {
                if groups[gi].notes.iter().any(is_fill_drum) {
                    out[gi].fill = true;
                }
            }
            if let Some(&gi) = own.get(e) {
                out[gi].start |= groups[gi].bar == bar + 1 && groups[gi].slot == 0;
            }
        }
        i = e;
    }
    out
}

/// `sect`: each drum's own lane and the one it goes to for a quick hit
/// again, by lane count (HH, SD, BD, HT, LT, CY). On 8K a cymbal that is not
/// a trigger takes an inner lane; triggers are the outer two.
fn sect_drum_lanes(lanes: u8) -> ([u8; 6], [u8; 6]) {
    match lanes {
        4 | 6 => drum_lanes(lanes),
        _ => ([1, 3, 4, 5, 6, 6], [2, 2, 5, 4, 5, 5]),
    }
}

/// `sect` drums: no search. Each drum keeps its lane through the song
/// (`sect_drum_lanes`) and goes to its second lane only when hit again
/// sooner than `jack` ms; a fill runs over the inner lanes left to right;
/// 8K cymbals where the phrase allows (`sect_trigger`) take the outer
/// lanes, side to side. The same bar played the same way is laid out the
/// same.
fn sect_drums(a: &Arrange, groups: &[Group], jack: f64) -> Vec<Vec<Option<u8>>> {
    let n = a.lanes.clamp(1, MAX_LANES as u8) as usize;
    let (home, alt) = sect_drum_lanes(a.lanes);
    let sects = sections(a, Source::Drums, groups);
    let mut out: Vec<Vec<Option<u8>>> = groups.iter().map(|g| vec![None; g.notes.len()]).collect();
    // Each drum's last hit: ms and lane.
    let mut last: [(i64, u8); 6] = [(i64::MIN / 4, 0); 6];
    let mut side = 1usize;
    // Fill spans: start and end ms of each run of fill groups.
    let mut fill_span = vec![(0i64, 0i64); groups.len()];
    let mut i = 0;
    while i < groups.len() {
        if !sects[i].fill {
            i += 1;
            continue;
        }
        let mut e = i;
        while e < groups.len() && (sects[e].fill || groups[e].borrowed()) {
            e += 1;
        }
        for span in &mut fill_span[i..e] {
            *span = (groups[i].ms, groups[e - 1].ms);
        }
        i = e;
    }
    let (lo, hi) = if n == 8 {
        (1.0, 6.0)
    } else {
        (0.0, (n - 1) as f64)
    };
    for (gi, g) in groups.iter().enumerate() {
        if g.borrowed() {
            continue;
        }
        let mut used = 0u16;
        // Cymbals first (the outer lanes), then by drum.
        let mut idx: Vec<usize> = (0..g.notes.len()).collect();
        idx.sort_by_key(|&k| (g.notes[k].origin != 5, g.notes[k].origin, k));
        idx.truncate(n);
        for k in idx {
            let d = g.notes[k].origin.min(5) as usize;
            let mut want = if sects[gi].fill && matches!(d, 1 | 3 | 4) {
                let (t0, t1) = fill_span[gi];
                let at = if t1 > t0 {
                    (g.ms - t0) as f64 / (t1 - t0) as f64
                } else {
                    0.0
                };
                (lo + at * (hi - lo)).round() as u8
            } else if ((g.ms - last[d].0) as f64) < jack {
                if last[d].1 == home[d] {
                    alt[d]
                } else {
                    home[d]
                }
            } else {
                home[d]
            };
            if n == 8 && d == 5 && a.trig && sect_trigger(&sects[gi], g) {
                side ^= 1;
                let outer = if side == 0 { 0 } else { 7 };
                if used & 1 << outer == 0 {
                    want = outer;
                }
            }
            // Taken: the nearest free lane (inner first on 8K).
            if used & 1 << want != 0 {
                let free = (0..n as u8)
                    .filter(|&l| used & 1 << l == 0)
                    .min_by_key(|&l| {
                        let outer = n == 8 && (l == 0 || l == 7);
                        (
                            (l as i32 - want as i32).abs() + if outer { 8 } else { 0 },
                            l,
                        )
                    });
                match free {
                    Some(l) => want = l,
                    None => continue,
                }
            }
            used |= 1 << want;
            out[gi][k] = Some(want);
            last[d] = (g.ms, want);
        }
        // An outer lane over all three keys beside it cannot be seen: the
        // cymbal goes inside.
        if hides(n, used, 0) {
            for (k, lane) in out[gi].iter_mut().enumerate() {
                if matches!(*lane, Some(0) | Some(7)) {
                    let free = (1..7u8).find(|&l| used & 1 << l == 0);
                    *lane = free;
                    if let Some(l) = free {
                        used |= 1 << l;
                        last[g.notes[k].origin.min(5) as usize].1 = l;
                    }
                }
            }
        }
    }
    out
}

/// `sect`: whether an 8K accent may be a trigger in its phrase.
fn sect_trigger(sect: &Sect, g: &Group) -> bool {
    match sect.tier {
        0 => sect.start,
        1 => sect.start || g.strength() >= 3,
        _ => true,
    }
}

/// `dbl` (8K keyboard charts with `pat`): the notes each group gets, none
/// with a sound of its own (`double`): a single note sometimes a second, and
/// the groups the trigger plan plays on both triggers what they lack for
/// that and the main lanes under it. The caller adds them to the groups
/// before arranging; nothing without `dbl`.
pub fn added_notes(a: &Arrange, kind: Source, groups: &[Group]) -> Vec<Vec<Note>> {
    let a = a.for_part(kind);
    match kind {
        Source::Keys { lanes } if a.dbl => {
            let want = trigger::both_hits(kind, groups);
            double::doubles(a.seed, lanes, groups, &want)
        }
        _ => vec![Vec::new(); groups.len()],
    }
}

/// What `acc` and `even` do with a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accent {
    Keep,
    /// Only the group's first notes stay, this many.
    Trim(usize),
    /// The group gets this second note (it has no sound of its own).
    Double(Note),
}

/// `even`: the keys a second are counted over this long before and after a
/// group.
const EVEN_WINDOW_MS: i64 = 500;
/// `even`: the most keys a second, as a multiple of the groups a second
/// where the chart is fast (nine tenths of its groups are slower).
const EVEN_CAP: f64 = 1.3;
/// `even`: a slow passage gets second notes up to this much of the most.
const EVEN_FILL: f64 = 0.7;

/// `acc`, `even`: how many notes each guitar and bass group plays.
///
/// `acc` sizes a group by how hard the song hits there. A single note on a
/// quarter beat where the drums play a snare or cymbal (`Group::accent`),
/// or where a bar starts, becomes two; notes together off the quarter beats
/// with no drum under them become one.
///
/// `even` then keeps the load level (a note more in a group is another key
/// at once, and has no sound of its own). Every group starts as one note,
/// and the groups take their notes back, strong beats and drum accents
/// first, while the keys a second around them stay under the most the chart
/// may have, and no two quick groups in a row have more than one (a quick
/// group no more than two). Where that leaves a passage slow, single notes
/// on the beats become two.
///
/// Every group `Keep`s without both, and in keyboard charts (their `dbl`
/// adds notes through `added_notes`).
pub fn accents(a: &Arrange, kind: Source, groups: &[Group]) -> Vec<Accent> {
    let mut out = vec![Accent::Keep; groups.len()];
    if matches!(kind, Source::Keys { .. }) {
        return out;
    }
    if kind != Source::Strings || !(a.acc || a.even) {
        return out;
    }
    let own: Vec<usize> = (0..groups.len())
        .filter(|&i| !groups[i].borrowed() && !groups[i].notes.is_empty())
        .collect();
    // The notes each group wants.
    let mut want: Vec<usize> = own
        .iter()
        .map(|&i| {
            let g = &groups[i];
            let strength = g.strength();
            match g.notes.len() {
                k if !a.acc => k,
                1 if strength == 4 || (g.accent >= 2 && strength >= 2) => 2,
                k if k >= 2 && g.accent == 0 && strength < 2 => 1,
                k => k,
            }
        })
        .collect();
    if a.even {
        want = even_sizes(groups, &own, &want);
    }
    for (&i, &size) in own.iter().zip(&want) {
        let notes = &groups[i].notes;
        out[i] = match size.cmp(&notes.len()) {
            std::cmp::Ordering::Equal => Accent::Keep,
            std::cmp::Ordering::Less => Accent::Trim(size),
            std::cmp::Ordering::Greater => {
                let n = notes[0];
                Accent::Double(Note {
                    origin: (n.origin + 1) % 3,
                    ticks: 0,
                    ..n
                })
            }
        };
    }
    out
}

/// `even`: the notes each of the part's groups (`own`, in time order) plays,
/// from the notes each wants.
fn even_sizes(groups: &[Group], own: &[usize], want: &[usize]) -> Vec<usize> {
    let ms = |k: usize| groups[own[k]].ms;
    // The groups within the window of each, as a range of `own`.
    let mut windows: Vec<(usize, usize)> = Vec::with_capacity(own.len());
    let (mut lo, mut hi) = (0, 0);
    for k in 0..own.len() {
        while ms(lo) < ms(k) - EVEN_WINDOW_MS {
            lo += 1;
        }
        while hi < own.len() && ms(hi) <= ms(k) + EVEN_WINDOW_MS {
            hi += 1;
        }
        windows.push((lo, hi));
    }
    let mut hits: Vec<usize> = windows.iter().map(|w| w.1 - w.0).collect();
    hits.sort_unstable();
    let fast = hits.get(hits.len() * 9 / 10).copied().unwrap_or(0);
    let most = fast as f64 * EVEN_CAP;
    // Strong beats, drum accents and long notes first; then as they come.
    let prio = |k: usize| {
        let g = &groups[own[k]];
        let long = g.notes.iter().any(|n| n.ticks >= LONG_TICKS);
        2 * g.strength() as i32 + 2 * g.accent as i32 + long as i32
    };
    let mut order: Vec<usize> = (0..own.len()).collect();
    order.sort_by_key(|&k| (-prio(k), k));
    let quick = |x: usize, y: usize| ms(y) - ms(x) < FAST_MS;
    // Whether group `k` may play a note more: with the keys around it no
    // more than `limit`, and no window it is in over the most.
    let fits = |size: &[usize], k: usize, limit: f64| {
        let before = k > 0 && quick(k - 1, k);
        let after = k + 1 < own.len() && quick(k, k + 1);
        if (before && size[k - 1] > 1) || (after && size[k + 1] > 1) {
            return false;
        }
        if (before || after) && size[k] >= 2 {
            return false;
        }
        let keys = |w: (usize, usize)| size[w.0..w.1].iter().sum::<usize>() as f64;
        let (lo, hi) = windows[k];
        keys(windows[k]) + 1.0 <= limit && (lo..hi).all(|j| keys(windows[j]) + 1.0 <= most)
    };
    let mut size = vec![1usize; own.len()];
    for &k in &order {
        while size[k] < want[k] && fits(&size, k, most) {
            size[k] += 1;
        }
    }
    for &k in &order {
        if size[k] == 1 && groups[own[k]].strength() >= 1 && fits(&size, k, most * EVEN_FILL) {
            size[k] = 2;
        }
    }
    size
}

/// `trig`: whether note `i` of `g` is an accent on the beat.
/// 8K neural arrangement: whether note `i` of `g` may be a trigger (an
/// outer lane). Drums: a snare or cymbal off the sixteenths, a kick on a
/// half bar. Guitar and bass: `trig_accent`, or a long note. A keyboard chart:
/// on a beat, a long note, or (when its key sound is measured, `loud` its
/// rank 0..1) among the louder half of the chart's sounds; with no sound
/// known, any note (the network learned DJMAX's own triggers).
fn trig_ok(kind: Source, g: &Group, i: usize, loud: Option<f64>) -> bool {
    let n = &g.notes[i];
    let strength = g.strength();
    match n.from.unwrap_or(kind) {
        Source::Drums => {
            ((n.origin == 1 || n.origin == 5) && strength >= 1) || (n.origin == 2 && strength >= 3)
        }
        Source::Strings => n.hold_ms > 0 || trig_accent(kind, g, i),
        Source::Keys { .. } => match loud {
            None => true,
            Some(r) => strength >= 2 || n.hold_ms > 0 || r >= 0.5,
        },
    }
}

/// 8K neural arrangement: whether note `i` of `g` is a trigger by nature:
/// a cymbal, or a keyboard chart's scratch (the leftmost note of a group with
/// one, `Group::accent`).
fn trig_pref(kind: Source, g: &Group, i: usize) -> bool {
    match g.notes[i].from.unwrap_or(kind) {
        Source::Drums => g.notes[i].origin == 5,
        Source::Keys { .. } => g.accent >= 2 && leftmost(g, i),
        Source::Strings => false,
    }
}

fn trig_accent(kind: Source, g: &Group, i: usize) -> bool {
    let n = &g.notes[i];
    let strength = g.strength();
    match n.from.unwrap_or(kind) {
        Source::Drums => (n.origin == 1 || n.origin == 5) && strength >= 1,
        Source::Strings => {
            let lowest = g.notes.iter().all(|m| (m.key & 0xff) >= (n.key & 0xff));
            let first = g.notes.iter().position(|m| m.key == n.key) == Some(i);
            lowest
                && first
                && (n.ticks >= LONG_TICKS || strength == 4 || (strength >= 2 && g.accent >= 2))
        }
        Source::Keys { .. } => {
            leftmost(g, i) && (strength == 4 || (strength >= 1 && g.accent >= 2))
        }
    }
}

/// Each returning bar's turn (`vary`), by group: `None` for a bar the
/// first time it comes, and for other parts' notes.
fn bar_turns(a: &Arrange, kind: Source, n: usize, groups: &[Group]) -> Vec<Option<Turn>> {
    let mut out = vec![None; groups.len()];
    if !a.vary {
        return out;
    }
    let calm = a.motif && density(groups) < MOTIF_CALM;
    let mut seen: std::collections::HashMap<u64, u64> = std::collections::HashMap::new();
    let mut start = 0;
    while start < groups.len() {
        let bar = groups[start].bar;
        let mut end = start;
        while end < groups.len() && groups[end].bar == bar {
            end += 1;
        }
        let h = bar_hash(kind, &groups[start..end]);
        let count = seen.entry(h).or_insert(0);
        let round = *count % 4;
        *count += 1;
        // `motif`: a calm chart keeps a returning bar as it was but once.
        if round > 0 && !(calm && round != 3) {
            // The seed picks which turn comes first; each return takes the next.
            let first = SplitMix64::new(a.seed ^ h).next_u64() % 3;
            let how = if a.motif {
                // Moved over a lane, never mirrored: the hands stay.
                [2, 4][((first + round) % 2) as usize]
            } else {
                ((first + round - 1) % 3 + 1) as u8
            };
            let mut r = SplitMix64::new(a.seed ^ h ^ round.wrapping_mul(0x9e37_79b9));
            let mut bias = [0.0; MAX_LANES];
            for v in bias.iter_mut().take(n) {
                *v = r.next_unit() * VARY;
            }
            for (i, g) in groups.iter().enumerate().take(end).skip(start) {
                if !g.borrowed() {
                    out[i] = Some(Turn { how, bias });
                }
            }
        }
        start = end;
    }
    out
}

/// The lane each note of each group goes on, `None` for a note that plays
/// by itself: thinned (`d`), another part's note not brought in (`mix`), or
/// left over when a group has more notes than free lanes (a long note
/// holds its lane to its end). `jack_ms` is the shortest repeat on a lane
/// when the arrangement has none (`j`). Groups are in time order.
/// `arrange`, and the notes an 8K neural arrangement turns into long
/// triggers (`side`, B42): their lanes are already the outer ones, and the
/// caller makes each a long note ending where its `Side` says.
pub fn arrange_with_sides(
    a: &Arrange,
    kind: Source,
    jack_ms: u16,
    groups: &[Group],
) -> (Vec<Vec<Option<u8>>>, Vec<Side>) {
    arrange_with_sides_and_sounds(a, kind, jack_ms, groups, None)
}

/// `arrange_with_sides` with the chart's key sounds measured (B41): the
/// neural arrangement reads them; `None` when they are not known.
pub fn arrange_with_sides_and_sounds(
    a: &Arrange,
    kind: Source,
    jack_ms: u16,
    groups: &[Group],
    sounds: Option<&Sounds>,
) -> (Vec<Vec<Option<u8>>>, Vec<Side>) {
    let mut lanes = arrange_with_sounds(a, kind, jack_ms, groups, sounds);
    let r = resolve(a, kind, groups);
    // The neural arrangement's long triggers (B42) are off (B45): they came
    // where nothing in the song held.
    let sides = if r.nn && r.lanes == 8 && SIDES_ON {
        side::sides(r.seed, groups, &mut lanes)
    } else {
        Vec::new()
    };
    (lanes, sides)
}

pub fn arrange(a: &Arrange, kind: Source, jack_ms: u16, groups: &[Group]) -> Vec<Vec<Option<u8>>> {
    arrange_with_sounds(a, kind, jack_ms, groups, None)
}

/// `arrange` with the chart's key sounds measured (B41).
pub fn arrange_with_sounds(
    a: &Arrange,
    kind: Source,
    jack_ms: u16,
    groups: &[Group],
    sounds: Option<&Sounds>,
) -> Vec<Vec<Option<u8>>> {
    let a = resolve(a, kind, groups);
    if a.tl && a.voc && a.pat {
        // B54 T4: the trigger layer first, the main lanes around it.
        let fixed = trigger::plan(kind, groups, a.dbl);
        let jack = a.jack_ms.unwrap_or(jack_ms) as f64;
        let mut lanes = pattern::arrange(&a, kind, jack, groups, Some(&fixed), sounds);
        trigger::lend_to_runs(groups, &mut lanes);
        trigger::unjack(groups, &mut lanes);
        return lanes;
    }
    let mut lanes = arrange_base(&a, kind, jack_ms, groups, sounds);
    if a.tl {
        trigger::lay(kind, groups, &mut lanes);
        if a.voc {
            trigger::unjack(groups, &mut lanes);
        }
    }
    lanes
}

/// `arrange_with_sounds` for a resolved arrangement, before the trigger
/// layer (`tl`).
fn arrange_base(
    a: &Arrange,
    kind: Source,
    jack_ms: u16,
    groups: &[Group],
    sounds: Option<&Sounds>,
) -> Vec<Vec<Option<u8>>> {
    let a = *a;
    if a.intent {
        let jack = a.jack_ms.unwrap_or(jack_ms) as f64;
        if let Some(lanes) = intent::arrange(a.lanes, kind, jack, groups, sounds) {
            return lanes;
        }
        // Not laid by intent: as `auto` would.
        let auto = auto(a.lanes, kind, groups).for_part(kind);
        let lanes = arrange_base(&auto, kind, jack_ms, groups, sounds);
        return lanes;
    }
    if a.orig || a.copy {
        copy::load_default();
    }
    if a.orig {
        let jack = a.jack_ms.unwrap_or(jack_ms) as f64;
        if let Some(lanes) = orig::arrange(&a, kind, jack, groups) {
            return lanes;
        }
        if let Some(lanes) = copy::arrange(&a, kind, jack, groups, sounds) {
            return lanes;
        }
        return pattern::arrange(&a, kind, jack, groups, None, sounds);
    }
    if a.copy {
        let jack = a.jack_ms.unwrap_or(jack_ms) as f64;
        if let Some(lanes) = copy::arrange(&a, kind, jack, groups, sounds) {
            return lanes;
        }
        return pattern::arrange(&a, kind, jack, groups, None, sounds);
    }
    if a.pat {
        return pattern::arrange(
            &a,
            kind,
            a.jack_ms.unwrap_or(jack_ms) as f64,
            groups,
            None,
            sounds,
        );
    }
    if a.nn {
        if a.rule {
            let jack_ms = a.jack_ms.unwrap_or(jack_ms) as f64;
            return nn::arrange_mixed(a.lanes, a.seed, groups, kind, sounds, nn::Rules { jack_ms });
        }
        return nn::arrange(a.lanes, a.seed, groups, kind, sounds);
    }
    if a.sect && kind == Source::Drums {
        return sect_drums(&a, groups, a.jack_ms.unwrap_or(jack_ms) as f64);
    }
    // A keyboard chart's notes by voice (instrument and pitch, B59).
    let voices = match (kind, sounds) {
        (Source::Keys { .. }, Some(s)) => intent::voices(s),
        _ => Default::default(),
    };
    let (masks, lanes) = search(&a, kind, jack_ms, groups, &[], &voices);
    if !a.motif {
        return lanes;
    }
    // Again, now that the hands of each bar's first time are known.
    let n = a.lanes.clamp(1, MAX_LANES as u8) as usize;
    let mut want = motif_hands(kind, n, groups, &masks);
    // A group with a flipped note is meant to change hands.
    for (hands, flipped) in want.iter_mut().zip(flips(&a, kind, groups)) {
        if flipped.contains(&true) {
            *hands = None;
        }
    }
    search(&a, kind, jack_ms, groups, &want, &voices).1
}

/// A note's sound for the search's lane memory: its voice (`intent::voices`)
/// when the key sounds were measured, else its key sound, else its lane.
fn voice_of(kind: Source, n: &Note, voices: &std::collections::HashMap<u16, u32>) -> u32 {
    match voices.get(&n.key) {
        Some(&v) => 0x8000_0000 | v,
        None if matches!(kind, Source::Keys { .. }) && n.key != 0 => 0x1_0000 | n.key as u32,
        None => identity(kind, n) as u32,
    }
}

/// The placement with the lowest cost: each group's lane mask, and each
/// note's lane. `want` is the hands each group should be on (`motif`), empty
/// for none.
fn search(
    a: &Arrange,
    kind: Source,
    jack_ms: u16,
    groups: &[Group],
    want: &[Option<u8>],
    voices: &std::collections::HashMap<u16, u32>,
) -> (Vec<u16>, Vec<Vec<Option<u8>>>) {
    let a = *a;
    let n = a.lanes.clamp(1, MAX_LANES as u8) as usize;
    let jack = a.jack_ms.unwrap_or(jack_ms) as f64;
    let repeat_ms = (2.0 * jack).max(250.0) as i64;
    let sects = sections(&a, kind, groups);
    let (home, alt) = drum_lanes(a.lanes);
    let homes = vec![home; groups.len()];
    let trig = a.trig && n == 8;
    let edge = a.edge && n == 8 && !trig;
    let outer = |l: usize| (edge || trig) && (l == 0 || l == n - 1);

    // Each note's liked lane (a fraction of a lane allowed), by group.
    let mut liked = liked_lanes(&a, kind, n, groups, &homes);
    let figs = figures(&a, kind, n, groups, &mut liked);
    let play = played(&a, kind, groups);
    let turns = bar_turns(&a, kind, n, groups);
    for (likes, turn) in liked.iter_mut().zip(&turns) {
        if let Some(t) = turn {
            for v in likes.iter_mut().flatten() {
                *v = t.apply(*v, (n - 1) as f64);
            }
        }
    }
    let flips = flips(&a, kind, groups);
    for (likes, flipped) in liked.iter_mut().zip(&flips) {
        for (like, _) in likes.iter_mut().zip(flipped).filter(|(_, f)| **f) {
            *like = like.map(|t| (n - 1) as f64 - t);
        }
    }

    // Which notes play, in the order they take lanes (left to right).
    let order: Vec<Vec<usize>> = groups
        .iter()
        .zip(&liked)
        .map(|(g, likes)| {
            let mut idx: Vec<usize> = (0..g.notes.len()).collect();
            // The notes kept when there are too many: by original lane.
            idx.sort_by_key(|&i| (g.notes[i].origin, i));
            idx.truncate(n);
            idx.sort_by(|&x, &y| {
                let (lx, ly) = (likes[x].unwrap_or(0.0), likes[y].unwrap_or(0.0));
                lx.total_cmp(&ly)
                    .then(g.notes[x].origin.cmp(&g.notes[y].origin))
                    .then(x.cmp(&y))
            });
            idx
        })
        .collect();

    // Each note's place among its group's notes by original lane: where the
    // lanes are short (long notes hold some), the first ones play.
    let rank: Vec<Vec<usize>> = groups
        .iter()
        .map(|g| {
            let mut idx: Vec<usize> = (0..g.notes.len()).collect();
            idx.sort_by_key(|&i| (g.notes[i].origin, i));
            let mut rank = vec![0; g.notes.len()];
            for (r, &i) in idx.iter().enumerate() {
                rank[i] = r;
            }
            rank
        })
        .collect();

    // Lane sets for k notes: bit masks, ascending, with their lanes.
    let sets: Vec<Vec<(u16, Vec<u8>)>> = (0..=n)
        .map(|k| {
            (0u16..1 << n)
                .filter(|m| m.count_ones() as usize == k)
                .map(|m| (m, (0..n as u8).filter(|l| m & 1 << l != 0).collect()))
                .collect()
        })
        .collect();

    // History of placements: (parent, lane mask).
    let mut nodes: Vec<(u32, u16)> = vec![(u32::MAX, 0)];
    let never = i64::MIN / 4;
    let mut beam = vec![State {
        last: [never; MAX_LANES],
        held: [never; MAX_LANES],
        load: [0.0; MAX_LANES],
        load_ms: 0,
        recent: [(u16::MAX, 0, never, false); RECENT],
        group_ms: never,
        side: 2,
        run: 0,
        mask: 0,
        trill: [(never, u8::MAX, u8::MAX, 0); 2],
        streak: [0; MAX_LANES],
        snd: [u32::MAX; MAX_LANES],
        edge_ms: never,
        edge_side: 2,
        cost: 0.0,
        node: 0,
    }];
    let seed = SplitMix64::new(a.seed).next_u64();
    let bucket = (jack / 2.0).max(1.0);
    let half = n / 2;
    // Quick groups that may follow the first on one hand at no cost.
    let free_run = a.run.max(1) as u16 - 1;
    let side_of = |mask: u16| -> u8 {
        let left = mask & ((1 << half) - 1) != 0;
        let right = mask >> half != 0;
        match (left, right) {
            (true, false) => 0,
            (false, true) => 1,
            _ => 2,
        }
    };
    // Per group, reused: each state's note-by-lane costs, the candidates.
    let mut costs: Vec<f64> = Vec::new();
    let mut next: Vec<(f64, u32, u16)> = Vec::new();
    type Sig = (u16, [u8; MAX_LANES], u8, u8, u8, [i64; MAX_LANES], u8, u8);
    let keys = matches!(kind, Source::Keys { .. });
    let mut seen: std::collections::HashSet<Sig> = std::collections::HashSet::new();

    for &gi in &play {
        let g = &groups[gi];
        let ids = &order[gi];
        let k = ids.len();
        let mut noise = [0.0f64; MAX_LANES];
        if a.noise > 0 {
            for (lane, v) in noise.iter_mut().enumerate().take(n) {
                let mut r = SplitMix64::new(
                    seed ^ (gi as u64).wrapping_mul(0x2545_f491_4f6c_dd1d) ^ lane as u64,
                );
                *v = r.next_unit() * NOISE * a.noise as f64;
            }
        }
        if let Some(t) = &turns[gi] {
            for (v, b) in noise.iter_mut().zip(&t.bias) {
                *v += b;
            }
        }
        let accents: Vec<bool> = ids
            .iter()
            .map(|&i| {
                (edge && accent(kind, g, i))
                    || (trig && trig_accent(kind, g, i) && sect_trigger(&sects[gi], g))
            })
            .collect();
        let fig = figs[gi];
        let prefer = if fig { FIG } else { PREFER };
        next.clear();
        for (si, s) in beam.iter().enumerate() {
            // Loads decayed to now.
            let decay = 0.5f64.powf((g.ms - s.load_ms) as f64 / LOAD_HALF_LIFE_MS);
            let mut load = [0.0f64; MAX_LANES];
            let mut hands = [0.0f64; 2];
            for l in 0..n {
                load[l] = s.load[l] * decay;
                hands[(l >= half) as usize] += load[l];
            }
            // The cost of each note on each lane.
            costs.clear();
            for (j, &i) in ids.iter().enumerate() {
                let note = &g.notes[i];
                let id = identity(kind, note);
                let snd = voice_of(kind, note, voices);
                let prev = s
                    .recent
                    .iter()
                    .find(|r| r.0 == id && g.ms - r.2 <= repeat_ms)
                    .map(|r| (r.1, r.2, r.3));
                // `jj`: the second hit of a sound may stay where the first
                // was (if nothing else hit that lane since); a third may not.
                let own = note.from.is_none();
                let double = match prev {
                    Some((lane, ms, false))
                        if a.jj && own && !fig && s.last[lane as usize] == ms =>
                    {
                        Some(lane as usize)
                    }
                    _ => None,
                };
                let tripled = match prev {
                    Some((lane, _, true)) if a.jj => Some(lane as usize),
                    _ => None,
                };
                let prev = prev.map(|p| p.0);
                let mut target = liked[gi][i];
                if kind == Source::Drums && a.stick && note.from.is_none() && !fig {
                    let d = note.origin.min(5) as usize;
                    // `flip`: the drum's two lanes are on the other side.
                    let side = |l: u8| if flips[gi][i] { n as u8 - 1 - l } else { l };
                    let (home, alt) = (side(home[d]), side(alt[d]));
                    if let Some(lane) = double {
                        target = Some(lane as f64);
                    } else if let Some(last_lane) = prev {
                        target = Some(if last_lane == home { alt } else { home } as f64);
                    }
                }
                // Plain notes like the inner lanes.
                if (edge || trig) && !accents[j] {
                    target = target.map(|t| t.clamp(1.0, (n - 2) as f64));
                }
                // `trig`: an accent likes no lane but the outer ones.
                if trig && accents[j] {
                    target = None;
                }
                for l in 0..n {
                    let mut cost = noise[l];
                    let gap = (g.ms - s.last[l]) as f64;
                    let shortest = if double == Some(l) {
                        jack * DOUBLE
                    } else {
                        jack
                    };
                    if gap < shortest {
                        cost += JACK_BASE + JACK * (jack - gap) / jack;
                    } else if tripled == Some(l) && gap < repeat_ms as f64 {
                        cost += JACK_BASE;
                    }
                    // A keyboard chart's lane hit on and on about every
                    // eighth (an anchor), but for one sound kept on its lane.
                    if keys
                        && gap <= ANCHOR_MS as f64
                        && s.streak[l] >= ANCHOR_FREE
                        && double != Some(l)
                    {
                        cost += ANCHOR;
                    }
                    // A keyboard chart: a sound back on its lane, not
                    // another's (hand-made charts with key sounds: 37% of
                    // their eighth jacks are of another sound).
                    if keys && gap >= shortest && gap <= ANCHOR_MS as f64 {
                        cost += if s.snd[l] == snd {
                            -SAME_SOUND
                        } else {
                            OTHER_SOUND
                        };
                    }
                    if let Some(t) = target {
                        cost += prefer * (l as f64 - t).abs();
                    }
                    if let (true, Some(last_lane)) = (a.trill, prev) {
                        let d = (l as i32 - last_lane as i32).unsigned_abs();
                        cost += TRILL * d.saturating_sub(1) as f64;
                    }
                    if a.bal {
                        cost += LANE_LOAD * load[l];
                    }
                    if outer(l) {
                        if accents[j] {
                            cost -= if trig { TRIG_ACCENT } else { EDGE_ACCENT };
                        } else {
                            cost += EDGE_PLAIN;
                        }
                        let soon = g.ms - s.edge_ms < EDGE_GAP_MS;
                        if edge && soon {
                            cost += EDGE_SOON;
                        }
                        if trig && soon && s.edge_side == (l != 0) as u8 {
                            cost += TRIG_SAME;
                        }
                    }
                    costs.push(cost);
                }
            }
            let quick = g.ms - s.group_ms < FAST_MS;
            // Lanes a long note still holds take nothing; with fewer free
            // lanes than notes, the first notes by original lane play.
            let mut busy = 0u16;
            for l in 0..n {
                if s.held[l] >= g.ms {
                    busy |= 1 << l;
                }
            }
            let free = |mask: u16| mask & busy == 0 && !hides(n, mask, busy);
            // As many notes as have lanes: fewer where every set of lanes
            // would hide an outer note (8K).
            let mut fit = k.min(n - busy.count_ones() as usize);
            while fit > 0 && !sets[fit].iter().any(|(mask, _)| free(*mask)) {
                fit -= 1;
            }
            // A keyboard chart's group may leave one note to play by itself
            // where too few lanes are free of a jack for all its notes (a 4K
            // chord of four right after a fast roll, Cross Galaxy 77).
            let quick_lanes = (0..n).filter(|&l| g.ms - s.last[l] < QUICK_JACK_MS).count();
            let short = keys && fit >= 1 && quick_lanes + k > n;
            let fits = if short { fit - 1..=fit } else { fit..=fit };
            for (fit, (mask, lanes)) in fits.flat_map(|f| sets[f].iter().map(move |x| (f, x))) {
                if !free(*mask) {
                    continue;
                }
                let mut cost = s.cost + DROP * (k - fit) as f64;
                let chosen = (0..k).filter(|&j| rank[gi][ids[j]] < fit);
                for (j, &lane) in chosen.zip(lanes) {
                    cost += costs[j * n + lane as usize];
                }
                if a.bal {
                    let mut h = hands;
                    for &lane in lanes {
                        h[(lane as usize >= half) as usize] += 1.0;
                    }
                    cost += HAND_LOAD * (h[0] - h[1]).abs();
                }
                // 4K keyboard charts: in a quick stream of two notes
                // together, two split in a row make both hands trill; one
                // hand each in turn (12 34) is how hand-made charts play it.
                let chord_stream = n == 4
                    && matches!(kind, Source::Keys { .. })
                    && quick
                    && fit == 2
                    && s.mask.count_ones() == 2;
                if a.split && fit == 2 {
                    let (x, y) = (lanes[0] as usize, lanes[1] as usize);
                    let one_hand = (x < half) == (y < half);
                    if chord_stream {
                        if !one_hand && side_of(s.mask) == 2 {
                            cost += JUMP_TRILL;
                        }
                    } else if one_hand {
                        cost += SPLIT_HAND;
                    }
                    if n >= 6 && y == x + 1 {
                        cost += SPLIT_NEXT;
                    }
                }
                if keys {
                    for t in hand_trills(&s.trill, *mask, g.ms, half) {
                        cost += HAND_TRILL * t.3.saturating_sub(TRILL_FREE) as f64;
                    }
                }
                if let Some(Some(hands)) = want.get(gi) {
                    if side_of(*mask) != *hands {
                        cost += MOTIF;
                    }
                }
                if a.hand && quick {
                    let side = side_of(*mask);
                    // `jj`: hitting the last group's lanes again is no run.
                    let again = a.jj && lanes.iter().all(|&l| s.last[l as usize] == s.group_ms);
                    if side != 2 && side == s.side && !again {
                        let over = (s.run + 1).saturating_sub(free_run);
                        cost += HAND_RUN * over as f64;
                    }
                }
                next.push((cost, si as u32, *mask));
            }
        }
        // Lowest cost first; ties by the order they were made in. Of
        // placements alike in the lanes they just hit, how long ago each
        // lane was hit and their hand run, only the cheapest is kept.
        next.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
        seen.clear();
        let mut kept = Vec::with_capacity(BEAM);
        for &(cost, si, mask) in &next {
            let s = &beam[si as usize];
            let mut sig = [0u8; MAX_LANES];
            for (l, v) in sig.iter_mut().enumerate().take(n) {
                if mask & 1 << l == 0 {
                    *v = ((g.ms - s.last[l]) as f64 / bucket).clamp(0.0, 4.0) as u8;
                }
            }
            let side = side_of(mask);
            let run = if a.hand && g.ms - s.group_ms < FAST_MS && side != 2 && side == s.side {
                s.run + 1
            } else {
                0
            };
            let outer_hit = mask & (1 | 1 << (n - 1));
            let edge_mask = (edge || trig) && outer_hit != 0;
            let edge_ms = if edge_mask { g.ms } else { s.edge_ms };
            let edge_side = match outer_hit {
                _ if !edge_mask => s.edge_side,
                1 => 0,
                m if m == 1 << (n - 1) => 1,
                _ => 2,
            };
            let recent_edge = (edge || trig) && g.ms - edge_ms < EDGE_GAP_MS;
            let edge_sig = if trig {
                recent_edge as u8 * (1 + edge_side)
            } else {
                recent_edge as u8
            };
            let run_sig = run.min(4 + free_run) as u8;
            let trill = if keys {
                hand_trills(&s.trill, mask, g.ms, half)
            } else {
                s.trill
            };
            let trill_sig = trill[0].3.min(TRILL_FREE + 1) * 8 + trill[1].3.min(TRILL_FREE + 1);
            let mut streak = s.streak;
            if keys {
                for l in (0..n).filter(|l| mask & 1 << l != 0) {
                    streak[l] = if g.ms - s.last[l] <= ANCHOR_MS {
                        streak[l].saturating_add(1)
                    } else {
                        1
                    };
                }
            }
            let streak_sig = (0..n)
                .filter(|&l| streak[l] >= ANCHOR_FREE)
                .fold(0u8, |m, l| m | 1 << l);
            // The lanes held after this group, and to when.
            let fit = mask.count_ones() as usize;
            let mut held = [0i64; MAX_LANES];
            for (l, v) in held.iter_mut().enumerate().take(n) {
                if s.held[l] >= g.ms {
                    *v = s.held[l];
                }
            }
            let chosen = || ids.iter().filter(|&&i| rank[gi][i] < fit);
            let lanes = || (0..n as u8).filter(|l| mask & 1 << l != 0);
            for (&i, lane) in chosen().zip(lanes()) {
                let hold = g.notes[i].hold_ms as i64;
                if hold > 0 {
                    held[lane as usize] = g.ms + hold;
                }
            }
            if !seen.insert((
                mask,
                sig,
                side * a.hand as u8,
                run_sig,
                edge_sig,
                held,
                trill_sig,
                streak_sig,
            )) {
                continue;
            }
            let mut t = s.clone();
            t.cost = cost;
            let decay = 0.5f64.powf((g.ms - s.load_ms) as f64 / LOAD_HALF_LIFE_MS);
            for v in t.load.iter_mut() {
                *v *= decay;
            }
            t.load_ms = g.ms;
            t.group_ms = g.ms;
            t.side = side;
            t.run = run;
            t.mask = mask;
            t.trill = trill;
            t.streak = streak;
            t.edge_ms = edge_ms;
            t.edge_side = edge_side;
            for (&i, lane) in chosen().zip(lanes()) {
                // A long note's lane counts as hit until it lets go.
                let hold = g.notes[i].hold_ms as i64;
                t.last[lane as usize] = g.ms + hold;
                if hold > 0 {
                    t.held[lane as usize] = g.ms + hold;
                }
                t.load[lane as usize] += 1.0;
                t.snd[lane as usize] = voice_of(kind, &g.notes[i], voices);
                let id = identity(kind, &g.notes[i]);
                let stayed = s
                    .recent
                    .iter()
                    .find(|r| r.0 == id && g.ms - r.2 <= repeat_ms)
                    .is_some_and(|r| r.1 == lane);
                t.recent.copy_within(0..RECENT - 1, 1);
                t.recent[0] = (id, lane, g.ms, stayed);
            }
            nodes.push((s.node, mask));
            t.node = (nodes.len() - 1) as u32;
            kept.push(t);
            if kept.len() == BEAM {
                break;
            }
        }
        beam = kept;
    }

    // Back from the best placement.
    let best = beam
        .iter()
        .min_by(|x, y| x.cost.total_cmp(&y.cost))
        .map_or(0, |s| s.node);
    let mut masks = vec![0u16; groups.len()];
    let mut at = best;
    for &gi in play.iter().rev() {
        masks[gi] = nodes[at as usize].1;
        at = nodes[at as usize].0;
    }
    let lanes = groups
        .iter()
        .enumerate()
        .map(|(gi, g)| {
            let mut out = vec![None; g.notes.len()];
            let lanes = (0..n as u8).filter(|l| masks[gi] & 1 << l != 0);
            let fit = masks[gi].count_ones() as usize;
            let chosen = order[gi].iter().filter(|&&i| rank[gi][i] < fit);
            for (&i, lane) in chosen.zip(lanes) {
                out[i] = Some(lane);
            }
            out
        })
        .collect();
    (masks, lanes)
}

/// Each note's liked lane (`None`: any), by group. Other parts' notes like
/// none.
fn liked_lanes(
    a: &Arrange,
    kind: Source,
    n: usize,
    groups: &[Group],
    homes: &[[u8; 6]],
) -> Vec<Vec<Option<f64>>> {
    let top = (n - 1) as f64;
    let none = |g: &Group| vec![None; g.notes.len()];
    match kind {
        Source::Drums => groups
            .iter()
            .zip(homes)
            .map(|(g, home)| {
                if g.borrowed() {
                    return none(g);
                }
                g.notes
                    .iter()
                    .map(|note| a.home.then(|| home[note.origin.min(5) as usize] as f64))
                    .collect()
            })
            .collect(),
        Source::Strings if !a.pitch => groups
            .iter()
            .map(|g| {
                if g.borrowed() {
                    return none(g);
                }
                g.notes
                    .iter()
                    .map(|note| Some(note.origin.min(2) as f64 * top / 2.0))
                    .collect()
            })
            .collect(),
        // The lane's place from left to right, kept on the new lanes.
        Source::Keys { lanes } => groups
            .iter()
            .map(|g| {
                if g.borrowed() {
                    return none(g);
                }
                let last = lanes.max(2) as f64 - 1.0;
                g.notes
                    .iter()
                    .map(|note| Some((note.origin as f64).min(last) / last * top))
                    .collect()
            })
            .collect(),
        Source::Strings => {
            let mut out: Vec<Vec<Option<f64>>> = groups.iter().map(none).collect();
            let main: Vec<usize> = (0..groups.len())
                .filter(|&i| !groups[i].borrowed())
                .collect();
            let mut start = 0;
            while start < main.len() {
                let mut end = start + 1;
                while end < main.len()
                    && groups[main[end]].ms - groups[main[end - 1]].ms < PHRASE_GAP_MS
                {
                    end += 1;
                }
                let phrase = &main[start..end];
                let pitches = phrase
                    .iter()
                    .flat_map(|&i| groups[i].notes.iter().map(|n| (n.key & 0xff) as f64));
                let (lo, hi) =
                    pitches.fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p), hi.max(p)));
                for &i in phrase {
                    let g = &groups[i];
                    // A chord's notes keep their fret order around its pitch.
                    let k = g.notes.len() as f64;
                    out[i] = g
                        .notes
                        .iter()
                        .enumerate()
                        .map(|(rank, note)| {
                            let p = (note.key & 0xff) as f64;
                            let at = if hi > lo {
                                (p - lo) / (hi - lo) * top
                            } else {
                                top / 2.0
                            };
                            let spread = rank as f64 - (k - 1.0) / 2.0;
                            Some((at + spread).clamp(0.0, top))
                        })
                        .collect();
                }
                start = end;
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_in_one_spelling() {
        let a = Arrange::parse("6k+trill+pitch+j180+r2+s7").unwrap();
        assert_eq!(a.key(), "6k+pitch+trill+j180+r2+s7");
        assert_eq!(Arrange::parse(&a.key()), Some(a));
        let plain = Arrange::parse("4k").unwrap();
        assert_eq!(plain.key(), "4k");
        for bad in [
            "5k", "4", "4k+foo", "4k+r10", "4k+j", "4k+j0", "4k+jx", "k", "4k+s-1", "4k+mix10",
            "4k+mix", "4k+d0", "4k+mixa", "4k+run", "4k+run1", "4k+run7",
        ] {
            assert_eq!(Arrange::parse(bad), None, "{bad}");
        }
        let all = Arrange {
            lanes: 8,
            auto: false,
            pitch: true,
            home: true,
            stick: true,
            trill: true,
            bal: true,
            hand: true,
            vary: true,
            edge: true,
            split: true,
            jj: true,
            fig: true,
            motif: true,
            acc: true,
            trig: false,
            even: true,
            flip: true,
            sect: false,
            pat: false,
            nn: false,
            rule: false,
            ln: true,
            tl: true,
            voc: true,
            dbl: true,
            copy: false,
            orig: false,
            intent: false,
            run: 3,
            jack_ms: Some(150),
            thin_ms: Some(90),
            mix: 4,
            noise: 9,
            seed: 12345,
        };
        assert_eq!(
            all.key(),
            "8k+pitch+home+stick+trill+bal+hand+vary+edge+split+jj+fig+motif+acc+even+flip+ln+tl+voc+dbl+j150+d90+run3+mix4+r9+s12345"
        );
        assert_eq!(Arrange::parse(&all.key()), Some(all));
    }

    #[test]
    fn the_intent_key_keeps_only_the_jack_time() {
        let a = Arrange::parse("8k+int+split+j150+s9").unwrap();
        let r = a.for_part(Source::Keys { lanes: 8 });
        assert_eq!(r.key(), "8k+int+j150");
        assert_eq!(Arrange::parse(&r.key()), Some(r));
        assert_eq!(Preset::parse("int"), Some(Preset::Intent));
        assert_eq!(Preset::Intent.arrange(8).key(), "8k+int");
    }

    #[test]
    fn a_part_drops_the_other_parts_features_and_an_unused_seed() {
        let a = Arrange::parse("6k+pitch+home+stick+edge+s5").unwrap();
        assert_eq!(a.for_part(Source::Drums).key(), "6k+home+stick");
        assert_eq!(a.for_part(Source::Strings).key(), "6k+pitch");
        let a = Arrange::parse("6k+ln+auto").unwrap();
        assert_eq!(a.for_part(Source::Strings).key(), "6k+auto");
        assert!(resolve(&a, Source::Strings, &[]).ln);
        assert!(!resolve(&a, Source::Drums, &[]).ln);
        let a = Arrange::parse("6k+pitch+ln").unwrap();
        assert_eq!(a.for_part(Source::Keys { lanes: 7 }).key(), "6k");
        let a = Arrange::parse("8k+vary+edge+s5").unwrap();
        assert_eq!(a.for_part(Source::Drums).key(), "8k+vary+edge+s5");
    }

    #[test]
    fn an_outer_lane_of_8k_never_plays_with_all_three_keys_beside_it() {
        // Chords of four to eight keys of a 7 key chart, some under a long
        // note: on 8K no chord may fill a side, with the held lanes counted.
        let kind = Source::Keys { lanes: 8 };
        let mut groups = Vec::new();
        for i in 0..64u32 {
            let size = 4 + (i % 5) as u8;
            let first = (i % 3) as u8;
            groups.push(Group {
                ms: i as i64 * 400,
                bar: i / 4,
                slot: (i % 4) as u16 * BAR_SLOTS / 4,
                accent: 0,
                notes: (0..size)
                    .map(|j| Note {
                        origin: (first + j) % 8,
                        key: j as u16,
                        ticks: 0,
                        hold_ms: if i % 7 == 3 && j < 2 { 900 } else { 0 },
                        from: None,
                    })
                    .collect(),
            });
        }
        for key in ["8k", "8k+auto", "8k+bal+hand+edge", "8k+bal+trig"] {
            let a = Arrange::parse(key).unwrap();
            let lanes = arrange(&a, kind, 125, &groups);
            let mut held = [i64::MIN; 8];
            let mut played = 0;
            for (g, lanes) in groups.iter().zip(&lanes) {
                let mut mask = 0u16;
                let mut busy = 0u16;
                for (l, until) in held.iter().enumerate() {
                    if *until >= g.ms {
                        busy |= 1 << l;
                    }
                }
                for (note, lane) in g.notes.iter().zip(lanes) {
                    if let Some(l) = *lane {
                        mask |= 1 << l;
                        if note.hold_ms > 0 {
                            held[l as usize] = g.ms + note.hold_ms as i64;
                        }
                    }
                }
                assert_eq!(mask & busy, 0, "{key}: a note under a long note");
                for side in SIDES {
                    let filled = (mask | busy) & side == side && mask & side != 0;
                    assert!(!filled, "{key}: {mask:08b} over {busy:08b} at {}", g.ms);
                }
                played += mask.count_ones();
            }
            // Three keys and an outer lane still play together, and six at once.
            assert!(played > 64 * 4, "{key}: {played} notes play");
        }
        // Fewer lanes have no outer bars: every lane can play at once.
        let six = arrange(&Arrange::parse("6k").unwrap(), kind, 125, &groups);
        assert!(six.iter().any(|l| l.iter().flatten().count() == 6));
    }

    #[test]
    fn flip_moves_the_kick_to_the_other_side_when_its_bar_comes_back() {
        // Six bars of a kick on every beat with a hat between the beats.
        // Keyboard chart: the kick is sound 1 on the first lane, the hat
        // sound 2 on the last. Drum chart: bass drum and hi-hat.
        let bars = |kick: Note, hat: Note| -> Vec<Group> {
            let mut groups = Vec::new();
            for bar in 0..6u32 {
                for eighth in 0..8u32 {
                    groups.push(Group {
                        ms: (bar * 8 + eighth) as i64 * 250,
                        bar,
                        slot: eighth as u16 * BAR_SLOTS / 8,
                        accent: 0,
                        notes: vec![if eighth % 2 == 0 { kick } else { hat }],
                    });
                }
            }
            groups
        };
        let plain = |origin: u8, key: u16| Note {
            origin,
            key,
            ticks: 0,
            hold_ms: 0,
            from: None,
        };
        // (kind, key without flip, groups, the kick's lane, its flipped lane, the hat's lane)
        let cases = [
            (
                Source::Keys { lanes: 4 },
                "4k",
                bars(plain(0, 1), plain(3, 2)),
                [0u8, 3, 3],
            ),
            (
                Source::Drums,
                "4k+home",
                bars(plain(2, 36), plain(0, 42)),
                [2, 1, 0],
            ),
            (
                Source::Drums,
                "6k+home+stick",
                bars(plain(2, 36), plain(0, 42)),
                [2, 3, 0],
            ),
        ];
        for (kind, key, groups, [kick, flipped, hat]) in cases {
            let lanes_of = |key: &str| -> Vec<u8> {
                arrange(&Arrange::parse(key).unwrap(), kind, 125, &groups)
                    .iter()
                    .map(|l| l[0].unwrap())
                    .collect()
            };
            let without = lanes_of(key);
            let with = lanes_of(&format!("{key}+flip"));
            for (i, g) in groups.iter().enumerate() {
                if g.slot % (BAR_SLOTS / 4) == 0 {
                    assert_eq!(without[i], kick, "{key}: the kick of bar {}", g.bar);
                    let want = if g.bar % 2 == 1 { flipped } else { kick };
                    assert_eq!(with[i], want, "{key}+flip: the kick of bar {}", g.bar);
                } else {
                    // The other notes stay where they were.
                    assert_eq!((without[i], with[i]), (hat, hat), "{key}: bar {}", g.bar);
                }
            }
        }
        // Another kick pattern starts its own count: its first bar is not flipped.
        let (kind, mut groups) = (Source::Keys { lanes: 4 }, bars(plain(0, 1), plain(3, 2)));
        groups.retain(|g| g.bar != 1 || g.slot != BAR_SLOTS / 2);
        let lanes = arrange(&Arrange::parse("4k+flip").unwrap(), kind, 125, &groups);
        let kicks = |bar: u32| -> Vec<u8> {
            groups
                .iter()
                .zip(&lanes)
                .filter(|(g, _)| g.bar == bar && g.slot % (BAR_SLOTS / 4) == 0)
                .map(|(_, l)| l[0].unwrap())
                .collect()
        };
        assert_eq!(kicks(1), [0, 0, 0]);
        assert_eq!(kicks(2), [3, 3, 3, 3]);
        // With a preset's other features on, the kick still changes hands.
        for lanes in LANE_COUNTS {
            let groups = bars(plain(0, 1), plain(3, 2));
            let flow = Arrange {
                flip: true,
                ..Preset::Flow.arrange(lanes)
            };
            let placed = arrange(&flow, Source::Keys { lanes: 4 }, 125, &groups);
            let left = |bar: u32| {
                groups
                    .iter()
                    .zip(&placed)
                    .filter(|(g, _)| g.bar == bar && g.slot % (BAR_SLOTS / 4) == 0)
                    .filter(|(_, l)| l[0].unwrap() < lanes / 2)
                    .count()
            };
            assert_eq!(
                (0..6).map(left).collect::<Vec<_>>(),
                [4, 0, 4, 0, 4, 0],
                "{lanes}K: kicks on the left hand by bar"
            );
        }
    }

    #[test]
    fn splitmix_matches_the_reference() {
        // The first outputs of the reference generator from seed 0.
        let mut r = SplitMix64::new(0);
        assert_eq!(r.next_u64(), 0xe220_a839_7b1d_cdaf);
        assert_eq!(r.next_u64(), 0x6e78_9e6a_a1b9_65f4);
    }

    fn note(kind: Source, origin: u8) -> Note {
        Note {
            origin,
            key: match kind {
                Source::Drums => 36,
                Source::Strings => 0x2400 | (0x30 + origin as u16),
                Source::Keys { .. } => 1 + origin as u16,
            },
            ticks: 0,
            hold_ms: 0,
            from: None,
        }
    }

    fn group(ms: i64, notes: Vec<Note>) -> Group {
        Group {
            ms,
            bar: (ms / 2000) as u32,
            slot: ((ms % 2000) * BAR_SLOTS as i64 / 2000) as u16,
            accent: 0,
            notes,
        }
    }

    /// Groups at those ms; a bar is 2 s (120 BPM 4/4).
    fn run(kind: Source, origins: &[(i64, &[u8])]) -> Vec<Group> {
        origins
            .iter()
            .map(|&(ms, o)| group(ms, o.iter().map(|&origin| note(kind, origin)).collect()))
            .collect()
    }

    fn lanes_of(out: &[Vec<Option<u8>>]) -> Vec<Option<u8>> {
        out.iter().map(|l| l[0]).collect()
    }

    #[test]
    fn song_drums_keep_their_lanes_and_fills_sweep() {
        // 16 bars of a groove (eighth hi-hats, kick on 1 and 3, snare on 2
        // and 4, a crash on each bar's start); bar 7 and 15 a tom fill.
        let mut hits: Vec<(i64, Vec<u8>)> = Vec::new();
        for bar in 0..16i64 {
            let t = bar * 2000;
            if bar % 8 == 7 {
                for (i, d) in [1u8, 1, 3, 3, 3, 4, 4, 4].iter().enumerate() {
                    hits.push((t + i as i64 * 250, vec![*d]));
                }
                continue;
            }
            for i in 0..8i64 {
                let mut g = vec![0u8];
                if i == 0 {
                    g = vec![2, 5];
                }
                if i == 4 {
                    g.push(2);
                }
                if i % 4 == 2 {
                    g.push(1);
                }
                hits.push((t + i * 250, g));
            }
        }
        let groups: Vec<Group> = hits
            .iter()
            .map(|(ms, o)| group(*ms, o.iter().map(|&d| note(Source::Drums, d)).collect()))
            .collect();
        let a = Preset::Song.arrange(8).for_part(Source::Drums);
        let out = arrange(&a, Source::Drums, 150, &groups);
        let mut lanes: [std::collections::BTreeSet<u8>; 6] = Default::default();
        for (g, row) in groups.iter().zip(&out) {
            for (n, l) in g.notes.iter().zip(row) {
                let l = l.expect("every drum plays");
                if g.bar % 8 != 7 && n.origin != 5 {
                    lanes[n.origin as usize].insert(l);
                }
            }
        }
        // Outside the fills each drum keeps to two lanes at most, none outer.
        for set in &lanes {
            assert!(
                set.len() <= 2 && !set.contains(&0) && !set.contains(&7),
                "{lanes:?}"
            );
        }
        // The fill goes left to right.
        let fill: Vec<u8> = groups
            .iter()
            .zip(&out)
            .filter(|(g, _)| g.bar == 7)
            .map(|(_, r)| r[0].unwrap())
            .collect();
        assert!(
            fill.windows(2).all(|w| w[0] <= w[1]) && fill[0] < fill[7],
            "{fill:?}"
        );
        // The same bar is laid out the same.
        let bar = |b: u32| -> Vec<_> {
            groups
                .iter()
                .zip(&out)
                .filter(|(g, _)| g.bar == b)
                .map(|(_, r)| r.clone())
                .collect()
        };
        assert_eq!(bar(2), bar(4));
    }

    #[test]
    fn a_fast_repeat_moves_off_its_lane() {
        // Sixteenths at 150 BPM (100 ms) on one fret.
        let groups = run(
            Source::Strings,
            &(0..16).map(|i| (i * 100, &[1u8][..])).collect::<Vec<_>>(),
        );
        let a = Arrange::parse("6k+trill").unwrap();
        let lanes = arrange(&a, Source::Strings, 180, &groups);
        let flat: Vec<u8> = lanes.iter().map(|l| l[0].unwrap()).collect();
        for w in flat.windows(2) {
            assert_ne!(w[0], w[1], "{flat:?}");
            assert_eq!((w[0] as i32 - w[1] as i32).abs(), 1, "{flat:?}");
        }
    }

    fn longest_one_hand_run(flat: &[u8], n: u8) -> usize {
        let (mut run, mut longest) = (1, 1);
        for w in flat.windows(2) {
            run = if (w[0] < n / 2) == (w[1] < n / 2) {
                run + 1
            } else {
                1
            };
            longest = longest.max(run);
        }
        longest
    }

    #[test]
    fn hand_sends_a_fast_run_between_the_hands() {
        // A fast R-G trill: both frets like the left hand.
        let groups = run(
            Source::Strings,
            &(0..32)
                .map(|i| (i * 110, [&[0u8][..], &[1]][i as usize % 2]))
                .collect::<Vec<_>>(),
        );
        let flat = |key: &str| -> Vec<u8> {
            lanes_of(&arrange(
                &Arrange::parse(key).unwrap(),
                Source::Strings,
                125,
                &groups,
            ))
            .into_iter()
            .map(Option::unwrap)
            .collect()
        };
        let without = flat("6k");
        let with = flat("6k+hand");
        assert!(longest_one_hand_run(&with, 6) <= 3, "{with:?}");
        assert!(
            longest_one_hand_run(&with, 6) < longest_one_hand_run(&without, 6),
            "{without:?} {with:?}"
        );
    }

    #[test]
    fn auto_is_written_alone_and_chooses_by_the_chart() {
        let a = Arrange::parse("6k+auto+pitch+j150").unwrap();
        assert_eq!(a.for_part(Source::Strings).key(), "6k+auto");
        assert_eq!(Arrange::parse("6k+auto").unwrap().key(), "6k+auto");
        // A sparse drum chart keeps doubles; a dense one does not.
        let sparse = run(
            Source::Drums,
            &(0..40).map(|i| (i * 500, &[1u8][..])).collect::<Vec<_>>(),
        );
        let dense = run(
            Source::Drums,
            &(0..400).map(|i| (i * 100, &[1u8][..])).collect::<Vec<_>>(),
        );
        assert!(auto(6, Source::Drums, &sparse).jj);
        assert!(!auto(6, Source::Drums, &dense).jj);
        assert!(auto(6, Source::Strings, &dense).jj);
        assert_eq!(auto(4, Source::Strings, &sparse).run, 3);
        assert_eq!(auto(8, Source::Strings, &sparse).run, 2);
        // The lanes are those of the features it chose.
        let chosen = auto(6, Source::Drums, &sparse);
        assert_eq!(
            arrange(
                &Arrange::parse("6k+auto").unwrap(),
                Source::Drums,
                180,
                &sparse
            ),
            arrange(&chosen, Source::Drums, 180, &sparse)
        );
    }

    #[test]
    fn presets_have_names_and_differ() {
        for p in Preset::ALL {
            assert_eq!(Preset::parse(p.name()), Some(p));
        }
        assert_eq!(Preset::parse("auto"), None);
        assert_eq!(
            Preset::Alternate.arrange(6).key(),
            "6k+pitch+home+stick+bal+hand+vary+edge"
        );
        assert_eq!(
            Preset::Flow.arrange(4).for_part(Source::Strings).key(),
            "4k+pitch+bal+hand+vary+split+jj+fig+motif+acc+even+flip+run3"
        );
        assert_eq!(Preset::Easy.arrange(6).thin_ms, Some(150));
        assert_eq!(Preset::Session.arrange(6).mix, 5);
        assert_eq!(Preset::Neural.arrange(8).key(), "8k+nn7");
        // Patterns: the vocabulary, and on 8K keyboard charts the trigger
        // layer and accent doubles.
        let keys = Source::Keys { lanes: 8 };
        assert_eq!(
            Preset::Pattern.arrange(8).for_part(keys).key(),
            "8k+pat+tl+voc+dbl"
        );
        assert_eq!(
            Preset::Pattern.arrange(6).for_part(keys).key(),
            "6k+pat+voc"
        );
        assert_eq!(
            Preset::Pattern.arrange(8).for_part(Source::Drums).key(),
            "8k+pat+tl+voc"
        );
    }

    #[test]
    fn neural_keys_keep_only_the_seed() {
        let a = Arrange::parse("6k+nn+s12").unwrap();
        assert!(a.nn);
        assert_eq!(a.seed, 12);
        assert_eq!(a.key(), "6k+nn7+s12");
        let noisy = Arrange::parse("6k+nn+pitch+hand+r3+s12").unwrap();
        for kind in [Source::Drums, Source::Strings, Source::Keys { lanes: 7 }] {
            assert_eq!(noisy.for_part(kind).key(), "6k+nn7+s12");
        }
    }

    #[test]
    fn fig_lays_a_quick_run_out_as_a_figure_a_beat_long() {
        // Two bars of hi-hat sixteenths at 120 BPM (125 ms).
        let groups = run(
            Source::Drums,
            &(0..32).map(|i| (i * 125, &[0u8][..])).collect::<Vec<_>>(),
        );
        let flat = |key: &str| -> Vec<u8> {
            lanes_of(&arrange(
                &Arrange::parse(key).unwrap(),
                Source::Drums,
                125,
                &groups,
            ))
            .into_iter()
            .map(Option::unwrap)
            .collect()
        };
        let without = flat("6k+home");
        assert!(without.iter().all(|&l| l == without[0]), "{without:?}");
        let with = flat("6k+home+fig");
        for bar in with.chunks(16) {
            // The same four lanes each beat, and they are one of the figures.
            for j in 0..12 {
                assert_eq!(bar[j], bar[j + 4], "{with:?}");
            }
            let left = *bar[..4].iter().min().unwrap();
            let cell: Vec<u8> = bar[..4].iter().map(|l| l - left).collect();
            let known = FIGURES.iter().any(|(lanes, _)| {
                let low = *lanes.iter().min().unwrap();
                lanes.iter().map(|l| l - low).collect::<Vec<_>>() == cell
            });
            assert!(known, "{with:?}");
        }
        // The seed picks the figures.
        assert_eq!(with, flat("6k+home+fig"));
        let seeds: Vec<Vec<u8>> = (1..6).map(|s| flat(&format!("6k+home+fig+s{s}"))).collect();
        assert!(seeds.iter().any(|s| *s != with), "{with:?}");
    }

    #[test]
    fn motif_gives_a_returning_bar_the_hands_of_its_first_time() {
        // Bars X, Y, X: frets R (left) and B (right).
        let x: [(i64, &[u8]); 4] = [(0, &[0]), (500, &[2]), (1000, &[0]), (1500, &[2])];
        let y: [(i64, &[u8]); 4] = [(0, &[2]), (500, &[2]), (1000, &[0]), (1500, &[0])];
        let mut all = Vec::new();
        for (bar, pattern) in [x, y, x].iter().enumerate() {
            for &(ms, frets) in pattern {
                all.push((bar as i64 * 2000 + ms, frets));
            }
        }
        let groups = run(Source::Strings, &all);
        // The hands asked of the third bar are those the first was given.
        let masks: Vec<u16> = (0..12)
            .map(|i| if i % 2 == 0 { 0b000001 } else { 0b100000 })
            .collect();
        let want = motif_hands(Source::Strings, 6, &groups, &masks);
        assert_eq!(&want[..8], &[None; 8]);
        assert_eq!(&want[8..], &[Some(0), Some(1), Some(0), Some(1)]);
        // A calm chart: the bar comes back on the same lanes, even with `vary`.
        let a = Arrange::parse("6k+bal+hand+vary+motif+s3").unwrap();
        let lanes = lanes_of(&arrange(&a, Source::Strings, 180, &groups));
        assert_eq!(lanes[8..], lanes[..4], "{lanes:?}");
    }

    #[test]
    fn acc_sizes_chords_by_how_hard_the_song_hits() {
        let mut groups = run(
            Source::Strings,
            &[
                (0, &[0][..]),   // a bar's start
                (125, &[0, 1]),  // off the beat, no drum
                (500, &[0, 1]),  // a quarter beat
                (625, &[1]),     // off the beat, no drum
                (1125, &[0, 1]), // off the beat, a kick under it
                (1500, &[2]),    // a quarter beat, a snare under it
                (1625, &[1]),    // off the beat, a snare under it
            ],
        );
        groups[4].accent = 1;
        groups[5].accent = 2;
        groups[6].accent = 2;
        let a = Arrange::parse("6k+acc").unwrap();
        let got = accents(&a, Source::Strings, &groups);
        assert!(matches!(got[0], Accent::Double(_)));
        assert_eq!(got[1], Accent::Trim(1));
        assert_eq!(got[2], Accent::Keep);
        assert_eq!(got[3], Accent::Keep);
        assert_eq!(got[4], Accent::Keep);
        assert!(
            matches!(got[5], Accent::Double(n) if n.origin != 2 && n.key == groups[5].notes[0].key)
        );
        assert_eq!(got[6], Accent::Keep);
        // Not for drums, and not without the feature.
        assert!(accents(&a.for_part(Source::Drums), Source::Drums, &groups)
            .iter()
            .all(|x| *x == Accent::Keep));
        let plain = Arrange::parse("6k").unwrap();
        assert!(accents(&plain, Source::Strings, &groups)
            .iter()
            .all(|x| *x == Accent::Keep));
    }

    #[test]
    fn even_levels_quick_chords_and_fills_slow_beats() {
        // Two bars of eighths (250 ms) of single notes, then two bars of
        // sixteenths (125 ms) of R+G chords.
        let mut all: Vec<(i64, &[u8])> = (0..16).map(|i| (i * 250, &[0u8][..])).collect();
        all.extend((0..32).map(|i| (4000 + i * 125, &[0u8, 1][..])));
        let groups = run(Source::Strings, &all);
        let sizes = |key: &str| -> Vec<usize> {
            let a = Arrange::parse(key).unwrap();
            accents(&a, Source::Strings, &groups)
                .iter()
                .zip(&groups)
                .map(|(x, g)| match x {
                    Accent::Keep => g.notes.len(),
                    Accent::Trim(n) => *n,
                    Accent::Double(_) => g.notes.len() + 1,
                })
                .collect()
        };
        let plain = sizes("6k");
        assert!(plain[..16].iter().all(|&n| n == 1) && plain[16..].iter().all(|&n| n == 2));
        let even = sizes("6k+even");
        // No two quick groups in a row play two notes, and the quick part
        // has fewer keys than it had.
        for w in even[16..].windows(2) {
            assert!(w[0] == 1 || w[1] == 1, "{even:?}");
        }
        let keys = |v: &[usize]| v.iter().sum::<usize>();
        assert!(keys(&even[16..]) < keys(&plain[16..]), "{even:?}");
        // The slow part gets second notes on its beats.
        assert!(keys(&even[..16]) > 16, "{even:?}");
        assert!(even[..16].iter().step_by(2).any(|&n| n == 2), "{even:?}");
        // The keys in any second stay close: the hardest second is no more
        // than twice the easiest (it was over three times).
        let load = |v: &[usize]| -> (usize, usize) {
            let per: Vec<usize> = (0..8)
                .map(|sec| {
                    groups
                        .iter()
                        .zip(v)
                        .filter(|(g, _)| g.ms / 1000 == sec)
                        .map(|(_, n)| *n)
                        .sum()
                })
                .collect();
            (*per.iter().min().unwrap(), *per.iter().max().unwrap())
        };
        let (lo, hi) = load(&plain);
        assert!(hi > 3 * lo, "{plain:?}");
        let (lo, hi) = load(&even);
        assert!(hi <= 2 * lo, "{even:?}");
        // Not for drums.
        assert_eq!(
            Arrange::parse("6k+even")
                .unwrap()
                .for_part(Source::Drums)
                .key(),
            "6k"
        );
    }

    #[test]
    fn trig_puts_the_snares_on_the_beat_on_the_outer_lanes() {
        // Hi-hat eighths with a snare on beats 2 and 4, two bars.
        let mut all: Vec<(i64, &[u8])> = Vec::new();
        for i in 0..16 {
            let ms = i * 250;
            let backbeat = ms % 1000 == 500;
            all.push((ms, if backbeat { &[0, 1][..] } else { &[0][..] }));
        }
        let groups = run(Source::Drums, &all);
        let a = Arrange::parse("8k+home+trig").unwrap();
        let lanes = arrange(&a, Source::Drums, 180, &groups);
        let mut snares = 0;
        for (g, l) in groups.iter().zip(&lanes) {
            let hat = l[0].unwrap();
            assert!(hat != 0 && hat != 7, "{lanes:?}");
            if g.notes.len() == 2 {
                let snare = l[1].unwrap();
                assert!(snare == 0 || snare == 7, "{lanes:?}");
                snares += 1;
            }
        }
        assert_eq!(snares, 4);
        // `trig` takes the place of `edge`, and is for 8K only.
        assert_eq!(
            Arrange::parse("8k+edge+trig")
                .unwrap()
                .for_part(Source::Drums)
                .key(),
            "8k+trig"
        );
        assert_eq!(
            Arrange::parse("6k+trig")
                .unwrap()
                .for_part(Source::Drums)
                .key(),
            "6k"
        );
    }

    #[test]
    fn run_lets_a_few_quick_notes_stay_on_one_hand() {
        // The same fast R-G trill: `run3` keeps three on the hand they like.
        let groups = run(
            Source::Strings,
            &(0..32)
                .map(|i| (i * 110, [&[0u8][..], &[1]][i as usize % 2]))
                .collect::<Vec<_>>(),
        );
        let a = Arrange::parse("6k+hand+run3").unwrap();
        let flat: Vec<u8> = lanes_of(&arrange(&a, Source::Strings, 125, &groups))
            .into_iter()
            .map(Option::unwrap)
            .collect();
        let longest = longest_one_hand_run(&flat, 6);
        assert!((3..=4).contains(&longest), "{flat:?}");
        // Without `hand` there is nothing for `run` to change.
        let alone = Arrange::parse("6k+run3").unwrap();
        assert_eq!(alone.for_part(Source::Strings).key(), "6k");
    }

    #[test]
    fn split_puts_two_notes_on_two_hands_and_apart() {
        // R+G chords: both frets like the left half.
        let groups = run(
            Source::Strings,
            &(0..8).map(|i| (i * 500, &[0u8, 1][..])).collect::<Vec<_>>(),
        );
        let pairs = |key: &str| -> Vec<(u8, u8)> {
            arrange(&Arrange::parse(key).unwrap(), Source::Strings, 125, &groups)
                .iter()
                .map(|l| (l[0].unwrap(), l[1].unwrap()))
                .collect()
        };
        let without = pairs("6k");
        assert!(
            without.iter().any(|&(x, y)| y < 3 || x + 1 == y),
            "{without:?}"
        );
        let with = pairs("6k+split");
        for &(x, y) in &with {
            assert!(x < 3 && y >= 3 && y > x + 1, "{with:?}");
        }
    }

    #[test]
    fn jj_keeps_a_double_on_its_lane_and_moves_the_third() {
        // Snare doubles 150 ms apart at ADVANCED (shortest repeat 180 ms),
        // then three in a row.
        let times = [0, 150, 1000, 1150, 2000, 2150, 2300];
        let groups = run(
            Source::Drums,
            &times.iter().map(|&ms| (ms, &[1u8][..])).collect::<Vec<_>>(),
        );
        let flat = |key: &str| -> Vec<u8> {
            lanes_of(&arrange(
                &Arrange::parse(key).unwrap(),
                Source::Drums,
                180,
                &groups,
            ))
            .into_iter()
            .map(Option::unwrap)
            .collect()
        };
        let without = flat("6k+home+stick");
        assert_ne!(without[0], without[1], "{without:?}");
        let with = flat("6k+home+stick+jj");
        assert_eq!(with[0], with[1], "{with:?}");
        assert_eq!(with[2], with[3], "{with:?}");
        assert_eq!(with[4], with[5], "{with:?}");
        assert_ne!(with[5], with[6], "{with:?}");
        // Closer than three quarters of the shortest repeat is no double.
        let close = run(Source::Drums, &[(0, &[1u8][..]), (100, &[1])]);
        let a = Arrange::parse("6k+home+stick+jj").unwrap();
        let lanes = lanes_of(&arrange(&a, Source::Drums, 180, &close));
        assert_ne!(lanes[0], lanes[1]);
    }

    #[test]
    fn thinning_keeps_strong_beats_and_drops_the_rest_to_sounds() {
        // 16ths (125 ms) with d200: every other note at most, the beats kept.
        let groups = run(
            Source::Drums,
            &(0..32).map(|i| (i * 125, &[0u8][..])).collect::<Vec<_>>(),
        );
        let a = Arrange::parse("6k+home+d200").unwrap();
        let lanes = lanes_of(&arrange(&a, Source::Drums, 125, &groups));
        let kept: Vec<i64> = groups
            .iter()
            .zip(&lanes)
            .filter(|(_, l)| l.is_some())
            .map(|(g, _)| g.ms)
            .collect();
        assert!(kept.windows(2).all(|w| w[1] - w[0] >= 200), "{kept:?}");
        for beat in (0..4000).step_by(500) {
            assert!(kept.contains(&beat), "{beat} {kept:?}");
        }
        assert_eq!(kept.len(), 16);
    }

    #[test]
    fn edge_lanes_take_only_spaced_accents() {
        // 8ths of hi-hat with a crash every bar.
        let pattern: Vec<(i64, &[u8])> = (0..64)
            .map(|i| (i * 250, if i % 8 == 0 { &[5u8][..] } else { &[0u8][..] }))
            .collect();
        let groups = run(Source::Drums, &pattern);
        let a = Arrange::parse("8k+home+stick+bal+edge").unwrap();
        let lanes = lanes_of(&arrange(&a, Source::Drums, 125, &groups));
        let mut last = i64::MIN / 2;
        let mut outer = 0;
        for (g, l) in groups.iter().zip(&lanes) {
            let l = l.unwrap();
            if l == 0 || l == 7 {
                assert!(accent(Source::Drums, g, 0), "{} {l}", g.ms);
                assert!(g.ms - last >= EDGE_GAP_MS, "{}", g.ms);
                last = g.ms;
                outer += 1;
            }
        }
        assert!(outer >= 4, "{lanes:?}");
    }

    #[test]
    fn vary_lays_a_returning_bar_out_differently() {
        // The same bar eight times (2 s each, 8ths over three frets).
        let pattern: Vec<(i64, &[u8])> = (0..64)
            .map(|i| (i * 250, [&[0u8][..], &[1], &[2], &[1]][i as usize % 4]))
            .collect();
        let groups = run(Source::Strings, &pattern);
        let bars = |key: &str| -> Vec<Vec<Option<u8>>> {
            let lanes = lanes_of(&arrange(
                &Arrange::parse(key).unwrap(),
                Source::Strings,
                125,
                &groups,
            ));
            lanes.chunks(8).map(<[_]>::to_vec).collect()
        };
        let distinct = |b: &[Vec<Option<u8>>]| {
            let mut d = b.to_vec();
            d.sort();
            d.dedup();
            d.len()
        };
        let plain = bars("6k+bal");
        let varied = bars("6k+bal+vary+s3");
        assert!(distinct(&varied) > distinct(&plain), "{plain:?} {varied:?}");
        assert_eq!(varied, bars("6k+bal+vary+s3"));
    }

    #[test]
    fn mix_brings_other_parts_in_only_where_the_part_rests() {
        // Guitar plays the first 2 s, then rests 2 s; drums play 8ths all along.
        let mut groups = run(
            Source::Strings,
            &(0..8).map(|i| (i * 250, &[1u8][..])).collect::<Vec<_>>(),
        );
        for i in 0..16 {
            let n = Note {
                from: Some(Source::Drums),
                ..note(Source::Drums, 2)
            };
            groups.push(group(i * 250, vec![n]));
        }
        groups.sort_by_key(|g| (g.ms, g.borrowed()));
        let at = |key: &str| arrange(&Arrange::parse(key).unwrap(), Source::Strings, 125, &groups);
        let taken = |out: &[Vec<Option<u8>>]| -> Vec<i64> {
            groups
                .iter()
                .zip(out)
                .filter(|(g, l)| g.borrowed() && l[0].is_some())
                .map(|(g, _)| g.ms)
                .collect()
        };
        assert!(taken(&at("6k")).is_empty());
        let some = taken(&at("6k+mix5"));
        assert!(!some.is_empty());
        assert!(some.iter().all(|&ms| ms >= 2000), "{some:?}");
        assert!(taken(&at("6k+mix9")).len() >= some.len());
        // Every guitar note still plays on a lane.
        let out = at("6k+mix9");
        assert!(groups
            .iter()
            .zip(&out)
            .all(|(g, l)| g.borrowed() || l[0].is_some()));
    }

    #[test]
    fn chords_keep_their_size_up_to_the_lanes() {
        let groups = run(Source::Drums, &[(0, &[0, 1, 2, 3, 4, 5]), (500, &[0, 2])]);
        let a = Arrange::parse("4k+home").unwrap();
        let lanes = arrange(&a, Source::Drums, 125, &groups);
        assert_eq!(lanes[0].iter().filter(|l| l.is_some()).count(), 4);
        assert_eq!(lanes[1].iter().filter(|l| l.is_some()).count(), 2);
        let mut used: Vec<u8> = lanes[0].iter().flatten().copied().collect();
        used.sort();
        used.dedup();
        assert_eq!(used.len(), 4);
    }

    #[test]
    fn the_seed_changes_the_lanes_only_with_noise_or_vary() {
        let pattern: Vec<(i64, &[u8])> = (0..64)
            .map(|i| (i * 150, [&[0u8][..], &[1], &[2], &[1, 2]][i as usize % 4]))
            .collect();
        let groups = run(Source::Drums, &pattern);
        let at = |key: &str| arrange(&Arrange::parse(key).unwrap(), Source::Drums, 180, &groups);
        assert_eq!(at("6k+home+r3+s1"), at("6k+home+r3+s1"));
        assert_ne!(at("6k+home+r3+s1"), at("6k+home+r3+s2"));
        assert_eq!(at("6k+home+s1"), at("6k+home+s2"));
    }

    const KEYS7: Source = Source::Keys { lanes: 8 };

    fn hold(origin: u8, hold_ms: u32) -> Note {
        Note {
            hold_ms,
            ..note(KEYS7, origin)
        }
    }

    #[test]
    fn a_keyboard_chart_keeps_its_left_to_right_order() {
        // One note a second on each lane of a 9 button chart in turn.
        let kind = Source::Keys { lanes: 9 };
        let groups: Vec<Group> = (0..9)
            .map(|i| group(i as i64 * 1000, vec![note(kind, i)]))
            .collect();
        for lanes in LANE_COUNTS {
            let a = Arrange {
                lanes,
                ..Default::default()
            };
            let out = lanes_of(&arrange(&a, kind, 125, &groups));
            assert_eq!(out[0], Some(0), "{lanes}K");
            assert_eq!(out[8], Some(lanes - 1), "{lanes}K");
            let placed: Vec<u8> = out.iter().map(|l| l.unwrap()).collect();
            assert!(
                placed.windows(2).all(|w| w[0] <= w[1]),
                "{lanes}K {placed:?}"
            );
        }
        // Fewer lanes than the new count spread out too (5 keys to 8).
        let kind = Source::Keys { lanes: 5 };
        let groups: Vec<Group> = (0..5)
            .map(|i| group(i as i64 * 1000, vec![note(kind, i)]))
            .collect();
        let a = Arrange {
            lanes: 8,
            ..Default::default()
        };
        let out = lanes_of(&arrange(&a, kind, 125, &groups));
        assert_eq!((out[0], out[4]), (Some(0), Some(7)));
    }

    #[test]
    fn a_keyboard_arrangement_drops_the_gfdm_features() {
        let a = Arrange::parse("6k+pitch+home+stick+bal+acc+even").unwrap();
        assert_eq!(a.for_part(KEYS7).key(), "6k+bal");
    }

    #[test]
    fn a_long_note_holds_its_lane_to_its_end() {
        // A long note of a second on lane 0, with quick notes on the same
        // lane under it: none of them may land on the held lane.
        let mut groups = vec![group(0, vec![hold(0, 1000)])];
        for i in 1..=9 {
            groups.push(group(i * 100, vec![note(KEYS7, 0)]));
        }
        groups.push(group(1500, vec![note(KEYS7, 0)]));
        for key in ["4k", "4k+bal+hand+vary+split+jj+fig+motif+run3", "8k+auto"] {
            let a = Arrange::parse(key).unwrap();
            let out = lanes_of(&arrange(&a, KEYS7, 125, &groups));
            let held = out[0].expect("the long note plays");
            for (i, lane) in out.iter().enumerate().skip(1).take(9) {
                assert_ne!(*lane, Some(held), "{key}: note {i} on the held lane");
                assert!(lane.is_some(), "{key}: note {i} has a free lane");
            }
        }
    }

    #[test]
    fn notes_over_the_free_lanes_play_by_themselves() {
        // Three long notes hold three of four lanes; a chord of three comes
        // while they do: one note plays, the first by original lane.
        let groups = vec![
            group(0, vec![hold(1, 1000), hold(3, 1000), hold(5, 1000)]),
            group(500, vec![note(KEYS7, 2), note(KEYS7, 4), note(KEYS7, 6)]),
            group(2000, vec![note(KEYS7, 2), note(KEYS7, 4), note(KEYS7, 6)]),
        ];
        let a = Arrange::parse("4k").unwrap();
        let out = arrange(&a, KEYS7, 125, &groups);
        assert!(out[0].iter().all(|l| l.is_some()));
        let held: Vec<u8> = out[0].iter().map(|l| l.unwrap()).collect();
        assert!(out[1][0].is_some_and(|l| !held.contains(&l)));
        assert_eq!(&out[1][1..], &[None, None]);
        // Once they let go, the whole chord plays.
        assert!(out[2].iter().all(|l| l.is_some()));
    }

    #[test]
    fn a_keyboard_chart_arranges_the_same_every_time() {
        let mut groups = Vec::new();
        let mut r = SplitMix64::new(7);
        for i in 0..400 {
            let k = 1 + (r.next_u64() % 3) as usize;
            let mut notes: Vec<Note> = Vec::new();
            while notes.len() < k {
                let origin = (r.next_u64() % 8) as u8;
                if notes.iter().all(|n| n.origin != origin) {
                    let long = r.next_u64() % 9 == 0;
                    notes.push(hold(origin, if long { 300 } else { 0 }));
                }
            }
            groups.push(group(i * 90, notes));
        }
        for key in ["4k+auto", "6k+auto", "8k+auto", "6k+bal+vary+r3+s5"] {
            let a = Arrange::parse(key).unwrap();
            let first = arrange(&a, KEYS7, 125, &groups);
            assert_eq!(first, arrange(&a, KEYS7, 125, &groups), "{key}");
            // No two notes on one lane at once, and none under a long note.
            let mut held = [i64::MIN; 8];
            for (g, lanes) in groups.iter().zip(&first) {
                let mut used = 0u16;
                for (n, lane) in g.notes.iter().zip(lanes) {
                    let Some(l) = *lane else { continue };
                    assert_eq!(used & 1 << l, 0, "{key}: two notes on a lane");
                    used |= 1 << l;
                    assert!(held[l as usize] < g.ms, "{key}: a note under a long note");
                    held[l as usize] = if n.hold_ms > 0 {
                        g.ms + n.hold_ms as i64
                    } else {
                        i64::MIN
                    };
                }
            }
        }
    }
}
