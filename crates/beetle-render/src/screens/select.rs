//! Song select screen on the `Ui` (Canvas + TextEngine + generated Skin),
//! plus the two modals that open on top of it (play options, quit).
//! Replaces `song_select.rs` and the option / exit modals in `modals.rs`.
//!
//! Layout is designed at 1280×720 and multiplied by the viewport scale.
//! Visual reference: the menu composition in `tests/d3d11_skin.rs`.

use super::widgets::{self, hint_row, keycap, keycap_width, wrap2, OptionLine, LEFT_RIGHT};
use crate::art::{Skin, BAR_ICON};
use crate::backdrop::Mix;
use crate::canvas::{AtlasRegion, Canvas, Rect};
use crate::hit::{HitId, HitSink};
use crate::jacket::{jacket_seed, JacketAtlas, THUMB_PX};
use crate::screens::play::{cover_uv, SizedTexture};
use crate::skin::{ColorRgba, FIELD_HEIGHT_720, FIELD_TOP_720, JUDGE_LINE_720, MAX_LANE_COVER};
use crate::strings;
use crate::text::{Align, TextEngine, TextStyle};
use crate::theme::{self, caption, thousands};
use crate::ui::Ui;
use crate::view::Viewport;
use crate::words::{WordAtlas, WordRegions};
use beetle_core::{
    ClearType, LnOption, Ruleset, ScoreRecord, ScoreStore, SongAddress, SongMetadata, TableIndex,
};
use std::time::Instant;

/// Everything the song select screen shows for one frame.
/// One row of the list: a song (an index into `SelectFrame::songs`), a folder
/// (its name and how many songs it holds), or a group of charts of one song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectRow<'a> {
    Song(usize),
    Folder {
        label: &'a str,
        count: usize,
        /// Songs of the folder per clear lamp, in `LAMP_ROWS` order.
        lamps: [usize; LAMP_COUNT],
    },
    /// The charts of one song: `charts` are indices into `SelectFrame::songs`
    /// (by level), `selected` the position in `charts` the row shows, `labels`
    /// the chip text of each chart in that order.
    Group {
        title: &'a str,
        charts: &'a [usize],
        selected: usize,
        labels: &'a [String],
    },
    /// A course of a difficulty table.
    Course(&'a CourseView),
    /// A difficulty table entry the library lacks (없는 곡 포함, N2): its
    /// title and artist, and the table's symbol and the entry's level.
    Missing {
        title: &'a str,
        artist: &'a str,
        symbol: &'a str,
        level: &'a str,
        /// Its fetch, while one runs.
        fetch: Option<MissingFetch>,
    },
}

/// Where the fetch of a missing chart is, for its 없음 row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingFetch {
    /// Looking for where to get it, or waiting for its question.
    Finding,
    /// Downloading: the percent done, when the size is known.
    Fetching(Option<u8>),
    /// Downloaded; installing as packages.
    Installing,
    /// Asked to stop.
    Cancelling,
}

/// What the list and the detail panel show of a course.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CourseView {
    pub name: String,
    /// A dan certification (단위인정) rather than a plain course.
    pub grade: bool,
    /// Each chart's title in course order, and whether the library has it.
    pub charts: Vec<(String, bool)>,
    /// Each owned chart's picture key (`SongMetadata::picture_key`), for its
    /// disc title picture; `None` for a chart the library lacks.
    pub pictures: Vec<Option<beetle_core::ChartId>>,
    /// Names of rules this version does not apply, joined for display.
    pub unsupported: String,
    /// The course was passed before.
    pub passed: bool,
    /// The best record, as shown ("최고 기록: goldmedal, EX 3000 / 4000").
    pub best: Option<String>,
    /// The variants the row picks among ("SP NORMAL", "SP HYPER", …), each
    /// with its first chart's difficulty for the color. Empty for a course
    /// with none; one for a course with only one (the chip shows it, there
    /// are no tabs).
    pub variants: Vec<(String, Option<u32>)>,
    /// The position in `variants` shown.
    pub variant: usize,
}

impl CourseView {
    pub fn playable(&self) -> bool {
        self.charts.iter().all(|(_, owned)| *owned)
    }
}

/// Charts a row stands for: one for a song, the charts of a group, the songs
/// of a folder.
fn row_charts(row: &SelectRow) -> usize {
    match row {
        SelectRow::Song(_) => 1,
        SelectRow::Group { charts, .. } => charts.len(),
        SelectRow::Folder { count, .. } => *count,
        SelectRow::Course(_) | SelectRow::Missing { .. } => 0,
    }
}

/// The charts of the highlighted group, shown as tabs above the detail panel.
#[derive(Clone, Copy)]
struct ChartTabs<'a> {
    /// The group's row (its index in the visible rows).
    row: usize,
    charts: &'a [usize],
    selected: usize,
    labels: &'a [String],
}

/// Clear lamps a folder's breakdown counts: the lamp rows, in the order the
/// folder tree counts them (`folders::LAMP_ORDER`).
pub const LAMP_COUNT: usize = 7;

/// The lamp of each breakdown row. `None` is the chart with no record.
const LAMP_ROWS: [Option<ClearType>; LAMP_COUNT] = [
    Some(ClearType::Perfect),
    Some(ClearType::FullCombo),
    Some(ClearType::Hard),
    Some(ClearType::Clear),
    Some(ClearType::Easy),
    Some(ClearType::Failed),
    None,
];

pub struct SelectFrame<'a> {
    pub viewport: &'a Viewport,
    /// The frame time: the backdrop crossfade is measured against it.
    pub now: Instant,
    /// The whole library; `Song` rows index into it.
    pub songs: &'a [SongMetadata],
    /// The rows of the current folder, in order.
    pub rows: &'a [SelectRow<'a>],
    /// Cursor position within `rows`.
    pub selected: usize,
    /// Where the list and the selection are, between animation steps.
    pub motion: SelectMotion,
    /// The library has no songs: the list shows the first-run guide.
    pub library_empty: bool,
    pub scores: &'a ScoreStore,
    /// The player's long note setting, which decides which record of a chart with long notes is shown.
    pub ln_option: LnOption,
    /// Installed difficulty tables, matched to the song list (level chips).
    pub tables: &'a TableIndex,
    /// The breadcrumb: the root label, then each folder on the way down (index = depth).
    pub crumbs: &'a [String],
    pub sort: &'a str,
    pub search: &'a str,
    pub search_active: bool,
    /// IME composition text shown after the query (underlined); empty when none.
    pub preedit: &'a str,
    /// Stage image of the selected song, once loaded.
    pub jacket: Option<SizedTexture>,
    /// Dominant color of that image (tints the ambient light).
    pub ambient: Option<ColorRgba>,
    /// Current play options shown above the PLAY button ("그린 500", ...).
    pub option_chips: &'a [String],
    /// How many of the leading chips are quick options (speed, lane order,
    /// arrangement, gauge) the mouse can step; the rest are read-only.
    pub quick_chips: usize,
    pub auto_play: bool,
    pub has_replay: bool,
    /// Seconds the selected song's audio preview has been playing; `None` when it is not.
    pub preview_secs: Option<f32>,
    /// The filter row (mode chips, level bounds, toggles).
    pub filter: FilterBar<'a>,
    /// The content source tab (B9): `Some(true)` on the console discs,
    /// `Some(false)` on the library, `None` when no disc is in the library.
    pub disc_source: Option<bool>,
    /// The "N곡 찾음" count while a search or a filter is on.
    pub result_count: Option<usize>,
    /// The sort menu, while it is open.
    pub sort_menu: Option<SortMenu<'a>>,
    /// The help overlay (?) is open; drawing can be simplified.
    pub show_help: bool,
    /// How many key sounds a chart lacks with no other place of its song to
    /// borrow them from (본체 필요, N4); `None` when it plays whole.
    pub needs_body: &'a dyn Fn(beetle_core::ChartId) -> Option<u32>,
}

/// The animated part of the song select screen, eased by the app between
/// frames. `SelectMotion::at_rest` is the settled state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectMotion {
    /// First visible row, fractional: the rows are drawn from this position
    /// (the app eases it toward the window start, see `window_start`).
    pub scroll: f32,
    /// 0..=1 progress of the selected row's indent since it was selected.
    pub emphasis: f32,
    /// 0..=1 opacity of the detail panel since the selection changed.
    pub detail: f32,
}

impl SelectMotion {
    /// Nothing moving: the list shows `start` as its first row.
    pub fn at_rest(start: usize) -> Self {
        Self {
            scroll: start as f32,
            emphasis: 1.0,
            detail: 1.0,
        }
    }
}

// Layout grid (1280×720 units).
use super::widgets::{FOOTER_H, PAD, TOPBAR_H};
const LIST_W: f32 = 640.0;
/// The detail panel is laid out 544 wide at 1x on a 1280 screen. The list
/// gives way to it at a large UI scale, but the detail is never narrower than
/// `DETAIL_MIN` (the panel then shrinks to fit, see `draw_select`).
const DETAIL_W: f32 = 544.0;
const DETAIL_MIN: f32 = 380.0;
const ROW_H: f32 = 52.0;
const ROW_GAP: f32 = 6.0;
/// How far the selected row is indented once it is picked up.
const SELECT_INDENT: f32 = 6.0;

pub fn draw_song_select(ui: &mut Ui, f: &SelectFrame) {
    let sk = ui.skin;
    let lite = ui.lite;
    let art = ui.backdrop.mix(f.now);
    let mut hs = HitSink::new(&mut ui.hits, ui.pointer);
    let (c, t) = (&mut ui.canvas, &mut ui.text);
    let fitted = f.viewport.fit_to_design();
    let vp = &fitted;
    let s = vp.scale;
    let selected = match f.rows.get(f.selected) {
        Some(SelectRow::Song(i)) => f.songs.get(*i),
        Some(SelectRow::Group {
            charts,
            selected: pos,
            ..
        }) => charts.get(*pos).and_then(|&i| f.songs.get(i)),
        _ => None,
    };

    backdrop(c, &sk, f, selected, ui.clock, lite, art);

    let content = content_rect(vp);
    let list_w = (LIST_W * s).min(content.w - (PAD + DETAIL_MIN) * s);
    let list = Rect::new(content.x, content.y, list_w, content.h);
    if f.library_empty {
        // No songs at all: the guide takes the list area and there is no detail.
        first_run_guide(c, t, &sk, list, s, &mut hs);
    } else if f.rows.is_empty() {
        empty_state(c, t, &sk, f, content, s, &mut hs);
    } else if !f.show_help {
        song_list(c, t, &sk, f, list, s, &mut hs, &mut ui.jackets, &ui.words);
        let detail = Rect::from_ltrb(
            list.right() + PAD * s,
            content.y,
            content.right(),
            content.bottom(),
        );
        // The panel's own parts scale down with its width, so a large UI
        // scale on a narrow window keeps the jacket and the text inside it.
        let detail_s = s.min(detail.w / DETAIL_W);
        let tabs = match f.rows.get(f.selected) {
            Some(&SelectRow::Group {
                charts,
                selected: pos,
                labels,
                ..
            }) => Some(ChartTabs {
                row: f.selected,
                charts,
                selected: pos,
                labels,
            }),
            _ => None,
        };
        // The detail panel fades in whenever the selection changes.
        c.set_opacity(f.motion.detail);
        match (f.rows.get(f.selected), selected) {
            (Some(SelectRow::Song(_) | SelectRow::Group { .. }), Some(song)) => detail_panel(
                c,
                t,
                &sk,
                f,
                song,
                detail,
                tabs,
                detail_s,
                &mut hs,
                &mut ui.jackets,
                &ui.words,
            ),
            (
                Some(&SelectRow::Folder {
                    label,
                    count,
                    lamps,
                }),
                _,
            ) => folder_panel(c, t, &sk, label, count, &lamps, detail, detail_s),
            (Some(&SelectRow::Course(course)), _) => course_panel(
                c, t, &sk, course, &ui.words, f.selected, detail, detail_s, &mut hs,
            ),
            (
                Some(&SelectRow::Missing {
                    title,
                    artist,
                    symbol,
                    level,
                    ..
                }),
                _,
            ) => missing_panel(c, t, &sk, title, artist, symbol, level, detail, detail_s),
            _ => {}
        }
        c.set_opacity(1.0);
    }

    let (caret, sort_anchor, tip) = top_bar(c, t, &sk, f, s, &mut hs);
    ui.ime_caret = caret;
    // Nothing to filter in an empty library.
    if !f.library_empty {
        filter_row(c, t, &sk, f, s, &mut hs);
    }
    footer(c, t, &sk, f, s, &mut hs);
    if let Some(menu) = &f.sort_menu {
        sort_menu(c, t, &sk, vp, menu, sort_anchor, s, &mut hs);
    }
    // Over everything, but not while a menu or modal is up.
    if let (Some(tip), None) = (&tip, &f.sort_menu) {
        bar_tip(c, t, &sk, &f.viewport.fit_to_design(), tip.anchor, tip, s);
    }
}

fn backdrop(
    c: &mut Canvas,
    sk: &Skin,
    f: &SelectFrame,
    song: Option<&SongMetadata>,
    time: f32,
    lite: bool,
    art: Mix,
) {
    let tier = song.map_or(theme::MAGENTA, |s| {
        theme::level_tier(s.difficulty, s.play_level).1
    });
    let ambient = f.ambient.map_or(tier, |a| theme::vivid(a, tier));
    widgets::backdrop_art(c, sk, f.viewport, ambient, time, lite, art);
}

// ---------------------------------------------------------------------------
// Top bar: wordmark, folder / sort selectors, search box
// ---------------------------------------------------------------------------

/// Top bar button cells sit in rounded pills, one pill per group, the same
/// height and radius as the search box beside them. A cell is the icon and its
/// key with fixed padding: `BAR_PAD_L` icon `BAR_ICON_GAP` key `BAR_PAD_R`.
const BAR_H: f32 = 32.0;
const BAR_PAD_L: f32 = 11.0;
const BAR_ICON_GAP: f32 = 5.0;
const BAR_PAD_R: f32 = 12.0;
/// Between two pills.
const BAR_GROUP_GAP: f32 = 8.0;
/// Left to right: auto, play options | key config, settings | quit. `true`
/// where a cell starts a new pill.
const BAR_NEW_GROUP: [bool; 5] = [true, false, true, false, true];
/// The key each cell shows, in the same order.
const BAR_KEYS: [&str; 5] = ["A", "TAB", "F12", "F4", "ESC"];

fn bar_key_style(s: f32) -> TextStyle {
    TextStyle::new(11.0 * s).bold()
}

/// The top bar buttons' cells, left to right: auto, play options, key config,
/// settings, quit. Edges are on whole pixels.
pub fn top_bar_buttons(ui: &mut Ui, viewport: &Viewport) -> [Rect; 5] {
    bar_cells(&mut ui.canvas, &mut ui.text, viewport)
}

fn bar_cells(c: &mut Canvas, t: &mut TextEngine, viewport: &Viewport) -> [Rect; 5] {
    let vp = viewport.fit_to_design();
    let s = vp.scale;
    let fixed = ((BAR_PAD_L + BAR_ICON_GAP + BAR_PAD_R) * s).round() + px_round(BAR_ICON * s);
    let widths = BAR_KEYS.map(|k| fixed + t.measure(c, k, &bar_key_style(s)).round());
    let gap = (BAR_GROUP_GAP * s).round();
    let (y, h) = ((vp.y + 16.0 * s).round(), (BAR_H * s).round());
    let groups = BAR_NEW_GROUP.iter().filter(|&&g| g).count();
    let total = widths.iter().sum::<f32>() + gap * (groups - 1) as f32;
    let mut x = (vp.x + vp.width - PAD * s).round() - total;
    let mut out = [Rect::default(); 5];
    for (i, r) in out.iter_mut().enumerate() {
        if i > 0 && BAR_NEW_GROUP[i] {
            x += gap;
        }
        *r = Rect::new(x, y, widths[i], h);
        x += widths[i];
    }
    out
}

/// A sprite size in whole pixels, as the skin rounds it.
fn px_round(v: f32) -> f32 {
    v.round().max(1.0)
}

/// What a top bar cell shows.
struct BarButton {
    icon: AtlasRegion,
    lit: bool,
    id: HitId,
    name: &'static str,
    info: &'static str,
}

/// Draws the top bar buttons in their pills and records their hits. Returns
/// the bubble of the hovered one.
fn bar_buttons(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    hs: &mut HitSink,
    cells: &[Rect; 5],
    buttons: &[BarButton; 5],
    s: f32,
) -> Option<BarTip> {
    // Pills under the cells, one per group.
    let mut start = 0;
    for i in 1..=cells.len() {
        if i == cells.len() || BAR_NEW_GROUP[i] {
            let pill = Rect::from_ltrb(
                cells[start].x,
                cells[start].y,
                cells[i - 1].right(),
                cells[i - 1].bottom(),
            );
            c.nine(&sk.panel_lg, pill, theme::SURF2);
            start = i;
        }
    }
    let hot = cells.map(|r| hs.hovered(r));
    let key_st = bar_key_style(s);
    let line = s.max(1.0).round();
    let mut tip = None;
    for (i, (&r, b)) in cells.iter().zip(buttons).enumerate() {
        let key = BAR_KEYS[i];
        hs.add(r, b.id);
        // A chip inside the pill marks the hovered and the active cell.
        let chip = match (b.lit, hot[i]) {
            (true, true) => Some(theme::CYAN.with_alpha(44)),
            (true, false) => Some(theme::CYAN.with_alpha(30)),
            (false, true) => Some(theme::WHITE.with_alpha(14)),
            (false, false) => None,
        };
        if let Some(col) = chip {
            c.nine(&sk.panel_lg, r, col);
        }
        // A hairline between two quiet cells of the same pill.
        let quiet = |j: usize| !hot[j] && !buttons[j].lit;
        if i > 0 && !BAR_NEW_GROUP[i] && quiet(i) && quiet(i - 1) {
            let dh = (14.0 * s).round();
            c.fill_rect(
                Rect::new(r.x, r.y + ((r.h - dh) / 2.0).round(), line, dh),
                theme::LINE,
            );
        }
        let (icon_col, key_col) = if b.lit {
            (theme::CYAN, theme::CYAN.with_alpha(170))
        } else if hot[i] {
            (theme::TEXT, theme::MUTED)
        } else {
            (theme::MUTED, theme::MUTED2)
        };
        // Icon, then its key centred on the icon's middle. The icon is drawn
        // at its texel size, on whole pixels.
        let size = b.icon.w as f32;
        let x = r.x + (BAR_PAD_L * s).round();
        let y = (r.y + (r.h - size) / 2.0).round();
        c.sprite(b.icon, Rect::new(x, y, size, size), icon_col);
        let kx = x + size + (BAR_ICON_GAP * s).round();
        t.draw_in(
            c,
            key,
            Rect::new(kx, y, r.right() - kx, size),
            Align::Left,
            &key_st.color(key_col),
        );
        if hot[i] {
            tip = Some(BarTip {
                anchor: r,
                name: b.name,
                key,
                info: b.info,
            });
        }
    }
    tip
}

/// A tooltip under a top bar button: a rounded panel with an arrow pointing
/// at the button, the name with its keycap on the first line and the detail
/// on the second. Centered under the button and kept inside the viewport.
fn bar_tip(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    vp: &Viewport,
    anchor: Rect,
    tip: &BarTip,
    s: f32,
) {
    let name_st = TextStyle::new(13.0 * s).bold().color(theme::TEXT);
    let info_st = TextStyle::new(12.0 * s).color(theme::MUTED);
    let (pad_x, pad_y) = (14.0 * s, 10.0 * s);
    let (key_h, info_h, row_gap) = (20.0 * s, 16.0 * s, 4.0 * s);
    let kw = keycap_width(c, t, tip.key, s);
    let name_w = t.measure(c, tip.name, &name_st);
    let info_w = t.measure(c, tip.info, &info_st);
    let w = ((name_w + 20.0 * s + kw).max(info_w) + 2.0 * pad_x).ceil();
    let h = (2.0 * pad_y + key_h + row_gap + info_h).round();
    let notch = sk.icons.notch;
    let (nw, nh) = (notch.w as f32, notch.h as f32);
    let cx = anchor.x + anchor.w / 2.0;
    let margin = 8.0 * s;
    let x = (cx - w / 2.0)
        .min(vp.x + vp.width - margin - w)
        .max(vp.x + margin)
        .round();
    let r = Rect::new(x, (anchor.bottom() + 4.0 * s + nh).round(), w, h);
    c.halo(&sk.shadow, r, theme::WHITE.with_alpha(150));
    c.nine(&sk.panel, r, theme::SURF3);
    c.nine(&sk.panel_outline, r, theme::LINE);
    // The arrow: an outline-coloured triangle, then the panel colour one
    // pixel lower, which also covers the panel's outline under it.
    let nx = (cx - nw / 2.0)
        .clamp(r.x + 10.0 * s, r.right() - 10.0 * s - nw)
        .round();
    let line = s.max(1.0).round();
    c.sprite(notch, Rect::new(nx, r.y - nh, nw, nh), theme::LINE);
    c.sprite(notch, Rect::new(nx, r.y - nh + line, nw, nh), theme::SURF3);
    let row1 = Rect::new(r.x + pad_x, r.y + pad_y, w - 2.0 * pad_x, key_h);
    t.draw_in(c, tip.name, row1, Align::Left, &name_st);
    keycap(
        c,
        t,
        sk,
        tip.key,
        Rect::new(row1.right() - kw, row1.y, kw, key_h),
        s,
    );
    let row2 = Rect::new(row1.x, row1.bottom() + row_gap, row1.w, info_h);
    t.draw_in(c, tip.info, row2, Align::Left, &info_st);
}

/// The hover bubble to draw once the whole screen is drawn.
struct BarTip {
    anchor: Rect,
    name: &'static str,
    key: &'static str,
    info: &'static str,
}

/// Between two breadcrumb segments.
const CRUMB_SEP: &str = " > ";

