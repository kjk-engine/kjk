#[path = "../launcher/stamp.rs"]
mod stamp;

/// Stamps the commit into kjk's library as `KJK_GIT_SHA`, and the release
/// as `KJK_VERSION` (`stamp.rs`): its verbs, its crash reports and its
/// `--version` name them. The program `kjk` (`crates/launcher`) has a build
/// script of its own for its icon and Steam's library.
fn main() {
    let mut left_out = Vec::new();
    if std::env::var_os("CARGO_FEATURE_COMBAT_ACTION").is_none() {
        left_out.extend(["combat_action", "game_action_hud"]);
    }
    if std::env::var_os("CARGO_FEATURE_COMBAT_RTWP").is_none() {
        left_out.extend(["combat_rtwp", "combat_rtwp_types", "game_rtwp_hud"]);
    }
    stamp::git_sha("kjk", &left_out);
}
