//! Reading and writing `library.dat`, the list of legacy BMS folders the
//! player scans in place, and of the other sources its reader plugins read
//! (any entry that is not a folder: a file such as a disc image, or a
//! drive; shared by `bpm library` and `bpm-gui`).

use beetle_core::LibraryPaths;
use std::fs;
use std::path::PathBuf;

/// `library.dat` in the working directory, or `$BEETLE_LIBRARY_FILE`. The
/// player reads the same file.
pub fn library_file() -> PathBuf {
    std::env::var("BEETLE_LIBRARY_FILE")
        .map_or_else(|_| PathBuf::from("library.dat"), PathBuf::from)
}

pub fn load_library() -> LibraryPaths {
    LibraryPaths::parse(&fs::read_to_string(library_file()).unwrap_or_default())
}

pub fn save_library(list: &LibraryPaths) -> std::io::Result<()> {
    beetle_core::write_atomic(library_file(), list.serialize())
}

/// The letters of the CD/DVD drives on this machine, in order.
#[cfg(windows)]
pub fn optical_drives() -> Vec<char> {
    const DRIVE_CDROM: u32 = 5;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    // SAFETY: GetLogicalDrives takes no arguments.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| (b'A' + i) as char)
        .filter(|&letter| {
            let root: Vec<u16> = format!("{letter}:\\").encode_utf16().chain([0]).collect();
            // SAFETY: `root` is a NUL-terminated UTF-16 string that outlives the call.
            unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_CDROM }
        })
        .collect()
}

#[cfg(not(windows))]
pub fn optical_drives() -> Vec<char> {
    Vec::new()
}

/// The drive letter a path names when it is a bare drive (`E:`, `E:\`, `E:/`).
pub fn as_drive_letter(path: &str) -> Option<char> {
    let mut chars = path.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some(':') && matches!(chars.as_str(), "" | "\\" | "/"))
        .then(|| letter.to_ascii_uppercase())
}

/// Whether a `library.dat` entry is a source a reader plugin reads (a drive,
/// or anything that is not a folder) rather than a BMS folder.
pub fn is_source_entry(entry: &str) -> bool {
    as_drive_letter(entry).is_some() || !std::path::Path::new(entry).is_dir()
}

/// Absolute form of an existing folder, as the collection stores it (`beetle_core::display_path`).
pub fn absolute_dir(path: &str) -> Result<String, String> {
    let p = fs::canonicalize(path).map_err(|e| format!("'{path}': {e}"))?;
    if !p.is_dir() {
        return Err(format!("'{path}' is not a folder"));
    }
    Ok(beetle_core::display_path(&p.to_string_lossy()).to_string())
}

/// What `library.dat` stores for `path`: a drive as `E:`, a file (a disc
/// image) or a folder as its absolute path. A drive need not hold a disc yet.
pub fn library_entry(path: &str) -> Result<String, String> {
    if let Some(letter) = as_drive_letter(path) {
        return Ok(format!("{letter}:"));
    }
    let p = fs::canonicalize(path).map_err(|e| format!("'{path}': {e}"))?;
    if p.is_file() {
        return Ok(beetle_core::display_path(&p.to_string_lossy()).to_string());
    }
    absolute_dir(path)
}

/// Whether a `library.dat` entry is there to read: a folder, a file, or a
/// drive (with or without a disc in it).
pub fn entry_present(entry: &str) -> bool {
    as_drive_letter(entry).is_some() || std::path::Path::new(entry).exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_is_stored_by_its_letter() {
        assert_eq!(library_entry("e:\\").unwrap(), "E:");
        assert_eq!(library_entry("E:").unwrap(), "E:");
    }

    #[test]
    fn a_disc_image_counts_as_present() {
        let dir = std::env::temp_dir().join("bpm-entry-present");
        fs::create_dir_all(&dir).unwrap();
        let iso = dir.join("game.iso");
        fs::write(&iso, b"").unwrap();
        assert!(entry_present(&iso.to_string_lossy()));
        assert!(!entry_present(&dir.join("gone.iso").to_string_lossy()));
        assert!(entry_present(&dir.to_string_lossy()));
        assert!(entry_present("E:"));
    }

    #[test]
    fn only_a_bare_drive_is_a_drive_letter() {
        assert_eq!(as_drive_letter("e:"), Some('E'));
        assert_eq!(as_drive_letter("E:\\"), Some('E'));
        assert_eq!(as_drive_letter("E:/"), Some('E'));
        assert_eq!(as_drive_letter("E:/x.iso"), None);
        assert_eq!(as_drive_letter("x.iso"), None);
    }

    #[test]
    fn a_missing_disc_image_is_refused() {
        assert!(library_entry("no-such-disc.iso").is_err());
    }
}
