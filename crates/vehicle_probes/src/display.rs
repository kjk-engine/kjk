//! Checks of what a player knows of the ships around and of the star systems, and of the modules of
//! mods that draw it (`kjk.view_vehicle@1`).
//!
//! The test guest `spotter` (`crates/wasm_host/guests/spotter`) writes everything that it can read
//! as lines of text. The checks write the same lines from what the game has and compare them.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use mod_abi::vehicle::contact_level::{DETECTED, IDENTIFIED, SCANNED};
use mod_abi::view_vehicle::{ViewCraft, camera_axes, place_state, view_craft, view_seat};
use net::session::contacts::SeatContacts;
use session::interop_probes::{Scratch, Screen};
use session::view_vehicles::{Known, Look, Shown, seat_of};
use sim::action::{Goal, TravelOrder};
use sim::contacts::ContactLevel;
use sim::{Command, InGalaxy, Level, Seat, Snapshot};
use sim_core::{InternId, SimId};
use sim_world::craft::{Cargo, CraftPilot, CraftState, Wing};
use vehicle_api::{PartRules, ShownText};

use crate::guns::{Fight, put_as};
use crate::mods::{Modules, read};
use crate::network::around_a_station;
use crate::travel::{
    DANTOOINE, DANTOOINE_KM, DANTOOINE_SYSTEM, PILOT, START_KM, TATOO_SYSTEM, Trip, WELL_RADII, id,
};
use crate::{CELL, COURIER, ahead};

const ID: &str = "spotter";

/// What a module reads whose player's character is `who`, or the one who steers `own`. `told` is
/// what the host told a player who joined.
pub(crate) fn seen(
    (snapshot, level): (&Snapshot, &Level),
    own: Option<SimId>,
    told: Option<&SeatContacts>,
    galaxy: Option<InGalaxy>,
) -> Shown {
    let occupant = own.and_then(|own| {
        let (_, craft) = snapshot.crafts.iter().find(|(id, _)| *id == own)?;
        craft
            .seats
            .as_ref()?
            .0
            .iter()
            .find_map(|seat| seat.occupant)
    });
    let who = occupant.or_else(|| snapshot.body(Seat(0)).map(|body| body.id));
    let own = who.and_then(|who| seat_of(snapshot, who)).map(|(id, _)| id);
    let told = told.map(|told| &told.found[..]);
    let known = Known::new((snapshot, level.vehicles()), own, told);
    let look = Look {
        snapshot,
        level,
        who,
        known: &known,
        rules: &PartRules::default(),
        poses: &BTreeMap::new(),
        galaxy,
        words: Arc::new(|name| match name {
            ShownText::Text(text) => Some(text.clone()),
            ShownText::Line(line) => Some(format!("line {line}")),
        }),
    };
    look.view()
}

fn spotter(scratch: &Scratch, modules: &Modules, interfaces: &str) -> Result<PathBuf, String> {
    let manifest = format!(
        "tier = 1\n[requires]\ninterfaces = [{interfaces}]\n[capabilities]\nui = true\nview_wasm = true\n[view_wasm]\nmodule = \"spotter.wasm\"\npriority = 0\n"
    );
    let bytes = read(&modules.spotter)?;
    scratch.with(ID, &manifest, &[("spotter.wasm", &bytes)])
}

const NEEDED: &str = "\"kjk.view_vehicle@1\"";

fn thousandths(share: f32) -> i32 {
    (share * 1_000.0) as i32
}

fn whole(numbers: [f32; 3]) -> [i32; 3] {
    numbers.map(|number| number as i32)
}

