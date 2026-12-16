//! The main shader's soft switches in a look-dev build
//! (docs/MAIN-SHADER.md, "Wide variants").

use bevy_shader::lookdev::{Feature, Features, Lookdev, SoftSwitch, soften};
use std::path::Path;

/// Every module of the main shader can turn its soft switches
/// (`material::SOFT_SWITCHES`) into run-time tests, with the switches of a
/// lit room on, and keeps its line numbers. A look-dev build links every
/// variant of the main shader through this rewrite, and a module it cannot
/// rewrite fails to link, so a shader edit that breaks it shows here first.
///
/// Proposed 2026-12-16, awaiting approval.
#[test]
fn every_soft_switch_becomes_a_run_time_test() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../game/src");
    let material = std::fs::read_to_string(src.join("material.rs")).expect("material.rs");
    let list = material
        .split_once("const SOFT_SWITCHES")
        .and_then(|(_, rest)| rest.split_once('['))
        .and_then(|(_, rest)| rest.split_once("= ["))
        .and_then(|(_, rest)| rest.split_once("];"))
        .map(|(list, _)| list)
        .expect("material::SOFT_SWITCHES");
    let switches: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
    assert!(switches.len() >= 10, "the soft switches read {switches:?}");
    let lookdev = Lookdev {
        root: "kjk::odyssey".into(),
        home: "kjk::odyssey_bindings".into(),
        soft: switches
            .iter()
            .enumerate()
            .map(|(bit, name)| SoftSwitch {
                name: (*name).into(),
                test: format!(
                    "(kjk::odyssey_bindings::params.switches & {}u) != 0u",
                    1u32 << bit
                ),
                when: None,
            })
            .collect(),
        ..Default::default()
    };
    let mut features = Features::default();
    for name in switches.iter().copied().chain([
        "ENHANCED_LIGHTING",
        "FITTED_LIGHTS",
        "TILED_LIGHTS",
        "SS_OPT",
        "VERTEX_UVS_A",
        "VERTEX_UVS_B",
        "VERTEX_NORMALS",
        "VERTEX_TANGENTS",
        "DEPTH_PREPASS",
        "MATERIAL_MAPS",
        "MATERIAL_WEATHER",
        "LOOKDEV",
    ]) {
        features.flags.insert(name.into(), Feature::Enable);
    }
    let mut files: Vec<String> = std::fs::read_dir(&src)
        .expect("the game's sources")
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| {
            name == "odyssey.wesl" || (name.starts_with("odyssey_") && name.ends_with(".wesl"))
        })
        .collect();
    files.sort();
    let mut failed = Vec::new();
    let mut rewritten = 0;
    for file in &files {
        let source = std::fs::read_to_string(src.join(file)).expect("a module of the main shader");
        let module = format!("kjk::{}", file.trim_end_matches(".wesl"));
        match soften(&source, &module, &lookdev, &features) {
            Ok(Some(text)) => {
                rewritten += 1;
                if text.lines().count() != source.lines().count() {
                    failed.push(format!("{file} lost its line numbers"));
                }
            }
            Ok(None) => {}
            Err(why) => failed.push(format!("{file}: {why}")),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    assert!(rewritten > 0, "no module of {files:?} names a soft switch");
}
