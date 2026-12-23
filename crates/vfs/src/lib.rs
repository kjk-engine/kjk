//! Game installs on disk: finding them, telling them apart, and looking files
//! up without caring about case. Installs are only ever read.

pub mod archive;
pub mod check_time;
pub mod chitin;
mod dir_index;
mod discover;
pub mod fingerprint;
pub mod ja;
pub mod kjkm;
pub mod lent;
pub mod mod_layer;
#[cfg(feature = "probes")]
pub mod probes;
pub mod profile;
pub mod provider;
pub mod resolver;
pub mod rows;
mod sim_files;

pub use dir_index::{CaseCollision, DirIndex, FileCopy, WorkshopFolder};
pub use discover::{
    Discovery, Install, JA_MOD_VAR, MAX_WORKSHOP_ITEMS, MovieDuels, ProfileWorkshopItem, Refusal,
    Source, Store, WORKSHOP_VAR, WorkshopItem, WorkshopItems, discover, install_at,
    movie_duels_archive, steam_libraries,
};
pub use provider::ResourceProvider;
pub use sim_files::{SimEntry, sim_entry};

/// Whether a lowercased file name is the metadata a file browser leaves in
/// any folder it shows (Finder's, Explorer's): never a game's data.
pub fn system_file(name: &str) -> bool {
    matches!(name, ".ds_store" | "thumbs.db" | "desktop.ini")
}

/// The folders that are never part of a mod, wherever they sit in it: a
/// git repository's, Claude's and kjk Studio's own.
const NOT_MOD_FOLDERS: [&str; 3] = [".git", ".claude", ".kjk-studio"];

/// Whether `rel`, a path inside a mod folder with `/` between its parts,
/// is not part of the mod. A folder's path ends with `/`. The files and
/// folders that are not part of a mod are a file browser's system files,
/// the folders `.git/`, `.claude/` and `.kjk-studio/`, a `target/` folder at
/// the top of the mod (where a WASM mod's build writes), and a compiled
/// script's debug notes (`NAME.ndb`). Walks of a mod folder skip them, and
/// `kjk mod verify` refuses an archive that has them. A walk of a game
/// install never uses this rule.
pub fn not_part_of_mod(rel: &str) -> bool {
    let rel = rel.replace('\\', "/").to_ascii_lowercase();
    if rel.starts_with("target/") {
        return true;
    }
    // A git submodule has a `.git` file in place of the folder.
    if rel.split('/').any(|part| NOT_MOD_FOLDERS.contains(&part)) {
        return true;
    }
    let name = match rel.strip_suffix('/') {
        Some(_) => "",
        None => rel.rsplit('/').next().unwrap_or(&rel),
    };
    system_file(name) || name.ends_with(".ndb")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Game {
    Kotor1,
    Kotor2,
    JediAcademy,
}

impl Game {
    pub const ALL: [Game; 3] = [Game::Kotor1, Game::Kotor2, Game::JediAcademy];

    /// The `.env` / environment variable that points at this game's install.
    pub fn env_var(self) -> &'static str {
        match self {
            Game::Kotor1 => "KJK_KOTOR1",
            Game::Kotor2 => "KJK_KOTOR2",
            Game::JediAcademy => "KJK_JA",
        }
    }

    /// The game's Steam app id: the name of its Workshop content folder.
    pub fn steam_app_id(self) -> u32 {
        match self {
            Game::Kotor1 => 32370,
            Game::Kotor2 => 208580,
            Game::JediAcademy => 6020,
        }
    }

    /// Whether the game's executable loads the Steam Workshop items it is
    /// subscribed to: TSL's does (`LoadSteamMods`); K1's has no Workshop.
    pub fn reads_workshop(self) -> bool {
        self == Game::Kotor2
    }

    /// Short name used on the command line.
    pub fn key(self) -> &'static str {
        match self {
            Game::Kotor1 => "k1",
            Game::Kotor2 => "tsl",
            Game::JediAcademy => "ja",
        }
    }

    pub fn from_key(key: &str) -> Option<Game> {
        Game::ALL
            .into_iter()
            .find(|game| game.key().eq_ignore_ascii_case(key))
    }
}