/// The lines that `spotter` has to write.
fn lines(shown: &Shown) -> BTreeMap<String, String> {
    let name = |number| shown.name(number).unwrap_or_else(|| "-".into());
    let mut lines = BTreeMap::new();
    let mut say = |key: &str, text: String| {
        lines.insert(key.to_string(), text);
    };
    let first = |list: &str, rows: Vec<String>| {
        let rows = rows.into_iter().take(8).enumerate();
        rows.map(|(nth, row)| (format!("{list}_{nth}"), row))
            .collect::<Vec<_>>()
    };
    let seat = shown.seat().map(|seat| {
        format!(
            "{} {} {} {} {} {} {} {} {:?} {}",
            seat.craft,
            seat.nth,
            seat.state,
            seat.target,
            thousandths(seat.lock),
            seat.sensors_m as i32,
            seat.speed as i32,
            seat.top_speed as i32,
            seat.pips,
            name(seat.vehicle)
        )
    });
    say("seat", seat.unwrap_or_else(|| "none".into()));
    let craft = |craft: &ViewCraft| {
        format!(
            "{} {} {} {} {} {:?} {:?} {} {:?} {:?} {}",
            craft.craft,
            craft.level,
            craft.state,
            craft.sides,
            thousandths(craft.hull),
            craft.shield.map(thousandths),
            whole(craft.at),
            craft.reach_m as i32,
            craft.turn.map(thousandths),
            whole(craft.vel),
            name(craft.vehicle)
        )
    };
    let mut rows = first("craft", shown.crafts().iter().map(craft).collect());
    say("crafts", shown.crafts().len().min(8).to_string());
    let part = |part: &mod_abi::vehicle::PartFacts| {
        let named = name(part.part);
        let (heat, state) = (part.heat, part.state);
        format!(
            "{} {} {heat} {state} {named}",
            part.instance, part.integrity
        )
    };
    rows.extend(first("part", shown.parts().iter().map(part).collect()));
    say("parts", shown.parts().len().to_string());
    if let Some(space) = shown.space() {
        let ship = space.ship;
        say(
            "space",
            format!(
                "{} {} {} {} {} {:?} {} / {} / {}",
                ship.craft as i32,
                ship.journey,
                ship.left_ms,
                ship.near_km as i32,
                space.has_place,
                space.at_km.map(|km| km as i64),
                space.galaxy_ms,
                name(ship.system),
                name(ship.near)
            ),
        );
        for (list, all, system) in [("system", "systems", 0), ("place", "places", ship.system)] {
            let places = shown.places(system);
            let place = |place: &mod_abi::view_vehicle::ViewPlace| {
                format!(
                    "{} {} {:?} {} {} / {}",
                    place.kind,
                    place.state,
                    place.at_km.map(|km| km as i64),
                    place.radius_km as i64,
                    name(place.place),
                    name(place.parent)
                )
            };
            rows.extend(first(list, places.iter().map(place).collect()));
            say(all, places.len().min(32).to_string());
        }
        let lanes = shown.lanes(ship.system);
        let all = shown.lanes(0).len().min(32);
        say("lanes", format!("{all} {}", lanes.len()));
        let lane = |lane: &mod_abi::view_vehicle::ViewLane| {
            let (from, to) = (name(lane.from), name(lane.to));
            format!("{} {} {from} / {to}", lane.danger, lane.is_one_way)
        };
        rows.extend(first("lane", lanes.iter().map(lane).collect()));
    } else {
        say("space", "none".into());
    }
    say("wrong", "0".into());
    say("camera", shown.seat().is_some().to_string());
    lines.extend(rows);
    lines
}

/// The module draws the frame, and what it read is what the game has. Gives how many lines it
/// wrote.
fn reads_all(
    root: &std::path::Path,
    (snapshot, shown): (&Snapshot, Shown),
) -> Result<(usize, Screen), String> {
    let wanted = lines(&shown);
    let mut screen = Screen::of(root)?;
    screen.draw(snapshot, shown)?;
    for (key, line) in &wanted {
        if screen.key(key) != line {
            let read = screen.key(key);
            return Err(format!("`{key}` is `{line}`, and the module read `{read}`"));
        }
    }
    if screen.keys.len() != wanted.len() {
        let more: Vec<&String> = (screen.keys.keys())
            .filter(|key| !wanted.contains_key(*key))
            .collect();
        return Err(format!("the module also wrote {more:?}"));
    }
    Ok((wanted.len(), screen))
}

fn row(shown: &Shown, craft: SimId) -> Option<ViewCraft> {
    (shown.crafts().iter())
        .find(|row| row.craft == craft.0)
        .copied()
}

fn has(row: Option<ViewCraft>, bit: u32) -> bool {
    row.is_some_and(|row| row.state & bit != 0)
}

