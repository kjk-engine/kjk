//! What the launcher's view-layer probes share: the sim's checks and the
//! check that makes one (`sim::probe`), and what a check skipped for a
//! missing install says. The rendering hub's probes make a headless app
//! with what spawning a scene's models needs (`render_hub::scene_app`).

pub use sim::probe::{Checks, check};

/// What a check says when it is skipped because `game` is not installed.
pub fn not_installed(game: vfs::Game) -> String {
    format!("skipped: no KOTOR install (set {} in .env)", game.env_var())
}
