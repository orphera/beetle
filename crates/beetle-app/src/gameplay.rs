use std::fs;
use std::path::Path;
use std::time::Instant;

use beetle_audio::{AudioCommand, AudioEngine, Bus, SampleBank, UiSound};
use beetle_core::{
    apply_lane_modifier, BmsChart, ClearType, GaugeTrend, JudgeEngine, JudgeGrade, JudgeWindow,
    PlayResult, ReplayData, ScoreUpdate, SongMetadata, TimingModel,
};
use beetle_render::strings;

use crate::calibration::judged_time;
use crate::handlers::gameplay::freezone_sounds;
use crate::lane_logic::{LaneSession, LogicCommand};
use crate::loader::{load_stage, spawn_background_song_loader};
use crate::state::{
    replay_path, save_scores, AppScreen, AppState, LaneSessionSync, REPLAYS_DIR,
    SCHEDULE_AHEAD_SECONDS,
};

fn fresh_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(42)
}

/// The loading card shows this long as the way into the song; the rest of
/// the load shows on the play lane (`LoadingLane`), as LR2, beatoraja and
/// IIDX load on their play screens.
pub const LOADING_CARD_SECONDS: f64 = 1.2;
/// Silence on the lane before the song's time 0, once the load is done, so
/// the player has time to get ready (READY shows over it).
pub const PLAY_LEAD_IN_SECONDS: f64 = 2.0;
/// A load that finished early still leaves the lane up this long before the
/// play starts, so its reveal ends and the full bar is seen.
pub const LANE_LOADING_MIN_SECONDS: f64 = 0.6;

/// The empty play screen the rest of a load shows on: a chart with the song's
/// header and no notes, its timing and a fresh score, so the lane, gauge and
/// song panel draw as they will when the play starts.
pub struct LoadingLane {
    pub chart: BmsChart,
    pub timing: TimingModel,
    pub score: beetle_core::ScoreTracker,
    /// When the lane replaced the card.
    pub shown_at: Instant,
}

impl LoadingLane {
    pub fn new(state: &AppState, song: &SongMetadata) -> Self {
        let mut chart = BmsChart::default();
        let h = &mut chart.header;
        h.title = song.title.clone();
        h.subtitle = song.subtitle.clone();
        h.artist = song.artist.clone();
        h.genre = song.genre.clone();
        h.bpm = song.bpm;
        h.play_level = song.play_level;
        h.difficulty = song.difficulty;
        h.difficulty_names = song.difficulty_names();
        let timing = TimingModel::from_chart(&chart);
        let notes = song.notes_count_for(state.play_ruleset(song).ln) as u32;
        // A course song shows the gauge it carries in.
        let score = crate::course_play::starting_score(state, notes, 0.0).unwrap_or_else(|| {
            beetle_core::ScoreTracker::new(notes, 0.0, state.play_options.gauge_type)
        });
        Self {
            chart,
            timing,
            score,
            shown_at: Instant::now(),
        }
    }

    /// The load is done: the judge rank and TOTAL come from the loaded chart
    /// (the song list does not keep them), so the panel already shows what
    /// the play will.
    pub fn take_header(&mut self, chart: &BmsChart, gauge: beetle_core::GaugeType) {
        self.chart.header.rank = chart.header.rank;
        self.chart.header.total = chart.header.total;
        // A dan gauge's changes do not depend on TOTAL, and it carries its value.
        if !self.score.gauge_type.is_class() {
            self.score =
                beetle_core::ScoreTracker::new(self.score.total_notes, chart.header.total, gauge);
        }
    }
}

/// Whether the load can hand over to the play: the lane has shown long enough.
pub fn lane_ready_to_play(state: &AppState) -> bool {
    state
        .loading_lane
        .as_ref()
        .is_some_and(|l| l.shown_at.elapsed().as_secs_f64() >= LANE_LOADING_MIN_SECONDS)
}

