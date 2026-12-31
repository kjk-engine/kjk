//! Checks of the things in space that nobody flies, such as cargo capsules, mines and asteroids.
//!
//! The checks have five objects of their own. A pilot takes a capsule on board with a key, a
//! mine works by itself when a ship comes close, a buoy disappears after some seconds, a beacon
//! stays, and an asteroid is large and hides what is behind it.

use std::sync::Arc;

use collision::BoxWorld;
use record::parse_record_toml;
use sim::contacts::ContactLevel;
use sim::notice::Notice;
use sim::probe::{Checks, check};
use sim::{Command, Snapshot};
use sim_core::craft::{Camp, CraftRequest, MOST_NEW_OBJECTS, NewObject, PilotOrder};
use sim_core::events::topics;
use sim_core::math::{Vec3, length};
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{AttachSlot, CraftPilot, SpaceObject, vehicle_buttons};
use vehicle_api::VehicleCatalog;

use crate::docks::{level_of, port_of};
use crate::guns::{Fight, put_as};
use crate::helm::{BRIDGE, FRIGATE, aboard_with};
use crate::missiles::{arm, seat};
use crate::news::Heard;
use crate::orders::{
    self, Mods, NOBODY, Notes, allow_of, apart, in_courier, in_space_with, last_faults, place,
};
use crate::sensors::{known_of, moved};
use crate::{COURIER, Drive, TICKS_A_SECOND, ahead, checked, empty_module, ground, holding};

pub(crate) const CAPSULE: &str = "probe.objects:object/capsule";
const MINE: &str = "probe.objects:object/mine";
const BUOY: &str = "probe.objects:object/buoy";
const BEACON: &str = "probe.objects:object/beacon";
const ASTEROID: &str = "probe.objects:object/asteroid";
const REGULAR: &str = "kjk.vehicles:pilot/regular";

/// How many points the hull of a capsule has.
const CAPSULE_POINTS: i32 = 100;
/// Half the size of the asteroid, in metres.
const ASTEROID_M: f32 = 60.0;

const TEXT: &str = r#"
schema = 1

[[records]]
record = "probe.objects:object/capsule"
[records.fields]
name = "Cargo Capsule"
hull = [{ at = [0.0, 0.0, 0.0], half = [3.0, 2.5, 2.5] }]
hull_points = 100
use_m = 40.0
use_text = "Take the capsule on board"
used_up = true
[records.fields.ports.lock]
kinds = ["dock"]
at = [3.0, 0.0, 0.0]

[[records]]
record = "probe.objects:object/mine"
[records.fields]
name = "Mine"
hull = [{ at = [0.0, 0.0, 0.0], half = [1.0, 1.0, 1.0] }]
solid = false
hull_points = 25
used_by = "near"
use_m = 60.0

[[records]]
record = "probe.objects:object/buoy"
[records.fields]
name = "Buoy"
hull = [{ at = [0.0, 0.0, 0.0], half = [1.0, 1.0, 1.0] }]
solid = false
stays_s = 3

[[records]]
record = "probe.objects:object/beacon"
[records.fields]
name = "Beacon"
hull = [{ at = [0.0, 0.0, 0.0], half = [6.0, 6.0, 6.0] }]
solid = false
use_m = 200.0

[[records]]
record = "probe.objects:object/asteroid"
[records.fields]
name = "Asteroid"
hull = [{ at = [0.0, 0.0, 0.0], half = [60.0, 60.0, 60.0] }]
blocks_sensors = true
"#;

/// The vehicles of kjk and the five objects.
pub(crate) fn catalog() -> Result<VehicleCatalog, String> {
    catalog_with("")
}

fn catalog_with(more: &str) -> Result<VehicleCatalog, String> {
    let own = parse_record_toml(&format!("{TEXT}{more}"), "objects.rec.toml")?;
    checked(&vehicle_builtin::records()?.with(&[("probe.objects".to_string(), own)])?)
}

/// An object that stands still, `at` metres from `near`.
fn new(object: &str, near: SimId, at: Vec3) -> NewObject {
    NewObject {
        object: InternId::of(object),
        near,
        key: 0,
        at_cm: at.map(|part| (part * 100.0).round() as i32),
        vel_cm_s: [0; 3],
        turn: [0; 3],
        stays_ms: None,
        exact: None,
    }
}

/// The new objects that the events tell of.
fn created(heard: &Heard) -> Vec<SimId> {
    let told = heard.of(topics::SPACE_OBJECT_CREATED);
    told.iter().filter_map(|event| event.actors[0]).collect()
}

