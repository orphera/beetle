use crate::boot_progress::{self, Stage};
use std::fs;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Instant;

use beetle_audio::AudioEngine;
use beetle_core::{
    sort_songs, BmsChart, ChartId, JudgeEngine, Lane, LnOption, LnRule, PlayMode, PlayOptions,
    ReplayData, ScoreRecord, ScoreStore, ScoreUpdate, SongGroups, SongMetadata, SongPlaces,
    SortMode, TableIndex, TimingModel,
};
use beetle_render::motion::{self, DETAIL_FADE_SECS, SELECT_EMPHASIS_SECS, SNAP_EPSILON};
use beetle_render::{strings, EightKForm, ImageBuffer, Rect, SelectMotion, ViewState};
use winit::window::Window;

use crate::config::{AppConfig, DisplayMode, GpuBackendSetting};
use crate::folders::{self, Folder, FolderPath, ListEntry};
use crate::input::KeyPreset;
use crate::scanner::{load_or_scan_songs, DEFAULT_SONGS_DIR};

pub const SCORES_FILE: &str = "scores.dat";
pub const REPLAYS_DIR: &str = "replays";
/// How far ahead of the audio clock BGM and auto-play key sounds are handed
/// to the mixer, which starts each on its exact frame. Longer than a frame at
/// the lowest frame rate, so the tick never has to catch up.
pub const SCHEDULE_AHEAD_SECONDS: f64 = 0.1;

/// The lowest alpha the detail panel restarts from on a selection change. A
/// held arrow key moves the highlight every ~33 ms; starting from 0 each time
/// would make the panel flicker.
const DETAIL_MIN: f32 = 0.55;

/// Alpha of the detail panel `elapsed` seconds after the highlight last moved
/// (`None` when it has not moved). It eases from `DETAIL_MIN` up to 1.0.
fn detail_alpha(elapsed: Option<f32>) -> f32 {
    elapsed.map_or(1.0, |e| {
        DETAIL_MIN
            + (1.0 - DETAIL_MIN) * motion::ease_out_quad(motion::span_progress(e, DETAIL_FADE_SECS))
    })
}

/// A play the input thread judges, and what it was last told.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaneSessionSync {
    pub id: u32,
    pub paused: bool,
    pub offset_ms: f64,
}

/// Application screens for boot, song select, loading, gameplay, results, key configuration, and settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppScreen {
    /// Reading the song library in the background (startup and F5 rescan).
    Boot,
    /// The title menu after a startup read (see `devtools::title_after_boot`).
    Title,
    SongSelect,
    Loading,
    Gameplay,
    Result,
    KeyConfig,
    /// The settings screen (F4): values that are set once.
    Settings,
}

