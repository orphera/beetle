//! Deflates the embedded fonts into `OUT_DIR`; `text::kr_bytes` and
//! `text::jp_bytes` inflate them on first use.

use std::path::Path;

fn main() {
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    for (src, name) in [
        (
            "assets/fonts/NotoSansKR-Common-Subset.ttf",
            "kr.ttf.deflate",
        ),
        ("assets/fonts/NotoSansJP-Subset.ttf", "jp.ttf.deflate"),
    ] {
        println!("cargo:rerun-if-changed={src}");
        let data = std::fs::read(src).expect("font file");
        let packed = miniz_oxide::deflate::compress_to_vec(&data, 10);
        std::fs::write(Path::new(&out).join(name), packed).expect("write deflated font");
    }
}