/// The first mod creates an object, which has to work.
fn creates(mods: &Mods, drive: &mut Drive, new: NewObject) -> Result<SimId, String> {
    let heard = mods.ask(drive, 0, vec![CraftRequest::CreateObject(new)]);
    let made = created(&heard).first().copied();
    made.ok_or_else(|| format!("no object came: {}", orders::why(&heard)))
}

/// The objects of the cell by their numbers.
fn objects(snapshot: &Snapshot) -> Vec<SimId> {
    let all = snapshot.crafts.iter();
    let own = all.filter(|(_, craft)| craft.object.is_some());
    own.map(|(id, _)| *id).collect()
}

/// The console puts a small object beside the ship that the player flies, and not into its hull.
fn called() -> Result<String, String> {
    // Only an area with a script library carries out what the console asks for.
    let library = sim::probe::library_of([], sim::inventory::Catalog::default());
    let level = level_of("void", BoxWorld::new(), &Arc::new(catalog()?))
        .with_module(empty_module()?)
        .with_scripts(library);
    let mut drive = in_courier(level)?;
    let ship = drive.craft;
    drive.call(BUOY)?;
    let told = drive.notices();
    let buoys = objects(&drive.snapshot()?);
    let [buoy] = buoys.as_slice() else {
        return Err(format!("{} buoys came, and {told:?}", buoys.len()));
    };
    let (from, to) = (place(&mut drive, ship)?.0, place(&mut drive, *buoy)?.0);
    let away = length(std::array::from_fn(|axis| (to[axis] - from[axis]) as f32));
    let level = drive.level.clone();
    let courier = (level.vehicles().vehicle(InternId::of(COURIER))).ok_or("no courier")?;
    let bow = courier.bounds.1[0];

    // The mine of kjk goes off when a ship is closer than 60 m, and it is not there any more then.
    drive.call("kjk.vehicles:object/mine")?;
    drive.run(Command::default(), 2.0);
    let all = objects(&drive.snapshot()?);
    let mine = all.iter().find(|id| *id != buoy);
    let far = match mine {
        Some(mine) => {
            let to = place(&mut drive, *mine)?.0;
            length(std::array::from_fn(|axis| (to[axis] - from[axis]) as f32))
        }
        None => 0.0,
    };
    check(
        told.is_empty() && away > bow && away < bow + 10.0 && far > 60.0 && far < 60.0 + bow + 10.0,
        format!(
            "a buoy from the console is {away:.1} m away from the middle of the pilot's ship, whose bow is {bow:.1} m away from there. A mine is there after 2 s: {}, and it is {far:.1} m away",
            mine.is_some()
        ),
    )
}

