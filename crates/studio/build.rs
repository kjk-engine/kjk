#[path = "../launcher/stamp.rs"]
mod stamp;

/// Stamps the commit and the release into kjk Studio (`stamp.rs`). Its
/// `main` hands them to the game. Studio runs the game's runtime for its own
/// window, and starts `kjk` beside it for test play, which stamps itself.
fn main() {
    stamp::git_sha("studio");
}
