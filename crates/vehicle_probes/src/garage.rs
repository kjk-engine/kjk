//! Checks of the sample mod `samples/mods/garage`: a screen that sells parts for the vehicle in
//! which the player sits.

use std::path::Path;
use std::sync::Arc;

use collision::BoxWorld;
use session::interop_probes::{SAMPLES, Scratch};
use sim::Command;
use sim::action::{Action, ScreenUse, TableRow};
use sim::inventory::Catalog;
use sim_core::InternId;

use crate::docks::level_of;
use crate::guns::{Fight, WHOLE};
use crate::mods::{Modules, Profile, faults, last_fault};
use crate::{BIKE, CELL, Drive};

const ID: &str = "garage";
/// What the party has at the beginning.
const CREDITS: i32 = 5_000;
/// The numbers of rows of the screen, and what they cost.
const LEFT_ENGINE: i64 = 0;
const RIGHT_ENGINE: i64 = 1;
const BOOSTER: i64 = 5;
const ENGINE_COSTS: i32 = 4_800;
const BOOSTER_COSTS: i32 = 1_200;

/// A player with some credits in an area with the garage. The area is open space or flat ground.
fn area(space: bool) -> Result<Drive, String> {
    let profile = Profile::of(&[Path::new(SAMPLES).join(ID)])?;
    let solids = if space {
        BoxWorld::new()
    } else {
        BoxWorld::floor(2_000.0, 0.0, 1.0)
    };
    let level = level_of("garage", solids, &Arc::new(profile.catalog))
        .with_scripts(sim::probe::library_of([], Catalog::new([])))
        .with_mods(Some(profile.hooks));
    Drive::in_level(level, space)
}

fn credits(drive: &mut Drive) -> i32 {
    let state = drive.universe.cell_script_state(CELL);
    state.map_or(0, |state| state.gold)
}

/// The part in a hardpoint of the player's vehicle, as the garage calls it.
fn part_at(drive: &mut Drive, hardpoint: &str) -> Option<&'static str> {
    let own = drive.universe.craft(drive.craft)?.systems?;
    let mut parts = own.parts.iter();
    let part = parts.find(|part| part.hardpoint == InternId::of(hardpoint))?;
    let known = ["racing_engine", "street_booster"];
    let is_it = |name: &&str| InternId::of(&format!("garage:part/{name}")) == part.part;
    Some(known.into_iter().find(is_it).unwrap_or("another part"))
}

/// The player chooses a row and presses the button. The credits and the part come in the next ticks.
fn buys(drive: &mut Drive, key: i64) {
    let row = TableRow {
        table: "goods".to_string(),
        key,
    };
    let press = ScreenUse::Press {
        control: "BTN_BUY".to_string(),
        row: Some(row),
        number: 0,
    };
    let press = Action::UseScreen(Box::new(press));
    drive.step(Command::default(), Some(press));
    drive.run(Command::default(), 0.1);
}

fn opens(drive: &mut Drive) {
    let screen = format!("{ID}:garage");
    let open = Action::UseScreen(Box::new(ScreenUse::Opened { screen }));
    drive.step(Command::default(), Some(open));
}

/// A pilot buys an engine for a ship, does not have enough credits for a second one, and then buys
/// a booster for a bike. An engine for a ship does not fit the bike, and the credits come back.
pub(crate) fn sells(_: &Scratch, _: &Modules) -> Result<(bool, String), String> {
    let give = |drive: &mut Drive| {
        let give = |state: &mut sim::script::State| state.gold = CREDITS;
        (drive.universe.with_cell_script_state_mut(CELL, give)).ok_or("no cell")
    };
    let mut ship = Fight::with(area(true)?, WHOLE)?.drive;
    give(&mut ship)?;
    opens(&mut ship);
    buys(&mut ship, LEFT_ENGINE);
    let bought = (part_at(&mut ship, "engine_left"), credits(&mut ship));
    buys(&mut ship, LEFT_ENGINE);
    let twice = credits(&mut ship);
    buys(&mut ship, RIGHT_ENGINE);
    let poor = (part_at(&mut ship, "engine_right"), credits(&mut ship));

    let mut bike = area(false)?.parked(BIKE, [0.0, 2.0, 0.9], false)?;
    give(&mut bike)?;
    opens(&mut bike);
    buys(&mut bike, BOOSTER);
    let on_foot = (part_at(&mut bike, "booster"), credits(&mut bike));
    bike.enter(0);
    bike.seated(0)?;
    bike.run(Command::default(), 1.0);
    buys(&mut bike, LEFT_ENGINE);
    let wrong = credits(&mut bike);
    buys(&mut bike, BOOSTER);
    let fitted = (part_at(&mut bike, "booster"), credits(&mut bike));

    let wrongs = [
        (faults(&mut ship, ID)?.0, last_fault(&mut ship, ID)),
        (faults(&mut bike, ID)?.0, last_fault(&mut bike, ID)),
    ];
    let left = CREDITS - ENGINE_COSTS;
    let is_right = bought == (Some("racing_engine"), left)
        && twice == left
        && poor == (Some("another part"), left)
        && on_foot == (None, CREDITS)
        && wrong == CREDITS
        && fitted == (Some("street_booster"), CREDITS - BOOSTER_COSTS)
        && wrongs.iter().all(|(count, _)| *count == 0);
    Ok((
        is_right,
        format!(
            "The party has {CREDITS} credits. After an engine for the ship: {bought:?}. The same one again: {twice}. A second one without enough credits: {poor:?}. A booster while nobody sits on the bike: {on_foot:?}. An engine that does not fit the bike: {wrong}. The booster: {fitted:?}. The faults: {wrongs:?}"
        ),
    ))
}
