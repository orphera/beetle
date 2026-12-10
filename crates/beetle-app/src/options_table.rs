//! The option lists: the play options panel (per play, song select TAB / O)
//! and the Settings screen (set once, F4). One table per screen drives both
//! drawing (`present.rs`) and input (`handlers/options.rs`,
//! `handlers/settings.rs`). A row is an index into its table; nothing
//! numbers the rows.

use std::ops::Range;
use std::sync::OnceLock;

use beetle_core::{GaugeType, LaneModifier, LnOption, Ruleset, SpeedAnchor};
use beetle_render::{
    scratch_side_applies, snap_ui_scale, strings, FieldPosition, JudgePosition, ScratchSide,
    NOTE_SIZE_MAX, NOTE_SIZE_MIN, NOTE_SIZE_STEP, UI_SCALE_MAX, UI_SCALE_MIN, UI_SCALE_STEP,
};

use crate::config::{
    DisplayMode, GpuBackendSetting, KeyHintSetting, TrackBgaSetting, GREEN_MS_MAX, GREEN_MS_MIN,
};
use crate::state::AppState;

/// Frame rates the target FPS row cycles through; 0 is unlimited.
const FPS_PRESETS: [u32; 6] = [60, 120, 144, 240, 360, 0];
const LANE_ORDER: [LaneModifier; 5] = [
    LaneModifier::Regular,
    LaneModifier::Mirror,
    LaneModifier::Random,
    LaneModifier::RRandom,
    LaneModifier::SRandom,
];
const GAUGE_ORDER: [GaugeType; 4] = [
    GaugeType::Easy,
    GaugeType::Groove,
    GaugeType::Hard,
    GaugeType::Hazard,
];
const LN_ORDER: [LnOption; 3] = [LnOption::Auto, LnOption::Ln, LnOption::Cn];

/// Which option a row is. Ids are unique across both tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionId {
    // Play options panel.
    Green,
    SpeedAnchor,
    LaneCover,
    Modifier,
    Gauge,
    LnMode,
    AutoPlay,
    StartMeasure,
    ArrangeLanes,
    ArrangePreset,
    ArrangeAdvanced,
    ArrangePitch,
    ArrangeHome,
    ArrangeStick,
    ArrangeTrill,
    ArrangeBal,
    ArrangeHand,
    ArrangeRun,
    ArrangeVary,
    ArrangeEdge,
    ArrangeSplit,
    ArrangeJj,
    ArrangeFig,
    ArrangeMotif,
    ArrangeAcc,
    ArrangeEven,
    ArrangeFlip,
    ArrangeLn,
    ArrangeTrig,
    ArrangeJack,
    ArrangeThin,
    ArrangeMix,
    ArrangeNoise,
    ArrangeSeed,
    // Settings screen.
    Language,
    SongFolders,
    HiddenSongs,
    EditionSameSource,
    FileAssoc,
    AdvancedTools,
    DisplayMode,
    Resolution,
    Graphics,
    TargetFps,
    ReduceFlashes,
    ReduceMotion,
    UiScale,
    MasterVolume,
    BgmVolume,
    KeyVolume,
    SfxVolume,
    AudioDevice,
    JudgeOffset,
    VisualOffset,
    JudgePosition,
    Playfield,
    Scratch,
    NoteSize,
    HighContrast,
    Bga,
    TrackBga,
    KeyHint,
    KeyLayout,
    TurntableAxis,
}

/// One row of an option table.
#[derive(Debug, Clone, Copy)]
pub struct OptionDesc {
    pub id: OptionId,
    /// Section the row sits under; a header is drawn where it changes. On
    /// the Settings screen each group is a page (`settings_pages`).
    pub group: &'static str,
    pub label: &'static str,
    /// One sentence on what the option does (shown for the highlighted row).
    pub help: &'static str,
}

/// Option tables hold labels, so they are built once per UI language.
fn per_lang(
    cells: &'static [OnceLock<Vec<OptionDesc>>; 3],
    build: fn() -> Vec<OptionDesc>,
) -> &'static [OptionDesc] {
    cells[strings::lang() as usize]
        .get_or_init(build)
        .as_slice()
}

/// The per-play options, shown by the play options panel.
fn build_play_options() -> Vec<OptionDesc> {
    vec![
        OptionDesc {
            id: OptionId::Green,
            group: strings::GROUP_PLAY(),
            label: strings::ROW_GREEN(),
            help: strings::HELP_GREEN(),
        },
        OptionDesc {
            id: OptionId::SpeedAnchor,
            group: strings::GROUP_PLAY(),
            label: strings::ROW_SPEED_ANCHOR(),
            help: strings::HELP_SPEED_ANCHOR(),
        },
        OptionDesc {
            id: OptionId::LaneCover,
            group: strings::GROUP_PLAY(),
            label: strings::ROW_LANE_COVER(),
            help: strings::HELP_LANE_COVER(),
        },
        OptionDesc {
            id: OptionId::Modifier,
            group: strings::GROUP_PLAY(),
            label: strings::ROW_MODIFIER(),
            help: strings::HELP_MODIFIER(),
        },
        OptionDesc {
            id: OptionId::Gauge,
            group: strings::GROUP_PLAY(),
            label: strings::ROW_GAUGE(),
            help: strings::HELP_GAUGE(),
        },
        OptionDesc {
            id: OptionId::LnMode,
            group: strings::GROUP_PLAY(),
            label: strings::ROW_LN_MODE(),
            help: strings::HELP_LN_MODE(),
        },
        OptionDesc {
            id: OptionId::AutoPlay,
            group: strings::GROUP_SESSION(),
            label: strings::ROW_AUTO_PLAY(),
            help: strings::HELP_AUTO_PLAY(),
        },
        OptionDesc {
            id: OptionId::StartMeasure,
            group: strings::GROUP_SESSION(),
            label: strings::ROW_START_MEASURE(),
            help: strings::HELP_START_MEASURE(),
        },
        arrange_row(
            OptionId::ArrangeLanes,
            strings::ROW_ARRANGE_LANES(),
            strings::HELP_ARRANGE_LANES(),
        ),
        arrange_row(
            OptionId::ArrangePreset,
            strings::ROW_ARRANGE_PRESET(),
            strings::HELP_ARRANGE_PRESET(),
        ),
        arrange_row(
            OptionId::ArrangeAdvanced,
            strings::ROW_ARRANGE_ADVANCED(),
            strings::HELP_ARRANGE_ADVANCED(),
        ),
        arrange_row(
            OptionId::ArrangePitch,
            strings::ROW_ARRANGE_PITCH(),
            strings::HELP_ARRANGE_PITCH(),
        ),
        arrange_row(
            OptionId::ArrangeHome,
            strings::ROW_ARRANGE_HOME(),
            strings::HELP_ARRANGE_HOME(),
        ),
        arrange_row(
            OptionId::ArrangeStick,
            strings::ROW_ARRANGE_STICK(),
            strings::HELP_ARRANGE_STICK(),
        ),
        arrange_row(
            OptionId::ArrangeTrill,
            strings::ROW_ARRANGE_TRILL(),
            strings::HELP_ARRANGE_TRILL(),
        ),
        arrange_row(
            OptionId::ArrangeBal,
            strings::ROW_ARRANGE_BAL(),
            strings::HELP_ARRANGE_BAL(),
        ),
        arrange_row(
            OptionId::ArrangeHand,
            strings::ROW_ARRANGE_HAND(),
            strings::HELP_ARRANGE_HAND(),
        ),
        arrange_row(
            OptionId::ArrangeRun,
            strings::ROW_ARRANGE_RUN(),
            strings::HELP_ARRANGE_RUN(),
        ),
        arrange_row(
            OptionId::ArrangeVary,
            strings::ROW_ARRANGE_VARY(),
            strings::HELP_ARRANGE_VARY(),
        ),
        arrange_row(
            OptionId::ArrangeEdge,
            strings::ROW_ARRANGE_EDGE(),
            strings::HELP_ARRANGE_EDGE(),
        ),
        arrange_row(
            OptionId::ArrangeSplit,
            strings::ROW_ARRANGE_SPLIT(),
            strings::HELP_ARRANGE_SPLIT(),
        ),
        arrange_row(
            OptionId::ArrangeJj,
            strings::ROW_ARRANGE_JJ(),
            strings::HELP_ARRANGE_JJ(),
        ),
        arrange_row(
            OptionId::ArrangeFig,
            strings::ROW_ARRANGE_FIG(),
            strings::HELP_ARRANGE_FIG(),
        ),
        arrange_row(
            OptionId::ArrangeMotif,
            strings::ROW_ARRANGE_MOTIF(),
            strings::HELP_ARRANGE_MOTIF(),
        ),
        arrange_row(
            OptionId::ArrangeAcc,
            strings::ROW_ARRANGE_ACC(),
            strings::HELP_ARRANGE_ACC(),
        ),
        arrange_row(
            OptionId::ArrangeEven,
            strings::ROW_ARRANGE_EVEN(),
            strings::HELP_ARRANGE_EVEN(),
        ),
        arrange_row(
            OptionId::ArrangeFlip,
            strings::ROW_ARRANGE_FLIP(),
            strings::HELP_ARRANGE_FLIP(),
        ),
        arrange_row(
            OptionId::ArrangeLn,
            strings::ROW_ARRANGE_LN(),
            strings::HELP_ARRANGE_LN(),
        ),
        arrange_row(
            OptionId::ArrangeTrig,
            strings::ROW_ARRANGE_TRIG(),
            strings::HELP_ARRANGE_TRIG(),
        ),
        arrange_row(
            OptionId::ArrangeJack,
            strings::ROW_ARRANGE_JACK(),
            strings::HELP_ARRANGE_JACK(),
        ),
        arrange_row(
            OptionId::ArrangeThin,
            strings::ROW_ARRANGE_THIN(),
            strings::HELP_ARRANGE_THIN(),
        ),
        arrange_row(
            OptionId::ArrangeMix,
            strings::ROW_ARRANGE_MIX(),
            strings::HELP_ARRANGE_MIX(),
        ),
        arrange_row(
            OptionId::ArrangeNoise,
            strings::ROW_ARRANGE_NOISE(),
            strings::HELP_ARRANGE_NOISE(),
        ),
        arrange_row(
            OptionId::ArrangeSeed,
            strings::ROW_ARRANGE_SEED(),
            strings::HELP_ARRANGE_SEED(),
        ),
    ]
}

