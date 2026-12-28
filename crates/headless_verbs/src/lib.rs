//! The parts of `kjk`'s command line that need neither the game
//! (`crates/game`, `crates/game_render`) nor Bevy's renderer. `crates/kjk`
//! runs them under the same names as before, and an edit here is checked
//! with `cargo check -p headless_verbs`, without the game.
//!
//! A verb belongs here as soon as nothing that it uses needs the game. This
//! crate must never depend on `game`, `game_render` or `bevy`.

#[macro_use]
extern crate outln;

pub mod check;
pub mod fights;
pub mod formats;
mod formats_ja;
pub mod mod_sharing;
pub mod mod_template_art;
pub mod mod_time;
pub mod run_folder;
pub mod scene_log;
pub mod speaker_census;
