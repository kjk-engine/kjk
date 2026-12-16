fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // DLSS (`cfg(dlss)`): the `dlss` feature where NVIDIA's runtime runs,
    // Windows and Linux. Elsewhere the feature builds nothing (`Cargo.toml`),
    // so `--all-features` builds on a Mac.
    println!("cargo::rustc-check-cfg=cfg(dlss)");
    let os = std::env::var("CARGO_CFG_TARGET_OS");
    if std::env::var_os("CARGO_FEATURE_DLSS").is_some()
        && matches!(os.as_deref(), Ok("windows" | "linux"))
    {
        println!("cargo::rustc-cfg=dlss");
    }
    // A players' build refuses a shader that names a spare slot of the
    // look-dev build (docs/MAIN-SHADER.md, "Spare slots"). A look-dev build
    // reads its shaders from disk and checks nothing here, so that a shader
    // edit builds nothing.
    if std::env::var_os("CARGO_FEATURE_DISK_SHADERS").is_none() {
        // The folder too, so that a new shader file runs the check again.
        println!("cargo:rerun-if-changed=src");
        println!("cargo:rerun-if-changed=src/spare_slots.rs");
        let mut found = Vec::new();
        let mut files: Vec<_> = std::fs::read_dir("src")
            .expect("the game crate's src folder")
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
            let names = spare_slots_in(&file, &text);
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

include!("src/spare_slots.rs");
