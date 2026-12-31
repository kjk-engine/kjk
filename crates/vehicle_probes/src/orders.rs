//! Checks of what mods can order for vehicles: they create and remove them, put characters into
//! seats, change parts, tell AI pilots what to do, and make ships dock and travel.
//!
//! The mods of these checks are native ones whose systems run in every tick. The checks of the
//! modules are in [`crate::mods`].

use std::fmt::Debug;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use collision::BoxWorld;
use sim::hooks::{Hooks, ModHooks};
use sim::moves::view_angles;
use sim::probe::{Checks, check};
use sim::{Command, Level, Seat, TickInput, Universe, UniverseHead, UniverseLoadPolicy};
use sim_core::campaign::Request;
use sim_core::cold_cx::ColdCx;
use sim_core::craft::{
    Camp, CraftRequest, Journey, MOST_NEW_CRAFTS, NewCraft, PilotOrder, ShipFacts, Stat, under_way,
};
use sim_core::events::{fact, topics};
use sim_core::systems::{Cadence, Called, Cursor, System, SystemHook, Work};
use sim_core::{CraftPos, InternId, PartInstanceId, SimId};
use sim_world::craft::{Contact, CraftPilot, CraftState, CraftSystems, Order};
use vehicle_api::VehicleCatalog;

use crate::docks::{ABOARD, DOCK_FRONT, GAP_M, Voyage, level_of};
use crate::guns::put_as;
use crate::landing::CAVE;
use crate::news::Heard;
use crate::travel::{DANTOOINE, DANTOOINE_SYSTEM, TATOO_SYSTEM, Trip, id};
use crate::{BIKE, CELL, COURIER, Drive, TICKS_A_SECOND, ahead, ground, soles, vehicles};

/// The two mods of the checks. The first one does everything, and the second one tries to change
/// what belongs to the first.
const MODS: [&str; 2] = ["probe.orders", "probe.thief"];
const REGULAR: &str = "kjk.vehicles:pilot/regular";
const PATROL: &str = "kjk.vehicles:pilot/patrol";
/// A number that no craft and no character has.
pub(crate) const NOBODY: SimId = SimId(0x3fff_0000);
/// A faction that is nobody's enemy in these checks.
const NEUTRAL: Camp = Camp::Faction(3);

/// What the mods ask for in the next tick, each with the number of its mod.
type Asks = Arc<Mutex<Vec<(u32, CraftRequest)>>>;

fn open(asks: &Asks) -> MutexGuard<'_, Vec<(u32, CraftRequest)>> {
    asks.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The ship that a check asks for, and what the mods read of it.
type Seen = Arc<Mutex<(Option<SimId>, Option<ShipFacts>)>>;

struct Asker {
    index: u32,
    asks: Asks,
    seen: Seen,
}

impl SystemHook for Asker {
    fn run(&self, _: Work, _: Cursor, _: u64, cx: &mut ColdCx<'_>) -> Called {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(ship) = seen.0.take() {
            let crafts = cx.campaign().ok().and_then(|campaign| campaign.crafts());
            seen.1 = crafts.and_then(|crafts| crafts.ship(ship));
        }
        drop(seen);
        let asks = std::mem::take(&mut *open(&self.asks));
        let (own, others): (Vec<_>, Vec<_>) =
            asks.into_iter().partition(|(of, _)| *of == self.index);
        *open(&self.asks) = others;
        let mut own = own.into_iter();
        let done = own.try_for_each(|(_, request)| cx.request(Request::Craft(request)));
        Called {
            fuel: 1_000,
            more: done.map(|()| None),
        }
    }
}

/// The mods of a check, and what its players do meanwhile.
pub(crate) struct Mods {
    asks: Asks,
    seen: Seen,
    pub input: TickInput,
    /// Whether the second mod has the permission to remove what it did not create.
    may_remove: bool,
}

struct Profile(Asks, Seen, bool);

impl ModHooks for Profile {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks::default();
        if self.2 {
            hooks.vehicle_removers.insert(1);
        }
        for (index, id) in (0..).zip(MODS) {
            hooks.mod_ids.insert(index, id.to_string());
            hooks.systems.push(System {
                mod_index: index,
                mod_id: id.to_string(),
                cadence: Cadence::EveryTick,
                run_in_dialogue: false,
                on_time_advance: false,
                hook: Arc::new(Asker {
                    index,
                    asks: Arc::clone(&self.0),
                    seen: Arc::clone(&self.1),
                }),
            });
        }
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0x0D; 32]
    }
}

impl Mods {
    pub fn new(seats: u8) -> Self {
        let mut input = TickInput::default();
        for seat in 0..seats {
            input.insert(Seat(seat), Command::default());
        }
        Self {
            asks: Asks::default(),
            seen: Seen::default(),
            input,
            may_remove: false,
        }
    }

    pub fn hooks(&self) -> Arc<dyn ModHooks> {
        let (asks, seen) = (Arc::clone(&self.asks), Arc::clone(&self.seen));
        Arc::new(Profile(asks, seen, self.may_remove))
    }

    /// What a mod reads of the ship `id` in the next tick.
    fn reads(&self, drive: &mut Drive, id: SimId) -> Result<ShipFacts, String> {
        let open = || self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        *open() = (Some(id), None);
        drive.tick(&self.input);
        let found = open().1;
        found.ok_or_else(|| "a mod cannot read where the ship is".to_string())
    }

    pub fn wait(&self, drive: &mut Drive, seconds: f32) {
        for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
            drive.tick(&self.input);
        }
    }

    /// The mod `of` asks for `requests` in one tick. What the mods hear then.
    pub fn ask(&self, drive: &mut Drive, of: u32, requests: Vec<CraftRequest>) -> Heard {
        drive.universe.keep_mod_events(true);
        open(&self.asks).extend(requests.into_iter().map(|request| (of, request)));
        // The answers come in the next tick.
        drive.tick(&self.input);
        drive.tick(&self.input);
        Heard::from(&mut drive.universe)
    }

    /// The same for one request. The answer is why it was refused, or "done".
    pub fn try_as(&self, drive: &mut Drive, of: u32, request: CraftRequest) -> String {
        why(&self.ask(drive, of, vec![request]))
    }

    pub fn tries(&self, drive: &mut Drive, request: CraftRequest) -> String {
        self.try_as(drive, 0, request)
    }

    /// The first mod creates a craft, which has to work.
    fn creates(&self, drive: &mut Drive, new: NewCraft) -> Result<SimId, String> {
        let heard = self.ask(drive, 0, vec![CraftRequest::Create(new)]);
        (created(&heard).first().copied()).ok_or_else(|| format!("no craft came: {}", why(&heard)))
    }
}