/// A row of the arrangement group (B29, `arrange`).
fn arrange_row(id: OptionId, label: &'static str, help: &'static str) -> OptionDesc {
    OptionDesc {
        id,
        group: strings::GROUP_ARRANGE(),
        label,
        help,
    }
}

pub fn play_options() -> &'static [OptionDesc] {
    static CELLS: [OnceLock<Vec<OptionDesc>>; 3] =
        [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    per_lang(&CELLS, build_play_options)
}

/// The sentence under the highlighted row: the row's own, or for the GFDM
/// preset row what the chosen preset does.
pub fn help(gfdm: &crate::arrange::ArrangeSetting, desc: &OptionDesc) -> &'static str {
    use crate::arrange::PresetChoice;
    use chart_arrange::Preset;
    if desc.id != OptionId::ArrangePreset {
        return desc.help;
    }
    match gfdm.preset {
        PresetChoice::Auto => strings::HELP_ARRANGE_PRESET(),
        PresetChoice::Named(Preset::Flow) => strings::HELP_ARRANGE_PRESET_FLOW(),
        PresetChoice::Named(Preset::Alternate) => strings::HELP_ARRANGE_PRESET_ALT(),
        PresetChoice::Named(Preset::Easy) => strings::HELP_ARRANGE_PRESET_EASY(),
        PresetChoice::Named(Preset::Session) => strings::HELP_ARRANGE_PRESET_SESSION(),
        PresetChoice::Named(Preset::Song) => strings::HELP_ARRANGE_PRESET_SONG(),
        PresetChoice::Named(Preset::Neural) => strings::HELP_ARRANGE_PRESET_NN(),
        PresetChoice::Named(Preset::NeuralRule) => strings::HELP_ARRANGE_PRESET_NNR(),
        PresetChoice::Named(Preset::Pattern) => strings::HELP_ARRANGE_PRESET_PAT(),
        PresetChoice::Named(Preset::Copy) => strings::HELP_ARRANGE_PRESET_CP(),
        PresetChoice::Named(Preset::Original) => strings::HELP_ARRANGE_PRESET_ORIG(),
        PresetChoice::Named(Preset::Intent) => strings::HELP_ARRANGE_PRESET_INT(),
        PresetChoice::Custom => strings::HELP_ARRANGE_PRESET_CUSTOM(),
    }
}

/// A GFDM arrangement feature row: shown only with the advanced rows open.
fn arrange_feature(id: OptionId) -> bool {
    matches!(
        id,
        OptionId::ArrangePitch
            | OptionId::ArrangeHome
            | OptionId::ArrangeStick
            | OptionId::ArrangeTrill
            | OptionId::ArrangeBal
            | OptionId::ArrangeHand
            | OptionId::ArrangeRun
            | OptionId::ArrangeVary
            | OptionId::ArrangeEdge
            | OptionId::ArrangeSplit
            | OptionId::ArrangeJj
            | OptionId::ArrangeFig
            | OptionId::ArrangeMotif
            | OptionId::ArrangeAcc
            | OptionId::ArrangeEven
            | OptionId::ArrangeFlip
            | OptionId::ArrangeLn
            | OptionId::ArrangeTrig
            | OptionId::ArrangeJack
            | OptionId::ArrangeThin
            | OptionId::ArrangeMix
            | OptionId::ArrangeNoise
            | OptionId::ArrangeSeed
    )
}

/// The rows the play options panel shows: all of `play_options`, or without
/// the GFDM arrangement feature rows while they are folded away.
pub fn play_rows(advanced: bool) -> &'static [OptionDesc] {
    if advanced {
        return play_options();
    }
    static CELLS: [OnceLock<Vec<OptionDesc>>; 3] =
        [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    per_lang(&CELLS, || {
        build_play_options()
            .into_iter()
            .filter(|d| !arrange_feature(d.id))
            .collect()
    })
}