pub struct AppState {
    pub window: Arc<Window>,
    /// Viewport, gameplay lane layout and judgement feedback.
    pub view: ViewState,
    pub audio_engine: Option<AudioEngine>,
    pub screen: AppScreen,
    pub songs: Vec<SongMetadata>,
    /// Which charts are one song, from the scan (`ScannedLibrary::groups`).
    pub song_groups: SongGroups,
    /// Every place of each song (`scanner::ScannedLibrary::places`).
    pub song_places: SongPlaces,
    /// Listed charts whose copy lacks key sounds (`ScannedLibrary::missing`).
    pub song_missing: beetle_core::SongMissing,
    /// The key sound set chosen for each song (`songs.dat`).
    pub sound_choices: crate::sound_sets::Choices,
    /// The folder the list shows (see `folders.rs`).
    pub folder_path: FolderPath,
    /// Free play or courses, picked on the title (B9).
    pub play_style: folders::PlayStyle,
    /// Library or console discs, switched on song select (B9).
    pub content_source: folders::ContentSource,
    /// Whether any library song comes from a disc (the source tab shows then).
    pub has_disc_songs: bool,
    /// The whole folder tree of the library, rebuilt with the list.
    pub folder_tree: Vec<Folder>,
    /// The rows of the current folder (folders or songs), rebuilt with the list.
    pub entries: Vec<ListEntry>,
    /// Highlighted row of `entries`.
    pub selected_entry: usize,
    /// First visible row of the song list (see `beetle_render::window_start`). Keys re-centre it; clicks and the wheel do not.
    pub list_scroll: usize,
    /// The list's first visible row as drawn: eased toward the window start
    /// `list_scroll` asks for (fractional rows, see `song_select_motion`).
    pub list_scroll_visual: f32,
    /// When the song select motion last stepped (the frame's real time base).
    pub motion_time: Instant,
    /// The selection the motion last drew: the highlighted row and its chart.
    pub motion_selection: Option<(usize, Option<ChartId>)>,
    /// When the highlighted row last changed; `None` once nothing is animating.
    pub selected_since: Option<Instant>,
    /// The chart each group shows when it is not the first one (saved in `config.dat`).
    pub chart_choice: crate::folders::ChartChoices,
    /// The song list filter (see `filters.rs`), saved in `config.dat`.
    pub filter: crate::filters::Filter,
    /// The filter row's keyboard focus: an index into the row's items (`None` = not focused).
    pub filter_focus: Option<usize>,
    /// The sort menu, while open: its highlighted option.
    pub sort_menu: Option<usize>,
    /// The key modes the library has songs in (the mode chips), rebuilt with the list.
    pub present_modes: Vec<beetle_core::PlayMode>,
    /// The levels the library has, ascending (the level steppers step through them).
    pub level_steps: Vec<u32>,
    /// The "N곡 찾음" count while a search or a filter is on; `None` otherwise.
    pub result_count: Option<usize>,
    pub search_query: String,
    /// IME composition text shown after the query; empty when none. Set only
    /// while the search box is open (see `ime.rs`).
    pub search_preedit: String,
    /// Whether the search box is open. Change it only through `ime::set_search_active`.
    pub is_search_active: bool,
    /// The caret rect last given to the OS as the IME candidate position.
    pub ime_caret_sent: Option<Rect>,
    /// Installed difficulty tables, matched to `songs`.
    pub tables: TableIndex,
    pub sort_mode: SortMode,
    /// The play options panel (per play) is open over song select.
    pub show_option_modal: bool,
    pub show_exit_modal: bool,
    /// The help overlay (?) over song select.
    pub show_help: bool,
    /// A file is dragged over the window (winit HoveredFile until it is dropped or cancelled).
    pub drop_hover: bool,
    pub should_exit_app: bool,
    /// Highlighted row of the play options panel.
    pub modal_row: usize,
    /// Highlighted row of the Settings screen.
    pub settings_row: usize,
    /// Scroll of the Settings page in device px, kept between frames so the
    /// page moves only when its selected row leaves the window.
    pub settings_scroll: f32,
    /// Keys from the raw input thread, stamped on arrival. `None` when it
    /// could not start; lane keys then come from winit's key events.
    pub raw_keys: Option<crate::raw_input::RawKeyboard>,
    /// Xbox-style pad for the menus (`xinput`); `None` without an XInput DLL.
    pub pad: Option<crate::xinput::XInputPad>,
    /// The play the input thread is judging (`lane_logic`), if any.
    pub lane_session: Option<LaneSessionSync>,
    /// Numbers the plays handed to the input thread.
    pub lane_session_seq: u32,
    /// The judge offset calibration (a sub-screen of Settings), while open.
    pub calibration: Option<crate::calibration::Session>,
    /// The screen Key Configuration returns to (song select, Settings or the title).
    pub key_config_return: AppScreen,
    /// The screen Settings returns to (song select or the title).
    pub settings_return: AppScreen,
    /// Highlighted entry of the title menu.
    pub title_row: usize,
    /// Whether the library read at startup leads to the title screen (see
    /// `devtools::title_after_boot`); otherwise it leads to song select.
    pub title_on_boot: bool,
    pub selected_key_idx: usize,
    pub score_store: ScoreStore,
    pub play_options: PlayOptions,
    pub is_auto_play: bool,
    pub is_replay_playback: bool,
    /// The arrangement a replay of an arranged chart opens the chart by.
    pub replay_arrange: Option<String>,
    /// The original chart and arrangement key of the arranged chart being
    /// played, for `arranged.dat` (`arranged_records`).
    pub active_arrange: Option<(ChartId, String)>,
    /// Which arranged chart each original chart and arrangement made.
    pub arranged_index: crate::arranged_records::ArrangedIndex,
    /// The arranged charts' records under the original charts' ids, for the
    /// arrangement key they were made for; cleared when a play is recorded.
    pub arranged_scores: Option<(String, ScoreStore)>,
    pub is_gameplay_paused: bool,
    /// Whether the mouse cursor is hidden over the window (`sync_cursor`).
    pub cursor_hidden: bool,
    pub pause_selected_option: usize,
    pub current_replay: Option<ReplayData>,
    pub playback_replay: Option<ReplayData>,
    pub playback_cursor: usize,
    pub start_measure: u32,
    /// The stage picture of each chart the app has loaded (shared with the other charts that show it).
    pub stage_image_cache: std::collections::HashMap<ChartId, crate::loader::StagePicture>,
    pub bga_bank: std::collections::HashMap<beetle_core::BmpId, ImageBuffer>,
    pub bga_cursor: usize,
    pub current_bga_bmp: Option<beetle_core::BmpId>,
    pub current_layer_bmp: Option<beetle_core::BmpId>,
    pub poor_bga_bmp: Option<beetle_core::BmpId>,
    pub poor_until_time: f64,
    pub active_bga_image: Option<ImageBuffer>,
    pub video_players: std::collections::HashMap<beetle_core::BmpId, beetle_render::BgaVideoPlayer>,
    pub video_start_times: std::collections::HashMap<beetle_core::BmpId, f64>,
    pub active_chart: Option<BmsChart>,
    pub active_timing: Option<TimingModel>,
    pub active_chart_id: ChartId,
    /// The loaded entry's `SongMetadata::picture_key`: its stage art and BGA
    /// fallback are kept under it (a disc's copy has that disc's art).
    pub active_picture_key: ChartId,
    /// The long note rule the loaded chart is played under; `None` when it has no long notes.
    pub active_ln: Option<LnRule>,
    /// The loaded chart asked for HCN, which is played as CN.
    pub active_hcn: bool,
    pub active_judge: Option<JudgeEngine>,
    /// The play's first note to hit, in audio seconds, fixed when the play
    /// starts (after a practice fast-forward); `None` when there is none.
    pub first_note_time: Option<f64>,
    pub song_end_time: f64,
    /// Which of the chart's bests the last play beat.
    pub score_update: ScoreUpdate,
    pub previous_best: Option<ScoreRecord>,
    /// Key layout per key mode (5K / 7K / 9K / 10K / 14K).
    pub key_bindings: crate::input::KeyBindings,
    /// Key Config is waiting for a key press (to set or add).
    pub rebinding: Option<beetle_render::Rebind>,
    /// Key mode whose layout Key Config is editing.
    pub key_config_edit_mode: PlayMode,
    /// Lane keys held during gameplay. A lane can have several keys; it is
    /// released only when the last of them is.
    pub held_keys: Vec<(crate::input::Source, Lane)>,
    pub master_volume: f32,
    /// Chart BGM, player key sounds and UI sounds, each on top of the master.
    pub bgm_volume: f32,
    pub key_volume: f32,
    pub sfx_volume: f32,
    /// Where the notes are drawn, in ms. Drawing only: judgement never reads it.
    pub visual_offset_ms: f64,
    pub reduce_flashes: bool,
    /// Which BPM the green number holds at (play option).
    pub speed_anchor: beetle_core::SpeedAnchor,
    /// The BPM the current play scrolls at (from `speed_anchor`), set when it starts.
    pub scroll_bpm: f64,
    /// Reduce Motion: plain fades, frozen backdrops, snapping list scroll and
    /// no result shake. Read each frame by the presenter and the song select motion.
    pub reduce_motion: bool,
    /// Choosing an edition applies to the source's other songs too.
    pub edition_same_source: bool,
    /// The keyboard arrangement option (B29, `arrange`).
    pub arrange: crate::arrange::ArrangeSetting,
    /// High-contrast notes in gameplay.
    pub high_contrast: bool,
    /// The language chosen in Settings, saved with the config (`None` = not chosen yet).
    pub language: Option<strings::Lang>,
    /// The controller axis that is a turntable (kept as the config has it).
    pub turntable_axis: Option<u8>,
    /// The audio output device by name (`None` = the system default).
    pub audio_device: Option<String>,
    pub display_mode: DisplayMode,
    pub gpu_backend: GpuBackendSetting,
    pub target_fps: u32,
    pub track_bga: crate::config::TrackBgaSetting,
    pub bga_enabled: bool,
    pub key_hint: crate::config::KeyHintSetting,
    /// A value changed during play ("500 ms"), with the audio time it
    /// appeared at. Drawn over the lane for a second.
    pub gameplay_readout: Option<(String, f64)>,
    /// Set once the song is over: the end banner is showing and the play has
    /// been saved (see `gameplay::finish_gameplay`).
    pub gameplay_end: Option<crate::gameplay::GameplayEnd>,
    /// Whether this play has ended yet: it is saved once (see `PlayEndGuard`).
    pub play_end: crate::gameplay::PlayEndGuard,
    /// The gauge over the current play, for the result screen's trend graph.
    /// Reserved at song start and sampled in `tick_gameplay`.
    pub gauge_trend: beetle_core::GaugeTrend,
    pub is_alt_pressed: bool,
    pub bgm_cursor: usize,
    /// Auto-play key sounds due up to this time are already scheduled.
    pub autoplay_sound_until: f64,
    /// The song library being read on a worker thread (`AppScreen::Boot`).
    pub library_receiver: Option<Receiver<LibraryLoad>>,
    pub library_job: LibraryJob,
    /// The screen the last rescan was started from; the rescan goes back to it
    /// when it is a menu (see `rescan_return_screen`).
    pub rescan_return: AppScreen,
    /// The uninstalled-packages notice of the last load, shown the next time
    /// song select is entered (see `sync_screen_entry`).
    pub pending_uninstalled_toast: Option<String>,
    pub library_started_at: Instant,
    pub loading_song: Option<SongMetadata>,
    pub loading_receiver: Option<crate::loader::SongLoadReceiver>,
    /// The metadata of an arranged GFDM chart being loaded, made from its
    /// bytes; the play starts once it is in `loading_song` (`arrange`).
    pub loading_meta: Option<std::sync::mpsc::Receiver<Option<SongMetadata>>>,
    pub loading_spinner_frame: usize,
    /// When the current song load started (drives the loading animation).
    pub loading_started_at: Instant,
    pub loading_anim_time: Instant,
    /// The play lane the rest of the load shows on, once the card is over.
    pub loading_lane: Option<crate::gameplay::LoadingLane>,
    /// The course being played, from its first song to its result.
    pub course: Option<crate::course_play::ActiveCourse>,
    /// Best results per course (`courses.dat`).
    pub course_records: beetle_core::CourseRecords,
    /// The course rows of `entries` as drawn (`course_play::views`).
    pub course_views: Vec<Option<beetle_render::CourseView>>,
    /// The course variant ("SP HYPER") the player last picked with the
    /// arrows; course rows that have it show it.
    pub course_variant: Option<String>,
    /// A finished load waiting for the lane to have shown (`lane_ready_to_play`).
    pub loaded_song: Option<crate::loader::LoadedSongData>,
    pub result_entered_at: Instant,
    /// The reveal was skipped (a key or a click): the final state from now on.
    pub result_reveal_skipped: bool,
    /// Which of the reveal's sounds have played (see `result_reveal`).
    pub result_sounds: crate::result_reveal::RevealSounds,
    pub last_render_time: Instant,
    pub cursor_settle_time: Instant,
    pub stage_image_receiver: Option<Receiver<crate::loader::StageLoad>>,
    /// The charts whose pictures the running stage image loader sends.
    pub stage_image_loading: Vec<ChartId>,
    /// Jacket thumbnails for the song select list (see `thumbs`).
    pub thumbs: crate::thumbs::ThumbLoader,
    /// Disc word pictures by chart (`words`), read from `.cache/names` on the first
    /// frame; `None` until then.
    pub disc_names: Option<
        std::collections::HashMap<beetle_core::ChartId, std::sync::Arc<source_api::SongNames>>,
    >,
    /// The song count `disc_names` was read for: a scan that changes the list reads them again.
    pub disc_names_songs: usize,
    /// Some visible row is still waiting for its jacket: the loop keeps redrawing.
    pub jacket_busy: bool,
    /// Song-select audio preview (`#PREVIEW`).
    pub preview: crate::preview::Preview,
    /// Menu sound effects (see `menu_audio.rs`); silent while closed.
    pub menu_audio: crate::menu_audio::MenuAudio,
    /// Canvas UI + song textures.
    pub gpu_ui: crate::gpu_ui::GpuUi,
    /// Env-driven screenshot hook (see devtools.rs); `None` normally.
    pub capture: Option<crate::devtools::Capture>,
    /// Screenshot path to write from the next presented Canvas-UI frame.
    pub pending_screenshot: Option<String>,
    /// The current screen and when it was entered (fade-in, see `transition.rs`).
    pub screen_entry: crate::transition::ScreenEntry,
    /// The toast showing over the menus, if any.
    pub toast: Option<crate::transition::Toast>,
    /// An animation ended since the last frame: draw one final frame so the
    /// overlays clear, then go back to sleeping.
    pub anim_tail: bool,
    /// When the menu backdrop next redraws (its own cadence, not the pad's).
    pub ambient_frame_at: Instant,
    /// The renderer (ADR-026). `gpu_backend` changes apply on restart.
    pub d3d11: beetle_render::D3d11Backend,
    /// `gpu_backend` as it was when `d3d11` was created.
    pub gpu_backend_at_start: GpuBackendSetting,
    /// Cursor position in physical pixels; `None` outside the window.
    pub cursor: Option<(f32, f32)>,
    /// Wheel notches not yet applied (precise wheels report fractions).
    pub wheel_carry: f32,
    /// The mtime of `songs/` and `packages/registry.json` the last time the
    /// library was read. Compared on focus regain so a song manager or
    /// Explorer session triggers a rescan without a key press.
    pub last_library_mtime: Option<std::time::SystemTime>,
    /// Songs dropped on the window being added (see `install.rs`).
    pub installs: crate::install::Installs,
    /// Getting a table entry the library lacks (N3).
    pub fetches: crate::fetch_missing::Fetches,
    /// The folder picker is open; it answers with the folder to link, or `None`.
    pub folder_pick: Option<std::sync::mpsc::Receiver<Option<std::path::PathBuf>>>,
    /// The Song Folders list (Settings) is open.
    pub song_folders: Option<crate::song_folders::FolderList>,
    /// How many folders `library.dat` links, as of the last library read.
    pub linked_folders: usize,
    /// Paths later launches of the game handed to this one (`single_instance.rs`).
    pub handoff: Option<std::sync::mpsc::Receiver<std::path::PathBuf>>,
    /// `.bmsp` files open with this executable (Settings, `file_assoc.rs`).
    pub file_assoc: bool,
    /// The song menu (song select) is open.
    pub song_menu: Option<crate::song_menu::SongMenu>,
    /// How many charts `hidden.dat` hides, as of the last library read.
    pub hidden_songs: usize,
}