/// The sensors decide what the pilot of a ship knows. Somebody on foot sees what is near.
pub(crate) fn knows(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let root = spotter(scratch, modules, NEEDED)?;
    let mut fight = Fight::in_the_void()?;
    let (own, middle) = (fight.drive.craft, fight.middle()?);
    let mut put = |ahead_m: f32, faction: Option<u8>, change: fn(&mut CraftPilot)| {
        let at = [middle[0] + ahead_m, middle[1] + 40.0, middle[2]];
        let pilot = |craft: &mut CraftState| {
            craft.pilot = faction.map(|faction| {
                let skill = InternId::of("kjk.vehicles:pilot/regular");
                let mut pilot = CraftPilot::new(skill, faction);
                change(&mut pilot);
                pilot
            });
        };
        put_as(&mut fight.drive, COURIER, at, (0.0, [0.0; 3]), pilot)
    };
    let trader = put(900.0, Some(5), |pilot| pilot.cargo = Cargo::Own)?;
    let enemy = put(4_000.0, Some(1), |_| {})?;
    let far = put(6_500.0, Some(1), |_| {})?;
    let gone = put(9_500.0, Some(5), |_| {})?;
    let friend = put(-9_300.0, Some(2), |pilot| pilot.party = true)?;
    let cell = fight.drive.universe.cell_mut(CELL).ok_or("no cell")?;
    cell.sim_mut().change_craft(friend, |craft| {
        if let Some(pilot) = &mut craft.pilot {
            let formation = InternId::of("kjk.vehicles:formation/arrowhead");
            pilot.wing = Some(Wing {
                leader: own,
                slot: 1,
                formation,
            });
        }
    });
    let look = |fight: &mut Fight| -> Result<(Snapshot, Shown), String> {
        let snapshot = fight.drive.snapshot()?;
        let shown = seen((&snapshot, &fight.drive.level), Some(own), None, None);
        Ok((snapshot, shown))
    };
    fight.wait(0.5);
    let (snapshot, early) = look(&mut fight)?;
    let ids = [own, trader, enemy, far, gone, friend];
    let levels = ids.map(|craft| row(&early, craft).map(|row| row.level));
    let wanted = [
        Some(SCANNED),
        Some(IDENTIFIED),
        Some(IDENTIFIED),
        Some(DETECTED),
        None,
        Some(SCANNED),
    ];
    let seat = early.seat().ok_or("the pilot has no seat")?;
    let sees = seat.state
        == view_seat::STEERS | view_seat::GUNS | view_seat::COMMANDS | view_seat::SENSORS;
    let marks = [
        has(row(&early, own), view_craft::OWN | view_craft::PARTY),
        has(row(&early, enemy), view_craft::ENEMY),
        // Nobody knows who a ship is that is only detected.
        !has(row(&early, far), view_craft::ENEMY),
        row(&early, far).is_some_and(|row| row.vehicle == 0 && row.hull == 0.0),
        !has(row(&early, trader), view_craft::ENEMY | view_craft::CARGO),
        has(row(&early, friend), view_craft::WING),
        early.crafts().first().map(|row| row.craft) == Some(own.0),
    ];
    let (count, screen) = reads_all(&root, (&snapshot, early))?;
    let camera = screen.camera.ok_or("the module put the camera nowhere")?;
    let is_put = camera.at == [-20.0, 0.0, 8.0] && camera.axes == camera_axes::LEVEL;
    // The scan of the trader takes 5 seconds.
    fight.wait(6.0);
    let (snapshot, late) = look(&mut fight)?;
    let cargo = has(row(&late, trader), view_craft::CARGO);
    let near = row(&late, trader).map(|row| row.level);
    reads_all(&root, (&snapshot, late))?;

    // The same ships for somebody who sits in none of them.
    let walker = Known::new((&snapshot, fight.drive.level.vehicles()), None, None);
    let on_foot = [9_000.0, 11_000.0].map(|far_m| walker.level(enemy, far_m));
    let is_right = levels == wanted
        && sees
        && marks == [true; 7]
        && is_put
        && cargo
        && near == Some(SCANNED)
        && on_foot == [Some(ContactLevel::Identified), None];
    Ok((
        is_right,
        format!(
            "the pilot knows {levels:?} of the own ship, a trader, an enemy, a ship 6.5 km away, one 9.5 km away and one of the squad. The marks are {marks:?} and the seat's {sees}. After the scan the cargo is known ({cargo}, {near:?}). On foot 9 km and 11 km away: {on_foot:?}. The module read {count} lines right and put the camera ({is_put}) with {} fuel",
            screen.fuel
        ),
    ))
}