pub(crate) fn why(heard: &Heard) -> String {
    let refused = heard.of(topics::CHANGE_REFUSED);
    let reasons = (refused.iter()).map(|event| fact(&event.payload, "reason").unwrap_or("?"));
    let reasons: Vec<&str> = reasons.collect();
    match reasons.is_empty() {
        true => "done".to_string(),
        false => reasons.join(" and "),
    }
}

/// The new crafts that the events tell of.
fn created(heard: &Heard) -> Vec<SimId> {
    let told = heard.of(topics::VEHICLE_CREATED);
    told.iter().filter_map(|event| event.actors[0]).collect()
}

/// A craft without an AI pilot, `at` metres from `near`.
pub(crate) fn new(vehicle: &str, near: SimId, at: [f32; 3]) -> NewCraft {
    let (turn, at_cm) = NewCraft::whole(0.0, at).unwrap_or_else(Default::default);
    NewCraft {
        vehicle: InternId::of(vehicle),
        pilot: None,
        near,
        key: 0,
        turn,
        at_cm,
        exact: None,
    }
}

fn flown(pilot: &str, new: NewCraft) -> NewCraft {
    NewCraft {
        pilot: Some((InternId::of(pilot), NEUTRAL)),
        ..new
    }
}

/// What was not as it should be.
#[derive(Default)]
pub(crate) struct Notes(Vec<String>, usize);

impl Notes {
    pub fn same<T: PartialEq + Debug>(&mut self, what: &str, found: T, wanted: T) {
        self.1 += 1;
        if found != wanted {
            self.0.push(format!("{what}: {found:?} and not {wanted:?}"));
        }
    }

    /// Whether `found` is within `room` metres of `wanted`.
    pub fn near(&mut self, what: &str, found: [f64; 3], wanted: [f64; 3], room: f64) {
        self.1 += 1;
        let off = apart(found, wanted);
        if off > room {
            self.0.push(format!(
                "{what}: {found:.2?} is {off:.2} m from {wanted:.2?}"
            ));
        }
    }

    pub fn end(self, says: &str) -> Result<String, String> {
        check(
            self.0.is_empty(),
            match self.0.is_empty() {
                true => format!("{says}. {} things are as they should be", self.1),
                false => self.0.join(" | "),
            },
        )
    }
}

pub(crate) fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    let squares = (0..3).map(|axis| (a[axis] - b[axis]).powi(2));
    squares.sum::<f64>().sqrt()
}

pub(crate) fn craft(drive: &mut Drive, id: SimId) -> Result<CraftState, String> {
    let state = drive.universe.craft(id);
    state.ok_or_else(|| format!("{id:?} is gone"))
}

/// Where a craft is, in metres, and in which direction its nose points.
pub(crate) fn place(drive: &mut Drive, id: SimId) -> Result<([f64; 3], [f32; 3]), String> {
    let body = craft(drive, id)?.body.ok_or("the craft has no body")?.body;
    Ok((body.pos.metres(), body.rot.turn_f32([1.0, 0.0, 0.0])))
}

fn systems(drive: &mut Drive, id: SimId) -> Result<CraftSystems, String> {
    craft(drive, id)?
        .systems
        .ok_or("the craft has no systems".into())
}

fn pilot(drive: &mut Drive, id: SimId) -> Result<CraftPilot, String> {
    let pilot = craft(drive, id)?.pilot;
    pilot.ok_or("the craft has no pilot".into())
}

/// The player in the pilot's seat of a courier in open space, whose nose points along the Y axis.
fn in_space(mods: &Mods) -> Result<Drive, String> {
    in_space_with(mods, vehicles()?)
}

/// The same with the vehicles of `catalog`.
pub(crate) fn in_space_with(mods: &Mods, catalog: VehicleCatalog) -> Result<Drive, String> {
    let level = level_of("void", BoxWorld::new(), &Arc::new(catalog));
    in_courier(level.with_mods(Some(mods.hooks())))
}

/// The same in `level`, which is open space.
pub(crate) fn in_courier(level: Level) -> Result<Drive, String> {
    let mut drive = Drive::in_level(level, true)?;
    let from = soles(&drive.character()?);
    let at = [from[0] + 0.6, from[1] - 6.5, from[2] + 1.0];
    drive.craft = put_as(&mut drive, COURIER, at, (90.0, [0.0; 3]), |_| {})?;
    drive.enter(0);
    drive.seated(0)?;
    Ok(drive)
}

/// How many vehicles are in the cell.
pub(crate) fn count(drive: &mut Drive) -> Result<usize, String> {
    Ok(drive
        .snapshot()?
        .crafts
        .iter()
        .filter(|(_, craft)| craft.systems.is_some())
        .count())
}

/// Sets how many vehicles a cell can have before mods cannot create more.
fn allow(drive: &mut Drive, most: usize) -> Result<(), String> {
    allow_of(drive, |orders| {
        orders.crafts = i32::try_from(most).unwrap_or(i32::MAX)
    })
}

/// Changes the limits of what mods can create.
pub(crate) fn allow_of(
    drive: &mut Drive,
    change: impl FnOnce(&mut rules::VehiclesOrdersRules),
) -> Result<(), String> {
    (drive.change_rules(|rules| change(&mut rules.vehicles.orders))).map(|_| ())
}

/// What the log says about the last thing that went wrong in the vehicles of the first mod, and
/// in its system.
pub(crate) fn last_faults(drive: &mut Drive) -> Result<[String; 2], String> {
    let cell = drive.universe.cell_mut(CELL).ok_or("no cell")?;
    let costs = cell.sim().mod_costs();
    let own = costs.into_iter().find(|cost| cost.mod_index == 0);
    let own = own.ok_or("the mod has no costs")?;
    Ok([own.vehicles.last_fault, own.system.last_fault]
        .map(|fault| fault.unwrap_or_else(String::new)))
}

/// Saves the game and goes on with the loaded one.
pub(crate) fn reload(drive: &mut Drive) -> Result<(), String> {
    let head = drive.universe.to_head().encode();
    let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
    let level = drive.level.clone();
    let loaded = Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default());
    drive.universe = loaded.map_err(|error| error.to_string())?.universe;
    Ok(())
}

