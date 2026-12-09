//! Writes the copy model built into the crate (`src/copy_model.bin`) from a
//! copy library's text: `copy_export <library.txt> [min charts] [min steps]`
//! (3 and 5 by default; `copy::export_model`).

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(path) = args.get(1) else {
        eprintln!("usage: copy_export <library.txt> [min charts] [min steps]");
        std::process::exit(2);
    };
    let arg = |i: usize, or: u32| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(or);
    let text = std::fs::read_to_string(path).expect("read the library");
    let model = chart_arrange::copy::export_model(&text, arg(2, 3), arg(3, 5));
    let out = concat!(env!("CARGO_MANIFEST_DIR"), "/src/copy_model.bin");
    std::fs::write(out, &model).expect("write the model");
    println!("{out}: {} bytes", model.len());
}
