//! Mouse input. Clicks and the wheel run the same actions as the keys. The
//! hit regions come from the last presented frame (`Ui::hits`), so a click
//! lands on what the player saw. Song select (with its modals), the result
//! screen, key configuration and settings take the mouse; gameplay, loading
//! and boot ignore it.

use std::time::Instant;

use beetle_audio::UiSound;
use beetle_render::{hit_at, HitId, Rebind, KEY_MODES};
use winit::event::MouseScrollDelta;

use crate::handlers::key_config::{
    clear_lane_keys, cycle_key_preset, leave_key_config, reset_key_layout, set_key_mode,
    step_key_mode, toggle_eight_k_form, toggle_scratch_side,
};
use crate::handlers::options::{
    change_option, close_options, move_option_row, move_row, open_options,
};
use crate::handlers::result::{retry_song, retry_with_options, take_screenshot, to_song_select};
use crate::handlers::settings::{open_settings, settings_click};
use crate::handlers::song_select::{
    activate_filter, activate_selected, choose_chart, clear_filter, close_help, close_sort_menu,
    cycle_folder, go_to_crumb, go_up, open_exit_prompt, open_help, open_key_config, pick_sort,
    rescan, scroll_list, start_replay, step_filter_level, toggle_auto, toggle_sort_menu,
};
use crate::handlers::title::title_click;
use crate::ime::set_search_active;
use crate::menu_audio::play_ui;
use crate::options_table::settings_options;
use crate::state::{AppScreen, AppState};

/// Precise (touchpad) scrolling reports pixels; this many make one notch.
const PIXELS_PER_NOTCH: f32 = 40.0;
/// Most notches one event may move the list, so a fast flick stays usable.
const MAX_NOTCHES: i32 = 8;

/// A left button press at the cursor position.
pub fn handle_press(state: &mut AppState) {
    // A click during the Stage Result reveal only skips it.
    if state.screen == AppScreen::Result && crate::result_reveal::skip(state) {
        return;
    }
    match state.screen {
        // A click anywhere cancels a pending key bind, as ESC does.
        AppScreen::KeyConfig if state.rebinding.is_some() => state.rebinding = None,
        AppScreen::Title
        | AppScreen::SongSelect
        | AppScreen::KeyConfig
        | AppScreen::Result
        | AppScreen::Settings => {
            let Some((x, y)) = state.cursor else {
                return;
            };
            let id = hit_at(&state.gpu_ui.ui.current().hits, x, y);
            // Clicking anywhere but the search box ends the search.
            if state.screen == AppScreen::SongSelect
                && state.is_search_active
                && id != Some(HitId::Search)
            {
                set_search_active(state, false);
            }
            if let Some(id) = id {
                handle_click(state, id);
            }
        }
        AppScreen::Gameplay if state.is_gameplay_paused => {
            let Some((x, y)) = state.cursor else {
                return;
            };
            if let Some(HitId::PauseRow(i)) = hit_at(&state.gpu_ui.ui.current().hits, x, y) {
                state.pause_selected_option = i;
                super::gameplay::activate_pause_option(state, i);
            }
        }
        _ => (),
    }
}

/// A right button press: on song select, a song row opens its song menu
/// (selecting the row first). Nothing else uses the right button.
pub fn handle_right_press(state: &mut AppState) {
    let blocked = state.song_menu.is_some()
        || state.show_option_modal
        || state.show_exit_modal
        || state.show_help
        || state.sort_menu.is_some()
        || state.installs.show_skipped
        || state.installs.question.is_some()
        || state.fetches.question.is_some();
    if state.screen != AppScreen::SongSelect || blocked {
        return;
    }
    let Some((x, y)) = state.cursor else {
        return;
    };
    if let Some(HitId::ListRow(i)) = hit_at(&state.gpu_ui.ui.current().hits, x, y) {
        state.selected_entry = i;
        state.cursor_settle_time = Instant::now();
        if !crate::fetch_missing::activate(state) {
            crate::song_menu::open(state);
        }
    }
}

