//! The song menu on song select (plan S4, `docs/plans/2026-10-21-song-install-in-app.md`):
//! right-click a song or press M. Every song can open its folder. A song from
//! an installed package can be deleted (after a confirm page) and, when the
//! package has more than one version, switched to another version. A song
//! from a folder (linked, or `songs/`) is never deleted: it can only be hidden
//! from the list (collection design §9.2). Hidden charts are listed by id in
//! `hidden.dat`; the Settings row shows them all again.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use beetle_audio::UiSound;
use beetle_core::msgpack::{self, Value, Writer};
use beetle_core::{ChartId, SongAddress, SongMetadata};
use beetle_render::{strings, HitId, ToastKind};
use bms_package::installed::packages_root;
use bms_package_manager::PackageManager;
use winit::keyboard::KeyCode;

use crate::menu_audio::play_ui;
use crate::sound_sets::{SoundSet, Trash};
use crate::state::AppState;
use crate::transition::show_toast;
use beetle_core::SongPlace;

/// Where the selected song is loaded from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// An entry of an installed `.bmsp`.
    Package { bmsp: PathBuf },
    /// A chart file in a folder.
    Folder { file: PathBuf },
}

impl Source {
    /// From a song's load path (`SongAddress`). A disc image counts as a
    /// folder chart: the user's own file, opened in its folder and only hidden.
    pub fn of(file_path: &str) -> Self {
        match SongAddress::parse(file_path) {
            SongAddress::Package { bmsp, .. } => Source::Package { bmsp: bmsp.into() },
            SongAddress::Folder { file } | SongAddress::Disc { image: file, .. } => {
                Source::Folder { file: file.into() }
            }
        }
    }

    /// The folder Explorer opens: the chart's folder, or the package file's.
    fn folder(&self) -> Option<&Path> {
        match self {
            Source::Package { bmsp } => bmsp.parent(),
            Source::Folder { file } => file.parent(),
        }
    }
}

/// What a menu row does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    OpenFolder,
    /// Goes to the confirm page.
    AskDelete,
    Delete,
    Hide,
    /// Goes to the edition page: the key sound sets and the package's other
    /// versions (B18 plan 4.3).
    Editions,
    /// Makes this state of the package the one that plays.
    UseVersion(String),
    /// Plays the song with the key sound set at this place.
    UseSoundSet(String),
    /// Goes to the cleanup confirm page.
    AskCleanup,
    /// Moves the worse key sound sets to the trash.
    Cleanup,
    /// Goes to the page of songs that may be the body (N4).
    AskBody,
    /// Plays the chart with this song's key sounds: a chart of the body.
    UseBody(ChartId),
    /// Back to the first page (the confirm page's cancel).
    Back,
}

/// One row: its label and what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    pub action: Action,
}

/// The package a song comes from, read from the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageInfo {
    pub id: String,
    /// (state hash, label) of each installed version, oldest install first.
    pub versions: Vec<(String, String)>,
    pub active: String,
}

/// The menu while it is open.
pub struct SongMenu {
    pub title: String,
    /// The song's picture key: a disc song's title picture stands in for `title`.
    pub picture: ChartId,
    /// A line under the title (the confirm page's warning).
    pub note: Option<String>,
    pub items: Vec<Item>,
    pub row: usize,
    source: Source,
    package: Option<PackageInfo>,
    chart: ChartId,
    /// How many listed charts the package holds (all of them go with a delete).
    charts_in_package: usize,
    /// The key sound sets the chart can play with (`sound_sets::sets`).
    sets: Vec<SoundSet>,
    /// The song's places (`sound_sets::places`), where the choice is kept.
    places: BTreeMap<String, SongPlace>,
    /// What cleaning up the worse sets removes (`sound_sets::cleanup`).
    trash: Vec<Trash>,
    /// The selected chart's address.
    address: String,
    /// The chart lacks key sounds with nowhere to borrow them (본체 필요, N4).
    needs_body: bool,
}

