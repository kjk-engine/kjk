//! Library entry point for `xtask` helpers tested by `crates/approved_tests`.

pub mod publish_lights;

use std::path::{Path, PathBuf};

/// Repository root directory (`xtask/` lives one level below it).
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .expect("xtask lives one level below the repo root")
}