/// A mod creates objects around a ship and takes them away again.
fn mods_create() -> Result<String, String> {
    let mods = Mods::new(1);
    let mut drive = in_space_with(&mods, catalog()?)?;
    let (ship, player) = (drive.craft, drive.player);
    let mut notes = Notes::default();
    let from = place(&mut drive, ship)?.0;

    // The nose of the ship points along the Y axis. The place is measured along the axes of the
    // ship, and the speed along those of space.
    let first = NewObject {
        key: 7,
        vel_cm_s: [300, 0, -100],
        turn: [9_000, 0, 0],
        ..new(CAPSULE, player, [100.0, 0.0, 5.0])
    };
    let heard = mods.ask(&mut drive, 0, vec![CraftRequest::CreateObject(first)]);
    notes.same(
        "the event",
        heard.list(&["space.", "vehicle."], &["mod", "key", "object"]),
        vec!["space.object.created probe.orders 7 capsule".into()],
    );
    let actors = heard.0.first().map(|event| event.actors[1]);
    notes.same("whom the object is near", actors, Some(Some(player)));
    let capsule = *created(&heard).first().ok_or("no object came")?;
    let (at, nose) = place(&mut drive, capsule)?;
    let wanted = [from[0], from[1] + 100.0, from[2] + 5.0];
    notes.near("a new object", at, wanted, 0.1);
    let wanted = [-1.0, 0.0, 0.0].map(f32::round);
    notes.same("its front", nose.map(f32::round), wanted);
    let state = orders::craft(&mut drive, capsule)?;
    let points = state.systems.as_ref().map(|systems| systems.hull);
    notes.same("its hull points", points, Some(CAPSULE_POINTS));
    let until = state.object.map(|object| object.until_ms);
    notes.same("how long it stays", until, Some(SpaceObject::FOR_GOOD));
    mods.wait(&mut drive, 2.0);
    let there = place(&mut drive, capsule)?.0;
    let wanted = [at[0] + 6.0, at[1], at[2] - 2.0];
    notes.near("the object 2 s later", there, wanted, 0.05);

    // A solid object gets a place of its own, and another one does not need it.
    let side = [100.0, 50.0, 0.0];
    let second = creates(&mods, &mut drive, new(CAPSULE, ship, side))?;
    let third = creates(&mods, &mut drive, new(CAPSULE, ship, side))?;
    let mine = creates(&mods, &mut drive, new(MINE, ship, side))?;
    let mut place_of = |id: SimId| place(&mut drive, id).map(|(at, _)| at);
    let (one, two, same) = (place_of(second)?, place_of(third)?, place_of(mine)?);
    notes.same("two capsules are apart", apart(one, two) > 5.0, true);
    notes.near("a mine in a capsule", same, one, 0.01);

    let cases = [
        (
            "an unknown object",
            new("probe:object/none", player, side),
            "name",
        ),
        ("a ship as an object", new(COURIER, player, side), "name"),
        ("an object near nobody", new(BUOY, NOBODY, side), "vehicle"),
    ];
    for (what, new, wanted) in cases {
        let said = mods.tries(&mut drive, CraftRequest::CreateObject(new));
        notes.same(what, said.as_str(), wanted);
    }
    let (pilot, camp) = (InternId::of(REGULAR), Camp::Party);
    let orders = [
        (
            "an object as a ship",
            CraftRequest::Create(orders::new(CAPSULE, player, side)),
            "vehicle",
        ),
        (
            "a pilot for an object",
            CraftRequest::Pilot {
                craft: capsule,
                pilot,
                camp,
            },
            "seat",
        ),
        (
            "an order for an object",
            CraftRequest::Order {
                craft: capsule,
                order: PilotOrder::Free,
            },
            "seat",
        ),
        (
            "a player in an object",
            CraftRequest::Seat {
                craft: capsule,
                who: player,
                seat: InternId::NONE,
            },
            "vehicle",
        ),
    ];
    for (what, request, wanted) in orders {
        let said = mods.tries(&mut drive, request);
        notes.same(what, said.as_str(), wanted);
    }
    let said = crate::goes_on_in(&mut drive, ahead(1.0))?;

    // What a mod made is a part of the save.
    orders::reload(&mut drive)?;
    let remove = |craft: SimId| CraftRequest::Remove { craft };
    let said_other = mods.try_as(&mut drive, 1, remove(second));
    notes.same("another mod's object", said_other.as_str(), "vehicle");
    let heard = mods.ask(&mut drive, 0, vec![remove(second)]);
    let news = heard.list(&["space.", "vehicle.", "change."], &["reason"]);
    notes.same("what is told of a removed object", news, Vec::new());
    let left = objects(&drive.snapshot()?);
    notes.same(
        "the objects that are left",
        left,
        vec![capsule, third, mine],
    );
    notes.end(&format!("4 objects, and a loaded game is {said}"))
}

/// There is a limit for a tick and one for the cell, and objects are not counted as vehicles.
fn limits() -> Result<String, String> {
    let mods = Mods::new(1);
    let mut drive = in_space_with(&mods, catalog()?)?;
    let ship = drive.craft;
    let mut notes = Notes::default();
    let row = |many: usize| {
        let at = (0..many).map(|nth| [200.0 + 10.0 * nth as f32, 0.0, 0.0]);
        at.map(|at| CraftRequest::CreateObject(new(BEACON, ship, at)))
            .collect::<Vec<_>>()
    };
    let many = mods.ask(&mut drive, 0, row(MOST_NEW_OBJECTS + 1));
    notes.same("objects of a tick with too many", created(&many).len(), 0);
    let [_, said] = last_faults(&mut drive)?;
    let limit = MOST_NEW_OBJECTS.to_string();
    notes.same("the log names the limit", said.contains(&limit), true);
    let many = mods.ask(&mut drive, 0, row(MOST_NEW_OBJECTS));
    notes.same("objects of a tick", created(&many).len(), MOST_NEW_OBJECTS);

    allow_of(&mut drive, |orders| {
        orders.objects = MOST_NEW_OBJECTS as i32
    })?;
    let more = CraftRequest::CreateObject(new(BUOY, ship, [0.0, 90.0, 0.0]));
    notes.same("a full cell", mods.tries(&mut drive, more).as_str(), "full");
    let [full, _] = last_faults(&mut drive)?;
    let is_named = full.contains("cell 0") && full.contains("objects");
    notes.same("the log names the cell", is_named, true);

    // The player's ship is the only vehicle.
    allow_of(&mut drive, |orders| orders.crafts = 2)?;
    for wanted in ["done", "full"] {
        let other = CraftRequest::Create(orders::new(COURIER, ship, [0.0, 300.0, 0.0]));
        let said = mods.tries(&mut drive, other);
        notes.same("another ship", said.as_str(), wanted);
    }

    // There are no objects on a planet.
    let level = level_of("yard", ground(), &std::sync::Arc::new(catalog()?));
    let mods = Mods::new(1);
    let mut drive = Drive::in_level(level.with_mods(Some(mods.hooks())), false)?;
    let near = drive.player;
    let more = CraftRequest::CreateObject(new(BUOY, near, [10.0, 0.0, 5.0]));
    let said = mods.tries(&mut drive, more);
    notes.same("an object on a planet", said.as_str(), "not_now");
    notes.end(&format!("{MOST_NEW_OBJECTS} objects in one tick"))
}

