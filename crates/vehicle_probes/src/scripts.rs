//! Checks of the scripts of the games (NWScript) that use vehicles: the routines of
//! `kjk_vehicles`, and the scripts that the records of vehicles name for their events.
//!
//! The scripts are compiled by kjk's own compiler from the text below. They write what they
//! find into the global strings of the campaign, and the checks compare that with the world.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use collision::nav::NavMesh;
use collision::{BoxWorld, CollisionWorld};
use record::parse_record_toml;
use script_ncs::catalog::{Catalog, Type};
use script_ncs::compile::compile;
use script_ncs::kjk;
use script_ncs::vm::ObjectId;
use sim::module::{ObjectData, Placement};
use sim::motion::AnimTable;
use sim::probe::Checks;
use sim::script::{Library, Pending, Talents};
use sim::{Command, Level, TravelStep};
use sim_core::events::topics;
use sim_core::{CellId, InternId, SimId};
use sim_world::combat::sheet::{Sheet, factions};
use sim_world::craft::{CraftSystems, FittedPart, Order};
use vehicle_api::VehicleCatalog;

use crate::docks::ABOARD;
use crate::guns::Fight;
use crate::news::Heard;
use crate::orders::{self, Notes};
use crate::travel::{DANTOOINE, DANTOOINE_SYSTEM, Trip, id};
use crate::{
    BIKE, CELL, COURIER, Drive, TICKS_A_SECOND, ahead, checked, empty_module, goes_on_in, ground,
};

const REGULAR: &str = "kjk.vehicles:pilot/regular";

/// The routines of the games that the scripts of these checks call.
const GAME: &str = r#"
#define ENGINE_STRUCTURE_0 location
int TRUE = 1;
int FALSE = 0;
// 0
void SetGlobalString(string sIdentifier, string sValue);
// 1
string GetGlobalString(string sIdentifier);
// 2
string IntToString(int nInteger);
// 3
string FloatToString(float fFloat, int nWidth = 18, int nDecimals = 9);
// 4
string ObjectToString(object oObject);
// 5
location GetLocation(object oObject);
// 6
location Location(vector vPosition, float fOrientation);
// 7
vector Vector(float x = 0.0, float y = 0.0, float z = 0.0);
// 8
vector GetPosition(object oTarget);
// 9
float GetFacing(object oTarget);
// 10
int GetIsObjectValid(object oObject);
// 11
float GetDistanceBetween(object oObjectA, object oObjectB);
// 12
object GetObjectByTag(string sTag, int nNth = 0);
// 13
void AssignCommand(object oActionSubject, action aActionToAssign);
// 14
object GetEnteringObject();
// 15
object GetExitingObject();
// 16
object GetLastDamager();
// 17
object GetLastKiller();
// 18
int GetTotalDamageDealt();
// 19
object GetLastUsedBy();
// 20
void DelayCommand(float fSeconds, action aActionToDelay);
// 21
int AddAvailableNPCByObject(int nNPC, object oCreature);
// 22
int AddPartyMember(int nNPC, object oCreature);
// 23
void GiveGoldToCreature(object oCreature, int nGP);
// 24
object GetFirstPC();
// 25
void ActionAttack(object oAttackee, int bPassive = FALSE);
// 26
void StartNewModule(string sModuleName, string sWayPoint = "");
"#;

/// What stands at the top of each script.
const TOP: &str = r#"
#include "kjk_vehicles"
void Text(string sName, string sText) { SetGlobalString(sName, sText); }
void Number(string sName, int nNumber) { SetGlobalString(sName, IntToString(nNumber)); }
void Amount(string sName, float fNumber) { SetGlobalString(sName, FloatToString(fNumber)); }
void Thing(string sName, object oThing) { SetGlobalString(sName, ObjectToString(oThing)); }
"#;

/// A library of `scripts`, each with its name and the text of its `main`. A script that decides
/// something has the whole function `StartingConditional` instead.
pub(crate) fn library(scripts: &[(&str, &str)]) -> Result<Library, String> {
    let catalog = Catalog::parse(GAME).map_err(|error| error.to_string())?;
    let mut compiled = BTreeMap::new();
    for (name, body) in scripts {
        let source = match body.contains("StartingConditional") {
            true => format!("{TOP}\n{body}"),
            false => format!("{TOP}\nvoid main()\n{{\n{body}\n}}\n"),
        };
        let ncs = compile(name, source.as_bytes(), &|_| None, &catalog);
        let ncs = ncs.map_err(|error| error.to_string())?;
        compiled.insert((*name).to_string(), ncs);
    }
    Ok(Library::new(catalog, compiled, Talents::default()))
}