/// Runs the action of a clicked region on the current screen.
pub fn handle_click(state: &mut AppState, id: HitId) {
    // The toast lies over every menu's own regions.
    if id == HitId::Toast {
        if !crate::fetch_missing::toast_clicked(state) {
            crate::install::toast_clicked(state);
        }
        return;
    }
    match state.screen {
        AppScreen::Title => title_click(state, id),
        AppScreen::SongSelect => song_select_click(state, id),
        AppScreen::Result => result_click(state, id),
        AppScreen::KeyConfig => key_config_click(state, id),
        AppScreen::Settings => settings_click(state, id),
        _ => (),
    }
}

fn song_select_click(state: &mut AppState, id: HitId) {
    if crate::install::question_click(state, id) || crate::fetch_missing::question_click(state, id)
    {
        return;
    }
    if state.song_menu.is_some() {
        crate::song_menu::click(state, id);
        return;
    }
    // The list of songs an install left out: a click outside it closes it.
    if state.installs.show_skipped {
        if id == HitId::Blocker {
            play_ui(state, UiSound::Close);
            state.installs.show_skipped = false;
        }
        return;
    }
    // The help overlay: a click outside its panel closes it.
    if state.show_help {
        if id == HitId::Blocker {
            close_help(state);
        }
        return;
    }
    if state.show_exit_modal {
        match id {
            HitId::ExitQuit => state.should_exit_app = true,
            HitId::ExitCancel | HitId::Blocker => {
                play_ui(state, UiSound::Close);
                state.show_exit_modal = false;
            }
            _ => (),
        }
        return;
    }
    if state.show_option_modal {
        match id {
            HitId::OptionRow(row) => state.modal_row = row,
            HitId::OptionPrev(row) => {
                state.modal_row = row;
                change_option(state, row, false);
            }
            HitId::OptionNext(row) => {
                state.modal_row = row;
                change_option(state, row, true);
            }
            HitId::Blocker => close_options(state),
            _ => (),
        }
        return;
    }
    // The sort menu is open: its options pick, a click elsewhere closes it.
    if state.sort_menu.is_some() {
        match id {
            HitId::SortOption(i) => pick_sort(state, i),
            HitId::Blocker => close_sort_menu(state),
            _ => (),
        }
        return;
    }
    match id {
        // The first click selects a row; a click on the selected row plays it.
        HitId::ListRow(i) if i == state.selected_entry => activate_selected(state),
        HitId::ListRow(i) => {
            play_ui(state, UiSound::Move);
            state.selected_entry = i;
            state.cursor_settle_time = Instant::now();
        }
        HitId::Source(disc) => crate::handlers::song_select::set_source(
            state,
            if disc {
                crate::folders::ContentSource::Disc
            } else {
                crate::folders::ContentSource::Library
            },
        ),
        HitId::FolderPrev => cycle_folder(state, false),
        HitId::FolderNext => cycle_folder(state, true),
        HitId::FolderUp => go_up(state),
        HitId::Crumb(depth) => go_to_crumb(state, depth),
        HitId::ChartTab { row, pos } => choose_chart(state, row, pos),
        HitId::Sort => toggle_sort_menu(state),
        HitId::FilterItem(i) => activate_filter(state, i),
        HitId::FilterStep { item, up } => step_filter_level(state, item, up),
        HitId::FilterReset => clear_filter(state),
        HitId::Search => set_search_active(state, true),
        HitId::Play => activate_selected(state),
        HitId::Replay => start_replay(state),
        HitId::PlayOptions => open_options(state),
        HitId::QuickOpt { which, forward } => {
            use crate::options_table::{step, OptionId};
            let id = match which {
                0 => OptionId::Green,
                1 => OptionId::Modifier,
                3 => OptionId::Gauge,
                _ => OptionId::GfdmLanes,
            };
            play_ui(state, UiSound::Move);
            step(state, id, forward);
            state.save_config();
        }
        HitId::OpenSettings => open_settings(state),
        HitId::Auto => toggle_auto(state),
        HitId::KeyConfig => open_key_config(state),
        HitId::Quit => open_exit_prompt(state),
        HitId::Help => open_help(state),
        HitId::LinkFolder => crate::song_folders::pick(state),
        HitId::Rescan => rescan(state),
        _ => (),
    }
}