/// A mod creates ships around a player who flies, and takes them away again.
fn ships_come_and_go() -> Result<String, String> {
    let mods = Mods::new(1);
    let mut drive = in_space(&mods)?;
    let (ship, player) = (drive.craft, drive.player);
    let mut notes = Notes::default();
    let from = place(&mut drive, ship)?.0;

    // The player sits in the ship, so the place is measured from the ship and along its axes.
    let (turn, at_cm) = NewCraft::whole(90.0, [100.0, 0.0, 5.0]).unwrap_or_else(Default::default);
    let first = NewCraft {
        key: 7,
        turn,
        at_cm,
        ..flown(REGULAR, new(COURIER, player, [0.0; 3]))
    };
    let heard = mods.ask(&mut drive, 0, vec![CraftRequest::Create(first)]);
    let told = heard.list(&["vehicle."], &["mod", "key", "vehicle"]);
    notes.same(
        "the event",
        told,
        vec!["vehicle.created probe.orders 7 courier".into()],
    );
    let actors = heard.0.first().map(|event| event.actors[1]);
    notes.same("whom the new ship is near", actors, Some(Some(player)));
    let own = *created(&heard).first().ok_or("no ship came")?;
    let (at, nose) = place(&mut drive, own)?;
    notes.near(
        "a new ship",
        at,
        [from[0], from[1] + 100.0, from[2] + 5.0],
        0.1,
    );
    notes.same(
        "its nose",
        nose.map(f32::round),
        [-1.0, 0.0, 0.0].map(f32::round),
    );
    let state = craft(&mut drive, own)?;
    let who = state
        .pilot
        .map(|pilot| (pilot.skill, pilot.party, pilot.faction));
    notes.same("its pilot", who, Some((InternId::of(REGULAR), false, 3)));
    let parts = state.systems.ok_or("the new ship has no parts")?.parts;
    let numbers = parts
        .iter()
        .filter(|part| part.instance != PartInstanceId::default());
    notes.same("parts with a number", numbers.count(), parts.len());

    // Another one at the same place goes over the first.
    let second = mods.creates(&mut drive, first)?;
    let above = place(&mut drive, second)?.0;
    notes.near(
        "a ship over another one",
        above,
        [at[0], at[1], at[2] + 40.0],
        1.0,
    );

    let cases = [
        (
            "an unknown vehicle",
            new("probe:vehicle/none", player, [50.0, 0.0, 0.0]),
            "name",
        ),
        (
            "an unknown pilot",
            flown("probe:pilot/none", new(COURIER, player, [50.0; 3])),
            "name",
        ),
        (
            "a bike in space",
            new(BIKE, player, [50.0, 0.0, 0.0]),
            "vehicle",
        ),
        (
            "a ship near nobody",
            new(COURIER, NOBODY, [50.0, 0.0, 0.0]),
            "vehicle",
        ),
    ];
    for (what, new, wanted) in cases {
        notes.same(
            what,
            mods.tries(&mut drive, CraftRequest::Create(new)).as_str(),
            wanted,
        );
    }

    // At most eight in one tick.
    let row = |many: usize| {
        let at = (0..many).map(|nth| [200.0 + 40.0 * nth as f32, 0.0, 0.0]);
        at.map(|at| CraftRequest::Create(new(COURIER, ship, at)))
            .collect::<Vec<_>>()
    };
    let before = count(&mut drive)?;
    let many = mods.ask(&mut drive, 0, row(MOST_NEW_CRAFTS + 1));
    notes.same("ships of a tick with too many", created(&many).len(), 0);
    let [_, said] = last_faults(&mut drive)?;
    notes.same(
        "the log names the limit",
        said.contains(&MOST_NEW_CRAFTS.to_string()),
        true,
    );
    let many = mods.ask(&mut drive, 0, row(MOST_NEW_CRAFTS));
    notes.same("ships of a tick", created(&many).len(), MOST_NEW_CRAFTS);
    let now = count(&mut drive)?;
    notes.same("ships in the cell", now, before + MOST_NEW_CRAFTS);

    // The cell is full.
    allow(&mut drive, now)?;
    let more = new(COURIER, ship, [0.0, 300.0, 0.0]);
    notes.same(
        "a full cell",
        mods.tries(&mut drive, CraftRequest::Create(more)).as_str(),
        "full",
    );
    let [full, _] = last_faults(&mut drive)?;
    notes.same("the log names the cell", full.contains("cell 0"), true);
    allow(&mut drive, now + 1)?;
    let last = mods.creates(&mut drive, more)?;

    let said = crate::goes_on_in(&mut drive, crate::ahead(1.0))?;
    // Who made a ship is a part of a save.
    reload(&mut drive)?;
    let remove = |craft: SimId| CraftRequest::Remove { craft };
    notes.same(
        "another mod's ship",
        mods.try_as(&mut drive, 1, remove(last)).as_str(),
        "vehicle",
    );
    notes.same(
        "the player's ship",
        mods.tries(&mut drive, remove(ship)).as_str(),
        "vehicle",
    );
    notes.same(
        "a ship that is gone",
        mods.tries(&mut drive, remove(NOBODY)).as_str(),
        "vehicle",
    );
    let before = count(&mut drive)?;
    notes.same(
        "its own ship",
        mods.tries(&mut drive, remove(last)).as_str(),
        "done",
    );
    notes.same("ships that are left", count(&mut drive)?, before - 1);
    notes.same(
        "the same ship again",
        mods.tries(&mut drive, remove(last)).as_str(),
        "vehicle",
    );
    // Nobody can get out where there is no ground.
    let out = CraftRequest::Unseat { who: player };
    notes.same(
        "getting out in space",
        mods.tries(&mut drive, out).as_str(),
        "room",
    );
    notes.end(&format!("{now} ships, and a loaded game is {said}"))
}

/// A mod with the permission for it removes ships that it did not create.
fn others_go() -> Result<String, String> {
    let mods = Mods {
        may_remove: true,
        ..Mods::new(1)
    };
    let mut drive = in_space(&mods)?;
    let (ship, player) = (drive.craft, drive.player);
    let mut notes = Notes::default();
    let of_mod = mods.creates(&mut drive, new(COURIER, player, [100.0, 0.0, 0.0]))?;
    let at = place(&mut drive, ship)?.0.map(|part| part as f32);
    let of_level = [at[0] + 80.0, at[1], at[2]];
    let of_level = put_as(&mut drive, COURIER, of_level, (0.0, [0.0; 3]), |_| {})?;
    let before = count(&mut drive)?;
    let remove = |craft: SimId| CraftRequest::Remove { craft };
    let cases = [
        (
            "a ship of the level without the permission",
            0,
            of_level,
            "vehicle",
        ),
        ("a ship of another mod", 1, of_mod, "done"),
        ("a ship of the level", 1, of_level, "done"),
        ("a ship with somebody in it", 1, ship, "not_now"),
    ];
    for (what, of, craft, wanted) in cases {
        let found = mods.try_as(&mut drive, of, remove(craft));
        notes.same(what, found.as_str(), wanted);
    }
    notes.same("ships that are left", count(&mut drive)?, before - 2);
    notes.end("only the mod with the permission removes the ships of others")
}