/// A level of `solids` with `scripts`, the vehicles of `catalog` and `people`.
pub(crate) fn level(
    solids: impl CollisionWorld + Send + Sync + 'static,
    catalog: VehicleCatalog,
    scripts: &[(&str, &str)],
    people: Vec<ObjectData>,
) -> Result<Level, String> {
    let mut module = empty_module()?;
    let people = people.into_iter().map(Placement::Own);
    module.placements.extend(people);
    let level = Level::new("ground", Arc::new(solids), Arc::new(AnimTable::stand_in()))
        .with_stage_plugins(Vec::new())
        .with_module(module)
        .with_scripts(library(scripts)?)
        .with_vehicles(Arc::new(catalog));
    Ok(level)
}

fn vehicles() -> Result<VehicleCatalog, String> {
    crate::vehicles()
}

impl Drive {
    /// Lets `script` of `cell` run in the next step, called by `caller`.
    pub(crate) fn calls(
        &mut self,
        cell: CellId,
        script: &str,
        caller: SimId,
    ) -> Result<(), String> {
        let mut pending = Pending::new(script, ObjectId(caller.0));
        pending.origin_cell = cell;
        let queue = |state: &mut sim::script::State| state.pending.push_back(pending);
        let done = self.universe.with_cell_script_state_mut(cell, queue);
        done.ok_or_else(|| "there is no such cell".to_string())
    }

    /// Runs `script` in the next step, called by the player.
    pub(crate) fn script(&mut self, script: &str) -> Result<(), String> {
        let player = self.player;
        self.calls(CELL, script, player)?;
        self.step(Command::default(), None);
        Ok(())
    }

    /// What a script wrote down under `name`.
    pub(crate) fn said(&self, name: &str) -> String {
        self.said_in(CELL, name)
    }

    fn said_in(&self, cell: CellId, name: &str) -> String {
        let state = self.universe.cell_script_state(cell);
        let text = state.and_then(|state| state.strings.get(name).cloned());
        text.unwrap_or_else(|| "nothing".to_string())
    }

    /// The things that the scripts wrote down under `names`.
    fn list(&self, names: &[&str]) -> Vec<String> {
        names.iter().map(|name| self.said(name)).collect()
    }

    fn number(&self, name: &str) -> f64 {
        self.said(name).trim().parse().unwrap_or(f64::NAN)
    }

    pub(crate) fn thing(&self, name: &str) -> SimId {
        SimId(u32::from_str_radix(&self.said(name), 16).unwrap_or(u32::MAX))
    }

    /// The lines of the scripts' log that have `word` in them.
    pub(crate) fn log(&self, word: &str) -> Vec<String> {
        let cell = self.universe.cell(CELL);
        let report = cell.map(|cell| cell.sim().script_report());
        let lines = report.into_iter().flat_map(|report| report.trace_lines());
        lines.filter(|line| line.contains(word)).collect()
    }

    /// What went wrong with the scripts.
    pub(crate) fn faults(&self) -> Vec<String> {
        let mut faults = Vec::new();
        for cell in self.universe.active_cell_ids() {
            let Some(cell) = self.universe.cell(cell) else {
                continue;
            };
            let report = cell.sim().script_report();
            faults.extend(report.faults.iter().cloned());
            faults.extend(report.aborted.iter().cloned());
            faults.extend(report.gaps.keys().map(|gap| format!("no {gap}")));
            faults.extend(
                report
                    .missing
                    .keys()
                    .map(|name| format!("no script {name}")),
            );
        }
        faults
    }
}

/// A number as `ObjectToString` writes it.
fn hex(id: SimId) -> String {
    format!("{:x}", id.0)
}