/// Draws the top bar. Returns the IME caret rect and the sort selector's rect
/// (the sort menu opens under it).
fn top_bar(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    f: &SelectFrame,
    s: f32,
    hs: &mut HitSink,
) -> (Option<Rect>, Rect, Option<BarTip>) {
    let fitted = f.viewport.fit_to_design();
    let vp = &fitted;
    let x0 = vp.x + PAD * s;
    let adv = widgets::top_bar(c, t, vp, strings::WORDMARK(), s);
    let cells = bar_cells(c, t, f.viewport);
    let (bar_top, bar_h) = (cells[0].y, cells[0].h);

    // Left group: FOLDER ‹ breadcrumb ›, then SORT. The right group (SETTINGS,
    // OPTIONS, quick buttons, search) is laid out first: the sort group sits
    // between the folder group and the search box and never reaches either.
    let icon = 16.0 * s;
    let iy = vp.y + 32.0 * s - icon / 2.0;
    let base = vp.y + 37.0 * s;
    let cap = caption(12.0, s);
    let sort_value_st = TextStyle::new(13.0 * s).bold().color(theme::TEXT);

    // Right edge, left to right: the play pill (AUTO, OPTIONS), the setup pill
    // (KEY CONFIG, SETTINGS), then QUIT alone in the corner, where a close
    // control is expected.
    let icons = &sk.icons;
    let button = |icon, lit, id, name, info| BarButton {
        icon,
        lit,
        id,
        name,
        info,
    };
    // In `BAR_KEYS` order.
    let buttons = [
        button(
            icons.auto,
            f.auto_play,
            HitId::Auto,
            strings::BUTTON_AUTO(),
            strings::TIP_AUTO(),
        ),
        button(
            icons.sliders,
            false,
            HitId::PlayOptions,
            strings::OPTIONS(),
            strings::TIP_OPTIONS(),
        ),
        button(
            icons.keyboard,
            false,
            HitId::KeyConfig,
            strings::KEY_CONFIG(),
            strings::TIP_KEY_CONFIG(),
        ),
        button(
            icons.gear,
            false,
            HitId::OpenSettings,
            strings::SETTINGS(),
            strings::TIP_SETTINGS(),
        ),
        button(
            icons.power,
            false,
            HitId::ExitQuit,
            strings::QUIT(),
            strings::TIP_QUIT(),
        ),
    ];
    // Search box: it keeps its width; the freed room goes to the sort group.
    let search_w = (240.0 * s).round();
    let search_x = cells[0].x - (12.0 * s).round() - search_w;

    // Sort: its right end sits before the search box. Its left end stops at the
    // folder group's fixed parts (FOLDER and both chevrons); a value that does not
    // fit the room left is cut.
    let sort_label_w = t.measure(c, strings::SORT(), &cap);
    let folder_end =
        x0 + adv + 48.0 * s + t.measure(c, strings::FOLDER(), &cap) + 2.0 * icon + 26.0 * s;
    let sort_x_min = folder_end + 24.0 * s;
    let sort_right = search_x - 12.0 * s;
    let sort_fixed = sort_label_w + 12.0 * s;
    let room = (sort_right - sort_x_min - sort_fixed).max(0.0);
    let sort_value = t.fit(c, f.sort, room, &sort_value_st).into_owned();
    let sort_value_w = t.measure(c, &sort_value, &sort_value_st);
    let sort_x = (sort_right - sort_fixed - sort_value_w).max(sort_x_min);

    let mut x = x0 + adv + 48.0 * s;
    x += t.draw(c, strings::FOLDER(), x, base, &cap) + 12.0 * s;
    let prev = Rect::new(x - 4.0 * s, iy, icon, icon);
    let prev_hit = Rect::new(prev.x - 6.0 * s, bar_top, icon + 12.0 * s, bar_h);
    hs.add(prev_hit, HitId::FolderPrev);
    let prev_col = if hs.hovered(prev_hit) {
        theme::TEXT
    } else {
        theme::MUTED
    };
    c.sprite(sk.icons.chevron_left, prev, prev_col);
    x += icon + 4.0 * s;

    // Breadcrumb: keeps its last segments when the bar is too narrow (the
    // dropped ones become "…"). Each segment is a click target.
    let crumb_avail = ((sort_x - 24.0 * s) - x - icon - 8.0 * s).max(0.0);
    let sep_st = TextStyle::new(12.0 * s).color(theme::MUTED2);
    let seg_st = |hot: bool, current: bool| {
        TextStyle::new(13.0 * s).bold().color(if current || hot {
            theme::TEXT
        } else {
            theme::MUTED
        })
    };
    let sep_w = t.measure(c, CRUMB_SEP, &sep_st);
    let mut shown: Vec<(usize, &str)> = f
        .crumbs
        .iter()
        .enumerate()
        .map(|(d, label)| (d, label.as_str()))
        .collect();
    let width = |t: &mut TextEngine, c: &mut Canvas, shown: &[(usize, &str)]| -> f32 {
        let names: f32 = shown
            .iter()
            .map(|(_, label)| t.measure(c, label, &seg_st(false, true)))
            .sum();
        names + sep_w * shown.len().saturating_sub(1) as f32
    };
    let mut dropped = false;
    while shown.len() > 1 && width(t, c, &shown) > crumb_avail {
        shown.remove(0);
        dropped = true;
    }
    let fitted = if shown.len() == 1 && width(t, c, &shown) > crumb_avail {
        Some(
            t.fit(c, shown[0].1, crumb_avail, &seg_st(false, true))
                .into_owned(),
        )
    } else {
        None
    };
    if let Some(text) = &fitted {
        shown[0].1 = text.as_str();
    }
    if dropped {
        x += t.draw(c, "…", x, base, &sep_st) + 4.0 * s;
    }
    let last = shown.len().saturating_sub(1);
    for (i, &(depth, label)) in shown.iter().enumerate() {
        if i > 0 {
            x += t.draw(c, CRUMB_SEP, x, base, &sep_st);
        }
        let w = t.measure(c, label, &seg_st(false, true));
        let hit = Rect::new(x - 3.0 * s, bar_top, w + 6.0 * s, bar_h);
        hs.add(hit, HitId::Crumb(depth));
        let hot = hs.hovered(hit);
        x += t.draw(c, label, x, base, &seg_st(hot, i == last));
    }

    let next = Rect::new(x + 4.0 * s, iy, icon, icon);
    let next_hit = Rect::new(next.x - 6.0 * s, bar_top, icon + 12.0 * s, bar_h);
    hs.add(next_hit, HitId::FolderNext);
    let next_col = if hs.hovered(next_hit) {
        theme::TEXT
    } else {
        theme::MUTED
    };
    c.sprite(sk.icons.chevron_right, next, next_col);

    // Sort: "LABEL  value", a click opens the sort menu.
    let mut sx = sort_x;
    sx += t.draw(c, strings::SORT(), sx, base, &cap) + 12.0 * s;
    t.draw(c, &sort_value, sx, base, &sort_value_st);
    let sort_hit = Rect::new(
        sort_x - 8.0 * s,
        bar_top,
        sort_label_w + sort_value_w + 28.0 * s,
        bar_h,
    );
    hs.add(sort_hit, HitId::Sort);
    if hs.hovered(sort_hit) || f.sort_menu.is_some() {
        c.stroke_rect(sort_hit, s.max(1.0), theme::CYAN.with_alpha(90));
    }

    let tip = bar_buttons(c, t, sk, hs, &cells, &buttons, s);
    let search = Rect::new(search_x, bar_top, search_w, bar_h);
    hs.add(search, HitId::Search);
    c.nine(
        &sk.panel_lg,
        search,
        if f.search_active {
            theme::SURF3
        } else {
            theme::SURF2
        },
    );
    if !f.search_active && hs.hovered(search) {
        c.nine(&sk.panel_lg, search, theme::WHITE.with_alpha(10));
    }
    if f.search_active {
        c.nine(&sk.panel_outline, search, theme::CYAN.with_alpha(200));
    }
    let inner = Rect::new(search.x + 16.0 * s, search.y, search.w - 52.0 * s, search.h);
    let mut caret = None;
    if f.search.is_empty() && f.preedit.is_empty() && !f.search_active {
        t.draw_in(
            c,
            strings::SEARCH_PLACEHOLDER(),
            inner,
            Align::Left,
            &TextStyle::new(13.0 * s).color(theme::MUTED2),
        );
    } else {
        let st = TextStyle::new(13.0 * s).color(theme::TEXT);
        // The query and the composing text share one line. Trim from the front
        // (on char boundaries) so the end, where the caret is, stays visible.
        let full = format!("{}{}", f.search, f.preedit);
        let qlen = f.search.len();
        let mut start = 0;
        while start < full.len() && t.measure(c, &full[start..], &st) > inner.w - 8.0 * s {
            start += full[start..].chars().next().map_or(1, char::len_utf8);
        }
        let query = if start < qlen { &full[start..qlen] } else { "" };
        let preedit = &full[qlen.max(start)..];
        let qw = if query.is_empty() {
            0.0
        } else {
            t.draw_in(c, query, inner, Align::Left, &st)
        };
        let mut pw = 0.0;
        if !preedit.is_empty() {
            let px = inner.x + qw;
            let rest = Rect::from_ltrb(px, inner.y, inner.right(), inner.bottom());
            pw = t.draw_in(c, preedit, rest, Align::Left, &st);
            // Underline marks the text as still being composed.
            c.fill_rect(
                Rect::new(px, search.y + 23.0 * s, pw, s.max(1.0)),
                theme::CYAN,
            );
        }
        if f.search_active {
            let caret_rect = Rect::new(
                inner.x + qw + pw + 2.0 * s,
                search.y + 8.0 * s,
                2.0 * s,
                16.0 * s,
            );
            c.fill_rect(caret_rect, theme::CYAN);
            caret = Some(caret_rect);
        }
    }
    let key = Rect::new(
        search.right() - 32.0 * s,
        search.y + 6.0 * s,
        20.0 * s,
        20.0 * s,
    );
    keycap(c, t, sk, "/", key, s);
    (caret, sort_hit, tip)
}

// ---------------------------------------------------------------------------
// Song list
// ---------------------------------------------------------------------------

/// The area under the top bar and the filter row, above the footer.
fn content_rect(vp: &Viewport) -> Rect {
    let s = vp.scale;
    Rect::from_ltrb(
        vp.x + PAD * s,
        vp.y + (TOPBAR_H + 36.0) * s,
        vp.x + vp.width - PAD * s,
        vp.y + vp.height - (FOOTER_H + 24.0) * s,
    )
}

/// Whether a list row is shown whole (`view` is its visible part). A row cut
/// by the list's top or bottom edge takes no clicks: a click on it would select
/// it and scroll the list by a row, so it could never be double-clicked to play.
fn takes_clicks(view: Rect, row: Rect) -> bool {
    view.h + 0.5 >= row.h
}

/// How many song rows fit in the list at this viewport (at least one).
pub fn visible_rows(vp: &Viewport) -> usize {
    let vp = vp.fit_to_design();
    let s = vp.scale;
    let list_h = content_rect(&vp).h;
    let step = (ROW_H + ROW_GAP) * s;
    (((list_h + ROW_GAP * s) / step).floor() as usize).max(1)
}

/// First visible row that puts `selected` in the middle of the window. Keyboard
/// moves use it, so the cursor stays centred as before.
pub fn centred_start(selected: usize, total: usize, rows: usize) -> usize {
    selected
        .saturating_sub(rows / 2)
        .min(total.saturating_sub(rows))
}

/// The first visible row for a list scrolled to `scroll`: the offset is
/// clamped to the list, then moved only as far as needed to show `selected`.
/// A click does not change `scroll`, so the rows stay under the pointer.
pub fn window_start(scroll: usize, selected: usize, total: usize, rows: usize) -> usize {
    let rows = rows.max(1);
    let max_start = total.saturating_sub(rows);
    let mut start = scroll.min(max_start);
    if selected < start {
        start = selected;
    } else if selected >= start + rows {
        start = selected + 1 - rows;
    }
    start.min(max_start)
}

/// The offset after a wheel scroll of `delta` rows (negative = up), clamped to the list.
pub fn scroll_by(scroll: usize, delta: isize, total: usize, rows: usize) -> usize {
    let max_start = total.saturating_sub(rows.max(1));
    let moved = scroll as isize + delta;
    (moved.max(0) as usize).min(max_start)
}

/// `selected` moved into the visible window `start..start + rows`. The wheel
/// moves the cursor only when it would leave the view.
pub fn clamp_into_window(selected: usize, start: usize, total: usize, rows: usize) -> usize {
    if total == 0 {
        return 0;
    }
    let last = (start + rows.max(1)).min(total) - 1;
    selected.clamp(start.min(last), last)
}

#[allow(clippy::too_many_arguments)]
fn song_list(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    f: &SelectFrame,
    list: Rect,
    s: f32,
    hs: &mut HitSink,
    jackets: &mut JacketAtlas,
    words: &WordAtlas,
) {
    let step = (ROW_H + ROW_GAP) * s;
    let rows = visible_rows(f.viewport);
    let total = f.rows.len();
    // Fractional first visible row: rows are drawn at their offset from it.
    let pos = f
        .motion
        .scroll
        .clamp(0.0, total.saturating_sub(rows) as f32);
    let row_w = list.w - 16.0 * s;

    // Rows straddling either edge of the list are cut by its clip rect.
    c.push_clip(list);
    for (slot, entry) in f
        .rows
        .iter()
        .enumerate()
        .skip(pos.floor() as usize)
        .take(rows + 1)
    {
        let mut row = Rect::new(
            list.x,
            list.y + (slot as f32 - pos) * step,
            row_w,
            ROW_H * s,
        );
        let on = slot == f.selected;
        if on {
            // The selected row indents as it is picked up.
            let indent = SELECT_INDENT * s * f.motion.emphasis;
            row.x += indent;
            row.w -= indent;
        }
        // The visible part of the row: its hover area.
        let Some(view) = row.intersect(&list) else {
            continue;
        };
        let whole = takes_clicks(view, row);
        let hot = !on && hs.hovered(view);
        let jacket = row_song_index(entry)
            .and_then(|i| f.songs.get(i))
            .and_then(|song| {
                jackets.lookup(song.picture_key(), jacket_seed(&song.title, &song.artist))
            });
        match *entry {
            SelectRow::Song(idx) => {
                let Some(song) = f.songs.get(idx) else {
                    continue;
                };
                if whole {
                    hs.add(view, HitId::ListRow(slot));
                }
                let chip = f.tables.chip(song.id);
                song_row(
                    c,
                    t,
                    sk,
                    song,
                    f.scores.best(song, f.ln_option),
                    chip.as_deref(),
                    (f.needs_body)(song.id).is_some(),
                    row,
                    on,
                    hot,
                    jacket,
                    words.get(song.picture_key()),
                    s,
                );
            }
            SelectRow::Folder { label, count, .. } => {
                if whole {
                    hs.add(view, HitId::ListRow(slot));
                }
                folder_row(c, t, sk, label, count, theme::BLUE, None, row, on, hot, s);
            }
            SelectRow::Course(course) => {
                if whole {
                    hs.add(view, HitId::ListRow(slot));
                }
                // A course not passed yet keeps a quiet strip.
                let accent = match (course.passed, course.grade) {
                    (false, _) => theme::MUTED2,
                    (true, true) => theme::GOLD,
                    (true, false) => theme::CYAN,
                };
                // The chosen variant, as a chip the arrows change.
                let chip = course
                    .variants
                    .get(course.variant)
                    .map(|(label, difficulty)| {
                        (label.as_str(), theme::level_tier(*difficulty, 0).1)
                    });
                folder_row(
                    c,
                    t,
                    sk,
                    &course.name,
                    course.charts.len(),
                    accent,
                    chip,
                    row,
                    on,
                    hot,
                    s,
                );
            }
            SelectRow::Missing {
                title,
                artist,
                symbol,
                level,
                fetch,
            } => {
                if whole {
                    hs.add(view, HitId::ListRow(slot));
                }
                missing_row(
                    c, t, sk, title, artist, symbol, level, fetch, row, on, hot, s,
                );
            }
            SelectRow::Group {
                title,
                charts,
                selected,
                labels,
            } => {
                if whole {
                    hs.add(view, HitId::ListRow(slot));
                }
                let group_words = charts
                    .get(selected)
                    .and_then(|&i| f.songs.get(i))
                    .and_then(|song| words.get(song.picture_key()));
                group_row(
                    c,
                    t,
                    sk,
                    f,
                    title,
                    charts,
                    labels,
                    selected,
                    slot,
                    row,
                    view,
                    on,
                    hot,
                    jacket,
                    group_words,
                    s,
                    hs,
                );
            }
        }
    }
    c.pop_clip();

    // Scrollbar
    if total > rows {
        let track = Rect::new(
            list.right() - 4.0 * s,
            list.y,
            3.0 * s,
            rows as f32 * step - ROW_GAP * s,
        );
        c.nine(&sk.panel_sm, track, theme::SURF2);
        let thumb_h = (track.h * rows as f32 / total as f32).max(24.0 * s);
        let thumb_y = track.y + (track.h - thumb_h) * pos / (total - rows) as f32;
        c.nine(
            &sk.panel_sm,
            Rect::new(track.x, thumb_y, track.w, thumb_h),
            theme::CYAN.with_alpha(200),
        );
    }
}

/// The song a list row shows: the song itself, or the chosen chart of a group.
fn row_song_index(row: &SelectRow) -> Option<usize> {
    match *row {
        SelectRow::Song(i) => Some(i),
        SelectRow::Group {
            charts, selected, ..
        } => charts.get(selected).copied(),
        SelectRow::Folder { .. } | SelectRow::Course(_) | SelectRow::Missing { .. } => None,
    }
}

/// Small pill with a difficulty table level (`sl3`); returns its width.
fn level_chip(
    c: &mut Canvas,
    t: &mut TextEngine,
    text: &str,
    x: f32,
    baseline: f32,
    s: f32,
) -> f32 {
    let st = TextStyle::new(11.0 * s).color(theme::PURPLE);
    let w = t.measure(c, text, &st) + 12.0 * s;
    let pill = Rect::new(x, baseline - 12.0 * s, w, 16.0 * s);
    c.fill_rect(pill, theme::PURPLE.with_alpha(36));
    c.stroke_rect(pill, s.max(1.0), theme::PURPLE.with_alpha(140));
    t.draw_in(c, text, pill, Align::Center, &st);
    w
}

#[allow(clippy::too_many_arguments)]
fn song_row(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    song: &SongMetadata,
    best: Option<&ScoreRecord>,
    table_chip: Option<&str>,
    needs_body: bool,
    row: Rect,
    on: bool,
    hot: bool,
    jacket: Option<(AtlasRegion, bool)>,
    words: Option<WordRegions>,
    s: f32,
) {
    row_background(c, sk, row, on, hot, s);
    lamp_strip(c, sk, row, best, s);
    let tx = row_jacket(
        c,
        t,
        (song.difficulty, song.play_level),
        jacket,
        &song.title,
        row,
        !is_disc_song(song),
        s,
    );
    let right_w = 112.0 * s;
    let text_w = row.right() - right_w - 16.0 * s - tx;
    // A disc song's title is its word picture when one is resident and fits
    // the column; otherwise the text title.
    title_or_word(
        c,
        t,
        row,
        &song.title,
        tx,
        text_w,
        on,
        words.and_then(|w| list_word(w, song)),
        s,
    );
    let mode = theme::mode_label(song.play_mode);
    let mode_w = t.draw(
        c,
        mode,
        tx,
        row.y + 42.0 * s,
        &caption(12.0, s).color(if on { theme::CYAN } else { theme::MUTED }),
    );
    let mut x = tx + mode_w + 8.0 * s;
    if let Some(chip) = table_chip {
        x += level_chip(c, t, chip, x, row.y + 42.0 * s, s) + 8.0 * s;
    }
    if needs_body {
        let st = caption(12.0, s).color(theme::ORANGE);
        t.draw(c, strings::NEEDS_BODY_TAG(), x, row.y + 42.0 * s, &st);
    }
    row_record(c, t, sk, best, row, right_w, s);
}

/// The frame of a list row: a lit row when it is the highlight, else the
/// background (the hover tint when the pointer is over it).
fn row_background(c: &mut Canvas, sk: &Skin, row: Rect, on: bool, hot: bool, s: f32) {
    if on {
        c.halo(&sk.shadow, row, theme::WHITE.with_alpha(200));
        c.nine(&sk.panel, row, theme::SURF3);
        c.push_clip(row);
        c.fill_rect_hgradient(
            Rect::new(row.x, row.y, row.w * 0.6, row.h),
            theme::CYAN.with_alpha(40),
            theme::CYAN.with_alpha(0),
        );
        c.pop_clip();
        c.nine(&sk.panel_outline, row, theme::CYAN.with_alpha(200));
        c.set_additive(true);
        c.sprite_centered(
            sk.glow,
            row.x,
            row.y + row.h / 2.0,
            80.0 * s,
            120.0 * s,
            theme::CYAN.with_alpha(110),
        );
        c.set_additive(false);
    } else {
        let bg = if hot { theme::SURF2 } else { theme::SURF1 };
        c.nine(&sk.panel, row, bg.with_alpha(220));
    }
}

/// The clear lamp: a strip on the row's left edge (IIDX convention). A row
/// without a record shows a dim strip.
fn lamp_strip(c: &mut Canvas, sk: &Skin, row: Rect, best: Option<&ScoreRecord>, s: f32) {
    // Clear lamp: a strip on the left edge (IIDX convention).
    let (_, lamp) = theme::clear_lamp(best.map(|b| b.clear_type));
    let lamp = if best.is_some() { lamp } else { theme::LINE };
    c.nine(
        &sk.panel_sm,
        Rect::new(row.x + 6.0 * s, row.y + 10.0 * s, 4.0 * s, row.h - 20.0 * s),
        lamp,
    );
}

/// Side of a list row's jacket at 1280×720, in layout units (the row is 52).
const JACKET_PX: f32 = 44.0;

/// The row's jacket at its left: the song's artwork, or its procedural
/// placeholder with the title's first letter. The level badge sits on the
/// jacket's lower-right corner, coloured by difficulty. Returns the x where the
/// title starts.
#[allow(clippy::too_many_arguments)]
fn row_jacket(
    c: &mut Canvas,
    t: &mut TextEngine,
    (difficulty, level): (Option<u32>, u32),
    jacket: Option<(AtlasRegion, bool)>,
    title: &str,
    row: Rect,
    show_art: bool,
    s: f32,
) -> f32 {
    let (_, diff) = theme::level_tier(difficulty, level);
    let j = Rect::new(
        row.x + 20.0 * s,
        row.y + (row.h - JACKET_PX * s) / 2.0,
        JACKET_PX * s,
        JACKET_PX * s,
    );
    // A disc song has no jacket on the list (its picture is on the detail
    // panel): the level badge stays where the jacket was.
    if show_art {
        c.fill_rect(j, theme::SURF3);
    }
    if let (true, Some((region, placeholder))) = (show_art, jacket) {
        let whole = Rect::new(0.0, 0.0, THUMB_PX as f32, THUMB_PX as f32);
        c.sprite_sub(region, whole, j, theme::WHITE);
        if placeholder {
            if let Some(first) = title.chars().next() {
                let letter: String = first.to_uppercase().collect();
                t.draw_in(
                    c,
                    &letter,
                    j,
                    Align::Center,
                    &TextStyle::new(22.0 * s)
                        .bold()
                        .color(theme::WHITE.with_alpha(230)),
                );
            }
        }
    }

    let badge = Rect::new(
        j.right() - 18.0 * s,
        j.bottom() - 12.0 * s,
        26.0 * s,
        16.0 * s,
    );
    // Single quads only: a row's jacket must stay cheap in vertices, or the
    // list splits into more batches (see `MAX_BATCH_VERTICES`).
    c.fill_rect(badge, theme::BG.with_alpha(230));
    c.fill_rect(
        Rect::new(badge.x, badge.bottom() - 2.0 * s, badge.w, 2.0 * s),
        diff,
    );
    t.draw_in(
        c,
        &level.to_string(),
        badge,
        Align::Center,
        &TextStyle::new(11.0 * s).bold().color(diff),
    );

    j.right() + 12.0 * s
}