/// A mod lets a pilot stand up in a ship with rooms.
fn stands_up_inside() -> Result<String, String> {
    let mods = Mods {
        may_remove: true,
        ..Mods::new(1)
    };
    let level = level_of("void", BoxWorld::new(), &Arc::new(vehicles()?));
    let drive = Drive::in_level(level.with_mods(Some(mods.hooks())), true)?;
    let mut voyage = Voyage::from_drive(drive, GAP_M, 0.0)?.with_insides()?;
    let (player, ship) = (voyage.drive.player, voyage.drive.craft);
    let mut notes = Notes::default();
    let out = CraftRequest::Unseat { who: player };
    let heard = mods.ask(&mut voyage.drive, 0, vec![out]);
    notes.same("the change", why(&heard).as_str(), "done");
    let told = heard.list(&["vehicle.left"], &["vehicle", "seat"]);
    notes.same("the event", told, vec!["vehicle.left courier pilot".into()]);
    voyage.stands_in(ABOARD)?;
    let again = mods.tries(&mut voyage.drive, out);
    notes.same("somebody who stands", again.as_str(), "seat");
    let gone = mods.try_as(&mut voyage.drive, 1, CraftRequest::Remove { craft: ship });
    notes.same("a ship with rooms", gone.as_str(), "not_now");
    notes.end("the pilot stands beside the seat in the ship")
}

/// On a planet a new vehicle stands on the ground, and it needs room.
fn on_the_ground() -> Result<String, String> {
    let mut mods = Mods::new(1);
    let level = Trip::area("cave", ground())?;
    let mut drive = Drive::in_level(level.with_mods(Some(mods.hooks())), false)?;
    // The player looks along the Y axis.
    let state = drive.character()?;
    let mut angles = view_angles(0.0, 90.0);
    angles[1] = angles[1].wrapping_sub(state.view_offset[1]);
    let command = Command {
        angles,
        ..Command::default()
    };
    mods.input.insert(Seat(0), command);
    mods.wait(&mut drive, 0.2);
    let player = drive.player;
    let from = soles(&drive.character()?).map(f64::from);
    let mut notes = Notes::default();
    let bike = mods.creates(&mut drive, new(BIKE, player, [10.0, 0.0, 0.0]))?;
    let (at, nose) = place(&mut drive, bike)?;
    notes.near(
        "a bike",
        [at[0], at[1], 0.0],
        [from[0], from[1] + 10.0, 0.0],
        0.1,
    );
    notes.same(
        "its nose",
        nose.map(f32::round),
        [0.0, 1.0, 0.0].map(f32::round),
    );
    let ship = mods.creates(&mut drive, new(COURIER, player, [0.0, -40.0, 3.5]))?;
    let facts = mods.reads(&mut drive, ship)?;
    notes.same(
        "the area of a ship",
        [facts.system, facts.near, facts.site, facts.goal].map(InternId),
        [
            id(DANTOOINE_SYSTEM),
            id(DANTOOINE),
            id(CAVE),
            InternId::NONE,
        ],
    );
    let high = mods.creates(&mut drive, new(COURIER, player, [0.0, 40.0, 60.0]))?;
    let there = place(&mut drive, high)?.0;
    let wanted = [from[0] - 40.0, from[1], from[2] + 60.0];
    notes.near("a ship in the air", there, wanted, 0.1);
    let landed = place(&mut drive, ship)?.0;
    mods.wait(&mut drive, 2.0);
    let [bike_z, ship_z] = [(bike, at), (ship, landed)].map(|(id, at)| {
        let now = place(&mut drive, id).map_or([f64::NAN; 3], |(now, _)| now);
        (at[2] - from[2], apart(now, at))
    });
    notes.same("the bike stays", bike_z.1 < 0.15, true);
    notes.same("the ship stays", ship_z.1 < 0.15, true);
    let cases = [
        (
            "a bike high in the air",
            new(BIKE, player, [20.0, 0.0, 60.0]),
        ),
        (
            "a ship in the wall",
            new(COURIER, player, [0.0, -300.0, 2.0]),
        ),
        ("a bike on the player", new(BIKE, player, [0.0; 3])),
        ("a bike in another one", new(BIKE, player, [10.5, 0.0, 0.0])),
        (
            "a bike beyond the ground",
            new(BIKE, player, [1_200.0, 0.0, 0.0]),
        ),
        (
            "a ship too far away",
            new(COURIER, high, [20_000.0, 0.0, 0.0]),
        ),
    ];
    for (what, new) in cases.into_iter().take(5) {
        notes.same(
            what,
            mods.tries(&mut drive, CraftRequest::Create(new)).as_str(),
            "room",
        );
    }
    let (_, new) = cases[5];
    let far = mods.creates(&mut drive, new)?;
    let from = place(&mut drive, high)?.0;
    notes.near(
        cases[5].0,
        place(&mut drive, far)?.0,
        [from[0], from[1] + 20_000.0, from[2]],
        5.0,
    );
    notes.end(&format!(
        "the bike is {:.2} m high and the ship {:.2} m, and they move {:.3} m and {:.3} m in 2 seconds",
        bike_z.0, ship_z.0, bike_z.1, ship_z.1
    ))
}