impl SongMenu {
    fn first_page(&self) -> Vec<Item> {
        first_page(
            &self.source,
            self.package.as_ref(),
            self.sets.len(),
            !self.trash.is_empty(),
            self.needs_body,
        )
    }
}

/// The first page's rows for a song from `source`.
/// `sets` is how many key sound sets the chart can play with, `cleanup`
/// whether some of them can be cleaned up, and `needs_body` whether it lacks
/// key sounds no other place of its song has.
pub fn first_page(
    source: &Source,
    package: Option<&PackageInfo>,
    sets: usize,
    cleanup: bool,
    needs_body: bool,
) -> Vec<Item> {
    let mut items = vec![Item {
        label: strings::MENU_OPEN_FOLDER().to_string(),
        action: Action::OpenFolder,
    }];
    if needs_body {
        items.push(Item {
            label: strings::MENU_LINK_BODY().to_string(),
            action: Action::AskBody,
        });
    }
    let versions = package.map_or(0, |p| p.versions.len());
    if sets > 1 || versions > 1 {
        items.push(Item {
            label: strings::MENU_EDITIONS().to_string(),
            action: Action::Editions,
        });
    }
    if cleanup {
        items.push(Item {
            label: strings::MENU_CLEANUP().to_string(),
            action: Action::AskCleanup,
        });
    }
    match (source, package) {
        (Source::Package { .. }, Some(_)) => {
            items.push(Item {
                label: strings::MENU_DELETE().to_string(),
                action: Action::AskDelete,
            });
        }
        // A package the registry does not know cannot be removed here.
        (Source::Package { .. }, None) => {}
        (Source::Folder { .. }, _) => items.push(Item {
            label: strings::MENU_HIDE().to_string(),
            action: Action::Hide,
        }),
    }
    items
}

/// The edition page: one row per key sound set (the playing one marked),
/// then the package's versions that are not installed as the active one.
pub fn edition_page(sets: &[SoundSet], playing: &str, package: Option<&PackageInfo>) -> Vec<Item> {
    let mut items = sound_set_page(sets, playing);
    if let Some(p) = package {
        items.extend(p.versions.iter().filter(|(hash, _)| *hash != p.active).map(
            |(hash, label)| Item {
                label: strings::fill(strings::MENU_EDITION_VERSION(), &[label]),
                action: Action::UseVersion(hash.clone()),
            },
        ));
    }
    items
}

/// The key sound set rows, the playing one marked.
fn sound_set_page(sets: &[SoundSet], playing: &str) -> Vec<Item> {
    sets.iter()
        .map(|set| Item {
            label: {
                let label = if set.worse {
                    strings::fill(strings::MENU_SOUND_SET_WORSE(), &[&set.label])
                } else {
                    set.label.clone()
                };
                if set.place == playing {
                    strings::fill(strings::MENU_SOUND_SET_ACTIVE(), &[&label])
                } else {
                    label
                }
            },
            action: Action::UseSoundSet(set.place.clone()),
        })
        .collect()
}

/// The set that plays: the chosen one, else the chart's own place's unless
/// another is clearly better (as the loader picks), else the first.
fn playing_set<'a>(
    menu: &'a SongMenu,
    groups: &beetle_core::SongGroups,
    choices: &crate::sound_sets::Choices,
) -> &'a str {
    let of = |place: &str| menu.sets.iter().find(|s| s.same.iter().any(|p| p == place));
    let own = crate::sound_sets::place_of(&menu.address)
        .and_then(|own| of(&own))
        .map(|own| match own.worse {
            true => menu.sets.iter().find(|s| !s.worse).unwrap_or(own),
            false => own,
        });
    choices
        .chosen(groups, menu.chart, &menu.places)
        .and_then(of)
        .or(own)
        .or(menu.sets.first())
        .map_or("", |s| s.place.as_str())
}