/// An object disappears when its time is over, in a loaded game too.
fn stays() -> Result<String, String> {
    let mods = Mods::new(1);
    let mut drive = in_space_with(&mods, catalog()?)?;
    let ship = drive.craft;
    let mut notes = Notes::default();
    let short = NewObject {
        stays_ms: Some(1_500),
        ..new(CAPSULE, ship, [100.0, 0.0, 0.0])
    };
    let of = [
        short,
        new(BUOY, ship, [150.0, 0.0, 0.0]),
        NewObject {
            stays_ms: Some(4_000),
            ..new(BUOY, ship, [200.0, 0.0, 0.0])
        },
        new(BEACON, ship, [250.0, 0.0, 0.0]),
    ];
    let of = of.map(CraftRequest::CreateObject).to_vec();
    let made = created(&mods.ask(&mut drive, 0, of));
    let [capsule, buoy, long, beacon] = made[..] else {
        return Err(format!("{} objects came", made.len()));
    };
    let mut ends = Vec::new();
    for tick in 0..5 * TICKS_A_SECOND {
        if tick % (TICKS_A_SECOND / 2) == 0 {
            orders::reload(&mut drive)?;
            drive.universe.keep_mod_events(true);
        }
        drive.tick(&mods.input);
        let heard = Heard::from(&mut drive.universe);
        for event in heard.of(topics::SPACE_OBJECT_DESTROYED) {
            let facts = Heard(vec![(*event).clone()]);
            let said = facts.list(&["space."], &["object", "reason"]);
            ends.push((event.actors, said, tick));
        }
    }
    let wanted = [
        (capsule, "capsule", 1_500),
        (buoy, "buoy", 3_000),
        (long, "buoy", 4_000),
    ];
    notes.same("objects whose time was over", ends.len(), wanted.len());
    for ((actors, said, tick), (id, name, ms)) in ends.into_iter().zip(wanted) {
        notes.same("whose time was over", actors, [Some(id), None]);
        let wanted = vec![format!("space.object.destroyed {name} time")];
        notes.same("what is told", said, wanted);
        let late = tick as i64 * 8 - ms;
        notes.same("the time", (-24..=24).contains(&late), true);
    }
    let left = objects(&drive.snapshot()?);
    notes.same("the objects that are left", left, vec![beacon]);
    notes.end("objects stayed for 1.5, 3 and 4 seconds")
}

/// A mod gives a time to an object with a seat. It stays longer when somebody sits in there, and it
/// disappears at the right time when nobody does.
fn waits_for_people() -> Result<String, String> {
    const ADRIFT: &str = "kjk.vehicles:object/person_adrift";
    let mods = Mods::new(1);
    let level = level_of("void", BoxWorld::new(), &Arc::new(catalog()?));
    let mut drive = Drive::in_level(level.with_mods(Some(mods.hooks())), true)?;
    let player = drive.player;
    let short = |at| NewObject {
        stays_ms: Some(1_500),
        ..new(ADRIFT, player, at)
    };
    let taken = creates(&mods, &mut drive, short([2.0, 0.0, 0.0]))?;
    let empty = creates(&mods, &mut drive, short([50.0, 0.0, 0.0]))?;
    let sits = CraftRequest::Seat {
        craft: taken,
        who: player,
        seat: InternId::NONE,
    };
    let mut notes = Notes::default();
    let said = mods.tries(&mut drive, sits);
    notes.same("the seat of the object", said.as_str(), "done");
    mods.wait(&mut drive, 3.0);
    let on = (drive.universe.craft(player)).and_then(|state| state.attached);
    notes.same("where the player is", on.map(|on| on.parent), Some(taken));
    let left = objects(&drive.snapshot()?);
    notes.same("the empty object is there", left.contains(&empty), false);
    notes.end(
        "the object with the player was still there after 3 seconds, and the empty one was gone",
    )
}

/// A player in a courier in open space, whose nose points along the X axis.
fn flight() -> Result<Fight, String> {
    let mut fight = Fight::among_vehicles(catalog()?)?;
    fight.drive.universe.keep_mod_events(true);
    Ok(fight)
}

