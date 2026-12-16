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
        main_shader::refuse_spare_slots_in_folder("src");
    }
}