/// Whether a song is read from a game disc (its picture is the disc's, not a
/// folder's jacket).
fn is_disc_song(song: &SongMetadata) -> bool {
    matches!(
        SongAddress::parse(&song.file_path),
        SongAddress::Disc { .. }
    )
}

/// The picture a list row shows as its title: the small title, or on pop'n
/// and GFDM discs the title picture (pop'n's banner). IIDX 3rd to 8th style
/// draw the row title in a font from the record's text, so their big title
/// picture is left to the detail panel and the row draws the text title.
fn list_word(w: WordRegions, song: &SongMetadata) -> Option<AtlasRegion> {
    w.small_title
        .or(w.title.filter(|_| w.popn || is_gfdm_song(song)))
}

/// Whether a song is a GuitarFreaks & DrumMania disc chart, whose list shows
/// the title picture.
fn is_gfdm_song(song: &SongMetadata) -> bool {
    matches!(
        SongAddress::parse(&song.file_path),
        SongAddress::Disc { chart, .. } if chart.starts_with("gfdm/")
    )
}

/// The row title: its word picture when one is given and fits `text_w`,
/// else the text cut to `text_w`.
#[allow(clippy::too_many_arguments)]
fn title_or_word(
    c: &mut Canvas,
    t: &mut TextEngine,
    row: Rect,
    text: &str,
    tx: f32,
    text_w: f32,
    on: bool,
    word: Option<AtlasRegion>,
    s: f32,
) {
    // List titles are drawn at one height, so a picture and its text fallback
    // take the same space.
    let list_h = 18.0 * s;
    let width = |r: &AtlasRegion| list_h * r.w as f32 / r.h as f32;
    let word = word.filter(|r| text_w >= width(r));
    match word {
        Some(region) => {
            let tint = if on {
                theme::TEXT
            } else {
                theme::TEXT.with_alpha(215)
            };
            let dst = Rect::new(tx, row.y + 8.0 * s, width(&region), list_h);
            c.sprite(region, dst, tint);
        }
        None => row_title(c, t, row, text, tx, text_w, on, s),
    }
}

/// The row title on one line, cut to `text_w`.
#[allow(clippy::too_many_arguments)]
fn row_title(
    c: &mut Canvas,
    t: &mut TextEngine,
    row: Rect,
    text: &str,
    tx: f32,
    text_w: f32,
    on: bool,
    s: f32,
) {
    let title_st = TextStyle::new(18.0 * s).bold().color(if on {
        theme::TEXT
    } else {
        theme::TEXT.with_alpha(215)
    });
    let shown = t.fit(c, text, text_w, &title_st).into_owned();
    t.draw(c, &shown, tx, row.y + 24.0 * s, &title_st);
}

/// The right column of a row: the personal best's rank and rate bar. A row
/// without a record draws nothing here.
fn row_record(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    best: Option<&ScoreRecord>,
    row: Rect,
    right_w: f32,
    s: f32,
) {
    // Personal best: rank + score-rate bar, or "NO PLAY".
    let rx = row.right() - right_w - 16.0 * s;
    // An unplayed row stays quiet: its lamp strip is already dim, and the
    // right side stays empty so the played rows stand out.
    if let Some(b) = best {
        let (rank, rank_col) = theme::rank(b.accuracy_rate());
        t.draw_in(
            c,
            rank,
            Rect::new(rx, row.y + 8.0 * s, right_w, 22.0 * s),
            Align::Right,
            &TextStyle::new(16.0 * s).bold().color(rank_col),
        );
        let bar = Rect::new(rx, row.y + 36.0 * s, right_w, 4.0 * s);
        c.nine(&sk.panel_sm, bar, theme::LINE);
        let rate = (b.accuracy_rate() / 100.0).clamp(0.0, 1.0) as f32;
        c.nine(
            &sk.panel_sm,
            Rect::new(bar.x, bar.y, bar.w * rate, bar.h),
            rank_col,
        );
    }
}

/// A chart chip on a group row or in the detail tabs' text: `7K 12` in the
/// level's tier colour. The chosen chart is filled. Returns its width.
// Draw helper: arguments are passed flat, as in the other chip helpers.
#[allow(clippy::too_many_arguments)]
fn chart_chip(
    c: &mut Canvas,
    t: &mut TextEngine,
    text: &str,
    x: f32,
    baseline: f32,
    col: ColorRgba,
    on: bool,
    s: f32,
) -> f32 {
    let st = TextStyle::new(11.0 * s).color(if on { theme::TEXT } else { col });
    let w = t.measure(c, text, &st) + 12.0 * s;
    let pill = Rect::new(x, baseline - 12.0 * s, w, 16.0 * s);
    c.fill_rect(pill, col.with_alpha(if on { 90 } else { 24 }));
    c.stroke_rect(pill, s.max(1.0), col.with_alpha(if on { 255 } else { 110 }));
    t.draw_in(c, text, pill, Align::Center, &st);
    w
}

/// Width reserved for the "+N" count of the chips a group row cannot show, in 1× units.
const MORE_CHIP_W: f32 = 30.0;

/// The width `chart_chip` draws `text` at.
fn chart_chip_width(c: &mut Canvas, t: &mut TextEngine, text: &str, s: f32) -> f32 {
    let st = TextStyle::new(11.0 * s);
    t.measure(c, text, &st) + 12.0 * s
}

/// The run of chips `[lo, hi)` a row of `budget` width shows: it starts at
/// `chosen` and grows to either side while the next chip still fits.
fn chip_window(widths: &[f32], chosen: usize, gap: f32, budget: f32) -> (usize, usize) {
    if widths.is_empty() {
        return (0, 0);
    }
    let (mut lo, mut hi) = (chosen, chosen + 1);
    let mut used = widths[chosen];
    loop {
        if hi < widths.len() && used + gap + widths[hi] <= budget {
            used += gap + widths[hi];
            hi += 1;
        } else if lo > 0 && used + gap + widths[lo - 1] <= budget {
            lo -= 1;
            used += gap + widths[lo];
        } else {
            return (lo, hi);
        }
    }
}

/// A group row: the group's title, one chip per chart (the chosen one filled)
/// and the chosen chart's artist, badge, lamp and record. Each chip is a hit
/// region that picks its chart.
#[allow(clippy::too_many_arguments)]
fn group_row(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    f: &SelectFrame,
    title: &str,
    charts: &[usize],
    labels: &[String],
    selected: usize,
    slot: usize,
    row: Rect,
    view: Rect,
    on: bool,
    hot: bool,
    jacket: Option<(AtlasRegion, bool)>,
    words: Option<WordRegions>,
    s: f32,
    hs: &mut HitSink,
) {
    let Some(song) = charts.get(selected).and_then(|&i| f.songs.get(i)) else {
        return;
    };
    let best = f.scores.best(song, f.ln_option);
    row_background(c, sk, row, on, hot, s);
    lamp_strip(c, sk, row, best, s);
    let tx = row_jacket(
        c,
        t,
        (song.difficulty, song.play_level),
        jacket,
        title,
        row,
        !is_disc_song(song),
        s,
    );
    let right_w = 112.0 * s;
    let text_w = row.right() - right_w - 16.0 * s - tx;
    title_or_word(
        c,
        t,
        row,
        title,
        tx,
        text_w,
        on,
        words.and_then(|w| list_word(w, song)),
        s,
    );

    // Chips on the second line, then the chosen chart's artist. Only the chips
    // that fit the row are drawn, the chosen one always among them; the rest
    // are counted as "+N", so a song with many charts never runs past the row.
    let base = row.y + 42.0 * s;
    let gap = 6.0 * s;
    let room = row.right() - right_w - 16.0 * s - tx;
    let n = charts.len().min(labels.len());
    let widths: Vec<f32> = labels[..n]
        .iter()
        .map(|text| chart_chip_width(c, t, text, s))
        .collect();
    let all: f32 = widths.iter().sum::<f32>() + gap * n.saturating_sub(1) as f32;
    let budget = if all <= room {
        room
    } else {
        room - MORE_CHIP_W * s
    };
    let (lo, hi) = chip_window(&widths, selected.min(n.saturating_sub(1)), gap, budget);
    let mut ax = tx;
    for pos in lo..hi {
        let Some(chart) = f.songs.get(charts[pos]) else {
            continue;
        };
        let (_, col) = theme::level_tier(chart.difficulty, chart.play_level);
        let w = chart_chip(c, t, &labels[pos], ax, base, col, pos == selected, s);
        // Chips take clicks only when the whole row is shown (see `takes_clicks`).
        if takes_clicks(view, row) {
            if let Some(visible) = Rect::new(ax, base - 12.0 * s, w, 16.0 * s).intersect(&view) {
                hs.add(visible, HitId::ChartTab { row: slot, pos });
            }
        }
        ax += w + gap;
    }
    if hi - lo < n {
        let more = format!("+{}", n - (hi - lo));
        let st = caption(12.0, s).color(theme::MUTED);
        t.draw(c, &more, ax, base, &st);
    }
    row_record(c, t, sk, best, row, right_w, s);
}

/// The difficulty tabs of a group, in a strip at the top of the detail panel.
/// Each tab is a hit region that picks its chart.
fn chart_tabs(
    c: &mut Canvas,
    t: &mut TextEngine,
    f: &SelectFrame,
    tabs: ChartTabs,
    strip: Rect,
    s: f32,
    hs: &mut HitSink,
) {
    let colors: Vec<ColorRgba> = tabs
        .charts
        .iter()
        .map(|&i| match f.songs.get(i) {
            Some(chart) => theme::level_tier(chart.difficulty, chart.play_level).1,
            None => theme::MUTED,
        })
        .collect();
    let labels: Vec<&str> = tabs.labels.iter().map(String::as_str).collect();
    tab_strip(
        c,
        t,
        &labels,
        &colors,
        tabs.selected,
        tabs.row,
        strip,
        s,
        hs,
    );
}

/// A strip of tabs, one per label in its color, the `selected` one lit. Each
/// is a hit region that picks its position on list row `row`.
#[allow(clippy::too_many_arguments)]
fn tab_strip(
    c: &mut Canvas,
    t: &mut TextEngine,
    labels: &[&str],
    colors: &[ColorRgba],
    selected: usize,
    row: usize,
    strip: Rect,
    s: f32,
    hs: &mut HitSink,
) {
    // Only the tabs that fit the strip are drawn, the chosen one always among
    // them; the rest are counted as "+N" (as the chips on a group row are).
    let gap = 6.0 * s;
    let n = labels.len().min(colors.len());
    let tab_st = |on: bool| caption(12.0, s).color(if on { theme::TEXT } else { theme::MUTED });
    let widths: Vec<f32> = labels[..n]
        .iter()
        .map(|text| t.measure(c, text, &tab_st(false)) + 24.0 * s)
        .collect();
    let all: f32 = widths.iter().sum::<f32>() + gap * n.saturating_sub(1) as f32;
    let budget = if all <= strip.w {
        strip.w
    } else {
        strip.w - MORE_CHIP_W * s
    };
    let (lo, hi) = chip_window(&widths, selected.min(n.saturating_sub(1)), gap, budget);
    let mut x = strip.x;
    for pos in lo..hi {
        let col = colors[pos];
        let on = pos == selected;
        let st = tab_st(on);
        let w = widths[pos];
        let rect = Rect::new(x, strip.y, w, strip.h);
        c.fill_rect(rect, if on { col.with_alpha(70) } else { theme::SURF2 });
        c.stroke_rect(rect, s.max(1.0), if on { col } else { theme::LINE });
        if on {
            c.fill_rect(
                Rect::new(rect.x, rect.bottom() - 3.0 * s, rect.w, 3.0 * s),
                col,
            );
        }
        t.draw_in(c, labels[pos], rect, Align::Center, &st);
        hs.add(rect, HitId::ChartTab { row, pos });
        x += w + gap;
    }
    if hi - lo < n {
        let more = format!("+{}", n - (hi - lo));
        let st = caption(12.0, s).color(theme::MUTED);
        t.draw(c, &more, x, strip.y + strip.h * 0.7, &st);
    }
}

/// A folder row: the same height as a song row, with an accent strip, the
/// name, the song count and a chevron that says it opens. A course row with
/// variants shows the chosen one as a `chip` before the count.
#[allow(clippy::too_many_arguments)]
fn folder_row(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    label: &str,
    count: usize,
    accent: ColorRgba,
    chip: Option<(&str, ColorRgba)>,
    row: Rect,
    on: bool,
    hot: bool,
    s: f32,
) {
    if on {
        c.halo(&sk.shadow, row, theme::WHITE.with_alpha(200));
        c.nine(&sk.panel, row, theme::SURF3);
        c.nine(&sk.panel_outline, row, theme::CYAN.with_alpha(200));
    } else {
        let bg = if hot { theme::SURF2 } else { theme::SURF1 };
        c.nine(&sk.panel, row, bg.with_alpha(220));
    }
    // Folder accent: a strip on the left, in the folder color (not the level tier colors).
    c.nine(
        &sk.panel_sm,
        Rect::new(row.x + 6.0 * s, row.y + 10.0 * s, 4.0 * s, row.h - 20.0 * s),
        accent,
    );

    let chevron = 14.0 * s;
    // A folder of courses only (a game disc's course table) holds no songs
    // and shows no count; every other folder has songs.
    let count_text = if count == 0 {
        String::new()
    } else {
        strings::fill(strings::FOLDER_SONGS(), &[&thousands(count as u32)])
    };
    let count_w = t.measure(c, &count_text, &caption(12.0, s));
    let chip_w = chip.map_or(0.0, |(text, _)| chart_chip_width(c, t, text, s) + 12.0 * s);
    let name_x = row.x + 24.0 * s;
    let name_w = row.w - (name_x - row.x) - count_w - chip_w - chevron - 32.0 * s;
    let name_st = TextStyle::new(16.0 * s).bold().color(if on {
        theme::TEXT
    } else {
        theme::TEXT.with_alpha(215)
    });
    let name = t.fit(c, label, name_w.max(0.0), &name_st).into_owned();
    t.draw(c, &name, name_x, row.y + row.h / 2.0 + 6.0 * s, &name_st);

    let count_x = row.right() - chevron - 12.0 * s - count_w;
    if let Some((text, col)) = chip {
        let x = count_x - chip_w;
        chart_chip(c, t, text, x, row.y + row.h / 2.0 + 4.0 * s, col, on, s);
    }
    t.draw(
        c,
        &count_text,
        count_x,
        row.y + row.h / 2.0 + 5.0 * s,
        &caption(12.0, s).color(if on { theme::CYAN } else { theme::MUTED }),
    );
    c.sprite(
        sk.icons.chevron_right,
        Rect::new(
            row.right() - chevron - 8.0 * s,
            row.y + (row.h - chevron) / 2.0,
            chevron,
            chevron,
        ),
        if on { theme::CYAN } else { theme::MUTED },
    );
}

/// A difficulty table entry the library lacks: a quiet row with its title,
/// artist and table level, and a 없음 tag where a song's record would be.
#[allow(clippy::too_many_arguments)]
fn missing_row(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    title: &str,
    artist: &str,
    symbol: &str,
    level: &str,
    fetch: Option<MissingFetch>,
    row: Rect,
    on: bool,
    hot: bool,
    s: f32,
) {
    row_background(c, sk, row, on, hot, s);
    c.nine(
        &sk.panel_sm,
        Rect::new(row.x + 6.0 * s, row.y + 10.0 * s, 4.0 * s, row.h - 20.0 * s),
        if fetch.is_some() {
            theme::CYAN
        } else {
            theme::LINE
        },
    );
    let tag_text;
    let tag: &str = match fetch {
        None => strings::MISSING_TAG(),
        Some(MissingFetch::Finding) => strings::FETCH_ROW_FINDING(),
        Some(MissingFetch::Fetching(Some(share))) => {
            tag_text = format!("{} {}%", strings::FETCH_ROW_GETTING(), share);
            &tag_text
        }
        Some(MissingFetch::Fetching(None)) => strings::FETCH_ROW_GETTING(),
        Some(MissingFetch::Installing) => strings::FETCH_ROW_INSTALLING(),
        Some(MissingFetch::Cancelling) => strings::FETCH_ROW_CANCELLING(),
    };
    let tag_st = caption(12.0, s).color(if fetch.is_some() {
        theme::CYAN
    } else {
        theme::MUTED
    });
    let tag_w = t.measure(c, tag, &tag_st);
    if let Some(f) = fetch {
        // A thin bar along the row's foot: the share downloaded, full once
        // it installs.
        let share = match f {
            MissingFetch::Fetching(Some(share)) => f32::from(share.min(100)) / 100.0,
            MissingFetch::Installing => 1.0,
            _ => 0.0,
        };
        let track = Rect::new(
            row.x + 24.0 * s,
            row.bottom() - 7.0 * s,
            row.w - 48.0 * s,
            3.0 * s,
        );
        c.fill_rect(track, theme::LINE);
        if share > 0.0 {
            c.fill_rect(
                Rect::new(track.x, track.y, track.w * share, track.h),
                theme::CYAN,
            );
        }
    }
    let tx = row.x + 24.0 * s;
    let text_w = row.right() - tx - tag_w - 32.0 * s;
    let title_st = TextStyle::new(16.0 * s).bold().color(if on {
        theme::TEXT.with_alpha(200)
    } else {
        theme::MUTED
    });
    let shown = t.fit(c, title, text_w.max(0.0), &title_st).into_owned();
    t.draw(c, &shown, tx, row.y + 24.0 * s, &title_st);
    let chip = format!("{symbol}{level}");
    let chip_w = level_chip(c, t, &chip, tx, row.y + 42.0 * s, s);
    let artist_st = caption(12.0, s).color(theme::MUTED2);
    let artist_x = tx + chip_w + 8.0 * s;
    let artist = t
        .fit(c, artist, (text_w - chip_w - 8.0 * s).max(0.0), &artist_st)
        .into_owned();
    t.draw(c, &artist, artist_x, row.y + 42.0 * s, &artist_st);
    t.draw(
        c,
        tag,
        row.right() - tag_w - 16.0 * s,
        row.y + row.h / 2.0 + 5.0 * s,
        &tag_st,
    );
}

/// The detail panel of a table entry the library lacks: what it is, and that
/// it is not in the library.
#[allow(clippy::too_many_arguments)]
fn missing_panel(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    title: &str,
    artist: &str,
    symbol: &str,
    level: &str,
    panel: Rect,
    s: f32,
) {
    c.halo(&sk.shadow, panel, theme::WHITE.with_alpha(160));
    c.nine(&sk.panel_lg, panel, theme::SURF1.with_alpha(235));
    let inner = panel.inset(24.0 * s);
    let name_st = TextStyle::new(30.0 * s).bold().color(theme::TEXT);
    let name = t.fit(c, title, inner.w, &name_st).into_owned();
    t.draw(c, &name, inner.x, inner.y + 40.0 * s, &name_st);
    let artist_st = TextStyle::new(16.0 * s).color(theme::MUTED);
    let artist = t.fit(c, artist, inner.w, &artist_st).into_owned();
    t.draw(c, &artist, inner.x, inner.y + 70.0 * s, &artist_st);
    level_chip(
        c,
        t,
        &format!("{symbol}{level}"),
        inner.x,
        inner.y + 100.0 * s,
        s,
    );
    t.draw_in(
        c,
        strings::MISSING_HINT(),
        Rect::new(inner.x, inner.y + 124.0 * s, inner.w, 20.0 * s),
        Align::Left,
        &TextStyle::new(13.0 * s).color(theme::MUTED),
    );
}

/// The detail panel of a highlighted folder: its name, song count, how to open
/// it, and the clear lamp breakdown of its songs.
#[allow(clippy::too_many_arguments)]
fn folder_panel(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    label: &str,
    count: usize,
    lamps: &[usize; LAMP_COUNT],
    panel: Rect,
    s: f32,
) {
    c.halo(&sk.shadow, panel, theme::WHITE.with_alpha(160));
    c.nine(&sk.panel_lg, panel, theme::SURF1.with_alpha(235));
    let inner = panel.inset(24.0 * s);
    let name_st = TextStyle::new(30.0 * s).bold().color(theme::TEXT);
    let name = t.fit(c, label, inner.w, &name_st).into_owned();
    t.draw(c, &name, inner.x, inner.y + 40.0 * s, &name_st);
    if count > 0 {
        t.draw(
            c,
            &strings::fill(strings::FOLDER_SONGS(), &[&thousands(count as u32)]),
            inner.x,
            inner.y + 80.0 * s,
            &TextStyle::new(16.0 * s).bold().color(theme::CYAN),
        );
    }
    t.draw_in(
        c,
        strings::FOLDER_OPEN_HINT(),
        Rect::new(inner.x, inner.y + 120.0 * s, inner.w, 20.0 * s),
        Align::Left,
        &TextStyle::new(13.0 * s).color(theme::MUTED),
    );
    lamp_breakdown(
        c,
        t,
        sk,
        lamps,
        Rect::new(inner.x, inner.y + 164.0 * s, inner.w, inner.h - 164.0 * s),
        s,
    );
}