/// Puts an object `at` metres from the player's ship.
fn put(fight: &mut Fight, object: &str, at: Vec3) -> Result<SimId, String> {
    fight.target(object, at, 0.0, [0.0; 3])
}

/// The player flies a courier beside a wreck and searches it. The level, and what is there before and
/// after that.
pub fn at_a_wreck() -> Result<(sim::Level, Arc<Snapshot>, Arc<Snapshot>), String> {
    let mut fight = flight()?;
    put(&mut fight, "kjk.vehicles:object/wreck", [45.0, 20.0, 0.0])?;
    fight.wait(0.5);
    let before = Arc::new(fight.drive.snapshot()?);
    presses(&mut fight, vehicle_buttons::USE_OBJECT);
    let after = Arc::new(fight.drive.snapshot()?);
    Ok((fight.drive.level().clone(), before, after))
}

/// The pilot holds a key for a while. What the pilot is told and what the mods hear.
fn presses(fight: &mut Fight, button: u16) -> (Vec<Notice>, Heard) {
    let key = holding(Command::default(), button);
    let mut told = Vec::new();
    for command in [key; 12].into_iter().chain([Command::default(); 2]) {
        fight.drive.step(command, None);
        told.extend(fight.drive.notices());
    }
    (told, Heard::from(&mut fight.drive.universe))
}

fn uses(fight: &mut Fight) -> (Vec<Notice>, Heard) {
    presses(fight, vehicle_buttons::USE_OBJECT)
}

/// The facts of the events about objects and vehicles, without what the sensors found.
fn news(heard: &Heard) -> Vec<String> {
    heard.list(
        &["space.object.", "vehicle."],
        &["object", "vehicle", "by", "reason"],
    )
}

/// A pilot uses objects with the key.
fn picks_up() -> Result<String, String> {
    let mut fight = flight()?;
    let (ship, player) = (fight.drive.craft, fight.drive.player);
    let mut notes = Notes::default();
    let capsule = put(&mut fight, CAPSULE, [0.0, 60.0, 0.0])?;
    let (told, heard) = uses(&mut fight);
    notes.same("a capsule out of reach", told, vec![Notice::OutOfReach]);
    notes.same("what is told then", news(&heard), Vec::new());
    // Its middle is 37 m from the wing.
    moved(&mut fight, capsule, [0.0, 41.6, 0.0])?;
    let (told, heard) = uses(&mut fight);
    notes.same("a capsule in reach", told, Vec::new());
    let wanted = [
        "space.object.interacted capsule courier key",
        "space.object.destroyed capsule used",
    ];
    notes.same(
        "what is told of it",
        news(&heard),
        wanted.map(String::from).to_vec(),
    );
    let own = (heard.0.iter()).filter(|event| event.topic.starts_with("space.object."));
    let own: Vec<_> = own.collect();
    let actors: Vec<_> = own.iter().map(|event| event.actors).collect();
    let wanted = vec![[Some(ship), Some(capsule)], [Some(capsule), Some(ship)]];
    notes.same("who is named", actors, wanted);
    let who = own.first().and_then(|event| {
        let who = sim_core::events::fact(&event.payload, "who")?;
        who.parse().ok().map(SimId)
    });
    notes.same("the pilot", who, Some(player));
    let is_gone = fight.drive.universe.craft(capsule).is_none();
    notes.same("the capsule is gone", is_gone, true);

    // Of two objects in reach the pilot uses the nearest one.
    let near = put(&mut fight, BEACON, [60.0, 5.0, 0.0])?;
    let far = put(&mut fight, BEACON, [120.0, -6.0, 0.0])?;
    let used = |heard: &Heard| {
        let told = heard.of(topics::SPACE_OBJECT_INTERACTED);
        told.iter().map(|event| event.actors[1]).collect::<Vec<_>>()
    };
    let (_, heard) = uses(&mut fight);
    notes.same("the nearest object", used(&heard), vec![Some(near)]);
    let is_there = fight.drive.universe.craft(near).is_some();
    notes.same("it is still there", is_there, true);
    // With a target the pilot uses that one.
    arm(&mut fight, ship)?;
    fight.wait(0.3);
    let mut targets = Vec::new();
    for _ in 0..2 {
        let lock = seat(&mut fight)?.lock;
        let (_, heard) = uses(&mut fight);
        notes.same("the object that is the target", used(&heard), vec![lock]);
        targets.push(lock);
        presses(&mut fight, vehicle_buttons::NEXT_TARGET);
    }
    targets.sort_unstable();
    notes.same("the targets", targets, vec![Some(near), Some(far)]);
    notes.end("a capsule went on board, and a beacon was used three times")
}

