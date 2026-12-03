//! Getting one missing table chart: where it can be fetched from, and fetching
//! it (N1). The game, `bpm table fetch` and `bpm-gui` all call these.
//!
//! The places, in order:
//! 1. Ginger Rush (`direct/<md5>`), a download service for BMS packages, asked
//!    by the chart's MD5. It answers with a redirect to the package, or 404.
//! 2. The table entry's difference link, when it is known to be a pack
//!    (`table_fetch::is_direct_pack`).
//! 3. The Stella IR chart page's body and diff links, when asked for.
//!
//! Nothing is guessed from a host: each link comes from one of these, and is
//! shown to the user before it is fetched. A fetched pack is kept only when one
//! of its charts has the entry's hash (`table_fetch::keep_pack`). Links that
//! cannot be fetched (pages, rar without 7-Zip) are listed to open in a browser.

use crate::net::{DownloadProgressCallback, HttpClient};
use crate::table_fetch::{self, KeptPack};
use beetle_core::{md5_to_hex, TableEntry};
use std::fs;
use std::path::{Path, PathBuf};

/// Ginger Rush's address for a package by a chart's MD5 (lower-case hex).
pub const GINGER_DIRECT: &str = "https://gingerrush.com/download/direct/";

/// Largest download accepted. Ginger Rush packages are whole songs, BGA video
/// included (tens of MB); this leaves room and still stops a runaway.
pub const MAX_DOWNLOAD_BYTES: u64 = 1024 * 1024 * 1024;

/// Where a link came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Ginger,
    TableDiff,
    IrBody,
    IrDiff,
}

impl LinkKind {
    /// A short name for messages: `ginger`, `diff`, `ir body`, `ir diff`.
    pub fn label(self) -> &'static str {
        match self {
            LinkKind::Ginger => "ginger",
            LinkKind::TableDiff => "diff",
            LinkKind::IrBody => "ir body",
            LinkKind::IrDiff => "ir diff",
        }
    }
}

/// A link to fetch: where it came from, and the address the file is at (for
/// Ginger Rush, where its redirect points, so that is what the user sees).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchLink {
    pub kind: LinkKind,
    pub url: String,
}

/// Which places `find_links` asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sources {
    pub ginger: bool,
    pub ir: bool,
    /// The table's difference link goes before Ginger Rush's whole song: for
    /// a song the library seems to have, so only the difference is fetched.
    /// Ginger Rush stays after it, for when the difference does not join.
    pub diff_first: bool,
}

impl Default for Sources {
    fn default() -> Self {
        Sources {
            ginger: true,
            ir: false,
            diff_first: false,
        }
    }
}

/// What `find_links` found for one entry.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Links {
    /// Links to fetch, in the order to try them.
    pub fetch: Vec<FetchLink>,
    /// Links that are not fetched here, to open in a browser (pages, the body
    /// page, rar without 7-Zip). No duplicates.
    pub browser: Vec<String>,
    /// Places that could not be asked, as messages (a network error, say).
    pub problems: Vec<String>,
}

impl Links {
    fn browse(&mut self, url: &str) {
        if table_fetch::is_web_url(url) && !self.browser.iter().any(|u| u == url) {
            self.browser.push(url.to_string());
        }
    }
}

/// Ginger Rush's address for `md5`.
pub fn ginger_url(md5: &[u8; 16]) -> String {
    format!("{GINGER_DIRECT}{}", md5_to_hex(md5))
}

/// True when an archive link can be fetched and unpacked here: zip and 7z
/// always, rar only with 7-Zip installed. `None` (no archive name) is not.
fn can_unpack(ext: Option<&str>) -> bool {
    match ext {
        Some("zip" | "7z") => true,
        Some("rar") => crate::archive::find_seven_zip().is_some(),
        _ => false,
    }
}

