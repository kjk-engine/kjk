//! Walking destinations from the KotOR Sandbox catalog. Modules and previews
//! are resolved from the player's installation.

pub struct Destination {
    pub game: vfs::Game,
    pub label: &'static str,
    pub id: &'static str,
    pub module: &'static str,
    pub preview: &'static str,
    pub arrival: Option<&'static str>,
}

pub fn destination_by_id(id: &str) -> Option<&'static Destination> {
    MAPS.iter()
        .flat_map(|(_, destinations)| destinations.iter())
        .find(|entry| entry.id == id)
}

pub fn destination_for_module(module: &str, arrival: Option<&str>) -> Option<&'static Destination> {
    let entries = || {
        MAPS.iter()
            .flat_map(|(_, destinations)| destinations.iter())
    };
    entries()
        .find(|entry| entry.module.eq_ignore_ascii_case(module) && entry.arrival == arrival)
        .or_else(|| entries().find(|entry| entry.id.eq_ignore_ascii_case(module)))
}

type Locations = Vec<(&'static str, Vec<Destination>)>;

pub static MAPS: std::sync::LazyLock<Locations> = std::sync::LazyLock::new(|| {
    let mut maps: Locations = Vec::new();
    for row in include_str!("../../../data/sandbox-areas.txt")
        .lines()
        .skip(1)
    {
        let mut fields = row.split('|');
        let [location, game, label, id, module, preview, arrival] =
            std::array::from_fn(|_| fields.next().expect("missing Sandbox area field"));
        let game = match game {
            "k1" => vfs::Game::Kotor1,
            "tsl" => vfs::Game::Kotor2,
            _ => panic!("unknown Sandbox area game"),
        };
        if maps.last().is_none_or(|(name, _)| *name != location) {
            maps.push((location, Vec::new()));
        }
        maps.last_mut().unwrap().1.push(Destination {
            game,
            label,
            id,
            module,
            preview,
            arrival: (!arrival.is_empty()).then_some(arrival),
        });
    }
    maps
});

/// NPC customization picked by the user, translated to simulation orders by the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Customization {
    pub hp: u16,
    pub fp: u16,
    pub feats: Vec<u16>,
    pub powers: Vec<u16>,
    pub main: Option<String>,
    pub off: Option<String>,
    pub dual: bool,
    pub hostility: Hostility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hostility {
    Keep,
    Friendly,
    Hostile,
}

/// Values supplied by the active mechanics game's class tables and character.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Terminal {
    /// Localized class names in the game's code page, keyed by class row.
    pub choices: Vec<(u8, Vec<u8>)>,
    /// Name of the character's original class.
    pub starting: Vec<u8>,
    /// Name of the second class, if chosen.
    pub second: Option<Vec<u8>>,
    /// Trained secondary classes must be undone before switching.
    pub second_locked: bool,
    /// Total level across all trained classes.
    pub level: u8,
    /// Current alignment and the light-side limit.
    pub alignment: (i32, u8),
}
