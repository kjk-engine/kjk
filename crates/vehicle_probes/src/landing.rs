//! Checks of ships that fly down to an area and take off from it.
//!
//! The area is a flat field on Dantooine with two landing places. A courier stands on the
//! first one from the beginning.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use collision::UNIT;
use sim::action::{Action, CheatOrder, Goal, TravelOrder};
use sim::cheats::Rule;
use sim::hooks::{Hooks, ModHooks};
use sim::inventory::{Catalog, ItemFacts, PARTY};
use sim::probe::{Checks, check, library_of};
use sim::{
    Command, FIRST_OWN_CELL, Level, LevelCraft, RecordedCellLifecycle, SimId, SimWorld, StepReason,
    TickInput, TravelStep, Universe, UniverseRecording, WorldConfig,
};
use sim_core::campaign::{Owner, Request, SessionRules};
use sim_core::cold_cx::ColdCx;
use sim_core::events::topics;
use sim_core::faction::{Agreement, AgreementKind, Ends, FactionRequest};
use sim_core::systems::{Cadence, Called, Cursor, System, SystemHook, Work};
use sim_core::universe::CellFrame;
use sim_core::{CellId, CraftPos, DetQuat, InternId, Medium, PartInstanceId};
use sim_world::craft::RigidState;
use sim_world::notice::Notice;
use sim_world::travel::{Refusal, Travel};
use vehicle_api::apart;

use crate::docks::{ABOARD, level_of};
use crate::guns::put_as;
use crate::news::Heard;
use crate::pods::fill;
use crate::ramps::{AT_DOOR, THROUGH_DOOR};
use crate::travel::{
    DANTOOINE, DANTOOINE_KM, FIELD, GUEST, PILOT, START_KM, Trip, catalogs_with, id, level_for,
};
use crate::{
    BIKE, CELL as SPACE, COURIER, Drive, TICK_MS, TICKS_A_SECOND, ahead, empty_module, ground,
};

/// The field, and an area where no ship can land.
pub(crate) const SITES: &str = r#"
schema = 1

[[records]]
record = "kjk.space:body/dantooine"
[records.fields]
sites = ["probe.lane:site/field", "probe.lane:site/cave"]

[[records]]
record = "probe.lane:site/field"
[records.fields]
module = "field"
least_ms = 1500
landings = [
    { at = [-60.0, -60.0, 0.0], facing_deg = 0.0 },
    { at = [-60.0, 60.0, 0.0], facing_deg = 90.0 },
]

[[records]]
record = "probe.lane:site/cave"
[records.fields]
module = "cave"
"#;

pub(crate) const SITE: &str = "probe.lane:site/field";
pub(crate) const CAVE: &str = "probe.lane:site/cave";

/// The landing place that is free.
const FREE_AT: [f64; 2] = [-60.0, 60.0];

/// Where the origin of the field is in the universe, in millimetres.
const FIELD_ORIGIN: [i64; 3] = [3_000_000, 0, 0];

/// The level of the field, with the vehicles and the star systems of `space`.
pub(crate) fn field(space: &Level) -> Level {
    let parked = LevelCraft {
        vehicle: InternId::of(COURIER),
        at: [-60.0, -60.0, 3.0],
        yaw_deg: 0.0,
        pilot: None,
        is_wreck: false,
    };
    level_of("field", ground(), space.vehicles())
        .with_universe(Arc::clone(space.universe()))
        .with_crafts(vec![parked])
}

impl Trip {
    /// The host loads the field.
    pub(crate) fn open_field(&mut self) -> Result<(), String> {
        let mut frame = CellFrame::root(FIELD);
        frame.origin_mm = FIELD_ORIGIN;
        let level = level_for(FIELD, &self.drive.level);
        let digest = level.id().digest;
        let config = WorldConfig::one_seat();
        (self.drive.universe).activate_cell(FIELD, frame, level, config)?;
        let cell = FIELD;
        self.lifecycle.push(RecordedCellLifecycle::ActivateCell {
            cell,
            frame,
            digest,
        });
        Ok(())
    }

    /// Where the ship is in its cell, in metres, and how fast it is.
    fn place(&mut self) -> Result<([f64; 3], f32), String> {
        let craft = self.drive.universe.craft(self.ship).ok_or("no ship")?;
        let body = craft.body.ok_or("no ship")?.body;
        let speed = body.vel.iter().map(|part| part * part).sum::<f32>().sqrt();
        Ok((body.pos.metres(), speed))
    }

    fn cell(&mut self) -> Result<CellId, String> {
        self.drive
            .universe
            .entity_cell(self.ship)
            .ok_or("no ship".into())
    }

    /// The ship lands on the field from space. The host loads the field only when the ship
    /// has waited above it for a while.
    fn lands(
        &mut self,
        between: impl Fn(&mut Self) -> Result<(), String>,
    ) -> Result<Landing, String> {
        let site = id(SITE);
        self.goes(Goal::Land(site))?;
        let is_wanted = self.drive.universe.wanted_sites() == [site];
        self.fly(ahead(0.3), 1.0)?;
        between(self)?;
        self.until_told(10.0, TravelStep::Descending(site))?;
        self.fly(Command::default(), 3.0)?;
        between(self)?;
        let waits = matches!(self.travel()?, Some(Travel::Descent(_)))
            && self.drive.universe.wanted_sites() == [site];
        self.open_field()?;
        self.until_told(5.0, TravelStep::Landed(site))?;
        self.fly(Command::default(), 2.0)?;
        between(self)?;
        let (at, speed) = self.place()?;
        Ok(Landing {
            waits: is_wanted && waits,
            cell: self.cell()?,
            at,
            speed,
        })
    }