/// Finds the package whose installed file is `bmsp`.
fn find_package(mgr: &PackageManager, bmsp: &Path) -> Option<PackageInfo> {
    let root = mgr.root_dir();
    for record in mgr.registry().list_packages() {
        let has = record
            .state_hashes
            .values()
            .any(|st| same_file(&root.join(&st.path), bmsp));
        if has {
            let mut versions: Vec<(String, String, String)> = record
                .state_hashes
                .iter()
                .map(|(hash, st)| {
                    let short: String = hash.chars().take(8).collect();
                    let date: String = st.installed_at.chars().take(10).collect();
                    (
                        st.installed_at.clone(),
                        hash.clone(),
                        format!("{date} ({short})"),
                    )
                })
                .collect();
            versions.sort();
            return Some(PackageInfo {
                id: record.id.clone(),
                versions: versions.into_iter().map(|(_, h, l)| (h, l)).collect(),
                active: record.active_state.clone(),
            });
        }
    }
    None
}

fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (fs::canonicalize(a), fs::canonicalize(b)),
            (Ok(x), Ok(y)) if x == y
        )
}

/// Opens the menu for the selected song (right-click on its row, or M).
pub fn open(state: &mut AppState) {
    let Some(song) = state.current_selected_song() else {
        return;
    };
    let source = Source::of(&song.file_path);
    let title = song.title.clone();
    let picture = song.picture_key();
    let chart = song.id;
    let package = match &source {
        Source::Package { bmsp } => PackageManager::new(packages_root())
            .ok()
            .and_then(|mgr| find_package(&mgr, bmsp)),
        Source::Folder { .. } => None,
    };
    let charts_in_package = match &source {
        Source::Package { bmsp } => {
            let prefix = format!("{}::", bmsp.to_string_lossy());
            state
                .songs
                .iter()
                .filter(|s| s.file_path.starts_with(&prefix))
                .count()
        }
        Source::Folder { .. } => 0,
    };
    let found = crate::sound_sets::sets(&state.song_groups, &state.song_places, song);
    let places = crate::sound_sets::places(&state.song_groups, &state.song_places, song);
    let trash = crate::sound_sets::cleanup(&found, &places, &state.song_places);
    let sets = found.sets;
    let address = song.file_path.clone();
    let needs_body = state.needs_body(chart).is_some();
    play_ui(state, UiSound::Open);
    let mut menu = SongMenu {
        title,
        picture,
        note: None,
        items: Vec::new(),
        row: 0,
        source,
        package,
        chart,
        charts_in_package,
        sets,
        places,
        trash,
        address,
        needs_body,
    };
    menu.items = menu.first_page();
    state.song_menu = Some(menu);
}

/// Songs that may be the body of chart `chart` (N4): other songs whose
/// title is the same once its difficulty tail is cut (`title_base`), the
/// same artist first. One chart of each, with its row label; at most 8.
pub fn body_candidates(
    songs: &[SongMetadata],
    groups: &beetle_core::SongGroups,
    chart: ChartId,
) -> Vec<(ChartId, String)> {
    use bms_package_manager::songs::{artist_key, title_base};
    let Some(own) = songs.iter().find(|s| s.id == chart) else {
        return Vec::new();
    };
    let title = title_base(&own.title).to_lowercase();
    let artist = artist_key(&own.artist);
    let own_group = groups.get(&chart);
    let mut seen = HashSet::new();
    let mut found: Vec<(bool, &SongMetadata)> = songs
        .iter()
        .filter(|s| s.id != chart && !s.file_path.starts_with("disc:"))
        .filter(|s| !title.is_empty() && title_base(&s.title).to_lowercase() == title)
        // One chart per song, and none of the chart's own song.
        .filter(|s| match groups.get(&s.id) {
            Some(g) => Some(g) != own_group && seen.insert(*g),
            None => true,
        })
        .map(|s| (artist_key(&s.artist) == artist, s))
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
    found
        .into_iter()
        .take(8)
        .map(|(_, s)| (s.id, format!("{} / {}", s.title, s.artist)))
        .collect()
}

/// Every chart of the song chart `body` is in, for a chart-only package's
/// `base` (it joins the song holding any of them).
fn body_charts(
    groups: &beetle_core::SongGroups,
    places: &beetle_core::SongPlaces,
    body: ChartId,
) -> Vec<ChartId> {
    let mut charts: Vec<ChartId> = groups
        .get(&body)
        .and_then(|g| places.get(g))
        .into_iter()
        .flatten()
        .flat_map(|p| p.charts.iter().copied())
        .collect();
    if !charts.contains(&body) {
        charts.push(body);
    }
    charts.sort();
    charts.dedup();
    charts
}