/// A script reads the ship of the player and an enemy.
fn reads() -> Result<String, String> {
    const READS: &str = r#"
    object oShip = GetVehicle();
    Thing("ship", oShip);
    Number("is a vehicle", GetIsVehicle(oShip));
    Number("a player is a vehicle", GetIsVehicle());
    Number("is an object", GetIsSpaceObject(oShip));
    Number("is valid", GetIsObjectValid(oShip));
    int nCount = 0;
    object oOther;
    object oNext = GetFirstVehicle();
    while (GetIsObjectValid(oNext))
    {
        nCount++;
        if (oNext != oShip) oOther = oNext;
        oNext = GetNextVehicle();
    }
    Number("count", nCount);
    Thing("other", oOther);
    Text("record", GetVehicleRecord(oShip));
    Text("record of a player", GetVehicleRecord());
    Number("hull", GetVehicleHull(oShip));
    Number("cargo", GetVehicleCargo(oShip));
    SetVehicleCargo(oShip, 12000);
    Number("most hull", GetMaxVehicleHull(oShip));
    Number("front", GetVehicleShield(oShip, VEHICLE_SIDE_FRONT));
    Number("rear", GetVehicleShield(oShip, VEHICLE_SIDE_REAR));
    Number("no side", GetVehicleShield(oShip, 9));
    Number("most shield", GetMaxVehicleShield(oShip));
    Amount("speed", GetVehicleSpeed(oShip));
    Number("disabled", GetIsVehicleDisabled(oShip));
    Number("other disabled", GetIsVehicleDisabled(oOther));
    Number("on the ground", GetIsVehicleOnGround(oShip));
    Number("docked", GetIsVehicleDocked(oShip));
    Number("party", GetIsVehicleParty(oShip));
    Number("faction", GetVehicleFaction(oShip));
    Number("other faction", GetVehicleFaction(oOther));
    Thing("driver", GetVehicleDriver(oShip));
    Thing("target", GetVehicleTarget(oOther));
    Text("seat", GetVehicleSeat());
    Text("seat of a ship", GetVehicleSeat(oShip));
    Thing("pilot", GetVehicleOccupant(oShip, "pilot"));
    Number("copilot", GetIsObjectValid(GetVehicleOccupant(oShip, "copilot")));
    Text("part", GetVehiclePart(oShip, "shield"));
    Text("no part", GetVehiclePart(oShip, "nose"));
    Number("integrity", GetVehiclePartIntegrity(oShip, "gun_left"));
    Number("gun works", GetIsVehiclePartWorking(oShip, "gun_left"));
    Number("shield works", GetIsVehiclePartWorking(oShip, "shield"));
    Number("contact", GetVehicleContact(oShip, oOther));
    Number("no contact", GetVehicleContact(oShip, OBJECT_SELF));
    Amount("distance", GetDistanceBetween(oShip, oOther));
    vector vShip = GetPosition(oShip);
    Amount("x", vShip.x);
    Amount("y", vShip.y);
    Amount("z", vShip.z);
    Amount("facing", GetFacing(oOther));
    Text("system", GetCurrentSystem(oShip));
    Number("journey", GetShipJourney(oShip));
    "#;
    let level = level(
        BoxWorld::new(),
        vehicles()?,
        &[("reads", READS)],
        Vec::new(),
    )?;
    let mut fight = Fight::with(Drive::in_level(level, true)?, None)?;
    let other = fight.target(BIKE_OF_SPACE, [900.0, 200.0, 0.0], 90.0, [0.0; 3])?;
    crate::parts::change_of(&mut fight, other, |systems| systems.hull = 0)?;
    let own = fight.drive.craft;
    crate::parts::change_of(&mut fight, own, |systems| {
        systems.hull = 1_234;
        systems.shields.fill(300);
        part_of(systems, "gun_left", |part| part.integrity = 0);
        part_of(systems, "shield", |part| part.on = true);
    })?;
    let drive = &mut fight.drive;
    drive.run(ahead(1.0), 3.0);
    drive.script("reads")?;
    let state = drive.state()?;
    let body = state.body.ok_or("no body")?.body;
    let there = drive.universe.craft(other).and_then(|craft| craft.body);
    let there = there.ok_or("no enemy")?.body;
    let mut notes = Notes::default();
    notes.same("faults", drive.faults(), Vec::new());
    let (player, ship) = (drive.player, drive.craft);
    notes.same("the ship", drive.thing("ship"), ship);
    notes.same("the other ship", drive.thing("other"), other);
    notes.same(
        "what is a vehicle",
        drive.list(&[
            "is a vehicle",
            "a player is a vehicle",
            "is an object",
            "is valid",
            "count",
        ]),
        ["1", "0", "0", "1", "2"].map(String::from).to_vec(),
    );
    notes.same(
        "records",
        drive.list(&["record", "record of a player"]),
        vec![COURIER.to_string(), String::new()],
    );
    notes.same(
        "hull and shield",
        drive.list(&[
            "hull",
            "most hull",
            "front",
            "rear",
            "no side",
            "most shield",
        ]),
        ["1234", "1800", "300", "300", "0", "300"]
            .map(String::from)
            .to_vec(),
    );
    notes.same(
        "how the ships are",
        drive.list(&[
            "disabled",
            "other disabled",
            "on the ground",
            "docked",
            "party",
            "faction",
        ]),
        ["0", "1", "0", "0", "1", "-1"].map(String::from).to_vec(),
    );
    notes.same("who drives", drive.thing("driver"), player);
    notes.same("who sits in front", drive.thing("pilot"), player);
    notes.same(
        "seats",
        drive.list(&["seat", "seat of a ship", "copilot"]),
        ["pilot", "", "0"].map(String::from).to_vec(),
    );
    notes.same(
        "parts",
        drive.list(&["part", "no part", "integrity", "gun works", "shield works"]),
        ["kjk.vehicles:part/light_shield", "", "0", "0", "1"]
            .map(String::from)
            .to_vec(),
    );
    notes.same(
        "contacts",
        drive.list(&["contact", "no contact", "journey", "system"]),
        ["2", "0", "0", ""].map(String::from).to_vec(),
    );
    let at = ["x", "y", "z"].map(|name| drive.number(name));
    notes.near("where the ship is", at, body.pos.metres(), 0.01);
    let speed = f64::from(crate::length(body.vel));
    let off = [
        (drive.number("speed") - speed).abs(),
        (drive.number("distance") - orders::apart(body.pos.metres(), there.pos.metres())).abs(),
        (drive.number("facing") - 90.0).abs(),
    ];
    notes.same(
        "speed, distance and facing",
        off.map(|off| off < 0.1),
        [true; 3],
    );
    notes.end(&format!(
        "a ship with {speed:.0} m/s, and one {:.0} m away",
        drive.number("distance")
    ))
}