impl AppState {
    /// The first visible row the list should settle on: `list_scroll` moved
    /// only as far as needed to show the highlight.
    fn list_window_target(&self) -> f32 {
        let rows = beetle_render::visible_rows(&self.view.ui);
        beetle_render::window_start(
            self.list_scroll,
            self.selected_entry,
            self.entries.len(),
            rows,
        ) as f32
    }

    /// The song select motion for the frame drawn at `now`: steps the list's
    /// scroll by the real time since the last step, and restarts the row
    /// indent and the detail fade when the highlight moves.
    pub fn song_select_motion(&mut self, now: Instant) -> SelectMotion {
        let target = self.list_window_target();
        let dt = now
            .saturating_duration_since(self.motion_time)
            .as_secs_f32();
        self.motion_time = now;
        let selection = (
            self.selected_entry,
            self.current_selected_song().map(|s| s.id),
        );
        match self.motion_selection {
            // The first frame shows the list where it is, without easing in.
            None => self.list_scroll_visual = target,
            Some(seen) if seen != selection => self.selected_since = Some(now),
            Some(_) => {}
        }
        self.motion_selection = Some(selection);
        // Reduce Motion: the list snaps to its target and the row indent does not animate.
        self.list_scroll_visual = if self.reduce_motion {
            target
        } else {
            motion::list_scroll_step(self.list_scroll_visual, target, dt)
        };

        let since = self
            .selected_since
            .map(|t| now.saturating_duration_since(t).as_secs_f32());
        SelectMotion {
            scroll: self.list_scroll_visual,
            emphasis: since.map_or(1.0, |e| {
                if self.reduce_motion {
                    1.0
                } else {
                    motion::ease_out_cubic(motion::span_progress(e, SELECT_EMPHASIS_SECS))
                }
            }),
            detail: detail_alpha(since),
        }
    }

    /// Whether the song select motion is still moving at `now`, so frames
    /// keep coming until it settles.
    pub fn song_select_motion_active(&self, now: Instant) -> bool {
        if self.screen != AppScreen::SongSelect {
            return false;
        }
        if (self.list_scroll_visual - self.list_window_target()).abs() > SNAP_EPSILON {
            return true;
        }
        let span = SELECT_EMPHASIS_SECS.max(DETAIL_FADE_SECS);
        self.selected_since
            .is_some_and(|t| now.saturating_duration_since(t).as_secs_f32() < span)
    }

    /// Switches every string to `lang` at once: the Settings row, the window
    /// title and the next frame all use it.
    pub fn set_language(&mut self, lang: strings::Lang) {
        self.language = Some(lang);
        strings::set_lang(lang);
        self.window.set_title(strings::WINDOW_TITLE());
        self.window.request_redraw();
    }

