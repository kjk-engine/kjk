#[path = "../launcher/stamp.rs"]
mod stamp;

/// Stamps the release Studio is from (`KJK_VERSION`) and its commit
/// (`KJK_GIT_SHA`). Studio runs the game through `kjk_game` without the
/// launcher, so `main.rs` hands this stamp to the game at startup. Crash
/// reports and run manifests written by Studio then name the real release.
fn main() {
    stamp::git_sha(&["src", "../studio_core/src"]);
}
