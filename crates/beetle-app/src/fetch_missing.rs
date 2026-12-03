//! Getting a difficulty table entry the library lacks, from song select (N3,
//! `docs/plans/2026-10-22-missing-chart-fetch-in-app.md`).
//!
//! ENTER, M or a right click on a 없음 row (없는 곡 포함, N2) looks for where
//! it can be fetched (`bms_package_manager::fetch::find_links`: Ginger Rush by
//! MD5, then the table's pack) on a worker thread, with a held toast. Then a
//! question lists every link and where the pack will go, and offers 받기, the
//! body page, or cancel. Nothing is downloaded before the player says 받기.
//! The download runs on a worker (INV-5) with a progress toast that cancels
//! on a click; the pack is installed only when one of its charts has the
//! entry's hash (`fetch_and_install`): as packages, a difference of a song
//! the library has as a chart-only package playing with that song's key
//! sounds. Then the new packages are read in (N3a) and the cursor goes to the
//! new song.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

use beetle_core::TableEntry;
use beetle_render::{strings, ToastKind};
use bms_package_manager::fetch::{self, FetchLink, InstallReport, LinkKind, Links};
use bms_package_manager::{DownloadProgressCallback, HttpClient, PackageManager};

use crate::folders::ListEntry;
use crate::state::{AppScreen, AppState};
use crate::transition::{self, ToastLife};

enum Msg {
    Links(Links),
    Progress(u64, Option<u64>),
    Done(Result<InstallReport, String>),
}

enum Phase {
    Finding,
    Fetching { done: u64, total: Option<u64> },
}

struct Job {
    rx: Receiver<Msg>,
    cancel: Arc<AtomicBool>,
    phase: Phase,
    title: String,
    entry: TableEntry,
    diff_first: bool,
}

/// The open question: what was found for an entry, and what the player may do.
pub struct Question {
    title: String,
    entry: TableEntry,
    links: Vec<FetchLink>,
    /// The library seems to have the song, so the difference comes first.
    diff_first: bool,
    pub row: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Fetch,
    OpenBody,
    Close,
}

impl Question {
    fn choices(&self) -> Vec<Choice> {
        let mut out = Vec::new();
        if !self.links.is_empty() {
            out.push(Choice::Fetch);
        }
        if bms_package_manager::table_fetch::is_web_url(&self.entry.url) {
            out.push(Choice::OpenBody);
        }
        out.push(Choice::Close);
        out
    }

    /// The title, the info lines, and the buttons (`draw_install_question`).
    pub fn view(&self) -> (String, Vec<(String, bool)>, Vec<&'static str>) {
        let mut lines: Vec<(String, bool)> = Vec::new();
        if self.links.is_empty() {
            lines.push((strings::FETCH_NONE().to_string(), false));
        }
        for link in &self.links {
            let from = match link.kind {
                LinkKind::Ginger => strings::FETCH_FROM_GINGER(),
                LinkKind::TableDiff | LinkKind::IrDiff => strings::FETCH_FROM_DIFF(),
                LinkKind::IrBody => strings::FETCH_FROM_BODY(),
            };
            lines.push((strings::fill(from, &[&short_url(&link.url)]), false));
        }
        if self.diff_first
            && self
                .links
                .first()
                .is_some_and(|l| l.kind == LinkKind::TableDiff)
        {
            lines.push((strings::FETCH_DIFF_FIRST().to_string(), false));
        }
        if !self.links.is_empty() {
            lines.push((strings::FETCH_AS_PACKAGE().to_string(), false));
        }
        let buttons = self
            .choices()
            .iter()
            .map(|c| match c {
                Choice::Fetch => strings::FETCH_GO(),
                Choice::OpenBody => strings::FETCH_OPEN_BODY(),
                Choice::Close => strings::CANCEL(),
            })
            .collect();
        (
            strings::fill(strings::FETCH_ASK(), &[&self.title]),
            lines,
            buttons,
        )
    }
}

