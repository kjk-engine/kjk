//! The numbers of item models. KOTOR finds the model and the icon of an item
//! by the item's class and a number, such as `w_lghtsbr_143`. Two mods that
//! use the same number replace each other's models. `kjk mod new` picks a
//! number that nothing else uses, and `kjk mod check` finds a number that is
//! taken.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::Arc;

use fmt_odyssey::ResType;
use kjk_game::installs::{self, Install};
use mod_manager::{Paths, store};
use record::ModManifest;
use vfs::kjkm::KjkmArchive;
use vfs::profile::{LayerKind, Profile};
use vfs::{DirIndex, Discovery, Game};

/// The numbers that a new model gets. The games' own models stay below 100.
/// The number of an item is one byte in the games' files, so 255 is the
/// highest.
pub const MODELS: RangeInclusive<u16> = 101..=255;

/// The numbers that new clothes get. The number of a body picture has two
/// digits, and the games' own pictures stay at 10 and below.
pub const CLOTHES: RangeInclusive<u16> = 11..=99;

/// Who has a file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    /// The game's own files, its Override folder or a Workshop item.
    Game,
    /// The mod with this name in the profile, or this ID in My mods.
    Mod(String),
}

/// The names of the files that already exist, without their endings, and who
/// has them.
#[derive(Clone, Debug, Default)]
pub struct Taken(BTreeMap<String, BTreeSet<Owner>>);

impl Taken {
    /// Reads the names in the active profile of `game` and in the projects in
    /// My mods. The mod `id` is left out, because it does not get in its own
    /// way. A profile that does not open leaves the game's own names, and
    /// without the game only the names of the mods are known.
    pub fn read(discovery: &Discovery, paths: Option<&Paths>, game: Game, id: &str) -> Taken {
        let mut taken = Taken::default();
        let profile = paths.and_then(|paths| active_profile(paths, game));
        let opened = players_game(discovery, paths, game, Some(id)).ok();
        let base = opened
            .as_ref()
            .and_then(|played| played.install.base().ok());
        if let Some(base) = base {
            for ((name, _), resolved) in base.all() {
                let others = resolved.shadowed.iter().map(|(layer, _)| *layer);
                for layer in std::iter::once(resolved.layer).chain(others) {
                    let named = mod_manager::issues::mod_layer_of(layer);
                    taken.note(
                        name,
                        named.map_or(Owner::Game, |name| Owner::Mod(name.into())),
                    );
                }
            }
        }
        let Some(paths) = paths else {
            return taken;
        };
        // The mods that are off in the profile can come back.
        for layer in profile.iter().flat_map(|profile| &profile.layers) {
            if let Some(path) = &layer.path
                && !layer.enabled
                && layer.name != id
            {
                let path = paths.profiles().join(path);
                taken.note_all(names_in(&path), &layer.name);
            }
        }
        for entry in std::fs::read_dir(&paths.projects).into_iter().flatten() {
            let Ok(entry) = entry else { continue };
            let manifest = ModManifest::from_file(&entry.path().join("mod.toml"));
            if let Ok(manifest) = manifest
                && manifest.game == game
                && manifest.id != id
            {
                taken.note_all(names_in(&entry.path()), &manifest.id);
            }
        }
        taken
    }

    /// Remembers that `owner` has a file called `name`.
    pub fn note(&mut self, name: &str, owner: Owner) {
        let owners = self.0.entry(name.to_ascii_lowercase()).or_default();
        owners.insert(owner);
    }

    fn note_all(&mut self, names: Vec<String>, owner: &str) {
        for name in names {
            self.note(&name, Owner::Mod(owner.to_string()));
        }
    }

    /// Who has a file with the name `name`.
    pub fn owners(&self, name: &str) -> impl Iterator<Item = &Owner> {
        self.0.get(name).into_iter().flatten()
    }

    /// The other mods that have a file with the name `name`.
    pub fn mods(&self, name: &str) -> Vec<&str> {
        let named = |owner| match owner {
            &Owner::Game => None,
            Owner::Mod(name) => Some(name.as_str()),
        };
        self.owners(name).filter_map(named).collect()
    }

