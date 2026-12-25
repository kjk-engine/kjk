//! The rendering hub's build script. It writes the main shader's modules as
//! `SystemShader`s from the one list of them (`main_shader::MODULES`), so
//! that the hub keeps no second list. It writes each module's text there too,
//! and not the path of its file, so that worktrees can use one compiled copy
//! of the hub (docs/BUILD.md). In a players' build it also refuses a
//! shader of the hub that names a spare slot of the look-dev build, as the
//! game's build script does for the game's own shaders.

use std::fmt::Write as _;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let mut out = String::from(
        "/// The main shader's modules (`main_shader::MODULES`), each with the main\n\
         /// shader's clamped reads (`MAIN_CLAMPED`). Written by `build.rs`.\n",
    );
    let _ = writeln!(
        out,
        "pub const MAIN_MODULES: [SystemShader; {}] = [",
        main_shader::MODULES.len()
    );
    // A look-dev build reads its shaders from disk, so that a shader edit
    // builds nothing. In any other build, `refuse_spare_slots_in_folder`
    // below asks cargo to run this script again after a shader edit.
    let from_disk = std::env::var_os("CARGO_FEATURE_DISK_SHADERS").is_some();
    for file in main_shader::MODULES {
        let source = if from_disk {
            String::new()
        } else {
            let path = format!("src/{file}");
            std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
        };
        let _ = writeln!(
            out,
            "    SystemShader {{ file: {file:?}, source: {source:?}, \
             folder: \"crates/game_render/src\", clamped: MAIN_CLAMPED }},"
        );
    }
    out.push_str("];\n");
    let path = std::path::Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"))
        .join("main_shader_modules.rs");
    std::fs::write(path, out).expect("the main shader's modules written");

    // A renamed function would bring back the crash of Apple's shader
    // compiler that `KEPT_APART` works around.
    let modules: Vec<String> = main_shader::MODULES
        .iter()
        .map(|file| {
            let path = format!("src/{file}");
            std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
        })
        .collect();
    for name in main_shader::KEPT_APART {
        let declared = format!("\nfn {name}(");
        assert!(
            modules.iter().any(|text| text.contains(&declared)),
            "no module of the main shader declares `{name}`, which main_shader::KEPT_APART names"
        );
    }

    // The mark that `system_shader!(checked_by_build_script ..)` asks for:
    // the scan below takes the place of its check while the crate compiles.
    let mark = std::path::Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"))
        .join("spare_slots_scanned.rs");
    std::fs::write(
        mark,
        "/// The hub's build script refuses, in a players' build, a shader of the\n\
         /// hub that names a spare slot of the look-dev build, so the hub's\n\
         /// shaders may be named with `system_shader!(checked_by_build_script ..)`.\n\
         pub(crate) const SPARE_SLOTS_SCANNED: () = ();\n",
    )
    .expect("the scan's mark written");

    // A players' build refuses a shader that names a spare slot of the
    // look-dev build (docs/MAIN-SHADER.md, "Spare slots").
    if !from_disk {
        main_shader::refuse_spare_slots_in_folder("src");
    }
}
