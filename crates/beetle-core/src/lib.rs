//! # beetle-core
//!
//! Pure BMS parser, timing calculations, rhythm game judgment logic,
//! note lane modifiers, song library indexing, and flat-file score management.
//! Designed with zero GUI/Audio dependencies for maximum portability and fast testing.

mod atomic_file;
pub mod audio_info;
pub mod bms;
pub mod course;
mod escape;
pub mod identity;
pub mod judge;
pub mod key_sounds;
pub mod level_estimate;
pub mod library;
pub mod library_paths;
pub mod load_location;
pub mod modifier;
pub mod msgpack;
pub mod replay;
pub mod resolver;
pub mod rules;
pub mod score;
pub mod song_address;
pub mod song_records;
pub mod table;
pub mod timing;
pub mod title;

pub use atomic_file::write_atomic;
pub use bms::{
    decode_base36, decode_bms_text, encode_base36, parse_bms, parse_bms_with_seed, BgaChannel,
    BgaDefinition, BgaEvent, BmpId, BmsChart, BmsHeader, BmsParseError, DifficultyNames, Lane,
    NoteEvent, NoteType, PlayMode, WavId,
};
pub use course::{
    Constraint, CourseChart, CourseDef, CourseId, CourseRecord, CourseRecords, CourseRun,
    CourseSource, GaugeRules, LongNoteRule, StageResult, Trophy,
};
pub use identity::{hash_chart_bytes, md5_from_hex, md5_of_bytes, md5_to_hex, ChartId, ChartKey};
pub use judge::{
    ClassGaugeSet, GaugePoint, GaugeTrend, GaugeType, JudgeEngine, JudgeGrade, JudgeResult,
    JudgeWindow, PlayNote, ScoreTracker, GAUGE_TREND_MAX_POINTS,
};
pub use library::{
    compute_chart_hash, deserialize_song_cache, serialize_song_cache, sort_songs, SongGroups,
    SongMetadata, SongMissing, SongPlace, SongPlaces, SortMode, SONGS_CACHE_FILE,
};
pub use library_paths::{collection_folders, display_path, LibraryPaths};
pub use load_location::choose_load_index;
pub use modifier::{apply_lane_modifier, LaneModifier, PlayOptions};
pub use replay::{ReplayData, ReplayEvent};
pub use rules::{LnOption, LnRule, Ruleset};
pub use score::{ClearType, PlayResult, ScoreRecord, ScoreStore, ScoreUpdate, ENGINE_VERSION};
pub use song_address::{disc_address, package_address, SongAddress};
pub use table::{DifficultyTable, TableEntry, TableIndex, TableMatch};
pub use timing::{BpmStats, SpeedAnchor, TimingModel, TimingSegment};
