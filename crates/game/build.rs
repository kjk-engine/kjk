/// DLSS (`cfg(dlss)`): the `dlss` feature where NVIDIA's runtime runs,
/// Windows and Linux. Elsewhere the feature builds nothing (`Cargo.toml`),
/// so `--all-features` builds on a Mac.
///
/// The game is not stamped with the commit. The program that runs it hands
/// it the stamp at start-up (`game::stamp`), so a commit does not rebuild
/// the game. The script watches only itself: a script that watches nothing
/// runs again whenever any file of the crate changes.
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(dlss)");
    let os = std::env::var("CARGO_CFG_TARGET_OS");
    if std::env::var_os("CARGO_FEATURE_DLSS").is_some()
        && matches!(os.as_deref(), Ok("windows" | "linux"))
    {
        println!("cargo::rustc-cfg=dlss");
    }
}
