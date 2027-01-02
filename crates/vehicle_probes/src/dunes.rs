//! Vehicles on the sand of KOTOR's Dune Sea. Its ground is a mesh of slanted
//! triangles, and not the smooth floor of the other checks.

use std::sync::Arc;

use asset_odyssey::module::Source;
use collision_odyssey::{BuildOptions, build_module, built_in_clip};
use fmt_odyssey::ResType;
use sim::probe::{Checks, check};
use sim::{Command, Level};
use sim_world::craft::Contact;
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

use super::*;

const MODULE: &str = "tat_m18ab";

/// Where the rides start, in metres of the area. It is the middle of the sand.
const START: [f32; 3] = [229.0, 224.0, 92.0];

/// The directions of the rides, in degrees to the left of the X axis.
const HEADINGS_DEG: [f32; 6] = [0.0, 60.0, 120.0, 180.0, 240.0, 300.0];

struct Files(Resolver);

impl Source for Files {
    fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
        self.0.find(resref, restype)?.location.read().ok()
    }

    fn exists(&self, resref: &str, restype: ResType) -> bool {
        self.0.find(resref, restype).is_some()
    }
}

fn sand(games: &Discovery) -> Result<Option<Arc<collision::Level>>, String> {
    let Some(install) = games.get(Game::Kotor1) else {
        return Ok(None);
    };
    let index = DirIndex::of_install(install).map_err(|error| error.to_string())?;
    let resolver = Resolver::open(Game::Kotor1, &index, Some(MODULE), TextureQuality::High)
        .map_err(|error| error.to_string())?;
    let clip = built_in_clip("k1", MODULE)?;
    let options = BuildOptions::default();
    let built = build_module(&Files(resolver), MODULE, clip.as_ref(), &options)?;
    Ok(Some(Arc::new(built.collision.level)))
}

/// Runs the checks when this machine has KOTOR.
pub fn probes(games: &Discovery) -> Checks {
    let names = [
        "a speeder bike rides over the dunes",
        "a rover drives over the dunes",
        "a tank drives over the dunes",
        "a motorcycle drives over the dunes",
        "a walker walks over the dunes",
    ];
    let vehicles = [
        BIKE,
        rolling::ROVER,
        rolling::TANK,
        rolling::MOTORCYCLE,
        rolling::WALKER,
    ];
    let world = match sand(games) {
        Ok(Some(world)) => world,
        Ok(None) => return vec![("the dunes", Ok("KOTOR is not installed: skipped".into()))],
        Err(why) => return vec![("the dunes", Err(why))],
    };
    let mut found: Checks = (names.into_iter().zip(vehicles))
        .map(|(name, vehicle)| (name, over(&world, vehicle)))
        .collect();
    found.push(("a ship finds room between the dunes", ship(&world)));
    found
}

/// A courier is 18 m long. The sand under its ends is higher than under its middle on
/// most sides of the character, and it still has to find a place.
fn ship(world: &Arc<collision::Level>) -> Result<String, String> {
    let mut deepest = 0.0_f32;
    for heading in HEADINGS_DEG {
        let mut drive = on_sand(world, heading)?;
        let crafts = drive.call(COURIER)?;
        drive.craft = (crafts.first())
            .ok_or_else(|| format!("towards {heading} degrees there was no room"))?
            .0;
        let before = drive.body()?.body.pos.metres_f32();
        drive.run(Command::default(), 3.0);
        let after = drive.body()?.body.pos.metres_f32();
        deepest = deepest.max((before[2] - after[2]).abs());
    }
    check(
        deepest < 3.0,
        format!(
            "in every one of {} directions it has room, and it sinks {deepest:.1} m at most",
            HEADINGS_DEG.len()
        ),
    )
}

/// A player who stands on the sand and looks towards `heading`.
fn on_sand(world: &Arc<collision::Level>, heading: f32) -> Result<Drive, String> {
    let mut module = empty_module()?;
    module.entry.position = START;
    module.entry.yaw = heading;
    let library = sim::probe::library_of([], sim::inventory::Catalog::default());
    let level = Level::new("sand", world.clone(), Arc::new(AnimTable::stand_in()))
        .with_stage_plugins(Vec::new())
        .with_module(module)
        .with_scripts(library)
        .with_vehicles(Arc::new(rolling::catalog("")?));
    let mut drive = Drive::in_level(level, false)?;
    // The character falls to the sand first.
    drive.run(Command::default(), 1.0);
    Ok(drive)
}