/// A ship above Dantooine and later on its way to Tatooine.
pub(crate) fn stars(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let root = spotter(scratch, modules, NEEDED)?;
    let mut trip = Trip::new(true)?;
    let look = |trip: &mut Trip| -> Result<(Snapshot, Shown), String> {
        let cell = (trip.drive.universe.seat_cell(PILOT)).ok_or("the pilot is in no cell")?;
        let galaxy = trip.drive.universe.in_galaxy(cell);
        let snapshot = (trip.drive.universe.cell_mut(cell))
            .ok_or("the ship is in no cell")?
            .sim_mut()
            .snapshot();
        let shown = seen(
            (&snapshot, &trip.drive.level),
            Some(trip.ship),
            None,
            galaxy,
        );
        Ok((snapshot, shown))
    };
    trip.fly(Command::default(), 0.2)?;
    let (snapshot, shown) = look(&mut trip)?;
    let space = shown.space().ok_or("the module knows no star systems")?;
    // The distance is to the middle of the planet.
    let above_km = f64::from(space.ship.near_km) - DANTOOINE_KM;
    let planet = (shown.places(space.ship.system).iter())
        .find(|place| place.place == id(DANTOOINE).0)
        .copied()
        .ok_or("the planet is missing")?;
    let away = |axis: usize| (space.at_km[axis] - planet.at_km[axis]).powi(2);
    let from_middle = (0..3).map(away).sum::<f64>().sqrt();
    let systems = shown.places(0);
    let here: Vec<u64> = (systems.iter())
        .filter(|system| system.state & place_state::HERE != 0)
        .map(|system| system.place)
        .collect();
    let (count, _) = reads_all(&root, (&snapshot, shown))?;

    // A ship can jump only from far away.
    trip.goes(Goal::Cruise(None))?;
    trip.until(ahead(1.0), 60.0, |trip| {
        Ok(trip.above(DANTOOINE, DANTOOINE_KM)? > DANTOOINE_KM * WELL_RADII * 1.2)
    })?;
    trip.order(TravelOrder::Stop)?;
    trip.goes(Goal::Jump(id(TATOO_SYSTEM)))?;
    trip.fly(Command::default(), 0.5)?;
    let (snapshot, shown) = look(&mut trip)?;
    let goals: Vec<u64> = (shown.places(0).iter())
        .filter(|system| system.state & place_state::GOAL != 0)
        .map(|system| system.place)
        .collect();
    let charges = shown.space().map(|space| space.ship.journey);
    let is_travelling = has(row(&shown, trip.ship), view_craft::TRAVELS);
    reads_all(&root, (&snapshot, shown))?;
    let is_right = space.has_place == 1
        && space.ship.system == id(DANTOOINE_SYSTEM).0
        && space.ship.near == id(DANTOOINE).0
        && (above_km - START_KM).abs() < 5.0
        && (from_middle - planet.radius_km - START_KM).abs() < 5.0
        && here == [id(DANTOOINE_SYSTEM).0]
        && goals == [id(TATOO_SYSTEM).0]
        && charges == Some(mod_abi::space::under_way::CHARGES)
        && is_travelling;
    Ok((
        is_right,
        format!(
            "the ship is {above_km:.0} km above the planet, and {:.0} km by the two places. {} of {} star systems have the ship, and with the order to jump {} is the goal ({charges:?}, {is_travelling}). The module read {count} lines right",
            from_middle - planet.radius_km,
            here.len(),
            systems.len(),
            goals.len()
        ),
    ))
}

/// A module has to name the capability in its manifest.
pub(crate) fn refused(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let mut said = Vec::new();
    for interfaces in ["", "\"kjk.vehicle@1\"", NEEDED] {
        let root = spotter(scratch, modules, interfaces)?;
        said.push(Screen::of(&root).err());
    }
    let names = |why: &Option<String>| {
        (why.as_ref()).is_some_and(|why| why.contains(ID) && why.contains("kjk.view_vehicle@1"))
    };
    Ok((
        names(&said[0]) && names(&said[1]) && said[2].is_none(),
        format!("without the capability: {said:?}"),
    ))
}

/// The host tells a player who joined what the sensors of that player's ship found. The player
/// then reads the same as on the host.
pub(crate) fn told(_: &Scratch, _: &Modules) -> Result<(bool, String), String> {
    let (level, told, last) = around_a_station()?;
    let own = (told.values().flatten())
        .find_map(|contacts| contacts.craft)
        .ok_or_else(|| format!("nobody was told of a ship: {told:?}"))?;
    let of_host = seen((&last, &level), Some(own), None, None);
    let mut lines = Vec::new();
    let mut is_same = true;
    for seat in [Seat(1), Seat(2)] {
        let heard = told.get(&seat).ok_or("a player was told nothing")?;
        let newest = heard.last().ok_or("a player was told nothing")?;
        // A client has the same snapshot, but without the contacts.
        let mut without = last.clone();
        without.contacts = Default::default();
        let none = seen((&without, &level), Some(own), None, None);
        let view = seen((&without, &level), Some(own), Some(newest), None);
        is_same &= view.crafts() == of_host.crafts() && none.crafts().len() == 1;
        lines.push(format!(
            "{} messages, {} ships",
            heard.len(),
            newest.found.len()
        ));
    }
    let own_player = told.contains_key(&Seat(0));
    Ok((
        is_same && !own_player && of_host.crafts().len() == 2,
        format!(
            "the driver and the passenger got {lines:?}, and they know the same {} ships as the host. The host's own player was told ({own_player})",
            of_host.crafts().len()
        ),
    ))
}
