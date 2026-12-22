//! The commit stamp that the build scripts of the programs `kjk`,
//! `kjk-studio` and the save editor write into their program. `KJK_GIT_SHA`
//! is the commit. It ends in `-dirty` when what the program is built from
//! had changes at build time. `KJK_VERSION` is the release. The programs'
//! packages stamp themselves, not their libraries, so that the stamp covers
//! every crate a program is built from. `studio/build.rs` and
//! `save_editor/build.rs` read this file by path.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Files outside the crates' folders that a crate builds in, through
/// `include_str!`, `include_bytes!` or its build script, by the crate's
/// package name and their path from the workspace's root. A program built
/// from the crate is stamped `-dirty` when one of them has changes. A crate
/// that builds in a new file from outside its folder adds a row here.
const BUILT_IN: &[(&str, &str)] = &[
    ("collision_odyssey", "data/clip"),
    ("game", "data/duel_stances.toml"),
    ("game", "data/lights"),
    ("game_render", "data/lights"),
    ("kjk", "data/lights"),
    ("kjk", "tools/light-kinds/canon"),
    ("loose_wear", "data/loose"),
    ("record", "data/trust_ring.toml"),
    ("rules", "data/rules"),
    ("session", "data/encounters"),
    ("session", "data/levels_k1.txt"),
    ("session", "data/links"),
    ("sim", "bumps"),
    ("sim", "data/ai_generic_scripts.txt"),
    ("sim", "data/ai_kept_scripts.txt"),
    ("sim_world", "data/duel_bosses.txt"),
    ("sim_world", "data/duel_skilled.txt"),
    ("kjk_studio", "data/lights"),
    ("ui", "data/ui"),
];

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
/// they live elsewhere), or when anything `package` is built from changes
/// (`sources`). The `-dirty` check looks at those same paths, so a revert
/// that makes them clean again also clears the mark. With `disk-shaders`,
/// both leave out the shaders of the game and of the rendering systems in
/// crates of their own (`crates/game_*`). `left_out` names crates the program's
/// features leave out of the build: the walk never enters them.
///
/// Only paths that exist are watched: cargo reruns a script on every build
/// while a watched path is missing. The index is not watched, because every
/// `git add` and `git status` touches it.
pub fn git_sha(package: &str, left_out: &[&str]) {
    let sources = sources(package, left_out);
    let sha = git(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".to_string());
    let mut status = vec!["status", "--porcelain", "--untracked-files=no", "--"];
    status.extend(sources.iter().filter_map(|source| source.to_str()));
    // With `disk-shaders` the shaders of the game and of the rendering
    // systems are not part of the build. The check leaves them out with
    // git's own exclusions, as `watched` leaves them out file by file: one
    // path for each of the game's files would make the command too long for
    // Windows.
    let game = Path::new("../../crates/game");
    let disk_shaders = std::env::var_os("CARGO_FEATURE_DISK_SHADERS").is_some()
        && sources.iter().any(|source| source == game);
    if disk_shaders {
        status.extend([
            ":(exclude,glob)../../crates/game/**/*.wesl",
            ":(exclude,glob)../../crates/game/**/*.wgsl",
            ":(exclude,glob)../../crates/game_*/**/*.wesl",
            ":(exclude,glob)../../crates/game_*/**/*.wgsl",
        ]);
    }
    let dirty = git(&status).is_some_and(|out| !out.is_empty());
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
    let mut watched = Vec::new();
    for source in sources {
        if disk_shaders && reads_shaders(&source) {
            files_but_shaders(&source, &mut watched);
        } else {
            watched.push(source);
        }
    }
    for source in &watched {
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
/// registry crate such as Bevy), the files those crates build in from
/// outside their folders (`BUILT_IN`), and the files every program is built
/// with: the lock file, the workspace's manifest, the toolchain, cargo's
/// settings and this file. A change anywhere else, such as another program or
/// the tests, does not run the script again and does not make the stamp
/// `-dirty`. Without a lock file to walk, every crate is watched.
fn sources(package: &str, left_out: &[&str]) -> Vec<PathBuf> {
    let root = Path::new("../..");
    let mut sources: Vec<PathBuf> = [
        "Cargo.lock",
        "Cargo.toml",
        "rust-toolchain.toml",
        ".cargo/config.toml",
        "crates/launcher/stamp.rs",
    ]
    .iter()
    .map(|path| root.join(path))
    .collect();
    let Ok(lock) = std::fs::read_to_string(root.join("Cargo.lock")) else {
        println!("cargo:warning=the stamp found no Cargo.lock, so it watches every crate");
        sources.extend([root.join("crates"), root.join("third_party")]);
        sources.extend(BUILT_IN.iter().map(|(_, path)| root.join(path)));
        sources.retain(|path| path.exists());
        return sources;
    };
    let packages = packages(&lock);
    let mut seen = BTreeSet::new();
    let mut next = vec![package];
    while let Some(name) = next.pop() {
        if left_out.contains(&name) || !seen.insert(name) {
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
            Some(folder) => sources.push(folder),
            None => println!(
                "cargo:warning=the stamp does not watch `{name}`: no folder of that name in crates/, third_party/ or the root"
            ),
        }
        sources.extend(
            BUILT_IN
                .iter()
                .filter(|(builder, _)| *builder == name)
                .map(|(_, path)| root.join(path)),
        );
    }
    sources.sort();
    sources.dedup();
    sources.retain(|path| path.exists());
    sources
}

/// Whether `source` is a crate whose shaders a `disk-shaders` build reads
/// from disk: the game, or a rendering system in a crate of its own
/// (`crates/game_<system>`, docs/SYSTEM-CRATES.md).
fn reads_shaders(source: &Path) -> bool {
    source == Path::new("../../crates/game")
        || source
            .strip_prefix("../../crates")
            .ok()
            .and_then(|crate_folder| crate_folder.to_str())
            .is_some_and(|name| name.starts_with("game_") && !name.contains('/'))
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
/// name. The walk follows every version of a name, and the lock lists
/// optional, build and dev dependencies alike, so the walk may watch more
/// folders than the program needs, never fewer.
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
