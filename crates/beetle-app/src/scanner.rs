//! Finds the charts the game plays, and which copy of each chart it loads.
//!
//! Sources are the folders from `beetle_core::collection_folders` (library
//! folders and the songs folder), the active package states in the registry,
//! and the game discs listed in the library (`.iso` images and drives, read
//! by reader plugins, `sources`). A copy of a chart is a file (or package entry) whose bytes have the
//! same `ChartId`; the game lists each chart once, loading the copy that
//! `beetle_core::choose_load_index` picks among the copies in the same order
//! `bpm` uses: folders before packages, then source, then path. Each game
//! disc a chart is on lists it again, as that disc's song.

use crate::boot_progress::{self, Stage};
use beetle_core::key_sounds::{count_missing, folder_sound_candidates};
use beetle_core::msgpack::{self, Value, Writer};
use beetle_core::{
    choose_load_index, collection_folders, deserialize_song_cache, disc_address, display_path,
    package_address, serialize_song_cache, ChartId, LibraryPaths, SongAddress, SongGroups,
    SongMetadata, SongMissing, SongPlace, SongPlaces, SONGS_CACHE_FILE,
};
use bms_package::installed::{self, REGISTRY_FILENAME};
use bms_package::PackageReader;
use bms_package_manager::collection::normalize_stem;
use bms_package_manager::grouping;
use bms_package_manager::songs::Manual;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const DEFAULT_SONGS_DIR: &str = "songs";

const SKIP_DIRS: &[&str] = &[".bpm-trash", ".tmp_install"];
const CHART_EXTENSIONS: &[&str] = &["bms", "bme", "bml", "pms"];
/// Per-source metadata and file stamps used to update only changed charts.
const SOURCE_CACHE_FILE: &str = "songs.sources";

/// Where the source list lives for this process, as `bpm library` writes it.
pub fn library_file() -> PathBuf {
    std::env::var("BEETLE_LIBRARY_FILE")
        .map_or_else(|_| PathBuf::from("library.dat"), PathBuf::from)
}

/// Where a copy comes from. Folders sort before packages, as in `bpm`, and
/// discs last: a chart that is also installed loads from the installed copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Folder,
    Package,
    Disc,
}

/// One copy of a chart found by a scan.
struct Copy {
    kind: Kind,
    /// Folder: the folder's absolute path. Package: `<id>@<state hash>`.
    /// Disc: the image or drive.
    source: String,
    /// Folder: the file's path inside the folder, with `/`. Package: the entry
    /// path. Disc: the chart's key on the disc.
    path: String,
    meta: SongMetadata,
    /// The key sounds the chart declares (`declared_key_sounds`). Empty for a
    /// disc chart, whose sounds are on the disc.
    sounds: Vec<String>,
    /// Declared key sounds missing next to this copy.
    missing: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    length: u64,
    modified_ns: u128,
}

#[derive(Debug, Clone, PartialEq)]
struct CachedCopy {
    kind: Kind,
    source: String,
    path: String,
    meta: SongMetadata,
    sounds: Vec<String>,
    missing: Option<u32>,
    stamp: Option<FileStamp>,
}

#[derive(Debug, Default, PartialEq)]
struct SourceCache {
    folder_fingerprints: BTreeMap<String, u64>,
    copies: Vec<CachedCopy>,
}

impl CachedCopy {
    fn from_copy(copy: &Copy) -> Self {
        let stamp = match copy.kind {
            Kind::Folder => file_stamp(Path::new(&copy.meta.file_path)),
            Kind::Package => file_stamp(Path::new(
                SongAddress::parse(&copy.meta.file_path).container(),
            )),
            Kind::Disc => None,
        };
        Self {
            kind: copy.kind,
            source: copy.source.clone(),
            path: copy.path.clone(),
            meta: copy.meta.clone(),
            sounds: copy.sounds.clone(),
            missing: copy.missing,
            stamp,
        }
    }

    fn into_copy(self) -> Copy {
        Copy {
            kind: self.kind,
            source: self.source,
            path: self.path,
            meta: self.meta,
            sounds: self.sounds,
            missing: self.missing,
        }
    }
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let metadata = fs::metadata(path).ok()?;
    let modified_ns = metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(FileStamp {
        length: metadata.len(),
        modified_ns,
    })
}

fn source_cache_path() -> PathBuf {
    PathBuf::from(SOURCE_CACHE_FILE)
}

fn load_source_cache() -> Option<SourceCache> {
    parse_source_cache(&fs::read(source_cache_path()).ok()?)
}

const SOURCE_CACHE_FORMAT: &str = "beetle-sources";
/// 5: a Turbo package's atlas key sounds count as present (they were all
/// counted missing), so every package copy is checked again.
const SOURCE_CACHE_VERSION: u64 = 5;

/// Reads `songs.sources`: `folders` maps each folder root to its
/// fingerprint, `copies` holds one map per folder or package copy.
fn parse_source_cache(bytes: &[u8]) -> Option<SourceCache> {
    let file = msgpack::decode_file(bytes, SOURCE_CACHE_FORMAT, SOURCE_CACHE_VERSION)?;
    let mut cache = SourceCache::default();
    let Value::Map(folders) = file.get("folders")? else {
        return None;
    };
    for (root, fingerprint) in folders {
        cache
            .folder_fingerprints
            .insert(root.as_str()?.to_string(), fingerprint.as_u64()?);
    }
    // Charts of one song mostly declare the same sounds, so each distinct
    // list is kept once and copies refer to it by position.
    let sound_lists: Vec<Vec<String>> = file
        .get("sound_lists")?
        .as_array()?
        .iter()
        .map(|list| {
            list.as_array()?
                .iter()
                .map(|s| s.as_str().map(str::to_string))
                .collect()
        })
        .collect::<Option<_>>()?;
    for copy in file.get("copies")?.as_array()? {
        let kind = match copy.get("kind")?.as_str()? {
            "F" => Kind::Folder,
            "P" => Kind::Package,
            _ => return None,
        };
        cache.copies.push(CachedCopy {
            kind,
            source: copy.get("source")?.as_str()?.to_string(),
            path: copy.get("path")?.as_str()?.to_string(),
            meta: SongMetadata::read_msgpack(copy.get("meta")?)?,
            sounds: sound_lists
                .get(copy.get("sounds")?.as_u64()? as usize)?
                .clone(),
            missing: copy.get("missing")?.non_nil().and_then(Value::as_u32),
            stamp: Some(FileStamp {
                length: copy.get("len")?.as_u64()?,
                modified_ns: u128::from(copy.get("mtime")?.as_u64()?),
            }),
        });
    }
    Some(cache)
}