/// The Settings screen, in table order. Each group is a page of its own,
/// so the rows of a group stay together.
fn build_settings_options() -> Vec<OptionDesc> {
    vec![
        OptionDesc {
            id: OptionId::Language,
            group: strings::GROUP_GENERAL(),
            label: strings::ROW_LANGUAGE(),
            help: strings::HELP_LANGUAGE(),
        },
        OptionDesc {
            id: OptionId::FileAssoc,
            group: strings::GROUP_GENERAL(),
            label: strings::ROW_FILE_ASSOC(),
            help: strings::HELP_FILE_ASSOC(),
        },
        OptionDesc {
            id: OptionId::AdvancedTools,
            group: strings::GROUP_GENERAL(),
            label: strings::ROW_TOOLS(),
            help: strings::HELP_TOOLS(),
        },
        OptionDesc {
            id: OptionId::SongFolders,
            group: strings::GROUP_LIBRARY(),
            label: strings::ROW_SONG_FOLDERS(),
            help: strings::HELP_SONG_FOLDERS(),
        },
        OptionDesc {
            id: OptionId::HiddenSongs,
            group: strings::GROUP_LIBRARY(),
            label: strings::ROW_HIDDEN_SONGS(),
            help: strings::HELP_HIDDEN_SONGS(),
        },
        OptionDesc {
            id: OptionId::EditionSameSource,
            group: strings::GROUP_LIBRARY(),
            label: strings::ROW_EDITION_SAME_SOURCE(),
            help: strings::HELP_EDITION_SAME_SOURCE(),
        },
        OptionDesc {
            id: OptionId::DisplayMode,
            group: strings::GROUP_DISPLAY(),
            label: strings::ROW_DISPLAY_MODE(),
            help: strings::HELP_DISPLAY_MODE(),
        },
        OptionDesc {
            id: OptionId::Resolution,
            group: strings::GROUP_DISPLAY(),
            label: strings::ROW_RESOLUTION(),
            help: strings::HELP_RESOLUTION(),
        },
        OptionDesc {
            id: OptionId::Graphics,
            group: strings::GROUP_DISPLAY(),
            label: strings::ROW_GRAPHICS(),
            help: strings::HELP_GRAPHICS(),
        },
        OptionDesc {
            id: OptionId::TargetFps,
            group: strings::GROUP_DISPLAY(),
            label: strings::ROW_TARGET_FPS(),
            help: strings::HELP_TARGET_FPS(),
        },
        OptionDesc {
            id: OptionId::UiScale,
            group: strings::GROUP_DISPLAY(),
            label: strings::ROW_UI_SCALE(),
            help: strings::HELP_UI_SCALE(),
        },
        OptionDesc {
            id: OptionId::ReduceFlashes,
            group: strings::GROUP_DISPLAY(),
            label: strings::ROW_REDUCE_FLASHES(),
            help: strings::HELP_REDUCE_FLASHES(),
        },
        OptionDesc {
            id: OptionId::ReduceMotion,
            group: strings::GROUP_DISPLAY(),
            label: strings::ROW_REDUCE_MOTION(),
            help: strings::HELP_REDUCE_MOTION(),
        },
        OptionDesc {
            id: OptionId::MasterVolume,
            group: strings::GROUP_AUDIO(),
            label: strings::ROW_MASTER_VOLUME(),
            help: strings::HELP_MASTER_VOLUME(),
        },
        OptionDesc {
            id: OptionId::BgmVolume,
            group: strings::GROUP_AUDIO(),
            label: strings::ROW_BGM_VOLUME(),
            help: strings::HELP_BGM_VOLUME(),
        },
        OptionDesc {
            id: OptionId::KeyVolume,
            group: strings::GROUP_AUDIO(),
            label: strings::ROW_KEY_VOLUME(),
            help: strings::HELP_KEY_VOLUME(),
        },
        OptionDesc {
            id: OptionId::SfxVolume,
            group: strings::GROUP_AUDIO(),
            label: strings::ROW_SFX_VOLUME(),
            help: strings::HELP_SFX_VOLUME(),
        },
        OptionDesc {
            id: OptionId::AudioDevice,
            group: strings::GROUP_AUDIO(),
            label: strings::ROW_AUDIO_DEVICE(),
            help: strings::HELP_AUDIO_DEVICE(),
        },
        OptionDesc {
            id: OptionId::JudgeOffset,
            group: strings::GROUP_JUDGE_INPUT(),
            label: strings::ROW_JUDGE_OFFSET(),
            help: strings::HELP_JUDGE_OFFSET(),
        },
        OptionDesc {
            id: OptionId::VisualOffset,
            group: strings::GROUP_JUDGE_INPUT(),
            label: strings::ROW_VISUAL_OFFSET(),
            help: strings::HELP_VISUAL_OFFSET(),
        },
        OptionDesc {
            id: OptionId::KeyLayout,
            group: strings::GROUP_JUDGE_INPUT(),
            label: strings::ROW_KEY_LAYOUT(),
            help: strings::HELP_KEY_LAYOUT(),
        },
        OptionDesc {
            id: OptionId::TurntableAxis,
            group: strings::GROUP_JUDGE_INPUT(),
            label: strings::ROW_TURNTABLE(),
            help: strings::HELP_TURNTABLE(),
        },
        OptionDesc {
            id: OptionId::Playfield,
            group: strings::GROUP_PLAY_SCREEN(),
            label: strings::ROW_PLAYFIELD(),
            help: strings::HELP_PLAYFIELD(),
        },
        OptionDesc {
            id: OptionId::Scratch,
            group: strings::GROUP_PLAY_SCREEN(),
            label: strings::ROW_SCRATCH(),
            help: strings::HELP_SCRATCH(),
        },
        OptionDesc {
            id: OptionId::NoteSize,
            group: strings::GROUP_PLAY_SCREEN(),
            label: strings::ROW_NOTE_SIZE(),
            help: strings::HELP_NOTE_SIZE(),
        },
        OptionDesc {
            id: OptionId::HighContrast,
            group: strings::GROUP_PLAY_SCREEN(),
            label: strings::ROW_HIGH_CONTRAST(),
            help: strings::HELP_HIGH_CONTRAST(),
        },
        OptionDesc {
            id: OptionId::Bga,
            group: strings::GROUP_PLAY_SCREEN(),
            label: strings::ROW_BGA(),
            help: strings::HELP_BGA(),
        },
        OptionDesc {
            id: OptionId::TrackBga,
            group: strings::GROUP_PLAY_SCREEN(),
            label: strings::ROW_TRACK_BGA(),
            help: strings::HELP_TRACK_BGA(),
        },
        OptionDesc {
            id: OptionId::KeyHint,
            group: strings::GROUP_PLAY_SCREEN(),
            label: strings::ROW_KEY_HINT(),
            help: strings::HELP_KEY_HINT(),
        },
        OptionDesc {
            id: OptionId::JudgePosition,
            group: strings::GROUP_PLAY_SCREEN(),
            label: strings::ROW_JUDGE_POSITION(),
            help: strings::HELP_JUDGE_POSITION(),
        },
    ]
}

pub fn settings_options() -> &'static [OptionDesc] {
    static CELLS: [OnceLock<Vec<OptionDesc>>; 3] =
        [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    per_lang(&CELLS, build_settings_options)
}

/// The pages of the Settings screen: one row range per group, in table order.
pub fn settings_pages() -> Vec<Range<usize>> {
    let table = settings_options();
    let mut pages: Vec<Range<usize>> = Vec::new();
    for (i, d) in table.iter().enumerate() {
        match pages.last_mut() {
            Some(page) if table[page.start].group == d.group => page.end = i + 1,
            _ => pages.push(i..i + 1),
        }
    }
    pages
}

/// The Settings page that holds `row`.
pub fn settings_page(row: usize) -> usize {
    settings_pages()
        .iter()
        .position(|page| page.contains(&row))
        .unwrap_or(0)
}

/// The hi-speed anchor as the options show it.
pub fn speed_anchor_label(anchor: SpeedAnchor) -> &'static str {
    match anchor {
        SpeedAnchor::Start => strings::SPEED_ANCHOR_START(),
        SpeedAnchor::Min => strings::SPEED_ANCHOR_MIN(),
        SpeedAnchor::Max => strings::SPEED_ANCHOR_MAX(),
        SpeedAnchor::Main => strings::SPEED_ANCHOR_MAIN(),
        SpeedAnchor::Constant => strings::SPEED_ANCHOR_CONSTANT(),
    }
}