/// A course: its kind, name and charts in order (missing ones marked), and
/// why it cannot start, if it cannot.
#[allow(clippy::too_many_arguments)]
fn course_panel(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    course: &CourseView,
    words: &WordAtlas,
    row: usize,
    panel: Rect,
    s: f32,
    hs: &mut HitSink,
) {
    c.halo(&sk.shadow, panel, theme::WHITE.with_alpha(160));
    c.nine(&sk.panel_lg, panel, theme::SURF1.with_alpha(235));
    let inner = panel.inset(24.0 * s);
    // A course's variants take a strip at the top, as a group's charts do.
    let inner = if course.variants.len() > 1 {
        let strip = Rect::new(inner.x, inner.y, inner.w, 22.0 * s);
        let labels: Vec<&str> = course.variants.iter().map(|(l, _)| l.as_str()).collect();
        let colors: Vec<ColorRgba> = course
            .variants
            .iter()
            .map(|(_, d)| theme::level_tier(*d, 0).1)
            .collect();
        tab_strip(c, t, &labels, &colors, course.variant, row, strip, s, hs);
        Rect::from_ltrb(
            inner.x,
            strip.bottom() + 12.0 * s,
            inner.right(),
            inner.bottom(),
        )
    } else {
        inner
    };
    let kind = if course.grade {
        strings::COURSE_DAN()
    } else {
        strings::COURSE_PLAIN()
    };
    let accent = if course.grade {
        theme::GOLD
    } else {
        theme::CYAN
    };
    t.draw(
        c,
        kind,
        inner.x,
        inner.y + 12.0 * s,
        &caption(12.0, s).color(accent),
    );
    let name_st = TextStyle::new(30.0 * s).bold().color(theme::TEXT);
    let name = t.fit(c, &course.name, inner.w, &name_st).into_owned();
    t.draw(c, &name, inner.x, inner.y + 50.0 * s, &name_st);

    let mut y = inner.y + 96.0 * s;
    for (i, (title, owned)) in course.charts.iter().enumerate() {
        let stage = format!("STAGE {}", i + 1);
        t.draw(c, &stage, inner.x, y, &caption(12.0, s).color(theme::MUTED));
        let text = if *owned {
            title.clone()
        } else if title.is_empty() {
            strings::COURSE_CHART_MISSING().to_string()
        } else {
            format!("{title} {}", strings::COURSE_CHART_MISSING())
        };
        let st =
            TextStyle::new(16.0 * s)
                .bold()
                .color(if *owned { theme::TEXT } else { theme::RED });
        let x = inner.x + 72.0 * s;
        let word = course
            .pictures
            .get(i)
            .copied()
            .flatten()
            .filter(|_| *owned)
            .and_then(|key| words.get(key)?.title);
        match word {
            Some(region) => {
                let (w, h) = crate::words::drawn_size(region, 18.0 * s, inner.right() - x);
                c.sprite(region, Rect::new(x, y + 3.0 * s - h, w, h), theme::TEXT);
            }
            None => {
                let text = t.fit(c, &text, inner.right() - x, &st).into_owned();
                t.draw(c, &text, x, y, &st);
            }
        }
        y += 32.0 * s;
    }

    let mut notes = Vec::new();
    if let Some(best) = &course.best {
        notes.push((best.clone(), accent));
    }
    if !course.playable() {
        notes.push((strings::COURSE_CANNOT_START().to_string(), theme::RED));
    }
    if !course.unsupported.is_empty() {
        notes.push((
            strings::fill(strings::COURSE_UNSUPPORTED(), &[&course.unsupported]),
            theme::ORANGE,
        ));
    }
    for (note, color) in notes {
        y += 8.0 * s;
        t.draw_in(
            c,
            &note,
            Rect::new(inner.x, y - 14.0 * s, inner.w, 20.0 * s),
            Align::Left,
            &TextStyle::new(13.0 * s).color(color),
        );
        y += 20.0 * s;
    }
}

/// The clear lamp breakdown: a stacked bar of the songs per lamp, then one
/// row per lamp with its count. Lamp colours are the theme's lamp colours.
fn lamp_breakdown(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    lamps: &[usize; LAMP_COUNT],
    area: Rect,
    s: f32,
) {
    let total: usize = lamps.iter().sum();
    if total == 0 {
        return;
    }
    t.draw(
        c,
        strings::FOLDER_LAMP(),
        area.x,
        area.y + 12.0 * s,
        &caption(12.0, s).color(theme::MUTED),
    );
    let bar = Rect::new(area.x, area.y + 22.0 * s, area.w, 10.0 * s);
    c.nine(&sk.panel_sm, bar, theme::SURF2);
    let mut x = bar.x;
    for (&n, lamp) in lamps.iter().zip(LAMP_ROWS) {
        if n == 0 || total == 0 {
            continue;
        }
        let w = bar.w * n as f32 / total as f32;
        c.fill_rect(Rect::new(x, bar.y, w, bar.h), lamp_colour(lamp));
        x += w;
    }
    for (i, (&n, lamp)) in lamps.iter().zip(LAMP_ROWS).enumerate() {
        let y = bar.bottom() + 14.0 * s + i as f32 * 20.0 * s;
        let col = lamp_colour(lamp);
        c.fill_rect(Rect::new(area.x, y + 3.0 * s, 4.0 * s, 12.0 * s), col);
        let name = match lamp {
            Some(_) => theme::clear_lamp(lamp).0,
            None => strings::NO_PLAY(),
        };
        let name_col = if n == 0 {
            theme::MUTED2
        } else {
            theme::TEXT.with_alpha(215)
        };
        t.draw(
            c,
            name,
            area.x + 14.0 * s,
            y + 14.0 * s,
            &TextStyle::new(13.0 * s).color(name_col),
        );
        t.draw_in(
            c,
            &thousands(n as u32),
            Rect::new(area.x, y, area.w, 18.0 * s),
            Align::Right,
            &TextStyle::new(13.0 * s).bold().color(if n == 0 {
                theme::MUTED2
            } else {
                theme::TEXT
            }),
        );
    }
}

/// The colour of a lamp row (the theme's clear lamp colour; no record is dim).
fn lamp_colour(lamp: Option<ClearType>) -> ColorRgba {
    theme::clear_lamp(lamp).1
}

fn empty_state(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    f: &SelectFrame,
    area: Rect,
    s: f32,
    hs: &mut HitSink,
) {
    let (head, hint) = if !f.search.is_empty() {
        (
            strings::fill(strings::NO_MATCH(), &[f.search]),
            strings::SEARCH_HINT(),
        )
    } else if f.filter.active {
        (
            strings::FILTER_NO_MATCH().to_string(),
            strings::FILTER_EMPTY_HINT(),
        )
    } else {
        (strings::EMPTY_FOLDER().to_string(), strings::EMPTY_HINT())
    };
    let cy = area.y + area.h * 0.42;
    let head_st = TextStyle::new(22.0 * s).bold().color(theme::TEXT);
    let head = t.fit(c, &head, area.w, &head_st).into_owned();
    t.draw_in(
        c,
        &head,
        Rect::new(area.x, cy - 20.0 * s, area.w, 30.0 * s),
        Align::Center,
        &head_st,
    );
    t.draw_in(
        c,
        hint,
        Rect::new(area.x, cy + 16.0 * s, area.w, 20.0 * s),
        Align::Center,
        &TextStyle::new(13.0 * s).color(theme::MUTED),
    );
    if f.filter.active {
        let w = 120.0 * s;
        let r = Rect::new(area.x + (area.w - w) / 2.0, cy + 46.0 * s, w, 28.0 * s);
        hs.add(r, HitId::FilterReset);
        let hot = hs.hovered(r);
        chip_frame(c, sk, r, false, hot, false, s);
        t.draw_in(
            c,
            strings::FILTER_RESET(),
            r,
            Align::Center,
            &TextStyle::new(12.0 * s)
                .bold()
                .color(if hot { theme::TEXT } else { theme::MUTED }),
        );
    }
}

// ---------------------------------------------------------------------------
// Detail panel
// ---------------------------------------------------------------------------

/// The first-run guide, in the list area of an empty library: the ways to add
/// songs (the second one is a drop, so it has no button). The library rescans on its own when the window regains focus.
fn first_run_guide(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    area: Rect,
    s: f32,
    hs: &mut HitSink,
) {
    // The panel ends where its content does; a step without a button is a shorter row.
    let rows = [true, false];
    let content: f32 = rows
        .iter()
        .map(|b| if *b { 84.0 } else { 52.0 })
        .sum::<f32>()
        + 96.0
        + 24.0;
    let area = Rect::new(area.x, area.y, area.w, (content * s).min(area.h));
    c.nine(&sk.panel_lg, area, theme::SURF1.with_alpha(235));
    let inner = area.inset(24.0 * s);
    t.draw(
        c,
        strings::GUIDE_TITLE(),
        inner.x,
        inner.y + 30.0 * s,
        &TextStyle::new(22.0 * s).bold().color(theme::TEXT),
    );
    t.draw(
        c,
        strings::GUIDE_LEAD(),
        inner.x,
        inner.y + 60.0 * s,
        &TextStyle::new(13.0 * s).color(theme::MUTED),
    );
    // (step text, button label and the action it records, keycap of the button)
    type Step = (
        &'static str,
        Option<(&'static str, HitId, Option<&'static str>)>,
    );
    let steps: [Step; 2] = [
        (
            strings::GUIDE_LINK(),
            Some((strings::GUIDE_BTN_LINK(), HitId::LinkFolder, None)),
        ),
        (strings::GUIDE_DROP(), None),
    ];
    let mut y = inner.y + 96.0 * s;
    for (i, (text, button)) in steps.into_iter().enumerate() {
        let badge = Rect::new(inner.x, y, 26.0 * s, 26.0 * s);
        c.nine(&sk.panel_sm, badge, theme::CYAN.with_alpha(40));
        t.draw_in(
            c,
            &(i + 1).to_string(),
            badge,
            Align::Center,
            &TextStyle::new(14.0 * s).bold().color(theme::CYAN),
        );
        t.draw(
            c,
            text,
            inner.x + 38.0 * s,
            y + 18.0 * s,
            &TextStyle::new(14.0 * s).color(theme::TEXT.with_alpha(215)),
        );
        if let Some((label, id, key)) = button {
            guide_button(
                c,
                t,
                sk,
                hs,
                Rect::new(inner.x + 38.0 * s, y + 32.0 * s, 210.0 * s, 32.0 * s),
                label,
                id,
                key,
                i == 0,
                s,
            );
        }
        y += if button.is_some() { 84.0 } else { 52.0 } * s;
    }
}

/// A button of the first-run guide: records `id`, and shows its keycap when it has one.
#[allow(clippy::too_many_arguments)]
fn guide_button(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    hs: &mut HitSink,
    r: Rect,
    label: &str,
    id: HitId,
    key: Option<&str>,
    primary: bool,
    s: f32,
) {
    hs.add(r, id);
    let hot = hs.hovered(r);
    chip_frame(c, sk, r, primary, hot, false, s);
    let st = TextStyle::new(12.0 * s).bold().color(if hot || primary {
        theme::TEXT
    } else {
        theme::TEXT.with_alpha(200)
    });
    match key {
        None => {
            t.draw_in(c, label, r, Align::Center, &st);
        }
        Some(key) => {
            let lw = t.measure(c, label, &st);
            let kw = keycap_width(c, t, key, s);
            let x = r.x + (r.w - lw - kw - 10.0 * s) / 2.0;
            t.draw_in(c, label, Rect::new(x, r.y, lw + 1.0, r.h), Align::Left, &st);
            keycap(
                c,
                t,
                sk,
                key,
                Rect::new(
                    x + lw + 10.0 * s,
                    r.y + (r.h - 20.0 * s) / 2.0,
                    kw,
                    20.0 * s,
                ),
                s,
            );
        }
    }
}

/// "PREVIEW" pill with a small level meter in the jacket's lower-left corner.
fn preview_badge(c: &mut Canvas, t: &mut TextEngine, jacket: Rect, secs: f32, s: f32) {
    let pill = Rect::new(
        jacket.x + 8.0 * s,
        jacket.bottom() - 28.0 * s,
        86.0 * s,
        20.0 * s,
    );
    c.fill_rect(pill, theme::BG.with_alpha(205));
    c.stroke_rect(pill, s.max(1.0), theme::CYAN.with_alpha(110));
    let (bar_w, gap, floor) = (3.0 * s, 2.0 * s, pill.bottom() - 5.0 * s);
    for i in 0..4 {
        let phase = secs * 7.0 + i as f32 * 1.7;
        let h = (3.0 + 8.0 * (0.5 + 0.5 * phase.sin())) * s;
        c.fill_rect(
            Rect::new(
                pill.x + 7.0 * s + i as f32 * (bar_w + gap),
                floor - h,
                bar_w,
                h,
            ),
            theme::CYAN,
        );
    }
    t.draw(
        c,
        strings::PREVIEW(),
        pill.x + 30.0 * s,
        pill.bottom() - 6.0 * s,
        &TextStyle::new(11.0 * s).color(theme::CYAN),
    );
}

#[allow(clippy::too_many_arguments)]
fn detail_panel(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    f: &SelectFrame,
    song: &SongMetadata,
    panel: Rect,
    tabs: Option<ChartTabs>,
    s: f32,
    hs: &mut HitSink,
    jackets: &mut JacketAtlas,
    words: &WordAtlas,
) {
    let word = words.get(song.picture_key());
    c.halo(&sk.shadow, panel, theme::WHITE.with_alpha(160));
    c.nine(&sk.panel_lg, panel, theme::SURF1.with_alpha(235));
    let inner = panel.inset(24.0 * s);
    // A group's difficulty tabs take a strip at the top; the content goes below it.
    let inner = match tabs {
        Some(tabs) => {
            let strip = Rect::new(inner.x, inner.y, inner.w, 22.0 * s);
            chart_tabs(c, t, f, tabs, strip, s, hs);
            Rect::from_ltrb(
                inner.x,
                strip.bottom() + 12.0 * s,
                inner.right(),
                inner.bottom(),
            )
        }
        None => inner,
    };
    let (tier, tier_col) =
        theme::level_tier_named(song.difficulty_names(), song.difficulty, song.play_level);

    let disc = is_disc_song(song);
    // pop'n is decided by the song's names alone. Deciding it from the loaded
    // banner too changed the title's room while the banner loaded, so the title
    // switched between picture and text.
    let popn = word.is_some_and(|w| w.popn);
    let no_art = disc && !popn;
    // A pop'n disc shows its banner as a bar above the text; an IIDX disc has
    // no picture, so its text takes the whole panel.
    // pop'n: the banner bar (4.2:1, 48 high) takes the top; the tier row, the
    // title, the artist and the genre stack below it, above the stats.
    // pop'n order from the top: the difficulty row, the banner, the title, the
    // artist, the genre. `dy` moves the title block below the banner.
    let (bar_h, bar_y, tier_y, dy) = if disc && popn {
        (48.0 * s, 14.0 * s, 14.0 * s, 8.0 * s)
    } else {
        (0.0, 0.0, 14.0 * s, 0.0)
    };
    let jacket = Rect::new(inner.x, inner.y, 256.0 * s, 192.0 * s);
    // The banner floats at the panel's top right, so the text column does not
    // move when it is not loaded yet.
    let bar = Rect::new(
        inner.right() - bar_h * 4.2,
        inner.y + bar_y,
        bar_h * 4.2,
        bar_h,
    );
    if disc {
        if popn {
            if let Some(tex) = f.jacket {
                c.fill_rect(bar, theme::BG);
                c.image(tex.id, bar, cover_uv(tex, bar), theme::WHITE);
            }
        }
    } else {
        // Jacket (stage image, 4:3) or a generated placeholder in the tier color.
        match f.jacket {
            Some(tex) => {
                c.fill_rect(jacket, theme::BG);
                c.image(tex.id, jacket, cover_uv(tex, jacket), theme::WHITE);
            }
            None => {
                match jackets.lookup(song.picture_key(), jacket_seed(&song.title, &song.artist)) {
                    // No stage image: the song's jacket thumbnail or placeholder, cropped to 4:3.
                    Some((region, _)) => {
                        c.fill_rect(jacket, theme::SURF3);
                        c.sprite_sub(
                            region,
                            Rect::new(0.0, 12.0, THUMB_PX as f32, 72.0),
                            jacket,
                            theme::WHITE,
                        );
                    }
                    None => {
                        c.fill_rect_corners(
                            jacket,
                            [tier_col, theme::SURF3, theme::BG, tier_col.with_alpha(160)],
                        );
                        c.set_additive(true);
                        c.sprite_centered(
                            sk.flare,
                            jacket.x + jacket.w * 0.7,
                            jacket.y + jacket.h * 0.3,
                            160.0 * s,
                            160.0 * s,
                            theme::WHITE.with_alpha(90),
                        );
                        c.set_additive(false);
                        t.draw_in(
                            c,
                            theme::mode_label(song.play_mode),
                            jacket.inset(12.0 * s),
                            Align::Left,
                            &TextStyle::new(44.0 * s)
                                .bold()
                                .color(theme::WHITE.with_alpha(40)),
                        );
                    }
                }
            }
        }
        c.stroke_rect(jacket, s.max(1.0), theme::LINE);
        if let Some(secs) = f.preview_secs {
            preview_badge(c, t, jacket, secs, s);
        }
    }

    // Title block, right of the jacket
    let ix = if disc {
        inner.x
    } else {
        jacket.right() + 24.0 * s
    };
    let bar_room = if disc && popn {
        bar_h * 4.2 + 16.0 * s
    } else {
        0.0
    };
    let iw = inner.right() - ix - bar_room;
    let tier_txt = format!("{tier} {}", song.play_level);
    let tier_w = t.draw(
        c,
        &tier_txt,
        ix,
        inner.y + tier_y,
        &caption(12.0, s).color(tier_col),
    );
    // The tables the chart is in (the first ones; the panel has no room for more).
    let mut chip_x = ix + tier_w + 12.0 * s;
    for m in f.tables.matches_for(song.id).iter().take(3) {
        let table = &f.tables.tables()[m.table];
        let text = format!("{}{}", table.symbol, table.entries[m.entry].level);
        chip_x += level_chip(c, t, &text, chip_x, inner.y + tier_y, s) + 6.0 * s;
    }
    if let Some(n) = (f.needs_body)(song.id) {
        let text = strings::fill(strings::NEEDS_BODY_DETAIL(), &[&n.to_string()]);
        let st = caption(12.0, s).color(theme::ORANGE);
        t.draw(c, &text, chip_x + 4.0 * s, inner.y + tier_y, &st);
    }
    // One line at 26px if it fits, otherwise two lines at 20px.
    // The text fallback has the picture's size and place, so a title does not
    // jump from text to picture (or back) when the picture loads.
    let title_h = if no_art {
        36.0 * s
    } else if popn {
        22.0 * s
    } else {
        20.0 * s
    };
    let title_big = title_h / s;
    let title_base = if disc { 20.0 + title_big } else { 46.0 };
    let big = TextStyle::new(title_big * s).bold().color(theme::TEXT);
    let title_word = word
        .and_then(|w| w.title)
        .map(|r| (r, title_h * r.w as f32 / r.h as f32))
        .filter(|&(_, w)| w <= iw);
    let mut y = if let Some((region, w)) = title_word {
        c.sprite(
            region,
            Rect::new(ix, inner.y + dy + 22.0 * s, w, title_h),
            theme::TEXT,
        );
        // Under the title, a small gap (IIDX and pop'n; others keep their spacing).
        if disc {
            inner.y + dy + 22.0 * s + title_h + 6.0 * s
        } else {
            inner.y + dy + 70.0 * s
        }
    } else if t.measure(c, &song.title, &big) <= iw {
        t.draw(c, &song.title, ix, inner.y + dy + title_base * s, &big);
        inner.y + dy + 70.0 * s
    } else {
        let st = TextStyle::new(20.0 * s).bold().color(theme::TEXT);
        let (l1, l2) = wrap2(c, t, &song.title, iw, &st);
        t.draw(c, &l1, ix, inner.y + dy + 42.0 * s, &st);
        if let Some(l2) = l2 {
            t.draw(c, &l2, ix, inner.y + dy + 66.0 * s, &st);
        }
        inner.y + dy + 90.0 * s
    };
    if !song.subtitle.is_empty() {
        let st = TextStyle::new(13.0 * s).color(theme::TEXT.with_alpha(180));
        let sub = t.fit(c, &song.subtitle, iw, &st).into_owned();
        t.draw(c, &sub, ix, y, &st);
        y += 20.0 * s;
    }
    let artist_st = TextStyle::new(
        if no_art {
            20.0
        } else if popn {
            18.0
        } else {
            14.0
        } * s,
    )
    .color(theme::MUTED);
    let artist_h = if no_art {
        20.0 * s
    } else if popn {
        18.0 * s
    } else {
        13.0 * s
    };
    let artist_word = word
        .and_then(|w| w.artist)
        .map(|r| (r, artist_h * r.w as f32 / r.h as f32))
        .filter(|&(_, w)| w <= iw);
    match artist_word {
        Some((region, w)) => c.sprite(region, Rect::new(ix, y, w, artist_h), theme::MUTED),
        None => {
            let artist = t.fit(c, &song.artist, iw, &artist_st).into_owned();
            t.draw(c, &artist, ix, y, &artist_st);
        }
    }
    // The genre picture where the disc has one, else the text genre.
    let genre_h = if no_art { 18.0 * s } else { 13.0 * s };
    // Below the artist, with room for its height (an IIDX artist is larger).
    let genre_y = y + artist_h + 6.0 * s;
    let genre_word = word
        .and_then(|w| w.genre)
        .filter(|_| !(disc && popn))
        .map(|r| (r, genre_h * r.w as f32 / r.h as f32))
        .filter(|&(_, w)| w <= iw);
    match genre_word {
        Some((region, w)) => c.sprite(region, Rect::new(ix, genre_y, w, genre_h), theme::MUTED),
        None if !song.genre.is_empty() && !(disc && popn) => {
            let st = TextStyle::new(genre_h).color(theme::MUTED);
            let genre = t.fit(c, &song.genre, iw, &st).into_owned();
            t.draw(c, &genre, ix, genre_y, &st);
        }
        None => {}
    }

    // Chart stats along the jacket's bottom edge. MODE and NOTES hang off the
    // right edge at their content width; BPM gets the room that is left, so a
    // long tempo range shrinks rather than running into the next value.
    let label_st = caption(12.0, s).color(theme::MUTED);
    let value_st = TextStyle::new(22.0 * s).bold().color(theme::TEXT);
    let gap = 18.0 * s;
    let bpm = song.bpm_label();
    let notes = thousands(song.notes_for(f.ln_option) as u32);
    let mode = theme::mode_label(song.play_mode);
    let mode_col = t
        .measure(c, mode, &value_st)
        .max(t.measure(c, strings::MODE(), &label_st));
    let notes_col = t
        .measure(c, &notes, &value_st)
        .max(t.measure(c, strings::NOTES(), &label_st));
    let mode_x = inner.right() - mode_col;
    let notes_x = mode_x - gap - notes_col;
    let (bpm_text, bpm_st) = fit_stat(c, t, &bpm, (notes_x - gap - ix).max(0.0), value_st);
    let (label_y, value_y) = (jacket.bottom() - 30.0 * s, jacket.bottom() - 2.0 * s);
    t.draw(c, strings::BPM(), ix, label_y, &label_st);
    t.draw(c, &bpm_text, ix, value_y, &bpm_st);
    t.draw(c, strings::NOTES(), notes_x, label_y, &label_st);
    t.draw(c, &notes, notes_x, value_y, &value_st);
    t.draw(c, strings::MODE(), mode_x, label_y, &label_st);
    t.draw(c, mode, mode_x, value_y, &value_st);

    let rule_y = jacket.bottom() + 24.0 * s;
    c.fill_rect(Rect::new(inner.x, rule_y, inner.w, s.max(1.0)), theme::LINE);
    // Which long note rule the record below is for, when the rule matters.
    let rule = (song.ln_count > 0).then(|| Ruleset::resolve(song.ln_mode, f.ln_option).label());
    personal_best(
        c,
        t,
        sk,
        song,
        f.scores.best(song, f.ln_option),
        f.ln_option,
        rule.as_deref(),
        Rect::new(inner.x, rule_y, inner.w, 150.0 * s),
        s,
    );

    // Play options + CTA at the bottom
    let cta_h = 52.0 * s;
    let mut cta = Rect::new(inner.x, inner.bottom() - cta_h, inner.w, cta_h);
    let chips_y = cta.y - 40.0 * s;
    let mut cx = inner.x;
    let auto_w = if f.auto_play {
        t.measure(c, strings::AUTO_PLAY(), &caption(12.0, s)) + 28.0 * s
    } else {
        0.0
    };
    for (i, chip) in f.option_chips.iter().enumerate() {
        let quick = i < f.quick_chips;
        let icon = 14.0 * s;
        let r0 = Rect::new(cx, chips_y, 0.0, 24.0 * s);
        let hot = quick && hs.hovered(Rect::new(cx, chips_y, inner.right() - cx, 24.0 * s));
        let st = caption(12.0, s).color(theme::MUTED);
        let pad = if quick {
            20.0 * s + 2.0 * icon
        } else {
            20.0 * s
        };
        let w = t.measure(c, chip, &st) + pad;
        if cx + w > inner.right() - auto_w {
            break;
        }
        let r = Rect { w, ..r0 };
        if quick {
            let left = Rect::new(r.x, r.y, w / 2.0, r.h);
            let right = Rect::new(r.x + w / 2.0, r.y, w - w / 2.0, r.h);
            let which = i as u8;
            hs.add(
                left,
                HitId::QuickOpt {
                    which,
                    forward: false,
                },
            );
            hs.add(
                right,
                HitId::QuickOpt {
                    which,
                    forward: true,
                },
            );
            let hot = hot && hs.hovered(r);
            c.nine(
                &sk.panel_lg,
                r,
                if hot { theme::SURF3 } else { theme::SURF2 },
            );
            let arrow = if hot { theme::CYAN } else { theme::MUTED };
            let iy = r.y + (r.h - icon) / 2.0;
            c.sprite(
                sk.icons.chevron_left,
                Rect::new(r.x + 4.0 * s, iy, icon, icon),
                arrow,
            );
            c.sprite(
                sk.icons.chevron_right,
                Rect::new(r.right() - icon - 4.0 * s, iy, icon, icon),
                arrow,
            );
            let st = caption(12.0, s).color(if hot { theme::TEXT } else { theme::MUTED });
            t.draw_in(c, chip, r, Align::Center, &st);
        } else {
            c.nine(&sk.panel_lg, r, theme::SURF2);
            t.draw_in(c, chip, r, Align::Center, &st);
        }
        cx += w + 8.0 * s;
    }
    if f.auto_play {
        let st = caption(12.0, s).color(theme::ON_ACCENT);
        let w = t.measure(c, strings::AUTO_PLAY(), &st) + 20.0 * s;
        let r = Rect::new(inner.right() - w, chips_y, w, 24.0 * s);
        c.nine(&sk.panel_lg, r, theme::CYAN);
        t.draw_in(c, strings::AUTO_PLAY(), r, Align::Center, &st);
    }

    if f.has_replay {
        let rw = 132.0 * s;
        let replay = Rect::new(cta.right() - rw, cta.y, rw, cta.h);
        cta.w -= rw + 12.0 * s;
        let replay_hot = hs.hovered(replay);
        hs.add(replay, HitId::Replay);
        c.nine(
            &sk.cut_panel,
            replay,
            if replay_hot {
                theme::SURF3
            } else {
                theme::SURF2
            },
        );
        c.nine(
            &sk.cut_outline,
            replay,
            if replay_hot {
                theme::CYAN.with_alpha(200)
            } else {
                theme::LINE
            },
        );
        let st = TextStyle::new(13.0 * s).bold().color(theme::TEXT);
        let lw = t.measure(c, strings::REPLAY(), &st);
        let kw = 20.0 * s;
        let x = replay.x + (replay.w - lw - kw - 10.0 * s) / 2.0;
        t.draw_in(
            c,
            strings::REPLAY(),
            Rect::new(x, replay.y, lw, replay.h),
            Align::Left,
            &st,
        );
        keycap(
            c,
            t,
            sk,
            "R",
            Rect::new(x + lw + 10.0 * s, replay.y + (replay.h - kw) / 2.0, kw, kw),
            s,
        );
    }
    c.set_additive(true);
    c.sprite_centered(
        sk.glow,
        cta.x + cta.w / 2.0,
        cta.y + cta.h / 2.0,
        cta.w * 1.1,
        140.0 * s,
        theme::CYAN.with_alpha(55),
    );
    c.set_additive(false);
    c.nine_hgradient(&sk.cut_panel, cta, theme::CYAN, theme::BLUE);
    hs.add(cta, HitId::Play);
    if hs.hovered(cta) {
        c.fill_rect(cta, theme::WHITE.with_alpha(28));
    }
    c.sprite(
        sk.icons.play,
        Rect::new(cta.x + 22.0 * s, cta.y + 12.0 * s, 28.0 * s, 28.0 * s),
        theme::ON_ACCENT,
    );
    let label = if f.auto_play {
        strings::AUTO_PLAY()
    } else {
        strings::PLAY()
    };
    t.draw_in(
        c,
        label,
        Rect::new(cta.x + 60.0 * s, cta.y, cta.w - 160.0 * s, cta.h),
        Align::Left,
        &TextStyle::new(20.0 * s).bold().color(theme::ON_ACCENT),
    );
    t.draw_in(
        c,
        "ENTER",
        Rect::new(cta.right() - 120.0 * s, cta.y, 96.0 * s, cta.h),
        Align::Right,
        &TextStyle::new(12.0 * s)
            .bold()
            .color(theme::ON_ACCENT.with_alpha(150)),
    );
}