    /// The ship flies a little and then takes off into space. The answer is how far it flew
    /// in the area, in metres.
    fn takes_off(
        &mut self,
        between: impl Fn(&mut Self) -> Result<(), String>,
    ) -> Result<f64, String> {
        let (from, _) = self.place()?;
        self.fly(ahead(1.0), 2.0)?;
        let (to, _) = self.place()?;
        self.fly(ahead(-1.0), 1.0)?;
        self.goes(Goal::Launch)?;
        self.fly(Command::default(), 2.0)?;
        between(self)?;
        let site = id(SITE);
        self.until_told(10.0, TravelStep::Launched(site))?;
        self.fly(Command::default(), 0.8)?;
        between(self)?;
        self.until_told(10.0, TravelStep::Risen(id(DANTOOINE)))?;
        self.fly(Command::default(), 1.0)?;
        let way = [to[0] - from[0], to[1] - from[1]];
        Ok((way[0] * way[0] + way[1] * way[1]).sqrt())
    }

    /// How high the ship is above Dantooine, in kilometres, and how many degrees its nose is
    /// beside the way that leads away from the planet.
    fn above_planet(&mut self) -> Result<(f64, f32), String> {
        let high_km = self.above(DANTOOINE, DANTOOINE_KM)?;
        let away = self.seen_from(DANTOOINE)?.map(|part| part as f32);
        Ok((high_km, apart(self.nose()?, away)))
    }
}

/// A universe that began in the area `field`, after the ship of the player took off from there. The
/// answer also has the cell in space in which the ship is.
pub fn in_space() -> Result<(Universe, CellId), String> {
    let mut trip = Trip::in_area("field")?;
    trip.takes_off(|_| Ok(()))?;
    let home = trip.cell()?;
    Ok((trip.drive.universe, home))
}

/// The ship of the player lands on the field, takes off again and flies to another star system.
/// Pirates pull it out of its jump on the way. `look` sees the universe once in each second.
pub fn on_a_journey(mut look: impl FnMut(&mut Universe) + 'static) -> Result<(), String> {
    let mut trip = Trip::new(true)?;
    let mut ticks = 0;
    trip.after = Some(Box::new(move |universe, _| {
        ticks += 1;
        if ticks % TICKS_A_SECOND == 0 {
            look(universe);
        }
        Ok(())
    }));
    trip.lands(|_| Ok(()))?;
    trip.takes_off(|_| Ok(()))?;
    trip.flies_to_tatooine()
}

struct Landing {
    /// Whether the ship waited for the area, and the host knew about it.
    waits: bool,
    cell: CellId,
    at: [f64; 3],
    speed: f32,
}

/// A ship flies down to a planet, stands on the free place and goes back into space.
fn there_and_back() -> Result<String, String> {
    let mut trip = Trip::new(true)?;
    let landing = trip.lands(|_| Ok(()))?;
    trip.is_steered()?;
    let beside: [f64; 2] = std::array::from_fn(|axis| landing.at[axis] - FREE_AT[axis]);
    let beside_m = (beside[0] * beside[0] + beside[1] * beside[1]).sqrt();
    let flew_m = trip.takes_off(|_| Ok(()))?;
    trip.is_steered()?;
    let home = trip.cell()?;
    let (high_km, nose_deg) = trip.above_planet()?;
    // The cells in space that nobody needs any longer end by themselves. The host stores the
    // area when it wants to.
    trip.fly(Command::default(), 14.0)?;
    let cells = trip.drive.universe.active_cell_ids();
    let site = id(SITE);
    let told: Vec<TravelStep> = trip.told.iter().map(|(_, what)| *what).collect();
    let wanted = [
        TravelStep::Charging(Goal::Land(site)),
        TravelStep::Descending(site),
        TravelStep::Landed(site),
        TravelStep::Charging(Goal::Launch),
        TravelStep::Launched(site),
        TravelStep::Risen(id(DANTOOINE)),
    ];
    let times: Vec<String> = (trip.told.iter())
        .map(|(at, what)| format!("{what:?} at {at:.1} s"))
        .collect();
    check(
        told == wanted
            && landing.waits
            && landing.cell == FIELD
            && beside_m < 0.5
            && (0.5..6.0).contains(&landing.at[2])
            && landing.speed < 0.1
            && flew_m > 10.0
            && home.0 >= FIRST_OWN_CELL
            && (high_km - DANTOOINE_KM / 10.0).abs() < 5.0
            && nose_deg < 5.0
            && trip.moved < 0.003
            && cells == [ABOARD, FIELD, home],
        format!(
            "{}. The ship waited for the area: {}. It stood {beside_m:.2} m beside the free place at a height of {:.2} m with {:.3} m/s, and flew {flew_m:.0} m in the area. It came out {high_km:.1} km above Dantooine with its nose {nose_deg:.1} degrees away from the sky. Its cells were {:?}, and {cells:?} are left. The player inside of it moved by at most {:.2} mm",
            times.join(", "),
            landing.waits,
            landing.at[2],
            landing.speed,
            trip.homes,
            trip.moved * 1_000.0,
        ),
    )
}