    /// A number in `numbers` for which nobody has any of the names that
    /// `named` makes from it. The search starts at a place that depends on
    /// the mod's ID, so that two people who each make a mod seldom get the
    /// same number.
    pub fn free(
        &self,
        numbers: RangeInclusive<u16>,
        id: &str,
        named: &dyn Fn(u16) -> Vec<String>,
    ) -> Option<u16> {
        let (first, count) = (*numbers.start(), numbers.len() as u64);
        let hash = blake3::hash(id.as_bytes());
        let start = hash.as_bytes().iter().fold(0u64, |sum, byte| {
            sum.wrapping_mul(256).wrapping_add(u64::from(*byte))
        });
        (0..count)
            .map(|step| first + ((start % count + step) % count) as u16)
            .find(|number| named(*number).iter().all(|name| !self.0.contains_key(name)))
    }
}

/// The names of the model and the icon of the item class `class` with the
/// number `number`.
pub fn model_and_icon(class: &str, number: u16) -> Vec<String> {
    let model = asset_odyssey::item::model_name(class, i64::from(number));
    let icon = format!("i{model}");
    vec![model, icon]
}

/// The game as its player has it.
pub struct Played {
    pub install: Arc<Install>,
    /// Why the mods of the active profile are missing, when they are.
    pub profile_error: Option<String>,
}

/// Opens `game` with the mods of its active profile, without the mod `id`. A
/// profile that does not open leaves the game without its mods.
pub fn players_game(
    discovery: &Discovery,
    paths: Option<&Paths>,
    game: Game,
    id: Option<&str>,
) -> Result<Played, String> {
    let profile = paths.and_then(|paths| Some((paths, active_profile(paths, game)?)));
    let mut profile_error = None;
    if let Some((paths, profile)) = profile {
        let profile = match id {
            Some(id) => without(&profile, id),
            None => profile,
        };
        match open(discovery, paths, &profile) {
            Ok(install) => {
                return Ok(Played {
                    install,
                    profile_error,
                });
            }
            Err(error) => profile_error = Some(error),
        }
    }
    Ok(Played {
        install: installs::open(discovery, game)?,
        profile_error,
    })
}

/// Opens `game` as it was sold, without the `override` folder and without the
/// Steam Workshop.
pub fn sold_game(discovery: &Discovery, paths: &Paths, game: Game) -> Result<Arc<Install>, String> {
    let mut profile = Profile::stock("game", game);
    for layer in &mut profile.layers {
        layer.enabled = layer.kind == LayerKind::Install;
    }
    open(discovery, paths, &profile)
}

/// The active profile of `game`, unless it is missing or damaged.
fn active_profile(paths: &Paths, game: Game) -> Option<Profile> {
    let settings = store::read_settings(paths).ok()?;
    store::read_profile(paths, &store::active_in(&settings, game)?).ok()
}

fn without(profile: &Profile, id: &str) -> Profile {
    let mut profile = profile.clone();
    profile
        .layers
        .retain(|layer| layer.kind.is_foundation() || layer.name != id);
    profile
}

/// Opens the game of `profile` with the profile's mods. `profile` is one of
/// the mod manager's profiles.
pub fn open(
    discovery: &Discovery,
    paths: &Paths,
    profile: &Profile,
) -> Result<Arc<Install>, String> {
    let loaded = kjk_game::profile::LoadedProfile::from_profile_here(
        profile.clone(),
        Some(&paths.profiles()),
        kjk_game::jedi_academy_here(discovery),
    )?;
    installs::open_with_profile(discovery, loaded.profile.game, &loaded, None)
}

/// The names of the game files in the mod at `path`, a folder or a `.kjkmod`,
/// without their endings. They include the files that kjk makes from the
/// sources of the mod.
fn names_in(path: &Path) -> Vec<String> {
    let (files, made) = if path.is_dir() {
        let Ok(index) = DirIndex::of_mod_folder(path) else {
            return Vec::new();
        };
        let made: Vec<String> = mod_assets::Sources::of(&index)
            .convert
            .iter()
            .flat_map(mod_assets::Source::outputs)
            .collect();
        (index.iter().map(|(rel, _)| rel.to_string()).collect(), made)
    } else {
        let archive = KjkmArchive::open(path);
        let entries = archive.iter().flat_map(|archive| archive.entries());
        (
            entries.map(|entry| entry.path.clone()).collect(),
            Vec::new(),
        )
    };
    let files: Vec<String> = files;
    let names = files.into_iter().chain(made).filter_map(|rel| {
        let file = rel.rsplit('/').next().unwrap_or(&rel);
        let (stem, ending) = file.rsplit_once('.')?;
        ResType::from_extension(&ending.to_ascii_lowercase())?;
        Some(stem.to_string())
    });
    names.collect()
}