/// The card has had its time: the play lane takes over the screen. Sets the
/// lane's key mode and replays the reveal over it.
pub fn show_loading_lane(state: &mut AppState) {
    let Some(song) = state.loading_song.clone() else {
        return;
    };
    state.view.skin.set_play_mode(song.play_mode);
    state.sync_hi_speed();
    state.view.reset_feedback();
    let mut lane = LoadingLane::new(state, &song);
    if let Some(data) = &state.loaded_song {
        lane.take_header(&data.0, state.play_options.gauge_type);
    }
    state.loading_lane = Some(lane);
    state.screen_entry.reveal_lane(Instant::now());
    state.window.request_redraw();
}

pub fn queue_start_gameplay(state: &mut AppState, song: &SongMetadata) {
    // With the arrangement on, a chart opens arranged (B29); its own
    // metadata follows from a worker (`loading_meta`). A GFDM chart is
    // arranged where its BMS is made, so it opens at the arranged chart's
    // address; any other is arranged by the loader once it is parsed. A
    // course plays its charts as listed, a replay the chart it recorded.
    use crate::arrange::Target;
    // A replay of an arranged chart opens it arranged as it was recorded.
    let (target, key) = if state.course.is_some() {
        (None, None)
    } else if state.is_replay_playback {
        let arrange = state
            .replay_arrange
            .as_deref()
            .and_then(chart_arrange::Arrange::parse);
        match arrange {
            Some(a) => (crate::arrange::target_by(song, a), Some(a.key())),
            None => (None, None),
        }
    } else {
        let target = state.arrange.target(song);
        (target, Some(state.arrange.effective().key()))
    };
    state.active_arrange = target.as_ref().zip(key).map(|(_, k)| (song.id, k));
    state.loading_meta = None;
    let arranged;
    // The chart the loader reads, and the arrangement it lays it out by.
    let mut job = None;
    let (song, source) = match target {
        Some(Target::Address(address, mode)) => {
            state.loading_meta = Some(crate::arrange::spawn_metadata(address.clone(), song));
            arranged = crate::arrange::provisional(song, address, mode);
            (&arranged, arranged.clone())
        }
        Some(Target::Loaded(arrange, mode)) => {
            let (tx, rx) = std::sync::mpsc::channel();
            state.loading_meta = Some(rx);
            job = Some(crate::loader::ArrangeJob { arrange, meta: tx });
            arranged = crate::arrange::provisional(song, song.file_path.clone(), mode);
            (&arranged, song.clone())
        }
        None => (song, song.clone()),
    };
    state.screen = AppScreen::Loading;
    state.loading_song = Some(song.clone());
    state.loading_lane = None;
    state.loaded_song = None;
    state.loading_spinner_frame = 0;
    state.loading_anim_time = Instant::now();
    state.loading_started_at = Instant::now();
    // Queued jacket decodes would compete with the song's key sounds for the
    // loader. Only the song select list asks for thumbnails, so none come back
    // until the player returns to it.
    state.thumbs.set_wanted(&[]);

    // Cache stage image for loading screen. The select screen caches an IIDX
    // disc's art without a picture (it does not read it there), so such an
    // entry is loaded again here.
    if !matches!(state.stage_image_cache.get(&song.picture_key()), Some(pic) if pic.image.is_some())
    {
        let pic = load_stage(song);
        state.stage_image_cache.insert(song.picture_key(), pic);
    }

    // A replay re-rolls `#RANDOM` with the seed it was recorded with; a fresh
    // play rolls anew.
    let seed = state
        .playback_replay
        .as_ref()
        .filter(|_| state.is_replay_playback)
        .and_then(|r| r.random_seed)
        .unwrap_or_else(fresh_seed);
    // A course's next song may already be loading since the last one started.
    let preloaded = crate::course_play::take_preload(state);
    if state.capture.is_some() {
        crate::devtools::log(&format!("load preloaded={}", preloaded.is_some()));
    }
    let rx = preloaded.unwrap_or_else(|| {
        spawn_background_song_loader(
            &source,
            seed,
            state.bga_visible(),
            state.sound_plan(&source),
            job,
        )
    });
    state.loading_receiver = Some(rx);
    state.window.request_redraw();
}

