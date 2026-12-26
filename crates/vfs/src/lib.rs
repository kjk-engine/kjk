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
pub use sim_files::{BAKED_COLLISION, SimEntry, sim_entry};

/// Whether a lowercased file name is the metadata a file browser leaves in
/// any folder it shows (Finder's, Explorer's): never a game's data.
pub fn system_file(name: &str) -> bool {
    matches!(name, ".ds_store" | "thumbs.db" | "desktop.ini")
}

/// The folders that are never part of a mod, wherever they sit in it: a
/// git repository's, GitHub's, Claude's and kjk Studio's own, and the folder
/// that Finder adds to a `.zip` file.
const NOT_MOD_FOLDERS: [&str; 5] = [".git", ".github", ".claude", ".kjk-studio", "__macosx"];

/// What is not part of a mod only at the top of it. A WASM mod's build writes
/// into `target/`, `kjk mod pack` writes into `dist/`, and `TEMPLATE.md` is the
/// reference that `kjk mod new` writes for the maker of the mod.
const NOT_MOD_AT_TOP: [&str; 3] = ["target/", "dist/", "template.md"];

/// The files that only git reads. Git reads them in every folder.
const GIT_FILES: [&str; 2] = [".gitignore", ".gitattributes"];

/// What [`not_part_of_mod`] leaves out, for a message to a player.
pub const LEFT_OUT_OF_MODS: &str = "system files, .git/, .github/, .gitignore, .gitattributes, .claude/, .kjk-studio/, __MACOSX/, *.ndb files, and target/, dist/ and TEMPLATE.md at the top of the mod";

/// Whether `rel`, a path inside a mod folder with `/` between its parts,
/// is not part of the mod. A folder's path ends with `/`. The files and
/// folders that are not part of a mod are a file browser's system files, the
/// folders and files of git and of the programs in `NOT_MOD_FOLDERS`, what
/// `NOT_MOD_AT_TOP` names, a compiled script's debug notes (`NAME.ndb`), and
/// the `._NAME` files that macOS writes beside a file on another system's
/// disk. Walks of a mod folder skip them, and `kjk mod verify` refuses an
/// archive that has them. A walk of a game install never uses this rule.
pub fn not_part_of_mod(rel: &str) -> bool {
    let rel = rel.replace('\\', "/").to_ascii_lowercase();
    let at_top = |own: &&str| match own.ends_with('/') {
        true => rel.starts_with(*own),
        false => rel == **own,
    };
    if NOT_MOD_AT_TOP.iter().any(at_top) {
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
    system_file(name)
        || GIT_FILES.contains(&name)
        || name.ends_with(".ndb")
        || name.starts_with("._")
}

/// Whether the file or folder `path`, whose path inside its mod folder is
/// `rel`, is left out of the mod: it is not part of a mod
/// ([`not_part_of_mod`]), or it is the `target/` folder that a Rust crate in
/// the mod builds into, beside its `Cargo.toml`.
pub fn left_out_of_mod(path: &std::path::Path, rel: &str) -> bool {
    let target = rel.ends_with('/') && path.file_name().is_some_and(|name| name == "target");
    (target && path.with_file_name("Cargo.toml").is_file()) || not_part_of_mod(rel)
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
