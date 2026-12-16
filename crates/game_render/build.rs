//! The rendering hub's build script. It writes the main shader's modules as
//! `SystemShader`s from the one list of them (`main_shader::MODULES`), so
//! that the hub keeps no second list. In a players' build it also refuses a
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
    for file in main_shader::MODULES {
        let _ = writeln!(
            out,
            "    SystemShader {{\n        clamped: MAIN_CLAMPED,\n        \
             ..kjk_game::system_shader!(checked_by_build_script {file:?})\n    }},"
        );
    }
    out.push_str("];\n");
    let path = std::path::Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"))
        .join("main_shader_modules.rs");
    std::fs::write(path, out).expect("the main shader's modules written");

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
    // look-dev build (docs/MAIN-SHADER.md, "Spare slots"). A look-dev build
    // reads its shaders from disk and checks nothing here, so that a shader
    // edit builds nothing.
    if std::env::var_os("CARGO_FEATURE_DISK_SHADERS").is_none() {
        // The folder too, so that a new shader file runs the check again.
        println!("cargo:rerun-if-changed=src");
        let mut found = Vec::new();
        let mut files: Vec<_> = std::fs::read_dir("src")
            .expect("the hub's src folder")
            .map(|entry| entry.expect("an entry of src").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "wesl"))
            .collect();
        files.sort();
        for path in files {
            println!("cargo:rerun-if-changed={}", path.display());
            let file = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or(String::new());
            let text = std::fs::read_to_string(&path).expect("a shader of src");
            let names = main_shader::spare_slots_in(&file, &text);
            if !names.is_empty() {
                found.push(format!("{file} names {}", names.join(", ")));
            }
        }
        assert!(
            found.is_empty(),
            "a shipped shader names a spare slot of the look-dev build. Move what it keeps \
             into a real Rust field and binding before it ships (docs/MAIN-SHADER.md, \
             \"Spare slots\"): {}",
            found.join("; ")
        );
    }
}