/// What the script shoots at.
const BIKE_OF_SPACE: &str = COURIER;

/// Does `change` to the part in `hardpoint`.
fn part_of(systems: &mut CraftSystems, hardpoint: &str, change: impl FnOnce(&mut FittedPart)) {
    let hardpoint = InternId::of(hardpoint);
    let mut parts = systems.parts.iter_mut();
    if let Some(part) = parts.find(|part| part.hardpoint == hardpoint) {
        change(part);
    }
}

/// A script creates vehicles, changes them and takes them away.
fn changes() -> Result<String, String> {
    const CREATES: &str = r#"
    object oBike = CreateVehicle("kjk.vehicles:vehicle/speeder_bike", Location(Vector(30.0, 10.0, 0.0), 90.0), "kjk.vehicles:pilot/regular", 3);
    Thing("bike", oBike);
    Number("bike at once", GetIsObjectValid(oBike));
    SetPilotOrderAtLocation(oBike, PILOT_ORDER_HOLD, Location(Vector(30.0, 10.0, 0.0), 0.0));
    SetPilotOrderAtLocation(oBike, PILOT_ORDER_THEN, Location(Vector(32.0, 10.0, 0.0), 0.0));
    ChangeVehicleHull(oBike, -150);
    Thing("empty", CreateVehicle("kjk.vehicles:vehicle/speeder_bike", Location(Vector(60.0, 10.0, 0.0), 0.0)));
    Thing("unknown", CreateVehicle("kjk.vehicles:vehicle/none", Location(Vector(90.0, 10.0, 0.0), 0.0)));
    Thing("capsule", CreateSpaceObject("kjk.vehicles:object/cargo_capsule", Location(Vector(90.0, 10.0, 0.0), 0.0)));
    Thing("bad faction", CreateVehicle("kjk.vehicles:vehicle/speeder_bike", Location(Vector(90.0, 10.0, 0.0), 0.0), "kjk.vehicles:pilot/regular", 700));
    "#;
    const CHANGES: &str = r#"
    object oFirst = GetFirstVehicle();
    object oSecond = GetNextVehicle();
    SetVehiclePart(oFirst, "booster", "kjk.vehicles:part/afterburner");
    SetVehiclePartIntegrity(oFirst, "booster", 400);
    SetVehiclePartOn(oFirst, "booster", FALSE);
    ChangeVehicleStat(oFirst, "top_speed", -500, 2.0);
    ChangeVehicleStat(oFirst, "beauty", 100, 2.0);
    SetVehiclePilot(oSecond, "kjk.vehicles:pilot/patrol");
    SetPilotOrder(oSecond, PILOT_ORDER_FOLLOW, oFirst);
    SetPilotOrder(oSecond, 12);
    SetVehiclePart(oFirst, "wing", "kjk.vehicles:part/afterburner");
    "#;
    const REMOVES: &str = r#"
    SetVehiclePilot(GetFirstVehicle(), "");
    SetVehiclePart(GetFirstVehicle(), "booster", "");
    RemoveVehicle(GetNextVehicle());
    RemoveVehicle(OBJECT_SELF);
    "#;
    let scripts = [
        ("creates", CREATES),
        ("changes", CHANGES),
        ("removes", REMOVES),
    ];
    let level = level(ground(), vehicles()?, &scripts, Vec::new())?;
    let mut drive = Drive::in_level(level, false)?;
    drive.universe.keep_mod_events(true);
    let mut notes = Notes::default();
    drive.script("creates")?;
    let heard = Heard::from(&mut drive.universe);
    notes.same("faults", drive.faults(), Vec::new());
    let (bike, empty) = (drive.thing("bike"), drive.thing("empty"));
    let all: Vec<SimId> = (drive.snapshot()?.crafts.iter())
        .map(|(id, _)| *id)
        .collect();
    notes.same("the vehicles", all, vec![bike, empty]);
    notes.same(
        "a new one is valid in the next step",
        drive.said("bike at once"),
        "0".into(),
    );
    let state = orders::craft(&mut drive, bike)?;
    let hull = state.systems.map(|systems| systems.hull);
    notes.same("its hull", hull, Some(250));
    let pilot = state.pilot.ok_or("nobody flies the bike")?;
    notes.same("its pilot", pilot.skill, InternId::of(REGULAR));
    notes.same("whose it is", (pilot.party, pilot.faction), (false, 3));
    notes.same("its order", matches!(pilot.order, Order::Hold(_)), true);
    let (at, nose) = orders::place(&mut drive, bike)?;
    let is_there = (at[0] - 30.0).abs() < 0.3 && (at[1] - 10.0).abs() < 0.3;
    notes.same("its place", is_there && (0.0..3.0).contains(&at[2]), true);
    notes.same("its front", nose.map(f32::round), [0.0, 1.0, 0.0]);
    notes.same(
        "a faction that does not exist",
        drive.thing("bad faction").0,
        ObjectId::INVALID.0,
    );
    let refused = drive.log("refused");
    let has = |nth: usize, word: &str| refused.get(nth).is_some_and(|line| line.contains(word));
    notes.same("how much is refused", refused.len(), 2);
    let whys = [has(0, "create refused"), has(1, "create_object refused")];
    notes.same("what is refused", whys, [true; 2]);
    notes.same(
        "the mods hear nothing of it",
        heard.of(topics::CHANGE_REFUSED).len(),
        0,
    );

    drive.script("changes")?;
    let state = orders::craft(&mut drive, bike)?;
    let systems = state.systems.as_ref().ok_or("no parts")?;
    let part = (systems.parts.iter()).find(|part| part.hardpoint == InternId::of("booster"));
    let part = part.map(|part| (part.integrity, part.on));
    notes.same("a changed part", part, Some((400, false)));
    let effects = systems.effects.len();
    notes.same("a changed number", effects, 1);
    let other = orders::craft(&mut drive, empty)?.pilot;
    let other = other.ok_or("the second bike has no pilot")?;
    notes.same(
        "a new pilot",
        (other.party, other.order, other.wing.map(|wing| wing.leader)),
        (true, Order::Follow, Some(bike)),
    );
    notes.same(
        "a number that does not exist",
        drive.log("beauty").is_empty(),
        false,
    );
    notes.same(
        "an order that does not exist",
        drive.log("SetPilotOrder:").len(),
        1,
    );
    drive.run(Command::default(), 1.0);

    drive.script("removes")?;
    let left: Vec<SimId> = (drive.snapshot()?.crafts.iter())
        .map(|(id, _)| *id)
        .collect();
    notes.same("what is left", left, vec![bike]);
    let state = orders::craft(&mut drive, bike)?;
    notes.same("no pilot any more", state.pilot.is_none(), true);
    let parts = state.systems.map(|systems| systems.parts.len());
    notes.same("no booster any more", parts, Some(0));
    notes.same("faults at the end", drive.faults(), Vec::new());
    let said = goes_on_in(&mut drive, Command::default())?;
    notes.end(&format!(
        "2 vehicles made, changed and removed, and a loaded game is {said}"
    ))
}

