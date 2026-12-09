//! Stamps the crate with a hash of its sources and models (`SOURCE_STAMP`), so the
//! player can tell when a reader plugin was built from other arranging code
//! than its own (a plugin arranges GFDM charts itself).

use std::path::{Path, PathBuf};

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs" || e == "bin") {
            out.push(path);
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src");
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let src = root.join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    files.sort();
    // FNV-1a over each file's path under `src` and its text (line ends
    // dropped, so a checkout's line ending does not change the stamp).
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for file in &files {
        let name = file.strip_prefix(&src).unwrap_or(file);
        eat(name.to_string_lossy().replace('\\', "/").as_bytes());
        eat(&[0]);
        let text = std::fs::read(file).unwrap_or_default();
        let text: Vec<u8> = text.into_iter().filter(|&b| b != b'\r').collect();
        eat(&text);
        eat(&[0]);
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("stamp.rs");
    std::fs::write(out, format!("{hash:#018x}")).unwrap();
}