/// The host and the file name of a link, decoded: `pixeldrain.net · ＂Fresco＂.7z`.
fn short_url(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let host = rest.split('/').next().unwrap_or(rest);
    let file = rest.rsplit('/').next().unwrap_or("");
    let file = percent_decode(file);
    if file.is_empty() || file == host {
        host.to_string()
    } else {
        format!("{host} · {file}")
    }
}

/// `%XX` escapes as UTF-8; anything else as it is.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[derive(Default)]
pub struct Fetches {
    job: Option<Job>,
    pub question: Option<Question>,
}

impl Fetches {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
}

/// True when the library has a song (not a disc's) whose title, without its
/// difficulty name, is `title`'s: a difference of it then needs no body.
fn has_song(songs: &[beetle_core::SongMetadata], title: &str) -> bool {
    use bms_package_manager::songs::title_base;
    let want = title_base(title).to_lowercase();
    !want.is_empty()
        && songs.iter().any(|s| {
            !s.file_path.starts_with("disc:") && title_base(&s.title).to_lowercase() == want
        })
}

/// The 없음 row under the cursor: its table and entry.
fn selected_missing(state: &AppState) -> Option<(usize, usize)> {
    match state.entries.get(state.selected_entry) {
        Some(&ListEntry::Missing { table, entry }) => Some((table, entry)),
        _ => None,
    }
}

/// ENTER, M or a right click on song select: on a 없음 row, starts looking
/// for it and returns `true`; on any other row, `false`.
pub fn activate(state: &mut AppState) -> bool {
    let Some((ti, ei)) = selected_missing(state) else {
        return false;
    };
    if state.fetches.busy() || state.installs.busy() {
        crate::menu_audio::play_ui(state, beetle_audio::UiSound::Toast);
        transition::show_toast(state, ToastKind::Info, strings::FETCH_BUSY());
        return true;
    }
    let entry = state.tables.tables()[ti].entries[ei].clone();
    let title = entry.title.clone();
    let diff_first = has_song(&state.songs, &entry.title);
    let (tx, rx) = channel();
    let lookup = entry.clone();
    let sources = fetch::Sources {
        diff_first,
        ..fetch::Sources::default()
    };
    std::thread::spawn(move || {
        let links = fetch::find_links(&HttpClient::new(), &lookup, sources);
        let _ = tx.send(Msg::Links(links));
    });
    state.fetches.job = Some(Job {
        rx,
        cancel: Arc::new(AtomicBool::new(false)),
        phase: Phase::Finding,
        title,
        entry,
        diff_first,
    });
    show_progress(state);
    true
}

/// Moves a running job along. Call every loop iteration.
pub fn poll(state: &mut AppState) {
    // A play, its loading and a library read wait, as installs do: the end
    // of a download reads the library again.
    let menu = matches!(
        state.screen,
        AppScreen::SongSelect | AppScreen::Title | AppScreen::Settings | AppScreen::KeyConfig
    ) && state.library_receiver.is_none();
    if !menu {
        return;
    }
    let Some(job) = &mut state.fetches.job else {
        return;
    };
    let mut progressed = false;
    loop {
        match job.rx.try_recv() {
            Ok(Msg::Links(links)) => {
                let job = state.fetches.job.take().expect("a job");
                state.toast = None;
                state.fetches.question = Some(Question {
                    title: job.title,
                    entry: job.entry,
                    links: links.fetch,
                    diff_first: job.diff_first,
                    row: 0,
                });
                state.window.request_redraw();
                return;
            }
            Ok(Msg::Progress(done, total)) => {
                job.phase = Phase::Fetching { done, total };
                progressed = true;
            }
            Ok(Msg::Done(result)) => {
                let job = state.fetches.job.take().expect("a job");
                finish(state, job, result);
                return;
            }
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                state.fetches.job = None;
                transition::show_toast(state, ToastKind::Error, strings::FETCH_FAILED());
                return;
            }
        }
    }
    if progressed {
        show_progress(state);
    }
}