/// A stat value that must fit `room`: steps the size down a pixel at a time
/// to 60% of its size, and only then is cut short with an ellipsis.
fn fit_stat<'a>(
    c: &mut Canvas,
    t: &mut TextEngine,
    text: &'a str,
    room: f32,
    st: TextStyle,
) -> (std::borrow::Cow<'a, str>, TextStyle) {
    let floor = st.size * 0.6;
    let mut shrunk = st;
    while t.measure(c, text, &shrunk) > room && shrunk.size - 1.0 >= floor {
        shrunk.size -= 1.0;
    }
    (t.fit(c, text, room, &shrunk), shrunk)
}

#[allow(clippy::too_many_arguments)]
fn personal_best(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    song: &SongMetadata,
    best: Option<&ScoreRecord>,
    ln_option: LnOption,
    rule: Option<&str>,
    area: Rect,
    s: f32,
) {
    let y = area.y;
    let header_w = t.draw(
        c,
        strings::PERSONAL_BEST(),
        area.x,
        y + 32.0 * s,
        &caption(12.0, s),
    );
    let Some(b) = best else {
        if let Some(rule) = rule {
            t.draw(
                c,
                rule,
                area.x + header_w + 14.0 * s,
                y + 32.0 * s,
                &TextStyle::new(11.0 * s).color(theme::MUTED),
            );
        }
        t.draw(
            c,
            strings::NOT_PLAYED(),
            area.x,
            y + 70.0 * s,
            &TextStyle::new(18.0 * s).bold().color(theme::MUTED),
        );
        t.draw(
            c,
            strings::CLEAR_TO_RECORD(),
            area.x,
            y + 92.0 * s,
            &TextStyle::new(13.0 * s).color(theme::MUTED2),
        );
        return;
    };

    // How the best score was made, and how often the chart was played.
    let mut notes = Vec::new();
    if let Some(rule) = rule {
        notes.push(rule.to_string());
    }
    if let Some(modifier) = b.modifier {
        notes.push(modifier.as_str().to_string());
    }
    if let Some(gauge) = b.gauge {
        notes.push(strings::fill(strings::GAUGE_NAME(), &[gauge.as_str()]));
    }
    if b.play_count > 0 {
        notes.push(strings::fill(
            strings::PLAY_COUNT(),
            &[&b.play_count.to_string()],
        ));
    }
    if !notes.is_empty() {
        let st = TextStyle::new(11.0 * s).color(theme::MUTED);
        t.draw(
            c,
            &notes.join("  /  "),
            area.x + header_w + 14.0 * s,
            y + 32.0 * s,
            &st,
        );
    }

    // Clear lamp chip
    let (lamp, lamp_col) = theme::clear_lamp(Some(b.clear_type));
    let st = caption(12.0, s).color(lamp_col);
    let w = t.measure(c, lamp, &st) + 24.0 * s;
    let chip = Rect::new(area.right() - w, y + 16.0 * s, w, 24.0 * s);
    c.nine(&sk.panel_lg, chip, lamp_col.with_alpha(36));
    c.nine(&sk.panel_outline, chip, lamp_col.with_alpha(160));
    t.draw_in(c, lamp, chip, Align::Center, &st);

    // EX score / max, rank
    let ex_w = t.draw(
        c,
        &thousands(b.ex_score),
        area.x,
        y + 80.0 * s,
        &TextStyle::new(40.0 * s).bold().color(theme::TEXT),
    );
    let max = format!("/ {}", thousands(song.notes_for(ln_option) as u32 * 2));
    t.draw(
        c,
        &max,
        area.x + ex_w + 10.0 * s,
        y + 80.0 * s,
        &TextStyle::new(13.0 * s).color(theme::MUTED2),
    );
    let (rank, rank_col) = theme::rank(b.accuracy_rate());
    t.draw_in(
        c,
        rank,
        Rect::new(area.right() - 120.0 * s, y + 46.0 * s, 120.0 * s, 40.0 * s),
        Align::Right,
        &TextStyle::new(36.0 * s).bold().color(rank_col),
    );

    let rate = (b.accuracy_rate() / 100.0).clamp(0.0, 1.0) as f32;
    widgets::rate_bar(
        c,
        t,
        sk,
        Rect::new(area.x, y + 96.0 * s, area.w, 4.0 * s),
        rate,
        rank_col,
        s,
    );

    // Accuracy, combo, miss count
    let stats = [
        (strings::ACCURACY(), format!("{:.2}%", b.accuracy_rate())),
        (
            strings::MAX_COMBO(),
            format!(
                "{} / {}",
                thousands(b.max_combo),
                thousands(song.notes_for(ln_option) as u32)
            ),
        ),
        (strings::MIN_BP(), thousands(b.min_bp)),
    ];
    let col_w = area.w / 3.0;
    for (i, (k, v)) in stats.iter().enumerate() {
        let sx = area.x + i as f32 * col_w;
        t.draw(c, k, sx, y + 134.0 * s, &caption(12.0, s));
        t.draw(
            c,
            v,
            sx,
            y + 156.0 * s,
            &TextStyle::new(16.0 * s).bold().color(theme::TEXT),
        );
    }
}

// ---------------------------------------------------------------------------
// Footer
// ---------------------------------------------------------------------------

fn footer(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    f: &SelectFrame,
    s: f32,
    hs: &mut HitSink,
) {
    let fitted = f.viewport.fit_to_design();
    let vp = &fitted;
    let bar = widgets::footer_bar(c, vp, s);
    let base = bar.y + 25.0 * s;
    let count_st = TextStyle::new(13.0 * s).bold().color(theme::TEXT);

    // Count: songs of the list (with the library total), or the folders of a folder list.
    let mut x = vp.x + PAD * s;
    let folders_only =
        !f.rows.is_empty() && f.rows.iter().all(|r| matches!(r, SelectRow::Folder { .. }));
    // A list of courses has no songs to count.
    let courses_only =
        !f.rows.is_empty() && f.rows.iter().all(|r| matches!(r, SelectRow::Course(_)));
    if folders_only {
        let text = strings::fill(strings::FOLDER_COUNT(), &[&thousands(f.rows.len() as u32)]);
        x += t.draw(c, &text, x, base, &count_st);
    } else if !courses_only {
        // Both numbers count charts ("곡" = chart, as in "N곡 찾음"): a group row
        // stands for its charts, and the total is the whole library.
        let shown: usize = f.rows.iter().map(row_charts).sum();
        x += t.draw(c, &thousands(shown as u32), x, base, &count_st);
        let total = strings::fill(strings::SONGS_TOTAL(), &[&thousands(f.songs.len() as u32)]);
        x += t.draw(c, &total, x, base, &caption(12.0, s));
    }
    // While a search or a filter is on, the charts it found follow the count.
    if let Some(n) = f.result_count {
        let text = strings::fill(strings::RESULT_COUNT(), &[&thousands(n as u32)]);
        let st = TextStyle::new(13.0 * s).bold().color(theme::CYAN);
        t.draw(c, &text, x + 16.0 * s, base, &st);
    }

    // Only the keys a player needs here; the rest are in the help overlay (?).
    // ENTER opens a folder row and plays a song row; BKSP goes up when not at the root.
    let on_folder = matches!(f.rows.get(f.selected), Some(SelectRow::Folder { .. }));
    // A table entry the library lacks is fetched (N3).
    let on_missing = matches!(f.rows.get(f.selected), Some(SelectRow::Missing { .. }));
    let mut hints: Vec<widgets::Hint> = vec![("↑↓", strings::FOOTER_MOVE(), None)];
    if on_missing {
        hints.push(("ENTER", strings::FOOTER_FETCH(), Some(HitId::Play)));
    } else {
        hints.push((
            "ENTER",
            if on_folder {
                strings::FOOTER_OPEN()
            } else {
                strings::FOOTER_PLAY()
            },
            Some(HitId::Play),
        ));
    }
    if f.crumbs.len() > 1 {
        hints.push(("BKSP", strings::BACK(), Some(HitId::FolderUp)));
    }
    hints.push(("TAB", strings::OPTIONS(), Some(HitId::PlayOptions)));
    hints.push(("?", strings::FOOTER_HELP(), Some(HitId::Help)));

    // Key hints, right-aligned; drop from the left if they do not fit.
    let right = vp.x + vp.width - PAD * s;
    let left_limit = x + 200.0 * s;
    let mut first = 0;
    while first < hints.len() && right - widgets::hints_width(c, t, &hints[first..], s) < left_limit
    {
        first += 1;
    }
    widgets::footer_buttons(c, t, sk, &hints[first..], bar, s, hs);
}

// ---------------------------------------------------------------------------
// Filter row
// ---------------------------------------------------------------------------

/// The filter row's top edge and height (1280×720 units). It sits under the
/// top bar's divider; the list starts below it (see `draw_song_select`).
const FILTER_Y: f32 = 70.0;
const FILTER_H: f32 = 24.0;

/// One item of the filter row. The row lists them left to right in this order,
/// and the app's keys and clicks index them with `filter_items`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterItem {
    /// A mode chip: the index into `FilterBar::modes`.
    Mode(usize),
    /// The lowest level shown (`‹ value ›`).
    LevelMin,
    /// The highest level shown.
    LevelMax,
    Unplayed,
    Uncleared,
    /// 없는 곡 포함: difficulty table entries the library lacks show too.
    Missing,
    /// 초기화, listed only while a filter is on.
    Reset,
}

/// The items of the filter row for `modes` mode chips.
pub fn filter_items(modes: usize, active: bool) -> Vec<FilterItem> {
    let mut items: Vec<FilterItem> = (0..modes).map(FilterItem::Mode).collect();
    items.extend([
        FilterItem::LevelMin,
        FilterItem::LevelMax,
        FilterItem::Unplayed,
        FilterItem::Uncleared,
        FilterItem::Missing,
    ]);
    if active {
        items.push(FilterItem::Reset);
    }
    items
}

/// What the filter row shows: the mode chips (label, in the filter), the level
/// bounds, the two toggles, and the keyboard focus.
#[derive(Clone, Copy, Debug, Default)]
pub struct FilterBar<'a> {
    pub modes: &'a [(&'a str, bool)],
    pub level_min: Option<u32>,
    pub level_max: Option<u32>,
    pub unplayed: bool,
    /// 없는 곡 포함 (N2).
    pub missing: bool,
    pub uncleared: bool,
    /// Whether any filter is on (the row then lists 초기화).
    pub active: bool,
    /// The focused item, an index into `filter_items`.
    pub focus: Option<usize>,
}

/// The open sort menu: its option names, the option in use, and the highlighted one.
#[derive(Clone, Copy, Debug)]
pub struct SortMenu<'a> {
    pub options: &'a [&'a str],
    pub current: usize,
    pub highlight: usize,
}

/// A filter chip (or button) frame: rounded, outlined in the accent when
/// `on`, with an accent ring when keyboard focus is on it.
fn chip_frame(c: &mut Canvas, sk: &Skin, r: Rect, on: bool, hot: bool, focus: bool, s: f32) {
    let border = if on {
        theme::CYAN.with_alpha(200)
    } else {
        theme::LINE
    };
    c.nine(&sk.panel_sm, r, border);
    let inner = r.inset(s.max(1.0));
    c.nine(
        &sk.panel_sm,
        inner,
        if hot { theme::SURF3 } else { theme::SURF2 },
    );
    if on {
        c.nine(&sk.panel_sm, inner, theme::CYAN.with_alpha(36));
    }
    if focus {
        let ring = Rect::new(r.x - 2.0 * s, r.y - 2.0 * s, r.w + 4.0 * s, r.h + 4.0 * s);
        c.stroke_rect(ring, s.max(1.0), theme::CYAN);
    }
}

/// A chip's label, centered. Lit text when the chip is on or hovered.
fn chip_label(c: &mut Canvas, t: &mut TextEngine, r: Rect, label: &str, lit: bool, s: f32) {
    let st = TextStyle::new(11.0 * s)
        .bold()
        .color(if lit { theme::TEXT } else { theme::MUTED });
    t.draw_in(c, label, r, Align::Center, &st);
}

/// Width of a text chip: its label plus padding.
fn chip_width(c: &mut Canvas, t: &mut TextEngine, label: &str, s: f32) -> f32 {
    t.measure(c, label, &TextStyle::new(11.0 * s).bold()) + 16.0 * s
}

/// The filter row: `필터 F10`, the mode chips, the level bounds, the toggles,
/// 초기화 while a filter is on, and the result count at the right.
fn filter_row(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    f: &SelectFrame,
    s: f32,
    hs: &mut HitSink,
) {
    let fitted = f.viewport.fit_to_design();
    let vp = &fitted;
    let bar = Rect::new(
        vp.x + PAD * s,
        vp.y + FILTER_Y * s,
        vp.width - 2.0 * PAD * s,
        FILTER_H * s,
    );
    let fb = &f.filter;
    let cap = caption(12.0, s);
    let mut x = bar.x;

    // Content source tab (F6), before the filter: library or console discs.
    if let Some(disc) = f.disc_source {
        for (label, is_disc) in [
            (strings::SOURCE_LIBRARY(), false),
            (strings::SOURCE_DISC(), true),
        ] {
            let r = Rect::new(x, bar.y, chip_width(c, t, label, s), bar.h);
            hs.add(r, HitId::Source(is_disc));
            let hot = hs.hovered(r);
            let on = disc == is_disc;
            chip_frame(c, sk, r, on, hot, false, s);
            chip_label(c, t, r, label, on || hot, s);
            x += r.w + 6.0 * s;
        }
        let key_w = keycap_width(c, t, "F6", s);
        keycap(
            c,
            t,
            sk,
            "F6",
            Rect::new(x, bar.y + (bar.h - 20.0 * s) / 2.0, key_w, 20.0 * s),
            s,
        );
        x += key_w + 10.0 * s;
        c.fill_rect(
            Rect::new(x, bar.y + 4.0 * s, s.max(1.0), bar.h - 8.0 * s),
            theme::LINE,
        );
        x += 12.0 * s;
    }

    let label_w = t.measure(c, strings::FILTER(), &cap);
    t.draw_in(
        c,
        strings::FILTER(),
        Rect::new(x, bar.y, label_w + 1.0, bar.h),
        Align::Left,
        &cap,
    );
    x += label_w + 6.0 * s;
    let key_w = keycap_width(c, t, "F10", s);
    keycap(
        c,
        t,
        sk,
        "F10",
        Rect::new(x, bar.y + (bar.h - 20.0 * s) / 2.0, key_w, 20.0 * s),
        s,
    );
    x += key_w + 14.0 * s;

    // The item indices follow `filter_items`: modes, the bounds, the toggles, reset.
    let mut item = 0;
    for &(label, on) in fb.modes {
        let r = Rect::new(x, bar.y, chip_width(c, t, label, s), bar.h);
        hs.add(r, HitId::FilterItem(item));
        let hot = hs.hovered(r);
        chip_frame(c, sk, r, on, hot, fb.focus == Some(item), s);
        chip_label(c, t, r, label, on || hot, s);
        x += r.w + 6.0 * s;
        item += 1;
    }

    x += 8.0 * s;
    c.fill_rect(
        Rect::new(x, bar.y + 4.0 * s, s.max(1.0), bar.h - 8.0 * s),
        theme::LINE,
    );
    x += 10.0 * s;

    let level_w = t.measure(c, strings::FILTER_LEVEL(), &cap);
    t.draw_in(
        c,
        strings::FILTER_LEVEL(),
        Rect::new(x, bar.y, level_w + 1.0, bar.h),
        Align::Left,
        &cap,
    );
    x += level_w + 6.0 * s;
    let min_label = fb
        .level_min
        .map_or(strings::FILTER_LEVEL_MIN_ANY().to_string(), |v| {
            v.to_string()
        });
    let min_on = fb.level_min.is_some();
    x += level_stepper(
        c,
        t,
        sk,
        hs,
        x,
        bar,
        &min_label,
        min_on,
        fb.focus == Some(item),
        item,
        s,
    );
    item += 1;
    x += 6.0 * s;
    let tilde_w = t.measure(c, "~", &cap);
    t.draw_in(
        c,
        "~",
        Rect::new(x, bar.y, tilde_w + 1.0, bar.h),
        Align::Left,
        &cap,
    );
    x += tilde_w + 6.0 * s;
    let max_label = fb
        .level_max
        .map_or(strings::FILTER_LEVEL_MAX_ANY().to_string(), |v| {
            v.to_string()
        });
    let max_on = fb.level_max.is_some();
    x += level_stepper(
        c,
        t,
        sk,
        hs,
        x,
        bar,
        &max_label,
        max_on,
        fb.focus == Some(item),
        item,
        s,
    );
    item += 1;

    x += 12.0 * s;
    for (label, on) in [
        (strings::FILTER_UNPLAYED(), fb.unplayed),
        (strings::FILTER_UNCLEARED(), fb.uncleared),
        (strings::FILTER_MISSING(), fb.missing),
    ] {
        let r = Rect::new(x, bar.y, chip_width(c, t, label, s), bar.h);
        hs.add(r, HitId::FilterItem(item));
        let hot = hs.hovered(r);
        chip_frame(c, sk, r, on, hot, fb.focus == Some(item), s);
        chip_label(c, t, r, label, on || hot, s);
        x += r.w + 6.0 * s;
        item += 1;
    }

    if fb.active {
        let r = Rect::new(
            x + 6.0 * s,
            bar.y,
            chip_width(c, t, strings::FILTER_RESET(), s),
            bar.h,
        );
        hs.add(r, HitId::FilterItem(item));
        let hot = hs.hovered(r);
        chip_frame(c, sk, r, false, hot, fb.focus == Some(item), s);
        chip_label(c, t, r, strings::FILTER_RESET(), hot, s);
    }
}