fn serialize_source_cache(cache: &SourceCache) -> Vec<u8> {
    let mut w = Writer::new();
    w.file(SOURCE_CACHE_FORMAT, SOURCE_CACHE_VERSION, 3);
    w.str("folders");
    w.map(cache.folder_fingerprints.len());
    for (root, fingerprint) in &cache.folder_fingerprints {
        w.str(root);
        w.uint(*fingerprint);
    }
    // Disc copies are identified again on every scan, so they are not kept.
    let copies: Vec<_> = cache
        .copies
        .iter()
        .filter(|c| c.kind != Kind::Disc)
        .collect();
    let mut list_of: HashMap<&[String], usize> = HashMap::new();
    let mut lists: Vec<&[String]> = Vec::new();
    for copy in &copies {
        list_of.entry(&copy.sounds).or_insert_with(|| {
            lists.push(&copy.sounds);
            lists.len() - 1
        });
    }
    w.str("sound_lists");
    w.array(lists.len());
    for list in &lists {
        w.array(list.len());
        for sound in *list {
            w.str(sound);
        }
    }
    w.str("copies");
    w.array(copies.len());
    for copy in copies {
        let (length, modified) = copy
            .stamp
            .map_or((0, 0), |stamp| (stamp.length, stamp.modified_ns));
        w.map(8);
        w.str("kind");
        w.str(if copy.kind == Kind::Folder { "F" } else { "P" });
        w.str("source");
        w.str(&copy.source);
        w.str("path");
        w.str(&copy.path);
        w.str("missing");
        match copy.missing {
            Some(n) => w.uint(u64::from(n)),
            None => w.nil(),
        }
        w.str("len");
        w.uint(length);
        w.str("mtime");
        w.uint(u64::try_from(modified).unwrap_or(u64::MAX));
        w.str("meta");
        copy.meta.write_msgpack(&mut w);
        w.str("sounds");
        w.uint(list_of[copy.sounds.as_slice()] as u64);
    }
    w.into_bytes()
}

fn write_source_cache(cache: &SourceCache) {
    let bytes = serialize_source_cache(cache);
    if let Err(error) = beetle_core::write_atomic(source_cache_path(), bytes) {
        eprintln!("[library] failed to write source cache: {error}");
    }
}

/// Lists the charts a scan of `folders` and the active packages finds, one
/// entry per chart, each loaded from the copy that `bpm` would load.
#[cfg(test)]
pub fn scan_sources(folders: &[String], packages_root: Option<&Path>) -> Vec<SongMetadata> {
    let mut copies: Vec<Copy> = Vec::new();
    let mut seen_files = HashSet::new();
    // Every chart file first (a file reached twice is read once), then read
    // and parsed on several threads; the copies keep this order.
    // A file's identity is its folder's canonical path plus its path inside:
    // a folder listed inside another one is read once, without asking the
    // file system for every file's canonical path.
    let mut jobs: Vec<(&String, PathBuf)> = Vec::new();
    let (discs, folders): (Vec<&String>, Vec<&String>) = folders
        .iter()
        .partition(|f| bms_package_manager::is_source_entry(f));
    boot_progress::begin(Stage::Listing, 0);
    for folder in folders {
        let root = Path::new(folder);
        let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let mut files = Vec::new();
        collect_chart_files(root, &mut files);
        for file in files {
            let inside = file.strip_prefix(root).unwrap_or(&file);
            let key = canonical_root.join(inside).to_string_lossy().to_lowercase();
            if seen_files.insert(key) {
                jobs.push((folder, file));
            }
        }
    }
    boot_progress::begin(Stage::Charts, jobs.len());
    let read = read_charts_parallel(&jobs);
    for ((folder, file), chart) in jobs.iter().zip(read) {
        if let Some((meta, sounds)) = chart {
            copies.push(Copy {
                kind: Kind::Folder,
                source: (*folder).clone(),
                path: relative_path(Path::new(folder), file),
                meta,
                sounds,
                missing: None,
            });
        }
    }

    let mut readers: BTreeMap<String, PackageReader> = BTreeMap::new();
    if let Some(root) = packages_root {
        let states = installed::read_active_states(root).unwrap_or_default();
        boot_progress::begin(Stage::Packages, states.len());
        for (source, reader, found) in read_packages_parallel(&states).into_iter().flatten() {
            copies.extend(found);
            readers.insert(source, reader);
        }
    }

    boot_progress::begin(Stage::Discs, discs.len());
    copies.extend(read_discs_parallel(&discs));

    finish_scan(copies, readers, None, packages_root)
        .library
        .songs
}