/// The held toast of the running job.
fn show_progress(state: &mut AppState) {
    let Some(job) = &state.fetches.job else {
        return;
    };
    let text = if job.cancel.load(Ordering::Relaxed) {
        strings::INSTALL_CANCELLING().to_string()
    } else {
        match job.phase {
            Phase::Finding => strings::fill(strings::FETCH_FINDING(), &[&job.title]),
            Phase::Fetching { done, total } => {
                let mb = |b: u64| format!("{:.1}", b as f64 / (1024.0 * 1024.0));
                let amount = match total {
                    Some(total) => format!("{} / {} MB", mb(done), mb(total)),
                    None => format!("{} MB", mb(done)),
                };
                strings::fill(strings::FETCH_PROGRESS(), &[&job.title, &amount])
            }
        }
    };
    transition::show_lasting_toast(state, ToastKind::Info, text, ToastLife::Held);
    state.window.request_redraw();
}

/// Sends progress to the screen, a few times a second at most, and stops
/// when the player cancels.
struct Progress {
    tx: std::sync::mpsc::Sender<Msg>,
    cancel: Arc<AtomicBool>,
    last: u64,
}

impl DownloadProgressCallback for Progress {
    fn on_progress(&mut self, done: u64, total: Option<u64>) {
        if done - self.last >= 256 * 1024 || Some(done) == total {
            self.last = done;
            let _ = self.tx.send(Msg::Progress(done, total));
        }
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// Downloads the question's links, in order, until a pack has the chart,
/// and installs that one.
fn start_fetch(state: &mut AppState, q: Question) {
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let (entry, links) = (q.entry.clone(), q.links);
    let known = crate::sound_sets::known(&state.songs, &state.song_places);
    std::thread::spawn(move || {
        let root = bms_package::installed::packages_root();
        let mut mgr = match PackageManager::new(&root) {
            Ok(mgr) => mgr,
            Err(e) => {
                let _ = tx.send(Msg::Done(Err(e.to_string())));
                return;
            }
        };
        let client = HttpClient::new();
        let scratch = std::env::temp_dir().join(format!("beetle-fetch-{}", std::process::id()));
        let mut last = Err(String::new());
        for link in &links {
            let progress = Progress {
                tx: tx.clone(),
                cancel: flag.clone(),
                last: 0,
            };
            last = fetch::fetch_and_install(
                &client,
                &entry,
                link,
                &scratch,
                &mut mgr,
                &known,
                Some(&flag),
                progress,
            );
            let _ = std::fs::remove_dir_all(&scratch);
            if flag.load(Ordering::Relaxed) || last.as_ref().is_ok_and(|r| r.matching > 0) {
                break;
            }
        }
        let _ = tx.send(Msg::Done(last));
    });
    state.fetches.job = Some(Job {
        rx,
        cancel,
        phase: Phase::Fetching {
            done: 0,
            total: None,
        },
        title: q.title,
        entry: q.entry,
        diff_first: false,
    });
    show_progress(state);
}

/// What a finished download comes to: the new song read in and selected, or
/// a toast saying why not.
fn finish(state: &mut AppState, job: Job, result: Result<InstallReport, String>) {
    let cancelled = job.cancel.load(Ordering::Relaxed);
    match result {
        Ok(report) if report.matching > 0 && !report.added.installed.is_empty() => {
            let text = match report.missing_key_sounds.filter(|n| *n > 0) {
                Some(n) => strings::fill(
                    strings::FETCH_DONE_NEEDS_BODY(),
                    &[&job.title, &n.to_string()],
                ),
                None => strings::fill(strings::FETCH_DONE(), &[&job.title]),
            };
            let root = bms_package::installed::packages_root();
            state.installs.summary = Some(crate::install::Summary {
                text,
                kind: ToastKind::Success,
                focus: crate::install::focus_paths(&root, &report.added),
            });
            state.start_add_new(None);
        }
        _ if cancelled => {
            transition::show_toast(state, ToastKind::Info, strings::FETCH_CANCELLED());
        }
        Ok(report) if report.matching == 0 => {
            transition::show_toast(state, ToastKind::Error, strings::FETCH_NO_MATCH());
        }
        Ok(report) => {
            eprintln!(
                "[fetch] {}: nothing installed: {:?}",
                job.title, report.added.skipped
            );
            transition::show_toast(state, ToastKind::Error, strings::FETCH_FAILED());
        }
        Err(e) => {
            eprintln!("[fetch] {}: {e}", job.title);
            transition::show_toast(state, ToastKind::Error, strings::FETCH_FAILED());
        }
    }
}

/// A click on the toast while a job runs: cancels it. `false` when none runs.
pub fn toast_clicked(state: &mut AppState) -> bool {
    let Some(job) = &state.fetches.job else {
        return false;
    };
    job.cancel.store(true, Ordering::SeqCst);
    show_progress(state);
    true
}

fn answer(state: &mut AppState, row: usize) {
    let Some(q) = state.fetches.question.take() else {
        return;
    };
    match q.choices().get(row).copied().unwrap_or(Choice::Close) {
        Choice::Fetch => start_fetch(state, q),
        Choice::OpenBody => {
            if bms_package_manager::table_fetch::open_in_browser(&q.entry.url).is_err() {
                transition::show_toast(state, ToastKind::Error, strings::TOAST_FOLDER_FAILED());
            }
        }
        Choice::Close => {}
    }
    state.window.request_redraw();
}

/// A key while the question is open; returns whether it took the key.
pub fn question_key(state: &mut AppState, code: winit::keyboard::KeyCode) -> bool {
    use winit::keyboard::KeyCode;
    let Some(q) = &mut state.fetches.question else {
        return false;
    };
    let count = q.choices().len();
    match code {
        KeyCode::ArrowUp => q.row = (q.row + count - 1) % count,
        KeyCode::ArrowDown => q.row = (q.row + 1) % count,
        KeyCode::Enter => {
            let row = q.row;
            answer(state, row);
        }
        KeyCode::Escape => {
            state.fetches.question = None;
        }
        _ => {}
    }
    state.window.request_redraw();
    true
}

/// A click while the question is open: a button answers.
pub fn question_click(state: &mut AppState, id: beetle_render::HitId) -> bool {
    if state.fetches.question.is_none() {
        return false;
    }
    if let beetle_render::HitId::MenuItem(i) = id {
        answer(state, i);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_shows_its_host_and_decoded_file_name() {
        assert_eq!(
            short_url("https://pixeldrain.net/api/filesystem/x9jCJcQ5/%EF%BC%82Fresco%EF%BC%82.7z"),
            "pixeldrain.net · ＂Fresco＂.7z"
        );
        assert_eq!(short_url("https://stellabms.xyz/"), "stellabms.xyz");
        assert_eq!(percent_decode("a%2"), "a%2");
    }

    #[test]
    fn the_question_offers_fetch_only_with_links_and_the_body_page_only_with_one() {
        let mut q = Question {
            title: "T".into(),
            entry: TableEntry::default(),
            links: Vec::new(),
            diff_first: false,
            row: 0,
        };
        assert_eq!(q.choices(), [Choice::Close]);
        q.entry.url = "https://body.test/".into();
        q.links.push(FetchLink {
            kind: LinkKind::Ginger,
            url: "https://a.test/x.7z".into(),
        });
        assert_eq!(
            q.choices(),
            [Choice::Fetch, Choice::OpenBody, Choice::Close]
        );
        let (_, lines, buttons) = q.view();
        assert_eq!(lines.len(), 2);
        assert_eq!(buttons.len(), 3);
    }
}
