//! Checks of the sample mod `samples/mods/customs`: the patrol whose module searches the ships of
//! the players, and the star system that the mod adds.

use std::sync::Arc;

use collision::BoxWorld;
use session::interop_probes::{Scratch, Screen};
use sim::Command;
use sim::inventory::{Catalog, ItemFacts, PARTY};
use sim::script::State;
use sim_core::{CellId, InternId, PartInstanceId, SimId};
use sim_world::craft::{CraftPilot, CraftState, Order};
use space_api::UniverseCatalog;
use vehicle_api::VehicleCatalog;

use crate::display::seen;
use crate::docks::level_of;
use crate::guns::{Fight, WHOLE, put_as};
use crate::mods::{Modules, Profile, faults, opened, plugins, read, sample};
use crate::news::Heard;
use crate::travel::Trip;
use crate::{CELL, COURIER, Drive, TICKS_A_SECOND, ahead, goes_on_in, turning};

const ID: &str = "customs";
const CODES: &str = "contra_codes";
const MEDPAC: &str = "medpac";
const PATROL: &str = "kjk.vehicles:pilot/patrol";
/// The faction of the patrol.
const PATROLS: u8 = 5;
/// What the party has at the beginning.
const CREDITS: i32 = 1_000;

fn items() -> Catalog {
    let item = |template: &str, cost| ItemFacts {
        cost,
        stacking: 99,
        ..ItemFacts::plain(template)
    };
    let others = others().map(|template| item(&template, 1));
    Catalog::new(
        [item(CODES, 900), item(MEDPAC, 10)]
            .into_iter()
            .chain(others),
    )
}

/// Other kinds of items. Half of their names come before those of the smuggled goods.
fn others() -> impl Iterator<Item = String> {
    (0..500).flat_map(|nth| [format!("a_belt_{nth:03}"), format!("w_blaster_{nth:03}")])
}

/// The party gets credits, medpacs and `codes` smuggled goods.
fn load(state: &mut State, codes: u16) {
    state.gold = CREDITS;
    for (template, count) in [(CODES, codes), (MEDPAC, 2)] {
        if count > 0 {
            state.make_item(&items(), template, PARTY, count, None);
        }
    }
}

/// The smuggled goods, the medpacs and the credits of the party.
fn goods(drive: &mut Drive, cell: CellId) -> Result<[i32; 3], String> {
    let state = (drive.universe.cell_script_state(cell)).ok_or("the cell has no state")?;
    let count = |template: &str| {
        let held = state.items.held_by(PARTY);
        let of = held.filter(|(_, item)| item.template == template);
        of.map(|(_, item)| i32::from(item.stack.max(1))).sum()
    };
    Ok([count(CODES), count(MEDPAC), state.gold])
}

/// Gives a craft the parts of `loadout`.
pub(crate) fn fit(catalog: &VehicleCatalog, craft: &mut CraftState, loadout: &str) {
    let of = catalog.named(InternId::of(loadout));
    if let (Some((vehicle, parts)), Some(systems)) = (of, &mut craft.systems) {
        let mut number = 100;
        let fits = catalog.refit(vehicle, systems, parts, || {
            number += 1;
            PartInstanceId(number)
        });
        debug_assert!(fits.is_ok(), "{fits:?}");
        for part in &mut systems.parts {
            part.on = true;
        }
    }
}

/// Makes a courier a ship of the patrol.
fn cutter(catalog: &VehicleCatalog, craft: &mut CraftState) {
    fit(catalog, craft, "customs:loadout/cutter");
    craft.pilot = Some(CraftPilot::new(InternId::of(PATROL), PATROLS));
}

/// The player's courier in open space without star systems, `codes` smuggled goods on board, and
/// the ship of the patrol that the mod sends there.
pub(crate) fn meeting(
    scratch: &Scratch,
    modules: &Modules,
    codes: u16,
) -> Result<(Fight, SimId), String> {
    let profile = Profile::of(&[sample(scratch, ID, &modules.customs)?])?;
    let catalog = Arc::new(profile.catalog);
    let level = level_of("void", BoxWorld::new(), &catalog)
        .with_scripts(sim::probe::library_of([], items()))
        .with_mods(Some(profile.hooks));
    let mut fight = Fight::with(Drive::in_level(level, true)?, WHOLE)?;
    (fight.drive.universe)
        .with_cell_script_state_mut(CELL, |state| load(state, codes))
        .ok_or("the cell has no state")?;
    fight.drive.universe.keep_mod_events(true);
    fight.wait(0.1);
    let flown = |craft: &CraftState| {
        let pilot = craft.pilot.map(|pilot| (pilot.skill, pilot.faction));
        pilot == Some((InternId::of(PATROL), PATROLS))
    };
    let crafts = fight.drive.snapshot()?.crafts;
    let sent: Vec<SimId> = (crafts.iter().filter(|(_, craft)| flown(craft)))
        .map(|(id, _)| *id)
        .collect();
    let [patrol] = sent[..] else {
        return Err(format!("the mod sent the ships {sent:?} and not one"));
    };
    Ok((fight, patrol))
}