/// Joins chart `chart` (from `source`) to the song of `body`: a package
/// records it as its base and is built again (a patch package, B20); a
/// folder chart is linked as `bpm song link` does. `false` when it failed.
fn link_body(
    source: &Source,
    package: Option<&PackageInfo>,
    chart: ChartId,
    base: Vec<ChartId>,
) -> bool {
    match (source, package) {
        (Source::Package { .. }, Some(p)) => PackageManager::new(packages_root())
            .and_then(|mut mgr| {
                let base = bms_package_manager::chart_base::Base {
                    charts: base,
                    package: None,
                };
                mgr.repack_without(&p.id, &p.active, &Default::default(), Some(&base))
            })
            .is_ok(),
        _ => {
            let mut manual = bms_package_manager::songs::Manual::load().unwrap_or_default();
            let mut link = vec![chart];
            link.extend(base.into_iter().take(1));
            manual.links.push(link);
            manual.save().is_ok()
        }
    }
}

/// `BEETLE_CAPTURE_MODAL=songmenu[-delete]`: opens the menu, and with
/// `delete` goes on to its delete confirm when the song has one.
pub fn dev_open(state: &mut AppState, delete: bool) {
    // The root lists folders: go into the first ones until a song is selected.
    for _ in 0..3 {
        if state.current_selected_song().is_some() {
            break;
        }
        crate::handlers::song_select::enter_folder(state);
    }
    open(state);
    let ask = state
        .song_menu
        .as_ref()
        .and_then(|m| m.items.iter().position(|i| i.action == Action::AskDelete));
    if let (true, Some(i)) = (delete, ask) {
        run(state, i);
    }
}

fn close(state: &mut AppState) {
    play_ui(state, UiSound::Close);
    state.song_menu = None;
}

