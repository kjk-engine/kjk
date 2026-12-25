//! Milestone M6: kjk Studio has the colours and the fonts of the launcher.
//! Its texts can be read on its panels, its fonts have every sign that it
//! writes, and its panels take their colours from one file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use skrifa::{FontRef, MetadataProvider};

const THEME: &str = "crates/kjk_studio/src/theme.rs";

fn sources(folder: &str) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    let mut folders = vec![xtask::repo_root().join(folder)];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("a folder").flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|end| end == "rs") {
                let text = std::fs::read_to_string(&path).expect("a source file");
                found.push((path, text));
            }
        }
    }
    found
}

/// A colour as WCAG 2.2 counts its brightness.
fn brightness(color: [u8; 3]) -> f64 {
    let [r, g, b] = color.map(|part| {
        let part = f64::from(part) / 255.0;
        if part <= 0.040_45 {
            part / 12.92
        } else {
            ((part + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(one: [u8; 3], other: [u8; 3]) -> f64 {
    let (one, other) = (brightness(one) + 0.05, brightness(other) + 0.05);
    one.max(other) / one.min(other)
}

/// The colours of the theme by their names.
fn colors() -> BTreeMap<String, [u8; 3]> {
    let text = std::fs::read_to_string(xtask::repo_root().join(THEME)).expect("the theme");
    let mut colors = BTreeMap::new();
    for line in text.lines() {
        let Some((name, value)) = line
            .strip_prefix("pub const ")
            .and_then(|line| line.split_once(": Color32 = Color32::from_rgb("))
        else {
            continue;
        };
        let parts: Vec<u8> = value
            .trim_end_matches(");")
            .split(", ")
            .map(|part| u8::from_str_radix(part.trim_start_matches("0x"), 16).expect("a number"))
            .collect();
        colors.insert(name.to_string(), parts.try_into().expect("three numbers"));
    }
    colors
}

#[test]
fn the_text_of_studio_can_be_read() {
    let colors = colors();
    let of = |name: &str| *colors.get(name).unwrap_or_else(|| panic!("no {name}"));
    let grounds = ["GROUND", "SURFACE", "SURFACE_RAISED"];
    let inks = [
        "INK",
        "INK_BRIGHT",
        "INK_MUTED",
        "OK",
        "WARN",
        "ERROR",
        "AI",
    ];
    let texts = grounds
        .iter()
        .flat_map(|ground| inks.map(|ink| (ink, *ground, 4.5)));
    let others = [
        ("ON_INK", "INK", 4.5),
        // A selected toggle.
        ("INK_BRIGHT", "CONTROL_BORDER", 4.5),
        // The edges of controls and of floating windows.
        ("CONTROL_BORDER", "GROUND", 3.0),
        ("CONTROL_BORDER", "SURFACE", 3.0),
        ("CONTROL_BORDER", "SURFACE_RAISED", 3.0),
    ];
    for (ink, ground, least) in texts.chain(others) {
        let is = contrast(of(ink), of(ground));
        assert!(is >= least, "{ink} on {ground}: {is:.2}");
    }
}

/// The signs beyond ASCII in the texts of a source file, without those in
/// comments.
fn signs(text: &str) -> impl Iterator<Item = char> + '_ {
    text.lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .flat_map(|line| line.split(" // ").next().unwrap_or("").chars())
        .filter(|sign| !sign.is_ascii())
}

#[test]
fn the_fonts_of_studio_have_every_sign() {
    let font = |path: &str| std::fs::read(xtask::repo_root().join(path)).expect("a font");
    // Geist stands behind every other font (`theme::install_fonts`).
    let geist = font("crates/kjk_studio/fonts/Geist-Regular.ttf");
    let letters = FontRef::new(&geist).expect("Geist").charmap();
    let mut missing = BTreeSet::new();
    for folder in ["kjk_studio", "studio_core", "mod_manager"] {
        for (path, text) in sources(&format!("crates/{folder}/src")) {
            for sign in signs(&text).filter(|sign| letters.map(*sign).is_none()) {
                missing.insert((path.clone(), sign));
            }
        }
    }
    assert!(missing.is_empty(), "Geist lacks {missing:?}");
    // The other fonts are whole files too.
    for name in ["Geist-SemiBold", "Jost-SemiBold"] {
        let bytes = font(&format!("crates/kjk_studio/fonts/{name}.ttf"));
        let letters = FontRef::new(&bytes).expect(name).charmap();
        assert!(letters.map('a').is_some(), "{name}");
    }
}

#[test]
fn the_panels_take_their_colors_from_the_theme() {
    // These draw into the 3D view, or show what a colour means in a level, a
    // script or a conversation.
    let with_their_own = [
        "assets.rs",
        "conversations.rs",
        "ja_rooms.rs",
        "lanes.rs",
        "lighting.rs",
        "links.rs",
        "markers.rs",
        "script_view.rs",
        "theme.rs",
        "viewport.rs",
    ];
    let own: BTreeSet<String> = sources("crates/kjk_studio/src")
        .into_iter()
        .filter(|(_, text)| text.contains("Color32::"))
        .map(|(path, _)| file_name(&path))
        .collect();
    assert_eq!(own, with_their_own.map(String::from).into());
}

/// A mod is finished as a folder. Nothing in Studio and no text about it asks
/// for a package. The command `export` stays for scripts.
#[test]
fn no_text_of_studio_asks_for_a_package() {
    let packs: BTreeSet<String> = sources("crates/kjk_studio/src")
        .into_iter()
        .filter(|(_, text)| text.contains("kjkmod"))
        .map(|(path, _)| file_name(&path))
        .collect();
    assert_eq!(packs, ["commands.rs".to_string()].into());
    let docs = [
        "skills/kjk-studio/SKILL.md",
        "docs/modding-sdk/studio/GUIDE.md",
        "docs/modding-sdk/studio/DEMO.md",
        "docs/modding-sdk/studio/IMPORT.md",
    ]
    .map(|path| {
        let text = std::fs::read_to_string(xtask::repo_root().join(path)).expect("a document");
        (path, text)
    });
    let readme = ("README.txt", xtask::dist::studio_readme());
    for (name, text) in docs.into_iter().chain([readme]) {
        for word in ["mod pack", "kjkmod archive", "`.kjkmod`"] {
            assert!(!text.contains(word), "{name}: {word}");
        }
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().expect("a name");
    name.to_string_lossy().into_owned()
}
