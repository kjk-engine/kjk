//! `kjk-studio`: runs its library (`crates/kjk_studio`) with the rendering
//! systems in crates of their own, which only the programs depend on.

// A window program on Windows: no console beside it in a release build.
// Started from a terminal with CLI or headless flags, it attaches to its
// parent console (`attach_console`, finding 43).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    kjk_studio::run(&[kjk_game_grass::SYSTEM])
}