/// Runs row `i`.
fn run(state: &mut AppState, i: usize) {
    let Some(menu) = &mut state.song_menu else {
        return;
    };
    let Some(action) = menu.items.get(i).map(|it| it.action.clone()) else {
        return;
    };
    match action {
        Action::OpenFolder => {
            let opened = menu
                .source
                .folder()
                .is_some_and(|dir| crate::shell::open("explore", dir));
            state.song_menu = None;
            if !opened {
                play_ui(state, UiSound::Toast);
                show_toast(state, ToastKind::Error, strings::TOAST_FOLDER_FAILED());
            }
        }
        Action::AskDelete => {
            let count = menu.charts_in_package.max(1);
            let leaning = menu
                .package
                .as_ref()
                .map(|p| crate::sound_sets::leaning_on(&state.song_places, &p.id))
                .unwrap_or_default();
            menu.note = Some(if !leaning.is_empty() {
                strings::fill(
                    strings::MENU_DELETE_NOTE_LEANING(),
                    &[&leaning.len().to_string()],
                )
            } else if count > 1 {
                strings::fill(strings::MENU_DELETE_NOTE_MANY(), &[&count.to_string()])
            } else {
                strings::MENU_DELETE_NOTE().to_string()
            });
            menu.items = vec![
                Item {
                    label: strings::CANCEL().to_string(),
                    action: Action::Back,
                },
                Item {
                    label: strings::MENU_DELETE_CONFIRM().to_string(),
                    action: Action::Delete,
                },
            ];
            menu.row = 0;
            play_ui(state, UiSound::Open);
        }
        Action::Back => {
            menu.note = None;
            menu.items = menu.first_page();
            menu.row = 0;
            play_ui(state, UiSound::Cancel);
        }
        Action::AskBody => {
            let found = body_candidates(&state.songs, &state.song_groups, menu.chart);
            let menu = state.song_menu.as_mut().expect("menu is open");
            menu.note = Some(if found.is_empty() {
                strings::MENU_LINK_BODY_NONE().to_string()
            } else {
                strings::MENU_LINK_BODY_NOTE().to_string()
            });
            menu.items = found
                .into_iter()
                .map(|(id, label)| Item {
                    label,
                    action: Action::UseBody(id),
                })
                .chain(std::iter::once(Item {
                    label: strings::CANCEL().to_string(),
                    action: Action::Back,
                }))
                .collect();
            menu.row = 0;
            play_ui(state, UiSound::Open);
        }
        Action::UseBody(body) => {
            let base = body_charts(&state.song_groups, &state.song_places, body);
            let (source, package, chart) = (menu.source.clone(), menu.package.clone(), menu.chart);
            let title = menu.title.clone();
            state.song_menu = None;
            // Building a package again is slow: the rescan worker does it first.
            state.installs.summary = Some(crate::install::Summary {
                text: strings::fill(strings::TOAST_BODY_LINKED(), &[&title]),
                kind: ToastKind::Success,
                focus: Vec::new(),
            });
            state.start_rescan_after(Some(Box::new(move || {
                link_body(&source, package.as_ref(), chart, base)
            })));
        }
        Action::AskCleanup => {
            let count = menu.trash.len().to_string();
            menu.note = Some(strings::fill(strings::MENU_CLEANUP_NOTE(), &[&count]));
            menu.items = vec![
                Item {
                    label: strings::CANCEL().to_string(),
                    action: Action::Back,
                },
                Item {
                    label: strings::MENU_CLEANUP_CONFIRM().to_string(),
                    action: Action::Cleanup,
                },
            ];
            menu.row = 0;
            play_ui(state, UiSound::Open);
        }
        Action::Cleanup => {
            let trash = std::mem::take(&mut menu.trash);
            let title = menu.title.clone();
            state.song_menu = None;
            // Building a package again is slow: the rescan worker does it first.
            state.installs.summary = Some(crate::install::Summary {
                text: strings::fill(strings::TOAST_CLEANED(), &[&title]),
                kind: ToastKind::Success,
                focus: Vec::new(),
            });
            state.start_rescan_after(Some(Box::new(move || clean_up(&trash))));
        }
        Action::Editions => {
            let playing = playing_set(menu, &state.song_groups, &state.sound_choices).to_string();
            let menu = state.song_menu.as_mut().expect("menu is open");
            menu.items = edition_page(&menu.sets, &playing, menu.package.as_ref());
            menu.row = menu
                .sets
                .iter()
                .position(|s| s.place == playing)
                .unwrap_or(0);
            play_ui(state, UiSound::Open);
        }
        Action::UseSoundSet(place) => {
            state
                .sound_choices
                .choose(&state.song_groups, menu.chart, &place);
            let others = if state.edition_same_source {
                state.sound_choices.choose_same_source(
                    &state.song_groups,
                    &state.song_places,
                    menu.chart,
                    &place,
                )
            } else {
                0
            };
            let label = menu
                .sets
                .iter()
                .find(|s| s.place == place)
                .map(|s| s.label.clone())
                .unwrap_or_default();
            state.song_menu = None;
            play_ui(state, UiSound::Toast);
            if state.sound_choices.save().is_err() {
                show_toast(
                    state,
                    ToastKind::Error,
                    strings::TOAST_SOUND_SET_SAVE_FAILED(),
                );
            } else {
                let text = if others > 0 {
                    strings::fill(
                        strings::TOAST_SOUND_SET_SAME_SOURCE(),
                        &[&label, &others.to_string()],
                    )
                } else {
                    strings::fill(strings::TOAST_SOUND_SET(), &[&label])
                };
                show_toast(state, ToastKind::Success, text);
            }
        }
        Action::Delete => {
            let Some(p) = menu.package.clone() else {
                return;
            };
            let title = menu.title.clone();
            state.song_menu = None;
            let result = PackageManager::new(packages_root()).and_then(|mut mgr| {
                for (hash, _) in &p.versions {
                    mgr.uninstall(&p.id, hash)?;
                }
                Ok(())
            });
            changed(state, result.is_ok(), strings::TOAST_DELETED(), &title);
        }
        Action::UseVersion(hash) => {
            let Some(p) = menu.package.clone() else {
                return;
            };
            let title = menu.title.clone();
            state.song_menu = None;
            if hash == p.active {
                play_ui(state, UiSound::Close);
                return;
            }
            let result = PackageManager::new(packages_root())
                .and_then(|mut mgr| mgr.set_active(&p.id, &hash));
            changed(state, result.is_ok(), strings::TOAST_VERSION_SET(), &title);
        }
        Action::Hide => {
            let chart = menu.chart;
            let title = menu.title.clone();
            state.song_menu = None;
            let mut hidden = load_hidden();
            hidden.insert(chart);
            play_ui(state, UiSound::Toast);
            if save_hidden(&hidden).is_err() {
                show_toast(state, ToastKind::Error, strings::TOAST_HIDDEN_SAVE_FAILED());
                return;
            }
            state.hidden_songs = hidden.len();
            state.songs.retain(|s| s.id != chart);
            state.recompute_entries();
            show_toast(
                state,
                ToastKind::Success,
                strings::fill(strings::TOAST_HIDDEN(), &[&title]),
            );
        }
    }
}