/// A mine works once for each ship that comes close, and again when the ship was farther away.
fn mines() -> Result<String, String> {
    let mut fight = flight()?;
    let ship = fight.drive.craft;
    let mut notes = Notes::default();
    let mine = put(&mut fight, MINE, [0.0, 0.0, 300.0])?;
    let who = |heard: Heard| {
        let told = heard.of(topics::SPACE_OBJECT_INTERACTED);
        let named = told.iter().map(|event| {
            let who = sim_core::events::fact(&event.payload, "who").is_some();
            (event.actors[0], who)
        });
        named.collect::<Vec<_>>()
    };
    let at = |fight: &mut Fight, up_m: f32, seconds: f32| {
        moved(fight, mine, [0.0, 0.0, up_m])?;
        fight.wait(seconds);
        Ok::<_, String>(who(Heard::from(&mut fight.drive.universe)))
    };
    let own = vec![(Some(ship), true)];
    notes.same("a mine far away", at(&mut fight, 300.0, 0.5)?, Vec::new());
    notes.same(
        "a mine close to the ship",
        at(&mut fight, 50.0, 0.1)?,
        own.clone(),
    );
    notes.same(
        "the same mine later",
        at(&mut fight, 40.0, 2.0)?,
        Vec::new(),
    );
    notes.same("the key does nothing", who(uses(&mut fight).1), Vec::new());
    notes.same("the mine leaves", at(&mut fight, 100.0, 0.1)?, Vec::new());
    notes.same("the mine comes back", at(&mut fight, 50.0, 0.1)?, own);
    at(&mut fight, 300.0, 0.1)?;

    // An AI pilot sets it off too.
    let [x, y, z] = fight.middle()?;
    let other = put_as(
        &mut fight.drive,
        COURIER,
        [x, y - 200.0, z + 340.0],
        (0.0, [0.0; 3]),
        |craft| craft.pilot = Some(CraftPilot::new(InternId::of(REGULAR), factions::NEUTRAL)),
    )?;
    notes.same(
        "another ship far away",
        at(&mut fight, 300.0, 0.1)?,
        Vec::new(),
    );
    let there = place(&mut fight.drive, other)?.0;
    let own = fight.middle()?.map(f64::from);
    let way: Vec3 = std::array::from_fn(|axis| (there[axis] - own[axis]) as f32);
    moved(&mut fight, mine, [way[0], way[1], way[2] + 30.0])?;
    fight.wait(0.1);
    let heard = who(Heard::from(&mut fight.drive.universe));
    notes.same("a ship of an AI pilot", heard, vec![(Some(other), false)]);
    let said = crate::goes_on_in(&mut fight.drive, ahead(1.0))?;
    notes.end(&format!(
        "a mine worked three times, and a loaded game is {said}"
    ))
}

/// Shots destroy an object that has hull points.
fn shot_down() -> Result<String, String> {
    let mut fight = flight()?;
    let ship = fight.drive.craft;
    let mut notes = Notes::default();
    let capsule = put(&mut fight, CAPSULE, [200.0, 0.0, 0.0])?;
    let whole = fight.hull(capsule)?;
    fight.fire(TICKS_A_SECOND)?;
    fight.wait(1.0);
    let heard = Heard::from(&mut fight.drive.universe);
    let of_ends = heard.list(
        &["space.object.", "vehicle.d"],
        &["object", "vehicle", "reason"],
    );
    let hits = of_ends
        .iter()
        .filter(|told| told.starts_with("vehicle.damaged"));
    let hits = hits.count();
    notes.same("the hits are told", hits > 0, true);
    let ends: Vec<_> = (of_ends.into_iter())
        .filter(|told| !told.starts_with("vehicle.damaged"))
        .collect();
    let wanted = [
        "vehicle.disabled capsule",
        "space.object.destroyed capsule damage",
    ];
    notes.same(
        "what is told of the end",
        ends,
        wanted.map(String::from).to_vec(),
    );
    let by = heard.of(topics::SPACE_OBJECT_DESTROYED);
    let by = by.first().map(|event| event.actors);
    notes.same("who did it", by, Some([Some(capsule), Some(ship)]));
    let is_gone = fight.drive.universe.craft(capsule).is_none();
    notes.same("the capsule is gone", is_gone, true);

    let beacon = put(&mut fight, BEACON, [200.0, 0.0, 0.0])?;
    fight.fire(TICKS_A_SECOND)?;
    fight.wait(1.0);
    let heard = Heard::from(&mut fight.drive.universe);
    notes.same("a beacon that is hit", news(&heard), Vec::new());
    let stays = fight.drive.universe.craft(beacon).is_some();
    notes.same("it stays", stays, true);
    notes.end(&format!("a capsule with {whole} points took {hits} hits"))
}

