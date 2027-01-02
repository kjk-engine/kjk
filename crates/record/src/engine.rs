//! The interfaces that the engine itself provides to mods.
//!
//! A mod names them in `[requires].interfaces`, as it names another mod's
//! interface. No mod may provide or replace one of them. The solver takes
//! them as a set of their own ([`EngineInterfaces`]), so they never appear
//! among the mods or the services of a [`crate::SolvedOrder`].

use vfs::Game;
use vfs::profile::JediAcademy;

/// The interface of a profile for KOTOR.
pub const GAME_K1: &str = "game.k1@1";
/// The interface of a profile for KOTOR II.
pub const GAME_TSL: &str = "game.tsl@1";
/// The interface of a session that uses Jedi Academy's assets.
pub const GAME_JA: &str = "game.ja@1";
/// The interface of kjk's real-time combat, which uses Jedi Academy.
pub const COMBAT_REALTIME: &str = "combat.realtime@1";
/// The interface of kjk's Classic combat, which every session has.
pub const COMBAT_CLASSIC: &str = "combat.classic@1";

/// The interfaces that say which game and which combat a session has.
const OF_SESSION: [&str; 5] = [GAME_K1, GAME_TSL, GAME_JA, COMBAT_REALTIME, COMBAT_CLASSIC];

/// The interfaces of the engine that the code of a mod uses, such as those for vehicles and
/// for the tables in a save. Every session has them.
pub const ENGINE_INTERFACES: [&str; 11] = [
    mod_abi::interop::INTEROP_CAPABILITY,
    mod_abi::interop::STORE_CAPABILITY,
    mod_abi::campaign::SYSTEMS_CAPABILITY,
    mod_abi::campaign::ECONOMY_CAPABILITY,
    mod_abi::campaign::WORLD_CAPABILITY,
    mod_abi::vehicle::VEHICLE_CAPABILITY,
    mod_abi::faction::FACTION_CAPABILITY,
    mod_abi::interact::INTERACT_CAPABILITY,
    mod_abi::screens::SCREENS_CAPABILITY,
    mod_abi::space::SPACE_CAPABILITY,
    mod_abi::view_vehicle::VIEW_VEHICLE_CAPABILITY,
];

/// The interfaces of [`ENGINE_INTERFACES`] that a later version of kjk will not have any more, each
/// with that version. When a new version of an interface comes out, the old one stays for at least
/// two years. It is in this list for the whole last release that has it.
const LEAVING: &[(&str, &str)] = &[];

/// What the author of a mod that needs `interfaces` should know about their future.
pub fn leaving(interfaces: &[String]) -> Vec<String> {
    leaving_of(LEAVING, interfaces)
}

/// [`leaving`] with a list of its own, for a check.
pub fn leaving_of(list: &[(&str, &str)], interfaces: &[String]) -> Vec<String> {
    let told = |needed: &String| {
        let (_, version) = list.iter().find(|(name, _)| name == needed)?;
        Some(format!(
            "The mod needs `{needed}`, and kjk {version} will not have it any more. Move the mod to a newer version of `{}`",
            name(needed)
        ))
    };
    interfaces.iter().filter_map(told).collect()
}

/// The interface that says that a session has `game`.
pub fn game_interface(game: Game) -> &'static str {
    match game {
        Game::Kotor1 => GAME_K1,
        Game::Kotor2 => GAME_TSL,
        Game::JediAcademy => GAME_JA,
    }
}

/// An interface's name without its `@<major>` version.
fn name(interface: &str) -> &str {
    interface.split('@').next().unwrap_or(interface)
}

/// Whether only the engine may provide `interface`. The rule covers every
/// version of each name, so that a mod cannot take a version that a later
/// kjk provides.
pub fn is_engine_interface(interface: &str) -> bool {
    (OF_SESSION.iter().chain(&ENGINE_INTERFACES)).any(|known| name(known) == name(interface))
}

/// Whether the engine provides `interface` only while Jedi Academy is on.
pub fn needs_jedi_academy(interface: &str) -> bool {
    matches!(interface, GAME_JA | COMBAT_REALTIME)
}

/// The interfaces that the engine provides to one profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineInterfaces {
    game: Option<Game>,
    jedi_academy: JediAcademy,
}

impl EngineInterfaces {
    /// The interfaces of a profile for `game`, whose sessions have Jedi
    /// Academy in the state `jedi_academy`. No game interface is provided
    /// when `game` is `None`.
    pub fn new(game: impl Into<Option<Game>>, jedi_academy: JediAcademy) -> EngineInterfaces {
        EngineInterfaces {
            game: game.into(),
            jedi_academy,
        }
    }

    pub fn jedi_academy(&self) -> JediAcademy {
        self.jedi_academy
    }

    /// Whether the engine provides `interface`.
    pub fn provides(&self, interface: &str) -> bool {
        interface == COMBAT_CLASSIC
            || ENGINE_INTERFACES.contains(&interface)
            || (needs_jedi_academy(interface) && self.jedi_academy.is_on())
            || (self.game)
                .is_some_and(|game| game != Game::JediAcademy && interface == game_interface(game))
    }
}
