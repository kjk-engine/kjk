//! `kjk-studio`: runs its library (`crates/kjk_studio`) with the rendering
//! systems in crates of their own, which only the programs depend on.

// A window program on Windows: no console beside it in a release build.
// Started from a terminal with CLI or headless flags, it attaches to its
// parent console (`attach_console`, finding 43).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(all(feature = "heap-profile", target_os = "macos"))]
mod heap_profile;

#[cfg(all(feature = "heap-profile", target_os = "macos"))]
#[global_allocator]
static ALLOCATOR: heap_profile::Sampling = heap_profile::Sampling;

fn main() -> std::process::ExitCode {
    #[cfg(all(feature = "heap-profile", target_os = "macos"))]
    heap_profile::start();
    let stamp = kjk_studio::BuildStamp {
        version: env!("KJK_VERSION"),
        git_sha: env!("KJK_GIT_SHA"),
    };
    kjk_studio::run(
        stamp,
        &[
            game_grass::SYSTEM,
            game_effects::SYSTEM,
            game_space::SYSTEM,
            game_water::SYSTEM,
            game_impostors::SYSTEM,
            game_fires::SYSTEM,
            game_sky::SYSTEM,
            game_distance::SYSTEM,
            game_blown_sand::SYSTEM,
            game_heat::SYSTEM,
            game_eyes::SYSTEM,
            game_crowns::SYSTEM,
        ],
    )
}