/// Judge offset range in ms (the Settings row and the calibration suggestion).
pub const JUDGE_OFFSET_MAX_MS: f64 = 100.0;
/// Judge offset step in ms (the arrows and the calibration suggestion).
pub const JUDGE_OFFSET_STEP_MS: f64 = 1.0;

/// What ENTER does on a row that opens something instead of changing a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activation {
    /// Opens the key configuration for the selected song's mode.
    KeyConfig,
    /// Opens the judge offset calibration (a metronome test).
    Calibrate,
    /// Opens the Song Folders list (the linked BMS folders).
    SongFolders,
    /// Shows every hidden song again.
    UnhideAll,
    /// Starts the advanced tools (`bpm-gui.exe`).
    OpenTools,
}

/// Whether the row's value steps with the arrows. A row that only opens a
/// list or another program does not.
pub fn steps(id: OptionId) -> bool {
    !matches!(
        id,
        OptionId::SongFolders | OptionId::HiddenSongs | OptionId::AdvancedTools
    )
}

/// The activation of `id`, if the row has one. Other rows change their value
/// on ENTER, as the arrows do (forward).
pub fn activation(id: OptionId) -> Option<Activation> {
    match id {
        OptionId::KeyLayout => Some(Activation::KeyConfig),
        OptionId::JudgeOffset => Some(Activation::Calibrate),
        OptionId::SongFolders => Some(Activation::SongFolders),
        OptionId::HiddenSongs => Some(Activation::UnhideAll),
        OptionId::AdvancedTools => Some(Activation::OpenTools),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Value steps (pure, so the ranges can be tested without a window)
// ---------------------------------------------------------------------------

/// Green number in ms: 10 ms steps between 100 and 2000. A value off the
/// step (a hand-edited file) moves to the next step in that direction.
pub fn green_ms_next(v: u32, forward: bool) -> u32 {
    let next = if forward {
        (v / 10 + 1) * 10
    } else {
        v.div_ceil(10).saturating_sub(1) * 10
    };
    next.clamp(GREEN_MS_MIN, GREEN_MS_MAX)
}

/// Lane cover ratio: 5 % steps between 0 and 80 %, the range of the cover
/// keys in gameplay (F10 / F11).
pub fn lane_cover_next(ratio: f32, forward: bool) -> f32 {
    (ratio + if forward { 0.05 } else { -0.05 }).clamp(0.0, 0.80)
}

/// Master volume: 5 % steps between 0 and 200 %.
pub fn volume_next(v: f32, forward: bool) -> f32 {
    (v + if forward { 0.05 } else { -0.05 }).clamp(0.0, 2.0)
}

/// Visual offset in ms: 1 ms steps within the same ±100 ms as the judge offset.
pub fn visual_offset_next(v: f64, forward: bool) -> f64 {
    let step = if forward {
        JUDGE_OFFSET_STEP_MS
    } else {
        -JUDGE_OFFSET_STEP_MS
    };
    (v + step).clamp(-JUDGE_OFFSET_MAX_MS, JUDGE_OFFSET_MAX_MS)
}

/// Note size: 5 % steps between 90 % and 120 % of the default lane width.
pub fn note_size_next(v: f32, forward: bool) -> f32 {
    let step = if forward {
        NOTE_SIZE_STEP
    } else {
        -NOTE_SIZE_STEP
    };
    (v + step).clamp(NOTE_SIZE_MIN, NOTE_SIZE_MAX)
}

/// UI scale percent: steps of `UI_SCALE_STEP` clamped to 80 to 150 (no wrap).
/// A hand-edited value off the steps snaps first, then moves one step.
pub fn ui_scale_next(v: u32, forward: bool) -> u32 {
    let v = snap_ui_scale(v);
    if forward {
        (v + UI_SCALE_STEP).min(UI_SCALE_MAX)
    } else {
        v.saturating_sub(UI_SCALE_STEP).max(UI_SCALE_MIN)
    }
}

/// A bus volume (BGM, key sounds, UI sounds): 5 % steps between 0 and 100 %.
pub fn bus_volume_next(v: f32, forward: bool) -> f32 {
    (v + if forward { 0.05 } else { -0.05 }).clamp(0.0, 1.0)
}

/// Judge offset in ms: steps of `JUDGE_OFFSET_STEP_MS` within the range.
pub fn judge_offset_next(v: f64, forward: bool) -> f64 {
    let step = if forward {
        JUDGE_OFFSET_STEP_MS
    } else {
        -JUDGE_OFFSET_STEP_MS
    };
    (v + step).clamp(-JUDGE_OFFSET_MAX_MS, JUDGE_OFFSET_MAX_MS)
}

/// Start measure: 1 step up to 200, down to 0.
pub fn start_measure_next(v: u32, forward: bool) -> u32 {
    if forward {
        (v + 1).min(200)
    } else {
        v.saturating_sub(1)
    }
}

/// The value after (or before) `cur` in `order`, wrapping around. A value
/// not in the list (a hand-edited FPS) counts as the 4th entry (240 FPS).
pub fn cycle<T: Copy + PartialEq>(order: &[T], cur: T, forward: bool) -> T {
    let n = order.len();
    let i = order.iter().position(|&v| v == cur).unwrap_or(3.min(n - 1));
    order[if forward {
        (i + 1) % n
    } else {
        (i + n - 1) % n
    }]
}

/// The output device after (or before) `cur` among the system default
/// (`None`) and `names`, wrapping around. A device no longer present counts
/// as the system default.
pub fn audio_device_next(names: &[String], cur: Option<&str>, forward: bool) -> Option<String> {
    let order: Vec<Option<&str>> = std::iter::once(None)
        .chain(names.iter().map(|n| Some(n.as_str())))
        .collect();
    let i = order.iter().position(|&v| v == cur).unwrap_or(0);
    let n = order.len();
    let next = if forward {
        (i + 1) % n
    } else {
        (i + n - 1) % n
    };
    order[next].map(str::to_owned)
}

/// The turntable axis after (or before) `cur`: off, then axes 0..`MAX_AXES`, wrapping.
pub fn turntable_axis_next(cur: Option<u8>, forward: bool) -> Option<u8> {
    let order: Vec<Option<u8>> = std::iter::once(None)
        .chain((0..crate::hid::MAX_AXES as u8).map(Some))
        .collect();
    cycle(&order, cur, forward)
}

// ---------------------------------------------------------------------------
// Reading and changing the values in AppState
// ---------------------------------------------------------------------------

/// The row's value as the panel or the Settings screen shows it.
pub fn value(state: &AppState, id: OptionId) -> String {
    let o = &state.play_options;
    let on_off = |on: bool| {
        if on {
            strings::VALUE_ON()
        } else {
            strings::VALUE_OFF()
        }
    };
    match id {
        OptionId::Green => strings::fill(strings::VALUE_MS(), &[&o.green_ms.to_string()]),
        OptionId::SpeedAnchor => speed_anchor_label(state.speed_anchor).to_string(),
        OptionId::LaneCover => format!("{:.0}%", state.view.skin.lane_cover_ratio * 100.0),
        OptionId::Modifier | OptionId::Gauge | OptionId::LnMode
            if crate::course_play::locked_value(state, id).is_some() =>
        {
            let value = crate::course_play::locked_value(state, id).unwrap_or_default();
            strings::fill(strings::VALUE_COURSE_RULE(), &[&value])
        }
        OptionId::Modifier => o.lane_modifier.as_str().to_string(),
        OptionId::Gauge => o.gauge_type.as_str().to_string(),
        OptionId::LnMode => match state.current_selected_song().filter(|s| s.ln_count > 0) {
            // AUTO says what it comes to for the highlighted song.
            Some(song) if o.ln == LnOption::Auto => strings::fill(
                strings::VALUE_AUTO_RESOLVED(),
                &[&Ruleset::resolve(song.ln_mode, o.ln).label()],
            ),
            _ => o.ln.as_str().to_string(),
        },
        OptionId::AutoPlay => on_off(state.is_auto_play).to_string(),
        OptionId::StartMeasure => format!("M.{}", state.start_measure),
        OptionId::ArrangeLanes => {
            let g = &state.arrange;
            if g.on {
                format!("{}K", g.arrange.lanes)
            } else {
                strings::VALUE_OFF().to_string()
            }
        }
        OptionId::ArrangePreset => {
            use crate::arrange::PresetChoice;
            use chart_arrange::Preset;
            match state.arrange.preset {
                PresetChoice::Auto => strings::VALUE_ARRANGE_AUTO(),
                PresetChoice::Named(Preset::Flow) => strings::VALUE_ARRANGE_FLOW(),
                PresetChoice::Named(Preset::Alternate) => strings::VALUE_ARRANGE_ALT(),
                PresetChoice::Named(Preset::Easy) => strings::VALUE_ARRANGE_EASY(),
                PresetChoice::Named(Preset::Session) => strings::VALUE_ARRANGE_SESSION(),
                PresetChoice::Named(Preset::Song) => strings::VALUE_ARRANGE_SONG(),
                PresetChoice::Named(Preset::Neural) => strings::VALUE_ARRANGE_NN(),
                PresetChoice::Named(Preset::NeuralRule) => strings::VALUE_ARRANGE_NNR(),
                PresetChoice::Named(Preset::Pattern) => strings::VALUE_ARRANGE_PAT(),
                PresetChoice::Named(Preset::Copy) => strings::VALUE_ARRANGE_CP(),
                PresetChoice::Named(Preset::Original) => strings::VALUE_ARRANGE_ORIG(),
                PresetChoice::Named(Preset::Intent) => strings::VALUE_ARRANGE_INT(),
                PresetChoice::Custom => strings::VALUE_ARRANGE_CUSTOM(),
            }
            .to_string()
        }
        OptionId::ArrangeAdvanced => if state.arrange.advanced {
            strings::VALUE_UNFOLDED()
        } else {
            strings::VALUE_FOLDED()
        }
        .to_string(),
        OptionId::ArrangeLn => on_off(state.arrange.shown().ln).to_string(),
        OptionId::ArrangePitch => on_off(state.arrange.shown().pitch).to_string(),
        OptionId::ArrangeHome => on_off(state.arrange.shown().home).to_string(),
        OptionId::ArrangeStick => on_off(state.arrange.shown().stick).to_string(),
        OptionId::ArrangeTrill => on_off(state.arrange.shown().trill).to_string(),
        OptionId::ArrangeBal => on_off(state.arrange.shown().bal).to_string(),
        OptionId::ArrangeHand => on_off(state.arrange.shown().hand).to_string(),
        OptionId::ArrangeVary => on_off(state.arrange.shown().vary).to_string(),
        OptionId::ArrangeEdge => on_off(state.arrange.shown().edge).to_string(),
        OptionId::ArrangeRun => state.arrange.shown().run.max(1).to_string(),
        OptionId::ArrangeSplit => on_off(state.arrange.shown().split).to_string(),
        OptionId::ArrangeJj => on_off(state.arrange.shown().jj).to_string(),
        OptionId::ArrangeFig => on_off(state.arrange.shown().fig).to_string(),
        OptionId::ArrangeMotif => on_off(state.arrange.shown().motif).to_string(),
        OptionId::ArrangeAcc => on_off(state.arrange.shown().acc).to_string(),
        OptionId::ArrangeEven => on_off(state.arrange.shown().even).to_string(),
        OptionId::ArrangeFlip => on_off(state.arrange.shown().flip).to_string(),
        OptionId::ArrangeTrig => on_off(state.arrange.shown().trig).to_string(),
        OptionId::ArrangeJack => match state.arrange.shown().jack_ms {
            Some(ms) => strings::fill(strings::VALUE_MS(), &[&ms.to_string()]),
            None => strings::VALUE_BY_DIFFICULTY().to_string(),
        },
        OptionId::ArrangeThin => match state.arrange.shown().thin_ms {
            Some(ms) => strings::fill(strings::VALUE_MS(), &[&ms.to_string()]),
            None => strings::VALUE_OFF().to_string(),
        },
        OptionId::ArrangeMix => state.arrange.shown().mix.to_string(),
        OptionId::ArrangeNoise => state.arrange.shown().noise.to_string(),
        OptionId::ArrangeSeed => state.arrange.shown().seed.to_string(),
        OptionId::Language => language_label(strings::lang()).to_string(),
        OptionId::SongFolders => strings::fill(
            strings::VALUE_FOLDERS(),
            &[&state.linked_folders.to_string()],
        ),
        OptionId::FileAssoc => on_off(state.file_assoc).to_string(),
        OptionId::EditionSameSource => on_off(state.edition_same_source).to_string(),
        OptionId::AdvancedTools => strings::VALUE_OPEN().to_string(),
        OptionId::HiddenSongs => {
            strings::fill(strings::VALUE_FOLDERS(), &[&state.hidden_songs.to_string()])
        }
        OptionId::DisplayMode => display_mode_label(state.display_mode).to_string(),
        OptionId::Resolution => state.current_resolution_label().to_string(),
        OptionId::Graphics => {
            if state.gpu_backend == state.gpu_backend_at_start {
                gpu_label(state.gpu_backend).to_string()
            } else {
                strings::fill(
                    strings::VALUE_AFTER_RESTART(),
                    &[gpu_label(state.gpu_backend)],
                )
            }
        }
        OptionId::TargetFps => {
            if state.target_fps == 0 {
                strings::VALUE_UNLIMITED().to_string()
            } else {
                strings::fill(strings::VALUE_FPS(), &[&state.target_fps.to_string()])
            }
        }
        OptionId::MasterVolume => format!("{:.0}%", state.master_volume * 100.0),
        OptionId::BgmVolume => format!("{:.0}%", state.bgm_volume * 100.0),
        OptionId::KeyVolume => format!("{:.0}%", state.key_volume * 100.0),
        OptionId::SfxVolume => format!("{:.0}%", state.sfx_volume * 100.0),
        OptionId::AudioDevice => state
            .audio_device
            .clone()
            .unwrap_or_else(|| strings::VALUE_SYSTEM_DEFAULT().to_string()),
        OptionId::JudgeOffset => format!("{:+.0} ms", o.judge_offset_ms),
        OptionId::VisualOffset => format!("{:+.0} ms", state.visual_offset_ms),
        OptionId::JudgePosition => judge_position_label(state.view.skin.judge_position).to_string(),
        OptionId::NoteSize => format!("{:.0}%", state.view.skin.note_size * 100.0),
        OptionId::ReduceFlashes => on_off(state.reduce_flashes).to_string(),
        OptionId::ReduceMotion => on_off(state.reduce_motion).to_string(),
        OptionId::HighContrast => on_off(state.high_contrast).to_string(),
        OptionId::UiScale => format!("{}%", state.view.ui_scale),
        OptionId::Playfield => field_label(state.view.skin.field_position).to_string(),
        OptionId::Scratch => {
            let mode = state.key_config_mode();
            if scratch_side_applies(mode) {
                scratch_label(state.view.skin.scratch_side_of(mode)).to_string()
            } else {
                strings::VALUE_NOT_APPLICABLE().to_string()
            }
        }
        OptionId::Bga => on_off(state.bga_enabled).to_string(),
        OptionId::TrackBga => track_bga_label(state.track_bga).to_string(),
        OptionId::KeyHint => key_hint_label(state.key_hint).to_string(),
        // Shown from 1; the file keeps the HID index (`turntable_axis=0..7`).
        OptionId::TurntableAxis => match state.turntable_axis {
            Some(axis) => strings::fill(strings::VALUE_AXIS(), &[&(axis + 1).to_string()]),
            None => strings::VALUE_OFF().to_string(),
        },
        OptionId::KeyLayout => {
            // Layouts are per key mode; this row shows the selected song's.
            let mode = state.key_config_mode();
            state.key_bindings.get(mode).preset.layout_name(mode)
        }
    }
}

fn flip(v: &mut bool) {
    *v = !*v;
}

/// Changes the row's value one step (`forward`: the right arrow, or ENTER on
/// a row without an activation). The caller saves the config.
pub fn step(state: &mut AppState, id: OptionId, forward: bool) {
    match id {
        OptionId::SpeedAnchor => {
            state.speed_anchor = cycle(&SpeedAnchor::ALL, state.speed_anchor, forward);
        }
        OptionId::Green => {
            state.play_options.green_ms = green_ms_next(state.play_options.green_ms, forward);
            state.sync_hi_speed();
        }
        OptionId::LaneCover => {
            let skin = &mut state.view.skin;
            skin.lane_cover_ratio = lane_cover_next(skin.lane_cover_ratio, forward);
            // The green number stays; the scroll speed follows the cover.
            state.sync_hi_speed();
        }
        OptionId::Modifier => {
            state.play_options.lane_modifier =
                cycle(&LANE_ORDER, state.play_options.lane_modifier, forward);
        }
        OptionId::Gauge => {
            state.play_options.gauge_type =
                cycle(&GAUGE_ORDER, state.play_options.gauge_type, forward);
        }
        OptionId::LnMode => {
            state.play_options.ln = cycle(&LN_ORDER, state.play_options.ln, forward);
            state.resort_songs();
        }
        OptionId::AutoPlay => state.is_auto_play = !state.is_auto_play,
        OptionId::ArrangeLanes => state.arrange.step_lanes(forward),
        OptionId::ArrangePreset => state.arrange.step_preset(forward),
        OptionId::ArrangeLn => flip(&mut state.arrange.edit().ln),
        OptionId::ArrangeAdvanced => flip(&mut state.arrange.advanced),
        OptionId::ArrangePitch => flip(&mut state.arrange.edit().pitch),
        OptionId::ArrangeHome => flip(&mut state.arrange.edit().home),
        OptionId::ArrangeStick => flip(&mut state.arrange.edit().stick),
        OptionId::ArrangeTrill => flip(&mut state.arrange.edit().trill),
        OptionId::ArrangeBal => flip(&mut state.arrange.edit().bal),
        OptionId::ArrangeHand => flip(&mut state.arrange.edit().hand),
        OptionId::ArrangeVary => flip(&mut state.arrange.edit().vary),
        OptionId::ArrangeEdge => flip(&mut state.arrange.edit().edge),
        OptionId::ArrangeRun => state.arrange.step_run(forward),
        OptionId::ArrangeSplit => flip(&mut state.arrange.edit().split),
        OptionId::ArrangeJj => flip(&mut state.arrange.edit().jj),
        OptionId::ArrangeFig => flip(&mut state.arrange.edit().fig),
        OptionId::ArrangeMotif => flip(&mut state.arrange.edit().motif),
        OptionId::ArrangeAcc => flip(&mut state.arrange.edit().acc),
        OptionId::ArrangeEven => flip(&mut state.arrange.edit().even),
        OptionId::ArrangeFlip => flip(&mut state.arrange.edit().flip),
        OptionId::ArrangeTrig => flip(&mut state.arrange.edit().trig),
        OptionId::ArrangeJack => state.arrange.step_jack(forward),
        OptionId::ArrangeThin => state.arrange.step_thin(forward),
        OptionId::ArrangeMix => state.arrange.step_mix(forward),
        OptionId::ArrangeNoise => state.arrange.step_noise(forward),
        OptionId::ArrangeSeed => state.arrange.step_seed(forward),
        OptionId::StartMeasure => {
            state.start_measure = start_measure_next(state.start_measure, forward);
        }
        OptionId::Language => {
            let lang = if forward {
                strings::lang().next()
            } else {
                strings::lang().prev()
            };
            state.set_language(lang);
        }
        OptionId::DisplayMode => {
            state.display_mode = if forward {
                state.display_mode.next()
            } else {
                state.display_mode.prev()
            };
            state.apply_display_mode();
        }
        OptionId::Resolution => state.cycle_resolution(forward),
        OptionId::Graphics => {
            // Takes effect on the next start (see AppState::d3d11).
            state.gpu_backend = if forward {
                state.gpu_backend.next()
            } else {
                state.gpu_backend.prev()
            };
        }
        OptionId::TargetFps => {
            state.target_fps = cycle(&FPS_PRESETS, state.target_fps, forward);
        }
        OptionId::MasterVolume => {
            state.master_volume = volume_next(state.master_volume, forward);
            // The UI sounds and the preview follow the master, so the menu
            // stream gets the master times its own bus.
            state.menu_audio.set_volume(state.sfx_level());
            if let Some(audio) = &mut state.audio_engine {
                let _ = audio.set_master_volume(state.master_volume);
            }
        }
        // The buses are read when a play starts (`gameplay::queue_start_gameplay`)
        // and the preview reads `bgm_level` each frame; the menu stream follows the SFX bus.
        OptionId::BgmVolume => {
            state.bgm_volume = bus_volume_next(state.bgm_volume, forward);
        }
        OptionId::KeyVolume => {
            state.key_volume = bus_volume_next(state.key_volume, forward);
        }
        OptionId::SfxVolume => {
            state.sfx_volume = bus_volume_next(state.sfx_volume, forward);
            state.menu_audio.set_volume(state.sfx_level());
        }
        OptionId::AudioDevice => {
            let names = beetle_audio::output_device_names();
            state.audio_device = audio_device_next(&names, state.audio_device.as_deref(), forward);
            beetle_audio::set_output_device(state.audio_device.clone());
            // The menu stream reopens on the new device; a play opens its own.
            state.menu_audio.close();
            state.menu_audio.open(state.sfx_level());
        }
        OptionId::JudgeOffset => {
            let o = &mut state.play_options;
            o.judge_offset_ms = judge_offset_next(o.judge_offset_ms, forward);
        }
        OptionId::VisualOffset => {
            state.visual_offset_ms = visual_offset_next(state.visual_offset_ms, forward);
        }
        OptionId::JudgePosition => {
            let skin = &mut state.view.skin;
            skin.judge_position = if forward {
                skin.judge_position.next()
            } else {
                skin.judge_position.prev()
            };
        }
        OptionId::NoteSize => {
            let size = note_size_next(state.view.skin.note_size, forward);
            state.view.skin.set_note_size(size);
        }
        OptionId::ReduceFlashes => state.reduce_flashes = !state.reduce_flashes,
        OptionId::ReduceMotion => state.reduce_motion = !state.reduce_motion,
        OptionId::EditionSameSource => state.edition_same_source = !state.edition_same_source,
        OptionId::HighContrast => state.high_contrast = !state.high_contrast,
        OptionId::UiScale => {
            let percent = ui_scale_next(state.view.ui_scale, forward);
            state.view.set_ui_scale(percent);
        }
        OptionId::Playfield => {
            let skin = &mut state.view.skin;
            let position = if forward {
                skin.field_position.next()
            } else {
                skin.field_position.prev()
            };
            skin.set_field_layout(position, skin.scratch_side_of(skin.play_mode));
        }
        OptionId::Scratch => toggle_scratch(state),
        OptionId::Bga => state.bga_enabled = !state.bga_enabled,
        OptionId::TrackBga => {
            state.track_bga = if forward {
                state.track_bga.next()
            } else {
                state.track_bga.prev()
            };
        }
        OptionId::KeyHint => {
            state.key_hint = if forward {
                state.key_hint.next()
            } else {
                state.key_hint.prev()
            };
        }
        OptionId::KeyLayout => {
            // The preset cycles in either direction.
            let mode = state.key_config_mode();
            state.key_bindings.get_mut(mode).cycle_preset(mode);
            state.sync_eight_k_form();
        }
        OptionId::TurntableAxis => {
            state.turntable_axis = turntable_axis_next(state.turntable_axis, forward);
            if let Some(keys) = state.raw_keys.as_mut() {
                keys.send(crate::lane_logic::LogicCommand::TurntableAxis(
                    state.turntable_axis,
                ));
            }
        }
        // A list, not a value: ENTER opens it.
        OptionId::SongFolders | OptionId::HiddenSongs | OptionId::AdvancedTools => {}
        OptionId::FileAssoc => {
            crate::file_assoc::set(!state.file_assoc);
            // Read back: a refused write leaves the row as it was.
            state.file_assoc = crate::file_assoc::is_registered();
        }
    }
}

/// Puts the scratch lane of the selected song's mode on the other edge.
/// Modes without a scratch lane (4K, 6K, 9K, ...) do nothing.
fn toggle_scratch(state: &mut AppState) {
    let mode = state.key_config_mode();
    if !scratch_side_applies(mode) {
        return;
    }
    let side = state.view.skin.scratch_side_of(mode).toggle();
    state.view.skin.set_scratch_side(mode, side);
}

/// A language's name, in that language (the row shows the same name whatever is active).
fn language_label(lang: strings::Lang) -> &'static str {
    match lang {
        strings::Lang::Ko => strings::LANG_NAME_KO(),
        strings::Lang::En => strings::LANG_NAME_EN(),
        strings::Lang::Ja => strings::LANG_NAME_JA(),
    }
}

fn display_mode_label(mode: DisplayMode) -> &'static str {
    match mode {
        DisplayMode::Windowed => strings::DISPLAY_WINDOWED(),
        DisplayMode::Borderless => strings::DISPLAY_BORDERLESS(),
        DisplayMode::ExclusiveFullscreen => strings::DISPLAY_FULLSCREEN(),
    }
}

