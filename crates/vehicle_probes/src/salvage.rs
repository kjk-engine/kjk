//! Checks of the sample mod `samples/mods/salvage`: containers, mines and rocks in space, and the
//! script that decides what happens when a ship uses them.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use collision::BoxWorld;
use session::interop_probes::{SAMPLES, Scratch};
use sim::Command;
use sim::inventory::Catalog;
use sim_core::SimId;
use sim_core::events::topics;
use sim_world::craft::vehicle_buttons;

use crate::customs::catalogs;
use crate::docks::level_of;
use crate::guns::{Fight, WHOLE, put};
use crate::mods::{Modules, Profile, faults, last_fault};
use crate::news::Heard;
use crate::sensors::moved;
use crate::travel::Trip;
use crate::{CELL, COURIER, Drive, TICKS_A_SECOND, holding};

const ID: &str = "salvage";
const FIELD: &str = "salvage:poi/wreck_field";

/// How many hull points a mine takes.
const MINE: i32 = 400;

/// The objects of the cell and the names of their records without the mod and the kind.
fn objects(drive: &mut Drive) -> Result<BTreeMap<SimId, String>, String> {
    let catalog = Arc::clone(drive.level.vehicles());
    let crafts = drive.snapshot()?.crafts;
    let of = |class| {
        let object = catalog.vehicle(class).filter(|kind| kind.object.is_some());
        object.map(|kind| kind.name.rsplit('/').next().unwrap_or("").to_string())
    };
    let all = crafts.iter();
    let own = all.filter_map(|(id, craft)| Some((*id, of(craft.body.as_ref()?.class)?)));
    Ok(own.collect())
}

fn count(objects: &BTreeMap<SimId, String>) -> [usize; 3] {
    ["cargo", "mine", "rock"].map(|name| objects.values().filter(|own| *own == name).count())
}

fn first(objects: &BTreeMap<SimId, String>, name: &str) -> Result<SimId, String> {
    let found = objects.iter().find(|(_, own)| *own == name);
    let found = found.map(|(id, _)| *id);
    found.ok_or_else(|| format!("there is no {name}"))
}