pub fn finalize_start_gameplay(
    state: &mut AppState,
    song: &SongMetadata,
    chart: BmsChart,
    timing: TimingModel,
    soundbank: SampleBank,
    bga_bank: std::collections::HashMap<beetle_core::BmpId, beetle_render::ImageBuffer>,
    mut video_sources: std::collections::HashMap<beetle_core::BmpId, crate::loader::VideoSource>,
) {
    if state.capture.is_some() {
        crate::devtools::log(&format!(
            "load to play: {} ms",
            state.loading_started_at.elapsed().as_millis()
        ));
    }
    // Apply Lane Modifier (Mirror, Random, R-Random, S-Random)
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(42);

    let mut play_chart = chart.clone();
    if !state.is_replay_playback {
        let modifier = match &state.course {
            Some(course) => crate::course_play::lane_modifier_for(
                course.run.constraints(),
                state.play_options.lane_modifier,
            ),
            None => state.play_options.lane_modifier,
        };
        // The lane options move notes among the seven keys: on a 4K or 6K
        // chart (arranged or not) that puts notes on lanes it does not have.
        let seven_keys = !matches!(
            chart.header.declared_mode,
            Some(beetle_core::PlayMode::Keys4 | beetle_core::PlayMode::Keys6)
        );
        if seven_keys {
            let timing = TimingModel::from_chart(&chart);
            play_chart.notes = apply_lane_modifier(&chart.notes, modifier, seed, &|m, f| {
                timing.beat_to_time_seconds(m, f)
            });
        }
    }

    let play_chart_has_long_notes = play_chart
        .notes
        .iter()
        .any(|n| n.note_type == beetle_core::NoteType::LongNoteStart);
    let ruleset = state.play_ruleset(song);
    state.active_hcn = play_chart_has_long_notes && ruleset.hcn_requested;
    let mut judge_engine =
        JudgeEngine::new(&play_chart, &timing, state.play_options.gauge_type, ruleset);
    // A course song starts from the gauge the previous song left.
    if let Some(score) = crate::course_play::starting_score(
        state,
        judge_engine.score().total_notes,
        play_chart.header.total,
    ) {
        judge_engine.replace_score(score);
    }
    let total_duration = timing.total_duration_seconds(&play_chart);

    let mut video_players = std::collections::HashMap::new();

    // Filter to only video IDs actually referenced by the chart's BGA timeline events
    let referenced_video_ids: Vec<beetle_core::BmpId> = {
        let mut ids = Vec::new();
        for ev in &play_chart.bga_events {
            if video_sources.contains_key(&ev.bmp_id) && !ids.contains(&ev.bmp_id) {
                ids.push(ev.bmp_id);
            }
        }
        // If no BGA events explicitly referenced a video, pick the first video as background fallback
        if ids.is_empty() {
            if let Some(&first_id) = video_sources.keys().next() {
                ids.push(first_id);
            }
        }
        ids
    };

    let mut consecutive_failures = 0;
    const MAX_ACTIVE_VIDEO_PLAYERS: usize = 2;

    for bmp_id in referenced_video_ids {
        if video_players.len() >= MAX_ACTIVE_VIDEO_PLAYERS {
            break;
        }
        if consecutive_failures >= 2 {
            // Fail-fast on consecutive unsupported video formats to prevent UI freeze
            break;
        }

        if let Some(source) = video_sources.remove(&bmp_id) {
            let player = match source {
                crate::loader::VideoSource::File(p) => beetle_render::BgaVideoPlayer::open(&p),
                crate::loader::VideoSource::Memory {
                    bytes,
                    filename_hint,
                    display_aspect,
                } => beetle_render::BgaVideoPlayer::open_from_shared_memory(
                    bytes.clone(),
                    filename_hint.as_deref(),
                )
                .map(|p| p.with_display_aspect(display_aspect)),
            };
            if let Some(player) = player {
                video_players.insert(bmp_id, player);
                consecutive_failures = 0;
            } else {
                consecutive_failures += 1;
            }
        }
    }
    let mut video_start_times = std::collections::HashMap::new();

    let mut bgm_cursor = 0;
    let mut bga_cursor = 0;
    let mut initial_base_bmp = None;
    let mut initial_layer_bmp = None;
    let mut initial_poor_bmp = None;

    // Practice mode fast forward
    if state.start_measure > 0 && !state.is_replay_playback {
        let start_time = timing.beat_to_time_seconds(state.start_measure, 0.0);
        judge_engine.advance_to_time(start_time);

        while bgm_cursor < play_chart.bgm_notes.len() {
            let (m, f, _) = play_chart.bgm_notes[bgm_cursor];
            if timing.beat_to_time_seconds(m, f) < start_time {
                bgm_cursor += 1;
            } else {
                break;
            }
        }

        while bga_cursor < play_chart.bga_events.len() {
            let ev = &play_chart.bga_events[bga_cursor];
            let ev_t = timing.beat_to_time_seconds(ev.measure, ev.fraction);
            if ev_t < start_time {
                match ev.channel {
                    beetle_core::BgaChannel::Base => {
                        initial_base_bmp = Some(ev.bmp_id);
                        if video_players.contains_key(&ev.bmp_id) {
                            video_start_times.insert(ev.bmp_id, ev_t);
                        }
                    }
                    beetle_core::BgaChannel::Poor => {
                        initial_poor_bmp = Some(ev.bmp_id);
                    }
                    beetle_core::BgaChannel::Layer => {
                        initial_layer_bmp = Some(ev.bmp_id);
                        if video_players.contains_key(&ev.bmp_id) {
                            video_start_times.insert(ev.bmp_id, ev_t);
                        }
                    }
                }
                bga_cursor += 1;
            } else {
                break;
            }
        }
    }

    // If the chart does not define any Base BGA events but a background video exists,
    // start playing the video from the beginning (0.0s).
    if initial_base_bmp.is_none()
        && !play_chart
            .bga_events
            .iter()
            .any(|ev| ev.channel == beetle_core::BgaChannel::Base)
    {
        if let Some((&first_id, _)) = video_players.iter().next() {
            initial_base_bmp = Some(first_id);
            video_start_times.entry(first_id).or_insert(0.0);
        }
    }

    // An arranged chart says its own key mode, whatever its file is.
    let is_pms = song.file_path.to_lowercase().ends_with(".pms")
        && play_chart.header.declared_mode.is_none();
    let play_mode = play_chart.detect_play_mode_with_hint(is_pms);
    state.view.skin.set_play_mode(play_mode);
    state.sync_hi_speed();

    // The menu stream would share the device with the gameplay engine.
    state.menu_audio.close();
    let mut audio_engine = AudioEngine::with_lead_in(soundbank, PLAY_LEAD_IN_SECONDS).ok();
    if audio_engine.is_none() {
        state.screen = AppScreen::SongSelect;
        crate::transition::show_toast(
            state,
            beetle_render::ToastKind::Error,
            strings::TOAST_NO_AUDIO_DEVICE(),
        );
        return;
    }
    if let Some(audio) = &mut audio_engine {
        let _ = audio.set_master_volume(state.master_volume);
        let _ = audio.set_bus_volume(Bus::Bgm, state.bgm_volume);
        let _ = audio.set_bus_volume(Bus::Key, state.key_volume);
    }

    // The BPM the green number holds at: up to the last note, as chosen.
    let last_note = play_chart
        .notes
        .iter()
        .map(|n| timing.beat_to_time_seconds(n.measure, n.fraction))
        .fold(0.0, f64::max);
    state.scroll_bpm = timing.bpm_stats(last_note).pick(state.speed_anchor);
    state.active_chart = Some(play_chart);
    state.active_timing = Some(timing);
    state.active_chart_id = song.id;
    state.active_picture_key = song.picture_key();
    state.active_ln = play_chart_has_long_notes.then_some(ruleset.ln);
    // After the practice fast-forward above: the notes it passed are judged.
    state.first_note_time = beetle_render::first_note_time(judge_engine.notes());
    state.active_judge = Some(judge_engine);
    state.bga_bank = bga_bank;
    state.bga_cursor = bga_cursor;
    state.current_bga_bmp = initial_base_bmp;
    state.current_layer_bmp = initial_layer_bmp;
    state.poor_bga_bmp = initial_poor_bmp;
    state.poor_until_time = 0.0;
    state.video_players = video_players;
    state.video_start_times = video_start_times;
    // The stage art shows as the BGA fallback when the BGA option is on.
    let stage = state
        .stage_image_cache
        .get(&song.picture_key())
        .and_then(|pic| pic.image.clone());
    state.active_bga_image = stage
        .filter(|_| state.bga_enabled)
        .map(|img| img.create_scaled(320, 180));
    state.song_end_time = total_duration;
    state.bgm_cursor = bgm_cursor;
    state.autoplay_sound_until = f64::NEG_INFINITY;
    state.score_update = ScoreUpdate::default();
    state.current_replay = if !state.is_replay_playback && !state.is_auto_play {
        let mut replay = ReplayData::new(song.id);
        replay.random_seed = chart.random_seed;
        replay.modifier = Some(state.play_options.lane_modifier);
        replay.gauge = Some(state.play_options.gauge_type);
        Some(replay)
    } else {
        None
    };
    state.playback_cursor = 0;
    state.is_gameplay_paused = false;
    state.pause_selected_option = 0;
    state.gameplay_end = None;
    state.play_end.reset();
    state.gauge_trend = GaugeTrend::new(total_duration);
    state.gameplay_readout = None;
    state.audio_engine = audio_engine;
    state.loading_lane = None;
    state.screen = AppScreen::Gameplay;
    state.view.reset_feedback();
    state.held_keys.clear();
    start_lane_session(state);
    crate::course_play::preload_next(state);
    state.gpu_ui.release_song_textures(&mut state.d3d11);
    state.window.request_redraw();
}

