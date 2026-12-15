//! The commit stamp that the programs' build scripts write. `KJK_GIT_SHA` is
//! the commit, with `-dirty` when the working tree had changes at build time.
//! `KJK_VERSION` is the release. `launcher/build.rs`, `studio/build.rs` and
//! `save_editor/build.rs` read this file by path.
//!
//! Only the programs are stamped. Their `main` hands the stamp to the game
//! (`game::stamp`), so a commit rebuilds the programs' small crates and never
//! the game's.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Stamps `KJK_GIT_SHA` and `KJK_VERSION` into `package`, the crate whose
/// build script calls it. The script runs again when the commit moves (HEAD,
/// its branch, wherever git keeps them: in a worktree `.git` is a file and
/// they live elsewhere), or when the folder of any crate the package is built
/// from changes, so `-dirty` holds for what is built.
///
/// Only paths that exist are watched: cargo reruns a script on every build
/// while a watched path is missing. The index is not watched, because every
/// `git add` and `git status` touches it.
pub fn git_sha(package: &str) {
    let sha = git(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".to_string());
    // With `disk-shaders` the game's shaders are not part of the build, so
    // the mark leaves out changes to them, as the watched files below do.
    // `git diff HEAD --name-only -z` names each changed tracked file from the
    // repository's root, with no status letters and no quotes.
    let dirty = if std::env::var_os("CARGO_FEATURE_DISK_SHADERS").is_some() {
        git(&["diff", "HEAD", "--name-only", "-z"]).is_some_and(|out| {
            out.split('\0').filter(|path| !path.is_empty()).any(|path| {
                !(path.starts_with("crates/game/src/")
                    && (path.ends_with(".wesl") || path.ends_with(".wgsl")))
            })
        })
    } else {
        git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|out| !out.is_empty())
    };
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
    for source in sources(package) {
        println!("cargo:rerun-if-changed={}", source.display());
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

/// What `package` is built from: the folders of the workspace's crates it
/// reaches through `Cargo.lock` (itself, the crates it depends on, and the
/// crates of others carried in `third_party/`, which it may reach through a
/// registry crate such as Bevy), with the lock file and the workspace's
/// manifest. With `disk-shaders`, the game's files are watched one by one,
/// all but its shaders. A change anywhere else, such as another program or
/// the tests, does not run the script again. Files outside the crates'
/// folders that a crate builds in (such as `data/rules/` and `data/lights/`)
/// are not watched either, so an edit there alone leaves the stamp as it
/// was.
fn sources(package: &str) -> Vec<PathBuf> {
    let root = Path::new("../..");
    let mut sources: Vec<PathBuf> = [root.join("Cargo.lock"), root.join("Cargo.toml")]
        .into_iter()
        .filter(|path| path.exists())
        .collect();
    let Ok(lock) = std::fs::read_to_string(root.join("Cargo.lock")) else {
        return sources;
    };
    let packages = packages(&lock);
    let disk_shaders = std::env::var_os("CARGO_FEATURE_DISK_SHADERS").is_some();
    let mut seen = BTreeSet::new();
    let mut next = vec![package];
    while let Some(name) = next.pop() {
        if !seen.insert(name) {
            continue;
        }
        for (_, dependencies) in packages.get(name).into_iter().flatten() {
            next.extend(dependencies.iter().map(String::as_str));
        }
    }
    for name in seen {
        let local = packages
            .get(name)
            .is_some_and(|versions| versions.iter().any(|(local, _)| *local));
        if !local {
            continue;
        }
        let folder = ["crates", "third_party", "."]
            .into_iter()
            .map(|parent| root.join(parent).join(name))
            .find(|folder| folder.join("Cargo.toml").is_file());
        match folder {
            Some(folder) if name == "game" && disk_shaders => {
                files_but_shaders(&folder, &mut sources);
            }
            Some(folder) => sources.push(folder),
            None => println!(
                "cargo:warning=the stamp does not watch `{name}`: no folder of that name in crates/, third_party/ or the root"
            ),
        }
    }
    sources
}

/// Every file under `folder` but its shaders. With the `disk-shaders`
/// feature the game reads its shaders from disk, so they are not part of the
/// build, and a change to one must not run the script and rebuild the
/// program.
fn files_but_shaders(folder: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            files_but_shaders(&path, files);
        } else if !path
            .extension()
            .is_some_and(|extension| extension == "wesl" || extension == "wgsl")
        {
            files.push(path);
        }
    }
}

/// The lock file's packages by name. Each version says whether it is local
/// (no `source` line: the workspace's own crates and the patched ones in
/// `third_party/`) and names what it depends on. A dependency reads
/// `"name"`, or `"name version"` when the lock holds two packages of that
/// name. The walk follows every version of a name, so it may watch more
/// folders than it needs to, never fewer.
fn packages(lock: &str) -> HashMap<&str, Vec<(bool, Vec<String>)>> {
    let mut packages: HashMap<&str, Vec<(bool, Vec<String>)>> = HashMap::new();
    for block in lock.split("[[package]]").skip(1) {
        let Some(name) = block
            .lines()
            .find_map(|line| line.strip_prefix("name = "))
            .map(|name| name.trim_matches('"'))
        else {
            continue;
        };
        let local = !block.lines().any(|line| line.starts_with("source = "));
        let dependencies = block
            .split_once("dependencies = [")
            .map(|(_, list)| list.split(']').next().unwrap_or(""))
            .unwrap_or("")
            .lines()
            .filter_map(|line| line.trim().trim_end_matches(',').strip_prefix('"'))
            .filter_map(|entry| entry.split(['"', ' ']).next())
            .map(str::to_string)
            .collect();
        packages
            .entry(name)
            .or_default()
            .push((local, dependencies));
    }
    packages
}