fn gpu_label(backend: GpuBackendSetting) -> &'static str {
    match backend {
        GpuBackendSetting::Auto => strings::GPU_AUTO(),
        GpuBackendSetting::Warp => strings::GPU_WARP(),
    }
}

fn judge_position_label(position: JudgePosition) -> &'static str {
    match position {
        JudgePosition::Upper => strings::JUDGE_POS_UPPER(),
        JudgePosition::Middle => strings::JUDGE_POS_MIDDLE(),
        JudgePosition::Lower => strings::JUDGE_POS_LOWER(),
    }
}

fn track_bga_label(bga: TrackBgaSetting) -> &'static str {
    match bga {
        TrackBgaSetting::Off => strings::TRACK_BGA_OFF(),
        TrackBgaSetting::Low => strings::TRACK_BGA_LOW(),
        TrackBgaSetting::Medium => strings::TRACK_BGA_MEDIUM(),
        TrackBgaSetting::High => strings::TRACK_BGA_HIGH(),
    }
}

fn key_hint_label(hint: KeyHintSetting) -> &'static str {
    match hint {
        KeyHintSetting::FirstSeconds => strings::KEY_HINT_FIRST(),
        KeyHintSetting::Always => strings::KEY_HINT_ALWAYS(),
        KeyHintSetting::Off => strings::KEY_HINT_OFF(),
    }
}