fn order_of(drive: &mut Drive, craft: SimId) -> Result<Order, String> {
    let pilot = drive.universe.craft(craft).and_then(|craft| craft.pilot);
    Ok(pilot.ok_or("the patrol is gone")?.order)
}

/// Runs until the mod sends the event `topic`. Gives what was heard since the last time and how
/// many seconds it took.
fn until(
    fight: &mut Fight,
    (command, most_s): (Command, u64),
    topic: &str,
) -> Result<(Vec<String>, f32), String> {
    let mut said = Vec::new();
    for tick in 0..most_s * TICKS_A_SECOND {
        fight.drive.step(command, None);
        let heard = Heard::from(&mut fight.drive.universe);
        said.extend(heard.list(&["customs."], &["pieces", "fine", "seconds"]));
        if !heard.of(topic).is_empty() {
            return Ok((said, tick as f32 / TICKS_A_SECOND as f32));
        }
    }
    let faults = faults(&mut fight.drive, ID)?;
    Err(format!(
        "`{topic}` did not come in {most_s} s: {said:?}, {} of {} calls went wrong",
        faults.0, faults.1
    ))
}

/// A ship that stands still pays at once and is left alone afterwards. The party has a thousand
/// other kinds of items, as the character of the stage in space has. A ship without smuggled goods is
/// only searched.
pub(crate) fn finds(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let (mut fight, patrol) = meeting(scratch, modules, 3)?;
    let catalog = items();
    let pack = |state: &mut State| {
        for template in others() {
            state.make_item(&catalog, &template, PARTY, 1, None);
        }
    };
    (fight.drive.universe)
        .with_cell_script_state_mut(CELL, pack)
        .ok_or("the cell has no state")?;
    let still = Command::default();
    let (first, scan_s) = until(&mut fight, (still, 60), "customs.stop")?;
    let before = goods(&mut fight.drive, CELL)?;
    let (then, pay_s) = until(&mut fight, (still, 10), "customs.paid")?;
    let after = goods(&mut fight.drive, CELL)?;
    fight.wait(30.0);
    let later = Heard::from(&mut fight.drive.universe).list(&["customs."], &[]);
    let order = order_of(&mut fight.drive, patrol)?;
    let hull = fight.hull(fight.drive.craft)?;
    let (faults, _) = faults(&mut fight.drive, ID)?;

    let (mut honest, _) = meeting(scratch, modules, 0)?;
    let (cleared, _) = until(&mut honest, (still, 60), "customs.cleared")?;
    honest.wait(20.0);
    let rest = Heard::from(&mut honest.drive.universe).list(&["customs."], &[]);
    let kept = goods(&mut honest.drive, CELL)?;
    let is_right = first == ["customs.stop 3 750 20"]
        && before == [3, 2, CREDITS]
        && then == ["customs.paid"]
        && after == [0, 2, CREDITS - 750]
        && later.is_empty()
        && order == Order::Free
        && hull == 1_800
        && cleared == ["customs.cleared"]
        && rest.is_empty()
        && kept == [0, 2, CREDITS]
        && faults == 0;
    Ok((
        is_right,
        format!(
            "the scan is complete after {scan_s:.1} s ({first:?}), and the party has paid {pay_s:.1} s later. It had {before:?} codes, medpacs and credits, and has {after:?}. In the 30 s after that the patrol sent {later:?}, and its order is {order:?}. A ship without codes: {cleared:?}, then {rest:?} and {kept:?}. {faults} calls went wrong"
        ),
    ))
}