fn scan_sources_incremental(
    folders: &[String],
    packages_root: Option<&Path>,
    previous: Option<SourceCache>,
) -> (ScannedLibrary, SourceCache) {
    let previous = previous.unwrap_or_default();
    let mut old_folders = HashMap::new();
    let mut old_packages: BTreeMap<String, Vec<CachedCopy>> = BTreeMap::new();
    for cached in previous.copies {
        match cached.kind {
            Kind::Folder => {
                old_folders.insert((cached.source.clone(), cached.path.clone()), cached);
            }
            Kind::Package => old_packages
                .entry(cached.source.clone())
                .or_default()
                .push(cached),
            Kind::Disc => {}
        }
    }

    let mut copies = Vec::new();
    let mut changed_jobs = Vec::new();
    let mut changed_info = Vec::new();
    let mut seen_files = HashSet::new();
    let mut refresh_folders = HashSet::new();
    let mut current_stamps = HashMap::new();
    let mut source_cache = SourceCache::default();
    let (discs, folders): (Vec<&String>, Vec<&String>) = folders
        .iter()
        .partition(|f| bms_package_manager::is_source_entry(f));
    boot_progress::begin(Stage::Listing, 0);
    for folder in folders {
        let root = Path::new(folder);
        let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let mut files = Vec::new();
        let mut fingerprint = std::collections::hash_map::DefaultHasher::new();
        collect_folder_files(root, root, &mut files, &mut fingerprint);
        let fingerprint = fingerprint.finish();
        source_cache
            .folder_fingerprints
            .insert(folder.clone(), fingerprint);
        if previous.folder_fingerprints.get(folder) != Some(&fingerprint) {
            refresh_folders.insert(folder.clone());
        }
        for file in files {
            let inside = file.strip_prefix(root).unwrap_or(&file);
            let key = canonical_root.join(inside).to_string_lossy().to_lowercase();
            if !seen_files.insert(key) {
                continue;
            }
            let path = relative_path(root, &file);
            let stamp = file_stamp(&file);
            current_stamps.insert((folder.clone(), path.clone()), stamp);
            let cache_key = (folder.clone(), path.clone());
            if let Some(cached) = old_folders.remove(&cache_key) {
                if cached.stamp == stamp && stamp.is_some() {
                    copies.push(cached.into_copy());
                    continue;
                }
            }
            changed_jobs.push((folder, file));
            changed_info.push((folder.clone(), path));
        }
    }
    boot_progress::begin(Stage::Charts, changed_jobs.len());
    for ((source, path), chart) in changed_info
        .into_iter()
        .zip(read_charts_parallel(&changed_jobs))
    {
        if let Some((meta, sounds)) = chart {
            copies.push(Copy {
                kind: Kind::Folder,
                source: source.clone(),
                path: path.clone(),
                meta,
                sounds,
                missing: None,
            });
        }
    }

    let mut readers = BTreeMap::new();
    if let Some(root) = packages_root {
        let states = installed::read_active_states(root).unwrap_or_default();
        boot_progress::begin(Stage::Packages, states.len());
        let mut changed_states = Vec::new();
        for state in states {
            let source = format!("{}@{}", state.id, state.state_hash);
            if let Some(cached) = old_packages.remove(&source) {
                let package_path = state.bmsp_path.to_string_lossy();
                let current_stamp = file_stamp(&state.bmsp_path);
                let unchanged = cached.iter().all(|copy| {
                    copy.stamp == current_stamp
                        && copy.meta.file_path == package_address(&package_path, &copy.path)
                });
                match unchanged
                    .then(|| PackageReader::open_file(&state.bmsp_path))
                    .transpose()
                {
                    Ok(Some(reader)) => {
                        copies.extend(cached.into_iter().map(CachedCopy::into_copy));
                        readers.insert(source, reader);
                        boot_progress::step();
                    }
                    Ok(None) | Err(_) => changed_states.push(state),
                }
            } else {
                changed_states.push(state);
            }
        }
        for (source, reader, found) in read_packages_parallel(&changed_states)
            .into_iter()
            .flatten()
        {
            copies.extend(found);
            readers.insert(source, reader);
        }
    }

    boot_progress::begin(Stage::Discs, discs.len());
    copies.extend(read_discs_parallel(&discs));
    let scanned = finish_scan(copies, readers, Some(&refresh_folders), packages_root);
    let mut cached_copies = scanned.cached;
    for cached in &mut cached_copies {
        if cached.kind == Kind::Folder {
            let key = (cached.source.clone(), cached.path.clone());
            let captured = current_stamps.get(&key).copied().flatten();
            cached.stamp = captured
                .filter(|stamp| file_stamp(Path::new(&cached.meta.file_path)) == Some(*stamp));
        }
    }
    source_cache.copies = cached_copies;
    (scanned.library, source_cache)
}

/// What `finish_scan` works out from the copies.
struct Finished {
    library: ScannedLibrary,
    cached: Vec<CachedCopy>,
}

fn finish_scan(
    copies: Vec<Copy>,
    readers: BTreeMap<String, PackageReader>,
    refresh_folders: Option<&HashSet<String>>,
    packages_root: Option<&Path>,
) -> Finished {
    let mut by_chart: BTreeMap<ChartId, Vec<Copy>> = BTreeMap::new();
    for copy in copies {
        by_chart.entry(copy.meta.id).or_default().push(copy);
    }
    boot_progress::begin(Stage::Copies, 0);
    check_copies_parallel(&mut by_chart, readers, refresh_folders);
    let cached = by_chart
        .values()
        .flatten()
        .map(CachedCopy::from_copy)
        .collect();
    let (groups, places) = song_groups(&by_chart, packages_root);
    let (mut songs, missing) = select_copies(by_chart);
    songs.sort_by(|a, b| {
        a.title
            .cmp(&b.title)
            .then_with(|| a.file_path.cmp(&b.file_path))
    });
    Finished {
        library: ScannedLibrary {
            songs,
            groups,
            places,
            missing,
        },
        cached,
    }
}

/// Which charts are one song, by the rule `bpm` uses
/// (`bms_package_manager::grouping`): every chart in a folder (or package
/// directory) is the same song, and places join on shared charts and key
/// sounds. Disc copies are left out; a disc lists its songs on its own.
fn song_groups(
    by_chart: &BTreeMap<ChartId, Vec<Copy>>,
    packages_root: Option<&Path>,
) -> (SongGroups, SongPlaces) {
    let files: Vec<&Copy> = by_chart
        .values()
        .flatten()
        .filter(|c| c.kind != Kind::Disc)
        .collect();
    let places: Vec<String> = files
        .iter()
        .map(|c| {
            let dir = c.path.rsplit_once('/').map_or("", |(dir, _)| dir);
            format!("{:?}\t{}\t{dir}", c.kind, c.source)
        })
        .collect();
    let stems: Vec<Vec<String>> = files
        .iter()
        .map(|c| {
            let mut stems: Vec<String> = c
                .sounds
                .iter()
                .map(|s| normalize_stem(s))
                .filter(|s| !s.is_empty())
                .collect();
            stems.sort();
            stems.dedup();
            stems
        })
        .collect();
    let copies: Vec<grouping::Copy> = files
        .iter()
        .zip(&places)
        .zip(&stems)
        .map(|((c, place), stems)| grouping::Copy {
            place,
            chart: c.meta.id,
            title: &c.meta.title,
            artist: &c.meta.artist,
            key_stems: stems,
            intact: c.missing == Some(0),
        })
        .collect();
    let manual = Manual::load().unwrap_or_default();
    // Chart-only packages join their base song as if the user had linked them
    // (B20, `chart_base`).
    let mut links = manual.links.clone();
    links.extend(bms_package_manager::chart_base::links(
        &packages_root
            .map(bms_package_manager::chart_base::of_active)
            .unwrap_or_default(),
        files
            .iter()
            .filter(|c| c.kind == Kind::Package)
            .map(|c| (c.source.as_str(), c.meta.id)),
    ));
    let grouped = grouping::group(&copies, &links, &manual.splits);
    let groups: SongGroups = files
        .iter()
        .zip(&places)
        .filter_map(|(c, place)| Some((c.meta.id, grouped.song_of(place)? as u32)))
        .collect();
    // Each song's places in place order, with the first copy at each as its address.
    let mut by_place: BTreeMap<&str, (u32, SongPlace)> = BTreeMap::new();
    for (c, place) in files.iter().zip(&places) {
        let Some(song) = grouped.song_of(place) else {
            continue;
        };
        let (_, at) = by_place.entry(place).or_insert_with(|| {
            (
                song as u32,
                SongPlace {
                    address: c.meta.file_path.clone(),
                    charts: Vec::new(),
                },
            )
        });
        at.charts.push(c.meta.id);
    }
    let mut song_places = SongPlaces::new();
    for (_, (song, place)) in by_place {
        song_places.entry(song).or_default().push(place);
    }
    (groups, song_places)
}

/// How many threads a stage of the scan uses for `jobs` items.
fn workers_for(jobs: usize) -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, 8)
        .min(jobs.max(1))
}