fn field_label(position: FieldPosition) -> &'static str {
    match position {
        FieldPosition::Left => strings::SIDE_LEFT(),
        FieldPosition::Center => strings::VALUE_CENTER(),
        FieldPosition::Right => strings::SIDE_RIGHT(),
    }
}

fn scratch_label(side: ScratchSide) -> &'static str {
    match side {
        ScratchSide::Left => strings::SIDE_LEFT(),
        ScratchSide::Right => strings::SIDE_RIGHT(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> impl Iterator<Item = &'static OptionDesc> {
        play_options().iter().chain(settings_options().iter())
    }

    #[test]
    fn ids_are_unique_across_both_tables() {
        let mut seen = Vec::new();
        for d in all() {
            assert!(!seen.contains(&d.id), "{:?} listed twice", d.id);
            seen.push(d.id);
        }
        assert_eq!(seen.len(), play_options().len() + settings_options().len());
    }

    #[test]
    fn every_row_has_a_label_and_a_help_sentence() {
        for d in all() {
            assert!(!d.label.is_empty(), "{:?}", d.id);
            assert!(
                d.help.chars().count() > 10,
                "{:?} needs a help sentence",
                d.id
            );
        }
    }

    #[test]
    fn play_options_and_settings_do_not_share_rows() {
        for p in play_options() {
            assert!(
                !settings_options().iter().any(|s| s.id == p.id),
                "{:?}",
                p.id
            );
        }
        for s in settings_options() {
            assert!(!play_options().iter().any(|p| p.id == s.id), "{:?}", s.id);
        }
    }

    #[test]
    fn settings_pages_cover_the_table_and_fit_without_scrolling() {
        let pages = settings_pages();
        assert!(pages.len() > 1);
        assert_eq!(pages[0].start, 0);
        assert_eq!(pages.last().unwrap().end, settings_options().len());
        for (page, next) in pages.iter().zip(pages.iter().skip(1)) {
            assert_eq!(page.end, next.start);
        }
        for (i, page) in pages.iter().enumerate() {
            // Eight rows fit the 1280x720 page at 100 % UI scale.
            assert!((1..=8).contains(&page.len()), "page {i}");
            for row in page.clone() {
                assert_eq!(settings_page(row), i);
            }
        }
    }

    #[test]
    fn groups_are_contiguous() {
        // A section header is drawn where the group changes, so a group must
        // not come back after another one started.
        for table in [play_options(), settings_options()] {
            let mut seen: Vec<&str> = Vec::new();
            for d in table {
                if seen.last() != Some(&d.group) {
                    assert!(!seen.contains(&d.group), "{} split up", d.group);
                    seen.push(d.group);
                }
            }
        }
    }

    #[test]
    fn only_key_layout_judge_offset_and_song_folders_have_an_activation() {
        for d in all() {
            let expected = match d.id {
                OptionId::KeyLayout => Some(Activation::KeyConfig),
                OptionId::JudgeOffset => Some(Activation::Calibrate),
                OptionId::SongFolders => Some(Activation::SongFolders),
                OptionId::HiddenSongs => Some(Activation::UnhideAll),
                OptionId::AdvancedTools => Some(Activation::OpenTools),
                _ => None,
            };
            assert_eq!(activation(d.id), expected, "{:?}", d.id);
        }
    }

    #[test]
    fn green_steps_are_10_ms_and_reversible_inside_the_range() {
        assert_eq!(green_ms_next(1480, true), 1490);
        assert_eq!(green_ms_next(1490, false), 1480);
        assert_eq!(green_ms_next(1485, false), 1480);
        assert_eq!(green_ms_next(1485, true), 1490);
        assert_eq!(green_ms_next(2000, true), 2000);
        assert_eq!(green_ms_next(100, false), 100);
        assert_eq!(green_ms_next(0, false), 100);
    }

    #[test]
    fn lane_cover_is_five_percent_steps_from_0_to_80() {
        let mut r = 0.0;
        for _ in 0..20 {
            r = lane_cover_next(r, true);
        }
        assert!((r - 0.80).abs() < 1e-6, "top is 80 %, got {r}");
        assert!((lane_cover_next(r, false) - 0.75).abs() < 1e-6);
        assert!(lane_cover_next(0.0, false).abs() < 1e-6);
        // Forward then back returns to where it started.
        let start = 0.25;
        assert!((lane_cover_next(lane_cover_next(start, true), false) - start).abs() < 1e-6);
    }

    #[test]
    fn volume_and_offset_steps_are_reversible() {
        let v = volume_next(0.8, true);
        assert!((v - 0.85).abs() < 1e-6);
        assert!((volume_next(v, false) - 0.8).abs() < 1e-6);
        assert!((volume_next(2.0, true) - 2.0).abs() < 1e-6);
        assert_eq!(judge_offset_next(0.0, true), 1.0);
        assert_eq!(judge_offset_next(1.0, false), 0.0);
        assert_eq!(judge_offset_next(100.0, true), 100.0);
        assert_eq!(judge_offset_next(-100.0, false), -100.0);
    }

    #[test]
    fn visual_offset_steps_one_ms_within_100_ms() {
        assert_eq!(visual_offset_next(0.0, true), 1.0);
        assert_eq!(visual_offset_next(0.0, false), -1.0);
        assert_eq!(visual_offset_next(100.0, true), 100.0);
        assert_eq!(visual_offset_next(-100.0, false), -100.0);
    }

    #[test]
    fn note_size_steps_five_percent_from_90_to_120() {
        let mut v = 1.0;
        for _ in 0..10 {
            v = note_size_next(v, true);
        }
        assert!((v - NOTE_SIZE_MAX).abs() < 1e-5, "top is 120 %, got {v}");
        assert!((note_size_next(v, false) - 1.15).abs() < 1e-5);
        for _ in 0..10 {
            v = note_size_next(v, false);
        }
        assert!((v - NOTE_SIZE_MIN).abs() < 1e-5, "bottom is 90 %, got {v}");
        assert!((note_size_next(NOTE_SIZE_MIN, false) - NOTE_SIZE_MIN).abs() < 1e-6);
    }

    #[test]
    fn bus_volumes_step_by_five_percent_and_clamp_to_the_unit_range() {
        let mut v = 0.0;
        for _ in 0..30 {
            v = bus_volume_next(v, true);
        }
        assert!((v - 1.0).abs() < 1e-6, "top is 100 %, got {v}");
        assert!((bus_volume_next(v, false) - 0.95).abs() < 1e-6);
        assert!(bus_volume_next(0.0, false).abs() < 1e-6);
        let start = 0.4;
        assert!((bus_volume_next(bus_volume_next(start, true), false) - start).abs() < 1e-6);
    }

    #[test]
    fn every_settings_row_is_reachable_with_the_arrows() {
        // Down from the first row visits every row once, in table order, and
        // stops at the last one; up walks back the same way.
        let mut row = 0;
        let mut seen = vec![row];
        for _ in 0..settings_options().len() {
            crate::handlers::options::move_row(&mut row, settings_options().len(), true);
            seen.push(row);
        }
        assert_eq!(
            seen[..settings_options().len()],
            (0..settings_options().len()).collect::<Vec<_>>()[..]
        );
        assert_eq!(row, settings_options().len() - 1);
        for _ in 0..settings_options().len() {
            crate::handlers::options::move_row(&mut row, settings_options().len(), false);
        }
        assert_eq!(row, 0);
    }

    #[test]
    fn start_measure_steps_and_clamps() {
        assert_eq!(start_measure_next(0, false), 0);
        assert_eq!(start_measure_next(4, true), 5);
        assert_eq!(start_measure_next(5, false), 4);
        assert_eq!(start_measure_next(200, true), 200);
    }

    #[test]
    fn the_audio_device_cycles_through_the_default_and_each_device() {
        let names = vec!["A".to_string(), "B".to_string()];
        assert_eq!(audio_device_next(&names, None, true).as_deref(), Some("A"));
        assert_eq!(audio_device_next(&names, Some("B"), true), None);
        assert_eq!(audio_device_next(&names, None, false).as_deref(), Some("B"));
        // An unplugged device counts as the default.
        assert_eq!(
            audio_device_next(&names, Some("gone"), true).as_deref(),
            Some("A")
        );
        assert_eq!(audio_device_next(&[], None, true), None);
    }

    #[test]
    fn the_turntable_axis_cycles_off_then_each_axis() {
        assert_eq!(turntable_axis_next(None, true), Some(0));
        assert_eq!(turntable_axis_next(Some(7), true), None);
        assert_eq!(turntable_axis_next(None, false), Some(7));
        assert_eq!(turntable_axis_next(Some(0), false), None);
    }

    #[test]
    fn folded_play_rows_leave_out_only_the_arrange_feature_rows() {
        let all = play_options();
        let folded = play_rows(false);
        assert_eq!(play_rows(true).len(), all.len());
        let kept: Vec<OptionId> = all
            .iter()
            .map(|d| d.id)
            .filter(|&id| !arrange_feature(id))
            .collect();
        assert_eq!(folded.iter().map(|d| d.id).collect::<Vec<_>>(), kept);
        // The rows up to the fold keep their places, so the highlighted row
        // stays on "advanced options" when it folds.
        let fold = all
            .iter()
            .position(|d| d.id == OptionId::ArrangeAdvanced)
            .unwrap();
        assert_eq!(folded[fold].id, OptionId::ArrangeAdvanced);
        assert_eq!(folded.len(), fold + 1);
        assert_eq!(all.len() - folded.len(), 23);
    }

    #[test]
    fn cycle_wraps_both_ways() {
        assert_eq!(cycle(&[1, 2, 3], 3, true), 1);
        assert_eq!(cycle(&[1, 2, 3], 1, false), 3);
        assert_eq!(cycle(&[60, 120, 144, 240, 360, 0], 75, true), 360);
    }

    #[test]
    fn ui_scale_steps_ten_percent_and_clamps_without_wrapping() {
        assert_eq!(ui_scale_next(100, true), 110);
        assert_eq!(ui_scale_next(100, false), 90);
        assert_eq!(ui_scale_next(150, true), 150, "clamps at the top");
        assert_eq!(ui_scale_next(80, false), 80, "clamps at the bottom");
        assert_eq!(
            ui_scale_next(85, true),
            100,
            "an off-step value snaps first"
        );
        assert_eq!(ui_scale_next(7, false), 80);
    }

    #[test]
    fn fps_presets_cycle_through_unlimited() {
        assert_eq!(cycle(&FPS_PRESETS, 360, true), 0);
        assert_eq!(cycle(&FPS_PRESETS, 0, true), 60);
        assert_eq!(cycle(&FPS_PRESETS, 60, false), 0);
    }
}