/// How long the end banner stays before the result screen (wall clock, see
/// `GameplayEnd`).
pub const END_BANNER_SECONDS: f64 = 1.5;

/// The end banner after a song: the clear lamp of the play, and when the
/// banner started. The timer is `Instant`, not the audio clock, on purpose:
/// nothing is judged any more and the audio may already be stopped (a failed
/// stage stops it), so INV-1 has nothing to protect here.
#[derive(Debug, Clone, Copy)]
pub struct GameplayEnd {
    pub lamp: ClearType,
    pub started: Instant,
    /// The audio clock's time when the song ended. The banner's frame stays on
    /// this, so the song's last moment is not drawn past its end.
    pub audio_time: f64,
}

/// The jingle for a play's end: the fail sound for FAILED, the clear sound for
/// every clear (`UiSound::Clear` for CLEAR, EASY, HARD, FULL COMBO and PERFECT).
pub fn end_jingle(lamp: ClearType) -> UiSound {
    if lamp == ClearType::Failed {
        UiSound::Fail
    } else {
        UiSound::Clear
    }
}

/// The audio clock's time in the current song (0 when there is no audio).
pub fn audio_time_now(state: &AppState) -> f64 {
    state
        .audio_engine
        .as_ref()
        .map(|a| a.clock().current_time_seconds())
        .unwrap_or(0.0)
}

