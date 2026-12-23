//! Standalone entry point for `bumps::pin`, so `.github/workflows/pin.yml`
//! runs without compiling `xtask` (which depends on `sim` and `resvg`).

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match bumps::pin::run(&bumps::pin::repo_root(), &args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