/// After the registry changed: read the library again, and say what happened
/// once the read is done (in place of the rescan's toast).
fn changed(state: &mut AppState, ok: bool, done: &str, title: &str) {
    if !ok {
        play_ui(state, UiSound::Toast);
        show_toast(state, ToastKind::Error, strings::TOAST_SONG_CHANGE_FAILED());
        return;
    }
    state.installs.summary = Some(crate::install::Summary {
        text: strings::fill(done, &[title]),
        kind: ToastKind::Success,
        focus: Vec::new(),
    });
    state.start_rescan();
}

/// Carries out a cleanup (`sound_sets::cleanup`); `false` when some of it failed.
fn clean_up(trash: &[Trash]) -> bool {
    trash.iter().fold(true, |ok, t| {
        let done = match t {
            Trash::Folder(dir) => crate::sound_sets::trash_folder(dir).is_ok(),
            Trash::Strip { dir, files } => {
                bms_package_manager::key_sets::trash_files(dir, files).is_ok()
            }
            Trash::Package(bmsp) => PackageManager::new(packages_root())
                .ok()
                .and_then(|mut mgr| {
                    let p = find_package(&mgr, bmsp)?;
                    p.versions
                        .iter()
                        .try_for_each(|(hash, _)| mgr.uninstall(&p.id, hash))
                        .ok()
                })
                .is_some(),
            // packages/<id>/<state hash>/package.bmsp
            Trash::Repack {
                bmsp,
                entries,
                base,
            } => PackageManager::new(packages_root())
                .ok()
                .and_then(|mut mgr| {
                    let p = find_package(&mgr, bmsp)?;
                    let hash = bmsp.parent()?.file_name()?.to_string_lossy();
                    let entries = entries.iter().cloned().collect();
                    let base = bms_package_manager::chart_base::Base {
                        charts: base.clone(),
                        package: None,
                    };
                    mgr.repack_without(&p.id, &hash, &entries, Some(&base)).ok()
                })
                .is_some(),
        };
        ok && done
    })
}

/// Keys while the menu is open: arrows move, ENTER runs, ESC closes (or goes
/// back from the confirm and version pages).
pub fn key(state: &mut AppState, code: KeyCode) {
    let Some(menu) = &mut state.song_menu else {
        return;
    };
    let rows = menu.items.len();
    match code {
        KeyCode::Escape if menu.note.is_some() || is_version_page(menu) => run_back(state),
        KeyCode::Escape | KeyCode::KeyM => close(state),
        KeyCode::ArrowUp | KeyCode::KeyK if menu.row > 0 => {
            menu.row -= 1;
            play_ui(state, UiSound::Move);
        }
        KeyCode::ArrowDown | KeyCode::KeyJ if menu.row + 1 < rows => {
            menu.row += 1;
            play_ui(state, UiSound::Move);
        }
        KeyCode::Enter | KeyCode::Space => {
            let row = menu.row;
            run(state, row);
        }
        _ => (),
    }
}