/// A game that begins in an area has no cell in space. A ship takes off there all the same.
fn from_the_ground() -> Result<String, String> {
    let there_and_back = |is_saved: bool| {
        let mut trip = Trip::in_area("field")?;
        let between = |trip: &mut Trip| if is_saved { trip.reload() } else { Ok(()) };
        let flew_m = trip.takes_off(between)?;
        let (high_km, nose_deg) = trip.above_planet()?;
        let home = trip.cell()?;
        trip.goes(Goal::Land(id(SITE)))?;
        trip.until_told(15.0, TravelStep::Landed(id(SITE)))?;
        trip.fly(Command::default(), 1.0)?;
        trip.is_steered()?;
        Ok::<_, String>((trip, flew_m, high_km, nose_deg, home))
    };
    let (mut trip, flew_m, high_km, nose_deg, home) = there_and_back(false)?;
    let (saved, ..) = there_and_back(true)?;
    let (at, speed) = trip.place()?;
    let is_same = trip.hash == saved.hash;
    let back = trip.cell()?;
    check(
        home.0 >= FIRST_OWN_CELL
            && back == SPACE
            && is_same
            && flew_m > 10.0
            && (high_km - DANTOOINE_KM / 10.0).abs() < 5.0
            && nose_deg < 5.0
            && (at[0] + 60.0).abs() < 0.5
            && (at[1] + 60.0).abs() < 0.5
            && speed < 0.1
            && trip.moved < 0.003,
        format!(
            "the ship flew {flew_m:.0} m in the area, came out {high_km:.1} km above Dantooine in the cell {home:?} and landed at {at:.1?} with {speed:.3} m/s. The same after loads: {is_same}. The player inside of it moved by at most {:.2} mm",
            trip.moved * 1_000.0
        ),
    )
}

/// A pilot who orders the start and stops it without an end uses one cell more and not all of
/// them. The ship can still take off after that.
fn keeps_one_berth() -> Result<String, String> {
    let mut trip = Trip::in_area("field")?;
    let [before, most, after] = trip.changes_its_mind(Goal::Launch)?;
    trip.takes_off(|_| Ok(()))?;
    check(
        most == before + 1 && after == before,
        format!(
            "{before} cells were active before the orders, at most {most} meanwhile, and {after} after them"
        ),
    )
}

/// The guest comes on board while the ship prepares to take off, or gets out then.
fn waits_for_its_crew() -> Result<String, String> {
    let of = |comes: bool| Trip::in_area("field")?.changes_its_crew(Goal::Launch, SPACE, comes);
    Ok(format!("{}. {}", of(true)?, of(false)?))
}

/// A ship flies down to an area of another server that never takes it in. When the host ends the way
/// down, the ship turns round and comes back into space.
fn turns_round() -> Result<String, String> {
    let mut trip = Trip::new(true)?;
    let (ship, site) = (trip.ship, id(SITE));
    trip.goes(Goal::Land(site))?;
    trip.until_told(10.0, TravelStep::Descending(site))?;
    let ends_here = trip.drive.universe.interrupt_travel(ship);
    (trip.drive.universe).set_elsewhere(BTreeMap::from([(site, 1)]));
    trip.fly(Command::default(), 5.0)?;
    let waits = matches!(trip.travel()?, Some(Travel::Descent(_)));
    let ends = trip.drive.universe.interrupt_travel(ship);
    trip.until_told(5.0, TravelStep::Launched(site))?;
    trip.until_told(15.0, TravelStep::Risen(id(DANTOOINE)))?;
    trip.fly(Command::default(), 1.0)?;
    trip.is_steered()?;
    let (high_km, nose_deg) = trip.above_planet()?;
    let left = trip.travel()?;
    check(
        !ends_here && waits && ends && left.is_none(),
        format!(
            "the host could end the way down to an area of its own: {ends_here}, and to an area of another server: {ends}. The ship had waited there for 5 seconds: {waits}. It came out {high_km:.1} km above Dantooine with its nose {nose_deg:.1} degrees away from the sky, and then {left:?}"
        ),
    )
}

/// What the players were told about a landing that does not end, each with the seat.
fn reasons(trip: &Trip) -> Vec<(u8, Refusal)> {
    let reasons = trip.heard.iter().filter_map(|(seat, notice)| match notice {
        Notice::CannotTravel(why @ (Refusal::NoRoom | Refusal::NoArea)) => Some((seat.0, *why)),
        _ => None,
    });
    let mut reasons: Vec<(u8, Refusal)> = reasons.collect();
    reasons.sort_by_key(|(seat, _)| *seat);
    reasons
}