    pub fn apply_display_mode(&mut self) {
        match self.display_mode {
            DisplayMode::Windowed => {
                self.window.set_fullscreen(None);
                let avail = self.available_resolutions();
                let size = self.window.inner_size();
                if !avail
                    .iter()
                    .any(|&(w, h, _)| w == size.width && h == size.height)
                {
                    if let Some(&(w, h, _)) = avail.first() {
                        let _ = self
                            .window
                            .request_inner_size(winit::dpi::PhysicalSize::new(w, h));
                        self.view.resize(w, h);
                    }
                }
            }
            DisplayMode::Borderless => {
                self.window
                    .set_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
            }
            DisplayMode::ExclusiveFullscreen => {
                let fullscreen = if let Some(monitor) = self.window.current_monitor() {
                    if let Some(video_mode) = monitor
                        .video_modes()
                        .max_by_key(|m| m.refresh_rate_millihertz())
                    {
                        Some(winit::window::Fullscreen::Exclusive(video_mode))
                    } else {
                        Some(winit::window::Fullscreen::Borderless(None))
                    }
                } else {
                    Some(winit::window::Fullscreen::Borderless(None))
                };
                self.window.set_fullscreen(fullscreen);
            }
        }
    }

    pub fn available_resolutions(&self) -> Vec<(u32, u32, &'static str)> {
        let (mon_w, mon_h) = self
            .window
            .current_monitor()
            .or_else(|| self.window.primary_monitor())
            .map(|m| (m.size().width, m.size().height))
            .unwrap_or((1920, 1080));

        let is_fullscreen_or_borderless = self.display_mode != DisplayMode::Windowed;

        let list: Vec<_> = crate::config::RESOLUTION_PRESETS
            .iter()
            .copied()
            .filter(|&(w, h, _)| {
                // Must not exceed current monitor dimensions
                if w > mon_w || h > mon_h {
                    return false;
                }
                // If not fullscreen/borderless (i.e. Windowed mode), only allow 16:9
                if !is_fullscreen_or_borderless && (w * 9 != h * 16) {
                    return false;
                }
                true
            })
            .collect();

        if list.is_empty() {
            vec![(1280, 720, "1280x720 (16:9 HD)")]
        } else {
            list
        }
    }