fn is_version_page(menu: &SongMenu) -> bool {
    matches!(
        menu.items.first().map(|i| &i.action),
        Some(Action::UseVersion(_) | Action::UseSoundSet(_))
    )
}

fn run_back(state: &mut AppState) {
    if let Some(menu) = &mut state.song_menu {
        menu.note = None;
        menu.items = menu.first_page();
        menu.row = 0;
    }
    play_ui(state, UiSound::Cancel);
}

/// A click while the menu is open. A click outside it closes it.
pub fn click(state: &mut AppState, id: HitId) {
    match id {
        HitId::Blocker => close(state),
        HitId::MenuItem(i) => run(state, i),
        _ => (),
    }
}

// ---------------------------------------------------------------------------
// hidden.dat
// ---------------------------------------------------------------------------

/// `hidden.dat` in the working directory: the hidden charts' ids.
fn hidden_file() -> PathBuf {
    std::env::var("BEETLE_HIDDEN_FILE").map_or_else(|_| PathBuf::from("hidden.dat"), PathBuf::from)
}

const HIDDEN_FORMAT: &str = "beetle-hidden";
const HIDDEN_VERSION: u64 = 1;

/// Reads `hidden.dat`: an array of 32-byte ids, or the text of earlier
/// builds (one hex id per line).
pub fn parse_hidden(bytes: &[u8]) -> HashSet<ChartId> {
    match msgpack::decode_file(bytes, HIDDEN_FORMAT, HIDDEN_VERSION) {
        Some(file) => file
            .get("charts")
            .and_then(Value::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(|id| Some(ChartId::from_digest(id.as_bin()?.try_into().ok()?)))
            .collect(),
        None => String::from_utf8_lossy(bytes)
            .lines()
            .filter_map(|l| ChartId::from_hex(l.trim()))
            .collect(),
    }
}

pub fn serialize_hidden(hidden: &HashSet<ChartId>) -> Vec<u8> {
    let mut ids: Vec<&ChartId> = hidden.iter().collect();
    ids.sort();
    let mut w = Writer::new();
    w.file(HIDDEN_FORMAT, HIDDEN_VERSION, 1);
    w.str("charts");
    w.array(ids.len());
    for id in ids {
        w.bin(id.as_bytes());
    }
    w.into_bytes()
}

pub fn load_hidden() -> HashSet<ChartId> {
    parse_hidden(&fs::read(hidden_file()).unwrap_or_default())
}

fn save_hidden(hidden: &HashSet<ChartId>) -> std::io::Result<()> {
    beetle_core::write_atomic(hidden_file(), serialize_hidden(hidden))
}

/// Drops the hidden charts from a freshly read library. Returns how many
/// charts are hidden.
pub fn drop_hidden(songs: &mut Vec<SongMetadata>) -> usize {
    let hidden = load_hidden();
    if !hidden.is_empty() {
        songs.retain(|s| !hidden.contains(&s.id));
    }
    hidden.len()
}

/// Shows every hidden chart again (the Settings row) and reads the library again.
pub fn unhide_all(state: &mut AppState) {
    if state.hidden_songs == 0 {
        return;
    }
    play_ui(state, UiSound::Toast);
    if fs::remove_file(hidden_file()).is_err() {
        show_toast(state, ToastKind::Error, strings::TOAST_HIDDEN_SAVE_FAILED());
        return;
    }
    state.installs.summary = Some(crate::install::Summary {
        text: strings::TOAST_UNHIDDEN().to_string(),
        kind: ToastKind::Success,
        focus: Vec::new(),
    });
    state.start_rescan();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(versions: usize) -> PackageInfo {
        PackageInfo {
            id: "p".into(),
            versions: (0..versions)
                .map(|i| (format!("h{i}"), format!("v{i}")))
                .collect(),
            active: "h0".into(),
        }
    }

    fn actions(items: &[Item]) -> Vec<Action> {
        items.iter().map(|i| i.action.clone()).collect()
    }

    #[test]
    fn the_load_path_tells_package_from_folder() {
        assert_eq!(
            Source::of("D:/g/packages/p/s/package.bmsp::a/x.bms"),
            Source::Package {
                bmsp: "D:/g/packages/p/s/package.bmsp".into()
            }
        );
        assert_eq!(
            Source::of("D:/BMS/song/x.bms"),
            Source::Folder {
                file: "D:/BMS/song/x.bms".into()
            }
        );
        assert_eq!(
            Source::of("disc:D:/iso/iidx16.iso::017/sp_another"),
            Source::Folder {
                file: "D:/iso/iidx16.iso".into()
            }
        );
    }

    #[test]
    fn a_folder_song_is_hidden_never_deleted() {
        let src = Source::of("D:/BMS/song/x.bms");
        assert_eq!(
            actions(&first_page(&src, None, 1, false, false)),
            vec![Action::OpenFolder, Action::Hide]
        );
        assert_eq!(
            actions(&first_page(&src, None, 1, false, true)),
            vec![Action::OpenFolder, Action::AskBody, Action::Hide]
        );
    }

    #[test]
    fn body_candidates_share_the_title_and_put_the_same_artist_first() {
        let song = |n: u8, path: &str, title: &str, artist: &str| SongMetadata {
            title: title.into(),
            artist: artist.into(),
            ..SongMetadata::from_bytes(path, &[b'#', b'0' + n, b'\n']).unwrap()
        };
        let songs = vec![
            song(1, "d/diff.bms", "Song [Insane]", "A obj:me"),
            song(2, "b/one.bms", "Song", "Other"),
            song(3, "c/two.bms", "Song", "A"),
            song(4, "c/three.bms", "Song [HYPER]", "A"),
            song(5, "e/x.bms", "Something else", "A"),
        ];
        // `two` and `three` are one song: listed once.
        let groups = beetle_core::SongGroups::from([
            (songs[0].id, 0),
            (songs[1].id, 1),
            (songs[2].id, 2),
            (songs[3].id, 2),
            (songs[4].id, 3),
        ]);
        let found = body_candidates(&songs, &groups, songs[0].id);
        let ids: Vec<ChartId> = found.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids[0] == songs[2].id || ids[0] == songs[3].id);
        assert_eq!(ids[1], songs[1].id);
    }

    #[test]
    fn versions_show_only_with_two_or_more() {
        let src = Source::of("a.bmsp::x.bms");
        assert_eq!(
            actions(&first_page(&src, Some(&package(1)), 1, false, false)),
            vec![Action::OpenFolder, Action::AskDelete]
        );
        assert_eq!(
            actions(&first_page(&src, Some(&package(2)), 1, false, false)),
            vec![Action::OpenFolder, Action::Editions, Action::AskDelete]
        );
        assert_eq!(
            actions(&first_page(&src, None, 1, false, false)),
            vec![Action::OpenFolder]
        );
    }

    #[test]
    fn the_edition_page_lists_the_sets_then_the_other_versions() {
        let set = |place: &str| SoundSet {
            place: place.into(),
            label: place.into(),
            same: vec![place.into()],
            worse: false,
        };
        let page = edition_page(&[set("a"), set("b")], "b", Some(&package(2)));
        let actions = actions(&page);
        assert_eq!(
            actions,
            vec![
                Action::UseSoundSet("a".into()),
                Action::UseSoundSet("b".into()),
                Action::UseVersion("h1".into()),
            ]
        );
        assert_eq!(page[0].label, "a");
        assert_ne!(page[1].label, "b");
    }

    #[test]
    fn hidden_list_round_trips() {
        let mut set = HashSet::new();
        set.insert(ChartId::synthetic(1));
        set.insert(ChartId::synthetic(2));
        assert_eq!(parse_hidden(&serialize_hidden(&set)), set);
        let text = format!(
            "# Charts hidden from the song list\n{}\n",
            ChartId::synthetic(1).to_hex()
        );
        assert_eq!(parse_hidden(text.as_bytes()).len(), 1);
    }
}