/// Both landing places are taken. The crew is told, and its pilot flies back into space. When one
/// of the places is free again, the ship lands there.
fn turns_back() -> Result<String, String> {
    let mut trip = Trip::new(true)?;
    trip.open_field()?;
    let level = trip.drive.level.clone();
    let courier = (level.vehicles().vehicle(id(COURIER))).ok_or("there is no courier")?;
    let at = CraftPos::from_metres([FREE_AT[0], FREE_AT[1], 3.0]).ok_or("no such place")?;
    let body = RigidState::at(at, DetQuat::IDENTITY);
    let craft = (level.vehicles()).new_craft(courier, body, Medium::Air, PartInstanceId::default);
    let universe = &mut trip.drive.universe;
    let other = (universe.spawn_craft_in_cell(FIELD, &craft)).ok_or("no number is left")?;
    let site = id(SITE);
    trip.goes(Goal::Land(site))?;
    trip.until_told(15.0, TravelStep::Descending(site))?;
    // The descent takes 1.5 seconds, and it goes on until then.
    let early = trip.order(TravelOrder::Stop)?;
    trip.fly(Command::default(), 6.0)?;
    let is_down = matches!(trip.travel()?, Some(Travel::Descent(_)));
    let told = reasons(&trip);
    // A loaded game goes on in the same way.
    trip.reload()?;
    trip.fly(Command::default(), 2.0)?;
    trip.refused.clear();
    let late = trip.order(TravelOrder::Stop)?;
    trip.until_told(3.0, TravelStep::Risen(id(DANTOOINE)))?;
    trip.fly(Command::default(), 1.0)?;
    let (high_km, nose_deg) = trip.above_planet()?;
    let is_free = trip.travel()?.is_none();
    trip.is_steered()?;
    // The other ship stands somewhere else now.
    let away = CraftPos::from_metres([60.0, 0.0, 3.0]).ok_or("no such place")?;
    let field = trip.drive.universe.cell_mut(FIELD).ok_or("no field")?;
    field.sim_mut().change_craft(other, |craft| {
        if let Some(body) = &mut craft.body {
            body.body.pos = away;
        }
    });
    trip.heard.clear();
    trip.goes(Goal::Land(site))?;
    trip.until_told(20.0, TravelStep::Landed(site))?;
    trip.fly(Command::default(), 1.0)?;
    let (at, _) = trip.place()?;
    let again = reasons(&trip);
    let no_room = Refusal::NoRoom;
    check(
        early == Some(Refusal::NotNow)
            && is_down
            && told == [(0, no_room), (1, no_room)]
            && late.is_none()
            && is_free
            && (high_km - DANTOOINE_KM / 10.0).abs() < 5.0
            && nose_deg < 5.0
            && again.is_empty()
            && (at[0] - FREE_AT[0]).abs() < 0.5
            && (at[1] - FREE_AT[1]).abs() < 0.5,
        format!(
            "a stop during the descent: {early:?}. The ship still waited 4 s later: {is_down}. The players were told {told:?}. A stop then: {late:?}. The ship came out {high_km:.1} km above Dantooine with its nose {nose_deg:.1} degrees away from the sky. When a place was free it stood at {at:.1?}, and the players were told {again:?}"
        ),
    )
}

/// The host cannot load the area. The crew is told, the host is not asked again, and the pilot
/// flies back into space.
fn broken_area() -> Result<String, String> {
    let mut trip = Trip::new(true)?;
    let site = id(SITE);
    trip.goes(Goal::Land(site))?;
    let before = trip.drive.universe.wanted_sites() == [site];
    let is_known = trip.drive.universe.refuse_module("FIELD");
    let after = trip.drive.universe.wanted_sites();
    trip.until_told(15.0, TravelStep::Descending(site))?;
    trip.fly(Command::default(), 6.0)?;
    let told = reasons(&trip);
    let late = trip.order(TravelOrder::Stop)?;
    trip.until_told(3.0, TravelStep::Risen(id(DANTOOINE)))?;
    trip.fly(Command::default(), 1.0)?;
    let is_free = trip.travel()?.is_none();
    // Nobody waits for another area.
    let other = trip.drive.universe.refuse_module("cave");
    let no_area = Refusal::NoArea;
    check(
        before
            && is_known
            && after.is_empty()
            && told == [(0, no_area), (1, no_area)]
            && late.is_none()
            && is_free
            && !other,
        format!(
            "the host was asked for the area: {before}. It said no, and somebody waited for it: {is_known}. It was asked for {} areas after that. The players were told {told:?}. A stop: {late:?}. The ship was free again: {is_free}. Somebody waited for another area: {other}",
            after.len()
        ),
    )
}

/// So many creatures are in the area that nobody else can come in. The ship waits above it with
/// everybody on board, and the crew is told.
fn full_area() -> Result<String, String> {
    let mut trip = Trip::new(true)?;
    trip.open_field()?;
    let site = id(SITE);
    trip.goes(Goal::Land(site))?;
    trip.until_told(15.0, TravelStep::Descending(site))?;
    // The creatures come shortly before the descent ends, because so many of them need much time.
    trip.fly(Command::default(), 1.3)?;
    let above = trip.cell()?;
    fill(&mut trip.drive, FIELD)?;
    trip.fly(Command::default(), 0.5)?;
    let waits = matches!(trip.travel()?, Some(Travel::Descent(_)));
    let is_told = (trip.told.iter()).any(|(_, what)| *what == TravelStep::Landed(site));
    let stays = trip.cell()? == above;
    let told = reasons(&trip);
    let no_room = Refusal::NoRoom;
    check(
        waits && !is_told && stays && told == [(0, no_room), (1, no_room)],
        format!(
            "the ship waits in its own cell: {}. It was reported as landed: {is_told}. The players were told {told:?}",
            waits && stays
        ),
    )
}