/// The audio clock's time in the current song at `at`, a moment shortly in
/// the past such as when a key arrived (0 when there is no audio).
pub fn audio_time_at(state: &AppState, at: Instant) -> f64 {
    state
        .audio_engine
        .as_ref()
        .map(|a| a.clock().time_at(at))
        .unwrap_or(0.0)
}

/// Whether a play's end has been taken yet. A play ends once: the end
/// saves the play, and every later end event of the same play (a second
/// tick during the banner, or one after ENTER skipped the banner) is ignored.
/// Reset when a new play starts; leaving the banner does not reset it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PlayEndGuard {
    ended: bool,
}

impl PlayEndGuard {
    /// `true` for the first end of the play, `false` for every later call.
    pub fn take(&mut self) -> bool {
        !std::mem::replace(&mut self.ended, true)
    }

    /// A new play starts.
    pub fn reset(&mut self) {
        self.ended = false;
    }
}

/// The song is over (played out, or the stage failed). Saves the play once
/// and starts the end banner; the result screen follows in `leave_gameplay`.
/// Calling it again during the banner, or after the banner was skipped, does
/// nothing (see `PlayEndGuard`).
///
/// Whether a play's end releases the gameplay device. A failed play stops the
/// song, so its device goes. A cleared play keeps the device alive: the song's
/// outro and cymbal tails are still sounding when `SongFinished` fires, and the
/// engine is only replaced when the next play starts (as it was before P1).
pub fn releases_gameplay_device(lamp: ClearType) -> bool {
    lamp == ClearType::Failed
}