    pub fn current_resolution_label(&self) -> &'static str {
        let size = self.window.inner_size();
        let avail = self.available_resolutions();
        for &(w, h, label) in &avail {
            if size.width == w && size.height == h {
                return label;
            }
        }
        strings::RESOLUTION_CUSTOM()
    }

    pub fn cycle_resolution(&mut self, forward: bool) {
        let size = self.window.inner_size();
        let avail = self.available_resolutions();
        if avail.is_empty() {
            return;
        }

        let cur_idx = avail
            .iter()
            .position(|&(w, h, _)| w == size.width && h == size.height);

        let next_idx = match cur_idx {
            Some(idx) => {
                if forward {
                    (idx + 1) % avail.len()
                } else if idx == 0 {
                    avail.len() - 1
                } else {
                    idx - 1
                }
            }
            None => 0,
        };

        let (target_w, target_h, _) = avail[next_idx];
        let _ = self
            .window
            .request_inner_size(winit::dpi::PhysicalSize::new(target_w, target_h));
        self.view.resize(target_w, target_h);
        beetle_render::GpuBackend::resize(&mut self.d3d11, target_w, target_h);
    }

    /// Sets the renderer's scroll speed from the green number and the lane
    /// cover. Call after either changes; the green number itself is kept, so
    /// a new cover keeps the time a note is visible.
    /// The frame shows the play lane: Gameplay, or the end of a load (the
    /// load goes on on the lane once the card is over).
    pub fn on_play_lane(&self) -> bool {
        self.screen == AppScreen::Gameplay
            || (self.screen == AppScreen::Loading && self.loading_lane.is_some())
    }

    pub fn sync_hi_speed(&mut self) {
        self.view.skin.hi_speed = beetle_render::green_ms_to_px_per_sec(
            self.play_options.green_ms as f32,
            self.view.skin.lane_cover_ratio,
        );
    }

    /// The menu sound stream's level: the master times the UI sound bus.
    pub fn sfx_level(&self) -> f32 {
        self.master_volume * self.sfx_volume
    }

    /// The song preview's level: the master times the BGM bus.
    pub fn bgm_level(&self) -> f32 {
        self.master_volume * self.bgm_volume
    }

    pub fn save_config(&self) {
        let size = self.window.inner_size();
        let app_config = AppConfig {
            play_options: self.play_options.clone(),
            lane_cover_ratio: self.view.skin.lane_cover_ratio,
            field_position: self.view.skin.field_position,
            scratch_sides: self.view.skin.scratch_sides,
            eight_k_form: self.view.skin.eight_k_form,
            sort_mode: self.sort_mode,
            folder_path: self.folder_path.clone(),
            chart_choices: self.chart_choice.clone(),
            filter: self.filter.clone(),
            key_layouts: self.key_bindings.to_saved().map(Some),
            legacy_key_layout: None,
            master_volume: self.master_volume,
            bgm_volume: self.bgm_volume,
            key_volume: self.key_volume,
            sfx_volume: self.sfx_volume,
            visual_offset_ms: self.visual_offset_ms,
            note_size: self.view.skin.note_size,
            judge_position: self.view.skin.judge_position,
            reduce_flashes: self.reduce_flashes,
            speed_anchor: self.speed_anchor,
            reduce_motion: self.reduce_motion,
            edition_same_source: self.edition_same_source,
            arrange: self.arrange,
            high_contrast_notes: self.high_contrast,
            ui_scale: self.view.ui_scale,
            display_mode: self.display_mode,
            language: self.language,
            turntable_axis: self.turntable_axis,
            audio_device: self.audio_device.clone(),
            gpu_backend: self.gpu_backend,
            window_width: size.width.max(640),
            window_height: size.height.max(480),
            target_fps: self.target_fps,
            track_bga: self.track_bga,
            bga_enabled: self.bga_enabled,
            key_hint: self.key_hint,
        };
        app_config.save();
    }

    /// Takes the song library from the worker once it is done. The screen
    /// leaves `Boot` for song select; any other screen (a song launched from the
    /// command line meanwhile) stays as it is. Call every loop iteration.
    pub fn poll_library(&mut self) {
        let Some(rx) = &self.library_receiver else {
            return;
        };
        let load = match rx.try_recv() {
            Ok(load) => load,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            // The worker died; carry on with an empty library.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => LibraryLoad::default(),
        };
        self.library_receiver = None;
        self.songs = load.songs;
        self.song_groups = load.groups;
        if self.sound_choices.assign(&self.song_groups) {
            let _ = self.sound_choices.save();
        }
        self.song_places = load.places;
        self.song_missing = load.missing;
        // The scan may have written new names files: read them again, and
        // drop the word pictures already in the atlas.
        self.disc_names = None;
        self.gpu_ui.ui.menu().words.clear();
        self.hidden_songs = crate::song_menu::drop_hidden(&mut self.songs);
        self.tables = load.tables;
        match (self.library_job, load.score_store) {
            (LibraryJob::Startup, Some(store)) => self.score_store = store,
            (LibraryJob::Startup, None) => {}
            (LibraryJob::Rescan, _) => {
                migrate_chart_keys(&self.songs, &mut self.score_store);
                sort_songs(
                    &mut self.songs,
                    self.sort_mode,
                    &self.score_store,
                    LnOption::Cn,
                );
            }
        }
        self.recompute_entries();
        self.linked_folders = bms_package_manager::library::load_library().paths().len();
        if let Some(list) = &mut self.song_folders {
            list.reload();
        }
        let install_summary = self.installs.summary.take();
        match install_summary {
            Some(_) if load.change_failed => {
                crate::transition::show_toast(
                    self,
                    beetle_render::ToastKind::Error,
                    strings::TOAST_SONG_CHANGE_FAILED(),
                );
            }
            // Songs just added: their summary stands for the rescan's toast.
            Some(summary) if self.library_job == LibraryJob::Rescan => {
                crate::install::focus_new_song(self, &summary.focus);
                crate::install::show_summary(self, summary);
            }
            _ if self.library_job == LibraryJob::Rescan => {
                let count = self.songs.len().to_string();
                crate::transition::show_toast(
                    self,
                    beetle_render::ToastKind::Success,
                    strings::fill(strings::TOAST_RESCAN_DONE(), &[&count]),
                );
            }
            _ => {}
        }
        self.cursor_settle_time = Instant::now();
        if self.screen == AppScreen::Boot {
            let after_boot = match self.library_job {
                LibraryJob::Startup if self.title_on_boot => AppScreen::Title,
                LibraryJob::Startup => AppScreen::SongSelect,
                LibraryJob::Rescan => rescan_return_screen(self.rescan_return),
            };
            self.screen = crate::devtools::start_screen().unwrap_or(after_boot);
            self.key_config_edit_mode = self.key_config_mode();
            if self.screen == AppScreen::SongSelect {
                if let Some(source) = crate::devtools::start_source() {
                    self.content_source = source;
                    if let Some(path) = crate::devtools::start_folder() {
                        self.folder_path = path;
                    }
                    self.recompute_entries();
                }
                if let Some(row) = crate::devtools::start_settings_row() {
                    self.selected_entry = row.min(self.entries.len().saturating_sub(1));
                }
                if let Some(delete) = crate::devtools::song_menu_requested() {
                    crate::song_menu::dev_open(self, delete);
                }
                if let Some(source) = crate::devtools::start_courses() {
                    self.play_style = folders::PlayStyle::Course;
                    self.content_source = source;
                    // The start folder did not exist in free play and was dropped.
                    if let Some(path) = crate::devtools::start_folder() {
                        self.folder_path = path;
                    }
                    self.recompute_entries();
                }
                if let Some((table, course)) = crate::devtools::course_requested() {
                    if let Some(def) =
                        crate::course_play::course_of(&self.tables, table, course).cloned()
                    {
                        crate::course_play::start(self, def);
                    }
                }
            }
            if self.screen == AppScreen::Settings {
                if let Some(row) = crate::devtools::start_settings_row() {
                    self.settings_row = row.min(crate::options_table::settings_options().len() - 1);
                }
                if crate::devtools::folders_requested() {
                    crate::song_folders::open(self);
                }
            }
        }
        // Kept until song select is entered, so a boot to the title still shows it.
        // A load with nothing to report keeps an earlier notice not yet shown.
        if let Some(text) = uninstalled_toast_text(&load.uninstalled) {
            self.pending_uninstalled_toast = Some(text);
        }
        // Remember the folders' mtime (after the read, so the cache write it may
        // have made is part of it) so focus-regain knows whether a rescan is needed.
        self.last_library_mtime = Some(crate::handlers::song_select::library_mtime());
        self.window.request_redraw();
    }

    /// Re-reads the song folders and tables on a worker (F5 or focus regain).
    /// Shows the Boot screen meanwhile; the read returns to the current menu.
    pub fn start_rescan(&mut self) {
        self.start_rescan_after(None);
    }

    /// [`start_rescan`](Self::start_rescan) that first runs `job` on the
    /// worker (a change to the library too slow for a frame, INV-5). When
    /// the job fails, the rescan's toast says so instead of the summary.
    pub fn start_rescan_after(&mut self, job: Option<LibraryChange>) {
        if self.screen != AppScreen::Boot {
            self.rescan_return = self.screen;
        }
        self.stage_image_cache.clear();
        crate::loader::forget_stage_pictures();
        self.stage_image_receiver = None;
        self.stage_image_loading.clear();
        self.thumbs.reset();
        self.gpu_ui.ui.menu().jackets.clear();
        self.library_job = LibraryJob::Rescan;
        self.library_started_at = Instant::now();
        self.library_receiver = Some(spawn_library_rescan(job));
        self.screen = AppScreen::Boot;
        self.window.request_redraw();
    }

    /// Reads what just came in (new packages, and the folder `dir` when
    /// given) into the library on a worker, without the Boot screen or
    /// walking the song folders (N3a).
    /// Falls back to a full read when the caches cannot take it.
    pub fn start_add_new(&mut self, dir: Option<std::path::PathBuf>) {
        if self.library_receiver.is_some() {
            return self.start_rescan();
        }
        self.library_job = LibraryJob::Rescan;
        self.library_started_at = Instant::now();
        self.library_receiver = Some(spawn_add_new(dir));
        self.window.request_redraw();
    }

    /// How many key sounds chart `id` lacks with nowhere to borrow them from:
    /// its copy misses them and its song has no other place (N4, 본체 필요).
    /// `None` when it plays whole, or another place of its song may fill in.
    pub fn needs_body(&self, id: beetle_core::ChartId) -> Option<u32> {
        needs_body(&self.song_missing, &self.song_groups, &self.song_places, id)
    }

    /// The player's long note setting: it decides which rule's records the song
    /// list shows and which rule a play is judged under.
    pub fn ln_option(&self) -> LnOption {
        self.play_options.ln
    }

    /// The rules a play of `song` is judged under, and so the note count and
    /// the max EX every screen shows for it: a replay keeps the rule it was
    /// played with, anything else gets the chart's `#LNMODE` and the setting.
    pub fn play_ruleset(&self, song: &SongMetadata) -> beetle_core::Ruleset {
        use beetle_core::{LnRule, Ruleset};
        match self
            .playback_replay
            .as_ref()
            .filter(|_| self.is_replay_playback)
        {
            Some(replay) => match replay.ln {
                Some(LnRule::Ln) => Ruleset::LN,
                _ => Ruleset::CN,
            },
            None => crate::course_play::ruleset(self)
                .unwrap_or_else(|| Ruleset::resolve(song.ln_mode, self.ln_option())),
        }
    }

    /// Sorts and filters the song list again (the records it orders by depend on
    /// the long note setting), keeping the highlighted song highlighted.
    pub fn resort_songs(&mut self) {
        let keep = self.current_selected_song().map(|s| s.id);
        let ln_option = self.ln_option();
        sort_songs(
            &mut self.songs,
            self.sort_mode,
            &self.score_store,
            ln_option,
        );
        self.recompute_entries();
        if let Some(id) = keep {
            if let Some(pos) = folders::row_showing(&self.entries, &self.songs, id) {
                self.selected_entry = pos;
            }
        }
    }

    /// Rebuilds the folder tree and the rows of the current folder. A saved
    /// folder that no longer exists falls back to its nearest existing parent.
    /// Where `song`'s key sounds come from besides its own place.
    pub fn sound_plan(&self, song: &SongMetadata) -> crate::loader::SoundPlaces {
        crate::sound_sets::plan(
            &self.song_groups,
            &self.song_places,
            &self.sound_choices,
            song,
        )
    }

    pub fn recompute_entries(&mut self) {
        let ln_option = self.ln_option();
        self.present_modes = folders::present_modes(&self.songs);
        self.has_disc_songs = self.songs.iter().any(folders::is_disc_song);
        if !self.has_disc_songs {
            self.content_source = folders::ContentSource::Library;
        }
        self.level_steps = crate::filters::level_steps(&self.songs);
        let mut pass =
            crate::filters::pass_mask(&self.songs, &self.score_store, ln_option, &self.filter);
        // Only the current source's songs pass, so a search from a branch (or
        // the root) looks in the library or the discs, not both.
        let want_disc = self.content_source == folders::ContentSource::Disc;
        for (p, song) in pass.iter_mut().zip(&self.songs) {
            *p &= folders::is_disc_song(song) == want_disc;
        }
        self.folder_tree = folders::build_tree_with_missing(
            &self.songs,
            &self.score_store,
            &self.tables,
            ln_option,
            &pass,
            self.play_style,
            self.content_source,
            self.filter.include_missing,
        );
        self.folder_path = folders::normalize(&self.folder_tree, &self.folder_path);
        let keys = folders::group_keys(&self.songs, &self.song_groups);
        self.entries = folders::entries_for(
            &self.folder_tree,
            &self.folder_path,
            &self.songs,
            &keys,
            &self.search_query,
            &self.chart_choice,
            &pass,
        );
        // A search also finds the table entries the library lacks, after the
        // songs, when 없는 곡 포함 lists them.
        self.entries.extend(folders::search_missing(
            &self.folder_tree,
            &self.folder_path,
            &self.tables,
            &self.search_query,
        ));
        self.result_count =
            // A folder of courses only has no songs to count.
            (!folders::holds_no_songs(&self.folder_tree, &self.folder_path)
                && (!self.search_query.trim().is_empty() || self.filter.is_active()))
            .then(|| {
                folders::result_count(
                    &self.folder_tree,
                    &self.folder_path,
                    &self.songs,
                    &self.search_query,
                    &pass,
                )
            });

        if self.entries.is_empty() {
            self.selected_entry = 0;
        } else if self.selected_entry >= self.entries.len() {
            self.selected_entry = self.entries.len() - 1;
        }
        // The list's contents changed, so the list snaps to its new target
        // rather than easing there from the old rows' scroll position.
        self.motion_selection = None;
        if let Some(want) = &self.course_variant {
            crate::course_play::apply_variant(&mut self.entries, &self.tables, want);
        }
        self.refresh_course_views();
    }

    /// Rebuilds the course rows after the list or the course records change.
    pub fn refresh_course_views(&mut self) {
        self.course_views = crate::course_play::views(
            &self.entries,
            &self.tables,
            &self.songs,
            &self.course_records,
        );
    }

    /// The song under the highlight: a group's selected chart. `None` when a folder row is highlighted.
    pub fn current_selected_song(&self) -> Option<&SongMetadata> {
        let i = self.entries.get(self.selected_entry)?.song()?;
        self.songs.get(i)
    }

    /// The highlighted row's charts whose stage pictures are not loaded yet:
    /// the one it shows first, then a group's others.
    pub fn selected_row_songs(&self) -> Vec<SongMetadata> {
        let Some(entry) = self.entries.get(self.selected_entry) else {
            return Vec::new();
        };
        let others = match entry {
            folders::ListEntry::Group { charts, .. } => charts.as_slice(),
            _ => &[],
        };
        entry
            .song()
            .into_iter()
            .chain(others.iter().copied())
            .filter_map(|i| self.songs.get(i))
            .filter(|s| !self.stage_image_cache.contains_key(&s.picture_key()))
            .fold(Vec::new(), |mut out: Vec<SongMetadata>, s| {
                if !out.iter().any(|o| o.picture_key() == s.picture_key()) {
                    out.push(s.clone());
                }
                out
            })
    }

    /// Keeps the 8K arrangement in step with the 8K key preset: the trigger
    /// preset means the trigger form, the straight-row preset the straight
    /// row; custom bindings keep whatever form is set.
    pub fn sync_eight_k_form(&mut self) {
        let form = match self.key_bindings.get(PlayMode::Keys8).preset {
            KeyPreset::Ue8K => EightKForm::Inline,
            KeyPreset::Ue8KTriggers => EightKForm::Triggers,
            _ => return,
        };
        self.view.skin.set_eight_k_form(form);
    }

    /// Key mode to configure by default: the loaded chart's if there is one,
    /// otherwise the highlighted song's. Key Config opens on this mode.
    pub fn key_config_mode(&self) -> PlayMode {
        if let Some(chart) = &self.active_chart {
            chart.detect_play_mode()
        } else {
            self.current_selected_song()
                .map(|s| s.play_mode)
                .unwrap_or_default()
        }
    }

    /// Schedules BGM notes up to `SCHEDULE_AHEAD_SECONDS` past `audio_time`
    /// and advances BGA timeline events up to `audio_time`.
    pub fn advance_gameplay_timelines(&mut self, audio_time: f64) {
        let (Some(chart), Some(timing)) = (&self.active_chart, &self.active_timing) else {
            return;
        };

        // 1. Schedule BGM notes on their frames
        while self.bgm_cursor < chart.bgm_notes.len() {
            let (m, f, wav_id) = chart.bgm_notes[self.bgm_cursor];
            let target_t = timing.beat_to_time_seconds(m, f);
            if audio_time + SCHEDULE_AHEAD_SECONDS >= target_t {
                if let Some(audio) = &mut self.audio_engine {
                    let _ = audio.play_at(wav_id, target_t);
                }
                self.bgm_cursor += 1;
            } else {
                break;
            }
        }

        // 2. Advance BGA timeline events
        while self.bga_cursor < chart.bga_events.len() {
            let ev = &chart.bga_events[self.bga_cursor];
            let target_t = timing.beat_to_time_seconds(ev.measure, ev.fraction);
            if audio_time >= target_t {
                match ev.channel {
                    beetle_core::BgaChannel::Base => {
                        self.current_bga_bmp = Some(ev.bmp_id);
                        if self.video_players.contains_key(&ev.bmp_id) {
                            self.video_start_times.entry(ev.bmp_id).or_insert(target_t);
                        }
                    }
                    beetle_core::BgaChannel::Poor => {
                        self.poor_bga_bmp = Some(ev.bmp_id);
                    }
                    beetle_core::BgaChannel::Layer => {
                        self.current_layer_bmp = Some(ev.bmp_id);
                        if self.video_players.contains_key(&ev.bmp_id) {
                            self.video_start_times.entry(ev.bmp_id).or_insert(target_t);
                        }
                    }
                }
                self.bga_cursor += 1;
            } else {
                break;
            }
        }
    }

    /// Whether the chart's BGA can be seen: the BGA option is on and the track
    /// BGA is above 0%. When not, nothing is looked up, uploaded or advanced.
    /// The track BGA cannot change during a play, so a play's loader and its
    /// per-frame checks agree.
    pub fn bga_visible(&self) -> bool {
        self.bga_enabled && self.track_bga.opacity() > 0.0
    }

    /// Advances video playback if a video BGA is active.
    pub fn update_video_bga(&mut self, audio_time: f64) {
        if !self.bga_visible() {
            return;
        }
        if let Some(base_id) = self.current_bga_bmp {
            if let Some(player) = self.video_players.get_mut(&base_id) {
                let start_t = self.video_start_times.get(&base_id).copied().unwrap_or(0.0);
                let video_time = (audio_time - start_t).max(0.0);
                let _ = player.update(video_time);
            }
        }
        if let Some(layer_id) = self.current_layer_bmp {
            if let Some(player) = self.video_players.get_mut(&layer_id) {
                let start_t = self
                    .video_start_times
                    .get(&layer_id)
                    .copied()
                    .unwrap_or(0.0);
                let video_time = (audio_time - start_t).max(0.0);
                let _ = player.update(video_time);
            }
        }
    }
}