/// The items and the credits that a player sees, and whether the player's computer can find out what
/// each item is.
type Shown = (Vec<(String, u16)>, i32, bool);

/// What the player in `trip` sees now.
fn shown(trip: &mut Trip) -> Result<Shown, String> {
    let cell = (trip.drive.universe.seat_cell(PILOT)).ok_or("the player is in no cell")?;
    let cell = (trip.drive.universe.cell_mut(cell)).ok_or("the player's cell is gone")?;
    let goods = cell.snapshot().goods;
    let library = cell.sim().level().scripts().cloned();
    let is_known = |template: &str| {
        let library = library.as_ref();
        library.is_some_and(|library| library.items().get(template).is_some())
    };
    let known = (goods.items.iter()).all(|(_, item)| is_known(&item.template));
    let items = goods.items.iter();
    let items = items.map(|(_, item)| (item.template.clone(), item.stack));
    Ok((items.collect(), goods.credits(PILOT), known))
}

/// The template of the item that the player of [`traveller`] has.
const MEDPAC: &str = "medpac";

/// A player with three medpacs and 250 credits in an area, and the ship beside the player.
fn traveller() -> Result<(Trip, SimId), String> {
    let medpacs = || {
        Catalog::new([ItemFacts {
            stacking: 99,
            ..ItemFacts::plain(MEDPAC)
        }])
    };
    let area = Trip::area("field", ground())?
        .with_module(empty_module()?)
        .with_scripts(library_of([], medpacs()));
    let universe = Arc::clone(area.universe());
    let mut drive = Drive::among_cells(5, area, CellFrame::root(SPACE), 1)?;
    let ship = put_as(
        &mut drive,
        COURIER,
        // The hull ends 2 m in front of the player, who can get in from there.
        [11.0, 0.0, 3.0],
        (0.0, [0.0; 3]),
        |_| {},
    )?;
    let give = |state: &mut sim::script::State| {
        state.gold = 250;
        state.make_item(&medpacs(), MEDPAC, PARTY, 3, None)
    };
    (drive
        .universe
        .with_cell_script_state_mut(SPACE, give)
        .flatten())
    .ok_or("the player got no medpacs")?;
    Ok((Trip::over(drive, universe, (ship, DANTOOINE), true), ship))
}

/// The player asks for something.
fn asks(trip: &mut Trip, action: Action) -> Result<(), String> {
    let mut input = TickInput::default();
    input.act(PILOT, action);
    trip.tick(&input)?;
    trip.fly(Command::default(), 0.5)
}

/// The player sits down at the helm of the ship.
fn sits_down(trip: &mut Trip, vehicle: SimId) -> Result<(), String> {
    asks(trip, Action::EnterSeat { vehicle, seat: 0 })?;
    trip.is_steered()
}

/// A player flies from an area into space and asks for two more medpacs and 100 more credits with
/// the console.
fn cheats_in_space() -> Result<String, String> {
    let (mut trip, ship) = traveller()?;
    asks(&mut trip, Action::Cheat(CheatOrder::Policy(Rule::Host)))?;
    sits_down(&mut trip, ship)?;
    trip.takes_off(|_| Ok(()))?;
    trip.fly(Command::default(), 0.5)?;
    let has = |trip: &mut Trip| shown(trip).map(|(items, credits, _)| (items, credits));
    let before = has(&mut trip)?;
    asks(&mut trip, Action::Cheat(CheatOrder::Credits(100)))?;
    let template = MEDPAC.to_string();
    let order = CheatOrder::Item { template, count: 2 };
    asks(&mut trip, Action::Cheat(order))?;
    let after = has(&mut trip)?;
    let medpacs = |count, credits| (vec![(MEDPAC.to_string(), count)], credits);
    check(
        before == medpacs(3, 250) && after == medpacs(5, 350),
        format!("in space the player had {before:?}, and {after:?} after the orders"),
    )
}

/// A player with three medpacs flies from an area into space, stands up in the ship, sits down
/// again and lands. The player sees the medpacs everywhere, also after a save and a load.
fn keeps_the_items() -> Result<String, String> {
    let (mut trip, ship) = traveller()?;
    let mut seen = Vec::new();
    let mut look = |trip: &mut Trip, place: &str| {
        seen.push((place.to_string(), shown(trip)?));
        trip.reload()?;
        trip.fly(Command::default(), 0.5)?;
        seen.push((format!("{place} after a load"), shown(trip)?));
        Ok::<_, String>(())
    };

    sits_down(&mut trip, ship)?;
    look(&mut trip, "in the area")?;
    trip.takes_off(|_| Ok(()))?;
    look(&mut trip, "in space")?;
    let stand_up = Command {
        buttons: sim::buttons::USE,
        ..Command::default()
    };
    trip.fly(stand_up, 0.1)?;
    trip.fly(Command::default(), 1.0)?;
    let universe = &trip.drive.universe;
    let room = universe.seat_cell(PILOT).ok_or("the player is gone")?;
    if !universe.rooms().contains_key(&room) {
        return Err(format!("the player did not stand up, but is in {room:?}"));
    }
    look(&mut trip, "in the ship's room")?;
    sits_down(&mut trip, ship)?;
    trip.goes(Goal::Land(id(SITE)))?;
    trip.until_told(15.0, TravelStep::Landed(id(SITE)))?;
    trip.fly(Command::default(), 1.0)?;
    look(&mut trip, "after the landing")?;

    let wanted = (vec![(MEDPAC.to_string(), 3)], 250, true);
    let wrong: Vec<_> = seen.iter().filter(|(_, had)| *had != wanted).collect();
    check(
        wrong.is_empty() && seen.len() == 8,
        format!(
            "a player with 3 medpacs and 250 credits looked at them in {} places. Wrong: {wrong:?}",
            seen.len()
        ),
    )
}

