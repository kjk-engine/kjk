//! Writes the names of the screen modules (`screen_modules.rs`), which every
//! story file of the UI catalogue must match (`catalogue::check`). Design
//! tokens (`data/ui/tokens.json`) are parsed at runtime by `ui::tokens::UiTokens`.

use std::path::Path;

fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it");
    let out = std::env::var("OUT_DIR").expect("cargo sets it");
    let screens = Path::new(&manifest).join("src/screens");
    println!("cargo:rerun-if-changed={}", screens.display());
    println!(
        "cargo:rerun-if-changed={}",
        Path::new(&manifest)
            .join("../../data/ui/tokens.json")
            .display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        Path::new(&manifest).join("../../data/ui/layouts").display()
    );
    std::fs::write(Path::new(&out).join("screen_modules.rs"), modules(&screens))
        .expect("OUT_DIR writes");
}

fn modules(screens: &Path) -> String {
    let mut names: Vec<String> = std::fs::read_dir(screens)
        .expect("src/screens reads")
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            // A module in a folder of its own has its mod.rs there.
            if entry.path().join("mod.rs").is_file() {
                return Some(name);
            }
            name.strip_suffix(".rs")
                .filter(|module| *module != "mod")
                .map(str::to_string)
        })
        .collect();
    names.sort();
    format!(
        "/// The modules of `screens`, which every story file must match.\npub const SCREEN_MODULES: [&str; {}] = {names:?};\n",
        names.len()
    )
}