/// The song is over (played out, or the stage failed). Saves the play once
/// and starts the end banner; the result screen follows in `leave_gameplay`.
/// Judging ends with the banner: `sync_lane_session` sends the input thread
/// its End. The end jingle plays on the menu stream, which coexists with the
/// gameplay engine in shared mode.
pub fn finish_gameplay(state: &mut AppState) {
    if !state.play_end.take() {
        return;
    }
    let real = match &state.active_judge {
        Some(judge) => judge.score().clear_type(),
        None => ClearType::Failed,
    };
    let lamp = crate::devtools::banner_lamp_override().unwrap_or(real);
    // A course keeps no record per song; its result is the course's.
    if state.course.is_some() {
        crate::course_play::finish_stage(state);
    } else {
        record_play(state);
    }
    let audio_time = audio_time_now(state);
    if releases_gameplay_device(lamp) {
        state.audio_engine = None;
    }
    state.menu_audio.open(state.sfx_level());
    state.menu_audio.play(end_jingle(lamp));
    state.gameplay_end = Some(GameplayEnd {
        lamp,
        started: Instant::now(),
        audio_time,
    });
    state.window.request_redraw();
}

/// Leaves the end banner for the result screen (its time is up, or ENTER / ESC).
pub fn leave_gameplay(state: &mut AppState) {
    state.gameplay_end = None;
    state.video_players.clear();
    state.video_start_times.clear();
    if crate::course_play::after_song(state) {
        state.window.request_redraw();
        return;
    }
    state.screen = AppScreen::Result;
    crate::result_reveal::begin(state);
    state.window.request_redraw();
}

/// Writes the play's score (and replay) for a manual play from the start.
fn record_play(state: &mut AppState) {
    let Some(judge) = &state.active_judge else {
        return;
    };
    let score = judge.score();
    let (ex_score, max_combo) = (score.ex_score, score.max_combo);

    let play = PlayResult::from_tracker(
        state.active_chart_id,
        score,
        state.play_options.lane_modifier,
        state.active_chart.as_ref().and_then(|c| c.random_seed),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        state.active_ln,
    );

    // Only save score records and replays for actual manual playthroughs from start
    state.previous_best = state
        .score_store
        .get_for(state.active_chart_id, state.active_ln)
        .cloned();
    if !state.is_auto_play && !state.is_replay_playback && state.start_measure == 0 {
        let update = state.score_store.update(play);
        state.score_update = update;
        save_scores(&state.score_store);
        // The song list finds an arranged chart's records through the
        // original chart and the arrangement (`arranged_records`).
        if let Some((original, key)) = &state.active_arrange {
            let arranged = crate::arranged_records::Arranged {
                id: state.active_chart_id,
                has_ln: state.active_ln.is_some(),
            };
            if state.arranged_index.record(*original, key, arranged) {
                state.arranged_index.save();
            }
        }
        state.arranged_scores = None;

        // The replay on disk is the one that set the best EX score; a play
        // that only raised the lamp or combo must not replace it.
        let rep_path = replay_path(state.active_chart_id, state.active_ln);
        if update.ex || !Path::new(&rep_path).exists() {
            if let Some(mut rep) = state.current_replay.take() {
                rep.set_score(ex_score, max_combo);
                rep.ln = state.active_ln;
                let _ = fs::create_dir_all(REPLAYS_DIR);
                let _ = beetle_core::write_atomic(&rep_path, rep.to_bytes());
            }
        }
    } else {
        state.score_update = ScoreUpdate::default();
    }
}

/// Result of an in-game simulation tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameplayTickResult {
    /// Gameplay continues normally.
    Continue,
    /// Player failed the stage (e.g. gauge reached 0 on Hard / Hazard).
    StageFailed,
    /// Song has finished playing (audio passed end time + padding).
    SongFinished,
}

/// Counts the notes gone past by `judge_time` as missed and shows them.
pub fn apply_misses(state: &mut AppState, audio_time: f64, judge_time: f64) {
    let Some(judge) = &mut state.active_judge else {
        return;
    };
    for (lane, miss) in judge.update_misses(judge_time) {
        state.poor_until_time = audio_time + 0.4;
        state
            .view
            .trigger_judge_with_lane(lane, miss.grade, audio_time, 0.0);
    }
}