/// Which BGA bitmap to show: the POOR image while the miss penalty lasts,
/// else the current BGA; `None` means fall back to the stage image.
/// `available(id)` says whether that BMP has something to draw (a decoded
/// bitmap or a video frame).
pub fn resolve_bga_id(
    poor_until_time: f64,
    poor_bga_bmp: Option<beetle_core::BmpId>,
    current_bga_bmp: Option<beetle_core::BmpId>,
    available: impl Fn(beetle_core::BmpId) -> bool,
    audio_time: f64,
) -> Option<beetle_core::BmpId> {
    let poor = poor_bga_bmp.filter(|_| audio_time < poor_until_time);
    poor.into_iter()
        .chain(current_bga_bmp)
        .find(|&id| available(id))
}

impl AppState {
    /// The chart whose record and replay the song list shows for `song`, and
    /// the arrangement it was made by: with the arrangement on, the arranged
    /// chart, `None` when it was never played.
    pub fn shown_chart(
        &self,
        song: &SongMetadata,
    ) -> Option<(ChartId, Option<LnRule>, Option<String>)> {
        let option = self.ln_option();
        if self.arrange.target(song).is_none() {
            return Some((song.id, song.score_rule(option), None));
        }
        let key = self.arrange.effective().key();
        let a = self.arranged_index.get(song.id, &key)?;
        Some((a.id, a.rule(song, option), Some(key)))
    }

