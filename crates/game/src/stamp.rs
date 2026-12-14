//! The commit and the release the running program was built from. The
//! program's build script stamps them (`launcher/stamp.rs`) and its `main`
//! hands them here before anything else runs. The game's crate holds no
//! stamp of its own, so a new commit does not rebuild it.

use std::sync::OnceLock;

struct Stamp {
    git_sha: &'static str,
    version: &'static str,
    long: String,
}

static STAMP: OnceLock<Stamp> = OnceLock::new();

/// Records the program's commit (`KJK_GIT_SHA`, which ends in `-dirty` when
/// the working tree had changes) and its release (`KJK_VERSION`). The first
/// call wins.
pub fn set(git_sha: &'static str, version: &'static str) {
    let long = format!("{version} ({git_sha})");
    let _ = STAMP.set(Stamp {
        git_sha,
        version,
        long,
    });
}

/// Whether the program stamped itself. `runtime::run` warns when it did not.
pub fn is_set() -> bool {
    STAMP.get().is_some()
}

/// The commit. A program that did not stamp itself, such as a test, reads
/// `unknown`, as a build without git does.
pub fn git_sha() -> &'static str {
    STAMP.get().map_or("unknown", |stamp| stamp.git_sha)
}

/// The release. A program that did not stamp itself reads `dev`, as a build
/// without a release tag does.
pub fn version() -> &'static str {
    STAMP.get().map_or("dev", |stamp| stamp.version)
}

/// The release and the commit, as `--version`, the bug reports and the
/// console show them: `v0.4.0 (1a2b3c…)`.
pub fn long_version() -> &'static str {
    STAMP
        .get()
        .map_or("dev (unknown)", |stamp| stamp.long.as_str())
}
