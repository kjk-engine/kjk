//! The Game setup of a profile, as `list` answers it (plan section 7.2): the
//! game, Jedi Academy, the game's Override folder and the Steam Workshop
//! items. An AI reads `list` too, so the answer has no folder of this
//! computer in it.

use serde::Serialize;
use vfs::Game;
use vfs::profile::{JediAcademy, Profile};

use crate::Paths;
use crate::issues::wait_for_jedi_academy;

/// The titles of the Steam Workshop items that kjk knows. Steam keeps no
/// title in the files of an item.
const TITLES: [(u64, &str); 1] = [(485_537_937, "The Sith Lords Restored Content Mod (TSLRCM)")];

/// The block `setup` of `list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Setup {
    pub game: GameSetup,
    pub jedi_academy: JediAcademySetup,
    #[serde(rename = "override")]
    pub override_folder: OverrideSetup,
    pub workshop: WorkshopSetup,
}

/// The game of the profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GameSetup {
    /// The game key, `k1` or `tsl`.
    pub game: &'static str,
    /// Whether kjk finds the game on this computer.
    pub installed: bool,
    /// The combat mode of the profile: `ja`, `advanced` or the ID of a mod.
    /// It is `null` when the game's own settings choose the mode.
    pub combat_mode: Option<String>,
}

/// Jedi Academy in the profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JediAcademySetup {
    /// Whether kjk finds Jedi Academy on this computer.
    pub installed: bool,
    /// Whether the profile has Jedi Academy on.
    pub on: bool,
    /// Whether a session of the profile uses Jedi Academy: `on`, `off` when
    /// the profile or `--no-ja` turned it off, or `missing` when kjk cannot
    /// find it.
    pub state: &'static str,
    /// The mods that wait while Jedi Academy is off
    /// ([`wait_for_jedi_academy`]).
    pub mods: Vec<String>,
}

/// The game's `override/` folder in the profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OverrideSetup {
    pub on: bool,
    /// How many files the folder has. It is 0 when the game has no such
    /// folder, or when kjk does not find the game.
    pub files: usize,
}

/// The Steam Workshop items in the profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkshopSetup {
    /// Whether the game reads Steam Workshop items. KOTOR does not.
    pub supported: bool,
    /// Whether the profile loads Steam Workshop items at all.
    pub on: bool,
    /// The installed items, in the order in which they load. The last one
    /// wins.
    pub items: Vec<WorkshopRow>,
}

/// One installed Steam Workshop item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkshopRow {
    /// The item's ID, which the `workshop` commands take.
    pub id: String,
    /// The item's title, when kjk knows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<&'static str>,
    /// Whether the profile has this item on.
    pub on: bool,
    /// Whether the game loads the item. An item that is on does not load
    /// while the Steam Workshop is off, or after the first 30 items that
    /// are on.
    pub loads: bool,
    /// The item's place in the load order. The first item has place 1.
    pub place: usize,
}

/// The Game setup of `profile` on this computer.
pub fn read(paths: &Paths, profile: &Profile) -> Setup {
    let computer = paths.games.now();
    let install = computer.get(profile.game);
    let items = install.map_or_else(Vec::new, |install| install.workshop_in(profile));
    Setup {
        game: GameSetup {
            game: profile.game.key(),
            installed: install.is_some(),
            combat_mode: profile.foundation.chosen_mode().map(str::to_string),
        },
        jedi_academy: JediAcademySetup {
            installed: computer.get(Game::JediAcademy).is_some(),
            on: profile.jedi_academy(JediAcademy::On).is_on(),
            state: match profile.jedi_academy(computer.jedi_academy) {
                JediAcademy::On => "on",
                JediAcademy::Off => "off",
                JediAcademy::Missing => "missing",
            },
            mods: wait_for_jedi_academy(profile, &paths.profiles()),
        },
        override_folder: OverrideSetup {
            on: profile.uses_override(),
            files: install.map_or(0, vfs::Install::override_files),
        },
        workshop: WorkshopSetup {
            supported: profile.game.reads_workshop(),
            on: profile.uses_workshop(),
            items: (1..)
                .zip(items)
                .map(|(place, choice)| WorkshopRow {
                    id: choice.item.id.to_string(),
                    title: (TITLES.iter())
                        .find(|(id, _)| *id == choice.item.id)
                        .map(|(_, title)| *title),
                    on: choice.on,
                    loads: choice.loads,
                    place,
                })
                .collect(),
        },
    }
}