/// A player lands, walks out over the ramp and goes 60 m away. The room of the ship is stored then.
/// The ramp comes down again when the player comes back, also after a save and a load, and the player
/// walks into the same room.
fn comes_back_over_the_ramp() -> Result<String, String> {
    let (mut trip, ship) = traveller()?;
    sits_down(&mut trip, ship)?;
    trip.takes_off(|_| Ok(()))?;
    trip.fly(Command::default(), 2.0)?;
    trip.goes(Goal::Land(id(SITE)))?;
    trip.until_told(15.0, TravelStep::Landed(id(SITE)))?;
    trip.fly(Command::default(), 1.0)?;
    let stand_up = Command {
        buttons: sim::buttons::USE,
        ..Command::default()
    };
    trip.fly(stand_up, 0.1)?;
    trip.fly(Command::default(), 1.0)?;
    let room = (trip.drive.universe.seat_cell(PILOT)).ok_or("the player is gone")?;
    let is_open = |trip: &Trip| trip.drive.universe.rooms().contains_key(&room);
    if !is_open(&trip) {
        return Err(format!("the player did not stand up, but is in {room:?}"));
    }
    trip.walks_as(PILOT, AT_DOOR)?;
    let (outside, _) = trip.walks_as(PILOT, THROUGH_DOOR)?;
    let mut came_to = Vec::new();
    for loads in [false, true] {
        // The foot of the ramp is at -57, -55.8.
        trip.walks_as(PILOT, [-57.0, 0.0])?;
        trip.fly(Command::default(), 12.0)?;
        let was_open = is_open(&trip);
        if loads {
            trip.reload()?;
        }
        trip.walks_as(PILOT, [-57.0, -51.0])?;
        let (inside, _) = trip.walks_as(PILOT, [-57.0, -56.6])?;
        came_to.push((was_open, inside));
        trip.walks_as(PILOT, AT_DOOR)?;
        trip.walks_as(PILOT, THROUGH_DOOR)?;
    }
    check(
        outside != room && came_to == [(false, room); 2],
        format!(
            "the player went from the room {} into the area {}. For each way back: whether the room was active while the player was away, and where the player came in: {came_to:?}",
            room.0, outside.0
        ),
    )
}

/// Every way in which a ship cannot land or take off.
fn refuses() -> Result<String, String> {
    let mut wrong = Vec::new();
    let mut says = 0;
    let mut told = |what: &str, goal, trip: &mut Trip, wanted: Option<Refusal>| {
        let found = trip.order(TravelOrder::Go(goal))?;
        says += 1;
        if found != wanted {
            wrong.push(format!("{what}: {found:?} and not {wanted:?}"));
        }
        Ok::<(), String>(())
    };
    let [nowhere, not_now] = [Refusal::NoSuchPlace, Refusal::NotNow].map(Some);
    let mut trip = Trip::new(true)?;
    let none = Goal::Land(id("probe:site/none"));
    told("an unknown area", none, &mut trip, nowhere)?;
    let cave = Goal::Land(id(CAVE));
    told("an area without a landing place", cave, &mut trip, nowhere)?;
    let sun = Goal::Land(id(super::travel::DANTOOINE_SUN));
    told("a star", sun, &mut trip, nowhere)?;
    told("a launch in space", Goal::Launch, &mut trip, not_now)?;
    // Too far away from the planet.
    trip.goes(Goal::Cruise(None))?;
    trip.until(ahead(1.0), 40.0, |trip| {
        Ok(trip.above(DANTOOINE, DANTOOINE_KM)? > DANTOOINE_KM)
    })?;
    let far = Some(Refusal::TooFar(id(DANTOOINE)));
    told("an area far away", Goal::Land(id(SITE)), &mut trip, far)?;
    // The planet stands for its landing place.
    told(
        "a planet far away",
        Goal::Land(id(DANTOOINE)),
        &mut trip,
        far,
    )?;

    let mut meadow = Trip::in_area("meadow")?;
    let no_way = Some(Refusal::NoWay);
    told(
        "an area without a record",
        Goal::Launch,
        &mut meadow,
        no_way,
    )?;

    // A launch that is stopped leaves nothing behind.
    let mut field = Trip::in_area("field")?;
    let cruise = Goal::Cruise(None);
    told("a fast flight on the ground", cruise, &mut field, not_now)?;
    told("a launch", Goal::Launch, &mut field, None)?;
    field.fly(Command::default(), 1.0)?;
    let cells = field.drive.universe.active_cell_ids().len();
    let stopped = field.order(TravelOrder::Stop)?;
    field.fly(Command::default(), 14.0)?;
    let left = field.drive.universe.active_cell_ids().len();
    let stays = field.travel()?.is_none() && field.cell()? == SPACE;
    check(
        wrong.is_empty() && stopped.is_none() && stays && (cells, left) == (3, 2),
        format!(
            "{says} orders at {START_KM:.0} km and on the ground. A launch had {cells} cells, and {left} are left after it was stopped. The ship is still in the area: {stays}. {}",
            wrong.join(", ")
        ),
    )
}