/// A creature that stands `at`, in metres from the player.
pub(crate) fn walker(at: [f32; 3]) -> ObjectData {
    let sheet = Sheet {
        faction: factions::NEUTRAL,
        ..Sheet::commoner()
    };
    ObjectData {
        sheet: Some(sheet),
        faction: factions::NEUTRAL,
        tag: "probe_walker".to_string(),
        ..ObjectData::unknown("probe_walker", at, 0.0)
    }
}

/// The floor around the start on which a creature finds its way.
pub(crate) fn floor() -> NavMesh {
    let [p, q, r, s] =
        [[-30.0, -30.0], [30.0, -30.0], [30.0, 30.0], [-30.0, 30.0]].map(|[x, y]| [x, y, 0.0]);
    NavMesh::build(
        &[[p, q, r], [p, r, s]],
        sim::walk::CLEARANCE * collision::UNIT,
    )
}

/// A creature walks to a bike and sits down, and a script lets it get off again.
fn walks_to_seat() -> Result<String, String> {
    const SENDS: &str = r#"
    object oWalker = GetObjectByTag("probe_walker");
    Thing("walker", oWalker);
    AssignCommand(oWalker, ActionEnterSeat(GetFirstVehicle(), "pilot", TRUE));
    "#;
    const LEAVES: &str = r#"
    AssignCommand(GetObjectByTag("probe_walker"), ActionLeaveVehicle());
    EnterVehicleSeat(GetFirstVehicle(), "passenger");
    "#;
    const ENDS: &str = "LeaveVehicle();";
    let scripts = [("sends", SENDS), ("leaves", LEAVES), ("ends", ENDS)];
    let level = level(
        ground(),
        vehicles()?,
        &scripts,
        vec![walker([0.0, 15.0, 0.0])],
    )?;
    let level = level.with_nav(floor());
    let drive = Drive::in_level(level, false)?;
    let mut drive = drive.parked(BIKE, [0.0, 2.0, 0.9], false)?;
    let mut notes = Notes::default();
    drive.run(Command::default(), 0.5);
    drive.script("sends")?;
    let walker = drive.thing("walker");
    let occupants = |drive: &mut Drive| -> Result<Vec<Option<SimId>>, String> {
        let seats = drive.state()?.seats.ok_or("no seats")?;
        Ok(seats.0.iter().map(|seat| seat.occupant).collect())
    };
    let start = drive.tick;
    let mut said = String::new();
    while occupants(&mut drive)?[0].is_none() && drive.tick < start + 15 * TICKS_A_SECOND {
        drive.step(Command::default(), None);
        if drive.tick == start + TICKS_A_SECOND {
            said = goes_on_in(&mut drive, Command::default())?;
        }
    }
    let log = drive.log("does not get into");
    notes.same("nobody gives up", log, Vec::new());
    let took = (drive.tick - start) as f32 / TICKS_A_SECOND as f32;
    notes.same(
        "who sits on the bike",
        occupants(&mut drive)?,
        vec![Some(walker), None],
    );
    drive.script("leaves")?;
    drive.run(Command::default(), 0.5);
    let player = drive.player;
    notes.same(
        "who sits there later",
        occupants(&mut drive)?,
        vec![None, Some(player)],
    );
    drive.script("ends")?;
    drive.run(Command::default(), 0.1);
    notes.same(
        "nobody at the end",
        occupants(&mut drive)?,
        vec![None, None],
    );
    notes.same("faults", drive.faults(), Vec::new());
    let far = drive.snapshot()?;
    let at = far.standing(crate::PLAYER).map(|state| state.position);
    notes.same("the player stands", at.is_some(), true);
    notes.end(&format!(
        "the creature sat down after {took:.1} s, and a loaded game is {said}"
    ))
}