/// A level bound `‹ value ›`. The chip is item `item` (a click or ENTER steps
/// it up); the two arrows record `FilterStep`. Returns the width used.
#[allow(clippy::too_many_arguments)]
fn level_stepper(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    hs: &mut HitSink,
    x: f32,
    bar: Rect,
    value: &str,
    on: bool,
    focus: bool,
    item: usize,
    s: f32,
) -> f32 {
    let arrow = 12.0 * s;
    let st = TextStyle::new(11.0 * s).bold();
    let value_w = t.measure(c, value, &st);
    let w = arrow + 8.0 * s + value_w + 8.0 * s + arrow + 4.0 * s;
    let r = Rect::new(x, bar.y, w + 8.0 * s, bar.h);
    hs.add(r, HitId::FilterItem(item));
    let hot = hs.hovered(r);
    chip_frame(c, sk, r, on, hot, focus, s);

    let arrow_y = bar.y + (bar.h - arrow) / 2.0;
    let left = Rect::new(r.x + 4.0 * s, arrow_y, arrow, arrow);
    let right = Rect::new(r.right() - 4.0 * s - arrow, arrow_y, arrow, arrow);
    let left_hit = Rect::new(r.x, bar.y, arrow + 8.0 * s, bar.h);
    let right_hit = Rect::new(r.right() - arrow - 8.0 * s, bar.y, arrow + 8.0 * s, bar.h);
    hs.add(left_hit, HitId::FilterStep { item, up: false });
    hs.add(right_hit, HitId::FilterStep { item, up: true });
    let left_col = if hs.hovered(left_hit) {
        theme::TEXT
    } else {
        theme::MUTED
    };
    let right_col = if hs.hovered(right_hit) {
        theme::TEXT
    } else {
        theme::MUTED
    };
    c.sprite(sk.icons.chevron_left, left, left_col);
    c.sprite(sk.icons.chevron_right, right, right_col);
    t.draw_in(
        c,
        value,
        Rect::new(left.right(), bar.y, right.x - left.right(), bar.h),
        Align::Center,
        &st.color(if on || hot { theme::TEXT } else { theme::MUTED }),
    );
    r.w
}

// ---------------------------------------------------------------------------
// Sort menu
// ---------------------------------------------------------------------------

/// The sort menu: a small list under the sort selector. The full-screen
/// blocker is recorded first, so a click outside closes it; the panel and then
/// the options record after it and win inside.
#[allow(clippy::too_many_arguments)]
fn sort_menu(
    c: &mut Canvas,
    t: &mut TextEngine,
    sk: &Skin,
    vp: &Viewport,
    menu: &SortMenu,
    anchor: Rect,
    s: f32,
    hs: &mut HitSink,
) {
    hs.add(Rect::new(vp.x, vp.y, vp.width, vp.height), HitId::Blocker);
    let item_h = 28.0 * s;
    let pad = 6.0 * s;
    let panel = Rect::new(
        anchor.x,
        anchor.bottom() + 4.0 * s,
        144.0 * s,
        menu.options.len() as f32 * item_h + pad * 2.0,
    );
    hs.add(panel, HitId::ModalPanel);
    c.nine(&sk.panel_lg, panel, theme::SURF1);
    c.stroke_rect(panel, s.max(1.0), theme::CYAN.with_alpha(160));
    for (i, label) in menu.options.iter().enumerate() {
        let r = Rect::new(
            panel.x + 4.0 * s,
            panel.y + pad + i as f32 * item_h,
            panel.w - 8.0 * s,
            item_h,
        );
        hs.add(r, HitId::SortOption(i));
        let hot = hs.hovered(r);
        if i == menu.highlight {
            c.fill_rect(r, theme::SURF3);
        }
        let current = i == menu.current;
        if current {
            c.fill_rect(
                Rect::new(r.x + 4.0 * s, r.y + 7.0 * s, 3.0 * s, r.h - 14.0 * s),
                theme::CYAN,
            );
        }
        let st = TextStyle::new(13.0 * s).bold().color(if current {
            theme::CYAN
        } else if hot || i == menu.highlight {
            theme::TEXT
        } else {
            theme::MUTED
        });
        t.draw_in(
            c,
            label,
            Rect::new(r.x + 14.0 * s, r.y, r.w - 18.0 * s, r.h),
            Align::Left,
            &st,
        );
    }
}

// ---------------------------------------------------------------------------
// Modals
// ---------------------------------------------------------------------------

fn modal_panel(
    c: &mut Canvas,
    sk: &Skin,
    vp: &Viewport,
    hs: &mut HitSink,
    w: f32,
    h: f32,
    s: f32,
) -> Rect {
    let screen = Rect::new(vp.x, vp.y, vp.width, vp.height);
    c.fill_rect(screen, theme::BLACK.with_alpha(180));
    // Clicks outside the panel close the modal; inside it they do nothing
    // unless they land on a control recorded after these two.
    hs.add(screen, HitId::Blocker);
    let panel = Rect::new(
        vp.x + (vp.width - w) / 2.0,
        vp.y + (vp.height - h) / 2.0,
        w,
        h,
    );
    hs.add(panel, HitId::ModalPanel);
    c.halo(&sk.shadow, panel, theme::WHITE);
    c.nine(&sk.panel_lg, panel, theme::SURF1);
    c.fill_rect_hgradient(
        Rect::new(panel.x + 16.0 * s, panel.y, panel.w - 32.0 * s, 2.0 * s),
        theme::CYAN,
        theme::MAGENTA,
    );
    panel
}

/// Play options panel over the song list: one column of per-play values,
/// with the highlighted option's name and help at the bottom. `help` is
/// (name, sentence) of the highlighted row.
pub fn draw_options_modal(
    ui: &mut Ui,
    vp: &Viewport,
    lines: &[OptionLine],
    selected: usize,
    help: (&str, &str),
    preview: OptionsPreview,
) {
    draw_options_panel(ui, vp, lines, selected, help, preview, OptionsFooter::Close);
}

/// What the play options panel's lane preview shows (B7): the values as
/// currently chosen in the panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OptionsPreview {
    /// Green number: a note takes this long to cross the visible lane.
    pub green_ms: f32,
    /// Lane cover (SUDDEN+), 0..=1 of the field height.
    pub lane_cover: f32,
}

/// Width of the lane preview column on the panel's right (720p pixels).
const PREVIEW_W: f32 = 72.0;
/// Seconds between two preview notes.
const PREVIEW_STEP: f64 = 0.125;
/// Lanes in the preview: only enough to read the speed, not the whole field.
const PREVIEW_LANE_COUNT: usize = 3;
/// Lane of each preview note, cycling: a stair up and back.
const PREVIEW_LANES: [usize; 4] = [0, 1, 2, 1];

/// A few lanes over `r` with notes scrolling at the green number and the
/// lane cover drawn at its ratio, like the play field (`skin::visible_lane_720`).
fn options_preview(
    c: &mut Canvas,
    t: &mut TextEngine,
    r: Rect,
    p: OptionsPreview,
    clock: f32,
    s: f32,
) {
    c.fill_rect(r, theme::PLAYFIELD);
    let hair = s.max(1.0);
    let key_w = r.w / PREVIEW_LANE_COUNT as f32;
    let lane_rect = |i: usize| (r.x + i as f32 * key_w, key_w);
    let lane_col = |i: usize| {
        if i % 2 == 1 {
            theme::NOTE_BLUE
        } else {
            theme::NOTE_WHITE
        }
    };
    for i in 1..PREVIEW_LANE_COUNT {
        let (x, _) = lane_rect(i);
        c.fill_rect(Rect::new(x, r.y, hair, r.h), theme::LINE.with_alpha(150));
    }
    // Same proportions as the field: the cover is a share of the whole
    // height, the judge line sits near the bottom.
    let judge_y = r.y + r.h * (JUDGE_LINE_720 - FIELD_TOP_720) / FIELD_HEIGHT_720;
    let cover_h = r.h * p.lane_cover.clamp(0.0, MAX_LANE_COVER);
    let visible = (judge_y - r.y - cover_h).max(1.0);
    let travel = (p.green_ms.max(1.0) / 1000.0) as f64;
    let now = clock as f64;
    c.push_clip(Rect::from_ltrb(r.x, r.y, r.right(), judge_y));
    let first = (now / PREVIEW_STEP).floor() as i64;
    let count = (travel / PREVIEW_STEP).ceil() as i64 + 1;
    let note_h = 4.0 * s;
    for k in first..=first + count {
        let at = k as f64 * PREVIEW_STEP;
        let y = judge_y - ((at - now) / travel) as f32 * visible;
        let lane = PREVIEW_LANES[k.rem_euclid(PREVIEW_LANES.len() as i64) as usize];
        let (x, w) = lane_rect(lane);
        c.fill_rect(
            Rect::new(x + hair, y - note_h, w - 2.0 * hair, note_h),
            lane_col(lane),
        );
    }
    c.pop_clip();
    if cover_h > 0.0 {
        let cover = Rect::new(r.x, r.y, r.w, cover_h);
        c.fill_rect_vgradient(cover, theme::SURF1, theme::SURF2);
        c.fill_rect(
            Rect::new(r.x, cover.bottom() - 2.0 * hair, r.w, 2.0 * hair),
            theme::CYAN,
        );
    }
    c.fill_rect(Rect::new(r.x, judge_y, r.w, 2.0 * hair), theme::CYAN);
    t.draw_in(
        c,
        &format!("GN {:.0}", p.green_ms),
        Rect::new(r.x, judge_y + 4.0 * s, r.w, r.bottom() - judge_y - 4.0 * s),
        Align::Center,
        &TextStyle::new(12.0 * s).bold().color(theme::GREEN),
    );
}

/// What the play options panel offers besides the rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionsFooter {
    /// Over the song list: ENTER plays the highlighted song, TAB closes it
    /// (the values were saved as changed).
    Close,
    /// Over the result screen: a start button plays again with the options as
    /// changed (ENTER, or a click on the button). TAB closes without playing.
    Retry,
}

/// The play options panel with the footer of `footer` (see `OptionsFooter`).
pub fn draw_options_panel(
    ui: &mut Ui,
    vp: &Viewport,
    lines: &[OptionLine],
    selected: usize,
    help: (&str, &str),
    preview: OptionsPreview,
    footer: OptionsFooter,
) {
    let sk = ui.skin;
    let clock = ui.clock;
    let mut hs = HitSink::new(&mut ui.hits, ui.pointer);
    let (c, t) = (&mut ui.canvas, &mut ui.text);
    let s = vp.scale;
    let row_h = 34.0 * s;
    let section_h = 30.0 * s;
    let start_h = match footer {
        OptionsFooter::Close => 0.0,
        OptionsFooter::Retry => 56.0 * s,
    };
    // Rows, section headers, then the help card and the hint line below them.
    let heights: Vec<f32> = lines
        .iter()
        .map(|l| row_h + if l.section.is_some() { section_h } else { 0.0 })
        .collect();
    let body: f32 = heights.iter().sum();
    let fixed = (widgets::HELP_CARD_H + 136.0) * s + start_h;
    let h = (body + fixed).min(vp.height - 32.0 * s);
    // When the rows do not all fit, they scroll so the selected one shows.
    let room = (h - fixed).max(row_h);
    let selected_line = selected.min(lines.len().saturating_sub(1));
    let mut first = 0;
    while first < selected_line && heights[first..=selected_line].iter().sum::<f32>() > room {
        first += 1;
    }
    let preview_w = PREVIEW_W * s;
    let panel = modal_panel(c, &sk, vp, &mut hs, 500.0 * s + preview_w + 20.0 * s, h, s);
    let full = panel.inset(28.0 * s);
    // Rows and help on the left; the lane preview fills the right column.
    let inner = Rect::new(full.x, full.y, full.w - preview_w - 20.0 * s, full.h);
    let lane = Rect::new(
        inner.right() + 20.0 * s,
        inner.y + 40.0 * s,
        preview_w,
        (full.bottom() - 52.0 * s - inner.y - 40.0 * s).max(40.0 * s),
    );
    options_preview(c, t, lane, preview, clock, s);

    t.draw(
        c,
        strings::MODAL_PLAY_OPTIONS(),
        inner.x,
        inner.y + 22.0 * s,
        &TextStyle::new(22.0 * s).bold().color(theme::TEXT),
    );
    let mut y = inner.y + 40.0 * s;
    let rows_bottom = y + room;
    for (i, line) in lines.iter().enumerate().skip(first) {
        if y + heights[i] > rows_bottom + 0.5 {
            break;
        }
        if let Some(section) = line.section {
            widgets::section_header(c, t, section, inner.x, y, inner.w, s);
            y += section_h;
        }
        let row = Rect::new(inner.x - 8.0 * s, y, inner.w + 16.0 * s, row_h - 2.0 * s);
        widgets::option_row(
            c,
            t,
            &sk,
            &mut hs,
            row,
            i,
            line,
            i == selected,
            150.0 * s,
            s,
        );
        y += row_h;
    }
    if body > room {
        // Where the visible rows sit in the list.
        let track = Rect::new(inner.right() + 6.0 * s, inner.y + 40.0 * s, 3.0 * s, room);
        c.fill_rect(track, theme::LINE.with_alpha(90));
        let shown: f32 = heights[first..]
            .iter()
            .take_while({
                let mut acc = 0.0;
                move |h| {
                    acc += **h;
                    acc <= room + 0.5
                }
            })
            .sum();
        let before: f32 = heights[..first].iter().sum();
        let thumb = Rect::new(
            track.x,
            track.y + room * before / body,
            track.w,
            (room * shown / body).max(8.0 * s),
        );
        c.fill_rect(thumb, theme::CYAN.with_alpha(200));
        y = rows_bottom;
    }
    let card = Rect::new(inner.x, y + 12.0 * s, inner.w, widgets::HELP_CARD_H * s);
    widgets::help_card(c, t, &sk, card, help.0, help.1, s);

    let hints: &[(&str, &str)] = match footer {
        OptionsFooter::Close => &[
            ("↑↓", strings::HINT_MOVE()),
            (LEFT_RIGHT, strings::HINT_CHANGE()),
            ("ENTER", strings::HINT_START()),
            ("TAB", strings::HINT_CLOSE()),
        ],
        OptionsFooter::Retry => {
            let start = Rect::new(inner.x, card.bottom() + 12.0 * s, inner.w, 36.0 * s);
            hs.add(start, HitId::OptionStart);
            let hovered = hs.hovered(start);
            c.nine(
                &sk.cut_panel,
                start,
                if hovered {
                    theme::CYAN
                } else {
                    theme::CYAN.with_alpha(200)
                },
            );
            t.draw_in(
                c,
                strings::RESULT_OPTIONS_START(),
                start,
                Align::Center,
                &TextStyle::new(15.0 * s).bold().color(theme::ON_ACCENT),
            );
            &[
                ("↑↓", strings::HINT_MOVE()),
                (LEFT_RIGHT, strings::HINT_CHANGE()),
                ("ENTER", strings::HINT_START()),
                ("TAB", strings::HINT_CLOSE()),
            ]
        }
    };
    let w = hint_row(c, t, &sk, hints, 0.0, 0.0, s, false);
    hint_row(
        c,
        t,
        &sk,
        hints,
        panel.x + (panel.w - w) / 2.0,
        panel.bottom() - 44.0 * s,
        s,
        true,
    );
}

/// "Quit Beetle?" confirmation over the song list.
pub fn draw_exit_modal(ui: &mut Ui, vp: &Viewport) {
    let sk = ui.skin;
    let mut hs = HitSink::new(&mut ui.hits, ui.pointer);
    let (c, t) = (&mut ui.canvas, &mut ui.text);
    let s = vp.scale;
    let panel = modal_panel(c, &sk, vp, &mut hs, 420.0 * s, 212.0 * s, s);
    let inner = panel.inset(28.0 * s);
    t.draw(
        c,
        strings::QUIT_TITLE(),
        inner.x,
        inner.y + 26.0 * s,
        &TextStyle::new(24.0 * s).bold().color(theme::TEXT),
    );
    t.draw(
        c,
        strings::QUIT_NOTE(),
        inner.x,
        inner.y + 56.0 * s,
        &TextStyle::new(13.0 * s).color(theme::MUTED),
    );

    let bw = (inner.w - 12.0 * s) / 2.0;
    let bh = 48.0 * s;
    let by = inner.bottom() - bh;
    let cancel = Rect::new(inner.x, by, bw, bh);
    let quit = Rect::new(cancel.right() + 12.0 * s, by, bw, bh);
    hs.add(cancel, HitId::ExitCancel);
    hs.add(quit, HitId::ExitQuit);
    let cancel_hot = hs.hovered(cancel);
    let quit_hot = hs.hovered(quit);
    c.nine(
        &sk.cut_panel,
        cancel,
        if cancel_hot {
            theme::SURF3
        } else {
            theme::SURF2
        },
    );
    c.nine(
        &sk.cut_outline,
        cancel,
        if cancel_hot {
            theme::CYAN.with_alpha(200)
        } else {
            theme::LINE
        },
    );
    c.nine(&sk.cut_panel, quit, theme::MAGENTA);
    if quit_hot {
        c.fill_rect(quit, theme::WHITE.with_alpha(28));
    }
    for (r, label, key, col) in [
        (cancel, strings::CANCEL(), "ESC", theme::TEXT),
        (quit, strings::QUIT(), "ENTER", theme::WHITE),
    ] {
        let st = TextStyle::new(14.0 * s).bold().color(col);
        let lw = t.measure(c, label, &st);
        let kw = keycap_width(c, t, key, s);
        let x = r.x + (r.w - lw - kw - 10.0 * s) / 2.0;
        t.draw_in(c, label, Rect::new(x, r.y, lw + 1.0, r.h), Align::Left, &st);
        keycap(
            c,
            t,
            &sk,
            key,
            Rect::new(
                x + lw + 10.0 * s,
                r.y + (r.h - 20.0 * s) / 2.0,
                kw,
                20.0 * s,
            ),
            s,
        );
    }
}

// ---------------------------------------------------------------------------
// Help overlay (?) and the drag overlay
// ---------------------------------------------------------------------------

/// One row of the help overlay: its keycaps, then what it does. A row without
/// keycaps shows `caption` (a mouse action, or dropping a file) in their place.
pub struct HelpRow {
    pub keys: &'static [&'static str],
    pub caption: &'static str,
    pub text: &'static str,
}

/// One group of the help overlay.
pub struct HelpGroup {
    pub title: &'static str,
    pub rows: Vec<HelpRow>,
}

/// Every song select key and mouse action, grouped. The keys are the ones the
/// song select handler reads; the mouse rows are the regions the screen records.
pub fn help_groups() -> Vec<HelpGroup> {
    vec![
        HelpGroup {
            title: strings::HELP_GROUP_MOVE(),
            rows: vec![
                HelpRow {
                    keys: &["↑↓", "J K"],
                    caption: "",
                    text: strings::HELP_MOVE_ONE(),
                },
                HelpRow {
                    keys: &["PgUp", "PgDn"],
                    caption: "",
                    text: strings::HELP_MOVE_PAGE(),
                },
                HelpRow {
                    keys: &["Home", "End"],
                    caption: "",
                    text: strings::HELP_MOVE_ENDS(),
                },
                HelpRow {
                    keys: &[],
                    caption: strings::HELP_CAP_MOUSE(),
                    text: strings::HELP_MOUSE_WHEEL(),
                },
                HelpRow {
                    keys: &[],
                    caption: strings::HELP_CAP_MOUSE(),
                    text: strings::HELP_MOUSE_ROW(),
                },
            ],
        },
        HelpGroup {
            title: strings::HELP_GROUP_FOLDER(),
            rows: vec![
                HelpRow {
                    keys: &["BKSP"],
                    caption: "",
                    text: strings::HELP_FOLDER_UP(),
                },
                HelpRow {
                    keys: &["ENTER"],
                    caption: "",
                    text: strings::HELP_FOLDER_OPEN(),
                },
                HelpRow {
                    keys: &["F1", "F3"],
                    caption: "",
                    text: strings::HELP_FOLDER_SIDE(),
                },
                HelpRow {
                    keys: &[],
                    caption: strings::HELP_CAP_MOUSE(),
                    text: strings::HELP_MOUSE_SIDE(),
                },
                HelpRow {
                    keys: &[],
                    caption: strings::HELP_CAP_MOUSE(),
                    text: strings::HELP_MOUSE_CRUMB(),
                },
            ],
        },
        HelpGroup {
            title: strings::HELP_GROUP_SONG(),
            rows: vec![
                HelpRow {
                    keys: &["ENTER"],
                    caption: "",
                    text: strings::HELP_SONG_PLAY(),
                },
                HelpRow {
                    keys: &["A"],
                    caption: "",
                    text: strings::HELP_SONG_AUTO(),
                },
                HelpRow {
                    keys: &["R"],
                    caption: "",
                    text: strings::HELP_SONG_REPLAY(),
                },
                HelpRow {
                    keys: &["LEFT", "RIGHT"],
                    caption: "",
                    text: strings::HELP_SONG_CHART(),
                },
                HelpRow {
                    keys: &[],
                    caption: strings::HELP_CAP_MOUSE(),
                    text: strings::HELP_MOUSE_AGAIN(),
                },
            ],
        },
        HelpGroup {
            title: strings::HELP_GROUP_OPTIONS(),
            rows: vec![
                HelpRow {
                    keys: &["TAB", "O"],
                    caption: "",
                    text: strings::HELP_OPTIONS(),
                },
                HelpRow {
                    keys: &["F4"],
                    caption: "",
                    text: strings::HELP_SETTINGS(),
                },
                HelpRow {
                    keys: &["F12", "C"],
                    caption: "",
                    text: strings::HELP_KEYS(),
                },
                HelpRow {
                    keys: &[],
                    caption: strings::HELP_CAP_MOUSE(),
                    text: strings::HELP_MOUSE_BUTTONS(),
                },
            ],
        },
        HelpGroup {
            title: strings::HELP_GROUP_FILTER(),
            rows: vec![
                HelpRow {
                    keys: &["/"],
                    caption: "",
                    text: strings::HELP_SEARCH(),
                },
                HelpRow {
                    keys: &["F2"],
                    caption: "",
                    text: strings::HELP_SORT(),
                },
                HelpRow {
                    keys: &["F10"],
                    caption: "",
                    text: strings::HELP_FILTER(),
                },
                HelpRow {
                    keys: &["F6"],
                    caption: "",
                    text: strings::HELP_SOURCE(),
                },
                HelpRow {
                    keys: &[],
                    caption: strings::HELP_CAP_MOUSE(),
                    text: strings::HELP_MOUSE_FILTER(),
                },
            ],
        },
        HelpGroup {
            title: strings::HELP_GROUP_MISC(),
            rows: vec![
                HelpRow {
                    keys: &["ESC"],
                    caption: "",
                    text: strings::HELP_BACK_QUIT(),
                },
                HelpRow {
                    keys: &["M"],
                    caption: "",
                    text: strings::HELP_SONG_MENU(),
                },
                HelpRow {
                    keys: &["F5"],
                    caption: "",
                    text: strings::HELP_RESCAN(),
                },
                HelpRow {
                    keys: &["?", "H"],
                    caption: "",
                    text: strings::HELP_HELP(),
                },
                HelpRow {
                    keys: &[],
                    caption: strings::HELP_CAP_DROP(),
                    text: strings::HELP_DROP(),
                },
            ],
        },
    ]
}