/// A package's source (`<id>@<state hash>`), its reader and its chart copies.
type PackageCopies = (String, PackageReader, Vec<Copy>);

/// Opens each active package state and reads its charts, on several threads.
/// The result is in `states` order; `None` for a package that cannot be opened.
fn read_packages_parallel(states: &[installed::ActiveState]) -> Vec<Option<PackageCopies>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<PackageCopies>>> =
        Mutex::new((0..states.len()).map(|_| None).collect());
    std::thread::scope(|scope| {
        for _ in 0..workers_for(states.len()) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(state) = states.get(i) else {
                    break;
                };
                let read = read_package(state);
                if let Ok(mut out) = out.lock() {
                    out[i] = read;
                }
                boot_progress::step();
            });
        }
    });
    out.into_inner().unwrap_or_default()
}

fn read_package(state: &installed::ActiveState) -> Option<PackageCopies> {
    let mut reader = PackageReader::open_file(&state.bmsp_path).ok()?;
    let source = format!("{}@{}", state.id, state.state_hash);
    let package_path = state.bmsp_path.to_string_lossy().into_owned();
    let charts: Vec<String> = reader
        .entries()
        .iter()
        .map(|e| e.path.clone())
        .filter(|p| is_chart_path(p))
        .collect();
    let mut copies = Vec::new();
    for path in charts {
        let Ok(bytes) = reader.read_entry(&path) else {
            continue;
        };
        let virtual_path = package_address(&package_path, &path);
        let Some((meta, sounds)) = SongMetadata::from_bytes_with_sounds(&virtual_path, &bytes)
        else {
            continue;
        };
        copies.push(Copy {
            kind: Kind::Package,
            source: source.clone(),
            path,
            meta,
            sounds,
            missing: None,
        });
    }
    Some((source, reader, copies))
}

/// Reads the charts of each disc, one disc per thread, in `discs` order.
fn read_discs_parallel(discs: &[&String]) -> Vec<Copy> {
    std::thread::scope(|scope| {
        let reads: Vec<_> = discs
            .iter()
            .map(|target| scope.spawn(move || read_disc(target)))
            .collect();
        reads
            .into_iter()
            .flat_map(|read| {
                boot_progress::step();
                read.join().unwrap_or_default()
            })
            .collect()
    })
}

/// The charts of a source a reader plugin reads (a game disc), each a copy
/// with nothing missing. Nothing for a source that cannot be read (an empty
/// drive), or that no reader claims or reads.
fn read_disc(target: &str) -> Vec<Copy> {
    // A drive is stored as `E:`, however the library spells it.
    let source = match bms_package_manager::as_drive_letter(target) {
        Some(letter) => format!("{letter}:"),
        None => target.to_string(),
    };
    let Some(reader) = crate::sources::reader_for(&source) else {
        return Vec::new();
    };
    let mut disc = match reader.open(&source) {
        Ok(disc) => disc,
        Err(source_api::SourceError::NotSupported(Some((name, code)))) => {
            println!("[library] {source}: {name} ({code}) is not read yet");
            return Vec::new();
        }
        Err(_) => return Vec::new(),
    };
    let mut copies = Vec::new();
    let mut charts = Vec::new();
    for listed in disc.charts() {
        let address = disc_address(&source, &listed.key);
        if let Some(mut meta) = SongMetadata::from_bytes(&address, listed.bms.as_bytes()) {
            meta.difficulty_names = difficulty_names(listed.difficulties);
            charts.push((meta.picture_key(), listed.song_id));
            copies.push(Copy {
                kind: Kind::Disc,
                source: source.clone(),
                path: listed.key,
                meta,
                sounds: Vec::new(),
                missing: Some(0),
            });
        }
    }
    // The rows draw each song's title from the disc's own pictures.
    crate::names::ensure(disc.as_mut(), &source, &charts);
    copies
}

/// The player's name for a source's difficulty names.
fn difficulty_names(d: source_api::Difficulties) -> beetle_core::DifficultyNames {
    match d {
        source_api::Difficulties::Iidx => beetle_core::DifficultyNames::Iidx,
        source_api::Difficulties::Popn => beetle_core::DifficultyNames::Popn,
        source_api::Difficulties::Gfdm => beetle_core::DifficultyNames::Gfdm,
    }
}

/// Works out `missing` for every copy of the charts found more than once, on
/// several threads: the folder copies one at a time, the package copies one
/// package at a time (a reader is not shared).
fn check_copies_parallel(
    by_chart: &mut BTreeMap<ChartId, Vec<Copy>>,
    mut readers: BTreeMap<String, PackageReader>,
    refresh_folders: Option<&HashSet<String>>,
) {
    use std::sync::Mutex;

    enum Job<'a> {
        Folder(&'a mut Copy),
        Package(PackageReader, Vec<&'a mut Copy>),
    }
    let mut by_source: BTreeMap<String, Vec<&mut Copy>> = BTreeMap::new();
    let mut jobs: Vec<Job> = Vec::new();
    for copy in by_chart.values_mut().flat_map(|g| g.iter_mut()) {
        let needs_check = match copy.kind {
            Kind::Folder => {
                copy.missing.is_none()
                    || refresh_folders.is_none_or(|folders| folders.contains(&copy.source))
            }
            Kind::Package => copy.missing.is_none() || refresh_folders.is_none(),
            Kind::Disc => false,
        };
        if !needs_check {
            continue;
        }
        match copy.kind {
            Kind::Folder => jobs.push(Job::Folder(copy)),
            Kind::Package => by_source.entry(copy.source.clone()).or_default().push(copy),
            // A disc chart's sounds are on the disc.
            Kind::Disc => {}
        }
    }
    for (source, copies) in by_source {
        if let Some(reader) = readers.remove(&source) {
            jobs.push(Job::Package(reader, copies));
        }
    }
    let workers = workers_for(jobs.len());
    let queue = Mutex::new(jobs);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let mut lookups = Lookups::default();
                loop {
                    let job = match queue.lock() {
                        Ok(mut q) => q.pop(),
                        Err(_) => None,
                    };
                    match job {
                        None => break,
                        Some(Job::Folder(copy)) => {
                            copy.missing = folder_missing(copy, &mut lookups);
                        }
                        Some(Job::Package(reader, copies)) => {
                            let index = reader.entry_index();
                            for copy in copies {
                                copy.missing = package_missing(copy, &index);
                            }
                        }
                    }
                }
            });
        }
    });
}

/// A chart read from a file: its metadata and declared key sounds.
type ReadChart = (SongMetadata, Vec<String>);

