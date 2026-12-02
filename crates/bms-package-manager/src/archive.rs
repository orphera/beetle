//! Extraction of plain zip archives (for example, a zip of several BMS song folders),
//! and `PackSource`, what `bpm pack` and the GUI's pack dialog read songs from.

use crate::PackageManagerError;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::SeqCst))
}

/// Extracts every entry of the zip archive at `zip_path` under `dest_dir`.
///
/// Entries whose names would escape `dest_dir` (absolute paths, `..` components) are skipped.
/// Returns the number of regular files written.
pub fn extract_zip_archive<P: AsRef<Path>, Q: AsRef<Path>>(
    zip_path: P,
    dest_dir: Q,
) -> Result<usize, PackageManagerError> {
    extract_zip_archive_with_cancel(zip_path, dest_dir, None)
}

/// `extract_zip_archive`, stopping with `Cancelled` between entries once
/// `cancel` is set. What was written so far stays (the caller's temp folder).
pub fn extract_zip_archive_with_cancel<P: AsRef<Path>, Q: AsRef<Path>>(
    zip_path: P,
    dest_dir: Q,
    cancel: Option<&AtomicBool>,
) -> Result<usize, PackageManagerError> {
    let dest_dir = dest_dir.as_ref();
    let file = File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| PackageManagerError::InvalidPackage(format!("not a valid zip: {e}")))?;
    fs::create_dir_all(dest_dir)?;

    let mut written = 0;
    for index in 0..archive.len() {
        if cancelled(cancel) {
            return Err(PackageManagerError::Cancelled);
        }
        let mut entry = archive
            .by_index(index)
            .map_err(|e| PackageManagerError::InvalidPackage(format!("corrupt zip entry: {e}")))?;
        // `name()` decodes names without the UTF-8 flag as CP437, which turns
        // Korean and Japanese names from Windows-made zips into mojibake.
        // Decode the raw bytes the way chart text is decoded instead.
        let name = beetle_core::decode_bms_text(entry.name_raw());
        let Some(relative) = safe_relative_path(&name) else {
            continue;
        };
        let out_path = dest_dir.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = File::create(&out_path)?;
        io::copy(&mut entry, &mut out)?;
        written += 1;
    }
    Ok(written)
}

/// Extracts a zip or a 7z with the built-in readers, and a RAR with an
/// installed 7-Zip (see ADR-027). Returns the number of regular files written.
pub fn extract_archive<P: AsRef<Path>, Q: AsRef<Path>>(
    archive: P,
    dest_dir: Q,
) -> Result<usize, PackageManagerError> {
    extract_archive_with_cancel(archive, dest_dir, None)
}

/// `extract_archive` that stops with `Cancelled` once `cancel` is set: between
/// zip or 7z entries, or by ending the 7-Zip process.
pub fn extract_archive_with_cancel<P: AsRef<Path>, Q: AsRef<Path>>(
    archive: P,
    dest_dir: Q,
    cancel: Option<&AtomicBool>,
) -> Result<usize, PackageManagerError> {
    let archive = archive.as_ref();
    let dest_dir = dest_dir.as_ref();
    let ext = archive
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "zip" => extract_zip_archive_with_cancel(archive, dest_dir, cancel),
        "7z" => extract_seven_zip_archive(archive, dest_dir, cancel),
        "rar" => {
            let seven_zip = find_seven_zip().ok_or_else(|| {
                PackageManagerError::InvalidPackage(format!(
                    "'{}' needs 7-Zip. Install it, or extract the archive yourself and pass the folder.",
                    archive.display()
                ))
            })?;
            extract_with_seven_zip(&seven_zip, archive, dest_dir, cancel)
        }
        _ => Err(PackageManagerError::InvalidPackage(format!(
            "unsupported archive type: '{}'",
            archive.display()
        ))),
    }
}

