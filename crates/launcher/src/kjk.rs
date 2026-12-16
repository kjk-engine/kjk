//! `kjk`: runs its library (`crates/kjk`) with the rendering systems in
//! crates of their own, which only the programs depend on.

fn main() -> std::process::ExitCode {
    kjk::run(&[game_grass::SYSTEM])
}