/// A mod seats two players and lets them out.
fn crews() -> Result<String, String> {
    let mods = Mods::new(2);
    let level = crate::level_on(ground(), vehicles()?)?;
    let mut drive = Drive::with_seats(level.with_mods(Some(mods.hooks())), false, 2)?;
    let guest = drive.snapshot()?.body(Seat(1)).map(|body| body.id);
    let guest = guest.ok_or("there is no second player")?;
    let player = drive.player;
    let mut notes = Notes::default();
    let bike = mods.creates(&mut drive, new(BIKE, player, [60.0, 0.0, 0.0]))?;
    let ship = mods.creates(&mut drive, new(COURIER, player, [0.0, 60.0, 2.0]))?;
    drive.craft = bike;
    let sits = |craft: SimId, who: SimId, seat: &str| CraftRequest::Seat {
        craft,
        who,
        seat: match seat {
            "" => InternId::NONE,
            seat => InternId::of(seat),
        },
    };
    let heard = mods.ask(&mut drive, 0, vec![sits(bike, player, "")]);
    let told = heard.list(&["vehicle."], &["vehicle", "seat"]);
    notes.same(
        "getting on",
        told,
        vec!["vehicle.entered speeder_bike pilot".into()],
    );
    notes.same("the player's seat", drive.seat()?, Some(0));
    let cases = [
        ("any seat again", sits(bike, player, ""), "done"),
        ("the same seat again", sits(bike, player, "pilot"), "done"),
        ("a ship from the bike", sits(ship, player, ""), "not_now"),
        ("a taken seat", sits(bike, guest, "pilot"), "seat"),
        (
            "a seat that the ship does not have",
            sits(ship, guest, "bridge"),
            "seat",
        ),
        ("somebody who is not there", sits(ship, NOBODY, ""), "actor"),
        ("a bike as the pilot", sits(ship, bike, ""), "actor"),
        (
            "a ship that is not there",
            sits(NOBODY, guest, ""),
            "vehicle",
        ),
        ("the second seat", sits(ship, guest, "copilot"), "done"),
        ("any seat for the copilot", sits(ship, guest, ""), "done"),
        (
            "a bike with its rider",
            CraftRequest::Remove { craft: bike },
            "not_now",
        ),
        (
            "somebody who is not there gets out",
            CraftRequest::Unseat { who: NOBODY },
            "seat",
        ),
    ];
    for (what, request, wanted) in cases {
        notes.same(what, mods.tries(&mut drive, request).as_str(), wanted);
    }
    let seats = craft(&mut drive, ship)?
        .seats
        .ok_or("the ship has no seats")?;
    let crew: Vec<_> = seats.0.iter().map(|seat| seat.occupant).take(2).collect();
    notes.same("the crew of the ship", crew, vec![None, Some(guest)]);
    // Another seat of the same ship.
    notes.same(
        "the pilot's seat",
        mods.tries(&mut drive, sits(ship, guest, "pilot")).as_str(),
        "done",
    );
    let seats = craft(&mut drive, ship)?
        .seats
        .ok_or("the ship has no seats")?;
    let crew: Vec<_> = seats.0.iter().map(|seat| seat.occupant).take(2).collect();
    notes.same("the crew after that", crew, vec![Some(guest), None]);

    let gets_off = CraftRequest::Unseat { who: player };
    let heard = mods.ask(&mut drive, 0, vec![gets_off]);
    let told = heard.list(&["vehicle.left"], &["vehicle", "seat"]);
    notes.same(
        "getting off",
        told,
        vec!["vehicle.left speeder_bike pilot".into()],
    );
    notes.same("the player's seat afterwards", drive.seat()?, None);
    let stands = soles(&drive.character()?).map(f64::from);
    let away = apart(stands, place(&mut drive, bike)?.0);
    notes.same("the player stands beside the bike", away < 3.0, true);
    notes.same(
        "getting off again",
        mods.tries(&mut drive, gets_off).as_str(),
        "seat",
    );
    let remove = CraftRequest::Remove { craft: bike };
    notes.same(
        "the empty bike",
        mods.tries(&mut drive, remove).as_str(),
        "done",
    );
    notes.end("a player sits down from 60 m away and gets off again")
}

/// A mod changes the hull and the parts of a ship.
fn repairs() -> Result<String, String> {
    let mods = Mods::new(1);
    let mut drive = in_space(&mods)?;
    let near = drive.craft;
    let craft = mods.creates(&mut drive, new(COURIER, near, [200.0, 0.0, 0.0]))?;
    let mut notes = Notes::default();
    let whole = systems(&mut drive, craft)?.hull;
    let hull = |points: i32| CraftRequest::Hull { craft, points };
    let steps = [
        (-500, whole - 500, vec![]),
        (5_000, whole, vec![]),
        (-5_000, 0, vec!["vehicle.disabled courier".to_string()]),
        (100, 100, vec![]),
        (i32::MAX, whole, vec![]),
    ];
    for (points, wanted, events) in steps {
        let heard = mods.ask(&mut drive, 0, vec![hull(points)]);
        notes.same(
            &format!("the hull after {points}"),
            systems(&mut drive, craft)?.hull,
            wanted,
        );
        let told = heard.list(&["vehicle.", "change."], &["vehicle"]);
        notes.same(&format!("the events of {points}"), told, events);
    }

    let point = InternId::of;
    let part = |hardpoint: &str, integrity: u32| CraftRequest::Part {
        craft,
        hardpoint: point(hardpoint),
        integrity,
    };
    let requests = vec![
        part("engine_left", 400),
        part("gun_left", 900),
        part("shield", 0),
    ];
    let heard = mods.ask(&mut drive, 0, requests);
    let told = heard.list(&["vehicle."], &["part", "was", "now"]);
    let wanted = [
        "vehicle.part_changed engine_left working worn",
        "vehicle.part_changed shield working broken",
    ];
    notes.same(
        "parts that wear down",
        told,
        wanted.map(String::from).to_vec(),
    );
    let found = systems(&mut drive, craft)?;
    let at = |systems: &CraftSystems, hardpoint: &str| {
        let mut parts = systems.parts.iter();
        parts
            .find(|part| part.hardpoint == point(hardpoint))
            .copied()
    };
    let strength = ["engine_left", "gun_left", "shield"]
        .map(|name| at(&found, name).map(|part| part.integrity));
    notes.same("their strength", strength, [Some(400), Some(900), Some(0)]);

    let switch = |hardpoint: &str, is_on: bool| CraftRequest::Switch {
        craft,
        hardpoint: point(hardpoint),
        is_on,
    };
    let refit = |hardpoint: &str, name: &str| CraftRequest::Refit {
        craft,
        hardpoint: point(hardpoint),
        part: match name {
            "" => InternId::NONE,
            name => InternId::of(&format!("kjk.vehicles:part/{name}")),
        },
    };
    let cases = [
        ("a part that is not there", part("tail", 500), "part"),
        (
            "a switch that is not there",
            switch("utility_2", false),
            "part",
        ),
        ("a switch", switch("gun_left", false), "done"),
        (
            "a shield as the booster",
            refit("booster", "light_shield"),
            "part",
        ),
        ("an unknown part", refit("utility_2", "nothing"), "name"),
        (
            "a hardpoint that is not there",
            refit("tail", "sensor_cloak"),
            "part",
        ),
        ("a ship without its reactor", refit("reactor", ""), "part"),
        ("a new part", refit("utility_2", "sensor_cloak"), "done"),
        ("an empty hardpoint", refit("utility_1", ""), "done"),
        (
            "a vehicle that is not there",
            CraftRequest::Hull {
                craft: NOBODY,
                points: 1,
            },
            "vehicle",
        ),
    ];
    for (what, request, wanted) in cases {
        notes.same(what, mods.tries(&mut drive, request).as_str(), wanted);
    }
    let after = systems(&mut drive, craft)?;
    let gun = at(&after, "gun_left").map(|part| (part.on, part.integrity));
    notes.same("the gun that is off", gun, Some((false, 900)));
    let cloak = at(&after, "utility_2").map(|part| part.instance != PartInstanceId::default());
    notes.same("the new part has a number", cloak, Some(true));
    notes.same("the empty hardpoint", at(&after, "utility_1"), None);
    let engines = [&found, &after].map(|systems| at(systems, "engine_left"));
    notes.same("the parts that stay", engines[0], engines[1]);

    // The host refuses numbers that make no sense, before the end of the tick.
    let wrong = [
        ("too much strength", part("engine_left", 1_001), "1001"),
        (
            "a change that is too large",
            CraftRequest::Tune {
                craft,
                key: 1,
                stat: Stat::Mass,
                by: -1_001,
                for_ms: 100,
            },
            "-1001",
        ),
    ];
    for (what, request, word) in wrong {
        mods.ask(&mut drive, 0, vec![request]);
        let [_, said] = last_faults(&mut drive)?;
        notes.same(what, said.contains(word), true);
    }
    notes.end(&format!("the hull goes from {whole} to 0 and back"))
}

