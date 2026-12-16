//! `cargo xtask pin [--message <file>]`: thin forwarder to `bumps::pin`,
//! which lives in `crates/bumps` so `.github/workflows/pin.yml` runs it
//! without compiling `xtask`.

use crate::repo_root;

pub fn run(args: &[String]) -> Result<(), String> {
    bumps::pin::run(&repo_root(), args)
}
