//! Checks of ships whose inside is an area of the game (`vehicle_api::records::InsideArea`).
//!
//! The inside of the courier is the area `deck` in these checks, and the airlock of the ship is in
//! a second area, the `hold`. The universe asks the host for these areas and lets them follow the
//! ship. The front of the ship is not along the same axis in the ship and in the area.

use std::sync::{Arc, OnceLock};

use record::parse_record_toml;
use sim::action::Action;
use sim::module::{ObjectData, Placement};
use sim::probe::{Checks, check};
use sim::script::Library;
use sim::{Command, Level, Seat, TickInput, UniverseRecording, buttons};
use sim_core::universe::{CellFrame, FrameMotion};
use sim_core::{CellId, CellKind, SimId};
use sim_world::combat::sheet::Sheet;
use sim_world::object::ObjectKind;
use vehicle_api::records::AreaDoor;

use crate::boarding::stand_at;
use crate::docks::level_of;
use crate::guns::put_as;
use crate::openings;
use crate::ports::{HALL, STATION, area};
use crate::ramps::Place;
use crate::traffic::catalogs;
use crate::travel::{GUEST, PILOT, Trip, level_for};
use crate::{CELL as SPACE, COURIER, Drive, checked, ground};

pub(crate) const DECKS: &str = r#"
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
pub(crate) const DECK: CellId = CellId(22);
pub(crate) const HOLD: CellId = CellId(23);

/// Where the second player stands after leaving the seat of the copilot, in the area.
const AT_SEAT: [f32; 3] = [40.6, 25.4, 0.0];

/// In front of the ramp's door in the area, and behind this door.
const AT_RAMP: [f32; 2] = [44.0, 30.0];
const OUT_OF_DECK: [f32; 2] = [47.0, 30.0];

/// The airlock in the hold. People come in along the X axis.
const LOCK_AT: [f32; 2] = [12.0, 8.0];
const OUT_OF_HOLD: [f32; 2] = [11.0, 8.0];

/// Where the ship stands in the field. Its ramp reaches the ground 3 m in front of the middle and
/// 4.2 m to the left.
const SHIP_AT: [f32; 2] = [20.0, 0.0];
const BESIDE_RAMP: [f32; 2] = [23.0, 9.0];
const UP_RAMP: [f32; 2] = [23.0, 3.5];

/// The cell of the area `module`, if it is one of the two.
pub(crate) fn deck_named(module: &str) -> Option<CellId> {
    match module {
        "deck" => Some(DECK),
        "hold" => Some(HOLD),
        _ => None,
    }
}

/// A chest and somebody who stands beside it, by their tags. They are far away from the seats.
pub(crate) const CHEST: &str = "deck_chest";
const MECHANIC: &str = "deck_mechanic";

