//! The commit stamp written by `launcher/build.rs` and `save_editor/build.rs`
//! (`KJK_GIT_SHA`: the commit, with `-dirty` when the working tree had
//! changes at build time; and the release `KJK_VERSION`).
//! `save_editor/build.rs` reads this file by path.

use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Stamps `KJK_GIT_SHA`, and stamps again when the commit moves (HEAD, its
/// branch, the packed refs, wherever git keeps them: in a worktree `.git`
/// is a file and they live elsewhere) or any of `sources` changes, so
/// `-dirty` holds for what is built. Only paths that exist are watched:
/// cargo reruns a script on every build while a watched path is missing.
/// The index is not watched; every `git add` and `status` touches it.
pub fn git_sha<P: AsRef<Path>>(sources: &[P]) {
    let sha = git(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".to_string());
    let dirty =
        git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|out| !out.is_empty());
    println!(
        "cargo:rustc-env=KJK_GIT_SHA={sha}{}",
        if dirty { "-dirty" } else { "" }
    );
    // The release the build is from or after: the latest `v*` tag, which
    // only moves when the owner tags a release (a build between releases
    // keeps it).
    let version = git(&["describe", "--tags", "--match", "v*", "--abbrev=0"])
        .unwrap_or_else(|| "dev".to_string());
    println!("cargo:rustc-env=KJK_VERSION={version}");
    for source in sources {
        println!("cargo:rerun-if-changed={}", source.as_ref().display());
    }
    // Not all of `refs/heads`: every worktree shares it, so another
    // worktree's commit would rebuild this one. A detached HEAD holds the
    // commit itself. `logs/HEAD` is this worktree's own and grows on every
    // commit, which catches the first commit after `git gc` packed the
    // branch away: its loose file did not exist, so it was not watched.
    // `packed-refs` is not watched either. Every worktree shares it, and git
    // rewrites it when it packs refs or deletes a packed branch. Each rewrite
    // made the next build in every worktree rerun this script and
    // `git status`, about 4 seconds. Any commit this worktree moves to is
    // already caught by `logs/HEAD`.
    let branch = git(&["symbolic-ref", "-q", "HEAD"]);
    for name in ["HEAD", "logs/HEAD", "refs/tags"]
        .into_iter()
        .chain(branch.as_deref())
    {
        let path = git(&["rev-parse", "--path-format=absolute", "--git-path", name]);
        if let Some(path) = path.filter(|path| Path::new(path).exists()) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}
