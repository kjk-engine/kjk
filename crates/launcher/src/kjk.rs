//! `kjk`: runs its library (`crates/kjk`) with the rendering systems in
//! crates of their own, which only the programs depend on.

mod body_tools;

fn main() -> std::process::ExitCode {
    let stamp = kjk::BuildStamp {
        version: env!("KJK_VERSION"),
        git_sha: env!("KJK_GIT_SHA"),
    };
    body_fit::install(&body_motion::install::BODIES);
    kjk::body_verbs::install(&body_tools::TOOLS);
    kjk::run(stamp, &[game_grass::SYSTEM, game_effects::SYSTEM])
}