/// A landing and a launch are the same after a load in each part of them, with the cells in
/// another order, and in a recording.
fn repeats() -> Result<String, String> {
    let fly = |trip: &mut Trip, is_saved: bool| {
        let between = |trip: &mut Trip| if is_saved { trip.reload() } else { Ok(()) };
        trip.lands(between)?;
        trip.takes_off(between).map(|_| ())
    };
    let mut plain = Trip::new(true)?;
    plain.recording = Some(UniverseRecording::start(&mut plain.drive.universe));
    fly(&mut plain, false)?;
    let mut saved = Trip::new(true)?;
    fly(&mut saved, true)?;
    let mut turned = Trip::new(true)?;
    turned.backwards = true;
    fly(&mut turned, false)?;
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
            "equal after a load in each part {loaded}, with the cells in the other order {backwards}, in a recording of {} ticks {} {why}",
            recording.ticks.len(),
            replayed.is_ok()
        ),
    )
}

/// A mod that asks once for the agreement that the check wants, in a project with these rules.
#[derive(Clone, Default)]
pub(crate) struct Duels {
    pub(crate) wanted: Arc<Mutex<Option<Agreement>>>,
    pub session: SessionRules,
}

impl Duels {
    /// The mod asks for a duel between these two in its next tick.
    pub(crate) fn ask(&self, sides: [SimId; 2]) {
        *self.wanted.lock().unwrap_or_else(PoisonError::into_inner) = Some(Agreement {
            number: 1,
            kind: AgreementKind::Duel,
            sides: sides.map(Owner::Holder),
            ends: Ends::default(),
        });
    }
}

const DUELS: &str = "probe.duels";

impl SystemHook for Duels {
    fn run(&self, _: Work, _: Cursor, _: u64, cx: &mut ColdCx<'_>) -> Called {
        let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        let wanted = wanted.take();
        let start = |own| cx.request(Request::Faction(FactionRequest::Start(own)));
        Called {
            fuel: 1_000,
            more: wanted.map_or(Ok(()), start).map(|()| None),
        }
    }
}

impl ModHooks for Duels {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks {
            session: self.session,
            ..Hooks::default()
        };
        hooks.mod_ids.insert(0, DUELS.to_string());
        hooks.systems.push(System {
            mod_index: 0,
            mod_id: DUELS.to_string(),
            cadence: Cadence::EveryTick,
            run_in_dialogue: false,
            on_time_advance: false,
            hook: Arc::new(self.clone()),
        });
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0xD0; 32]
    }
}

/// The game begins on the field, and a ship takes off from there. A mod starts a duel between the
/// ship and the second player in its cabin. The pilot decides for the ship, although it is not in
/// the area where the game began. The duel therefore waits, and the pilot refuses it.
fn pilot_answers() -> Result<String, String> {
    let duels = Duels::default();
    let area = Trip::area("field", ground())?.with_mods(Some(Arc::new(duels.clone())));
    let mut trip = Trip::in_level(area)?;
    trip.takes_off(|_| Ok(()))?;
    let runs = trip.drive.universe.active_cell_ids();
    let is_away = trip.cell()? != SPACE && runs.contains(&SPACE);
    let cabin = trip.drive.universe.cell_mut(ABOARD).ok_or("no inside")?;
    let guest = cabin.snapshot().body(GUEST).ok_or("no second player")?.id;
    trip.drive.universe.keep_mod_events(true);
    duels.ask([trip.ship, guest]);
    trip.fly(Command::default(), 0.1)?;
    let mut input = TickInput::default();
    input.insert(PILOT, Command::default());
    let answer = Action::AnswerAgreement {
        number: None,
        accept: false,
    };
    input.act(PILOT, answer);
    trip.tick(&input)?;
    trip.fly(Command::default(), 0.1)?;
    let heard = Heard::from(&mut trip.drive.universe);
    let told = heard.list(&["relation.agreement.", "change.refused"], &["reason"]);
    let refused = heard.of(topics::AGREEMENT_REFUSED);
    let by: Vec<_> = refused.iter().map(|event| event.actors[0]).collect();
    let wanted = [
        format!("{} {DUELS}", topics::AGREEMENT_ASKED),
        format!("{} refused", topics::AGREEMENT_REFUSED),
    ];
    check(
        is_away && told == wanted && by == [Some(trip.drive.player)],
        format!(
            "the ship is in another area than the one where the game began: {is_away}. The mod hears {told:?}, and {by:?} refused the duel. The pilot is {:?}",
            trip.drive.player
        ),
    )
}

/// The bottom of a sea and a moon without air. The bike moves under water too, and more slowly.
const OTHER_WORLDS: &str = r#"
schema = 1

[[records]]
record = "kjk.space:body/dantooine"
[records.fields]
sites = ["probe.far:site/sea", "probe.far:site/moon"]

[[records]]
record = "probe.far:site/sea"
[records.fields]
module = "sea"
medium = "water"

