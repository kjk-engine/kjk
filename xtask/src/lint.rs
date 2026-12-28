//! `cargo xtask lint`: the format check, and clippy on the crates that a
//! branch changes. The pre-push hook runs it (`.githooks/pre-push`). CI runs
//! clippy on the whole workspace.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use xtask::{git, repo_root};

const USAGE: &str = "usage: cargo xtask lint [--pushed]";
const MAIN: &str = "origin/main";
/// This feature needs NVIDIA's SDK on Windows and Linux (docs/BUILD.md).
const NEEDS_SDK: &str = "dlss";
/// The optional features of this crate compile the whole game. The hook leaves
/// them to CI, so that a changed test does not make every push slow.
const TESTS: &str = "approved_tests";

/// Without a flag, it checks the working tree against main. With `--pushed`, it
/// reads the pushed refs from standard input, as git gives them to the hook.
pub fn run(args: &[String]) -> Result<(), String> {
    let files = match args {
        [] => changed_since(&main_base()?, None)?,
        [flag] if flag == "--pushed" => {
            if !pushes_head()? {
                return Ok(());
            }
            warn_uncommitted()?;
            changed_since(&main_base()?, Some("HEAD"))?
        }
        _ => return Err(USAGE.into()),
    };
    if files.iter().any(|file| file.ends_with(".rs")) {
        println!("lint: cargo fmt --all -- --check");
        cargo(&["fmt", "--all", "--", "--check"]).map_err(
            |_| "lint: the format check failed. Run `cargo fmt --all` and commit the result.",
        )?;
    }
    clippy(&changed_crates(&files)?)
}

fn clippy(crates: &[Crate]) -> Result<(), String> {
    if crates.is_empty() {
        println!("lint: no crate changed since {MAIN}, so clippy has nothing to check.");
        return Ok(());
    }
    let names: Vec<_> = crates.iter().map(|krate| krate.name.as_str()).collect();
    println!("lint: clippy on {}", names.join(", "));
    // CI turns on every feature. Without one, the code that only that feature
    // uses would count as unused here.
    let features: Vec<_> = crates
        .iter()
        .flat_map(|krate| {
            krate
                .features
                .iter()
                .map(|name| format!("{}/{name}", krate.name))
        })
        .collect();
    let features = features.join(",");
    let mut args = vec![
        "clippy",
        "-q",
        "--keep-going",
        "--no-deps",
        "--all-targets",
        "--features",
        &features,
    ];
    for name in &names {
        args.extend(["-p", name]);
    }
    args.extend(["--", "-D", "warnings"]);
    cargo(&args).map_err(|_| "lint: clippy failed. Fix the errors above and commit the fix.".into())
}

struct Crate {
    name: String,
    features: Vec<String>,
}

/// The workspace's crates with a changed Rust file or manifest.
fn changed_crates(files: &[String]) -> Result<Vec<Crate>, String> {
    let output = Command::new("cargo")
        .current_dir(repo_root())
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()
        .map_err(|error| format!("cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let metadata: Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("cargo metadata: {error}"))?;
    let root = Path::new(text(&metadata, "workspace_root")?);
    let sources: Vec<_> = files
        .iter()
        .filter(|file| file.ends_with(".rs") || file.ends_with("Cargo.toml"))
        .map(|file| root.join(file))
        .collect();
    let mut crates = Vec::new();
    for package in metadata["packages"].as_array().into_iter().flatten() {
        let manifest = Path::new(text(package, "manifest_path")?);
        let changed = |folder: &Path| sources.iter().any(|file| file.starts_with(folder));
        if manifest.parent().is_some_and(changed) {
            let name = text(package, "name")?;
            crates.push(Crate {
                name: name.into(),
                features: package["features"]
                    .as_object()
                    .into_iter()
                    .flat_map(|features| features.keys())
                    .filter(|feature| name != TESTS && *feature != NEEDS_SDK)
                    .cloned()
                    .collect(),
            });
        }
    }
    Ok(crates)
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value[key]
        .as_str()
        .ok_or_else(|| format!("cargo metadata: no {key}"))
}

/// The commit where this branch left main.
fn main_base() -> Result<String, String> {
    let base = git(&["merge-base", MAIN, "HEAD"]).map_err(|error| {
        format!("lint: cannot compare with {MAIN}. Run `git fetch origin`. ({error})")
    })?;
    Ok(String::from_utf8_lossy(&base).trim().into())
}

/// The files that differ between `base` and `commit`, or the working tree.
fn changed_since(base: &str, commit: Option<&str>) -> Result<Vec<String>, String> {
    let mut args = vec!["diff", "--name-only", "-z", base];
    args.extend(commit);
    Ok(String::from_utf8_lossy(&git(&args)?)
        .split_terminator('\0')
        .map(Into::into)
        .collect())
}

/// Whether the push sends the commit that is checked out. fmt and clippy read
/// the working tree, so they cannot check another commit.
fn pushes_head() -> Result<bool, String> {
    let head = git(&["rev-parse", "HEAD"])?;
    let head = String::from_utf8_lossy(&head);
    let mut pushed = BTreeSet::new();
    for line in std::io::stdin().lines() {
        let line = line.map_err(|error| format!("lint: {error}"))?;
        // `<local ref> <local commit> <remote ref> <remote commit>`
        let mut fields = line.split_whitespace();
        let (local, commit) = (fields.next(), fields.next());
        let deletes = local == Some("(delete)");
        let tag = local.is_some_and(|name| name.starts_with("refs/tags/"));
        if !deletes && !tag {
            pushed.extend(commit.map(String::from));
        }
    }
    let checked_out = pushed.remove(head.trim());
    for commit in pushed {
        println!("lint: {commit} is not checked out here, so only CI checks it.");
    }
    Ok(checked_out)
}

fn warn_uncommitted() -> Result<(), String> {
    let files = changed_since("HEAD", None)?;
    let count = files.iter().filter(|file| file.ends_with(".rs")).count();
    if count > 0 {
        println!(
            "lint: Rust files with uncommitted changes: {count}. The checks read the files as they \
             are now, so CI can still find an error in the pushed commits."
        );
    }
    Ok(())
}

fn cargo(args: &[&str]) -> Result<(), String> {
    let status = Command::new("cargo")
        .current_dir(repo_root())
        .args(args)
        .status()
        .map_err(|error| format!("cargo {}: {error}", args.join(" ")))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| format!("cargo {} failed", args.join(" ")))
}
