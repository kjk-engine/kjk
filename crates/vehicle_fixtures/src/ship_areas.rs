//! What the checks in `vehicle_probes::ship_areas` and in other crates begin with.

use crate::CELL as SPACE;
use crate::COURIER;
use crate::Drive;
use crate::boarding::stand_at;
use crate::docks::level_of;
use crate::ground;
use crate::guns::put_as;
use crate::ports::STATION;
use crate::ports::area;
use crate::ramps::Place;
use crate::traffic::catalogs;
use crate::travel::GUEST;
use crate::travel::PILOT;
use crate::travel::Trip;
use sim::action::Action;
use sim::module::{ObjectData, Placement};
use sim::script::Library;
use sim::{Command, Level, Seat, TickInput, buttons};
use sim_core::universe::{CellFrame, FrameMotion};
use sim_core::{CellId, CellKind, SimId};
use sim_world::combat::sheet::Sheet;
use sim_world::object::ObjectKind;
use std::sync::{Arc, OnceLock};

pub const DECKS: &str = r#"
[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields.inside]
rooms = { clear = true }
doorways = []
windows = []
furniture = []

[records.fields.inside.area]
module = "Deck"
more = ["hold"]
at = [40.0, 20.0, 1.0]
facing_deg = 90.0

[records.fields.inside.area.doors]
airlock = { module = "hold", tag = "wp_lock" }
ramp = { at = [46.0, 30.0, 0.0], facing_deg = 180.0 }
"#;

/// The cells of the two areas.
pub const DECK: CellId = CellId(22);

pub const HOLD: CellId = CellId(23);

/// In front of the ramp's door in the area, and behind this door.
pub const AT_RAMP: [f32; 2] = [44.0, 30.0];

pub const OUT_OF_DECK: [f32; 2] = [47.0, 30.0];

/// The airlock in the hold. People come in along the X axis.
pub const LOCK_AT: [f32; 2] = [12.0, 8.0];

/// Where the ship stands in the field. Its ramp reaches the ground 3 m in front of the middle and
/// 4.2 m to the left.
pub const SHIP_AT: [f32; 2] = [20.0, 0.0];

pub const BESIDE_RAMP: [f32; 2] = [23.0, 9.0];

pub const UP_RAMP: [f32; 2] = [23.0, 3.5];

/// A chest and somebody who stands beside it, by their tags. They are far away from the seats.
pub const CHEST: &str = "deck_chest";

pub const MECHANIC: &str = "deck_mechanic";

/// The scripts of the deck. The first one writes something down 5 s later, and the second one
/// lets its caller go to an area that nobody has.
pub const LATE: &str = "deck_late";

pub const LEAVES: &str = "deck_leaves";