/// The scripts of the deck. The first one writes something down 5 s later, and the second one
/// lets its caller go to an area that nobody has.
pub(crate) const LATE: &str = "deck_late";
pub(crate) const LEAVES: &str = "deck_leaves";
const SCRIPTS: [(&str, &str); 2] = [
    (LATE, r#"DelayCommand(5.0, Text("late", "ran"));"#),
    (LEAVES, r#"StartNewModule("attic");"#),
];

/// The level of the area `cell` of the ship.
pub(crate) fn deck(space: &Level, cell: CellId) -> Level {
    match cell {
        HOLD => area(space, "hold", &[("wp_lock", LOCK_AT, 0.0)]),
        _ => furnished(area(space, "deck", &[])),
    }
}

/// The deck with what is in it.
fn furnished(level: Level) -> Level {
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

fn text() -> String {
    [crate::ports::TEXT, DECKS].concat()
}

/// Whether somebody is in the cell `cell` within 1.5 m of `at`.
fn is_near((home, at): Place, (cell, wanted): (CellId, [f32; 3])) -> bool {
    let off = std::array::from_fn(|axis| at[axis] - wanted[axis]);
    home == cell && crate::length(off) < 1.5
}

impl Trip {
    /// Two players in the seats of a courier near the station. Nobody made an inside for it.
    fn in_seats() -> Result<Self, String> {
        let away_m = [400.0, 0.0, 0.0];
        let (drive, universe, ship) =
            Self::begin_in_traffic(catalogs(&text())?, away_m, |level| level)?;
        let mut trip = Self::over(drive, universe, (ship, STATION), true);
        trip.sits_down(&[PILOT, GUEST])?;
        trip.asks_for_decks()
    }

    /// The same two players in a courier that stands in the field.
    fn on_ground() -> Result<Self, String> {
        Self::on_ground_with(&text())
    }

    /// The same with the records `text`.
    fn on_ground_with(text: &str) -> Result<Self, String> {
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
    fn sits_down(&mut self, who: &[Seat]) -> Result<(), String> {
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
    fn asks_for_decks(mut self) -> Result<Self, String> {
        self.drive.universe.set_moves_players(true);
        self.fly(Command::default(), 1.5)?;
        Ok(self)
    }

    /// Two players beside a ship get into it, and the host loads its areas. The second player
    /// stands up in the deck then.
    pub(crate) fn goes_into_deck(mut self) -> Result<Self, String> {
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

    fn wanted(&self) -> Vec<String> {
        self.drive.universe.wanted_modules()
    }

    /// The ship that the area `cell` follows.
    fn leader(&self, cell: CellId) -> Option<SimId> {
        let frame = self.drive.universe.frames().get(&cell)?;
        match frame.motion {
            FrameMotion::Anchored { entity, .. } if frame.kind == CellKind::Interior => {
                Some(entity)
            }
            _ => None,
        }
    }

    /// The second player leaves the seat, if there is room. The key has to be up before.
    fn guest_stands_up(&mut self) -> Result<Place, String> {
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
    fn goes_out(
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

fn said(places: &[Place]) -> String {
    let each = (places.iter()).map(|(cell, at)| format!("{at:.2?} in {}", cell.0));
    each.collect::<Vec<_>>().join(", at ")
}

/// The second player stands up in the area while the ship flies, and sits down again.
fn flies() -> Result<String, String> {
    let mut trip = Trip::in_seats()?;
    let asked = trip.wanted();
    let (early, _) = trip.guest_stands_up()?;
    trip.opens(DECK)?;
    trip.fly(Command::default(), 1.5)?;
    let follows = trip.leader(DECK) == Some(trip.ship);
    // The host stores an area that nobody asks for, so the ship asks for one that runs too.
    let still = trip.wanted();
    let up = trip.guest_stands_up()?;
    trip.fly(crate::ahead(1.0), 2.0)?;
    let after = trip.guest_place()?;
    trip.walks([40.0, 10.0])?;
    trip.walks([AT_SEAT[0], AT_SEAT[1]])?;
    trip.sits_down(&[GUEST])?;
    trip.is_steered()?;
    let (home, _) = trip.guest_place()?;
    check(
        asked == ["deck"]
            && still == asked
            && early == SPACE
            && follows
            && is_near(up, (DECK, AT_SEAT))
            && is_near(after, up)
            && home == SPACE,
        format!(
            "the ship asks for {asked:?} and later for {still:?}. The area follows the ship: {follows}. The second player stays in the seat before it runs: {}. After that they stand at {}. They sit in the ship again: {}. {}",
            early == SPACE,
            said(&[up, after]),
            home == SPACE,
            trip.around_guest()
        ),
    )
}

/// The ship stands on the ground, and its ramp leads out of the area.
fn over_the_ramp() -> Result<String, String> {
    let mut trip = Trip::on_ground()?;
    let asked = trip.wanted();
    let before = trip.doors();
    let [up, outside, inside] = trip.goes_out(|_| Ok(()))?;
    let ramps = trip.doors();
    let [x, y] = SHIP_AT;
    check(
        asked == ["deck"]
            && [before, ramps] == [0, 1]
            && is_near(up, (DECK, AT_SEAT))
            && is_near(outside, (SPACE, [x + 3.0, y + 4.7, 0.0]))
            && is_near(inside, (DECK, [45.4, 30.0, 0.0])),
        format!(
            "the ship asks for {asked:?}. It has {before} ramps before the area runs and {ramps} after that. The second player comes out at {}",
            said(&[up, outside, inside])
        ),
    )
}

/// The door of a ramp looks into another direction than the ramp itself. People walk on in the
/// direction in which they see the ground through the door, and in the same way back.
fn same_direction() -> Result<String, String> {
    const DOOR: &str = "facing_deg = 180.0";
    let mut said = Vec::new();
    let mut is_right = true;
    // How the door is turned in the area, and in which direction people walk out of it. The ramp of
    // the courier looks into the opposite direction in the first case. In the other two cases the
    // angle is a right one, as for the Ebon Hawk.
    for (facing, out) in [(180.0, 0.0_f32), (90.0, -90.0), (-90.0, 90.0)] {
        let changed = text().replacen(DOOR, &format!("facing_deg = {facing:.1}"), 1);
        let mut trip = Trip::on_ground_with(&changed)?;
        trip.opens(DECK)?;
        trip.fly(Command::default(), 1.5)?;
        trip.guest_stands_up()?;
        let (sin, cos) = collision::trig::sin_cos_deg(out);
        let [x, y] = [46.0, 30.0];
        stand_at(
            &mut trip.drive,
            GUEST,
            (DECK, [x - 1.5 * cos, y - 1.5 * sin, 0.0]),
        )?;
        let nothing = &mut |_: &mut Trip| Ok(());
        let down = trip.goes_straight(out, nothing)?;
        let outside = trip.guest_as(Command::default())?;
        // They came out in this direction, so the way back is the opposite one.
        let foot = openings::seen(&trip.drive.universe, SPACE);
        let foot = foot.into_iter().find(|one| one.cell == DECK);
        let [ahead_x, ahead_y, _] = openings::axes(&foot.ok_or("there is no ramp")?)[0];
        let up = trip.goes_straight(sim::math::atan2_deg(ahead_y, ahead_x), nothing)?;
        let inside = trip.guest_as(Command::default())?;
        is_right &= down.goes_on() && up.goes_on();
        is_right &= [outside.cell, inside.cell] == [SPACE, DECK];
        said.push(format!(
            "with the door at {facing} degrees the player is turned by {:.3} degrees on the way down and by {:.3} on the way up, and the speed changes by {:.3} and {:.3} m/s",
            down.turned, up.turned, down.speed, up.speed
        ));
    }
    check(is_right, said.join(". "))
}

/// The airlock of the ship is in its second area. The ship docks at a station that has an area too.
fn through_the_hold() -> Result<String, String> {
    let (mut trip, station) = Trip::in_seats()?.beside_station()?;
    trip.opens(DECK)?;
    trip.fly(Command::default(), 1.5)?;
    trip.docks(station)?;
    trip.fly(Command::default(), 1.5)?;
    let asked = trip.wanted();
    trip.opens(HOLD)?;
    trip.opens(HALL)?;
    trip.fly(Command::default(), 1.5)?;
    let parent = (trip.drive.universe.frames().get(&HOLD)).and_then(|frame| frame.parent);
    let doors = trip.doors();
    // The doors of the game would bring the player here.
    trip.guest_stands_up()?;
    stand_at(&mut trip.drive, GUEST, (HOLD, [15.0, 8.0, 0.0]))?;
    let hall = trip.walks(OUT_OF_HOLD)?;
    trip.walks([10.0, 10.0])?;
    let hold = trip.walks([10.0, 2.0])?;
    trip.is_steered()?;
    check(
        asked == ["deck", "hold"]
            && parent == Some(DECK)
            && doors == 1
            && is_near(hall, (HALL, [10.0, 6.0, 0.0]))
            && is_near(hold, (HOLD, [13.0, 8.0, 0.0])),
        format!(
            "the docked ship asks for {asked:?}. The hold belongs to the deck: {}. {doors} doors are open. The second player comes out at {}",
            parent == Some(DECK),
            said(&[hall, hold])
        ),
    )
}

/// A game has each area once, and a host can say that it has no such area.
fn only_one() -> Result<String, String> {
    let mut trip = Trip::in_seats()?;
    trip.opens(DECK)?;
    trip.fly(Command::default(), 1.5)?;
    // The second player flies the same kind of ship.
    let at = [0.0, 300.0, 0.0];
    let other = put_as(&mut trip.drive, COURIER, at, (0.0, [0.0; 3]), |_| {})?;
    trip.guest_stands_up()?;
    let beside = [at[0] + 6.5, at[1] + 0.6, at[2]];
    stand_at(&mut trip.drive, GUEST, (SPACE, beside))?;
    let sit = Action::EnterSeat {
        vehicle: other,
        seat: 0,
    };
    let mut input = TickInput::default();
    input.act(GUEST, sit);
    trip.tick(&input)?;
    trip.fly(Command::default(), 2.0)?;
    let sits = trip.drive.universe.craft(other);
    let sits = sits.and_then(|craft| craft.seats?.0[0].occupant);
    let leader = trip.leader(DECK);
    let first = leader == Some(trip.ship) && sits.is_some();
    let (stays, _) = trip.guest_stands_up()?;
    let around = trip.around_guest();

    let mut without = Trip::in_seats()?;
    let is_told = without.drive.universe.refuse_module("DECK");
    without.fly(Command::default(), 2.0)?;
    let asked = without.wanted();
    without.guest_stands_up()?;
    let seats = (without.drive.universe.craft(without.ship)).and_then(|craft| craft.seats);
    let waits = seats.is_some_and(|seats| seats.0[1].occupant.is_some());
    without.is_steered()?;
    check(
        first && stays == SPACE && is_told && asked.is_empty() && waits,
        format!(
            "the area follows {leader:?}, and the first ship is {:?}. The pilot of the second ship is {sits:?}. The pilot of the second ship stays in the seat: {}. After the host said no the ship asks for {asked:?}, and the player stays in the seat: {}. {around}",
            trip.ship,
            stays == SPACE,
            waits
        ),
    )
}

/// The same walk is the same after loads, with the cells in the other order, and in a recording.
fn repeats() -> Result<String, String> {
    let mut plain = Trip::on_ground()?;
    plain.recording = Some(UniverseRecording::start(&mut plain.drive.universe));
    plain.goes_out(|_| Ok(()))?;
    let mut saved = Trip::on_ground()?;
    saved.goes_out(Trip::reload)?;
    let mut turned = Trip::on_ground()?;
    turned.backwards = true;
    turned.goes_out(|_| Ok(()))?;
    let recording = plain.recording.take().ok_or("there is no recording")?;
    let level = plain.drive.level.clone();
    let replayed = UniverseRecording::decode(&recording.encode())
        .map_err(|error| error.to_string())?
        .replay(|cell| level_for(cell, &level));
    let why = replayed.as_ref().err().cloned().unwrap_or_else(String::new);
    let [loaded, backwards] = [&saved, &turned].map(|other| other.hash == plain.hash);
    check(
        loaded && backwards && replayed.is_ok(),
        format!(
            "equal after loads {loaded}, with the cells in the other order {backwards}, in a recording of {} ticks {} {why}",
            recording.ticks.len(),
            replayed.is_ok()
        ),
    )
}

/// The ships of the two games. Each has an inside that is an area, and enough power.
fn of_the_games() -> Result<String, String> {
    let mut says = Vec::new();
    for (game, wanted) in [
        (vfs::Game::Kotor1, ["ebon_hawk", "leviathan"].as_slice()),
        (vfs::Game::Kotor2, &["ebon_hawk", "harbinger", "ravager"]),
    ] {
        let mut records = vehicle_builtin::records()?;
        records.add(space_kotor::records(game)?)?;
        let catalog = checked(&records)?;
        let own = |name: &str| name.starts_with("kjk.space:");
        let short = catalog.warnings(own);
        if !short.is_empty() {
            return Err(short.join("\n"));
        }
        for name in wanted {
            let id = crate::travel::id(&format!("kjk.space:vehicle/{name}"));
            let ship = (catalog.vehicle(id)).ok_or(format!("there is no {name}"))?;
            let area = (ship.inside_area()).ok_or(format!("the {name} has no area inside"))?;
            let ways = ship
                .hardpoints
                .iter()
                .filter(|h| h.is_port() || h.is_ramp());
            let closed: Vec<&str> = (ways.map(|way| way.name.as_str()))
                .filter(|way| !area.doors.contains_key(*way))
                .collect();
            if !closed.is_empty() {
                return Err(format!("no door of the {name} belongs to {closed:?}"));
            }
            says.push(format!("{} {name} {}", game.key(), area.module));
            let named = ship.hardpoints.iter().filter(|h| h.is_ramp());
            for (hardpoint, ramp) in named.zip(ship.ramps()) {
                let door = ship.door_inside(&hardpoint.name);
                let door = door.and_then(AreaDoor::place);
                let foot = ship.seen_inside().carry(&ramp.foot);
                if let Some((door, foot)) = door.zip(foot) {
                    let [out, down] = [door, foot].map(|end| end.rot.turn_f32([1.0, 0.0, 0.0]));
                    let turned = sim::math::atan2_deg(
                        out[0] * down[1] - out[1] * down[0],
                        out[0] * down[0] + out[1] * down[1],
                    );
                    says.push(format!(
                        "whose door is turned by {turned:.0} degrees against the ramp"
                    ));
                }
            }
        }
    }
    Ok(says.join(", "))
}

/// Each change to the record of the courier is wrong, and the engine says where.
fn wrong_records() -> Result<String, String> {
    const WRONG: [(&str, &str, &str); 10] = [
        ("rooms = { clear = true }\n", "", "inside.area"),
        ("furniture = []\n", "", "inside.area"),
        ("\"Deck\"", "\"deck.mod\"", "inside.area.module"),
        ("[\"hold\"]", "[\"DECK\"]", "inside.area.more[0]"),
        ("[40.0, 20.0, 1.0]", "[900.0, 0.0, 0.0]", "inside.area.at"),
        (
            "facing_deg = 90.0",
            "facing_deg = 900.0",
            "inside.area.facing_deg",
        ),
        (
            "{ module = \"hold\", tag = \"wp_lock\" }",
            "{ module = \"hold\" }",
            "inside.area.doors.airlock",
        ),
        (
            "module = \"hold\", tag",
            "module = \"attic\", tag",
            "inside.area.doors.airlock.module",
        ),
        ("airlock = {", "window = {", "inside.area.doors.window"),
        (
            "ramp = { at",
            "ramp = { module = \"hold\", at",
            "inside.area.doors.ramp.module",
        ),
    ];
    let problems = |text: &str| -> Result<String, String> {
        let own = parse_record_toml(&format!("schema = 1\n{text}"), "decks.rec.toml")?;
        let records = vehicle_builtin::records()?.with(&[("probe.decks".to_string(), own)])?;
        Ok(checked(&records).err().unwrap_or_else(String::new))
    };
    let right = problems(DECKS)?;
    if !right.is_empty() {
        return Err(right);
    }
    for (from, to, wanted) in WRONG {
        let changed = DECKS.replacen(from, to, 1);
        let said = problems(&changed)?;
        if changed == DECKS || !said.contains(wanted) {
            return Err(format!("`{to}` should be wrong at {wanted}: {said:?}"));
        }
    }
    Ok(format!("{} wrong records", WRONG.len()))
}

pub fn probes() -> Checks {
    vec![
        ("a player stands up in the area of a ship", flies()),
        (
            "people walk out of the area of a ship over its ramp",
            over_the_ramp(),
        ),
        (
            "people look and walk in the same direction on both ends of a ramp",
            same_direction(),
        ),
        (
            "people walk through a port in another area of a ship",
            through_the_hold(),
        ),
        ("only one ship has an area", only_one()),
        (
            "a walk out of an area that is saved, turned round and replayed",
            repeats(),
        ),
        ("the ships of both games", of_the_games()),
        ("wrong areas of ships", wrong_records()),
    ]
}
