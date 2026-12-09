//! The song source readers (`source_api::SourceReader`): plugin DLLs named
//! `beetle_*.dll` (`source_api::plugin`; the game disc reader is
//! `beetle_disc.dll`), loaded the first time one is wanted. A library entry
//! that is not a BMS folder goes to the first reader that claims it; with no
//! reader for it, it lists nothing.
//!
//! A plugin that arranges charts itself (GFDM) carries its own copy of
//! `chart-arrange`; one built before the last change to it says so with
//! another `arrange_stamp`, and the menus show a toast (`take_stale_plugin`),
//! as they do for a plugin of another ABI version.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use source_api::plugin::{LoadError, Plugin};
use source_api::SourceReader;

/// The reader that claims `target` (a library entry: a file or a drive).
pub fn reader_for(target: &str) -> Option<&'static dyn SourceReader> {
    readers()
        .iter()
        .map(|p| p as &'static dyn SourceReader)
        .find(|r| r.claims(target))
}

/// Every reader plugin found, each once by file name.
fn readers() -> &'static [&'static Plugin] {
    static READERS: OnceLock<Vec<&'static Plugin>> = OnceLock::new();
    READERS.get_or_init(load)
}

/// The folders searched, in order: `BEETLE_PLUGIN_DIR`, `plugins` beside the
/// player, the player's own folder, and one folder up (a test binary sits in
/// `target/<profile>/deps`, the plugins it was built with in `target/<profile>`).
fn folders() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dir) = std::env::var_os("BEETLE_PLUGIN_DIR") {
        out.push(PathBuf::from(dir));
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(PathBuf::from))
    {
        out.push(dir.join("plugins"));
        if let Some(up) = dir.parent() {
            out.push(dir.clone());
            out.push(up.to_path_buf());
        } else {
            out.push(dir);
        }
    }
    out
}

/// Whether `path` is named as a reader plugin (`beetle_<name>.dll`). Only
/// those are loaded: loading a DLL runs its code.
fn is_plugin(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    name.starts_with("beetle_") && name.ends_with(".dll")
}

/// The file name of a plugin built with other arranging code or another
/// ABI version, until the menus show it.
static STALE: Mutex<Option<String>> = Mutex::new(None);

/// A plugin built from other player code (arranging or ABI), once: its
/// file name.
pub fn take_stale_plugin() -> Option<String> {
    STALE.lock().ok()?.take()
}

/// Whether a plugin reporting `stamp` was built with other arranging code
/// than the player's. One that does not arrange (`None`) is not.
fn is_stale(stamp: Option<u64>) -> bool {
    stamp.is_some_and(|s| s != chart_arrange::SOURCE_STAMP)
}

fn mark_stale(path: &Path) {
    let file = path.file_name().map(|n| n.to_string_lossy().into_owned());
    if let Ok(mut stale) = STALE.lock() {
        *stale = file;
    }
}

fn load() -> Vec<&'static Plugin> {
    let mut names = Vec::new();
    let mut out = Vec::new();
    for folder in folders() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && is_plugin(p))
            .collect();
        paths.sort();
        for path in paths {
            let name = path.file_name().map(|n| n.to_ascii_lowercase());
            if names.contains(&name) {
                continue;
            }
            match Plugin::load(&path) {
                Ok(plugin) => {
                    names.push(name);
                    let plugin: &'static Plugin = Box::leak(Box::new(plugin));
                    let stamp = SourceReader::arrange_stamp(&plugin);
                    if is_stale(stamp) {
                        println!(
                            "[sources] {}: built with other chart-arrange code ({:x?}, player {:x}); rebuild it",
                            path.display(),
                            stamp,
                            chart_arrange::SOURCE_STAMP
                        );
                        mark_stale(&path);
                    }
                    out.push(plugin);
                }
                Err(e) => {
                    println!("[sources] {}: not used ({e:?})", path.display());
                    // Another ABI: built from older (or newer) player code.
                    if matches!(e, LoadError::Version(_)) {
                        mark_stale(&path);
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_beetle_dlls_are_plugins() {
        assert!(is_plugin(Path::new("x/beetle_disc.dll")));
        assert!(is_plugin(Path::new("x/Beetle_Other.DLL")));
        assert!(!is_plugin(Path::new("x/d3dcompiler_47.dll")));
        assert!(!is_plugin(Path::new("x/beetle_disc.pdb")));
    }

    #[test]
    fn a_plugin_with_other_arranging_code_is_stale() {
        assert!(!is_stale(None), "a plugin that does not arrange");
        assert!(!is_stale(Some(chart_arrange::SOURCE_STAMP)));
        assert!(is_stale(Some(chart_arrange::SOURCE_STAMP ^ 1)));
    }
}