/// A ship runs into a solid object and flies through the others.
fn solid() -> Result<String, String> {
    let far = |object: &str| -> Result<f32, String> {
        let mut fight = flight()?;
        let from = fight.middle()?;
        put(&mut fight, object, [400.0, 0.0, 0.0])?;
        let mut most = 0.0f32;
        for _ in 0..8 * TICKS_A_SECOND {
            fight.drive.step(ahead(1.0), None);
            most = most.max(fight.middle()?[0] - from[0]);
        }
        Ok(most)
    };
    let [asteroid, beacon] = [far(ASTEROID)?, far(BEACON)?];
    // The nose of the ship is 9 m in front of its middle.
    let front = 400.0 - ASTEROID_M - 9.0;
    check(
        (front - 1.0..=front + 0.1).contains(&asteroid) && beacon > 600.0,
        format!(
            "a ship flew {asteroid:.1} m to an asteroid whose side was {front:.1} m away, and {beacon:.0} m through a beacon that is not solid"
        ),
    )
}

/// An asteroid hides a ship from the sensors, and a beacon does not.
fn hides() -> Result<String, String> {
    let sees = |object: &str| -> Result<[Option<ContactLevel>; 2], String> {
        let mut fight = flight()?;
        let thing = put(&mut fight, object, [600.0, 0.0, 0.0])?;
        let ship = put(&mut fight, COURIER, [1_200.0, 0.0, 0.0])?;
        fight.wait(0.3);
        let mut level = |id: SimId| Ok::<_, String>(known_of(&mut fight, id)?.map(|one| one.level));
        Ok([level(thing)?, level(ship)?])
    };
    let [asteroid, beacon] = [sees(ASTEROID)?, sees(BEACON)?];
    let seen = Some(ContactLevel::Identified);
    check(
        asteroid == [seen, None] && beacon == [seen, seen],
        format!(
            "with an asteroid between two ships the sensors know {asteroid:?}, and with a beacon {beacon:?}. The first one is the object"
        ),
    )
}

/// A frigate takes a capsule in tow with its tractor beam and lets it go again.
fn in_tow() -> Result<String, String> {
    let mut fight = aboard_with(catalog()?, FRIGATE, BRIDGE)?;
    let mut notes = Notes::default();
    let [x, y, z] = fight.middle()?;
    let there = [x + 40.0, y + 12.5 + 80.0, z];
    // It has no port, so the beam cannot take it.
    let beacon = put_as(&mut fight.drive, BEACON, there, (0.0, [0.0; 3]), |_| {})?;
    let there = [x + 45.0, y + 12.5 + 150.0, z + 10.0];
    let vel = [5.0, 0.0, 0.0];
    let capsule = put_as(&mut fight.drive, CAPSULE, there, (0.0, vel), |_| {})?;
    let is_held = |fight: &mut Fight, id: SimId| {
        let state = fight.drive.universe.craft(id);
        let slot = state.and_then(|state| state.attached).map(|on| on.slot);
        matches!(slot, Some(AttachSlot::Held(_)))
    };
    presses(&mut fight, vehicle_buttons::SPECIAL);
    let taken = [is_held(&mut fight, beacon), is_held(&mut fight, capsule)];
    notes.same("what the beam takes", taken, [false, true]);
    let gap = |fight: &mut Fight| {
        let catalog = std::sync::Arc::clone(fight.drive.level.vehicles());
        let own = fight.drive.body()?;
        let state = fight.drive.universe.craft(capsule);
        let other = (state.and_then(|state| state.body)).ok_or("the capsule is gone")?;
        let (a, b) = (
            port_of(&catalog, &own, 0)?.0,
            port_of(&catalog, &other, 0)?.0,
        );
        Ok::<f64, String>(apart(a, b))
    };
    let far = gap(&mut fight)?;
    let mut took = None;
    for tick in 0..20 * TICKS_A_SECOND {
        fight.drive.step(Command::default(), None);
        if gap(&mut fight)? < 0.001 {
            took = Some(tick as f32 / TICKS_A_SECOND as f32);
            break;
        }
    }
    let took = took.ok_or("the capsule never arrived")?;
    // It goes along with the frigate.
    fight.drive.run(ahead(1.0), 5.0);
    notes.same("the capsule at the port", gap(&mut fight)? < 0.001, true);
    let said = crate::goes_on_in(&mut fight.drive, ahead(1.0))?;
    presses(&mut fight, vehicle_buttons::DOCK);
    fight.wait(1.0);
    let still = is_held(&mut fight, capsule);
    notes.same("the capsule in tow at the end", still, false);
    notes.end(&format!(
        "the beam took a capsule {far:.0} m away to the port in {took:.1} s, and a loaded game is {said}"
    ))
}

