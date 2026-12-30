//! Standalone entry point for `bumps::pin`, so `.github/workflows/pin.yml`
//! runs without compiling `xtask` (which depends on `sim` and `resvg`).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Repository root directory (`crates/bumps/` lives two levels below it).
/// It is here and not in the library, which `sim` depends on: a crate that
/// holds its checkout's path is compiled again in each worktree, and so is
/// every crate above it (docs/BUILD.md).
fn repo_root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match bumps::pin::run(&repo_root(), &args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