/// Reads and parses each chart file on several threads. The result is in
/// `jobs` order; `None` for a file that cannot be read or is not a chart.
fn read_charts_parallel(jobs: &[(&String, PathBuf)]) -> Vec<Option<ReadChart>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<ReadChart>>> = Mutex::new(vec![None; jobs.len()]);
    std::thread::scope(|scope| {
        for _ in 0..workers_for(jobs.len()) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((_, file)) = jobs.get(i) else {
                    break;
                };
                let chart = fs::read(file).ok().and_then(|bytes| {
                    SongMetadata::from_bytes_with_sounds(&file.to_string_lossy(), &bytes)
                });
                if let Ok(mut out) = out.lock() {
                    out[i] = chart;
                }
                boot_progress::step();
            });
        }
    });
    out.into_inner().unwrap_or_default()
}

/// One entry per chart, loaded from the copy `bpm` would load among its
/// folder and package copies, and one more for each game disc it is on: a
/// disc lists its own songs, with its own pictures, apart from other discs.
fn select_copies(by_chart: BTreeMap<ChartId, Vec<Copy>>) -> (Vec<SongMetadata>, SongMissing) {
    let mut out = Vec::new();
    let mut missing = SongMissing::new();
    for (_, mut group) in by_chart {
        group.sort_by(|a, b| (a.kind, &a.source, &a.path).cmp(&(b.kind, &b.source, &b.path)));
        let (discs, files): (Vec<Copy>, Vec<Copy>) =
            group.into_iter().partition(|c| c.kind == Kind::Disc);
        let intact: Vec<bool> = files.iter().map(|c| c.missing == Some(0)).collect();
        if let Some(chosen) = choose_load_index(&intact).and_then(|i| files.into_iter().nth(i)) {
            if let Some(n) = chosen.missing.filter(|n| *n > 0) {
                missing.insert(chosen.meta.id, n);
            }
            out.push(chosen.meta);
        }
        out.extend(discs.into_iter().map(|c| c.meta));
    }
    (out, missing)
}

/// The files directly in each folder the copy check has looked in, by
/// lowercased name, so a chart's key sounds are answered from memory.
#[derive(Default)]
struct Lookups {
    folders: BTreeMap<PathBuf, HashSet<String>>,
}

impl Lookups {
    /// Whether `candidate` (a path relative to `dir`) is a file, as
    /// `dir.join(candidate).is_file()` answers on Windows (any case).
    fn folder_has(&mut self, dir: &Path, candidate: &str) -> bool {
        if candidate.contains('/') {
            return dir.join(candidate).is_file();
        }
        let files = self.folders.entry(dir.to_path_buf()).or_insert_with(|| {
            fs::read_dir(dir)
                .map(|entries| {
                    entries
                        .flatten()
                        .filter(|e| e.file_type().is_ok_and(|t| !t.is_dir()))
                        .map(|e| e.file_name().to_string_lossy().to_lowercase())
                        .collect()
                })
                .unwrap_or_default()
        });
        files.contains(&candidate.to_lowercase())
    }
}

/// Declared key sounds of a folder copy that are not next to it, as `bpm`
/// counts them. `None` when the copy cannot be read or does not parse.
fn folder_missing(copy: &Copy, lookups: &mut Lookups) -> Option<u32> {
    let file = Path::new(&copy.meta.file_path);
    let dir = file.parent().unwrap_or_else(|| Path::new("."));
    Some(count_missing(&copy.sounds, |name| {
        folder_sound_candidates(name)
            .iter()
            .any(|candidate| lookups.folder_has(dir, candidate))
    }))
}

/// `folder_missing` for a copy inside a package (`index` is the package's).
fn package_missing(copy: &Copy, index: &bms_package::EntryIndex) -> Option<u32> {
    let base = copy.path.rsplit_once('/').map_or("", |(dir, _)| dir);
    Some(count_missing(&copy.sounds, |name| index.has(base, name)))
}

/// The folders to scan now: `library.dat` and the songs folder.
fn current_folders(songs_dir: &Path) -> Vec<String> {
    let library = LibraryPaths::parse(&fs::read_to_string(library_file()).unwrap_or_default());
    let songs = absolute_dir(songs_dir);
    collection_folders(&library, songs.as_deref())
}

/// Absolute form of an existing folder, as the collection stores it (`display_path`).
fn absolute_dir(path: &Path) -> Option<String> {
    let full = fs::canonicalize(path).ok()?;
    if !full.is_dir() {
        return None;
    }
    Some(display_path(&full.to_string_lossy()).to_string())
}

/// `.bmsp` files directly in the library folders that the game does not play:
/// the package id is not the id of an active registry state, or the manifest
/// cannot be read. Sorted file names. The registry is read only when a folder
/// has a `.bmsp` file, so a library without packages does no extra work.
pub fn uninstalled_packages(folders: &[String], packages_root: &Path) -> Vec<String> {
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for folder in folders {
        let Ok(entries) = fs::read_dir(folder) else {
            continue;
        };
        for path in entries.flatten().map(|e| e.path()) {
            let is_bmsp = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("bmsp"));
            if is_bmsp && path.is_file() {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    found.push((name.to_string(), path.clone()));
                }
            }
        }
    }
    if found.is_empty() {
        return Vec::new();
    }
    let active: Vec<String> = installed::read_active_states(packages_root)
        .unwrap_or_default()
        .into_iter()
        .map(|state| state.id)
        .collect();
    let manifests: Vec<(String, Option<String>)> = found
        .into_iter()
        .map(|(name, path)| {
            let id = PackageReader::open_file(&path)
                .ok()
                .map(|reader| reader.manifest().id.clone());
            (name, id)
        })
        .collect();
    uninstalled_files(&manifests, &active)
}