[[records]]
record = "probe.far:site/moon"
[records.fields]
module = "moon"
gravity = 0.166
medium = "vacuum"

[[records]]
record = "kjk.vehicles:vehicle/speeder_bike"
[records.fields.tuning]
water = "kjk.vehicles:handling/droid_hover"
"#;

/// How high a character jumps, in metres. `step` makes one tick and returns the height of the
/// character in units.
fn jumps(mut step: impl FnMut(Command) -> Result<f32, String>) -> Result<f32, String> {
    let mut floor = 0.0;
    for _ in 0..TICKS_A_SECOND / 2 {
        floor = step(Command::default())?;
    }
    let jump = Command {
        up: 127,
        ..Command::default()
    };
    step(jump)?;
    let mut highest = floor;
    for _ in 0..4 * TICKS_A_SECOND {
        let now = step(Command::default())?;
        if now > highest {
            highest = now;
        }
    }
    Ok((highest - floor) * UNIT)
}

/// The record of a site says how strong the gravity of its area is and what the area is filled
/// with. The area is the same in a session with one cell and in one with several.
fn other_worlds() -> Result<String, String> {
    let (vehicles, universe) = catalogs_with("probe.far", &[("far.rec.toml", OTHER_WORLDS)])?;
    let (vehicles, universe) = (Arc::new(vehicles), Arc::new(universe));
    let area =
        |name: &str| level_of(name, ground(), &vehicles).with_universe(Arc::clone(&universe));
    let mut heights = Vec::new();
    for name in ["meadow", "moon"] {
        let mut drive = Drive::in_frame(area(name), CellFrame::root(SPACE), 1)?;
        let several = jumps(|command| {
            drive.step(command, None);
            Ok(drive.character()?.origin[2])
        })?;
        let world = SimWorld::new(WorldConfig::one_seat(), area(name));
        let mut world = world.map_err(|error| error.to_string())?;
        let mut tick = 0;
        let alone = jumps(|command| {
            tick += 1;
            let mut input = TickInput::default();
            input.insert(PILOT, command);
            sim::step(&mut world, tick, &input, TICK_MS, StepReason::Authority);
            let body = world.snapshot().body(PILOT).and_then(|body| body.player);
            Ok(body.ok_or("the player is gone")?.origin[2])
        })?;
        heights.push([several, alone]);
    }
    let [usual, moon] = [heights[0], heights[1]];
    let is_higher = (0..2).all(|nth| usual[nth] > 0.2 && moon[nth] > 3.0 * usual[nth]);
    let mut ways = Vec::new();
    for name in ["meadow", "sea", "moon"] {
        let frame = CellFrame::root(SPACE);
        let mut drive =
            Drive::in_frame(area(name), frame, 1)?.parked(BIKE, [0.0, 2.0, 0.9], false)?;
        drive.enter(0);
        let from = drive.body()?.body.pos;
        drive.run(ahead(1.0), 2.0);
        let bike = drive.body()?;
        let way = bike.body.pos.minus(from);
        ways.push((bike.tuning, way[0].hypot(way[1])));
    }
    let [air, water, vacuum] = [ways[0], ways[1], ways[2]];
    let is_moved = air.0 == id("kjk.vehicles:handling/speeder_hover")
        && water.0 == id("kjk.vehicles:handling/droid_hover")
        && vacuum.0 == InternId::NONE
        && (5.0..13.0).contains(&water.1)
        && air.1 > 2.0 * water.1;
    let none = OTHER_WORLDS.replace("gravity = 0.166", "gravity = 0.0");
    let is_refused = catalogs_with("probe.far", &[("far.rec.toml", &none)])
        .is_err_and(|error| error.contains("the gravity is between 0.1 and 3"));
    check(
        is_higher && is_moved && is_refused,
        format!(
            "a character jumps {usual:.2?} m high in a meadow and {moon:.2?} m on a moon, with several cells and with one. In two seconds a bike goes {:.0} m in a meadow, {:.0} m under water and {:.0} m on the moon, where it has no way to move. A site without gravity is refused: {is_refused}",
            air.1, water.1, vacuum.1
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "an area has the gravity and the medium of its site",
            other_worlds(),
        ),
        (
            "a ship lands on Dantooine and takes off again",
            there_and_back(),
        ),
        (
            "a ship takes off from the area where the game begins",
            from_the_ground(),
        ),
        (
            "starts that a pilot stops at once use one cell",
            keeps_one_berth(),
        ),
        (
            "a player who comes on board before the start",
            waits_for_its_crew(),
        ),
        (
            "a ship that no other server takes in turns round",
            turns_round(),
        ),
        (
            "a player still has the items in space, in the ship and after a landing",
            keeps_the_items(),
        ),
        (
            "the ramp of a landed ship comes down again for a player who comes back",
            comes_back_over_the_ramp(),
        ),
        (
            "the console's cheats work for a player in space",
            cheats_in_space(),
        ),
        ("ships that cannot land", refuses()),
        ("a ship turns back when there is no place", turns_back()),
        (
            "a ship turns back from an area that is broken",
            broken_area(),
        ),
        ("a ship waits above an area that is full", full_area()),
        (
            "a landing that is saved, turned round and replayed",
            repeats(),
        ),
        (
            "the pilot of a ship in space answers for it",
            pilot_answers(),
        ),
    ]
}