/// What one ride was like.
#[derive(Default)]
struct Ride {
    /// How far the vehicle moved before anybody got in, in metres.
    settled: f32,
    far: f32,
    fastest: f32,
    /// How far it leaned at most and at the end, in degrees.
    most: f32,
    last: f32,
    /// The share of the ride without the ground.
    air: f32,
    /// The speed after the driver braked for four seconds.
    rest: f32,
}

fn lean_deg(body: &RigidState) -> f32 {
    let top = body.rot.turn_f32([0.0, 0.0, 1.0]);
    top[2].clamp(-1.0, 1.0).acos().to_degrees()
}

fn over(world: &Arc<collision::Level>, vehicle: &str) -> Result<String, String> {
    let mut all = Ride::default();
    let mut least = f32::MAX;
    for heading in HEADINGS_DEG {
        let ride = ride(world, vehicle, heading)
            .map_err(|why| format!("towards {heading} degrees: {why}"))?;
        all.settled = all.settled.max(ride.settled);
        all.far += ride.far;
        all.fastest = all.fastest.max(ride.fastest);
        all.most = all.most.max(ride.most);
        all.last = all.last.max(ride.last);
        all.air = all.air.max(ride.air);
        all.rest = all.rest.max(ride.rest);
        least = least.min(ride.far);
    }
    let settles = all.settled < 0.4;
    // A slope of the sand is up to 30 degrees steep.
    let upright = all.last < 35.0;
    check(
        settles && upright && least > 100.0 && all.rest < 0.1,
        format!(
            "in {} rides of 30 s it goes {:.0} m, moves {:.0} cm while it settles, is {:.1} m/s fast at most, leans {:.0} degrees at most and {:.0} at the end, is in the air for up to {:.0}% of a ride, and stops with {:.2} m/s",
            HEADINGS_DEG.len(),
            all.far,
            100.0 * all.settled,
            all.fastest,
            all.most,
            all.last,
            100.0 * all.air,
            all.rest
        ),
    )
}

/// The player calls `vehicle` with the console, waits, gets in, and drives over the
/// sand for half a minute with turns to both sides. Then the player brakes. The
/// vehicle runs into the walls around the sand on the way.
fn ride(world: &Arc<collision::Level>, vehicle: &str, heading: f32) -> Result<Ride, String> {
    let mut drive = on_sand(world, heading)?;
    let crafts = drive.call(vehicle)?;
    drive.craft = crafts.first().ok_or("there was no room for it")?.0;
    let mut before = drive.body()?.body.pos.metres_f32();
    let mut ride = Ride::default();
    for _ in 0..3 * TICKS_A_SECOND {
        drive.step(Command::default(), None);
        let at = drive.body()?.body.pos.metres_f32();
        let off = std::array::from_fn(|axis| at[axis] - before[axis]);
        ride.settled = ride.settled.max(length(off));
    }
    drive.enter(0);
    drive.seated(0)?;
    let ticks = 30 * TICKS_A_SECOND;
    for tick in 0..ticks {
        let turn = match tick / (5 * TICKS_A_SECOND) % 4 {
            1 => 0.4,
            3 => -0.4,
            _ => 0.0,
        };
        drive.step(turning(ahead(1.0), [0.0, turn, 0.0]), None);
        let craft = drive.body()?;
        let at = craft.body.pos.metres_f32();
        ride.far += length(std::array::from_fn(|axis| at[axis] - before[axis]));
        before = at;
        ride.most = ride.most.max(lean_deg(&craft.body));
        ride.fastest = ride.fastest.max(length(craft.body.vel));
        if craft.contact == Contact::Free {
            ride.air += 1.0 / ticks as f32;
        }
    }
    drive.run(holding(Command::default(), vehicle_buttons::BRAKE), 4.0);
    let end = drive.body()?.body;
    (ride.rest, ride.last) = (length(end.vel), lean_deg(&end));
    Ok(ride)
}