/// Asks the places in `sources` for `entry` (see the module docs). When Ginger
/// Rush has the package, it is the only link to fetch: it is the whole song,
/// unless `diff_first` puts the table's difference before it.
/// Talks to the network; call it off the UI thread.
pub fn find_links(client: &HttpClient, entry: &TableEntry, sources: Sources) -> Links {
    let mut links = Links::default();
    let diff = table_fetch::is_direct_pack(&entry.url_diff).then(|| FetchLink {
        kind: LinkKind::TableDiff,
        url: entry.url_diff.clone(),
    });
    if sources.diff_first {
        links.fetch.extend(diff.clone());
    }
    if sources.ginger {
        if let Some(md5) = &entry.md5 {
            match client.redirect_target(&ginger_url(md5)) {
                Ok(Some(url)) => {
                    links.fetch.push(FetchLink {
                        kind: LinkKind::Ginger,
                        url,
                    });
                    links.browse(&entry.url);
                    return links;
                }
                Ok(None) => {}
                Err(e) => links.problems.push(format!("Ginger Rush: {e}")),
            }
        }
    }
    match diff {
        Some(link) if !sources.diff_first => links.fetch.push(link),
        Some(_) => {}
        None => links.browse(&entry.url_diff),
    }
    if sources.ir {
        match entry.md5 {
            Some(md5) => match crate::ir::fetch_chart_links(client, &md5) {
                Ok(found) => {
                    for (kind, urls) in [
                        (LinkKind::IrBody, found.body),
                        (LinkKind::IrDiff, found.diff),
                    ] {
                        for url in urls {
                            if can_unpack(table_fetch::pack_extension(&url)) {
                                links.fetch.push(FetchLink { kind, url });
                            } else {
                                links.browse(&url);
                            }
                        }
                    }
                }
                Err(e) => links.problems.push(format!("Stella IR: {e}")),
            },
            None => links
                .problems
                .push("Stella IR: the table gives no MD5".to_string()),
        }
    }
    links.browse(&entry.url);
    links
}

/// What `fetch_link` did.
#[derive(Debug, PartialEq, Eq)]
pub struct FetchReport {
    pub link: FetchLink,
    /// Where the pack was kept (or would have been).
    pub pack_dir: PathBuf,
    /// Matching charts and files copied; `kept.matching == 0` means the pack
    /// did not have the entry's chart, and nothing was kept.
    pub kept: KeptPack,
    /// Key sounds the kept chart names that are not beside it (a difference
    /// pack without its body). `None` when nothing was kept.
    pub missing_key_sounds: Option<u32>,
}

/// Where a fetched pack goes when the caller names no folder:
/// `songs/<table slug>/<entry number>`.
pub fn pack_dir(table_slug: &str, number: usize) -> PathBuf {
    PathBuf::from("songs")
        .join(table_slug)
        .join(number.to_string())
}

/// Downloads `link` into `scratch` (a folder this call may use and clear),
/// and keeps the pack in `pack_dir` when one of its charts has the entry's
/// hash. The archive type comes from the link's name: zip when it has none,
/// except Ginger Rush, whose packages are 7z.
pub fn fetch_link<C: DownloadProgressCallback>(
    client: &HttpClient,
    entry: &TableEntry,
    link: &FetchLink,
    scratch: &Path,
    pack_dir: &Path,
    progress: C,
) -> Result<FetchReport, String> {
    let ext = table_fetch::pack_extension(&link.url).unwrap_or(match link.kind {
        LinkKind::Ginger => "7z",
        _ => "zip",
    });
    let _ = fs::remove_dir_all(scratch);
    fs::create_dir_all(scratch).map_err(|e| e.to_string())?;
    let archive = scratch.join(format!("pack.{ext}"));
    client.download_to_file(&link.url, &archive, MAX_DOWNLOAD_BYTES, progress)?;
    let kept = table_fetch::keep_pack(&archive, entry, &scratch.join("work"), pack_dir)?;
    let missing_key_sounds = if kept.matching > 0 {
        crate::table_ops::find_matching_chart(entry, pack_dir)
            .and_then(|chart| table_fetch::missing_key_sounds(&chart))
    } else {
        None
    };
    Ok(FetchReport {
        link: link.clone(),
        pack_dir: pack_dir.to_path_buf(),
        kept,
        missing_key_sounds,
    })
}

/// What `fetch_and_install` did.
#[derive(Debug)]
pub struct InstallReport {
    pub link: FetchLink,
    /// Charts in the pack with the entry's hash; 0 means nothing was installed.
    pub matching: usize,
    /// What the install did (empty when nothing matched).
    pub added: crate::add::AddReport,
    /// Key sounds the entry's chart names that neither the pack nor a known
    /// song it joined has: the pack is a difference without its body.
    pub missing_key_sounds: Option<u32>,
}

