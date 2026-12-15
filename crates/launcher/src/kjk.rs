//! `kjk`: see the library (`src/lib.rs`).

fn main() -> std::process::ExitCode {
    kjk_game::stamp::set(env!("KJK_GIT_SHA"), env!("KJK_VERSION"));
    kjk::run()
}