/// A pilot collects the cargo that the mod puts into open space, meets a mine and shoots at a
/// ship.
pub(crate) fn collects(_: &Scratch, _: &Modules) -> Result<(bool, String), String> {
    let profile = Profile::of(&[Path::new(SAMPLES).join(ID)])?;
    let level = level_of("void", BoxWorld::new(), &Arc::new(profile.catalog))
        .with_scripts(sim::probe::library_of([], Catalog::new([])))
        .with_mods(Some(profile.hooks));
    let mut fight = Fight::with(Drive::in_level(level, true)?, WHOLE)?;
    fight.drive.universe.keep_mod_events(true);
    fight.wait(0.1);
    let there = objects(&mut fight.drive)?;
    let credits = |fight: &mut Fight| {
        let state = fight.drive.universe.cell_script_state(CELL);
        state.map_or(0, |state| state.gold)
    };
    let before = credits(&mut fight);
    let cargo = first(&there, "cargo").map_err(|says| {
        let (costs, why) = (
            faults(&mut fight.drive, ID),
            last_fault(&mut fight.drive, ID),
        );
        format!("{says}. The faults and the calls: {costs:?}, {why:?}")
    })?;
    moved(&mut fight, cargo, [0.0, 30.0, 0.0])?;
    let key = holding(Command::default(), vehicle_buttons::USE_OBJECT);
    fight.drive.run(key, 0.1);
    fight.wait(0.1);
    let earned = credits(&mut fight) - before;
    let told = Heard::from(&mut fight.drive.universe).list(&["salvage."], &["credits"]);
    let is_taken = !objects(&mut fight.drive)?.contains_key(&cargo);

    let own = fight.drive.craft;
    let whole = fight.hull(own)?;
    let mine = first(&there, "mine")?;
    moved(&mut fight, mine, [0.0, 0.0, 50.0])?;
    fight.wait(0.5);
    let lost = whole - fight.hull(own)?;
    let heard = Heard::from(&mut fight.drive.universe);
    let end = heard.list(&[topics::SPACE_OBJECT_DESTROYED], &["object", "reason"]);

    // Another ship has few hull points left. After a hit it is out of action.
    let [x, y, z] = fight.middle()?;
    let far = [x + 200.0, y, z];
    let comes = (0.0, [-80.0, 0.0, 0.0]);
    let wreck = put(&mut fight.drive, COURIER, far, comes, (Some(20), None))?;
    let known = objects(&mut fight.drive)?;
    fight.fire(TICKS_A_SECOND / 2)?;
    fight.wait(0.5);
    let now = objects(&mut fight.drive)?;
    let left: Vec<_> = now
        .iter()
        .filter(|(id, _)| !known.contains_key(id))
        .collect();
    let left_name = left.first().map(|(_, name)| name.as_str());
    let mut vel = |id: SimId| Some(fight.drive.universe.craft(id)?.body?.body.vel);
    let speeds = [Some(wreck), left.first().map(|(id, _)| **id)].map(|id| vel(id?));
    // A mod gives a speed in whole centimetres per second.
    let are_equal = match speeds {
        [Some(wreck), Some(cargo)] => {
            wreck[0] < -10.0 && (0..3).all(|axis| (wreck[axis] - cargo[axis]).abs() < 0.01)
        }
        _ => false,
    };
    let (faults, calls) = faults(&mut fight.drive, ID)?;
    let is_right = count(&there) == [3, 2, 1]
        && (150..350).contains(&earned)
        && told == [format!("salvage.found {earned}")]
        && is_taken
        && lost == MINE
        && end == ["space.object.destroyed mine damage"]
        && left.len() == 1
        && left_name == Some("cargo")
        && are_equal
        && faults == 0;
    Ok((
        is_right,
        format!(
            "{:?} containers, mines and rocks were in front of the ship. A container brought {earned} credits ({told:?}) and was gone: {is_taken}. A mine took {lost} hull points ({end:?}). A ship that was shot down left {left_name:?} behind. The speeds of the two are {speeds:?}. {faults} of {calls} calls went wrong",
            count(&there)
        ),
    ))
}

/// The objects of the mod's point of interest, and one of them that a pilot takes on board.
pub(crate) fn field(_: &Scratch, _: &Modules) -> Result<(bool, String), String> {
    let root = Path::new(SAMPLES).join(ID);
    let hooks = Profile::of(std::slice::from_ref(&root))?.hooks;
    let mut trip =
        Trip::in_traffic_with(catalogs(&root)?, (FIELD, [0.0, 0.0, 5_000.0]), |level| {
            level
                .with_scripts(sim::probe::library_of([], Catalog::new([])))
                .with_mods(Some(hooks))
        })?;
    trip.fly(Command::default(), 2.0)?;
    let there = objects(&mut trip.drive)?;
    let cargo = first(&there, "cargo")?;
    let [x, y, z] = crate::traffic::place_of(&mut trip, cargo)?;
    crate::traffic::put_at(&mut trip, [x, y, z + 25.0])?;
    let key = holding(Command::default(), vehicle_buttons::USE_OBJECT);
    trip.fly(key, 0.2)?;
    trip.fly(Command::default(), 0.1)?;
    let left = objects(&mut trip.drive)?;
    let why = last_fault(&mut trip.drive, ID);
    let state = trip.drive.universe.cell_script_state(CELL);
    let credits = state.map_or(0, |state| state.gold);
    let is_right =
        count(&there) == [6, 8, 7] && !left.contains_key(&cargo) && (150..350).contains(&credits);
    Ok((
        is_right,
        format!(
            "{:?} containers, mines and rocks are in the wreck field, and {:?} after a pilot took a container, which brought {credits} credits. The last fault: {why:?}",
            count(&there),
            count(&left)
        ),
    ))
}