/// A ship that flies on is attacked after 20 s, and the attack ends when it stops and pays. The
/// party has less than the fine. A loaded game goes on in the same way.
pub(crate) fn attacks(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let (mut fight, patrol) = meeting(scratch, modules, 6)?;
    let ship = fight.drive.craft;
    // The ship flies in a wide circle.
    let away = turning(ahead(0.5), [0.0, 0.25, 0.0]);
    let (first, _) = until(&mut fight, (away, 120), "customs.stop")?;
    let loaded = goes_on_in(&mut fight.drive, away)?;
    let (then, stop_s) = until(&mut fight, (away, 40), "customs.attack")?;
    fight.wait(0.1);
    let order = order_of(&mut fight.drive, patrol)?;
    let points = |fight: &mut Fight| -> Result<i32, String> {
        let systems = fight.systems(ship)?;
        Ok(systems.hull + systems.shields.iter().sum::<i32>())
    };
    let before = points(&mut fight)?;
    let mut lost = 0;
    let mut hit_s = 0;
    while lost == 0 && hit_s < 60 {
        fight.drive.run(away, 1.0);
        hit_s += 1;
        lost = before - points(&mut fight)?;
    }
    let (paid, _) = until(&mut fight, (Command::default(), 60), "customs.paid")?;
    let after = goods(&mut fight.drive, CELL)?;
    fight.wait(2.0);
    let free = order_of(&mut fight.drive, patrol)?;
    let (faults, calls) = faults(&mut fight.drive, ID)?;
    let is_right = first == ["customs.stop 6 1500 20"]
        && then == ["customs.attack"]
        && (17.0..20.5).contains(&stop_s)
        && order == Order::Attack(ship)
        && lost > 0
        && paid == ["customs.paid"]
        && after == [0, 2, 0]
        && free == Order::Free
        && faults == 0;
    Ok((
        is_right,
        format!(
            "{first:?}, and {stop_s:.1} s after the load {then:?} with the order {order:?}. After {hit_s} s the ship had lost {lost} points. When it stood still: {paid:?}, the party has {after:?}, and the order of the patrol is {free:?}. A loaded game is {loaded}. {faults} of {calls} calls went wrong"
        ),
    ))
}

/// The display of the mod lists the ships around. It says what the patrol wants from the player's
/// ship and for how long.
pub(crate) fn warns(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let (mut fight, _) = meeting(scratch, modules, 3)?;
    let root = scratch.folder().join(ID);
    let drawn = root.join("customs_view.wasm");
    std::fs::write(drawn, read(&modules.customs_view)?).map_err(|why| why.to_string())?;
    let mut screen = Screen::of(&root)?;
    let mut look = |fight: &mut Fight, keys: &[&str]| -> Result<Vec<String>, String> {
        let snapshot = fight.drive.snapshot()?;
        let level = &fight.drive.level;
        let own = fight.drive.craft;
        let shown = seen((&snapshot, level), Some(own), None, None);
        screen.draw(&snapshot, shown)?;
        Ok(keys.iter().map(|key| screen.key(key).to_string()).collect())
    };
    let list = [
        "is_on",
        "title",
        "shown_1",
        "name_1",
        "shown_2",
        "is_warned",
    ];
    let before = look(&mut fight, &list)?;
    let still = Command::default();
    // The ship flies on for 3 of the 20 seconds.
    let away = turning(ahead(0.5), [0.0, 0.25, 0.0]);
    until(&mut fight, (away, 120), "customs.stop")?;
    fight.drive.run(away, 3.0);
    let words = ["is_warned", "warning", "warning_more"];
    let told = look(&mut fight, &words)?;
    until(&mut fight, (still, 40), "customs.paid")?;
    let after = look(&mut fight, &["is_warned"])?;

    let (mut fight, _) = meeting(scratch, modules, 2)?;
    until(&mut fight, (away, 200), "customs.attack")?;
    fight.wait(0.1);
    let attacked = look(&mut fight, &words)?;
    let is_right = before
        == [
            "true",
            "Scanner, range 8.0 km",
            "true",
            "Courier",
            "false",
            "false",
        ]
        && told
            == [
                "true",
                "Customs patrol: stop your ship",
                "The fine is 750 credits. You have 17 seconds.",
            ]
        && after == ["false"]
        && attacked
            == [
                "true",
                "The customs patrol attacks your ship",
                "Stop your ship and pay 500 credits to end the attack.",
            ];
    Ok((
        is_right,
        format!(
            "it lists {before:?}. When the patrol has scanned the ship: {told:?}, and after the fine {after:?}. During the attack: {attacked:?}"
        ),
    ))
}