/// [`fetch_link`] that installs the pack as packages instead of keeping a
/// folder: song folders are packed as a dropped archive is (`add`), and a
/// difference of a song in `known` goes in as a chart-only package that plays
/// with that song's key sounds (`<id>.charts`, B20). Still only when one of
/// its charts has the entry's hash.
///
/// Several fetches may download at once: the install itself holds `lock`, and
/// opens the package manager at `packages_root` only then, so each install
/// sees the ones before it.
#[allow(clippy::too_many_arguments)]
pub fn fetch_and_install<C: DownloadProgressCallback>(
    client: &HttpClient,
    entry: &TableEntry,
    link: &FetchLink,
    scratch: &Path,
    packages_root: &Path,
    lock: &std::sync::Mutex<()>,
    known: &[crate::same_song::KnownPlace],
    cancel: Option<&std::sync::atomic::AtomicBool>,
    progress: C,
) -> Result<InstallReport, String> {
    use crate::add::{add_path_judged, AddOptions, Added, Answer, FolderMode, Judge};
    let ext = table_fetch::pack_extension(&link.url).unwrap_or(match link.kind {
        LinkKind::Ginger => "7z",
        _ => "zip",
    });
    let _ = fs::remove_dir_all(scratch);
    fs::create_dir_all(scratch).map_err(|e| e.to_string())?;
    let archive = scratch.join(format!("pack.{ext}"));
    client.download_to_file(&link.url, &archive, MAX_DOWNLOAD_BYTES, progress)?;
    let mut report = InstallReport {
        link: link.clone(),
        matching: 0,
        added: Default::default(),
        missing_key_sounds: None,
    };
    let Some((unpacked, matching)) =
        table_fetch::unpack_matching(&archive, entry, &scratch.join("work"))?
    else {
        return Ok(report);
    };
    report.matching = matching;
    let missing = crate::table_ops::find_matching_chart(entry, &unpacked)
        .and_then(|chart| table_fetch::missing_key_sounds(&chart));
    // The user asked for this chart: a song already there with another key
    // sound set gets it as one more set rather than a question.
    let mut add = |_: &str, _: &crate::same_song::Verdict| Answer::Add;
    let options = AddOptions {
        folders: FolderMode::Import,
        profile: crate::PackProfile::Turbo,
    };
    let judge = Judge {
        known,
        ask: &mut add,
    };
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut mgr = crate::PackageManager::new(packages_root).map_err(|e| e.to_string())?;
    report.added = match add_path_judged(&mut mgr, &unpacked, &options, judge, cancel, |_| {}) {
        Ok(added) => added,
        Err(crate::add::AddError::Cancelled(_)) => return Err("cancelled".to_string()),
        Err(e) => return Err(format!("cannot install: {e:?}")),
    };
    let joined = report
        .added
        .installed
        .iter()
        .any(|s| s.how == Added::ChartsOnly);
    report.missing_key_sounds = missing.filter(|_| !joined);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ginger_is_asked_by_the_lower_case_md5() {
        let mut md5 = [0u8; 16];
        md5[0] = 0xAB;
        md5[15] = 0x01;
        assert_eq!(
            ginger_url(&md5),
            "https://gingerrush.com/download/direct/ab000000000000000000000000000001"
        );
    }

    #[test]
    fn zip_and_7z_unpack_and_a_page_does_not() {
        assert!(can_unpack(Some("zip")));
        assert!(can_unpack(Some("7z")));
        assert!(!can_unpack(None));
    }

    #[test]
    fn browser_links_are_web_addresses_listed_once() {
        let mut links = Links::default();
        links.browse("https://a.test/page");
        links.browse("https://a.test/page");
        links.browse("");
        links.browse("javascript:alert(1)");
        assert_eq!(links.browser, ["https://a.test/page"]);
    }

    #[test]
    fn without_ginger_or_md5_the_table_link_is_used() {
        // No MD5: Ginger Rush and the IR are not asked, so no network.
        let entry = TableEntry {
            url_diff: "https://stellabms.xyz/upload/1".into(),
            url: "https://body.test/song".into(),
            ..TableEntry::default()
        };
        let links = find_links(&HttpClient::new(), &entry, Sources::default());
        assert_eq!(
            links.fetch,
            [FetchLink {
                kind: LinkKind::TableDiff,
                url: "https://stellabms.xyz/upload/1".into()
            }]
        );
        assert_eq!(links.browser, ["https://body.test/song"]);
        assert!(links.problems.is_empty());
    }

    #[test]
    fn a_page_diff_link_is_only_for_the_browser() {
        let entry = TableEntry {
            url_diff: "https://drive.test/folder".into(),
            ..TableEntry::default()
        };
        let links = find_links(
            &HttpClient::new(),
            &entry,
            Sources {
                ginger: false,
                ir: false,
                diff_first: false,
            },
        );
        assert!(links.fetch.is_empty());
        assert_eq!(links.browser, ["https://drive.test/folder"]);
    }

    #[test]
    fn diff_first_puts_the_difference_before_the_rest() {
        // No MD5, so Ginger Rush is not asked and there is no network.
        let entry = TableEntry {
            url_diff: "https://stellabms.xyz/upload/1.zip".into(),
            ..TableEntry::default()
        };
        let sources = Sources {
            diff_first: true,
            ..Sources::default()
        };
        let links = find_links(&HttpClient::new(), &entry, sources);
        assert_eq!(links.fetch.len(), 1);
        assert_eq!(links.fetch[0].kind, LinkKind::TableDiff);
    }
}
