//! Getting a difficulty table entry the library lacks, from song select (N3,
//! `docs/plans/2026-10-22-missing-chart-fetch-in-app.md`).
//!
//! ENTER, M or a right click on a 없음 row (없는 곡 포함, N2) looks for where
//! it can be fetched (`bms_package_manager::fetch::find_links`: Ginger Rush by
//! MD5, then the table's pack; the pack first when the library has a song of
//! that title) on a worker thread. Then a question lists every link and
//! offers 받기, the body page, or cancel. Nothing is downloaded before the
//! player says 받기. Several entries may be fetched at once, each on a worker
//! (INV-5) and shown on its own row (찾는 중, 받는 중 and a bar, 설치 중);
//! the same keys on a row being downloaded cancel it. One question is open
//! at a time; the others wait. The pack is installed only when one of its
//! charts has the entry's hash (`fetch_and_install`): as packages, a
//! difference of a song the library has as a chart-only package playing with
//! that song's key sounds, one install at a time (`install::PACKAGES`). Then
//! only the new packages are read in (N3a) and the cursor goes to the new
//! song.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

use beetle_core::TableEntry;
use beetle_render::MissingFetch;
use beetle_render::{strings, ToastKind};
use bms_package_manager::fetch::{self, FetchLink, InstallReport, LinkKind, Links};
use bms_package_manager::{DownloadProgressCallback, HttpClient};

use crate::folders::ListEntry;
use crate::state::{AppScreen, AppState};
use crate::transition;

enum Msg {
    Links(Links),
    Progress(u64, Option<u64>),
    Done(Result<InstallReport, String>),
}

enum Phase {
    Finding,
    /// Links found, waiting for the question to be asked (one at a time).
    Found(Vec<FetchLink>),
    Fetching {
        done: u64,
        total: Option<u64>,
    },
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

/// The fetches of missing charts: several may run at once, each shown on its
/// own 없음 row, and one question is open at a time.
#[derive(Default)]
pub struct Fetches {
    jobs: Vec<Job>,
    pub question: Option<Question>,
}

impl Fetches {
    pub fn busy(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// What the 없음 row of `entry` shows of its fetch, if one runs.
    pub fn row_state(&self, entry: &TableEntry) -> Option<MissingFetch> {
        let job = self.jobs.iter().find(|j| j.entry == *entry)?;
        Some(match job.phase {
            Phase::Finding | Phase::Found(_) => MissingFetch::Finding,
            _ if job.cancel.load(Ordering::Relaxed) => MissingFetch::Cancelling,
            Phase::Fetching { done, total } => match total {
                Some(total) if total > 0 && done >= total => MissingFetch::Installing,
                Some(total) if total > 0 => {
                    MissingFetch::Fetching(Some((done * 100 / total) as u8))
                }
                _ => MissingFetch::Fetching(None),
            },
        })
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
/// for it, or cancels its download if one runs, and returns `true`; on any
/// other row, `false`.
pub fn activate(state: &mut AppState) -> bool {
    let Some((ti, ei)) = selected_missing(state) else {
        return false;
    };
    let entry = state.tables.tables()[ti].entries[ei].clone();
    if let Some(job) = state.fetches.jobs.iter().find(|j| j.entry == entry) {
        if matches!(job.phase, Phase::Fetching { .. }) {
            job.cancel.store(true, Ordering::SeqCst);
            transition::show_toast(state, ToastKind::Info, strings::INSTALL_CANCELLING());
        }
        state.window.request_redraw();
        return true;
    }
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
    state.fetches.jobs.push(Job {
        rx,
        cancel: Arc::new(AtomicBool::new(false)),
        phase: Phase::Finding,
        title,
        entry,
        diff_first,
    });
    state.window.request_redraw();
    true
}

/// Moves the running jobs along. Call every loop iteration.
pub fn poll(state: &mut AppState) {
    // A play, its loading and a library read wait, as installs do: the end
    // of a download reads the library again.
    let menu = matches!(
        state.screen,
        AppScreen::SongSelect | AppScreen::Title | AppScreen::Settings | AppScreen::KeyConfig
    ) && state.library_receiver.is_none();
    if !menu || state.fetches.jobs.is_empty() {
        return;
    }
    let mut changed = false;
    let mut done = None;
    for (i, job) in state.fetches.jobs.iter_mut().enumerate() {
        let (moved, end) = drain(job);
        changed |= moved;
        // One end at a time: it reads the library, and the next waits for it.
        if let Some(result) = end {
            done = Some((i, result));
            break;
        }
    }
    if let Some((i, result)) = done {
        let job = state.fetches.jobs.remove(i);
        finish(state, job, result);
        changed = true;
    }
    if state.fetches.question.is_none() {
        if let Some(i) = state
            .fetches
            .jobs
            .iter()
            .position(|j| matches!(j.phase, Phase::Found(_)))
        {
            let job = state.fetches.jobs.remove(i);
            let Phase::Found(links) = job.phase else {
                unreachable!()
            };
            state.fetches.question = Some(Question {
                title: job.title,
                entry: job.entry,
                links,
                diff_first: job.diff_first,
                row: 0,
            });
            changed = true;
        }
    }
    if changed {
        state.window.request_redraw();
    }
}

/// Takes what job's worker sent so far: whether its row changed, and its end
/// once the download is over. The finder's channel closes after its links:
/// that is not an end.
fn drain(job: &mut Job) -> (bool, Option<Result<InstallReport, String>>) {
    let mut changed = false;
    loop {
        match job.rx.try_recv() {
            Ok(Msg::Links(links)) => {
                job.phase = Phase::Found(links.fetch);
                return (true, None);
            }
            Ok(Msg::Progress(d, total)) => {
                job.phase = Phase::Fetching { done: d, total };
                changed = true;
            }
            Ok(Msg::Done(result)) => return (true, Some(result)),
            Err(TryRecvError::Empty) => return (changed, None),
            Err(TryRecvError::Disconnected) if matches!(job.phase, Phase::Found(_)) => {
                return (changed, None)
            }
            Err(TryRecvError::Disconnected) => {
                return (true, Some(Err("the worker stopped".to_string())))
            }
        }
    }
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
        let client = HttpClient::new();
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let scratch = std::env::temp_dir().join(format!(
            "beetle-fetch-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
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
                &root,
                &crate::install::PACKAGES,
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
    state.fetches.jobs.push(Job {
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
    state.window.request_redraw();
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

    fn job(rx: Receiver<Msg>) -> Job {
        Job {
            rx,
            cancel: Arc::new(AtomicBool::new(false)),
            phase: Phase::Finding,
            title: "T".into(),
            entry: TableEntry::default(),
            diff_first: false,
        }
    }

    #[test]
    fn a_finder_that_sent_its_links_and_ended_is_not_a_failure() {
        let (tx, rx) = channel();
        tx.send(Msg::Links(Links::default())).unwrap();
        drop(tx);
        let mut j = job(rx);
        let (changed, end) = drain(&mut j);
        assert!(changed && end.is_none());
        assert!(matches!(j.phase, Phase::Found(_)));
        // Polled again, the closed channel still ends nothing.
        assert!(drain(&mut j).1.is_none());
    }

    #[test]
    fn a_worker_gone_without_an_end_is_a_failure() {
        let (tx, rx) = channel::<Msg>();
        tx.send(Msg::Progress(1, Some(2))).unwrap();
        drop(tx);
        let mut j = job(rx);
        assert!(matches!(drain(&mut j).1, Some(Err(_))));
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
