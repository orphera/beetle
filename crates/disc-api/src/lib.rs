//! What the player sees of a console (CS) game disc reader: a disc gives its
//! charts (each as the BMS text that names it), its songs' word pictures and
//! its course tables; a chart gives its notes, its sounds as PCM and its
//! pictures. Everything here is plain data, so the reader can live apart
//! from the player (a plugin): the player knows nothing of a disc's formats.
//!
//! A chart is named by its disc (an image path or a drive, `E:`) and a key
//! the reader gives it (`000/sp_another`, `gfdm/120/dm2`).

pub mod drive;
pub mod gfdm;
pub mod plugin;
pub mod wire;

use std::collections::HashMap;

pub use drive::{as_drive_letter, is_disc_target, optical_drives};

/// Why a disc or a chart could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscError {
    /// No such file, an empty drive, or no chart with that key.
    NotFound,
    /// The disc is there but could not be read.
    Unreadable,
    /// A disc the reader knows by name but does not read yet (its name and
    /// product code), or one it does not know at all (`None`).
    NotSupported(Option<(String, String)>),
    /// The chart is not one the reader can make.
    NotAChart,
}

/// Opens discs. The reader the player is built with or loads.
pub trait DiscReader: Send + Sync {
    /// The disc at `source`, read afresh (a drive may hold another disc by now).
    fn open(&self, source: &str) -> Result<Box<dyn Disc>, DiscError>;

    /// Chart `key` of the disc at `source`. The reader may keep what it read
    /// of an image file for the next chart of the same disc.
    fn open_chart(&self, source: &str, key: &str) -> Result<Box<dyn DiscChart>, DiscError>;
}

/// A disc's songs.
pub trait Disc: Send {
    /// Every chart on the disc, in the disc's order.
    fn charts(&mut self) -> Vec<ListedChart>;

    /// The name the player files this disc's word pictures under (`iidx14`,
    /// `gfdm`): one per game, shared by every copy of it.
    fn names_slug(&self) -> &str;

    /// Each song's word pictures, by song id. Slow: the player asks only when
    /// its own copy is missing or older than the disc.
    fn song_names(&mut self) -> HashMap<u32, SongNames>;

    /// The disc's courses (dan and EXPERT), `None` when it has none.
    fn courses(&mut self) -> Option<CourseTable>;
}

/// A chart as a disc lists it.
#[derive(Debug, Clone)]
pub struct ListedChart {
    pub key: String,
    /// The song the chart belongs to (`SongNames`).
    pub song_id: u32,
    /// The chart as BMS text: its identity, and what the song list reads.
    pub bms: String,
}

/// One chart, open to be played.
pub trait DiscChart: Send {
    /// The chart as BMS text (as `ListedChart::bms`).
    fn bms(&mut self) -> Result<String, DiscError>;

    /// The chart laid out from the disc's own times, where the reader has
    /// that (closer than the BMS text, whose positions are rounded). `None`
    /// when the BMS text is the chart.
    fn native(&mut self) -> Result<Option<NativeChart>, DiscError>;

    /// The sounds `wanted` names (each by the id the chart plays it under and
    /// the name the chart gives it: `#WAVxx`, or the native chart's
    /// `sound_name`), decoded at the disc's volume. `done` hears how many have
    /// been decoded so far.
    fn sounds(&mut self, wanted: &[(u16, &str)], done: &mut dyn FnMut(usize)) -> Vec<(u16, Pcm)>;

    /// Whether `name` is the song's background music stream (not a key sound).
    fn is_music(&self, name: &str) -> bool;

    /// The background video (an MPEG program stream) and the aspect it is
    /// shown at, when the disc says.
    fn video(&mut self) -> Option<(Vec<u8>, Option<f32>)>;

    /// What the stage art shows, as a key the player caches the picture by.
    fn stage_key(&mut self) -> Option<String>;
    /// The stage art (loading card or banner), on a 4:3 canvas.
    fn stage_image(&mut self) -> Option<Rgba>;
    /// The song select's picture, as `stage_key` (the stage art's when the
    /// disc has no other).
    fn select_art_key(&mut self) -> Option<String> {
        self.stage_key()
    }
    /// The song select's picture, on a 4:3 canvas.
    fn select_art(&mut self) -> Option<Rgba> {
        self.stage_image()
    }
}

/// Which keys a native chart plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyMode {
    /// 7 keys and a scratch.
    Keys7,
    /// pop'n's 9 buttons.
    Keys9,
    /// Both sides: 7 keys and a scratch each.
    Keys14,
}

/// A chart laid out in bars, from the disc's own note times.
#[derive(Debug, Clone, Default)]
pub struct NativeChart {
    pub title: String,
    pub level: u8,
    /// The BMS `#DIFFICULTY` slot.
    pub difficulty: u8,
    pub mode: Option<KeyMode>,
    /// Each bar's length in beats.
    pub bar_beats: Vec<f64>,
    pub initial_bpm: f64,
    /// (bar, fraction of the bar, BPM).
    pub tempo_changes: Vec<(usize, f64, f64)>,
    pub notes: Vec<Note>,
    /// Sounds that play themselves: (bar, fraction, sound).
    pub autos: Vec<(u32, f64, u16)>,
    /// Every sound the chart names (on a lane or playing itself), each once.
    pub sounds: Vec<u16>,
}

impl NativeChart {
    /// The name a native chart's sound goes by (`DiscChart::sounds`).
    pub fn sound_name(sound: u16) -> String {
        format!("{sound:04}.wav")
    }
}

/// A note of a native chart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    pub bar: u32,
    pub fraction: f64,
    /// `Keys9`: buttons 0–8. `Keys7`/`Keys14`: keys 0–6 and the scratch 7 of
    /// the first side, 8–14 and 15 of the second.
    pub lane: u8,
    pub sound: Option<u16>,
    /// Where a long note ends.
    pub end: Option<(u32, f64)>,
}

/// 16-bit PCM, one `Vec` a channel (mono or stereo).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pcm {
    pub rate: u32,
    pub channels: Vec<Vec<i16>>,
}

/// A picture, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 4]>,
}

/// A picture as coverage: one byte a pixel, 255 where the ink is. The word
/// pictures are white ink on black with an opaque alpha, so the coverage is
/// the pixel's mean brightness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    pub width: u32,
    pub height: u32,
    pub coverage: Vec<u8>,
}

/// A song's word pictures: its title and its artist. `None` where the
/// record or the disc gives none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongNames {
    /// The title as the song list's big picture (the detail panel's).
    pub title: Option<Mask>,
    /// The small title picture the list rows use, where the disc has one
    /// (IIDX). `None` means the rows use `title`.
    pub small_title: Option<Mask>,
    pub artist: Option<Mask>,
    /// The genre picture (IIDX), where the disc has one.
    pub genre: Option<Mask>,
    /// Whether the disc is pop'n music (its picture is a banner bar).
    pub popn: bool,
}

/// A disc's courses.
#[derive(Debug, Clone)]
pub struct CourseTable {
    /// Where the disc's table goes among the others (the order the games
    /// came out).
    pub order: u32,
    /// The game's name, for the table's.
    pub game: String,
    pub courses: Vec<Course>,
}

/// One course: its charts by key, in order.
#[derive(Debug, Clone)]
pub struct Course {
    pub name: String,
    /// A dan course (the player assumes mirror is allowed).
    pub dan: bool,
    /// Which pick of a course the player can play at several styles and
    /// difficulties this is (`SP HYPER`), `None` for a course with one.
    pub variant: Option<String>,
    pub charts: Vec<String>,
}
