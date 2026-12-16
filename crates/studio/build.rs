#[path = "../launcher/stamp.rs"]
mod stamp;

/// Stamps the commit into the program `kjk-studio` as `KJK_GIT_SHA`, and the
/// release as `KJK_VERSION` (`stamp.rs`). The program hands the stamp to
/// its library (`kjk_studio::run`). The stamp is taken here, because only
/// the program's package reaches every crate that the program is built
/// from, the rendering systems in crates of their own among them.
fn main() {
    stamp::git_sha("studio", &[]);
}
