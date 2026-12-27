#[path = "../launcher/stamp.rs"]
mod stamp;

/// Stamps the commit into the program as `KJK_GIT_SHA`, as in `kjk`. A game of the same commit
/// can then join the server without a setting.
fn main() {
    stamp::git_sha("kjk_server", &[]);
}