/// The scripts that the records of a bike, a ship and an object name for their events.
fn events_run() -> Result<String, String> {
    const RECORDS: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields]
breaks_up_ms = 500
[records.fields.scripts]
entered = "Notes_Event"
left = "notes_event"
damaged = "notes_event"
disabled = "notes_event"
destroyed = "notes_end"

[[records]]
record = "probe.scripts:object/crate"
[records.fields]
name = "Crate"
hull = [{ at = [0.0, 0.0, 0.0], half = [2.0, 2.0, 2.0] }]
solid = false
used_by = "near"
use_m = 60.0
[records.fields.scripts]
used = "notes_use"
"#;
    const NOTES: &str = r#"
    string sOwn = ObjectToString(OBJECT_SELF);
    string sText = GetGlobalString(sOwn) + "in " + ObjectToString(GetEnteringObject());
    sText = sText + " damage " + IntToString(GetTotalDamageDealt());
    sText = sText + " by " + ObjectToString(GetLastDamager());
    sText = sText + " end " + ObjectToString(GetLastKiller()) + ";";
    SetGlobalString(sOwn, sText);
    "#;
    const END: &str = r#"
    Thing("ended", OBJECT_SELF);
    Number("is there", GetIsObjectValid(OBJECT_SELF));
    Thing("ended by", GetLastKiller());
    "#;
    const USE: &str = r#"
    Thing("used", OBJECT_SELF);
    Thing("used by", GetLastUsedBy());
    Text("used record", GetVehicleRecord());
    "#;
    let own = parse_record_toml(RECORDS, "scripts.rec.toml")?;
    let records = vehicle_builtin::records()?.with(&[("probe.scripts".to_string(), own)])?;
    let catalog = checked(&records)?;
    let named = catalog.scripts();
    let scripts = [
        ("notes_event", NOTES),
        ("notes_end", END),
        ("notes_use", USE),
    ];
    let level = level(BoxWorld::new(), catalog, &scripts, Vec::new())?;
    let mut fight = Fight::with(Drive::in_level(level, true)?, None)?;
    let mut notes = Notes::default();
    notes.same("the scripts of the records", named.len(), 3);
    let (ship, player) = (fight.drive.craft, fight.drive.player);
    fight.drive.step(Command::default(), None);
    let entered = format!("in {} damage 0 by 7f000000 end 7f000000;", hex(player));
    notes.same("a player sits down", fight.drive.said(&hex(ship)), entered);

    // An enemy straight ahead takes some hits, and then the last one.
    let foe = fight.target(COURIER, [200.0, 0.0, 0.0], 0.0, [0.0; 3])?;
    crate::parts::change_of(&mut fight, foe, |systems| {
        systems.shields = Default::default();
        systems.hull = 60;
    })?;
    fight.fire(TICKS_A_SECOND)?;
    let of_foe = fight.drive.said(&hex(foe));
    let hits = of_foe.matches(&format!("by {}", hex(ship))).count();
    let fells = of_foe.matches(&format!("end {}", hex(ship))).count();
    notes.same("hits on the enemy", hits >= 2, true);
    notes.same("the enemy is out of action", fells >= 1, true);
    fight.drive.run(Command::default(), 2.0);
    let end = fight.drive.list(&["ended", "is there", "ended by"]);
    notes.same(
        "the end of the enemy",
        end,
        vec![hex(foe), "0".into(), hex(ship)],
    );

    let middle = fight.middle()?;
    let crate_at = [middle[0] + 50.0, middle[1], middle[2]];
    let object = crate::guns::put_as(
        &mut fight.drive,
        "probe.scripts:object/crate",
        crate_at,
        (0.0, [0.0; 3]),
        |_| {},
    )?;
    fight.drive.run(Command::default(), 0.5);
    let used = fight.drive.list(&["used", "used by", "used record"]);
    let wanted = vec![hex(object), hex(ship), "probe.scripts:object/crate".into()];
    notes.same("a ship uses the crate", used, wanted);
    notes.same("faults", fight.drive.faults(), Vec::new());

    // Records with a wrong event or a wrong name.
    for (field, says) in [
        ("exploded = \"a\"", "scripts.exploded"),
        (
            "entered = \"a_very_long_name_of_a_script\"",
            "scripts.entered",
        ),
    ] {
        let text = format!(
            "schema = 1\nrecord = \"kjk.vehicles:vehicle/courier\"\n[fields.scripts]\n{field}\n"
        );
        let own = parse_record_toml(&text, "wrong.rec.toml")?;
        let records = vehicle_builtin::records()?.with(&[("probe.scripts".to_string(), own)])?;
        let why = checked(&records).err().unwrap_or_else(String::new);
        notes.same(field, why.contains(says), true);
    }
    notes.end(&format!("{hits} hits and an end"))
}