/// Extracts every entry of the 7z archive at `archive` under `dest_dir`
/// (LZMA, LZMA2, BCJ and Delta; what BMS archives use, for example the ones
/// Ginger Rush serves, N1a). Entries whose names would escape `dest_dir` are
/// skipped. Returns the number of regular files written.
pub fn extract_seven_zip_archive(
    archive: &Path,
    dest_dir: &Path,
    cancel: Option<&AtomicBool>,
) -> Result<usize, PackageManagerError> {
    let invalid = |e: sevenz_rust2::Error| {
        PackageManagerError::InvalidPackage(format!("'{}': {e}", archive.display()))
    };
    let mut reader = sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty())
        .map_err(invalid)?;
    fs::create_dir_all(dest_dir)?;
    let mut written = 0;
    let mut failed: Option<PackageManagerError> = None;
    let walked = reader.for_each_entries(|entry, data| {
        if cancelled(cancel) {
            failed = Some(PackageManagerError::Cancelled);
            return Ok(false);
        }
        let Some(relative) = safe_relative_path(entry.name()) else {
            return Ok(true);
        };
        let out_path = dest_dir.join(relative);
        let result = (|| -> io::Result<()> {
            if entry.is_directory() {
                return fs::create_dir_all(&out_path);
            }
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            io::copy(data, &mut File::create(&out_path)?)?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                written += usize::from(!entry.is_directory());
                Ok(true)
            }
            Err(e) => {
                failed = Some(e.into());
                Ok(false)
            }
        }
    });
    if let Some(e) = failed {
        return Err(e);
    }
    walked.map_err(invalid)?;
    Ok(written)
}

/// The 7-Zip command line tool, found on `PATH` or in the default install folders.
pub fn find_seven_zip() -> Option<PathBuf> {
    let on_path = std::process::Command::new("7z")
        .arg("i")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if on_path {
        return Some(PathBuf::from("7z"));
    }
    [
        r"C:\Program Files\7-Zip\7z.exe",
        r"C:\Program Files (x86)\7-Zip\7z.exe",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|path| path.is_file())
}

/// Runs 7-Zip to extract `archive` into `dest_dir`, then checks that every
/// extracted file is inside `dest_dir`.
fn extract_with_seven_zip(
    seven_zip: &Path,
    archive: &Path,
    dest_dir: &Path,
    cancel: Option<&AtomicBool>,
) -> Result<usize, PackageManagerError> {
    fs::create_dir_all(dest_dir)?;
    let mut child = std::process::Command::new(seven_zip)
        .arg("x")
        .arg("-y")
        .arg(format!("-o{}", dest_dir.display()))
        .arg(archive)
        .stdout(std::process::Stdio::null())
        .spawn()?;
    // Wait for 7-Zip, ending it if the user cancels meanwhile.
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if cancelled(cancel) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(PackageManagerError::Cancelled);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    if !status.success() {
        return Err(PackageManagerError::InvalidPackage(format!(
            "7-Zip could not extract '{}' (exit {status})",
            archive.display()
        )));
    }
    let root = fs::canonicalize(dest_dir)?;
    let mut count = 0;
    let mut pending = vec![root.clone()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir)?.flatten() {
            let path = fs::canonicalize(entry.path())?;
            if !path.starts_with(&root) {
                return Err(PackageManagerError::InvalidPackage(format!(
                    "7-Zip wrote outside the folder: '{}'",
                    path.display()
                )));
            }
            if path.is_dir() {
                pending.push(path);
            } else {
                count += 1;
            }
        }
    }
    Ok(count)
}