/// A mod sends a ship to three places, one after the other. The game is saved and loaded on the
/// way.
fn routes() -> Result<String, String> {
    let mods = Mods::new(1);
    let mut drive = in_space(&mods)?;
    let near = drive.craft;
    let mut notes = Notes::default();
    // It is on the side of the player, so it finds no enemy on its way.
    let friend = NewCraft {
        pilot: Some((InternId::of(REGULAR), Camp::Party)),
        ..new(COURIER, near, [300.0, 0.0, 0.0])
    };
    let ship = mods.creates(&mut drive, friend)?;
    let from = place(&mut drive, ship)?.0;
    let ways = [[500.0, 0.0], [500.0, 500.0], [0.0, 500.0]];
    let ways = ways.map(|[x, y]| [from[0] + x, from[1] + y, from[2]]);
    let at = |way: [f64; 3]| CraftPos::from_metres(way).ok_or("a place is out of reach");
    let [first, second, third] = ways.map(at);
    let order = |order: PilotOrder| CraftRequest::Order { craft: ship, order };
    // Whoever has no place to go to begins with the first one.
    let begins = [first?, second?, third?].map(|place| order(PilotOrder::Then(place)));
    let heard = mods.ask(&mut drive, 0, begins.to_vec());
    notes.same("three places", why(&heard).as_str(), "done");
    let left = |drive: &mut Drive| -> Result<usize, String> {
        Ok(craft(drive, ship)?
            .route
            .map_or(0, |route| route.places.len()))
    };
    notes.same("the places that wait", left(&mut drive)?, 2);
    let mut seconds = Vec::new();
    for (nth, way) in ways.into_iter().enumerate() {
        let mut ticks = 0;
        loop {
            drive.tick(&mods.input);
            ticks += 1;
            let told = Heard::from(&mut drive.universe);
            let told = told.of(topics::VEHICLE_ARRIVED);
            if told.iter().any(|event| event.actors[0] == Some(ship)) {
                break;
            }
            if ticks > 60 * TICKS_A_SECOND {
                let there = place(&mut drive, ship)?.0;
                return Err(format!(
                    "the ship never arrives at place {nth}, {way:?}. It is at {there:?}"
                ));
            }
            if nth == 1 && ticks == TICKS_A_SECOND {
                reload(&mut drive)?;
                drive.universe.keep_mod_events(true);
                notes.same("a place that waits after a load", left(&mut drive)?, 1);
            }
        }
        seconds.push(ticks as f32 / TICKS_A_SECOND as f32);
        let there = place(&mut drive, ship)?.0;
        notes.near(&format!("place {nth}"), there, way, 105.0);
    }
    mods.wait(&mut drive, 1.0);
    notes.same("no place waits any more", left(&mut drive)?, 0);

    // Another order ends a route, and a route has a longest length.
    let hold = order(PilotOrder::Hold(None));
    let then = order(PilotOrder::Then(first?));
    mods.ask(&mut drive, 0, vec![hold, then]);
    // It is at the place of the stop already, so it flies on at once. It still attacks nobody.
    let flies = pilot(&mut drive, ship)?.order;
    notes.same("a place after a stop", flies, Order::Hold(first?));
    mods.ask(&mut drive, 0, vec![then]);
    notes.same("one more place", left(&mut drive)?, 1);
    mods.ask(&mut drive, 0, vec![order(PilotOrder::Free)]);
    notes.same("a route after another order", left(&mut drive)?, 0);
    allow_of(&mut drive, |orders| orders.route_places = 1)?;
    let far = order(PilotOrder::Go(third?));
    let many = mods.ask(&mut drive, 0, vec![far, then, then]);
    notes.same("a route that is too long", why(&many).as_str(), "full");
    notes.end(&format!(
        "the ship needs {seconds:.1?} s for the three ways"
    ))
}