    /// Makes the arranged charts' records for the arrangement the option
    /// has now, when the key or the records changed; the song list shows
    /// them in place of `score_store` while the option is on.
    pub fn refresh_shown_scores(&mut self) {
        if !self.arrange.on {
            return;
        }
        let key = self.arrange.effective().key();
        if self.arranged_scores.as_ref().is_none_or(|(k, _)| *k != key) {
            let view = self.arranged_index.records(&key, &self.score_store);
            self.arranged_scores = Some((key, view));
        }
    }
}

/// Where a chart's replay is kept.
/// A chart with long notes has a replay for each long note rule.
pub fn replay_path(id: ChartId, ln: Option<LnRule>) -> String {
    match ln {
        None => format!("{}/{}.rep", REPLAYS_DIR, id.short()),
        Some(rule) => format!(
            "{}/{}-{}.rep",
            REPLAYS_DIR,
            id.short(),
            rule.as_str().to_lowercase()
        ),
    }
}

/// Writes the score file. The first save over a file in a text format of
/// earlier builds keeps a copy of it, and the write goes through a temporary
/// file so an interrupted save cannot leave a half-written `scores.dat`.
pub fn save_scores(store: &ScoreStore) {
    if let Ok(old) = fs::read(SCORES_FILE) {
        let backup = format!("{SCORES_FILE}.text.bak");
        if ScoreStore::is_text_format(&old) && !Path::new(&backup).exists() {
            let _ = fs::write(backup, old);
        }
    }
    let _ = beetle_core::write_atomic(SCORES_FILE, store.to_bytes());
}

/// Moves records and replays made under the old chart keys over to chart ids,
/// for every chart in the song list. Records and replays of charts that are
/// not in the list are left alone until the chart turns up.
pub fn migrate_chart_keys(songs: &[SongMetadata], store: &mut ScoreStore) {
    let pairs: Vec<(u64, ChartId)> = songs.iter().map(|s| (s.legacy_hash, s.id)).collect();

    let long_note_charts: Vec<ChartId> = songs
        .iter()
        .filter(|s| s.ln_count > 0)
        .map(|s| s.id)
        .collect();
    // Records from before long note rules belong to CN: they move under it.
    let ln_pending = long_note_charts.iter().any(|&id| store.get(id).is_some());
    if ln_pending {
        let backup = format!("{SCORES_FILE}.pre-ln.bak");
        if !Path::new(&backup).exists() {
            let _ = fs::copy(SCORES_FILE, backup);
        }
    }

    if store.legacy_count() > 0 {
        // Keep the file as it was before the keys change, once.
        let backup = format!("{SCORES_FILE}.pre-id.bak");
        if !Path::new(&backup).exists() {
            let _ = fs::copy(SCORES_FILE, backup);
        }
        if store.migrate(&pairs) > 0 {
            save_scores(store);
        }
    }
    if store.migrate_ln_rules(&long_note_charts) > 0 {
        save_scores(store);
    }

    migrate_replays(&pairs);
    migrate_ln_replays(&long_note_charts);
}

/// A replay of a chart with long notes from before the rules existed was
/// played under what is now CN: copy it to the CN name.
fn migrate_ln_replays(charts: &[ChartId]) {
    for &id in charts {
        let (old, new) = (replay_path(id, None), replay_path(id, Some(LnRule::Cn)));
        if Path::new(&old).exists() && !Path::new(&new).exists() {
            let _ = fs::copy(old, new);
        }
    }
}

/// Copies replays named by the old key to the chart-id names. The old files
/// stay where they are; a new name that already exists is never overwritten.
fn migrate_replays(pairs: &[(u64, ChartId)]) {
    let Ok(entries) = fs::read_dir(REPLAYS_DIR) else {
        return;
    };
    let old_keys: std::collections::HashSet<u64> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let stem = name.strip_suffix(".rep")?;
            (stem.len() == 16)
                .then(|| u64::from_str_radix(stem, 16).ok())
                .flatten()
        })
        .collect();
    for &(legacy, id) in pairs {
        if old_keys.contains(&legacy) {
            let new = replay_path(id, None);
            if !Path::new(&new).exists() {
                let _ = fs::copy(format!("{REPLAYS_DIR}/{legacy:016x}.rep"), new);
            }
        }
    }
}

/// What the library worker hands back.
#[derive(Default)]
pub struct LibraryLoad {
    pub songs: Vec<SongMetadata>,
    pub groups: SongGroups,
    pub places: SongPlaces,
    pub missing: beetle_core::SongMissing,
    pub tables: TableIndex,
    /// Present at startup (the scores are read with the library); a rescan keeps the current ones.
    pub score_store: Option<ScoreStore>,
    /// `.bmsp` files in the library folders that are not installed, sorted.
    pub uninstalled: Vec<String>,
    /// The change run before the rescan (`LibraryChange`) failed.
    pub change_failed: bool,
}

/// A change to the library the rescan worker runs first; `false` when it failed.
pub type LibraryChange = Box<dyn FnOnce() -> bool + Send>;