/// Turns an archive entry name into a path under the destination, or `None`
/// if it would escape it (absolute, drive-prefixed, or containing `..`).
pub(crate) fn safe_relative_path(name: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => return None,
            _ if part.contains(':') => return None,
            _ => path.push(part),
        }
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn test_safe_relative_path_rejects_escapes() {
        assert_eq!(
            safe_relative_path("song/main.bms"),
            Some(PathBuf::from("song").join("main.bms"))
        );
        assert_eq!(safe_relative_path("../x.bms"), None);
        assert_eq!(safe_relative_path("a/../../x.bms"), None);
        assert_eq!(safe_relative_path("C:/evil.bms"), None);
        assert_eq!(
            safe_relative_path("/abs.bms"),
            Some(PathBuf::from("abs.bms"))
        );
    }

    #[test]
    fn test_extract_skips_entries_escaping_destination() {
        let root = std::env::temp_dir().join(format!(
            "bpm_archive_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("pack.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = SimpleFileOptions::default();
            zip.start_file("song/main.bms", opts).unwrap();
            zip.write_all(b"#TITLE Song\n").unwrap();
            zip.start_file("../escape.bms", opts).unwrap();
            zip.write_all(b"#TITLE Escape\n").unwrap();
            zip.finish().unwrap();
        }

        let dest = root.join("out");
        let written = extract_zip_archive(&zip_path, &dest).unwrap();

        assert_eq!(written, 1);
        assert!(dest.join("song").join("main.bms").exists());
        assert!(!root.join("escape.bms").exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// Builds a one-entry stored zip whose name is raw bytes with the UTF-8
    /// flag cleared, the way older Windows tools wrote Korean/Japanese names.
    #[cfg(target_os = "windows")]
    fn legacy_zip(name: &[u8], content: &[u8]) -> Vec<u8> {
        fn crc32(data: &[u8]) -> u32 {
            let mut crc = 0xFFFF_FFFFu32;
            for &b in data {
                crc ^= b as u32;
                for _ in 0..8 {
                    crc = if crc & 1 != 0 {
                        (crc >> 1) ^ 0xEDB8_8320
                    } else {
                        crc >> 1
                    };
                }
            }
            !crc
        }
        let crc = crc32(content);
        let mut out = Vec::new();
        let push16 = |out: &mut Vec<u8>, v: u16| out.extend_from_slice(&v.to_le_bytes());
        // Local file header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        push16(&mut out, 20);
        push16(&mut out, 0); // flags: no UTF-8
        push16(&mut out, 0); // stored
        push16(&mut out, 0);
        push16(&mut out, 0);
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        push16(&mut out, name.len() as u16);
        push16(&mut out, 0);
        out.extend_from_slice(name);
        out.extend_from_slice(content);
        let cd_offset = out.len() as u32;
        // Central directory entry
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        push16(&mut out, 20);
        push16(&mut out, 20);
        push16(&mut out, 0);
        push16(&mut out, 0);
        push16(&mut out, 0);
        push16(&mut out, 0);
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        push16(&mut out, name.len() as u16);
        push16(&mut out, 0);
        push16(&mut out, 0);
        push16(&mut out, 0);
        push16(&mut out, 0);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(name);
        let cd_size = out.len() as u32 - cd_offset;
        // End of central directory
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        push16(&mut out, 0);
        push16(&mut out, 0);
        push16(&mut out, 1);
        push16(&mut out, 1);
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        push16(&mut out, 0);
        out
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_extract_decodes_legacy_korean_entry_names() {
        // "가나/main.bms" with the Korean part in CP949 (EUC-KR) bytes.
        let name: &[u8] = &[
            0xB0, 0xA1, 0xB3, 0xAA, b'/', b'm', b'a', b'i', b'n', b'.', b'b', b'm', b's',
        ];
        let root = std::env::temp_dir().join(format!(
            "bpm_legacy_zip_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("legacy.zip");
        fs::write(&zip_path, legacy_zip(name, b"#TITLE x\n")).unwrap();

        let dest = root.join("out");
        let written = extract_zip_archive(&zip_path, &dest).unwrap();

        assert_eq!(written, 1);
        assert!(dest.join("가나").join("main.bms").exists());
        let _ = fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod archive_dispatch_tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bpm_archive_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unknown_archive_types_are_refused() {
        let root = scratch("unknown");
        let file = root.join("pack.lzh");
        fs::write(&file, b"x").unwrap();
        assert!(extract_archive(&file, root.join("out")).is_err());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_zip_is_extracted_without_seven_zip() {
        let root = scratch("zip");
        let zip_path = root.join("pack.zip");
        {
            use std::io::Write;
            use zip::write::SimpleFileOptions;
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            zip.start_file("song/main.bms", SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"#TITLE Song\n").unwrap();
            zip.finish().unwrap();
        }
        let written = extract_archive(&zip_path, root.join("out")).unwrap();
        assert_eq!(written, 1);
        assert!(root.join("out/song/main.bms").is_file());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_seven_zip_archive_is_extracted_without_seven_zip() {
        // `song/main.bms` and `song/이름.txt`, LZMA2, made by 7-Zip.
        let root = scratch("builtin7z");
        fs::create_dir_all(&root).unwrap();
        let archive = root.join("song.7z");
        fs::write(&archive, include_bytes!("../tests/data/song.7z")).unwrap();
        let written = extract_archive(&archive, root.join("out")).unwrap();
        assert_eq!(written, 2);
        assert_eq!(
            fs::read(root.join("out/song/main.bms")).unwrap(),
            b"#TITLE Song
"
        );
        assert_eq!(
            fs::read_to_string(root.join("out/song/이름.txt")).unwrap(),
            "한국어 日本語"
        );
        let stop = AtomicBool::new(true);
        assert!(matches!(
            extract_archive_with_cancel(&archive, root.join("stopped"), Some(&stop)),
            Err(PackageManagerError::Cancelled)
        ));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_seven_zip_archive_is_extracted_made_by_seven_zip() {
        let Some(seven_zip) = find_seven_zip() else {
            return; // 7-Zip is optional; nothing to check on a machine without it.
        };
        let root = scratch("seven");
        let source = root.join("src");
        fs::create_dir_all(source.join("song")).unwrap();
        fs::write(source.join("song/main.bms"), b"#TITLE Song\n").unwrap();
        let archive = root.join("pack.7z");
        let made = std::process::Command::new(&seven_zip)
            .arg("a")
            .arg(&archive)
            .arg(source.join("song"))
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(made.success());
        let written = extract_archive(&archive, root.join("out")).unwrap();
        assert_eq!(written, 1);
        fs::remove_dir_all(&root).ok();
    }
}

/// Whether `path` names an archive `extract_archive` takes (zip, rar, 7z).
pub fn is_archive_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["zip", "rar", "7z"]
            .iter()
            .any(|x| e.eq_ignore_ascii_case(x))
    })
}

/// What packing reads songs from: a folder as it is, a zip read in place
/// (nothing unpacked), or a rar / 7z unpacked into a temp folder of its own,
/// which goes away with this value.
pub struct PackSource {
    input: PathBuf,
    kind: SourceKind,
}

enum SourceKind {
    Folder,
    Zip(crate::song_tree::ZipTree),
    Unpacked(PathBuf),
}

/// One song of a `PackSource`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackSong {
    /// The package name: the song folder's name, or the archive's name when
    /// the charts sit at the archive's top level.
    pub name: String,
    place: SongPlace,
}

impl PackSong {
    /// The song's folder on disk, when it has one (not for a song read from a zip).
    pub fn folder(&self) -> Option<&Path> {
        match &self.place {
            SongPlace::Dir(dir) => Some(dir),
            SongPlace::Zip(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SongPlace {
    Dir(PathBuf),
    /// A folder inside the zip ("" for its top level).
    Zip(String),
}

impl PackSource {
    /// Opens `input`: a folder, a zip, or a rar / 7z (unpacked now).
    pub fn open<P: AsRef<Path>>(input: P) -> Result<Self, PackageManagerError> {
        Self::open_with_cancel(input, None)
    }

    /// `open`, with unpacking stopped (`Cancelled`) once `cancel` is set.
    pub fn open_with_cancel<P: AsRef<Path>>(
        input: P,
        cancel: Option<&AtomicBool>,
    ) -> Result<Self, PackageManagerError> {
        let input = input.as_ref().to_path_buf();
        if !(input.is_file() && is_archive_path(&input)) {
            return Ok(Self {
                input,
                kind: SourceKind::Folder,
            });
        }
        let is_zip = input
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        if is_zip {
            let tree = crate::song_tree::ZipTree::open(&input)?;
            return Ok(Self {
                input,
                kind: SourceKind::Zip(tree),
            });
        }
        use std::sync::atomic::AtomicUsize;
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "bpm-pack-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let source = Self {
            input: input.clone(),
            kind: SourceKind::Unpacked(root.clone()),
        };
        // On an error or a cancel, `source` drops and removes the folder.
        extract_archive_with_cancel(&input, &root, cancel)?;
        Ok(source)
    }

    /// Whether the input was an archive.
    pub fn is_archive(&self) -> bool {
        !matches!(self.kind, SourceKind::Folder)
    }

    fn archive_name(&self) -> String {
        self.input
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("package")
            .to_string()
    }

    /// The songs to pack, in folder order.
    pub fn songs(&self) -> Vec<PackSong> {
        let dir_songs = |root: &Path, top_name: String| -> Vec<PackSong> {
            crate::find_bms_song_roots(root)
                .into_iter()
                .map(|dir| PackSong {
                    name: if dir == root {
                        top_name.clone()
                    } else {
                        dir.file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("package")
                            .to_string()
                    },
                    place: SongPlace::Dir(dir),
                })
                .collect()
        };
        match &self.kind {
            SourceKind::Folder => {
                let name = self
                    .input
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("package")
                    .to_string();
                dir_songs(&self.input, name)
            }
            SourceKind::Unpacked(root) => dir_songs(root, self.archive_name()),
            SourceKind::Zip(tree) => tree
                .song_dirs()
                .into_iter()
                .map(|dir| PackSong {
                    name: if dir.is_empty() {
                        self.archive_name()
                    } else {
                        dir.rsplit('/').next().unwrap_or(&dir).to_string()
                    },
                    place: SongPlace::Zip(dir),
                })
                .collect(),
        }
    }

    /// Packs `song` (one of `songs()`) with `options`.
    pub fn pack<F>(
        &self,
        song: &PackSong,
        options: crate::PackOptions,
        cancel: Option<&AtomicBool>,
        on_progress: F,
    ) -> Result<crate::PackOutput, PackageManagerError>
    where
        F: FnMut(&str, usize, usize, &str),
    {
        match (&song.place, &self.kind) {
            (SongPlace::Zip(dir), SourceKind::Zip(tree)) => crate::pack_song_with_progress(
                &tree.song(dir, &song.name),
                None,
                options,
                cancel,
                on_progress,
            ),
            (SongPlace::Dir(dir), _) => crate::pack_song_with_progress(
                &crate::song_tree::DirSong::new(dir),
                None,
                options,
                cancel,
                on_progress,
            ),
            _ => Err(PackageManagerError::InvalidPackage(
                "the song is not from this source".into(),
            )),
        }
    }

    /// Where the packages go by default: next to an archive; for a folder,
    /// next to it when it is one song and inside it when it holds several.
    pub fn out_dir(&self, songs: &[PackSong]) -> PathBuf {
        let beside = || {
            self.input
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
        };
        let folder_is_the_song = matches!(
            songs,
            [one] if one.place == SongPlace::Dir(self.input.clone())
        );
        if self.is_archive() || folder_is_the_song {
            beside()
        } else {
            self.input.clone()
        }
    }
}

impl Drop for PackSource {
    fn drop(&mut self) {
        if let SourceKind::Unpacked(root) = &self.kind {
            let _ = fs::remove_dir_all(root);
        }
    }
}

#[cfg(test)]
mod cancel_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_set_cancel_flag_stops_unpacking_and_leaves_no_folder() {
        let dir = std::env::temp_dir().join(format!("bpm-cancel-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("song.zip");
        let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        zip.start_file("a.bms", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"#TITLE A").unwrap();
        zip.finish().unwrap();

        let cancel = AtomicBool::new(true);
        let out = dir.join("out");
        assert!(matches!(
            extract_archive_with_cancel(&zip_path, &out, Some(&cancel)),
            Err(PackageManagerError::Cancelled)
        ));
        let left: Vec<_> = fs::read_dir(std::env::temp_dir())
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(&format!("bpm-pack-{}-", std::process::id()))
            })
            .collect();
        assert!(left.is_empty(), "a cancelled open removes its folder");
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod pack_source_tests {
    use super::*;
    use std::io::Write;

    fn zip_with(path: &Path, files: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, data) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    fn wav() -> Vec<u8> {
        let mut c = std::io::Cursor::new(Vec::new());
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::new(&mut c, spec).unwrap();
        for s in [0i16, 1000, -1000, 500] {
            w.write_sample(s).unwrap();
        }
        w.finalize().unwrap();
        c.into_inner()
    }

    #[test]
    fn a_zip_packs_the_same_bytes_as_its_unpacked_folder() {
        let dir = std::env::temp_dir().join(format!("bpm-packsrc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let chart: &[u8] = b"#TITLE Song\n#ARTIST A\n#WAV01 kick.wav\n#00111:01\n";
        let kick = wav();
        let files: Vec<(&str, &[u8])> = vec![
            ("Pack/One/a.bms", chart),
            ("Pack/One/kick.wav", &kick),
            ("Pack/Two/b.bms", chart),
            ("Pack/Two/kick.wav", &kick),
        ];
        let zip_path = dir.join("Two Songs.zip");
        zip_with(&zip_path, &files);
        for (name, data) in &files {
            let path = dir.join("unpacked").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }

        let zip = PackSource::open(&zip_path).unwrap();
        let folder = PackSource::open(dir.join("unpacked")).unwrap();
        assert!(zip.is_archive() && !folder.is_archive());
        let (zs, fs_) = (zip.songs(), folder.songs());
        let names: Vec<&str> = zs.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["One", "Two"]);
        assert_eq!(zip.out_dir(&zs), dir);
        for profile in [crate::PackProfile::Classic, crate::PackProfile::Turbo] {
            let options = crate::PackOptions::new(profile, crate::BgaPackMode::Embed);
            for (z, f) in zs.iter().zip(&fs_) {
                let a = zip.pack(z, options, None, |_, _, _, _| {}).unwrap();
                let b = folder.pack(f, options, None, |_, _, _, _| {}).unwrap();
                assert_eq!(a.base_package, b.base_package, "{profile:?} {}", z.name);
            }
        }

        // Charts at the top level take the archive's name.
        let top = dir.join("Top Level.zip");
        zip_with(&top, &[("a.bms", chart), ("kick.wav", &kick)]);
        let source = PackSource::open(&top).unwrap();
        let songs = source.songs();
        assert_eq!(songs.len(), 1);
        assert_eq!(songs[0].name, "Top Level");
        let _ = fs::remove_dir_all(&dir);
    }
}