/// Records with mistakes are refused, and the message names the field.
fn wrong_records() -> Result<String, String> {
    let object = |fields: &str| {
        format!(
            "\n[[records]]\nrecord = \"probe.objects:object/wrong\"\n[records.fields]\nname = \"Wrong\"\nhull = [{{ at = [0.0, 0.0, 0.0], half = [1.0, 1.0, 1.0] }}]\n{fields}\n"
        )
    };
    let port = |fields: &str| object(&format!("[records.fields.ports.lock]\n{fields}"));
    let person = |fields: &str, seat: &str| {
        object(&format!(
            "{fields}\n[records.fields.seats.suit]\nkind = \"passenger\"\nat = [0.0, 0.0, 0.0]\n{seat}"
        ))
    };
    let cases = [
        (object("use_m = -1.0"), "use_m"),
        (object("used_up = true"), "`used_up` and `use_text`"),
        (
            object("used_by = \"near\"\nuse_m = 5.0\nuse_text = \"Take it\""),
            "nobody presses a key",
        ),
        (object("used_by = \"touch\"\nuse_m = 5.0"), "used_by"),
        (object("stays_s = 0"), "stays_s"),
        (port("kinds = [\"weapon\"]"), "ports.lock"),
        (port("kinds = [\"dock\"]\nrequired = true"), "ports.lock"),
        (object("wheels = {}"), "wheels"),
        (
            "\n[[records]]\nrecord = \"probe.objects:loadout/wrong\"\n[records.fields]\nname = \"Wrong\"\nvehicle = \"probe.objects:object/capsule\"\n".to_string(),
            "is an object",
        ),
        (
            person("hull_points = 5\nuse_m = 10.0", ""),
            "cannot have this field",
        ),
        (person("", ""), "no ship can take the people"),
        (
            person("use_m = 10.0", "channels = [\"flight\"]\n"),
            "controls nothing",
        ),
        (
            "\n[[records]]\nrecord = \"kjk.vehicles:vehicle/courier\"\n[records.fields]\nadrift = \"probe.objects:object/capsule\"\n".to_string(),
            "with a seat",
        ),
        (
            "\n[[records]]\nrecord = \"probe.objects:encounter/wrong\"\n[records.fields.groups.all]\nship = \"probe.objects:object/capsule\"\npilot = \"kjk.vehicles:pilot/raider\"\n".to_string(),
            "cannot fly in space",
        ),
    ];
    let count = cases.len();
    let mut wrong = Vec::new();
    for (text, wanted) in cases {
        match catalog_with(&text) {
            Ok(_) => wrong.push(format!("nothing is wrong with {text}")),
            Err(said) if !said.contains(wanted) => {
                wrong.push(format!("`{wanted}` is not in \"{said}\""));
            }
            Err(_) => {}
        }
    }
    check(
        wrong.is_empty(),
        match wrong.is_empty() {
            true => format!("{count} records with mistakes are refused"),
            false => wrong.join(" | "),
        },
    )
}

/// The probe group `space objects`.
/// kjk has a mine, a buoy and a wreck of its own. Each has shapes that are drawn, because the games
/// have no model of them. A ship that comes close sets off the mine and nothing else.
fn of_kjk() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let mut seen = Vec::new();
    for name in ["mine", "buoy", "wreck"] {
        let class = format!("kjk.vehicles:object/{name}");
        let own = (fight.drive.catalog().vehicle(InternId::of(&class))).ok_or(name)?;
        let shapes = own.record.outside.len();
        let object = fight.target(&class, [45.0, 20.0, 0.0], 0.0, [0.0; 3])?;
        fight.wait(0.5);
        let stays = fight.drive.universe.craft(object).is_some();
        moved(&mut fight, object, [0.0, 5_000.0, 0.0])?;
        seen.push((name, shapes > 3, stays));
    }
    check(
        seen == [
            ("mine", true, false),
            ("buoy", true, true),
            ("wreck", true, true),
        ],
        format!("each object, whether it has shapes, and whether it is still there: {seen:?}"),
    )
}

pub fn probes() -> Checks {
    vec![
        ("the mine, the buoy and the wreck of kjk", of_kjk()),
        ("an object from the console has room", called()),
        ("a mod creates objects", mods_create()),
        ("limits for objects", limits()),
        ("objects that stay for some time", stays()),
        ("an object with somebody in it", waits_for_people()),
        ("a pilot uses objects", picks_up()),
        ("a mine", mines()),
        ("objects that are shot at", shot_down()),
        ("a solid object", solid()),
        ("an asteroid hides a ship", hides()),
        ("a capsule in tow", in_tow()),
        ("wrong records of objects", wrong_records()),
    ]
}