/// The notice for uninstalled packages, or `None` when there are none.
pub fn uninstalled_toast_text(names: &[String]) -> Option<String> {
    let first = names.first()?;
    Some(match names.len() {
        1 => strings::fill(strings::TOAST_UNINSTALLED_ONE(), &[first.as_str()]),
        n => {
            let count = n.to_string();
            strings::fill(
                strings::TOAST_UNINSTALLED_MANY(),
                &[count.as_str(), first.as_str()],
            )
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryJob {
    Startup,
    Rescan,
}

/// Reads scores, songs and tables on a worker thread so the window keeps painting (INV-5).
pub fn spawn_library_load(sort_mode: SortMode) -> Receiver<LibraryLoad> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (library, score_store) = init_songs_and_scores(sort_mode);
        boot_progress::begin(Stage::Tables, 0);
        let tables = crate::tables::build_index(&library.songs);
        boot_progress::begin(Stage::Uninstalled, 0);
        let uninstalled = crate::scanner::uninstalled_in_library(DEFAULT_SONGS_DIR);
        boot_progress::begin(Stage::Done, 0);
        let _ = tx.send(LibraryLoad {
            songs: library.songs,
            groups: library.groups,
            places: library.places,
            missing: library.missing,
            tables,
            score_store: Some(score_store),
            uninstalled,
            change_failed: false,
        });
    });
    rx
}

/// [`AppState::needs_body`] from the scan's maps.
pub fn needs_body(
    missing: &beetle_core::SongMissing,
    groups: &SongGroups,
    places: &SongPlaces,
    id: beetle_core::ChartId,
) -> Option<u32> {
    let n = *missing.get(&id)?;
    let others = groups
        .get(&id)
        .and_then(|song| places.get(song))
        .is_some_and(|places| places.len() > 1);
    (!others).then_some(n)
}

/// The screen a rescan goes back to: the menus that can start one stay where
/// they were; anything else (song select, or a screen that cannot have started
/// the rescan) lands on song select.
pub fn rescan_return_screen(from: AppScreen) -> AppScreen {
    match from {
        AppScreen::Title | AppScreen::Settings | AppScreen::KeyConfig => from,
        _ => AppScreen::SongSelect,
    }
}

/// Forces a rescan of the song folders on a worker thread. Sorting and score
/// key migration are left to `poll_library`, which owns the scores.
pub fn spawn_library_rescan(change: Option<LibraryChange>) -> Receiver<LibraryLoad> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        boot_progress::begin(Stage::Listing, 0);
        let change_failed = change.is_some_and(|change| !change());
        let library = rescan_songs();
        boot_progress::begin(Stage::Tables, 0);
        let tables = crate::tables::build_index(&library.songs);
        boot_progress::begin(Stage::Uninstalled, 0);
        let uninstalled = crate::scanner::uninstalled_in_library(DEFAULT_SONGS_DIR);
        boot_progress::begin(Stage::Done, 0);
        let _ = tx.send(LibraryLoad {
            songs: library.songs,
            groups: library.groups,
            places: library.places,
            missing: library.missing,
            tables,
            score_store: None,
            uninstalled,
            change_failed,
        });
    });
    rx
}

/// [`spawn_library_rescan`] for one new folder: only it is read, the rest of
/// the library comes from the caches.
fn spawn_add_new(dir: Option<std::path::PathBuf>) -> Receiver<LibraryLoad> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let library = crate::scanner::add_new_songs(DEFAULT_SONGS_DIR, dir.as_deref())
            .unwrap_or_else(rescan_songs);
        let tables = crate::tables::build_index(&library.songs);
        let _ = tx.send(LibraryLoad {
            songs: library.songs,
            groups: library.groups,
            places: library.places,
            missing: library.missing,
            tables,
            score_store: None,
            uninstalled: Vec::new(),
            change_failed: false,
        });
    });
    rx
}

pub fn init_songs_and_scores(sort_mode: SortMode) -> (crate::scanner::ScannedLibrary, ScoreStore) {
    boot_progress::begin(Stage::Scores, 0);
    let mut score_store = ScoreStore::new();
    if Path::new(SCORES_FILE).exists() {
        if let Ok(score_data) = fs::read(SCORES_FILE) {
            score_store.load_bytes(&score_data);
        }
    }

    boot_progress::begin(Stage::Cache, 0);
    let mut library = load_or_scan_songs(DEFAULT_SONGS_DIR);
    migrate_chart_keys(&library.songs, &mut score_store);
    sort_songs(&mut library.songs, sort_mode, &score_store, LnOption::Cn);
    (library, score_store)
}

/// Scans the song folders again, ignoring `songs.cache`; unsorted.
fn rescan_songs() -> crate::scanner::ScannedLibrary {
    crate::scanner::force_rescan_songs(DEFAULT_SONGS_DIR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chart_needs_its_body_only_when_its_song_has_no_other_place() {
        use beetle_core::{ChartId, SongPlace};
        let (diff, body) = (ChartId::synthetic(1), ChartId::synthetic(2));
        let missing = beetle_core::SongMissing::from([(diff, 12)]);
        let place = |c| SongPlace {
            address: String::new(),
            charts: vec![c],
        };
        let alone = SongGroups::from([(diff, 0)]);
        let one = SongPlaces::from([(0, vec![place(diff)])]);
        assert_eq!(needs_body(&missing, &alone, &one, diff), Some(12));
        assert_eq!(needs_body(&missing, &alone, &one, body), None);
        let joined = SongGroups::from([(diff, 0), (body, 0)]);
        let two = SongPlaces::from([(0, vec![place(diff), place(body)])]);
        assert_eq!(needs_body(&missing, &joined, &two, diff), None);
    }

    #[test]
    fn a_rescan_returns_to_the_menu_that_started_it() {
        assert_eq!(rescan_return_screen(AppScreen::Title), AppScreen::Title);
        assert_eq!(
            rescan_return_screen(AppScreen::Settings),
            AppScreen::Settings
        );
        assert_eq!(
            rescan_return_screen(AppScreen::KeyConfig),
            AppScreen::KeyConfig
        );
        assert_eq!(
            rescan_return_screen(AppScreen::SongSelect),
            AppScreen::SongSelect
        );
        assert_eq!(
            rescan_return_screen(AppScreen::Result),
            AppScreen::SongSelect
        );
        assert_eq!(
            rescan_return_screen(AppScreen::Loading),
            AppScreen::SongSelect
        );
        assert_eq!(rescan_return_screen(AppScreen::Boot), AppScreen::SongSelect);
    }

    #[test]
    fn detail_alpha_never_drops_below_the_floor_and_reaches_full() {
        assert_eq!(detail_alpha(None), 1.0);
        let mut last = detail_alpha(Some(0.0));
        assert!(
            (last - DETAIL_MIN).abs() < 1e-6,
            "starts at the floor: {last}"
        );
        for step in 0..=40 {
            let a = detail_alpha(Some(step as f32 * 0.01));
            assert!(a >= DETAIL_MIN - 1e-6 && a <= 1.0 + 1e-6, "alpha {a}");
            assert!(a + 1e-6 >= last, "eases up without dipping");
            last = a;
        }
        assert!((detail_alpha(Some(DETAIL_FADE_SECS * 2.0)) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn uninstalled_toast_names_one_file_or_counts_several() {
        assert_eq!(uninstalled_toast_text(&[]), None);
        assert_eq!(
            uninstalled_toast_text(&["AIRSHAVER.bmsp".to_string()]).as_deref(),
            Some("설치되지 않은 패키지: AIRSHAVER.bmsp / bpm install로 설치하세요")
        );
        let many = ["AIRSHAVER.bmsp", "Other.bmsp", "Third.bmsp"].map(String::from);
        assert_eq!(
            uninstalled_toast_text(&many).as_deref(),
            Some("설치되지 않은 패키지 3개 (AIRSHAVER.bmsp 외) / bpm install로 설치하세요")
        );
    }
}