fn result_click(state: &mut AppState, id: HitId) {
    // The play options panel over the result: its rows, and its start button.
    if state.show_option_modal {
        match id {
            HitId::OptionRow(row) => state.modal_row = row,
            HitId::OptionPrev(row) => {
                state.modal_row = row;
                change_option(state, row, false);
            }
            HitId::OptionNext(row) => {
                state.modal_row = row;
                change_option(state, row, true);
            }
            HitId::OptionStart => retry_with_options(state),
            HitId::Blocker => close_options(state),
            _ => (),
        }
        return;
    }
    match id {
        HitId::ResultSongSelect => to_song_select(state),
        HitId::ResultRetry => retry_song(state),
        HitId::ResultRetryOptions => open_options(state),
        HitId::ResultScreenshot => take_screenshot(state),
        _ => (),
    }
}

fn key_config_click(state: &mut AppState, id: HitId) {
    match id {
        HitId::KeyModeTab(i) => {
            if let Some(&mode) = KEY_MODES.get(i) {
                set_key_mode(state, mode);
            }
        }
        // The first click selects a lane; a click on the selected lane binds
        // a key, as ENTER does.
        HitId::KeyLane(i) if i == state.selected_key_idx => state.rebinding = Some(Rebind::Replace),
        HitId::KeyLane(i) => state.selected_key_idx = i,
        HitId::KeySet => state.rebinding = Some(Rebind::Replace),
        HitId::KeyAdd => state.rebinding = Some(Rebind::Add),
        HitId::KeyClear => clear_lane_keys(state),
        HitId::KeyPreset => cycle_key_preset(state),
        HitId::KeyScratch => toggle_scratch_side(state),
        HitId::KeyForm => toggle_eight_k_form(state),
        HitId::KeyReset => reset_key_layout(state),
        HitId::KeyBack => leave_key_config(state),
        _ => (),
    }
}

/// A wheel or touchpad scroll. On the song list it scrolls the window up
/// without moving the rows under the pointer. In the options panel and on the
/// Settings screen it moves the highlighted row; on key configuration it
/// switches the key mode (up = previous).
pub fn handle_wheel(state: &mut AppState, delta: MouseScrollDelta) {
    let lines = match delta {
        MouseScrollDelta::LineDelta(_, y) => y,
        MouseScrollDelta::PixelDelta(p) => p.y as f32 / PIXELS_PER_NOTCH,
    };
    state.wheel_carry += lines;
    let whole = state.wheel_carry.trunc() as i32;
    state.wheel_carry -= whole as f32;
    let notches = whole.clamp(-MAX_NOTCHES, MAX_NOTCHES);
    if notches == 0 {
        return;
    }
    let up = notches > 0;
    // The song list scrolls its window by the whole amount (see `scroll_list`).
    // Modals (help, exit, play options) take the wheel themselves or ignore it.
    if state.screen == AppScreen::SongSelect
        && !state.show_exit_modal
        && !state.show_help
        && !state.installs.show_skipped
        && !state.show_option_modal
    {
        scroll_list(state, -(notches as isize));
        return;
    }
    for _ in 0..notches.abs() {
        match state.screen {
            AppScreen::SongSelect if state.show_option_modal && !state.show_exit_modal => {
                move_option_row(state, !up);
            }
            AppScreen::KeyConfig if state.rebinding.is_none() => step_key_mode(state, up),
            AppScreen::Settings if state.calibration.is_none() => {
                move_row(&mut state.settings_row, settings_options().len(), !up)
            }
            _ => (),
        }
    }
}
