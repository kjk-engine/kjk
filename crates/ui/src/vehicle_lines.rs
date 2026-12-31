//! The parts of the game's own display of a vehicle, and what mods change about them.
//!
//! The parts are the controls of `data/ui/layouts/vehicle_lines.toml`. A mod takes parts out, moves
//! them or adds controls of its own with the override `ui/vehicle_lines.toml`. The crate
//! `game_vehicles` writes the words of the parts, and `OverPlay` draws the controls that mods add.

use std::sync::Arc;

use fmt_odyssey::gui::{Control, Gui};

/// The name of the layout.
pub const LAYOUT: &str = "vehicle_lines";
/// The layout of the game.
pub(crate) const TEXT: &str = include_str!("../../../data/ui/layouts/vehicle_lines.toml");

/// A part of the display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    /// The speed.
    Speed,
    /// The journey of a ship. It takes the place of the speed while the ship is on its way.
    Journey,
    /// The journey that the pilot can choose, and its keys.
    Trip,
    /// The shields, once one of them was hit.
    Shields,
    /// The hull, once it was hit.
    Hull,
    /// How the power is shared.
    Power,
    /// The parts that have a key, and when they are ready.
    Keys,
    /// The parts that do not work.
    Faults,
    /// What the squad does.
    Squad,
    /// What the helmsman does.
    Helm,
    /// The missiles that follow the vehicle.
    Missiles,
    /// An enemy jams the missiles of the seat.
    Jammed,
    /// The stamina of a mount.
    Stamina,
    /// The lines over the speed: ports, tow lines, objects nearby and escape pods.
    Dock,
    /// What the player is told for some seconds, such as why a jump was refused.
    Message,
    /// The free seat or the damaged part in front of a character on foot.
    Seat,
    /// The marks over the picture: where the guns point, and the names of ships.
    Marks,
}

impl Part {
    pub const ALL: [Self; 17] = [
        Self::Speed,
        Self::Journey,
        Self::Trip,
        Self::Shields,
        Self::Hull,
        Self::Power,
        Self::Keys,
        Self::Faults,
        Self::Squad,
        Self::Helm,
        Self::Missiles,
        Self::Jammed,
        Self::Stamina,
        Self::Dock,
        Self::Message,
        Self::Seat,
        Self::Marks,
    ];

    /// The tag of its control.
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Speed => "LBL_SPEED",
            Self::Journey => "LBL_JOURNEY",
            Self::Trip => "LBL_TRIP",
            Self::Shields => "LBL_SHIELDS",
            Self::Hull => "LBL_HULL",
            Self::Power => "LBL_POWER",
            Self::Keys => "LBL_KEYS",
            Self::Faults => "LBL_FAULTS",
            Self::Squad => "LBL_SQUAD",
            Self::Helm => "LBL_HELM",
            Self::Missiles => "LBL_MISSILES",
            Self::Jammed => "LBL_JAMMED",
            Self::Stamina => "LBL_STAMINA",
            Self::Dock => "LBL_DOCK",
            Self::Message => "LBL_MESSAGE",
            Self::Seat => "LBL_SEAT",
            Self::Marks => "LBL_MARKS",
        }
    }
}

/// Where a part is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Place {
    /// One of the lines in the middle of the screen, as the game has it.
    #[default]
    Column,
    /// A mod has moved it.
    At(Spot),
    /// A mod has taken it out.
    Hidden,
}

/// The place and the look of a part that a mod has moved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    /// The left and the top of its words, as shares of the layout's frame.
    pub at: [f32; 2],
    /// How many times as large as usual the words are.
    pub size: f32,
    pub color: Option<[f32; 3]>,
}

/// The display as the mods have it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VehicleLines {
    /// In the order of [`Part::ALL`].
    places: [Place; Part::ALL.len()],
    /// The controls that mods have added.
    pub added: Option<Arc<Gui>>,
}

impl VehicleLines {
    /// `own` is the layout of the game, and `gui` is the same with the changes of the mods.
    pub(crate) fn of(own: &Gui, mut gui: Gui) -> Self {
        let place = |part: Part| {
            let Some(now) = gui.find(part.tag()) else {
                return Place::Hidden;
            };
            let corner = |control: &Control| [control.extent.left, control.extent.top];
            if own.find(part.tag()).map(corner) == Some(corner(now)) {
                return Place::Column;
            }
            let ([left, top], (width, height)) = (corner(now), gui.frame());
            Place::At(Spot {
                at: [left as f32 / width as f32, top as f32 / height as f32],
                size: now.own.text_size.unwrap_or(1.0),
                color: now.text.as_ref().and_then(|text| text.color),
            })
        };
        let places = Part::ALL.map(place);
        gui.controls
            .retain(|control| own.find(&control.tag).is_none());
        let added = (!gui.controls.is_empty()).then(|| Arc::new(gui));
        Self { places, added }
    }

    pub fn place(&self, part: Part) -> Place {
        let nth = Part::ALL.iter().position(|own| *own == part);
        nth.map_or(Place::Column, |nth| self.places[nth])
    }
}