/// The help overlay over song select: every key and mouse action, in two
/// columns of three groups. A click outside the panel, `?` or ESC closes it.
pub fn draw_help_overlay(ui: &mut Ui, vp: &Viewport) {
    let sk = ui.skin;
    let mut hs = HitSink::new(&mut ui.hits, ui.pointer);
    let (c, t) = (&mut ui.canvas, &mut ui.text);
    let s = vp.scale;
    let panel = modal_panel(c, &sk, vp, &mut hs, 1040.0 * s, 580.0 * s, s);
    let inner = panel.inset(28.0 * s);
    t.draw(
        c,
        strings::HELP_TITLE(),
        inner.x,
        inner.y + 24.0 * s,
        &TextStyle::new(22.0 * s).bold().color(theme::TEXT),
    );
    t.draw_in(
        c,
        strings::HELP_CLOSE(),
        Rect::new(inner.x, inner.y + 4.0 * s, inner.w, 24.0 * s),
        Align::Right,
        &TextStyle::new(12.0 * s).color(theme::MUTED),
    );

    let col_gap = 32.0 * s;
    let col_w = (inner.w - col_gap) / 2.0;
    let key_w = 150.0 * s;
    for (i, group) in help_groups().iter().enumerate() {
        let gx = inner.x + (i % 2) as f32 * (col_w + col_gap);
        let gy = inner.y + 52.0 * s + (i / 2) as f32 * 160.0 * s;
        t.draw(
            c,
            group.title,
            gx,
            gy + 16.0 * s,
            &TextStyle::new(14.0 * s).bold().color(theme::CYAN),
        );
        c.fill_rect(Rect::new(gx, gy + 24.0 * s, col_w, s.max(1.0)), theme::LINE);
        for (j, row) in group.rows.iter().enumerate() {
            let ry = gy + 36.0 * s + j as f32 * 24.0 * s;
            let mut kx = gx;
            if row.keys.is_empty() {
                t.draw(
                    c,
                    row.caption,
                    kx,
                    ry + 16.0 * s,
                    &caption(12.0, s).color(theme::MUTED2),
                );
            }
            for key in row.keys {
                let kw = keycap_width(c, t, key, s);
                keycap(c, t, &sk, key, Rect::new(kx, ry + 2.0 * s, kw, 20.0 * s), s);
                kx += kw + 6.0 * s;
            }
            let text = t
                .fit(
                    c,
                    row.text,
                    col_w - key_w,
                    &TextStyle::new(13.0 * s).color(theme::TEXT.with_alpha(215)),
                )
                .into_owned();
            t.draw(
                c,
                &text,
                gx + key_w,
                ry + 16.0 * s,
                &TextStyle::new(13.0 * s).color(theme::TEXT.with_alpha(215)),
            );
        }
    }
}

/// The songs the last install left out, one row each: the file or folder
/// name and why. A click outside the panel (or ESC) closes it.
pub fn draw_skipped_overlay(ui: &mut Ui, vp: &Viewport, rows: &[(String, String)]) {
    const ROW_H: f32 = 26.0;
    const SHOWN: usize = 14;
    let sk = ui.skin;
    let mut hs = HitSink::new(&mut ui.hits, ui.pointer);
    let (c, t) = (&mut ui.canvas, &mut ui.text);
    let s = vp.scale;
    let shown = rows.len().min(SHOWN);
    let h = (92.0 + ROW_H * shown.max(1) as f32 + if rows.len() > SHOWN { ROW_H } else { 0.0 }) * s;
    let panel = modal_panel(c, &sk, vp, &mut hs, 760.0 * s, h, s);
    let inner = panel.inset(28.0 * s);
    t.draw(
        c,
        strings::SKIPPED_TITLE(),
        inner.x,
        inner.y + 24.0 * s,
        &TextStyle::new(20.0 * s).bold().color(theme::TEXT),
    );
    t.draw_in(
        c,
        strings::SKIPPED_CLOSE(),
        Rect::new(inner.x, inner.y + 4.0 * s, inner.w, 24.0 * s),
        Align::Right,
        &TextStyle::new(12.0 * s).color(theme::MUTED),
    );
    let name_w = 300.0 * s;
    let name_style = TextStyle::new(13.0 * s).color(theme::TEXT);
    let reason_style = TextStyle::new(13.0 * s).color(theme::MUTED);
    for (i, (name, reason)) in rows.iter().take(SHOWN).enumerate() {
        let y = inner.y + 52.0 * s + i as f32 * ROW_H * s;
        if i > 0 {
            c.fill_rect(Rect::new(inner.x, y, inner.w, s.max(1.0)), theme::LINE);
        }
        let name = t.fit(c, name, name_w - 16.0 * s, &name_style).into_owned();
        t.draw(c, &name, inner.x, y + 18.0 * s, &name_style);
        let reason = t
            .fit(c, reason, inner.w - name_w, &reason_style)
            .into_owned();
        t.draw(c, &reason, inner.x + name_w, y + 18.0 * s, &reason_style);
    }
    if rows.len() > SHOWN {
        let more = (rows.len() - SHOWN).to_string();
        t.draw(
            c,
            &strings::fill(strings::SKIPPED_MORE(), &[&more]),
            inner.x,
            inner.y + 52.0 * s + SHOWN as f32 * ROW_H * s + 18.0 * s,
            &TextStyle::new(12.0 * s).color(theme::MUTED2),
        );
    }
}

/// A question about a song being added that is already in the library (B18):
/// the title, info lines (`true` draws one highlighted: the clearly better
/// key sound set), then one button per answer. It stays until answered: a
/// click outside does nothing.
pub fn draw_install_question(
    ui: &mut Ui,
    vp: &Viewport,
    title: &str,
    lines: &[(String, bool)],
    items: &[&str],
    selected: usize,
) {
    const ROW_H: f32 = 44.0;
    const LINE_H: f32 = 24.0;
    let sk = ui.skin;
    let mut hs = HitSink::new(&mut ui.hits, ui.pointer);
    let (c, t) = (&mut ui.canvas, &mut ui.text);
    let s = vp.scale;
    let lines_h = LINE_H * lines.len() as f32;
    let h = (104.0 + lines_h + ROW_H * items.len() as f32) * s;
    let panel = modal_panel(c, &sk, vp, &mut hs, 640.0 * s, h, s);
    let inner = panel.inset(28.0 * s);
    let title_style = TextStyle::new(20.0 * s).bold().color(theme::TEXT);
    let fitted = t.fit(c, title, inner.w, &title_style).into_owned();
    t.draw(c, &fitted, inner.x, inner.y + 24.0 * s, &title_style);
    t.draw(
        c,
        strings::MENU_KEYS(),
        inner.x,
        inner.y + 48.0 * s,
        &TextStyle::new(12.0 * s).color(theme::MUTED),
    );
    for (i, (line, hot)) in lines.iter().enumerate() {
        let st = TextStyle::new(13.0 * s).color(if *hot { theme::CYAN } else { theme::TEXT });
        let line = t.fit(c, line, inner.w, &st).into_owned();
        t.draw(
            c,
            &line,
            inner.x,
            inner.y + (78.0 + LINE_H * i as f32) * s,
            &st,
        );
    }
    let top = inner.y + (70.0 + lines_h) * s;
    for (i, label) in items.iter().enumerate() {
        let r = Rect::new(
            inner.x,
            top + i as f32 * ROW_H * s,
            inner.w,
            (ROW_H - 8.0) * s,
        );
        hs.add(r, HitId::MenuItem(i));
        let hot = hs.hovered(r) || i == selected;
        chip_frame(c, &sk, r, i == selected, hot, false, s);
        let st = TextStyle::new(14.0 * s).bold().color(if hot {
            theme::TEXT
        } else {
            theme::TEXT.with_alpha(200)
        });
        t.draw_in(
            c,
            label,
            Rect::new(r.x + 14.0 * s, r.y, r.w - 28.0 * s, r.h),
            Align::Left,
            &st,
        );
    }
}

/// The song menu: the song's title, an optional warning line, then one
/// button per row. `danger` marks the row drawn in the warning colour (the
/// confirm page's delete). A click outside closes it (`Blocker`).
pub fn draw_song_menu(
    ui: &mut Ui,
    vp: &Viewport,
    title: &str,
    picture: Option<beetle_core::ChartId>,
    note: Option<&str>,
    items: &[&str],
    selected: usize,
    danger: Option<usize>,
) {
    const ROW_H: f32 = 44.0;
    let sk = ui.skin;
    let mut hs = HitSink::new(&mut ui.hits, ui.pointer);
    let (c, t) = (&mut ui.canvas, &mut ui.text);
    let s = vp.scale;
    let note_h = if note.is_some() { 26.0 } else { 0.0 };
    let h = (96.0 + note_h + ROW_H * items.len() as f32) * s;
    let panel = modal_panel(c, &sk, vp, &mut hs, 460.0 * s, h, s);
    let inner = panel.inset(28.0 * s);
    // A disc song's title picture stands in for the text.
    match picture.and_then(|id| ui.words.get(id)?.title) {
        Some(region) => {
            let (w, h) = crate::words::drawn_size(region, 22.0 * s, inner.w);
            c.sprite(
                region,
                Rect::new(inner.x, inner.y + 27.0 * s - h, w, h),
                theme::TEXT,
            );
        }
        None => {
            let title_style = TextStyle::new(20.0 * s).bold().color(theme::TEXT);
            let fitted = t.fit(c, title, inner.w, &title_style).into_owned();
            t.draw(c, &fitted, inner.x, inner.y + 24.0 * s, &title_style);
        }
    }
    let keys_style = TextStyle::new(12.0 * s).color(theme::MUTED);
    t.draw(
        c,
        strings::MENU_KEYS(),
        inner.x,
        inner.y + 48.0 * s,
        &keys_style,
    );
    if let Some(note) = note {
        let st = TextStyle::new(13.0 * s).color(theme::MAGENTA);
        let note = t.fit(c, note, inner.w, &st).into_owned();
        t.draw(c, &note, inner.x, inner.y + 74.0 * s, &st);
    }
    let top = inner.y + (62.0 + note_h) * s;
    for (i, label) in items.iter().enumerate() {
        let r = Rect::new(
            inner.x,
            top + i as f32 * ROW_H * s,
            inner.w,
            (ROW_H - 8.0) * s,
        );
        hs.add(r, HitId::MenuItem(i));
        let hot = hs.hovered(r) || i == selected;
        if danger == Some(i) {
            c.nine(
                &sk.panel_sm,
                r,
                theme::MAGENTA.with_alpha(if hot { 200 } else { 90 }),
            );
        } else {
            chip_frame(c, &sk, r, i == selected, hot, false, s);
        }
        let st = TextStyle::new(14.0 * s).bold().color(if hot {
            theme::TEXT
        } else {
            theme::TEXT.with_alpha(200)
        });
        t.draw_in(
            c,
            label,
            Rect::new(r.x + 14.0 * s, r.y, r.w - 28.0 * s, r.h),
            Align::Left,
            &st,
        );
    }
}

/// The Song Folders list (Settings): the linked folders, each with an unlink
/// button, then the add button. `selected` is a folder's index, or
/// `folders.len()` for the add button. A click outside closes it (`Blocker`).
pub fn draw_folders_overlay(ui: &mut Ui, vp: &Viewport, folders: &[String], selected: usize) {
    const ROW_H: f32 = 40.0;
    const SHOWN: usize = 10;
    let sk = ui.skin;
    let mut hs = HitSink::new(&mut ui.hits, ui.pointer);
    let (c, t) = (&mut ui.canvas, &mut ui.text);
    let s = vp.scale;
    // The rows scroll so the selected one stays in view.
    let first = selected
        .min(folders.len().saturating_sub(1))
        .saturating_sub(SHOWN - 1);
    let shown = folders.len().min(SHOWN);
    let h = (150.0 + ROW_H * shown.max(1) as f32) * s;
    let panel = modal_panel(c, &sk, vp, &mut hs, 760.0 * s, h, s);
    let inner = panel.inset(28.0 * s);
    t.draw(
        c,
        strings::FOLDERS_TITLE(),
        inner.x,
        inner.y + 24.0 * s,
        &TextStyle::new(20.0 * s).bold().color(theme::TEXT),
    );
    t.draw_in(
        c,
        strings::FOLDERS_KEYS(),
        Rect::new(inner.x, inner.y + 4.0 * s, inner.w, 24.0 * s),
        Align::Right,
        &TextStyle::new(12.0 * s).color(theme::MUTED),
    );
    let note_style = TextStyle::new(12.0 * s).color(theme::MUTED);
    let note = t
        .fit(c, strings::FOLDERS_NOTE(), inner.w, &note_style)
        .into_owned();
    t.draw(c, &note, inner.x, inner.y + 48.0 * s, &note_style);
    let top = inner.y + 62.0 * s;
    if folders.is_empty() {
        t.draw(
            c,
            strings::FOLDERS_EMPTY(),
            inner.x,
            top + 25.0 * s,
            &TextStyle::new(13.0 * s).color(theme::MUTED2),
        );
    }
    let path_style = TextStyle::new(13.0 * s).color(theme::TEXT);
    let button_w = 110.0 * s;
    for (row, (i, path)) in folders
        .iter()
        .enumerate()
        .skip(first)
        .take(SHOWN)
        .enumerate()
    {
        let r = Rect::new(inner.x, top + row as f32 * ROW_H * s, inner.w, ROW_H * s);
        hs.add(r, HitId::FolderRow(i));
        if i == selected {
            c.nine(&sk.panel_sm, r, theme::CYAN.with_alpha(40));
        } else if row > 0 {
            c.fill_rect(Rect::new(r.x, r.y, r.w, s.max(1.0)), theme::LINE);
        }
        let text = t
            .fit(c, path, r.w - button_w - 28.0 * s, &path_style)
            .into_owned();
        t.draw(c, &text, r.x + 12.0 * s, r.y + 25.0 * s, &path_style);
        let b = Rect::new(
            r.right() - button_w - 6.0 * s,
            r.y + 6.0 * s,
            button_w,
            r.h - 12.0 * s,
        );
        guide_button(
            c,
            t,
            &sk,
            &mut hs,
            b,
            strings::FOLDERS_UNLINK(),
            HitId::UnlinkFolder(i),
            None,
            false,
            s,
        );
    }
    let add = Rect::new(
        inner.x,
        top + ROW_H * shown.max(1) as f32 * s + 14.0 * s,
        180.0 * s,
        32.0 * s,
    );
    guide_button(
        c,
        t,
        &sk,
        &mut hs,
        add,
        strings::FOLDERS_ADD(),
        HitId::LinkFolder,
        None,
        selected >= folders.len(),
        s,
    );
}

