mod stamp;

/// Stamps the commit into the game as `KJK_GIT_SHA` (`stamp.rs`).
fn main() {
    // What the game is built from: every crate but the two built on it
    // (`launcher`, `approved_tests`) and the save editor's two, which it
    // does not use, so a change to a verb, a test or the editor does not
    // rebuild the game. A tree dirty only there is stamped `-dirty` here
    // once the game next builds; the binary's own stamp
    // (`launcher/build.rs`) watches every crate but the editor's.
    let watch_rtwp_types = std::env::var_os("CARGO_FEATURE_COMBAT_RTWP").is_some();
    let sources: Vec<std::path::PathBuf> = std::fs::read_dir("..")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_str();
            !matches!(
                name,
                Some("launcher" | "approved_tests" | "edit" | "save_editor" | "combat_rtwp")
            ) && (watch_rtwp_types || name != Some("combat_rtwp_types"))
        })
        .map(|entry| entry.path())
        .collect();
    stamp::git_sha(&sources);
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
}