/// The star systems and the vehicles of kjk and of the mod.
pub(crate) fn catalogs(
    root: &std::path::Path,
) -> Result<(VehicleCatalog, UniverseCatalog), String> {
    catalogs_of(&[root.to_path_buf()])
}

/// The same with all mods in `roots`, which are in load order.
pub(crate) fn catalogs_of(
    roots: &[std::path::PathBuf],
) -> Result<(VehicleCatalog, UniverseCatalog), String> {
    let (mods, patches) = opened(roots)?;
    let mut records = vehicle_builtin::records()?;
    records.add(space_builtin::records()?)?;
    records.add(space_kotor::records(vfs::Game::Kotor2)?)?;
    let records = records.with(&patches)?;
    let plugins = plugins(&mods)?;
    let vehicles = vehicle_builtin::catalog(&records, &plugins.vehicles)
        .map_err(|problems| record::list_problems(&problems))?;
    let kept = space_api::GeneratedGalaxies::default();
    let universe = space_builtin::catalog(&records, &vehicles, &plugins.space, &kept)
        .map_err(|problems| record::list_problems(&problems))?;
    Ok((vehicles, universe))
}

/// `level` with the factions of kjk and of the mods in the folders `roots`.
pub(crate) fn with_factions_of(
    level: sim::Level,
    roots: &[std::path::PathBuf],
) -> Result<sim::Level, String> {
    let (_, patches) = opened(roots)?;
    let mut records = vehicle_builtin::records()?;
    records.add(space_builtin::records()?)?;
    records.add(space_kotor::records(vfs::Game::Kotor2)?)?;
    records.add(faction_builtin::records()?)?;
    let records = records.with(&patches)?;
    let factions =
        faction_builtin::catalog(&records).map_err(|problems| record::list_problems(&problems))?;
    Ok(level.with_faction_records(Arc::new(factions)))
}

/// The patrol waits at the checkpoint of the mod's own star system and searches the first ship
/// that comes. In a star system without laws it does nothing.
pub(crate) fn waits(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let root = sample(scratch, ID, &modules.customs)?;
    let hooks = Profile::of(std::slice::from_ref(&root))?.hooks;
    let trip = |place: &str, away_m| -> Result<Trip, String> {
        let mods: Arc<dyn sim::hooks::ModHooks> = Arc::clone(&hooks) as _;
        let mut trip = Trip::in_traffic_with(catalogs(&root)?, (place, away_m), |level| {
            level
                .with_scripts(sim::probe::library_of([], items()))
                .with_mods(Some(mods))
        })?;
        trip.drive.universe.keep_mod_events(true);
        // The cells share what the party has.
        (trip.drive.universe)
            .with_cell_script_state_mut(CELL, |state| load(state, 1))
            .ok_or("the cell has no state")?;
        Ok(trip)
    };
    let heard = |trip: &mut Trip| {
        let heard = Heard::from(&mut trip.drive.universe);
        heard.list(&["customs."], &["pieces", "fine", "seconds"])
    };
    let mut there = trip("customs:poi/checkpoint", [1_000.0, 0.0, 0.0])?;
    let mut said = Vec::new();
    there.until(Command::default(), 60.0, |trip| {
        said.extend(heard(trip));
        Ok(said.iter().any(|topic| topic == "customs.paid"))
    })?;
    let ships = there.drive.universe.encounter_crafts().count();
    let left = goods(&mut there.drive, CELL)?;

    let mut wild = trip("kjk.space:body/nar_shaddaa", [9.0e6, 0.0, 0.0])?;
    let catalog = Arc::clone(wild.drive.level.vehicles());
    let at = wild.drive.body()?.body.pos.metres_f32();
    let at = [at[0] + 800.0, at[1], at[2]];
    put_as(&mut wild.drive, COURIER, at, (180.0, [0.0; 3]), |craft| {
        cutter(&catalog, craft);
    })?;
    wild.fly(Command::default(), 25.0)?;
    let silent = heard(&mut wild);
    let kept = goods(&mut wild.drive, CELL)?;
    Ok((
        said == ["customs.stop 1 250 20", "customs.paid"]
            && ships == 2
            && left == [0, 2, CREDITS - 250]
            && silent.is_empty()
            && kept == [1, 2, CREDITS],
        format!(
            "{ships} ships waited at the checkpoint: {said:?}, and the party has {left:?}. Near Nar Shaddaa the patrol sent {silent:?}, and the party has {kept:?}"
        ),
    ))
}