/// The overlay over the whole window while a file is dragged over it. It
/// records no click regions: the drop is handled by the window event.
pub fn draw_drop_overlay(ui: &mut Ui, vp: &Viewport) {
    let sk = ui.skin;
    let s = vp.scale;
    let (c, t) = (&mut ui.canvas, &mut ui.text);
    c.fill_rect(
        Rect::new(vp.x, vp.y, vp.width, vp.height),
        theme::BLACK.with_alpha(150),
    );
    let w = 560.0 * s;
    let h = 130.0 * s;
    let panel = Rect::new(
        vp.x + (vp.width - w) / 2.0,
        vp.y + (vp.height - h) / 2.0,
        w,
        h,
    );
    c.halo(&sk.shadow, panel, theme::CYAN.with_alpha(160));
    c.nine(&sk.panel_lg, panel, theme::SURF1);
    c.stroke_rect(panel, s.max(1.0), theme::CYAN.with_alpha(200));
    t.draw_in(
        c,
        strings::DROP_TITLE(),
        Rect::new(panel.x, panel.y + 30.0 * s, panel.w, 30.0 * s),
        Align::Center,
        &TextStyle::new(22.0 * s).bold().color(theme::CYAN),
    );
    t.draw_in(
        c,
        strings::DROP_NOTE(),
        Rect::new(panel.x, panel.y + 74.0 * s, panel.w, 20.0 * s),
        Align::Center,
        &TextStyle::new(13.0 * s).color(theme::MUTED),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use beetle_core::{ClearType, GaugeType, LaneModifier, PlayMode, PlayResult};

    fn song(i: usize) -> SongMetadata {
        SongMetadata {
            id: beetle_core::ChartId::synthetic(i as u64 + 1),
            md5: [0; 16],
            ln_count: 0,
            ln_mode: None,
            legacy_hash: i as u64 + 1,
            file_path: format!("songs/{i}.bms"),
            title: format!("Song number {i} with a fairly long title (ANOTHER)"),
            subtitle: String::new(),
            artist: "Artist 아티스트 アーティスト".into(),
            genre: "TRANCE".into(),
            bpm: 150.0,
            bpm_min: 150.0,
            bpm_max: 150.0,
            play_level: (i % 13) as u32,
            notes_count: 1000 + i,
            play_mode: if i.is_multiple_of(3) {
                PlayMode::Keys14
            } else {
                PlayMode::Keys7
            },
            difficulty: None,
        }
    }

    #[test]
    fn scroll_keeps_cursor_in_window() {
        assert_eq!(centred_start(0, 100, 9), 0);
        assert_eq!(centred_start(4, 100, 9), 0);
        assert_eq!(centred_start(10, 100, 9), 6);
        assert_eq!(centred_start(99, 100, 9), 91);
        assert_eq!(centred_start(3, 5, 9), 0);
    }

    #[test]
    fn window_only_moves_to_show_the_cursor() {
        // The offset stays put while the cursor is inside the window.
        assert_eq!(window_start(20, 22, 100, 9), 20);
        assert_eq!(window_start(20, 28, 100, 9), 20);
        // Leaving the window at either edge moves it the least needed.
        assert_eq!(window_start(20, 29, 100, 9), 21);
        assert_eq!(window_start(20, 19, 100, 9), 19);
        // A stale offset past the end is clamped.
        assert_eq!(window_start(500, 99, 100, 9), 91);
        assert_eq!(window_start(50, 0, 5, 9), 0);
    }

    #[test]
    fn wheel_scrolls_the_offset_and_clamps_it() {
        assert_eq!(scroll_by(0, -1, 100, 9), 0);
        assert_eq!(scroll_by(0, 3, 100, 9), 3);
        assert_eq!(scroll_by(90, 5, 100, 9), 91);
        assert_eq!(scroll_by(3, -10, 100, 9), 0);
        assert_eq!(
            scroll_by(0, 5, 4, 9),
            0,
            "a list shorter than the window stays put"
        );
    }

    #[test]
    fn wheel_moves_the_cursor_only_when_it_leaves_the_view() {
        // Window rows 20..29: a cursor inside stays where it is.
        assert_eq!(clamp_into_window(24, 20, 100, 9), 24);
        assert_eq!(clamp_into_window(10, 20, 100, 9), 20);
        assert_eq!(clamp_into_window(40, 20, 100, 9), 28);
        assert_eq!(clamp_into_window(0, 0, 0, 9), 0);
    }

    #[test]
    fn clicking_a_row_in_a_long_list_keeps_it_under_the_pointer() {
        use crate::hit::{hit_at, HitId};
        let vp = Viewport::new(1280, 720);
        let songs: Vec<_> = (0..60).map(song).collect();
        let rows: Vec<SelectRow> = (0..60).map(SelectRow::Song).collect();
        let tables = TableIndex::default();
        let scores = ScoreStore::default();
        let chips: Vec<String> = Vec::new();
        let crumbs = vec!["전체".to_string(), "전체 곡".to_string()];
        let visible = visible_rows(&vp);
        assert!(visible < 60, "the list must be longer than the window");
        let frame = |selected: usize, scroll: usize| SelectFrame {
            viewport: &vp,
            now: std::time::Instant::now(),
            songs: &songs,
            tables: &tables,
            ln_option: LnOption::Auto,
            rows: &rows,
            selected,
            motion: SelectMotion::at_rest(window_start(
                scroll,
                selected,
                rows.len(),
                visible_rows(&vp),
            )),
            library_empty: false,
            scores: &scores,
            crumbs: &crumbs,
            sort: "TITLE",
            search: "",
            search_active: false,
            preedit: "",
            jacket: None,
            ambient: None,
            option_chips: &chips,
            quick_chips: 0,
            auto_play: false,
            has_replay: false,
            preview_secs: None,
            filter: FilterBar::default(),
            disc_source: None,
            result_count: None,
            sort_menu: None,
            show_help: false,
            needs_body: &|_| None,
        };
        let mut ui = Ui::new(vp.scale);
        // The cursor on row 0, the window at the top. Find a row lower in the window.
        ui.begin(1280, 720, vp.scale);
        draw_song_select(&mut ui, &frame(0, 0));
        let k = visible - 2;
        let row_rect = ui
            .hits
            .iter()
            .find(|h| h.id == HitId::ListRow(k))
            .expect("row k is on screen")
            .rect;
        let point = (row_rect.x + 40.0, row_rect.y + row_rect.h / 2.0);
        assert_eq!(hit_at(&ui.hits, point.0, point.1), Some(HitId::ListRow(k)));

        // The click selects row k and leaves the window alone, so the same
        // point hits the same row again (a second click plays it).
        ui.begin(1280, 720, vp.scale);
        draw_song_select(&mut ui, &frame(k, 0));
        assert_eq!(hit_at(&ui.hits, point.0, point.1), Some(HitId::ListRow(k)));
    }

    /// A 60-song list at 1280×720 with `selected` and `motion`, the rest at rest.
    fn motion_frame<'a>(
        vp: &'a Viewport,
        songs: &'a [SongMetadata],
        rows: &'a [SelectRow<'a>],
        tables: &'a TableIndex,
        scores: &'a ScoreStore,
        chips: &'a [String],
        crumbs: &'a [String],
        selected: usize,
        motion: SelectMotion,
    ) -> SelectFrame<'a> {
        SelectFrame {
            viewport: vp,
            now: std::time::Instant::now(),
            songs,
            tables,
            ln_option: LnOption::Auto,
            rows,
            selected,
            motion,
            library_empty: false,
            scores,
            crumbs,
            sort: "TITLE",
            search: "",
            search_active: false,
            preedit: "",
            jacket: None,
            ambient: None,
            option_chips: chips,
            quick_chips: 0,
            auto_play: false,
            has_replay: false,
            preview_secs: None,
            filter: FilterBar::default(),
            disc_source: None,
            result_count: None,
            sort_menu: None,
            show_help: false,
            needs_body: &|_| None,
        }
    }

    #[test]
    fn eased_list_and_fades_are_one_batch() {
        let vp = Viewport::new(1280, 720);
        let songs: Vec<_> = (0..60).map(song).collect();
        let rows: Vec<SelectRow> = (0..60).map(SelectRow::Song).collect();
        let tables = TableIndex::default();
        let scores = ScoreStore::default();
        let chips: Vec<String> = Vec::new();
        let crumbs = vec!["전체".to_string(), "전체 곡".to_string()];
        let mut ui = Ui::new(vp.scale);
        let moving = [
            SelectMotion {
                scroll: 3.4,
                emphasis: 0.3,
                detail: 0.5,
            },
            // Halfway through a scroll that ends past the last window start.
            SelectMotion {
                scroll: 50.9,
                emphasis: 0.0,
                detail: 0.0,
            },
            SelectMotion::at_rest(7),
        ];
        for motion in moving {
            ui.begin(1280, 720, vp.scale);
            let frame = motion_frame(
                &vp, &songs, &rows, &tables, &scores, &chips, &crumbs, 8, motion,
            );
            draw_song_select(&mut ui, &frame);
            assert_eq!(ui.canvas.debug_batches().len(), 1, "motion={motion:?}");
        }
    }

    #[test]
    fn hit_rects_follow_the_fractional_scroll() {
        use crate::hit::{hit_at, HitId};
        let vp = Viewport::new(1280, 720);
        let songs: Vec<_> = (0..60).map(song).collect();
        let rows: Vec<SelectRow> = (0..60).map(SelectRow::Song).collect();
        let tables = TableIndex::default();
        let scores = ScoreStore::default();
        let chips: Vec<String> = Vec::new();
        let crumbs = vec!["전체".to_string(), "전체 곡".to_string()];
        let mut ui = Ui::new(vp.scale);
        let motion = SelectMotion {
            scroll: 3.25,
            emphasis: 1.0,
            detail: 1.0,
        };
        ui.begin(1280, 720, vp.scale);
        let frame = motion_frame(
            &vp, &songs, &rows, &tables, &scores, &chips, &crumbs, 5, motion,
        );
        draw_song_select(&mut ui, &frame);

        let s = vp.scale;
        let step = (ROW_H + ROW_GAP) * s;
        let list_top = content_rect(&vp).y;
        let rect_of = |i: usize| {
            ui.hits
                .iter()
                .find(|h| h.id == HitId::ListRow(i))
                .expect("row is on screen")
                .rect
        };
        // Row 4 is whole: its top sits three-quarters of a row below the list's top.
        let r4 = rect_of(4);
        assert!((r4.y - (list_top + 0.75 * step)).abs() < 0.01, "y={}", r4.y);
        assert!((r4.h - ROW_H * s).abs() < 0.01, "h={}", r4.h);
        let (cx, cy) = (r4.x + r4.w / 2.0, r4.y + r4.h / 2.0);
        assert_eq!(hit_at(&ui.hits, cx, cy), Some(HitId::ListRow(4)));

        // Row 3 is cut by the list's top edge: it is drawn but takes no clicks.
        let drawn_row = |i: usize| ui.hits.iter().any(|h| h.id == HitId::ListRow(i));
        assert!(!drawn_row(3), "a row cut by the top edge must not be hit");
        let top_cut_x = 40.0;
        assert_ne!(
            hit_at(&ui.hits, top_cut_x, list_top + 1.0),
            Some(HitId::ListRow(3))
        );
        // The row past the bottom edge is cut too: no hit, while the rows
        // above it still get one.
        let list = content_rect(&vp);
        let bottom = list.y + list.h;
        let bottom_cut = (3..=12).find(|&i| {
            let y = list.y + (i as f32 - 3.25) * step;
            y < bottom && y + ROW_H * s > bottom
        });
        assert_eq!(bottom_cut, Some(12), "row 12 is the one cut at the bottom");
        assert!(
            !drawn_row(12),
            "a row cut by the bottom edge must not be hit"
        );
        assert!(drawn_row(11), "the last whole row keeps its hit");
        let r11 = rect_of(11);
        assert_eq!(
            hit_at(&ui.hits, r11.x + r11.w / 2.0, r11.y + r11.h / 2.0),
            Some(HitId::ListRow(11))
        );
    }

    #[test]
    fn hit_regions_follow_the_drawn_layout() {
        use crate::hit::{hit_at, HitId};
        let vp = Viewport::new(1280, 720);
        let songs: Vec<_> = (0..40).map(song).collect();
        let rows: Vec<SelectRow> = (0..40).map(SelectRow::Song).collect();
        let tables = TableIndex::default();
        let scores = ScoreStore::default();
        let chips: Vec<String> = Vec::new();
        let mut ui = Ui::new(vp.scale);
        let frame = SelectFrame {
            viewport: &vp,
            now: std::time::Instant::now(),
            songs: &songs,
            tables: &tables,
            ln_option: LnOption::Auto,
            rows: &rows,
            selected: 5,
            motion: SelectMotion::at_rest(0),
            library_empty: false,
            scores: &scores,
            crumbs: &["전체".to_string(), "전체 곡".to_string()],
            sort: "TITLE",
            search: "",
            search_active: false,
            preedit: "",
            jacket: None,
            ambient: None,
            option_chips: &chips,
            quick_chips: 0,
            auto_play: false,
            has_replay: true,
            preview_secs: None,
            filter: FilterBar::default(),
            disc_source: None,
            result_count: None,
            sort_menu: None,
            show_help: false,
            needs_body: &|_| None,
        };

        ui.begin(1280, 720, vp.scale);
        draw_song_select(&mut ui, &frame);
        let rows: Vec<_> = ui
            .hits
            .iter()
            .filter_map(|h| match h.id {
                HitId::ListRow(i) => Some((i, h.rect)),
                _ => None,
            })
            .collect();
        assert!(!rows.is_empty());
        for (i, r) in &rows {
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            assert_eq!(hit_at(&ui.hits, cx, cy), Some(HitId::ListRow(*i)));
        }
        for id in [
            HitId::PlayOptions,
            HitId::OpenSettings,
            HitId::Search,
            HitId::Sort,
            HitId::FolderPrev,
            HitId::FolderNext,
            HitId::Play,
            HitId::Replay,
        ] {
            let (x, y) = hit_center(&ui.hits, id);
            assert_eq!(hit_at(&ui.hits, x, y), Some(id));
        }

        // Footer key hints are buttons inside the footer (the crumbs make BKSP show).
        let footer_top = vp.y + vp.height - FOOTER_H * vp.scale;
        for id in [
            HitId::Play,
            HitId::FolderUp,
            HitId::PlayOptions,
            HitId::Help,
        ] {
            let r = ui.hits.iter().rev().find(|h| h.id == id).expect("hit").rect;
            assert!(r.y >= footer_top, "{id:?} is outside the footer");
            let (x, y) = hit_center(&ui.hits, id);
            assert_eq!(hit_at(&ui.hits, x, y), Some(id));
        }

        // An open options modal sits above the rows: a click on a row's
        // position outside the panel reaches the blocker, not the row.
        ui.begin(1280, 720, vp.scale);
        draw_song_select(&mut ui, &frame);
        draw_options_modal(
            &mut ui,
            &vp,
            &panel_lines(),
            1,
            ("GAUGE", "help"),
            OptionsPreview {
                green_ms: 500.0,
                lane_cover: 0.2,
            },
        );
        let (rx, ry) = (rows[0].1.x + 10.0, rows[0].1.y + 10.0);
        assert_eq!(hit_at(&ui.hits, rx, ry), Some(HitId::Blocker));
        assert_eq!(hit_at(&ui.hits, 2.0, 2.0), Some(HitId::Blocker));
        // Empty panel space (above the first row) is the panel, not the blocker.
        let panel = ui
            .hits
            .iter()
            .find(|h| h.id == HitId::ModalPanel)
            .expect("panel")
            .rect;
        assert_eq!(
            hit_at(&ui.hits, panel.x + 4.0, panel.y + 4.0),
            Some(HitId::ModalPanel)
        );
        let (ox, oy) = hit_center(&ui.hits, HitId::OptionNext(1));
        assert_eq!(hit_at(&ui.hits, ox, oy), Some(HitId::OptionNext(1)));
        let (ax, ay) = hit_center(&ui.hits, HitId::OptionRow(0));
        assert_eq!(hit_at(&ui.hits, ax, ay), Some(HitId::OptionRow(0)));

        // The exit prompt: its buttons sit above its own blocker and panel.
        ui.begin(1280, 720, vp.scale);
        draw_exit_modal(&mut ui, &vp);
        let (qx, qy) = hit_center(&ui.hits, HitId::ExitQuit);
        assert_eq!(hit_at(&ui.hits, qx, qy), Some(HitId::ExitQuit));
        let (cx, cy) = hit_center(&ui.hits, HitId::ExitCancel);
        assert_eq!(hit_at(&ui.hits, cx, cy), Some(HitId::ExitCancel));
        assert_eq!(hit_at(&ui.hits, 2.0, 2.0), Some(HitId::Blocker));
    }

    /// Two rows of the play options panel, the first under a section header.
    fn panel_lines() -> Vec<OptionLine<'static>> {
        vec![
            OptionLine {
                section: Some("플레이"),
                label: "그린 넘버",
                value: "500 ms".into(),
                stepper: true,
            },
            OptionLine {
                section: None,
                label: "GAUGE",
                value: "GROOVE".into(),
                stepper: true,
            },
        ]
    }

    /// Center of the first region recorded as `id`.
    fn hit_center(hits: &[crate::hit::Hit], id: crate::hit::HitId) -> (f32, f32) {
        let r = hits.iter().find(|h| h.id == id).expect("recorded").rect;
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn screen_and_modals_are_one_batch() {
        screen_and_modals_are_one_batch_at(100);
    }

    #[test]
    fn at_150_percent_ui_scale_the_screen_and_modals_are_one_batch() {
        screen_and_modals_are_one_batch_at(150);
    }

    fn screen_and_modals_are_one_batch_at(ui_percent: u32) {
        let vp = Viewport::new(1280, 720).with_ui_scale(ui_percent);
        let songs: Vec<_> = (0..40).map(song).collect();
        let tables = TableIndex::default();
        let mut scores = ScoreStore::default();
        scores.update(PlayResult {
            chart: beetle_core::ChartId::synthetic(6),
            ln: None,
            lamp: ClearType::FullCombo,
            ex_score: 1900,
            max_combo: 800,
            pgreat_count: 900,
            great_count: 100,
            good_count: 5,
            bad_count: 0,
            poor_count: 0,
            miss_count: 0,
            total_notes: 1010,
            modifier: LaneModifier::Regular,
            gauge: GaugeType::Groove,
            random_seed: None,
            played_at: 0,
        });
        let chips = vec!["그린 500".to_string(), "REGULAR".into(), "GROOVE".into()];
        let mut ui = Ui::new(vp.scale);
        for (selected, search) in [(5, ""), (30, "zzz"), (0, "")] {
            let rows: Vec<SelectRow> = if search.is_empty() {
                (0..40).map(SelectRow::Song).collect()
            } else {
                Vec::new()
            };
            ui.begin(1280, 720, vp.scale);
            let frame = SelectFrame {
                viewport: &vp,
                now: std::time::Instant::now(),
                songs: &songs,
                tables: &tables,
                ln_option: LnOption::Auto,
                rows: &rows,
                selected,
                motion: SelectMotion::at_rest(0),
                library_empty: false,
                scores: &scores,
                crumbs: &["전체".to_string(), "전체 곡".to_string()],
                sort: "TITLE",
                search,
                search_active: !search.is_empty(),
                preedit: "",
                jacket: None,
                ambient: None,
                option_chips: &chips,
                quick_chips: 0,
                auto_play: selected == 0,
                has_replay: selected == 5,
                preview_secs: None,
                filter: FilterBar::default(),
                disc_source: None,
                result_count: None,
                sort_menu: None,
                show_help: false,
                needs_body: &|_| None,
            };
            draw_song_select(&mut ui, &frame);
            draw_options_modal(
                &mut ui,
                &vp,
                &panel_lines(),
                1,
                ("GAUGE", "help"),
                OptionsPreview {
                    green_ms: 500.0,
                    lane_cover: 0.2,
                },
            );
            draw_exit_modal(&mut ui, &vp);
            assert_eq!(
                ui.canvas.debug_batches().len(),
                1,
                "selected={selected} search={search:?}"
            );
        }
    }

    #[test]
    fn help_guide_and_drop_overlays_are_one_batch() {
        use crate::hit::hit_at;
        let vp = Viewport::new(1280, 720);
        let tables = TableIndex::default();
        let scores = ScoreStore::default();
        let chips: Vec<String> = Vec::new();
        let crumbs = vec!["전체".to_string(), "전체 곡".to_string()];
        let mut ui = Ui::new(vp.scale);
        // The first-run guide: an empty library (no songs, no rows).
        let rows: Vec<SelectRow> = Vec::new();
        let guide = SelectFrame {
            viewport: &vp,
            now: std::time::Instant::now(),
            songs: &[],
            tables: &tables,
            ln_option: LnOption::Auto,
            rows: &rows,
            selected: 0,
            motion: SelectMotion::at_rest(0),
            library_empty: true,
            scores: &scores,
            crumbs: &crumbs,
            sort: "TITLE",
            search: "",
            search_active: false,
            preedit: "",
            jacket: None,
            ambient: None,
            option_chips: &chips,
            quick_chips: 0,
            auto_play: false,
            has_replay: false,
            preview_secs: None,
            filter: FilterBar::default(),
            disc_source: None,
            result_count: None,
            sort_menu: None,
            show_help: false,
            needs_body: &|_| None,
        };
        ui.begin(1280, 720, vp.scale);
        draw_song_select(&mut ui, &guide);
        assert_eq!(ui.canvas.debug_batches().len(), 1, "guide");
        let ids: Vec<HitId> = ui.hits.iter().map(|h| h.id).collect();
        assert!(ids.contains(&HitId::LinkFolder));
        assert!(
            !ids.contains(&HitId::ListRow(0)),
            "the guide replaces the list"
        );

        ui.begin(1280, 720, vp.scale);
        draw_song_select(&mut ui, &guide);
        draw_help_overlay(&mut ui, &vp);
        assert_eq!(ui.canvas.debug_batches().len(), 1, "help");
        // The overlay blocks the footer and the list; its panel swallows clicks.
        let blocker = ui.hits.iter().rev().find(|h| h.id == HitId::Blocker);
        assert!(blocker.is_some());
        let footer_help = ui
            .hits
            .iter()
            .find(|h| h.id == HitId::Help)
            .expect("footer ?");
        let (hx, hy) = (
            footer_help.rect.x + footer_help.rect.w / 2.0,
            footer_help.rect.y + footer_help.rect.h / 2.0,
        );
        assert_eq!(hit_at(&ui.hits, hx, hy), Some(HitId::Blocker));
        let panel = ui
            .hits
            .iter()
            .find(|h| h.id == HitId::ModalPanel)
            .expect("panel")
            .rect;
        assert_eq!(
            hit_at(&ui.hits, panel.x + 2.0, panel.y + 2.0),
            Some(HitId::ModalPanel)
        );

        ui.begin(1280, 720, vp.scale);
        draw_drop_overlay(&mut ui, &vp);
        assert_eq!(ui.canvas.debug_batches().len(), 1, "drop");
    }

    #[test]
    fn a_chip_window_always_holds_the_chosen_chip_and_fits_the_budget() {
        let w = [10.0; 8];
        // All fit in a wide row.
        assert_eq!(chip_window(&w, 3, 2.0, 200.0), (0, 8));
        // Room for three, grown to the right first: 3 × 10 + 2 × 2 = 34 fits, a fourth does not.
        assert_eq!(chip_window(&w, 4, 2.0, 38.0), (4, 7));
        // Where the right runs out, the run grows to the left.
        assert_eq!(chip_window(&w, 7, 2.0, 38.0), (5, 8));
        // Even a too-small budget keeps the chosen chip.
        assert_eq!(chip_window(&w, 7, 2.0, 0.0), (7, 8));
        assert_eq!(chip_window(&[], 0, 2.0, 100.0), (0, 0));
    }

    #[test]
    fn footer_count_is_in_charts() {
        let charts = [3usize, 4, 5];
        assert_eq!(row_charts(&SelectRow::Song(0)), 1);
        assert_eq!(
            row_charts(&SelectRow::Group {
                title: "Baby",
                charts: &charts,
                selected: 0,
                labels: &[],
            }),
            3
        );
        let lamps = [0; LAMP_COUNT];
        assert_eq!(
            row_charts(&SelectRow::Folder {
                label: "7K",
                count: 23,
                lamps,
            }),
            23
        );
    }

    #[test]
    fn help_lists_every_row_with_a_key_or_a_caption() {
        assert_eq!(help_groups().len(), 6);
        for group in &help_groups() {
            assert!(!group.rows.is_empty(), "{}", group.title);
            for row in &group.rows {
                assert!(
                    !row.keys.is_empty() || !row.caption.is_empty(),
                    "{}: {}",
                    group.title,
                    row.text
                );
            }
        }
    }

    #[test]
    fn ime_caret_sits_in_the_search_box_after_the_preedit() {
        use crate::hit::HitId;
        let vp = Viewport::new(1280, 720);
        let songs: Vec<_> = (0..4).map(song).collect();
        let rows: Vec<SelectRow> = (0..4).map(SelectRow::Song).collect();
        let crumbs = vec!["전체".to_string(), "전체 곡".to_string()];
        let tables = TableIndex::default();
        let scores = ScoreStore::default();
        let chips: Vec<String> = Vec::new();
        let mut ui = Ui::new(vp.scale);
        let frame = |search: &'static str, preedit: &'static str, active: bool| SelectFrame {
            viewport: &vp,
            now: std::time::Instant::now(),
            songs: &songs,
            tables: &tables,
            ln_option: LnOption::Auto,
            rows: &rows,
            selected: 0,
            motion: SelectMotion::at_rest(0),
            library_empty: false,
            scores: &scores,
            crumbs: &crumbs,
            sort: "TITLE",
            search,
            search_active: active,
            preedit,
            jacket: None,
            ambient: None,
            option_chips: &chips,
            quick_chips: 0,
            auto_play: false,
            has_replay: false,
            preview_secs: None,
            filter: FilterBar::default(),
            disc_source: None,
            result_count: None,
            sort_menu: None,
            show_help: false,
            needs_body: &|_| None,
        };

        ui.begin(1280, 720, vp.scale);
        draw_song_select(&mut ui, &frame("", "", false));
        assert_eq!(ui.ime_caret, None, "no caret while the search is closed");

        ui.begin(1280, 720, vp.scale);
        draw_song_select(&mut ui, &frame("가을", "밤", true));
        let caret = ui.ime_caret.expect("caret while searching");
        let boxed = ui
            .hits
            .iter()
            .find(|h| h.id == HitId::Search)
            .expect("search box")
            .rect;
        assert!(
            caret.x > boxed.x && caret.x < boxed.right(),
            "{caret:?} in {boxed:?}"
        );
        assert!(caret.y >= boxed.y && caret.bottom() <= boxed.bottom());

        // The preedit moves the caret right of the committed query alone.
        ui.begin(1280, 720, vp.scale);
        draw_song_select(&mut ui, &frame("가을", "", true));
        let without = ui.ime_caret.expect("caret");
        assert!(caret.x > without.x);
    }
}

#[cfg(test)]
mod jacket_tests {
    use super::*;
    use crate::jacket::{jacket_seed, JacketKey, THUMB_PX};
    use beetle_core::{PlayMode, SongMetadata};

    fn song(i: usize) -> SongMetadata {
        SongMetadata {
            id: beetle_core::ChartId::synthetic(i as u64 + 1),
            md5: [0; 16],
            ln_count: 0,
            ln_mode: None,
            legacy_hash: i as u64 + 1,
            file_path: format!("songs/{i}.bms"),
            title: format!("Song number {i} with a fairly long title"),
            subtitle: String::new(),
            artist: "Artist 아티스트".into(),
            genre: "TRANCE".into(),
            bpm: 150.0,
            bpm_min: 150.0,
            bpm_max: 150.0,
            play_level: (i % 13) as u32,
            notes_count: 1000 + i,
            play_mode: PlayMode::Keys7,
            difficulty: None,
        }
    }

    /// Draws the list, with thumbnails resident for the first rows when
    /// `with_jackets`. Returns the batch count and the hit regions.
    fn draw(
        ui: &mut Ui,
        songs: &[SongMetadata],
        rows: &[SelectRow],
        with_jackets: bool,
    ) -> (usize, Vec<(HitId, (f32, f32, f32, f32))>) {
        let vp = Viewport::new(1280, 720);
        let tables = TableIndex::default();
        let scores = ScoreStore::default();
        let chips: Vec<String> = Vec::new();
        let crumbs = vec!["전체".to_string(), "전체 곡".to_string()];
        ui.begin(1280, 720, vp.scale);
        if with_jackets {
            let art = vec![180u8; (THUMB_PX * THUMB_PX * 4) as usize];
            for (i, s) in songs.iter().enumerate().take(12) {
                if i % 2 == 0 {
                    let key = JacketKey::Chart(s.id);
                    assert!(ui.jackets.insert(ui.canvas.atlas_mut(), key, &art));
                } else {
                    let seed = jacket_seed(&s.title, &s.artist);
                    assert!(ui.jackets.ensure_placeholder(ui.canvas.atlas_mut(), seed));
                }
            }
        }
        let frame = SelectFrame {
            viewport: &vp,
            now: std::time::Instant::now(),
            songs,
            tables: &tables,
            ln_option: LnOption::Auto,
            rows,
            selected: 3,
            motion: SelectMotion::at_rest(0),
            library_empty: false,
            scores: &scores,
            crumbs: &crumbs,
            sort: "TITLE",
            search: "",
            search_active: false,
            preedit: "",
            jacket: None,
            ambient: None,
            option_chips: &chips,
            quick_chips: 0,
            auto_play: false,
            has_replay: false,
            preview_secs: None,
            filter: FilterBar::default(),
            disc_source: None,
            result_count: None,
            sort_menu: None,
            show_help: false,
            needs_body: &|_| None,
        };
        draw_song_select(ui, &frame);
        let hits = ui
            .hits
            .iter()
            .map(|h| (h.id, (h.rect.x, h.rect.y, h.rect.w, h.rect.h)))
            .collect();
        (ui.canvas.debug_batches().len(), hits)
    }

    #[test]
    fn row_jackets_stay_in_the_list_batch_and_keep_hit_regions() {
        let songs: Vec<_> = (0..40).map(song).collect();
        let rows: Vec<SelectRow> = (0..40).map(SelectRow::Song).collect();
        let mut ui = Ui::new(1.0);
        let (plain_batches, plain_hits) = draw(&mut ui, &songs, &rows, false);
        let (jacket_batches, jacket_hits) = draw(&mut ui, &songs, &rows, true);
        assert_eq!(plain_batches, 1);
        // Thumbnails share the atlas page with the sprites and glyphs.
        assert_eq!(jacket_batches, 1, "row jackets added a batch");
        assert_eq!(plain_hits, jacket_hits);
    }
}
