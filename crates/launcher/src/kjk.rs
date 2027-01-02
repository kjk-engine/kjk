//! `kjk`: runs its library (`crates/kjk`) with the rendering systems in
//! crates of their own, which only the programs depend on.

fn main() -> std::process::ExitCode {
    let stamp = kjk::BuildStamp {
        version: env!("KJK_VERSION"),
        git_sha: env!("KJK_GIT_SHA"),
    };
    kjk::run(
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