/// A script gives a ship a crew member without a body who repairs it, and takes them away again.
fn crew_skills() -> Result<String, String> {
    const HIRES: &str = r#"
    object oShip = GetFirstVehicle();
    Number("skill before", GetCrewSkill(oShip, "engineer"));
    Number("skill of a gunner", GetCrewSkill(oShip, "gunner_top"));
    SetCrewSkill(oShip, "engineer", 10);
    SetCrewSkill(oShip, "gunner_top", 12);
    SetCrewSkill(oShip, "pilot", 5);
    SetCrewSkill(oShip, "engineer", 300);
    "#;
    const READS: &str = r#"
    object oShip = GetFirstVehicle();
    Number("skill", GetCrewSkill(oShip, "engineer"));
    Number("skill of the gunner", GetCrewSkill(oShip, "gunner_top"));
    "#;
    const FIRES: &str = r#"
    SetCrewSkill(GetFirstVehicle(), "engineer", -1);
    "#;
    let scripts = [("hires", HIRES), ("reads", READS), ("fires", FIRES)];
    let level = level(BoxWorld::new(), vehicles()?, &scripts, Vec::new())?;
    let mut fight = crate::turrets::aboard_of(Drive::in_level(level, true)?, 0, 0.0)?;
    let own = fight.drive.craft;
    let engine = InternId::of("engine");
    crate::parts::change_of(&mut fight, own, |systems| {
        part_of(systems, "engine", |part| part.integrity = 100);
    })?;
    let strength = |fight: &mut Fight| -> Result<u16, String> {
        let state = orders::craft(&mut fight.drive, own)?;
        let systems = state.systems.ok_or("no parts")?;
        let part = (systems.parts.iter()).find(|part| part.hardpoint == engine);
        part.map(|part| part.integrity).ok_or("no engine".into())
    };
    let mut notes = Notes::default();
    fight.wait(5.0);
    let alone = strength(&mut fight)?;
    notes.same("nobody repairs", alone, 100);
    fight.drive.script("hires")?;
    notes.same(
        "the skill before",
        fight.drive.said("skill before"),
        "-1".into(),
    );
    let gunner = fight.drive.said("skill of a gunner");
    notes.same("the gunner before", gunner, "0".into());
    let refused = fight.drive.log("crew_skill");
    notes.same("a seat without work", refused.len(), 1);
    let refused = fight.drive.log("SetCrewSkill:");
    notes.same("a skill that is too high", refused.len(), 1);
    fight.wait(5.0);
    fight.drive.script("reads")?;
    notes.same("the skill", fight.drive.said("skill"), "10".into());
    let gunner = fight.drive.said("skill of the gunner");
    notes.same("the skill of the gunner", gunner, "12".into());
    let repaired = strength(&mut fight)?;
    notes.same("the engineer repairs", repaired > alone + 100, true);
    let kept = goes_on_in(&mut fight.drive, Command::default())?;
    fight.drive.script("fires")?;
    fight.wait(0.1);
    let before = strength(&mut fight)?;
    fight.wait(2.0);
    notes.same("nobody repairs any more", strength(&mut fight)?, before);
    notes.same("faults", fight.drive.faults(), Vec::new());
    notes.end(&format!(
        "with a skill of 10 the engine went from {alone}‰ to {repaired}‰ in 5 s, and a loaded game is {kept}"
    ))
}

/// A script that calls every routine of the include once, with something of the right kind.
fn calls_all() -> Result<String, String> {
    let mut body =
        String::from("object oShip = GetVehicle();\nlocation lHere = GetLocation(oShip);\n");
    let routines = &kjk::catalog().routines;
    for routine in routines {
        let args = routine.params.iter().map(|param| match param.ty {
            Type::Object => "oShip",
            Type::Location => "lHere",
            Type::String => "\"shield\"",
            Type::Float => "1.0",
            _ => "1",
        });
        let args: Vec<&str> = args.collect();
        let _ = writeln!(body, "{}({});", routine.name, args.join(", "));
    }
    let level = level(BoxWorld::new(), vehicles()?, &[("all", &body)], Vec::new())?;
    let mut fight = Fight::with(Drive::in_level(level, true)?, None)?;
    let drive = &mut fight.drive;
    drive.script("all")?;
    drive.run(Command::default(), 0.5);
    let mut notes = Notes::default();
    notes.same("faults", drive.faults(), Vec::new());
    let cell = drive.universe.cell(CELL).ok_or("no cell")?;
    let calls = &cell.sim().script_report().calls;
    let missing: Vec<&str> = (routines.iter())
        .map(|routine| routine.name.as_str())
        .filter(|name| !calls.contains_key(*name))
        .collect();
    notes.same("routines that nobody called", missing, Vec::new());
    notes.end(&format!("{} routines", routines.len()))
}