/// Hands a play to the input thread to judge (`lane_logic`): a manual play,
/// when the thread runs. It gets a copy of the engine as the play starts and
/// the engine's second sample queue for its key sounds.
fn start_lane_session(state: &mut AppState) {
    hand_lane_session(state);
    if state.capture.is_some() {
        let judge = match state.lane_session {
            Some(s) => format!("input thread (play {})", s.id),
            None => "frame tick".to_string(),
        };
        crate::devtools::log(&format!("lanes judged on the {judge}"));
    }
}

fn hand_lane_session(state: &mut AppState) {
    state.lane_session = None;
    if state.is_auto_play || state.is_replay_playback {
        return;
    }
    let (Some(judge), Some(chart), Some(timing), Some(audio), Some(keys)) = (
        &state.active_judge,
        &state.active_chart,
        &state.active_timing,
        &mut state.audio_engine,
        &mut state.raw_keys,
    ) else {
        return;
    };
    state.lane_session_seq = state.lane_session_seq.wrapping_add(1);
    let id = state.lane_session_seq;
    let offset_ms = state.play_options.judge_offset_ms;
    let session = LaneSession::new(
        id,
        judge.clone(),
        state.key_bindings.get(state.view.skin.play_mode).clone(),
        audio.clock().clone(),
        audio.take_trigger(),
        offset_ms,
        freezone_sounds(chart, timing),
        JudgeWindow::from_rank(chart.header.rank).poor_ms,
    );
    if keys.send(LogicCommand::Start(Box::new(session))) {
        state.lane_session = Some(LaneSessionSync {
            id,
            paused: false,
            offset_ms,
        });
    }
}

