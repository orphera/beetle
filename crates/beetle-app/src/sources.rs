//! The song source readers (`source_api::SourceReader`): plugin DLLs named
//! `beetle_*.dll` (`source_api::plugin`; the game disc reader is
//! `beetle_disc.dll`), loaded the first time one is wanted. A library entry
//! that is not a BMS folder goes to the first reader that claims it; with no
//! reader for it, it lists nothing.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use source_api::plugin::Plugin;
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
                    out.push(&*Box::leak(Box::new(plugin)));
                }
                Err(e) => println!("[sources] {}: not used ({e:?})", path.display()),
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
}