/// A mod hires AI pilots and tells them what to do.
fn pilots() -> Result<String, String> {
    let mods = Mods::new(1);
    let mut drive = in_space(&mods)?;
    let near = drive.craft;
    let mut notes = Notes::default();
    let flown = |at| flown(REGULAR, new(COURIER, near, at));
    let first = mods.creates(&mut drive, flown([300.0, 0.0, 0.0]))?;
    let second = mods.creates(&mut drive, flown([300.0, 200.0, 0.0]))?;
    let third = mods.creates(&mut drive, flown([300.0, -200.0, 0.0]))?;
    let empty = mods.creates(&mut drive, new(COURIER, near, [300.0, 0.0, 100.0]))?;
    let order = |craft: SimId, order: PilotOrder| CraftRequest::Order { craft, order };

    // It goes to a place, and the mod hears when it is there.
    let from = place(&mut drive, first)?.0;
    let goal = [from[0] + 900.0, from[1], from[2] + 200.0];
    let there = CraftPos::from_metres(goal).ok_or("the place is out of reach")?;
    let went = mods.tries(&mut drive, order(first, PilotOrder::Go(there)));
    notes.same("a way", went.as_str(), "done");
    let mut arrived = None;
    for tick in 0..60 * TICKS_A_SECOND {
        drive.tick(&mods.input);
        let heard = Heard::from(&mut drive.universe);
        let told = heard.of(topics::VEHICLE_ARRIVED);
        if told.iter().any(|event| event.actors[0] == Some(first)) {
            arrived = Some(tick as f32 / TICKS_A_SECOND as f32);
            break;
        }
    }
    let seconds = arrived.ok_or("the ship never arrives")?;
    notes.near("where it arrives", place(&mut drive, first)?.0, goal, 105.0);
    // It stays where it is now.
    let heard = mods.ask(&mut drive, 0, vec![order(first, PilotOrder::Hold(None))]);
    let told = heard.list(&["vehicle."], &["vehicle"]);
    notes.same("a stop", told, vec!["vehicle.arrived courier".into()]);
    let stops = place(&mut drive, first)?.0;
    mods.wait(&mut drive, 20.0);
    let moved = apart(place(&mut drive, first)?.0, stops);
    notes.same("it stays there", moved < 100.0, true);

    let cases = [
        (
            "an order without a pilot",
            order(empty, PilotOrder::Free),
            "not_now",
        ),
        (
            "an attack on itself",
            order(first, PilotOrder::Attack(first)),
            "vehicle",
        ),
        (
            "an attack on nobody",
            order(first, PilotOrder::Attack(NOBODY)),
            "vehicle",
        ),
        (
            "a squad without a leader",
            order(first, PilotOrder::Follow(None)),
            "not_now",
        ),
        (
            "a squad",
            order(second, PilotOrder::Follow(Some(first))),
            "done",
        ),
        (
            "two that follow each other",
            order(first, PilotOrder::Follow(Some(second))),
            "not_now",
        ),
        (
            "a third one",
            order(third, PilotOrder::Follow(Some(second))),
            "done",
        ),
        (
            "three in a ring",
            order(first, PilotOrder::Follow(Some(third))),
            "not_now",
        ),
        ("free again", order(second, PilotOrder::Free), "done"),
        (
            "back in its squad",
            order(second, PilotOrder::Follow(None)),
            "done",
        ),
    ];
    for (what, request, wanted) in cases {
        notes.same(what, mods.tries(&mut drive, request).as_str(), wanted);
    }
    let wing = pilot(&mut drive, second)?.wing.map(|wing| wing.leader);
    notes.same("the leader", wing, Some(first));
    notes.same(
        "a target",
        mods.tries(&mut drive, order(first, PilotOrder::Attack(empty)))
            .as_str(),
        "done",
    );
    mods.wait(&mut drive, 1.0);
    let who = pilot(&mut drive, first)?;
    notes.same("its order", who.order, Order::Attack(empty));
    notes.same("whom it attacks", who.target, Some(empty));

    let hire = |craft: SimId, name: &str, camp: Camp| CraftRequest::Pilot {
        craft,
        pilot: match name {
            "" => InternId::NONE,
            name => InternId::of(name),
        },
        camp,
    };
    let cases = [
        (
            "a pilot for the empty ship",
            hire(empty, REGULAR, Camp::Party),
            "done",
        ),
        (
            "an unknown pilot",
            hire(empty, "probe:pilot/none", NEUTRAL),
            "name",
        ),
        ("another pilot", hire(second, PATROL, NEUTRAL), "done"),
        (
            "a pilot of another side",
            hire(third, PATROL, Camp::Party),
            "done",
        ),
        ("no pilot", hire(first, "", NEUTRAL), "done"),
    ];
    for (what, request, wanted) in cases {
        notes.same(what, mods.tries(&mut drive, request).as_str(), wanted);
    }
    let hired = pilot(&mut drive, empty)?;
    notes.same(
        "the pilot of the empty ship",
        (hired.skill, hired.party),
        (InternId::of(REGULAR), true),
    );
    let kept = pilot(&mut drive, second)?;
    let own = (kept.skill, kept.order, kept.wing.map(|wing| wing.leader));
    notes.same(
        "what the new pilot keeps",
        own,
        (InternId::of(PATROL), Order::Follow, Some(first)),
    );
    notes.same(
        "a pilot of another side has no squad",
        pilot(&mut drive, third)?.wing,
        None,
    );
    notes.same(
        "a ship without a pilot",
        craft(&mut drive, first)?.pilot,
        None,
    );
    notes.end(&format!(
        "the ship arrives after {seconds:.1} s and then moves {moved:.1} m in 20 s"
    ))
}

/// A mod docks the player's ship at a station and lets it go.
fn docks() -> Result<String, String> {
    let mods = Mods::new(1);
    let level: Level = level_of("void", BoxWorld::new(), &Arc::new(vehicles()?));
    let drive = Drive::in_level(level.with_mods(Some(mods.hooks())), true)?;
    let mut voyage = Voyage::from_drive(drive, GAP_M, 0.0)?;
    let (ship, station) = (voyage.drive.craft, voyage.station);
    let mut notes = Notes::default();
    let dock = CraftRequest::Dock { craft: ship };
    let undock = CraftRequest::Undock { craft: ship };
    let mut said = Vec::new();
    let mut tries = |voyage: &mut Voyage, request: CraftRequest| {
        let heard = mods.ask(&mut voyage.drive, 0, vec![request]);
        said.extend(heard.list(&["space.dock", "space.undocked"], &["to", "port", "reason"]));
        why(&heard)
    };
    notes.same("too far away", tries(&mut voyage, dock).as_str(), "range");
    notes.same(
        "leaving no port",
        tries(&mut voyage, undock).as_str(),
        "not_now",
    );
    voyage.approach(2.0)?;
    notes.same("near the port", tries(&mut voyage, dock).as_str(), "done");
    let held = voyage.drive.body()?.contact;
    notes.same("the port", held, Contact::Docked(station, DOCK_FRONT));
    notes.same(
        "docking twice",
        tries(&mut voyage, dock).as_str(),
        "not_now",
    );
    mods.wait(&mut voyage.drive, 10.0);
    let gap = voyage.gap()?;
    notes.same("in its place", gap < 0.001, true);
    notes.same("leaving", tries(&mut voyage, undock).as_str(), "done");
    let held = voyage.drive.body()?.contact;
    notes.same("no port", held, Contact::Free);
    mods.wait(&mut voyage.drive, 2.0);
    let away = voyage.gap()?;
    notes.same("on its way", away > 0.5, true);
    let wanted = [
        "space.dock.requested",
        "space.dock.refused out_of_reach",
        "space.dock.requested",
        "space.dock.granted waystation dock_front",
        "space.undocked waystation dock_front",
    ];
    notes.same("the events", said, wanted.map(String::from).to_vec());
    notes.end(&format!(
        "the ship is {away:.1} m from the port 2 s after it left"
    ))
}

