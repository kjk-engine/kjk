//! Embeds every file of level additions that kjk ships
//! (`data/areas/<game>/<module>.toml`, `src/shipped.rs`) in the build, so
//! every machine on the same commit plays the same levels.

use std::path::Path;

fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it");
    let root = Path::new(&manifest).join("../../data/areas");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = Vec::new();
    if let Ok(games) = std::fs::read_dir(&root) {
        for game in games.flatten() {
            let path = game.path();
            println!("cargo:rerun-if-changed={}", path.display());
            let Ok(entries) = std::fs::read_dir(&path) else {
                continue;
            };
            for entry in entries.flatten() {
                let file = entry.path();
                if file.extension().is_some_and(|e| e == "toml") {
                    println!("cargo:rerun-if-changed={}", file.display());
                    let game = game.file_name().to_string_lossy().to_ascii_lowercase();
                    let module = file
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_ascii_lowercase())
                        .unwrap_or_else(String::new);
                    files.push((game, module, file));
                }
            }
        }
    }
    files.sort();
    let mut out = String::from("pub(crate) const FILES: &[(&str, &str, &str)] = &[\n");
    for (game, module, path) in &files {
        out.push_str(&format!(
            "    ({game:?}, {module:?}, include_str!({:?})),\n",
            path.display().to_string()
        ));
    }
    out.push_str("];\n");
    let target = Path::new(&std::env::var("OUT_DIR").expect("cargo sets it")).join("areas.rs");
    std::fs::write(target, out).expect("OUT_DIR is writable");
}