/// The decision behind `uninstalled_packages`: each file with its manifest id
/// (`None` when unreadable) and the active registry ids. Returns the sorted,
/// de-duplicated names of the files that are not installed.
pub fn uninstalled_files(files: &[(String, Option<String>)], active_ids: &[String]) -> Vec<String> {
    let mut names: Vec<String> = files
        .iter()
        .filter(|(_, id)| !id.as_ref().is_some_and(|id| active_ids.contains(id)))
        .map(|(name, _)| name.clone())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// `uninstalled_packages` for the library folders the game scans now.
pub fn uninstalled_in_library<P: AsRef<Path>>(songs_dir: P) -> Vec<String> {
    let folders = current_folders(songs_dir.as_ref());
    uninstalled_packages(&folders, &installed::packages_root())
}

/// A cache older than the library list or the registry was built without some
/// folders or with states that are no longer active.
fn cache_is_stale(cache: &Path) -> bool {
    let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
    let Some(cached) = modified(cache) else {
        return false;
    };
    let registry = installed::packages_root().join(REGISTRY_FILENAME);
    let stale_names = crate::names::any_unreadable();
    stale_names
        || [library_file(), registry]
            .into_iter()
            .filter_map(|p| modified(&p))
            .any(|changed| cached < changed)
}

/// The charts a scan lists, and which of them are one song.
pub struct ScannedLibrary {
    pub songs: Vec<SongMetadata>,
    pub groups: SongGroups,
    /// Every place of each song, including copies the list does not load.
    pub places: SongPlaces,
    /// Listed charts whose copy lacks key sounds, and how many (N4).
    pub missing: SongMissing,
}

impl ScannedLibrary {
    /// Writes the song list cache, in the working directory and in `songs_dir`.
    fn write_cache(&self, songs_dir: &Path) {
        if self.songs.is_empty() {
            return;
        }
        let data = serialize_song_cache(&self.songs, &self.groups, &self.places, &self.missing);
        let _ = beetle_core::write_atomic(SONGS_CACHE_FILE, &data);
        if songs_dir.is_dir() {
            let _ = beetle_core::write_atomic(songs_dir.join(SONGS_CACHE_FILE), &data);
        }
    }
}

/// Scans the song folders and packages, using `songs.cache` when it is current.
pub fn load_or_scan_songs<P: AsRef<Path>>(dir: P) -> ScannedLibrary {
    let dir_path = dir.as_ref();
    for candidate in &[
        Path::new(SONGS_CACHE_FILE),
        &dir_path.join(SONGS_CACHE_FILE),
    ] {
        if candidate.exists() && !cache_is_stale(candidate) {
            if let Ok(cache_bytes) = fs::read(candidate) {
                let (songs, groups, places, missing) = deserialize_song_cache(&cache_bytes);
                if !songs.is_empty() {
                    return ScannedLibrary {
                        songs,
                        groups,
                        places,
                        missing,
                    };
                }
            }
        }
    }
    force_rescan_songs(dir_path)
}

/// Rechecks folder and package sources against `songs.sources`, then overwrites
/// the visible song list cache. Discs are identified on every rescan.
pub fn force_rescan_songs<P: AsRef<Path>>(dir: P) -> ScannedLibrary {
    let dir_path = dir.as_ref();
    let folders = current_folders(dir_path);
    let packages = installed::packages_root();
    let (library, source_cache) =
        scan_sources_incremental(&folders, Some(&packages), load_source_cache());
    write_source_cache(&source_cache);
    crate::names::remove_unreadable();
    library.write_cache(dir_path);
    library
}

/// Reads what just came in (a fetched pack, N3a) into the cached library
/// without walking the folders: packages installed or removed since the cache
/// was written, and `dir` when given (a new folder inside a scanned folder).
/// Writes both caches. `None` when that cannot be done (no source cache, or
/// `dir` is in no scanned folder): a full rescan is needed then.
pub fn add_new_songs<P: AsRef<Path>>(songs_dir: P, dir: Option<&Path>) -> Option<ScannedLibrary> {
    let songs_dir = songs_dir.as_ref();
    let previous = load_source_cache()?;
    // Disc songs are not in the source cache; the list cache has them.
    let listed = fs::read(SONGS_CACHE_FILE)
        .or_else(|_| fs::read(songs_dir.join(SONGS_CACHE_FILE)))
        .map(|bytes| deserialize_song_cache(&bytes).0)
        .unwrap_or_default();
    let folders = current_folders(songs_dir);
    let packages = installed::packages_root();
    let (library, source_cache) =
        add_incremental(&folders, Some(&packages), previous, listed, dir)?;
    write_source_cache(&source_cache);
    library.write_cache(songs_dir);
    Some(library)
}

/// [`add_new_songs`] without the cache files: `previous` is the source cache,
/// `listed` the cached song list (for its disc songs).
fn add_incremental(
    folders: &[String],
    packages_root: Option<&Path>,
    previous: SourceCache,
    listed: Vec<SongMetadata>,
    dir: Option<&Path>,
) -> Option<(ScannedLibrary, SourceCache)> {
    let mut folder_files: Option<(&String, Vec<PathBuf>, Vec<String>)> = None;
    if let Some(dir) = dir {
        let dir = fs::canonicalize(dir).ok()?;
        let (folder, root_canonical) = folders
            .iter()
            .filter(|f| !bms_package_manager::is_source_entry(f))
            .filter_map(|f| Some((f, fs::canonicalize(f).ok()?)))
            .find(|(_, root)| dir.starts_with(root))?;
        let root = Path::new(folder);
        let start = root.join(dir.strip_prefix(&root_canonical).ok()?);
        let mut files = Vec::new();
        let mut unused = std::collections::hash_map::DefaultHasher::new();
        collect_folder_files(&start, root, &mut files, &mut unused);
        let paths = files.iter().map(|f| relative_path(root, f)).collect();
        folder_files = Some((folder, files, paths));
    }
    let fresh: HashSet<(&String, &String)> = folder_files
        .iter()
        .flat_map(|(folder, _, paths)| paths.iter().map(move |p| (*folder, p)))
        .collect();
    let states = packages_root
        .map(|root| installed::read_active_states(root).unwrap_or_default())
        .unwrap_or_default();
    let active: HashSet<String> = states
        .iter()
        .map(|s| format!("{}@{}", s.id, s.state_hash))
        .collect();

    // Everything cached keeps its copy (its missing count is known, so the
    // copy check skips it), except a file of the new folder, which is read
    // again, and a package no longer active.
    let mut cached_packages = HashSet::new();
    let mut copies: Vec<Copy> = Vec::new();
    for c in previous.copies {
        let keep = match c.kind {
            Kind::Folder => !fresh.contains(&(&c.source, &c.path)),
            Kind::Package => active.contains(&c.source),
            Kind::Disc => false,
        };
        if keep {
            if c.kind == Kind::Package {
                cached_packages.insert(c.source.clone());
            }
            copies.push(c.into_copy());
        }
    }
    if let Some((folder, files, paths)) = &folder_files {
        let jobs: Vec<(&String, PathBuf)> = files.iter().map(|f| (*folder, f.clone())).collect();
        for (path, chart) in paths.iter().zip(read_charts_parallel(&jobs)) {
            if let Some((meta, sounds)) = chart {
                copies.push(Copy {
                    kind: Kind::Folder,
                    source: (*folder).clone(),
                    path: path.clone(),
                    meta,
                    sounds,
                    missing: None,
                });
            }
        }
    }
    let new_states: Vec<_> = states
        .into_iter()
        .filter(|s| !cached_packages.contains(&format!("{}@{}", s.id, s.state_hash)))
        .collect();
    let mut readers = BTreeMap::new();
    for (source, reader, found) in read_packages_parallel(&new_states).into_iter().flatten() {
        copies.extend(found);
        readers.insert(source, reader);
    }
    copies.extend(
        listed
            .into_iter()
            .filter(|s| s.file_path.starts_with("disc:"))
            .map(|meta| Copy {
                kind: Kind::Disc,
                source: String::new(),
                path: meta.file_path.clone(),
                meta,
                sounds: Vec::new(),
                missing: None,
            }),
    );
    let scanned = finish_scan(copies, readers, Some(&HashSet::new()), packages_root);
    // A folder's fingerprint is left as it was: the next full rescan sees it
    // changed and checks that folder's copies again, as it would have.
    let source_cache = SourceCache {
        folder_fingerprints: previous.folder_fingerprints,
        copies: scanned.cached,
    };
    Some((scanned.library, source_cache))
}

fn collect_folder_files(
    dir: &Path,
    root: &Path,
    charts: &mut Vec<PathBuf>,
    fingerprint: &mut impl Hasher,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.path());
    for entry in entries {
        let path = entry.path();
        let is_dir = match entry.file_type() {
            Ok(t) if t.is_symlink() => path.is_dir(),
            Ok(t) => t.is_dir(),
            Err(_) => false,
        };
        if is_dir {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !SKIP_DIRS.contains(&name) {
                collect_folder_files(&path, root, charts, fingerprint);
            }
            continue;
        }

        if path == root.join(SONGS_CACHE_FILE) || path == root.join(SOURCE_CACHE_FILE) {
            continue;
        }
        relative_path(root, &path).to_lowercase().hash(fingerprint);
        match file_stamp(&path) {
            Some(stamp) => {
                stamp.length.hash(fingerprint);
                stamp.modified_ns.hash(fingerprint);
            }
            None => 0u8.hash(fingerprint),
        }
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(is_chart_extension)
        {
            boot_progress::step();
            charts.push(path);
        }
    }
}