pub const SCRIPTS: [(&str, &str); 2] = [
    (LATE, r#"DelayCommand(5.0, Text("late", "ran"));"#),
    (LEAVES, r#"StartNewModule("attic");"#),
];

/// The level of the area `cell` of the ship.
pub fn deck(space: &Level, cell: CellId) -> Level {
    match cell {
        HOLD => area(space, "hold", &[("wp_lock", LOCK_AT, 0.0)]),
        _ => furnished(area(space, "deck", &[])),
    }
}

/// The deck with what is in it.
pub fn furnished(level: Level) -> Level {
    // The scripts are compiled once, because the checks make this level very often.
    static LIBRARY: OnceLock<Option<Arc<Library>>> = OnceLock::new();
    let library = LIBRARY.get_or_init(|| crate::scripts::library(&SCRIPTS).ok().map(Arc::new));
    let (Some(library), Ok(mut module)) = (library, crate::empty_module()) else {
        return level;
    };
    module.name = "deck".to_string();
    let waypoint = ObjectData {
        kind: ObjectKind::Waypoint,
        tag: "wp_other".to_string(),
        ..ObjectData::unknown("wp_other", [0.0; 3], 0.0)
    };
    let chest = ObjectData {
        kind: ObjectKind::Placeable,
        tag: CHEST.to_string(),
        ..ObjectData::unknown(CHEST, [100.0, 100.0, 0.0], 0.0)
    };
    let mechanic = ObjectData {
        sheet: Some(Sheet::commoner()),
        tag: MECHANIC.to_string(),
        ..ObjectData::unknown(MECHANIC, [103.0, 100.0, 0.0], 0.0)
    };
    let all = [waypoint, chest, mechanic].map(Placement::Own);
    module.placements.extend(all);
    level.with_module(module).with_scripts(Arc::clone(library))
}

pub fn text() -> String {
    [crate::ports::TEXT, DECKS].concat()
}

impl Trip {
    /// Two players in the seats of a courier near the station. Nobody made an inside for it.
    pub fn in_seats() -> Result<Self, String> {
        let away_m = [400.0, 0.0, 0.0];
        let (drive, universe, ship) =
            Self::begin_in_traffic(catalogs(&text())?, away_m, |level| level)?;
        let mut trip = Self::over(drive, universe, (ship, STATION), true);
        trip.sits_down(&[PILOT, GUEST])?;
        trip.asks_for_decks()
    }

    /// The same two players in a courier that stands in the field.
    pub fn on_ground() -> Result<Self, String> {
        Self::on_ground_with(&text())
    }

    /// The same with the records `text`.
    pub fn on_ground_with(text: &str) -> Result<Self, String> {
        let (vehicles, universe) = catalogs(text)?;
        let universe = Arc::new(universe);
        let level = level_of("field", ground(), &Arc::new(vehicles));
        let level = level.with_universe(Arc::clone(&universe));
        let mut drive = Drive::among_cells(5, level, CellFrame::root(SPACE), 2)?;
        let [x, y] = SHIP_AT;
        let ship = put_as(&mut drive, COURIER, [x, y, 3.0], (0.0, [0.0; 3]), |_| {})?;
        for (seat, side) in [(PILOT, 4.0), (GUEST, -4.0)] {
            stand_at(&mut drive, seat, (SPACE, [x + 6.5, y + side, 0.0]))?;
        }
        let mut trip = Self::over(drive, universe, (ship, STATION), true);
        trip.sits_down(&[PILOT, GUEST])?;
        let down = Command {
            up: -127,
            ..Command::default()
        };
        trip.fly(down, 1.5)?;
        trip.asks_for_decks()
    }

    /// The players `who` take the seats with the same numbers.
    pub fn sits_down(&mut self, who: &[Seat]) -> Result<(), String> {
        let vehicle = self.ship;
        let mut input = TickInput::default();
        for &player in who {
            let seat = player.0;
            input.act(player, Action::EnterSeat { vehicle, seat });
        }
        self.tick(&input)?;
        let craft = self.drive.universe.craft(vehicle).ok_or("no ship")?;
        let seats = craft.seats.ok_or("the ship has no seats")?;
        match seats.0[..2].iter().all(|seat| seat.occupant.is_some()) {
            true => Ok(()),
            false => Err("a player does not get into a seat".into()),
        }
    }

    /// The host can load areas from now on, and the universe looks at its ships.
    pub fn asks_for_decks(mut self) -> Result<Self, String> {
        self.drive.universe.set_moves_players(true);
        self.fly(Command::default(), 1.5)?;
        Ok(self)
    }

    /// Two players beside a ship get into it, and the host loads its areas. The second player
    /// stands up in the deck then.
    pub fn goes_into_deck(mut self) -> Result<Self, String> {
        self.sits_down(&[PILOT, GUEST])?;
        let mut trip = self.asks_for_decks()?;
        trip.opens(DECK)?;
        trip.opens(HOLD)?;
        trip.fly(Command::default(), 1.5)?;
        match trip.guest_stands_up()? {
            (DECK, _) => Ok(trip),
            (cell, _) => Err(format!("the second player is in cell {}", cell.0)),
        }
    }

    pub fn wanted(&self) -> Vec<String> {
        self.drive.universe.wanted_modules()
    }

    /// The ship that the area `cell` follows.
    pub fn leader(&self, cell: CellId) -> Option<SimId> {
        let frame = self.drive.universe.frames().get(&cell)?;
        match frame.motion {
            FrameMotion::Anchored { entity, .. } if frame.kind == CellKind::Interior => {
                Some(entity)
            }
            _ => None,
        }
    }

    /// The second player leaves the seat, if there is room. The key has to be up before.
    pub fn guest_stands_up(&mut self) -> Result<Place, String> {
        for buttons in [0, buttons::USE, 0] {
            let mut input = TickInput::default();
            input.insert(PILOT, Command::default());
            let command = Command {
                buttons,
                ..Command::default()
            };
            input.insert(GUEST, command);
            self.tick(&input)?;
        }
        self.fly(Command::default(), 0.3)?;
        self.guest_place()
    }

    /// The second player goes down the ramp of the ship and in again.
    pub fn goes_out(
        &mut self,
        between: impl Fn(&mut Self) -> Result<(), String>,
    ) -> Result<[Place; 3], String> {
        self.opens(DECK)?;
        self.fly(Command::default(), 1.5)?;
        between(self)?;
        let up = self.guest_stands_up()?;
        between(self)?;
        self.walks(AT_RAMP)?;
        let outside = self.walks(OUT_OF_DECK)?;
        between(self)?;
        self.walks(BESIDE_RAMP)?;
        between(self)?;
        let inside = self.walks(UP_RAMP)?;
        between(self)?;
        Ok([up, outside, inside])
    }
}
