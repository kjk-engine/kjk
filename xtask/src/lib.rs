//! Library entry point for `xtask` helpers tested by `crates/approved_tests`.

pub mod dist;
#[cfg(feature = "icon")]
pub mod icon;
pub mod publish_lights;

use std::path::{Path, PathBuf};
use std::process::Command;

/// Repository root directory (`xtask/` lives one level below it).
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .expect("xtask lives one level below the repo root")
}

/// Runs `git` in the repository root and returns its stdout bytes.
pub fn git(args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .current_dir(repo_root())
        .args(args)
        .output()
        .map_err(|error| format!("git {}: {error}", args.join(" ")))?;
    if !output.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}