/// A script inside a ship asks about that ship and sends it into space, and the scripts go on
/// there.
fn inside_and_in_space() -> Result<String, String> {
    const INSIDE: &str = r#"
    object oShip = GetVehicle();
    Thing("own ship", oShip);
    Text("own record", GetVehicleRecord(oShip));
    Number("own hull", GetVehicleHull(oShip));
    Thing("own pilot", GetVehicleDriver(oShip));
    Text("own system", GetCurrentSystem());
    Text("own place", GetCurrentPlace());
    Number("own journey", GetShipJourney(oShip));
    LaunchShip(oShip);
    "#;
    const OUTSIDE: &str = r#"
    object oShip = GetVehicle();
    Thing("ship in space", oShip);
    Text("system in space", GetCurrentSystem());
    Number("on the ground", GetIsVehicleOnGround(oShip));
    Thing("buoy", CreateSpaceObject("kjk.vehicles:object/cargo_capsule", Location(GetPosition(oShip) + Vector(0.0, 0.0, 200.0), 0.0), 60.0));
    "#;
    let library = library(&[("inside", INSIDE), ("outside", OUTSIDE)])?;
    let mut module = empty_module()?;
    module.name = "field".to_string();
    let area = Trip::area("field", ground())?.with_module(module);
    let mut trip = Trip::in_level(area.with_scripts(library))?;
    trip.drive.universe.keep_mod_events(true);
    let (ship, pilot) = (trip.ship, trip.drive.player);
    let mut notes = Notes::default();
    let guest = trip.drive.universe.cell_mut(ABOARD).ok_or("no inside")?;
    let guest = (guest.snapshot().body(crate::travel::GUEST))
        .ok_or("nobody is inside")?
        .id;
    trip.fly(Command::default(), 0.5)?;
    trip.drive.calls(ABOARD, "inside", guest)?;
    trip.fly(Command::default(), 0.1)?;
    let said = |trip: &Trip, cell: CellId, names: &[&str]| -> Vec<String> {
        names
            .iter()
            .map(|name| trip.drive.said_in(cell, name))
            .collect()
    };
    let own = said(
        &trip,
        ABOARD,
        &["own ship", "own record", "own hull", "own pilot"],
    );
    let wanted = vec![hex(ship), COURIER.into(), "1800".into(), hex(pilot)];
    notes.same("the ship around a guest", own, wanted);
    let place = said(&trip, ABOARD, &["own system", "own place", "own journey"]);
    let wanted = vec![DANTOOINE_SYSTEM.into(), DANTOOINE.into(), "0".into()];
    notes.same("where that ship is", place, wanted);
    let site = id(crate::landing::SITE);
    let launched = TravelStep::Launched(site);
    trip.until_told(15.0, launched).map_err(|why| {
        format!(
            "{why}. {:?}. The faults are {:?}",
            trip.told,
            trip.drive.faults()
        )
    })?;
    trip.until_told(15.0, TravelStep::Risen(id(DANTOOINE)))?;
    trip.fly(Command::default(), 1.0)?;

    let home = trip
        .drive
        .universe
        .entity_cell(ship)
        .ok_or("the ship is in no cell")?;
    notes.same("the ship is in another cell", home == CELL, false);
    trip.drive.calls(home, "outside", pilot)?;
    trip.fly(Command::default(), 0.1)?;
    let there = said(
        &trip,
        home,
        &["ship in space", "system in space", "on the ground"],
    );
    let wanted = vec![hex(ship), DANTOOINE_SYSTEM.into(), "0".into()];
    notes.same("a script in space", there, wanted);
    let heard = Heard::from(&mut trip.drive.universe);
    let made = heard.of(topics::SPACE_OBJECT_CREATED).len();
    notes.same("an object in space", made, 1);
    notes.same("faults", trip.drive.faults(), Vec::new());
    let head = trip.drive.universe.to_head().encode();
    notes.same("it can be saved", head.is_empty(), false);
    notes.end("a script inside a ship let it start, and scripts went on in space")
}

pub fn probes() -> Checks {
    vec![
        ("scripts read vehicles", reads()),
        ("scripts create and change vehicles", changes()),
        ("a script sends a creature to a seat", walks_to_seat()),
        ("scripts of vehicles' events", events_run()),
        ("a script hires a crew member", crew_skills()),
        ("every routine for vehicles", calls_all()),
        ("scripts in a ship and in space", inside_and_in_space()),
    ]
}