#[cfg(test)]
fn collect_chart_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    // The entry's own type: no second look at the disk for each file.
    let mut entries: Vec<(PathBuf, bool)> = entries
        .flatten()
        .map(|e| {
            let is_dir = match e.file_type() {
                // A link to a folder is followed, as before.
                Ok(t) if t.is_symlink() => e.path().is_dir(),
                Ok(t) => t.is_dir(),
                Err(_) => false,
            };
            (e.path(), is_dir)
        })
        .collect();
    entries.sort();
    for (path, is_dir) in entries {
        if is_dir {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !SKIP_DIRS.contains(&name) {
                collect_chart_files(&path, out);
            }
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(is_chart_extension)
        {
            boot_progress::step();
            out.push(path);
        }
    }
}

fn is_chart_extension(ext: &str) -> bool {
    CHART_EXTENSIONS
        .iter()
        .any(|known| ext.eq_ignore_ascii_case(known))
}

fn is_chart_path(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| is_chart_extension(ext))
}

/// `file` relative to `root`, with `/` separators.
fn relative_path(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHART: &[u8] = b"#TITLE T\n#BPM 150\n#00111:01\n";

    fn copy(kind: Kind, source: &str, path: &str, file_path: &str, missing: u32) -> Copy {
        Copy {
            kind,
            source: source.to_string(),
            path: path.to_string(),
            meta: SongMetadata::from_bytes(file_path, CHART).unwrap(),
            sounds: Vec::new(),
            missing: Some(missing),
        }
    }

    fn group(copies: Vec<Copy>) -> Vec<SongMetadata> {
        let mut by_chart = BTreeMap::new();
        by_chart.insert(copies[0].meta.id, copies);
        select_copies(by_chart).0
    }

    /// With `CS_DISC_GF4DM3` set: 4thMIX & 3rdMIX lists the 42 songs with
    /// charts (two of the three RIFF practice songs have none).
    #[test]
    fn a_gf4dm3_disc_lists_its_charts() {
        let Ok(image) = std::env::var("CS_DISC_GF4DM3") else {
            return;
        };
        let copies = read_disc(&image);
        let songs: std::collections::HashSet<_> = copies
            .iter()
            .map(|c| c.path.rsplit_once('/').unwrap().0)
            .collect();
        assert_eq!(songs.len(), 42, "{} charts", copies.len());
    }

    /// With `CS_DISC_GFDM` set: the GuitarFreaks & DrumMania disc lists its
    /// 74 songs' drum, guitar, open and bass charts as 6K and 4K.
    #[test]
    fn a_gfdm_disc_lists_its_charts() {
        let Ok(image) = std::env::var("CS_DISC_GFDM") else {
            return;
        };
        let copies = read_disc(&image);
        assert_eq!(copies.len(), 728);
        // The reader names the difficulties; the player does not guess them.
        assert!(copies
            .iter()
            .all(|c| c.meta.difficulty_names == beetle_core::DifficultyNames::Gfdm));
        let songs: std::collections::HashSet<_> = copies
            .iter()
            .map(|c| c.path.rsplit_once('/').unwrap().0)
            .collect();
        assert_eq!(songs.len(), 74);
        for c in &copies {
            let want = if c.path.ends_with(|d: char| d.is_ascii_digit()) && c.path.contains("/dm") {
                beetle_core::PlayMode::Keys6
            } else {
                beetle_core::PlayMode::Keys4
            };
            assert_eq!(c.meta.play_mode, want, "{}", c.path);
        }
    }

    #[test]
    fn first_intact_copy_in_placement_order_is_listed() {
        let kept = group(vec![
            copy(Kind::Folder, "D:/b", "x.bms", "D:/b/x.bms", 2),
            copy(Kind::Folder, "D:/a", "x.bms", "D:/a/x.bms", 1),
            copy(Kind::Folder, "D:/c", "x.bms", "D:/c/x.bms", 0),
        ]);
        assert_eq!(kept[0].file_path, "D:/c/x.bms");
    }

    #[test]
    fn folder_copy_beats_package_copy() {
        let kept = group(vec![
            copy(
                Kind::Package,
                "p@s",
                "x.bms",
                "packages/p/s/package.bmsp::x.bms",
                0,
            ),
            copy(Kind::Folder, "D:/a", "x.bms", "D:/a/x.bms", 0),
        ]);
        assert_eq!(kept[0].file_path, "D:/a/x.bms");
    }

    #[test]
    fn a_package_is_uninstalled_unless_its_id_is_active() {
        let files = vec![
            ("AIRSHAVER.bmsp".to_string(), Some("airshaver".to_string())),
            ("Kept.bmsp".to_string(), Some("kept".to_string())),
            ("broken.bmsp".to_string(), None),
            ("Other.bmsp".to_string(), Some("other".to_string())),
        ];
        let active = vec!["kept".to_string()];
        assert_eq!(
            uninstalled_files(&files, &active),
            vec![
                "AIRSHAVER.bmsp".to_string(),
                "Other.bmsp".to_string(),
                "broken.bmsp".to_string(),
            ]
        );
    }

    #[test]
    fn an_unreadable_package_counts_as_uninstalled_even_with_no_registry() {
        let files = vec![("broken.bmsp".to_string(), None)];
        assert_eq!(uninstalled_files(&files, &[]), vec!["broken.bmsp"]);
        assert!(uninstalled_files(&[], &[]).is_empty());
    }

    #[test]
    fn a_folder_without_packages_reports_nothing() {
        let dir = std::env::temp_dir().join(format!("beetle-nobmsp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.bme"), CHART).unwrap();
        let folders = vec![dir.to_string_lossy().into_owned()];
        assert!(uninstalled_packages(&folders, &dir.join("no-packages")).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn falls_back_to_the_first_copy_when_none_is_intact() {
        let kept = group(vec![
            copy(Kind::Folder, "D:/b", "x.bms", "D:/b/x.bms", 1),
            copy(Kind::Folder, "D:/a", "x.bms", "D:/a/x.bms", 3),
        ]);
        assert_eq!(kept[0].file_path, "D:/a/x.bms");
    }

    #[test]
    fn game_and_bpm_choose_the_same_copy() {
        let dir = std::env::temp_dir().join(format!("beetle-cross-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let one = dir.join("one");
        let two = dir.join("two");
        fs::create_dir_all(&one).unwrap();
        fs::create_dir_all(&two).unwrap();
        let chart = b"#TITLE Same\n#WAV01 kick.wav\n#00111:01\n";
        fs::write(one.join("a.bme"), chart).unwrap();
        fs::write(two.join("a.bme"), chart).unwrap();
        fs::write(two.join("kick.wav"), b"x").unwrap();
        let folders = vec![
            one.to_string_lossy().into_owned(),
            two.to_string_lossy().into_owned(),
        ];

        let game = scan_sources(&folders, None);
        let (index, _) = bms_package_manager::collection::build_index(&folders, &[]);
        let chart_id = game[0].id;
        let copies: Vec<&bms_package_manager::collection::Location> = index
            .locations
            .iter()
            .filter(|l| l.chart == chart_id)
            .collect();
        let loaded =
            bms_package_manager::collection::Index::load_index(&copies).expect("bpm picks a copy");
        let bpm_file = Path::new(&copies[loaded].source).join(&copies[loaded].path);
        assert_eq!(Path::new(&game[0].file_path), bpm_file);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_is_scanned_in_the_same_order_bpm_uses() {
        let dir = std::env::temp_dir().join(format!("beetle-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let one = dir.join("one");
        let two = dir.join("two");
        fs::create_dir_all(&one).unwrap();
        fs::create_dir_all(&two).unwrap();
        // Same bytes in both folders. Only `two` has the declared key sound.
        let chart = b"#TITLE Same\n#WAV01 kick.wav\n#00111:01\n";
        fs::write(one.join("a.bme"), chart).unwrap();
        fs::write(two.join("a.bme"), chart).unwrap();
        fs::write(two.join("kick.wav"), b"x").unwrap();

        let folders = vec![
            one.to_string_lossy().into_owned(),
            two.to_string_lossy().into_owned(),
        ];
        let songs = scan_sources(&folders, None);
        assert_eq!(songs.len(), 1);
        assert_eq!(Path::new(&songs[0].file_path), two.join("a.bme"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn adding_one_folder_matches_a_full_scan() {
        let nonce = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("beetle-add-folder-{nonce}"));
        let old = dir.join("old");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("a.bms"), CHART).unwrap();
        let folders = vec![dir.to_string_lossy().into_owned()];
        let (_, cache) = scan_sources_incremental(&folders, None, None);

        let new = dir.join("table").join("12");
        fs::create_dir_all(&new).unwrap();
        fs::write(
            new.join("b.bms"),
            b"#TITLE New
#WAV01 k.wav
#00111:01
",
        )
        .unwrap();
        fs::write(new.join("k.wav"), b"sound").unwrap();
        let (added, cache) =
            add_incremental(&folders, None, cache, Vec::new(), Some(&new)).unwrap();
        let (full, _) = scan_sources_incremental(&folders, None, None);
        assert_eq!(added.songs, full.songs);
        assert_eq!(added.groups, full.groups);
        assert_eq!(cache.copies.len(), 2);
        assert!(cache.copies.iter().all(|c| c.missing == Some(0)));
        // A folder outside the library cannot be added this way.
        assert!(add_incremental(
            &folders,
            None,
            cache,
            Vec::new(),
            Some(&std::env::temp_dir())
        )
        .is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn incremental_rescan_matches_a_full_scan_after_source_changes() {
        let nonce = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("beetle-incremental-{nonce}"));
        let one = dir.join("one");
        let two = dir.join("two");
        fs::create_dir_all(&one).unwrap();
        fs::create_dir_all(&two).unwrap();
        let shared = b"#TITLE Shared\n#WAV01 kick.wav\n#00111:01\n";
        fs::write(one.join("shared.bms"), shared).unwrap();
        fs::write(two.join("shared.bms"), shared).unwrap();
        fs::write(one.join("unique.bms"), CHART).unwrap();
        fs::write(two.join("kick.wav"), b"sound").unwrap();
        let folders: Vec<_> = [&one, &two]
            .into_iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();

        let (first, cache) = scan_sources_incremental(&folders, None, None);
        // A chart in both folders makes them one song, so the chart only
        // `one` has joins it.
        let group = |title: &str| {
            let song = first.songs.iter().find(|s| s.title == title).unwrap();
            first.groups[&song.id]
        };
        assert_eq!(group("Shared"), group("T"));
        let first = first.songs;
        assert_eq!(first, scan_sources(&folders, None));
        let persisted = parse_source_cache(&serialize_source_cache(&cache)).unwrap();
        assert_eq!(persisted, cache);
        assert_eq!(
            Path::new(
                &first
                    .iter()
                    .find(|song| song.title == "Shared")
                    .unwrap()
                    .file_path
            ),
            two.join("shared.bms")
        );

        fs::write(one.join("kick.wav"), b"sound").unwrap();
        fs::write(
            one.join("unique.bms"),
            b"#TITLE Updated\n#BPM 160\n#00111:01\n",
        )
        .unwrap();
        fs::write(
            one.join("added.bms"),
            b"#TITLE Added\n#BPM 170\n#00111:01\n",
        )
        .unwrap();
        let (updated, cache) = scan_sources_incremental(&folders, None, Some(persisted));
        let updated = updated.songs;
        assert_eq!(updated, scan_sources(&folders, None));
        assert_eq!(
            Path::new(
                &updated
                    .iter()
                    .find(|song| song.title == "Shared")
                    .unwrap()
                    .file_path
            ),
            one.join("shared.bms")
        );

        fs::remove_file(two.join("shared.bms")).unwrap();
        let (removed, _) = scan_sources_incremental(&folders, None, Some(cache));
        let removed = removed.songs;
        assert_eq!(removed, scan_sources(&folders, None));
        assert_eq!(removed.len(), 3);
        let _ = fs::remove_dir_all(&dir);
    }
}