/// Advances gameplay timelines, processes replay/autoplay drivers, updates judge misses,
/// and checks for stage failure / completion.
pub fn tick_gameplay(state: &mut AppState, audio_time: f64) -> GameplayTickResult {
    let effective_judge_time = judged_time(audio_time, state.play_options.judge_offset_ms);

    if !state.is_gameplay_paused {
        // 1. Advance BGM notes and BGA timeline events
        state.advance_gameplay_timelines(audio_time);

        // 2. Replay Playback driver, Auto-play driver, or Manual update misses
        if state.is_replay_playback {
            if let Some(replay) = &state.playback_replay {
                while state.playback_cursor < replay.events.len() {
                    let ev = &replay.events[state.playback_cursor];
                    if audio_time >= ev.time_seconds {
                        if ev.is_down {
                            state.view.set_key_state(ev.lane, true);
                            if let Some(judge) = &mut state.active_judge {
                                if let Some((res, wav_id)) =
                                    judge.handle_key_down(ev.lane, ev.time_seconds)
                                {
                                    if res.grade == JudgeGrade::Miss
                                        || res.grade == JudgeGrade::Poor
                                    {
                                        state.poor_until_time = audio_time + 0.4;
                                    }
                                    state.view.trigger_judge_with_lane(
                                        ev.lane,
                                        res.grade,
                                        audio_time,
                                        res.delta_ms,
                                    );
                                    if let (Some(id), Some(audio)) =
                                        (wav_id, &mut state.audio_engine)
                                    {
                                        let _ = audio.send_command(AudioCommand::PlaySample {
                                            sample_id: id,
                                            volume: 1.0,
                                            pan: 0.0,
                                        });
                                    }
                                }
                            }
                        } else {
                            state.view.set_key_state(ev.lane, false);
                            if let Some(judge) = &mut state.active_judge {
                                if let Some(res) = judge.handle_key_up(ev.lane, ev.time_seconds) {
                                    state.view.trigger_judge_with_lane(
                                        ev.lane,
                                        res.grade,
                                        audio_time,
                                        res.delta_ms,
                                    );
                                }
                            }
                        }
                        state.playback_cursor += 1;
                    } else {
                        break;
                    }
                }
            }
            if let Some(judge) = &mut state.active_judge {
                let misses = judge.update_misses(effective_judge_time);
                for (_lane, miss_res) in misses {
                    state.poor_until_time = audio_time + 0.4;
                    state.view.trigger_judge(miss_res.grade, audio_time, 0.0);
                }
            }
        } else if state.is_auto_play {
            if let Some(judge) = &mut state.active_judge {
                // The key sounds go to the mixer ahead, on their notes'
                // frames, before the hits are judged (a hit note is no
                // longer listed).
                let until = audio_time + SCHEDULE_AHEAD_SECONDS;
                let sounds = judge.auto_play_sounds(state.autoplay_sound_until, until);
                state.autoplay_sound_until = until;
                if let Some(audio) = &mut state.audio_engine {
                    for (t, wav_id) in sounds {
                        let _ = audio.play_at(wav_id, t);
                    }
                }
                let hits = judge.auto_play_update(audio_time);
                for (lane, hit_res, _) in hits {
                    state.view.trigger_judge_with_lane(
                        lane,
                        hit_res.grade,
                        audio_time,
                        hit_res.delta_ms,
                    );
                }
            }
        } else if state.lane_session.is_none() {
            // A play the input thread judges gets its miss checks from there
            // (`main::drain_lane_events`).
            apply_misses(state, audio_time, effective_judge_time);
        }
    }

    // 3. Advance video frame for BGA
    crate::frame_stats::time(crate::frame_stats::Phase::Video, || {
        state.update_video_bga(audio_time)
    });

    // 4. Check Stage Failure (Hard / Hazard gauge depleted to 0). The gauge
    // is sampled here too, so the trend graph ends at the failure point.
    let is_stage_failed = match state.active_judge.as_ref().map(|j| j.score()) {
        Some(score) => {
            state
                .gauge_trend
                .sample(audio_time.max(0.0), score.gauge, score.is_failed);
            score.is_failed
        }
        None => false,
    };

    if is_stage_failed && !state.is_auto_play && !state.is_replay_playback {
        return GameplayTickResult::StageFailed;
    }

    // 5. Check Song Completion
    if audio_time >= state.song_end_time + 1.5 {
        return GameplayTickResult::SongFinished;
    }

    GameplayTickResult::Continue
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_play_ends_once_even_when_the_banner_is_skipped() {
        let mut guard = PlayEndGuard::default();
        // The song ends: the first end saves and starts the banner.
        assert!(guard.take());
        // A second end event during the banner does nothing.
        assert!(!guard.take());
        // ENTER skips the banner (`leave_gameplay` clears it), then a
        // stray end event arrives: still no second save.
        assert!(!guard.take());
        // A new play starts with a fresh guard.
        guard.reset();
        assert!(guard.take());
        assert!(!guard.take());
    }

    #[test]
    fn only_a_failed_play_releases_the_gameplay_device() {
        assert!(releases_gameplay_device(ClearType::Failed));
        for lamp in [
            ClearType::FullCombo,
            ClearType::Perfect,
            ClearType::Clear,
            ClearType::Easy,
            ClearType::Hard,
        ] {
            assert!(!releases_gameplay_device(lamp), "{lamp:?} keeps the outro");
        }
    }

    #[test]
    fn the_jingle_follows_the_lamp() {
        assert_eq!(end_jingle(ClearType::Failed), UiSound::Fail);
        for lamp in [
            ClearType::FullCombo,
            ClearType::Perfect,
            ClearType::Clear,
            ClearType::Easy,
            ClearType::Hard,
        ] {
            assert_eq!(end_jingle(lamp), UiSound::Clear, "{lamp:?}");
        }
    }

    #[test]
    fn saves_counted_through_the_end_phase_stay_at_one() {
        let mut guard = PlayEndGuard::default();
        let mut banner: Option<GameplayEnd> = None;
        let mut saves = 0;
        // Ends fired from the frame loop and from a fail event, then the
        // banner is skipped with ENTER and the frame loop keeps calling.
        for step in 0..6 {
            if step == 3 {
                banner = None; // leave_gameplay
            }
            if guard.take() {
                saves += 1;
                banner = Some(GameplayEnd {
                    lamp: ClearType::Failed,
                    started: Instant::now(),
                    audio_time: 0.0,
                });
            }
        }
        assert_eq!(saves, 1);
        // The banner stays skipped: no end after the skip brings it back.
        assert!(banner.is_none());
    }
}