/// A mod sends a ship on a journey and stops it.
fn journeys() -> Result<String, String> {
    let mods = Mods::new(2);
    let mut trip = Trip::with_mods(true, Some(mods.hooks()))?;
    let ship = trip.ship;
    let mut notes = Notes::default();
    let goes = |journey: Journey| CraftRequest::Travel {
        craft: ship,
        journey,
    };
    let nowhere = id("probe:body/none");
    let nobody = CraftRequest::Travel {
        craft: NOBODY,
        journey: Journey::Stop,
    };
    let cases = [
        (
            "an unknown place",
            goes(Journey::Cruise(Some(nowhere))),
            "place",
        ),
        (
            "an unknown landing place",
            goes(Journey::Land(nowhere)),
            "place",
        ),
        (
            "a jump beside a planet",
            goes(Journey::Jump(id(TATOO_SYSTEM))),
            "too_close",
        ),
        ("a stop without a flight", goes(Journey::Stop), "not_now"),
        ("a ship that is not there", nobody, "vehicle"),
        ("a flight", goes(Journey::Cruise(None)), "done"),
    ];
    // The facts about a ship that are names, and the kind of its journey.
    let names = |facts: ShipFacts| {
        let names = [facts.system, facts.near, facts.site, facts.goal];
        (names.map(InternId), facts.journey)
    };
    let (none, here) = (
        InternId::NONE,
        [
            id(DANTOOINE_SYSTEM),
            id(DANTOOINE),
            InternId::NONE,
            InternId::NONE,
        ],
    );
    let rests = mods.reads(&mut trip.drive, ship)?;
    notes.same("where it is", names(rests), (here, under_way::NONE));
    let far_km = trip.seen_from(DANTOOINE)?;
    let far_km = far_km.iter().map(|part| part * part).sum::<f64>().sqrt();
    let is_right = (f64::from(rests.near_km) - far_km).abs() < 1.0;
    notes.same("how far it is", (is_right, rests.left_ms), (true, 0));
    for (what, request, wanted) in cases {
        notes.same(what, mods.tries(&mut trip.drive, request).as_str(), wanted);
    }
    let charges = mods.reads(&mut trip.drive, ship)?;
    notes.same("its charge", names(charges), (here, under_way::CHARGES));
    let is_right = (3_500..4_000).contains(&charges.left_ms);
    notes.same("the time of its charge", is_right, true);
    // It gets far enough from the station that their cells do not become one again.
    trip.fly(ahead(1.0), 8.0)?;
    let heard = Heard::from(&mut trip.drive.universe);
    let told = heard.list(&["space.travel"], &["kind"]);
    notes.same(
        "the start",
        told,
        vec!["space.travel.started cruise".into()],
    );
    let flies = mods.reads(&mut trip.drive, ship)?;
    let (places, journey) = names(flies);
    let is_right = places[0] == id(DANTOOINE_SYSTEM) && places[3] == none;
    notes.same(
        "its flight",
        (is_right, journey),
        (true, under_way::CRUISES),
    );
    let stop = mods.ask(&mut trip.drive, 0, vec![goes(Journey::Stop)]);
    notes.same("a stop", why(&stop).as_str(), "done");
    trip.fly(Command::default(), 1.0)?;
    let heard = Heard::from(&mut trip.drive.universe);
    let told: Vec<String> = [stop, heard]
        .iter()
        .flat_map(|heard| heard.list(&["space.travel"], &["kind"]))
        .collect();
    notes.same("the end", told, vec!["space.travel.ended cruise".into()]);
    notes.same("the flight is over", trip.travel()?, None);

    // The ship is in a cell of its own now, and a new ship comes into that cell.
    let home = trip.drive.universe.entity_cell(ship);
    let other = mods.creates(&mut trip.drive, new(COURIER, ship, [100.0, 0.0, 0.0]))?;
    notes.same(
        "the cell of a new ship",
        trip.drive.universe.entity_cell(other),
        home,
    );
    let far_km = trip.seen_from(DANTOOINE)?;
    let far_km = far_km.iter().map(|part| part * part).sum::<f64>().sqrt();
    notes.same(
        &format!(
            "it is another cell than {:?}, {far_km:.0} km away",
            trip.homes
        ),
        home == Some(CELL),
        false,
    );

    let mut off = Trip::with_mods(false, Some(mods.hooks()))?;
    let request = CraftRequest::Travel {
        craft: off.ship,
        journey: Journey::Cruise(None),
    };
    let found = mods.tries(&mut off.drive, request);
    notes.same("a game without open space", found.as_str(), "not_now");
    notes.end("the ship starts and stops")
}

/// A mod takes a ship out that is on its way with another one. The other one can go on a journey
/// of its own after that.
fn removed_on_the_way() -> Result<String, String> {
    let mods = Mods::new(2);
    let mut trip = Trip::with_mods(true, Some(mods.hooks()))?;
    let ship = trip.ship;
    let drive = &mut trip.drive;
    let own = |at| flown(REGULAR, new(COURIER, ship, at));
    let lead = mods.creates(drive, own([400.0, 0.0, 0.0]))?;
    let other = mods.creates(drive, own([400.0, 60.0, 0.0]))?;
    let mut notes = Notes::default();
    let follow = CraftRequest::Order {
        craft: other,
        order: PilotOrder::Follow(Some(lead)),
    };
    notes.same(
        "an order to follow",
        mods.tries(drive, follow).as_str(),
        "done",
    );
    let goes = |craft, journey| CraftRequest::Travel { craft, journey };
    let start = goes(lead, Journey::Cruise(None));
    notes.same(
        "a flight of both",
        mods.tries(drive, start).as_str(),
        "done",
    );
    mods.wait(drive, 12.0);
    let homes = [ship, lead, other].map(|id| drive.universe.entity_cell(id));
    notes.same(
        "both are in a cell of their own",
        (homes[1] == homes[2], homes[1] == homes[0]),
        (true, false),
    );
    let is_on_way = craft(drive, lead)?.travel.is_some();
    notes.same("the first one is on its way", is_on_way, true);
    let gone = mods.tries(drive, CraftRequest::Remove { craft: lead });
    notes.same("the end of the first one", gone.as_str(), "done");
    mods.wait(drive, 2.0);
    let own = goes(other, Journey::Cruise(None));
    notes.same(
        "a flight of the other one",
        mods.tries(drive, own).as_str(),
        "done",
    );
    mods.wait(drive, 12.0);
    let is_on_way = craft(drive, other)?.travel.is_some();
    notes.same("the other one is on its way", is_on_way, true);
    notes.end("a ship flies on after the one that it followed is gone")
}

pub fn probes() -> Checks {
    vec![
        ("a mod creates and removes ships", ships_come_and_go()),
        ("a mod removes ships of others", others_go()),
        ("a mod creates vehicles on the ground", on_the_ground()),
        ("a mod seats a crew", crews()),
        (
            "a mod lets a pilot get up in a ship with rooms",
            stands_up_inside(),
        ),
        ("a mod changes the parts of a ship", repairs()),
        ("a mod gives orders to pilots", pilots()),
        ("a mod sends a ship along a route", routes()),
        ("a mod docks a ship", docks()),
        ("a mod sends a ship away", journeys()),
        ("a mod removes a ship on its way", removed_on_the_way()),
    ]
}
