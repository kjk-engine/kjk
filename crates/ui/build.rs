//! Writes the palettes' colours and the catalogue's from `data/ui/tokens.json`, the one source
//! of the design tokens (docs/UI-LAYOUTS.md, "Design tokens"), the tokens of kjk's own types
//! (`token_types`), and the names of the screen modules, which every story file of the
//! catalogue must match (`catalogue::check`).

use std::fmt::Write;
use std::path::Path;

#[path = "src/token_types.rs"]
mod token_types;

/// Each palette of the code: its token, and the constant written for it.
const PALETTES: [(&str, &str); 4] = [
    ("k1", "K1"),
    ("tsl", "TSL"),
    ("tsl-layout", "TSL_LAYOUT"),
    ("tsl-engine", "TSL_ENGINE"),
];

fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it");
    let out = std::env::var("OUT_DIR").expect("cargo sets it");
    let tokens = Path::new(&manifest).join("../../data/ui/tokens.json");
    let screens = Path::new(&manifest).join("src/screens");
    println!("cargo:rerun-if-changed={}", tokens.display());
    println!("cargo:rerun-if-changed={}", screens.display());
    println!("cargo:rerun-if-changed=src/token_types.rs");
    std::fs::write(Path::new(&out).join("tokens.rs"), palettes(&tokens)).expect("OUT_DIR writes");
    std::fs::write(Path::new(&out).join("own_tokens.rs"), own_types(&tokens))
        .expect("OUT_DIR writes");
    std::fs::write(Path::new(&out).join("screen_modules.rs"), modules(&screens))
        .expect("OUT_DIR writes");
}

fn palettes(tokens: &Path) -> String {
    let text = std::fs::read_to_string(tokens).expect("data/ui/tokens.json reads");
    let tokens: serde_json::Value = serde_json::from_str(&text).expect("tokens.json is JSON");
    // A colour is written as the file writes it, so the constant is the
    // f32 nearest the file's decimal, such as `0.639216`.
    let colour = |path: &str| -> String {
        let mut at = &tokens["color"];
        for part in path.split('.') {
            at = &at[part];
        }
        let components = at["$value"]["components"]
            .as_array()
            .unwrap_or_else(|| panic!("tokens.json has no colour {path}"));
        let components: Vec<String> = (components.iter())
            .map(|component| {
                let component = component
                    .as_f64()
                    .unwrap_or_else(|| panic!("{path}: a component is not a number"));
                format!("{component:?}")
            })
            .collect();
        assert_eq!(components.len(), 3, "{path}: not three components");
        format!("[{}]", components.join(", "))
    };
    let mut rust = String::new();
    for (token, name) in PALETTES {
        let _ = writeln!(
            rust,
            "pub const {name}: Palette = Palette {{ base: {}, hilight: {}, disabled: {}, panel: {} }};",
            colour(&format!("{token}.base")),
            colour(&format!("{token}.hilight")),
            colour(&format!("{token}.disabled")),
            colour(&format!("{token}.panel")),
        );
    }
    let _ = writeln!(rust, "pub const REFUSED: [f32; 3] = {};", colour("refused"));
    // The datapad's colours, with their alpha (1 where the file gives none).
    let with_alpha = |path: &str| -> String {
        let mut at = &tokens["color"];
        for part in path.split('.') {
            at = &at[part];
        }
        let alpha = at["$value"]["alpha"].as_f64().unwrap_or(1.0);
        let rgb = colour(path);
        format!(
            "[{}, {alpha:?}]",
            rgb.trim_start_matches('[').trim_end_matches(']')
        )
    };
    for (token, name) in [
        ("datapad.glass", "DATAPAD_GLASS"),
        ("datapad.tint-k1", "DATAPAD_TINT_K1"),
        ("datapad.tint-tsl", "DATAPAD_TINT_TSL"),
    ] {
        let _ = writeln!(rust, "pub const {name}: [f32; 4] = {};", with_alpha(token));
    }
    let _ = writeln!(
        rust,
        "pub const CATALOGUE: Catalogue = Catalogue {{ label: {}, value: {}, key: {}, plate: {}, divider: {}, \
         device: Device {{ body: {}, solid: {}, control: {}, line: {} }}, stripes: [{}, {}], \
         outline: Outline {{ screens: [{}, {}, {}, {}], focus: {}, tag_plate: {} }} }};",
        colour("catalogue.label"),
        colour("catalogue.value"),
        colour("catalogue.key"),
        colour("catalogue.plate"),
        colour("catalogue.divider"),
        colour("catalogue.device.body"),
        colour("catalogue.device.solid"),
        colour("catalogue.device.control"),
        colour("catalogue.device.line"),
        colour("catalogue.stripes.dark"),
        colour("catalogue.stripes.light"),
        colour("catalogue.outline.screen-1"),
        colour("catalogue.outline.screen-2"),
        colour("catalogue.outline.screen-3"),
        colour("catalogue.outline.screen-4"),
        colour("catalogue.outline.focus"),
        colour("catalogue.outline.tag-plate"),
    );
    rust
}

/// A module for each of kjk's own types of token, with a constant for each
/// token, named after it: `texture.arrow-minus` is `texture::ARROW_MINUS`.
fn own_types(tokens: &Path) -> String {
    use token_types::Token;
    let text = std::fs::read_to_string(tokens).expect("data/ui/tokens.json reads");
    let json: serde_json::Value = serde_json::from_str(&text).expect("tokens.json is JSON");
    let all = token_types::all(&json).unwrap_or_else(|why| panic!("tokens.json: {why}"));
    let mut rust = String::new();
    for (group, _) in token_types::TYPES {
        let _ = writeln!(rust, "pub mod {group} {{");
        if group == "border" {
            let _ = writeln!(rust, "    use super::NineSlice;");
        }
        for (_, key, token) in all.iter().filter(|(each, ..)| *each == group) {
            if let Some(description) = json[group][key]["$description"].as_str() {
                for line in description.lines() {
                    let _ = writeln!(rust, "    /// {line}");
                }
            }
            let name = key.to_ascii_uppercase().replace('-', "_");
            assert!(
                name.starts_with(|first: char| first.is_ascii_alphabetic())
                    && name
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_'),
                "tokens.json: {group}.{key} does not name a Rust constant; a key is letters, digits and dashes, and starts with a letter"
            );
            let _ = match token {
                Token::Texture(texture) => {
                    writeln!(rust, "    pub const {name}: &str = {texture:?};")
                }
                Token::Sound(sound) => writeln!(rust, "    pub const {name}: &str = {sound:?};"),
                Token::NineSlice {
                    corner,
                    edge,
                    width,
                } => writeln!(
                    rust,
                    "    pub const {name}: NineSlice = NineSlice {{ corner: {corner:?}, edge: {edge:?}, width: {width} }};"
                ),
            };
        }
        let _ = writeln!(rust, "}}");
    }
    rust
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
