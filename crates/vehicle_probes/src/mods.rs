//! Checks of vehicles that WASM modules of mods work on (`kjk.vehicle@1`): the podracer of
//! `samples/mods/podracer`, whose module drives it, the stealth field of `samples/mods/cloak`,
//! the patrol of `samples/mods/customs` ([`crate::customs`]), and the test guest `mechanic` (`crates/wasm_host/guests/mechanic`), whose models go wrong and
//! whose other hooks change what hits do and read what a mod can read of vehicles.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use collision::BoxWorld;
use record::{ModManifest, ModSource, RecordPatch, SolvedMod, parse_record_toml};
use session::interop_probes::{SAMPLES, Scratch};
use session::mod_hooks::ProfileMods;
use session::mod_plugins::Plugins;
use sim::hooks::ModHooks;
use sim::probe::{Checks, check};
use sim::{Command, Snapshot};
use sim_core::events::{fact, topics};
use sim_core::math::dot;
use sim_core::{CraftPos, InternId, PartInstanceId, SimId};
use sim_world::craft::{Choice, CraftBody, CraftSystems, Order, vehicle_buttons};
use sim_world::engine::EngineBuilder;
use vehicle_api::VehicleCatalog;

use crate::docks::level_of;
use crate::guns::{Fight, WHOLE};
use crate::news::Heard;
use crate::parts::change_of;
use crate::plans::{self, Space};
use crate::providers::{self, How, Rules};
use crate::{
    BIKE, CELL, COURIER, Drive, TICK_MS, TICKS_A_SECOND, ahead, goes_on_in, heading, holding,
    length,
};
use crate::{crowd, customs, display, garage, keys, salvage};
use crate::{level_on, turning};

/// The built modules that the checks need.
pub struct Modules {
    /// The module of the sample Podracer.
    pub racer: PathBuf,
    /// The module of the sample Stealth Field.
    pub cloak: PathBuf,
    /// The module of the sample Customs Patrol.
    pub customs: PathBuf,
    /// The drawing module of the sample Customs Patrol.
    pub customs_view: PathBuf,
    /// The test guest `mechanic`.
    pub mechanic: PathBuf,
    /// The test guest `crowd`, which many mods use at once.
    pub crowd: PathBuf,
    /// The test guest `spotter`, which draws.
    pub spotter: PathBuf,
}

const RACER: &str = "podracer:vehicle/racer";
const RACER_ID: &str = "podracer";
const MECHANIC: &str = "mechanic";

/// The part of the manifest of `mechanic` that is right in every check.
const HOOKS: &str = r#"tier = 1
[requires]
interfaces = ["kjk.vehicle@1", "kjk.space@1", "kjk.store@1"]
[capabilities]
wasm = true
records = true
components = true
[components.plates]
size = 4
sync = "all_peers"
[events.subscribe]
"vehicle.damaged" = {}
[wasm]
module = "mechanic.wasm"
[wasm.hooks]
kjk_handling = 0
kjk_on_event = 0
kjk_on_craft_damage = 0
"#;

const MODELS: &str = "[vehicle.handling.stalls]\n[vehicle.handling.raves]\nflies = false\n";

/// A bike for each model of `mechanic`.
const BIKES: &str = r#"
schema = 1
[[records]]
record = "mechanic:handling/stalls"
[records.fields]
model = "mechanic:stalls"

[[records]]
record = "mechanic:handling/raves"
[records.fields]
model = "mechanic:raves"

[[records]]
record = "mechanic:vehicle/stalls"
[records.fields]
name = "Stalls"
mass_kg = 300
hull = [{ at = [0.0, 0.0, 0.0], half = [1.5, 0.5, 0.4] }]
tuning = { air = "mechanic:handling/stalls" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.0, 0.0, 0.4]
channels = ["flight"]
open = true

[[records]]
record = "mechanic:vehicle/raves"
[records.fields]
name = "Raves"
mass_kg = 300
hull = [{ at = [0.0, 0.0, 0.0], half = [1.5, 0.5, 0.4] }]
tuning = { air = "mechanic:handling/raves" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.0, 0.0, 0.4]
channels = ["flight"]
open = true
"#;

/// What a profile with some mods has, as the game opens it.
pub(crate) struct Profile {
    pub hooks: Arc<ProfileMods>,
    pub catalog: VehicleCatalog,
}

pub(crate) fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|why| format!("{}: {why}", path.display()))
}

/// The mods in `roots`, which are in load order, and the records of each.
type Opened = (Vec<SolvedMod>, Vec<(String, Vec<RecordPatch>)>);

pub(crate) fn opened(roots: &[PathBuf]) -> Result<Opened, String> {
    let (mut mods, mut patches) = (Vec::new(), Vec::new());
    for root in roots {
        let source = ModSource::open(root)?;
        let manifest: ModManifest = source.manifest()?;
        let mut own: Vec<RecordPatch> = Vec::new();
        for (name, text) in record::mod_record_files_in(&source)? {
            own.extend(parse_record_toml(&text, &name)?);
        }
        patches.push((manifest.id.clone(), own));
        mods.push(SolvedMod {
            manifest,
            root: root.clone(),
            profile_index: None,
        });
    }
    Ok((mods, patches))
}

/// What kjk and `mods` add to the catalogues.
pub(crate) fn plugins(mods: &[SolvedMod]) -> Result<Plugins, String> {
    let mut engine = EngineBuilder::new();
    (vehicle_builtin::register(&mut engine).and_then(|()| space_builtin::register(&mut engine)))
        .map_err(|error| error.to_string())?;
    Plugins::of(&engine.build()).with_mods(mods, &rules::RuleBook::defaults())
}

/// The vehicles of kjk and of the mods in `roots`.
pub(crate) fn catalog(roots: &[PathBuf]) -> Result<VehicleCatalog, String> {
    let (mods, patches) = opened(roots)?;
    let models = plugins(&mods)?.vehicles;
    vehicle_builtin::catalog(&vehicle_builtin::records()?.with(&patches)?, &models)
        .map_err(|problems| record::list_problems(&problems))
}

impl Profile {
    pub fn of(roots: &[PathBuf]) -> Result<Self, String> {
        let hooks = session::mod_hooks::opened(roots, &rules::RuleBook::defaults())?;
        Ok(Self {
            hooks: Arc::new(hooks),
            catalog: catalog(roots)?,
        })
    }

    /// The player in the first seat of `vehicle`, on a flat ground without walls.
    fn riding(&self, vehicle: &str, height: f64) -> Result<Drive, String> {
        let level = level_on(BoxWorld::floor(20_000.0, 0.0, 1.0), self.catalog.clone())?;
        let mods: Arc<dyn sim::hooks::ModHooks> = Arc::clone(&self.hooks) as _;
        let drive = Drive::in_level(level.with_mods(Some(mods)), false)?;
        let mut drive = drive.parked(vehicle, [0.0, 3.0, height], false)?;
        drive.enter(0);
        drive.seated(0)?;
        Ok(drive)
    }
}

/// The sample mod `id` in a folder of its own, with its record files and its built module.
pub(crate) fn sample(scratch: &Scratch, id: &str, module: &Path) -> Result<PathBuf, String> {
    let (from, to) = (Path::new(SAMPLES).join(id), scratch.folder().join(id));
    let failed = |why: std::io::Error| why.to_string();
    std::fs::create_dir_all(to.join("records")).map_err(failed)?;
    let mut files = vec![
        (to.join("mod.toml"), from.join("mod.toml")),
        (to.join(format!("{id}.wasm")), module.to_path_buf()),
    ];
    for entry in std::fs::read_dir(from.join("records")).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        files.push((to.join("records").join(entry.file_name()), entry.path()));
    }
    for (to, file) in files {
        std::fs::write(to, read(&file)?).map_err(failed)?;
    }
    Ok(to)
}

fn racer(scratch: &Scratch, modules: &Modules) -> Result<PathBuf, String> {
    sample(scratch, RACER_ID, &modules.racer)
}

/// The mod `mechanic` with `sections` after the part of its manifest that is always the same.
fn mechanic(scratch: &Scratch, modules: &Modules, sections: &str) -> Result<PathBuf, String> {
    let bytes = read(&modules.mechanic)?;
    let files: [(&str, &[u8]); 2] = [
        ("mechanic.wasm", &bytes),
        ("records/bikes.rec.toml", BIKES.as_bytes()),
    ];
    scratch.with(MECHANIC, &format!("{HOOKS}{sections}"), &files)
}

/// The heat of the left and the right engine of the racer, and whether they are out. It is what
/// the module keeps from one tick to the next.
fn engines(craft: &CraftBody) -> [(f32, bool); 2] {
    let state = &craft.model;
    [0, 12].map(|at| {
        let heat = [state[at + 4], state[at + 5], state[at + 6], state[at + 7]];
        (f32::from_le_bytes(heat), state[at + 8] != 0)
    })
}

fn speed(drive: &mut Drive) -> Result<f32, String> {
    Ok(length(drive.body()?.body.vel))
}

/// How many calls of the mod `id` went wrong, and how many there were.
pub(crate) fn faults(drive: &mut Drive, id: &str) -> Result<(u64, u64), String> {
    let cell = (drive.universe.cell_mut(crate::CELL)).ok_or("no cell")?;
    let costs = cell.sim().mod_costs();
    let cost = costs.into_iter().find(|cost| cost.mod_id == id);
    let cost = cost.ok_or("the mod has no costs")?.cost;
    Ok((cost.faults, cost.calls))
}

/// Why the last call of an event function of the mod `id` went wrong.
pub(crate) fn last_fault(drive: &mut Drive, id: &str) -> Option<String> {
    let costs = (drive.universe.cell_mut(CELL)?).sim().mod_costs();
    let cost = costs.into_iter().find(|cost| cost.mod_id == id)?;
    cost.events.last_fault
}

/// What `kjk mod check` says after the vehicles of the samples fought for a moment, and after those
/// of a mod whose handling model works until its fuel is gone.
fn tried(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    const TOILS: &str = r#"
schema = 1
[[records]]
record = "mechanic:handling/toils"
[records.fields]
model = "mechanic:toils"
[[records]]
record = "mechanic:vehicle/toils"
[records.fields]
name = "Toils"
mass_kg = 300
hull = [{ at = [0.0, 0.0, 0.0], half = [1.5, 0.5, 0.4] }]
tuning = { air = "mechanic:handling/toils" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.0, 0.0, 0.4]
channels = ["flight"]
open = true
"#;
    let says = |root: PathBuf| {
        let roots = [root];
        let profile = Profile::of(&roots)?;
        let (_, patches) = opened(&roots)?;
        let own: Vec<String> = (patches.iter().flat_map(|(_, patches)| patches))
            .map(|patch| patch.record.to_string())
            .collect();
        let is_own = |name: &str| own.iter().any(|own| own == name);
        let catalog = Arc::new(profile.catalog);
        session::mod_trials::vehicles_tried(&profile.hooks, &catalog, is_own)
    };
    let mut good = says(racer(scratch, modules)?)?;
    good.extend(says(sample(scratch, "cloak", &modules.cloak)?)?);
    good.extend(says(sample(scratch, "customs", &modules.customs)?)?);
    let toils = mechanic(
        scratch,
        modules,
        &format!("{MODELS}[vehicle.handling.toils]\n"),
    )?;
    std::fs::write(toils.join("records/toils.rec.toml"), TOILS).map_err(|why| why.to_string())?;
    let bad = says(toils)?;
    let is_named = |text: &String| text.contains("kjk_handling") && text.starts_with(MECHANIC);
    Ok((
        good.is_empty() && bad.len() == 1 && bad.iter().all(is_named),
        format!("The samples: {good:?}. The mod that uses all of its fuel: {bad:?}"),
    ))
}

/// The racer floats, speeds up, turns with one engine, brakes, and its engines get hot.
fn drives(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let profile = Profile::of(&[racer(scratch, modules)?])?;
    let mut drive = profile.riding(RACER, 1.4)?;
    let full = ahead(1.0);
    drive.run(Command::default(), 2.0);
    let height = drive.body()?.body.pos.metres_f32()[2];
    drive.run(full, 9.0);
    let fast = speed(&mut drive)?;
    let from = heading(&drive.body()?.body);
    drive.run(turning(full, [0.0, 1.0, 0.0]), 1.0);
    let body = drive.body()?.body;
    let turned = heading(&body) - from;
    let (top, left) = (
        body.rot.turn_f32([0.0, 0.0, 1.0]),
        body.rot.turn_f32([0.0, 1.0, 0.0]),
    );
    // The top of a racer that leans to the left points to the left of straight up.
    let flat = [left[0], left[1], 0.0];
    let leans = dot(top, flat).asin().to_degrees();
    drive.run(holding(full, vehicle_buttons::BRAKE), 6.0);
    let braked = speed(&mut drive)?;
    let boost = holding(full, vehicle_buttons::BOOST);
    drive.run(boost, 8.0);
    let (boosted, warm) = (speed(&mut drive)?, engines(&drive.body()?));
    drive.run(boost, 3.0);
    let (lamed, hot) = (speed(&mut drive)?, engines(&drive.body()?));
    drive.run(full, 12.0);
    let (again, cold) = (speed(&mut drive)?, engines(&drive.body()?));
    let (faults, calls) = faults(&mut drive, RACER_ID)?;
    let is_right = (height - 1.4).abs() < 0.05
        && (fast - 160.0).abs() < 2.0
        && (40.0..80.0).contains(&turned)
        && (8.0..18.0).contains(&leans)
        && braked < 1.0
        && (boosted - 215.0).abs() < 4.0
        && warm.iter().all(|(heat, is_out)| *heat > 0.6 && !is_out)
        && hot.iter().all(|(_, is_out)| *is_out)
        && lamed < boosted - 10.0
        && cold.iter().all(|(_, is_out)| !is_out)
        && (again - 160.0).abs() < 4.0
        && (faults, calls) == (0, drive.tick);
    Ok((
        is_right,
        format!(
            "it floats {height:.2} m high, goes {fast:.1} m/s, turns {turned:.1} degrees in a second and leans {leans:.1} degrees, stops with the brakes, and goes {boosted:.1} m/s with the boost. After 11 seconds of boost both engines are out and it goes {lamed:.1} m/s. When they are cold it goes {again:.1} m/s again. The module was called {calls} times in {} ticks",
            drive.tick
        ),
    ))
}

/// A loaded game and a player who predicts the racer do the same as the game itself.
fn repeats(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let profile = Profile::of(&[racer(scratch, modules)?])?;
    let mut drive = profile.riding(RACER, 1.4)?;
    let boost = holding(ahead(1.0), vehicle_buttons::BOOST);
    let said = goes_on_in(&mut drive, turning(boost, [0.0, 0.3, 0.0]))?;
    let heat = engines(&drive.body()?);
    let (_, hash) = drive.hashes.last().ok_or("there is no hash")?;
    // The right engine is the outer one, so it gets hot faster.
    Ok((
        heat[1].0 > heat[0].0 && heat[0].0 > 0.1,
        format!(
            "{said}, with {:.3} and {:.3} of the heat in the engines and the hash {hash}",
            heat[0].0, heat[1].0
        ),
    ))
}

/// A module that goes wrong leaves its vehicle to the gravity, and one that asks for too much
/// gets what the rules allow.
fn goes_wrong(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let profile = Profile::of(&[mechanic(scratch, modules, MODELS)?])?;
    let mut drive = profile.riding("mechanic:vehicle/stalls", 1.0)?;
    let craft = drive.craft;
    let cell = drive.universe.cell_mut(CELL).ok_or("no cell")?;
    cell.sim_mut().change_craft(craft, |craft| {
        if let Some(craft) = &mut craft.body {
            craft.body.pos =
                CraftPos::from_metres([0.0, 3.0, 30.0]).unwrap_or_else(CraftPos::default);
        }
    });
    drive.run(Command::default(), 1.0);
    let floats = drive.body()?;
    drive.run(ahead(1.0), 1.0);
    let falls = drive.body()?;
    let (faults, calls) = faults(&mut drive, MECHANIC)?;
    drive.run(Command::default(), 1.0);
    let caught = drive.body()?;
    let heights = [&floats, &falls, &caught].map(|craft| craft.body.pos.metres_f32()[2]);
    // The number of good calls is what the module keeps. The failed ones changed nothing.
    let counted = [&floats, &falls, &caught].map(|craft| craft.model[0]);
    let ticks = TICKS_A_SECOND as u8;
    let fell = heights[0] - heights[1];

    let mut wild = profile.riding("mechanic:vehicle/raves", 1.0)?;
    wild.run(ahead(1.0), 3.0);
    let body = wild.body()?.body;
    let (speed, spin) = (length(body.vel), length(body.spin).to_degrees());
    let is_finite = body.pos.metres_f32().iter().all(|part| part.is_finite());
    let is_right = heights[0] > 29.9
        && (5.0..15.0).contains(&fell)
        && faults == TICKS_A_SECOND
        && calls == drive.tick - TICKS_A_SECOND
        && counted[0] == counted[1]
        && counted[2] == counted[1].wrapping_add(ticks)
        && is_finite
        && speed <= rules::vehicles::limits::HOVER_M_S + 0.1
        && spin <= rules::vehicles::limits::SPIN_DEG_S + 1.0;
    Ok((
        is_right,
        format!(
            "the vehicle fell {fell:.1} m in the second in which {faults} calls went wrong, and then its module caught it. The other one asked for far too much and got {speed:.1} m/s and {spin:.0} degrees per second"
        ),
    ))
}

/// The hook for hits works in its guest, and its component is a part of what other players get.
fn hurts(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let profile = Profile::of(&[mechanic(scratch, modules, MODELS)?])?;
    let level = level_of("void", BoxWorld::new(), &Arc::new(profile.catalog));
    let level = level.with_mods(Some(profile.hooks));
    let mut fight = Fight::with(Drive::in_level(level, true)?, WHOLE)?;
    let other = fight.target(COURIER, [300.0, 0.0, 0.0], 180.0, [0.0; 3])?;
    fight.drive.universe.keep_mod_events(true);
    let before = fight.hull(other)?;
    fight.fire(500)?;
    fight.wait(0.6);
    let lost = before - fight.hull(other)?;
    let heard = fight.drive.universe.take_mod_events();
    let points: Vec<i64> = (heard.iter())
        .filter(|event| event.topic == topics::VEHICLE_DAMAGED)
        .filter_map(|event| fact(&event.payload, "hull")?.parse().ok())
        .collect();
    let snapshot = fight.drive.snapshot()?;
    let joined = Snapshot::join(&snapshot.split()).map_err(|why| why.to_string())?;
    let is_whole = joined.hash() == snapshot.hash() && joined.crafts == snapshot.crafts;
    let (faults, _) = faults(&mut fight.drive, MECHANIC)?;
    let full: Vec<i64> = points
        .iter()
        .copied()
        .filter(|points| *points == 50)
        .collect();
    let half: Vec<i64> = points
        .iter()
        .copied()
        .filter(|points| *points == 24)
        .collect();
    // The first volley comes before the vehicle has the component. Then the module leaves two
    // volleys as they are, halves two and cancels two. All later calls go wrong, so those hits
    // do what the rules of kjk say.
    let is_right = points.len() > 6
        && points[..5] == [50, 50, 50, 24, 24]
        && points[5..].iter().all(|points| *points == 50)
        && half.len() == 2
        && points.iter().sum::<i64>() == i64::from(lost)
        && faults > 0
        && is_whole;
    Ok((
        is_right,
        format!(
            "the hits took {points:?}, {} whole ones and {} half ones, {faults} calls went wrong, and the state for other players has the component: {is_whole}",
            full.len(),
            half.len()
        ),
    ))
}

/// Mods with wrong handling models are refused, and the text names what is wrong.
fn refused(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let model = |keys: &str| format!("[vehicle.handling.stalls.keys]\n{keys}\n");
    let cases: [(String, &str); 9] = [
        (String::new(), "[vehicle.handling.<name>]"),
        ("[vehicle.handling.Stalls]\n".into(), "Stalls"),
        (
            "[vehicle.handling.stalls]\nfloats = true\n".into(),
            "floats",
        ),
        (model("weight = { least = 1 }"), "`least` and `most`"),
        (
            model("weight = { least = 3, most = 1, summary = \"x\" }"),
            "more than",
        ),
        (
            model("weight = { least = 0, most = 1, default = 2, summary = \"x\" }"),
            "not from 0 to 1",
        ),
        (model("weight = { least = 0, most = 1 }"), "`summary`"),
        // The records of the mod leave out a number that they need.
        (
            model("weight = { least = 0, most = 1, summary = \"x\" }"),
            "weight",
        ),
        // No model has the name that a record gives.
        ("[vehicle.handling.stalls]\n".into(), "mechanic:raves"),
    ];
    let mut said = Vec::new();
    for (sections, word) in &cases {
        let root = mechanic(scratch, modules, sections)?;
        let why = match catalog(&[root]) {
            Ok(_) => return Err(format!("{sections:?} was not refused")),
            Err(why) => why,
        };
        if !why.contains(word) {
            return Err(format!("{sections:?} is refused without {word:?}: {why}"));
        }
        said.push(why);
    }
    // A hook that is missing.
    let bytes = read(&modules.mechanic)?;
    let manifest = format!("{}{MODELS}", HOOKS.replace("kjk_handling = 0\n", ""));
    let root = scratch.with(MECHANIC, &manifest, &[("mechanic.wasm", &bytes)])?;
    let hookless = catalog(&[root]).err().ok_or("a mod without its hook")?;
    // A module without the capability.
    let manifest = format!("{}{MODELS}", HOOKS.replace("\"kjk.vehicle@1\", ", ""));
    let root = scratch.with(MECHANIC, &manifest, &[("mechanic.wasm", &bytes)])?;
    let silent = catalog(&[root])
        .err()
        .ok_or("a mod without its capability")?;
    Ok((
        hookless.contains("kjk_handling") && silent.contains("kjk.vehicle@1"),
        format!(
            "{} wrong mods, for example: {} | {hookless} | {silent}",
            cases.len() + 2,
            said[7]
        ),
    ))
}

/// The parts of the ship `craft` as the game has them, and how far others find it.
fn field_of(fight: &mut Fight, craft: SimId) -> Result<(f32, CraftSystems), String> {
    let systems = fight.systems(craft)?;
    let rules = sim::part_rules(&rules::RuleBook::defaults());
    let catalog = fight.drive.level.vehicles();
    let vehicle = catalog.vehicle(InternId::of(COURIER)).ok_or("no courier")?;
    let supply = catalog.supply(&systems, &rules);
    let senses = catalog.senses(vehicle, Some((&systems, &supply)), &rules);
    Ok((senses.signature, systems))
}

/// The stealth field hides a ship and takes its shields. A hit makes it flicker. When it ends,
/// the ship is as before.
fn hides(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let (mut fight, other) = shadowed(scratch, modules)?;
    let catalog = Arc::clone(fight.drive.level.vehicles());
    let (before, plain) = field_of(&mut fight, other)?;
    // Nobody sits in the ship, so the check uses the part as its key would.
    let field = InternId::of("cloak:part/stealth_field");
    let active = (catalog.part(field).and_then(|part| part.active)).ok_or("no effect")?;
    let whole = active.duration_ms + active.cooldown_ms;
    let tick_ms = TICK_MS as u16;
    change_of(&mut fight, other, |systems| {
        for part in systems.parts.iter_mut().filter(|part| part.part == field) {
            part.wait_ms = whole + tick_ms;
        }
    })?;
    fight.wait(1.0);
    let (hidden, up) = field_of(&mut fight, other)?;
    fight.fire(20)?;
    fight.wait(1.0);
    let (flickers, _) = field_of(&mut fight, other)?;
    fight.wait(4.0);
    let (again, _) = field_of(&mut fight, other)?;
    // A loaded game goes on with the field.
    let said = goes_on_in(&mut fight.drive, Command::default())?;
    fight.wait(20.0);
    let (after, down) = field_of(&mut fight, other)?;
    let (faults, _) = faults(&mut fight.drive, "cloak")?;
    let near = |a: f32, b: f32| (a - b).abs() < 0.001;
    let is_right = near(before, 1.0)
        && plain.shields[..2] == [300, 300]
        && near(hidden, 0.05)
        && up.shields == [0; 4]
        && near(flickers, 0.6)
        && near(again, 0.05)
        && near(after, 1.0)
        && down.effects.is_empty()
        && down.shields[0] > 200
        && faults == 0;
    Ok((
        is_right,
        format!(
            "the signature goes from {before:.2} to {hidden:.2}, and the shields from {:?} to {:?}. After a hit it is {flickers:.2} for a while and then {again:.2} again. When the field is down it is {after:.2}, and the shields have {:?} points. A loaded game is {said}",
            &plain.shields[..2],
            &up.shields[..2],
            &down.shields[..2]
        ),
    ))
}

/// A player's courier in space, and in front of it a ship with the parts of the sample Stealth
/// Field.
fn shadowed(scratch: &Scratch, modules: &Modules) -> Result<(Fight, SimId), String> {
    let root = sample(scratch, "cloak", &modules.cloak)?;
    let profile = Profile::of(&[root])?;
    let level = level_of("void", BoxWorld::new(), &Arc::new(profile.catalog));
    let level = level.with_mods(Some(profile.hooks));
    let mut fight = Fight::with(Drive::in_level(level, true)?, WHOLE)?;
    // The other ship is in front of the player's guns, and its nose points at the player.
    let other = fight.target(COURIER, [300.0, 0.0, 0.0], 180.0, [0.0; 3])?;
    let shadow = InternId::of("cloak:loadout/courier_shadow");
    let catalog = Arc::clone(fight.drive.level.vehicles());
    let (vehicle, parts) = catalog
        .named(shadow)
        .ok_or("the ship of the mod is missing")?;
    let mut number = 100;
    change_of(&mut fight, other, |systems| {
        let fits = catalog.refit(vehicle, systems, parts, || {
            number += 1;
            PartInstanceId(number)
        });
        debug_assert!(fits.is_ok(), "{fits:?}");
        for part in &mut systems.parts {
            part.on = true;
        }
        systems.shields = [300, 300, 0, 0];
    })?;
    fight.wait(0.5);
    Ok((fight, other))
}

/// The manifest and the ship of a mod whose module is `mechanic` and whose parts have a function.
const FITTED: &str = r#"tier = 1
[requires]
interfaces = ["kjk.vehicle@1", "kjk.space@1", "kjk.store@1"]
[capabilities]
wasm = true
records = true
components = true
[components.looks]
size = 32
sync = "authority_only"
[vehicle.parts.looks]
every_ms = 80
[vehicle.parts.breaks]
[wasm]
module = "mechanic.wasm"
[wasm.hooks]
kjk_part_tick = 0
"#;

const PARTS: &str = r#"
schema = 1
[[records]]
record = "mechanic:part/looks"
[records.fields]
name = "Looks"
kind = "utility"
hook = "mechanic:looks"

[[records]]
record = "mechanic:part/breaks"
[records.fields]
name = "Breaks"
kind = "utility"
hook = "mechanic:breaks"
"#;

/// A module reads everything about its ship, and a function that goes wrong changes nothing.
fn looks(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let bytes = read(&modules.mechanic)?;
    let files: [(&str, &[u8]); 2] = [
        ("mechanic.wasm", &bytes),
        ("records/parts.rec.toml", PARTS.as_bytes()),
    ];
    let mut said = Vec::new();
    let mut is_right = true;
    for part in ["looks", "breaks"] {
        let root = scratch.with(MECHANIC, FITTED, &files)?;
        let profile = Profile::of(&[root])?;
        let level = level_of("void", BoxWorld::new(), &Arc::new(profile.catalog));
        let level = level.with_mods(Some(profile.hooks));
        let mut fight = Fight::with(Drive::in_level(level, true)?, WHOLE)?;
        fight.target(COURIER, [900.0, 0.0, 0.0], 0.0, [0.0; 3])?;
        fight.target(COURIER, [0.0, 5_000.0, 0.0], 0.0, [0.0; 3])?;
        let own = fight.drive.craft;
        let name = format!("mechanic:part/{part}");
        let id = InternId::of(&name);
        fit(&mut fight, "utility_1", &name)?;
        fight.drive.universe.keep_mod_events(true);
        let mass = |fight: &mut Fight| -> Result<f32, String> {
            let stats = fight.drive.state()?.stats;
            Ok(stats.ok_or("the ship has no numbers")?.mass_kg)
        };
        fight.wait(0.1);
        let before = mass(&mut fight)?;
        fight.wait(6.0);
        let after = mass(&mut fight)?;
        let (faults, calls) = faults(&mut fight.drive, MECHANIC)?;
        let systems = fight.systems(own)?;
        if part == "breaks" {
            is_right &= faults > 25 && systems.effects.is_empty() && before == after;
            said.push(format!(
                "a function that goes wrong {faults} times leaves the ship at {after:.0} kg"
            ));
            continue;
        }
        let events = fight.drive.universe.take_mod_events();
        let refused = events
            .iter()
            .filter(|event| event.topic == topics::CHANGE_REFUSED);
        let refused = refused.count() as u64;
        let cell = fight.drive.universe.cell_mut(CELL).ok_or("no cell")?;
        let tables = cell.sim().mod_components();
        let row = tables.get(0, own).ok_or("the module kept nothing")?;
        let numbers: Vec<u32> = (row.as_chunks::<4>().0.iter())
            .map(|four| u32::from_le_bytes(*four))
            .collect();
        let fitted = systems.parts.iter().position(|own| own.part == id);
        let fitted = fitted.ok_or("the part is gone")?;
        let expected = [
            1,
            3,
            systems.parts.len() as u32,
            fitted as u32,
            2,
            1,
            systems.hull as u32,
        ];
        is_right &= numbers[..7] == expected && faults == 0 && refused == calls;
        said.push(format!(
            "the module found {numbers:?} in {calls} calls, and {refused} changes of a ship that is not there were refused"
        ));
    }
    Ok((is_right, said.join(". And ")))
}

/// Mods with wrong part functions are refused, and the text names what is wrong.
fn wrong_parts(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let bytes = read(&modules.mechanic)?;
    let cases = [
        (
            "[vehicle.parts.breaks]\n",
            "[vehicle.parts.fails]\n",
            "mechanic:breaks",
        ),
        ("every_ms = 80", "every_ms = 2", "from 8 to 60000"),
        ("every_ms = 80", "often = 80", "often"),
        (
            "kjk_part_tick = 0\n",
            "kjk_on_craft_damage = 0\n",
            "kjk_part_tick",
        ),
        (
            "[vehicle.parts.looks]\nevery_ms = 80\n[vehicle.parts.breaks]\n",
            "",
            "[vehicle.parts.<name>]",
        ),
    ];
    let mut said = Vec::new();
    for (old, new, word) in cases {
        let manifest = FITTED.replace(old, new);
        let files: [(&str, &[u8]); 2] = [
            ("mechanic.wasm", &bytes),
            ("records/parts.rec.toml", PARTS.as_bytes()),
        ];
        let root = scratch.with(MECHANIC, &manifest, &files)?;
        let why = match catalog(&[root]) {
            Ok(_) => return Err(format!("{new:?} was not refused")),
            Err(why) => why,
        };
        if !why.contains(word) {
            return Err(format!("{new:?} is refused without {word:?}: {why}"));
        }
        said.push(why);
    }
    Ok((true, said.join(" | ")))
}

/// A part whose function creates a ship and gives it orders.
const CLERK: &str = r#"
[[records]]
record = "mechanic:part/clerk"
[records.fields]
name = "Clerk"
kind = "utility"
hook = "mechanic:clerk"
"#;

/// The part `part` in a hardpoint of the player's ship.
fn fit(fight: &mut Fight, hardpoint: &str, part: &str) -> Result<(), String> {
    let own = fight.drive.craft;
    let (slot, id) = (InternId::of(hardpoint), InternId::of(part));
    change_of(fight, own, |systems| {
        for fitted in systems.parts.iter_mut().filter(|own| own.hardpoint == slot) {
            fitted.part = id;
            fitted.on = true;
        }
    })
}

/// The commands of mods that a list of events shows: new ships, and what was refused.
fn answers(heard: &Heard) -> Vec<String> {
    let facts = ["key", "vehicle", "request", "reason"];
    heard.list(&["vehicle.created", "change.refused"], &facts)
}

/// A module creates a ship, changes it, gives it orders and takes it away.
fn orders(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let bytes = read(&modules.mechanic)?;
    let records = format!("{PARTS}{CLERK}");
    let files: [(&str, &[u8]); 2] = [
        ("mechanic.wasm", &bytes),
        ("records/parts.rec.toml", records.as_bytes()),
    ];
    let hooks = "[vehicle.parts.breaks]\n[vehicle.parts.clerk]\nevery_ms = 400\n";
    let manifest = FITTED.replace("[vehicle.parts.breaks]\n", hooks);
    let profile = Profile::of(&[scratch.with(MECHANIC, &manifest, &files)?])?;
    let level = level_of("void", BoxWorld::new(), &Arc::new(profile.catalog));
    let level = level.with_mods(Some(profile.hooks));
    let mut fight = Fight::with(Drive::in_level(level, true)?, WHOLE)?;
    fit(&mut fight, "utility_1", "mechanic:part/clerk")?;
    fight.drive.universe.keep_mod_events(true);
    let own = fight.drive.craft;
    let kept = |fight: &mut Fight| -> Result<[u32; 4], String> {
        let cell = fight.drive.universe.cell_mut(CELL).ok_or("no cell")?;
        let row = cell.sim().mod_components().get(0, own);
        let row = row.map(<[u8]>::to_vec).unwrap_or_else(|| vec![0; 32]);
        Ok(std::array::from_fn(|nth| {
            u32::from_le_bytes(std::array::from_fn(|byte| row[4 * nth + byte]))
        }))
    };
    let mut wrong = Vec::new();
    let mut said = Vec::new();
    let mut capsule = None;
    for step in 1..=6 {
        let mut left = TICKS_A_SECOND;
        while kept(&mut fight)?[0] < step {
            left = (left.checked_sub(1)).ok_or(format!("step {step} never came"))?;
            fight.wait(TICK_MS as f32 / 1_000.0);
        }
        // What the function asked for has happened, and the mods have heard of it.
        fight.wait(0.05);
        let heard = Heard::from(&mut fight.drive.universe);
        said.extend(answers(&heard));
        said.extend(heard.list(&["space.object."], &["mod", "key", "object"]));
        if step == 4 {
            capsule = heard.of(topics::SPACE_OBJECT_CREATED)[..]
                .first()
                .and_then(|event| event.actors[0]);
            let state = capsule.and_then(|id| fight.drive.universe.craft(id));
            let body = state.and_then(|state| state.body).map(|craft| craft.body);
            if body.is_none_or(|body| body.vel != [2.0, 0.0, 0.0]) {
                wrong.push(format!("the capsule is wrong: {body:?}"));
            }
        }
        let new = SimId(kept(&mut fight)?[1]);
        let ship = match step {
            1 => heard.of(topics::VEHICLE_CREATED)[..]
                .first()
                .and_then(|event| event.actors[0]),
            _ => Some(new),
        };
        let ship = ship.ok_or("there is no new ship")?;
        let Some(state) = fight.drive.universe.craft(ship) else {
            if step != 6 {
                wrong.push(format!("the ship is gone after step {step}"));
            }
            continue;
        };
        let pilot = state.pilot;
        let systems = state.systems.ok_or("the ship has no parts")?;
        let part = |name: &str| {
            let id = InternId::of(name);
            systems.parts.iter().find(|part| part.hardpoint == id)
        };
        let place = CraftPos::from_metres([100.0, 200.0, 300.0]).unwrap_or_else(CraftPos::default);
        let is_right = match step {
            1 => pilot.is_some_and(|pilot| {
                pilot.skill == InternId::of("kjk.vehicles:pilot/raider") && pilot.faction == 3
            }),
            2 => {
                let engine = part("engine_left").map(|part| part.integrity);
                let cloak = part("utility_2").map(|part| part.part);
                systems.hull == 1_700
                    && engine == Some(500)
                    && part("gun_left").is_some_and(|part| !part.on)
                    && cloak == Some(InternId::of("kjk.vehicles:part/sensor_cloak"))
            }
            3 => pilot.is_some_and(|pilot| pilot.order == Order::Hold(place)),
            4 | 5 => pilot.is_none(),
            _ => false,
        };
        if !is_right {
            wrong.push(format!("the ship is wrong after step {step}: {pilot:?}"));
        }
    }
    if capsule.is_none_or(|id| fight.drive.universe.craft(id).is_some()) {
        wrong.push("the capsule is still there".to_string());
    }
    let row = kept(&mut fight)?;
    let (faults, _) = faults(&mut fight.drive, MECHANIC)?;
    let wanted = [
        "vehicle.created 42 courier",
        "space.object.created mechanic 43 cargo_capsule",
        "change.refused crew_skill seat",
        "change.refused gunner seat",
        "change.refused dock range",
        "change.refused undock not_now",
        "change.refused unseat room",
        "change.refused seat not_now",
        "change.refused travel not_now",
    ];
    // Journeys belong to the universe, which comes after the cells.
    said.sort();
    let mut wanted = wanted.map(String::from).to_vec();
    wanted.sort();
    Ok((
        wrong.is_empty() && said == wanted && row[2..] == [23, 0] && faults == 0,
        format!(
            "the host took {} requests and {} wrong ones. {}. {}",
            row[2],
            row[3],
            said.join(", "),
            wrong.join(", ")
        ),
    ))
}

/// A mod with a script for an escort: a ship comes when a player takes a seat.
const ESCORT: &str = r#"tier = 2
[requires]
interfaces = ["kjk.interop@1", "kjk.vehicle@1", "kjk.space@1"]
[capabilities]
kv = true
scripts = true
[kv]
max_bytes = 4096
max_keys = 64
all_peers_max_bytes = 512
[scripts]
entry = "main.rhai"
topics = ["vehicle.*", "space.object.*"]
"#;

const ESCORT_SCRIPT: &str = r#"
const SHIP = "kjk.vehicles:vehicle/courier";
const PILOT = "kjk.vehicles:pilot/regular";
const CAPSULE = "kjk.vehicles:object/cargo_capsule";

// How many of these calls the engine refuses at once.
fn wrong(own) {
    let failed = 0;
    try { create_craft(#{ vehicle: SHIP, near: own, colour: 1 }); } catch { failed += 1; }
    try { create_craft(#{ vehicle: SHIP }); } catch { failed += 1; }
    try { create_craft(#{ vehicle: SHIP, near: own, pilot: PILOT }); } catch { failed += 1; }
    try { create_craft(#{ vehicle: SHIP, near: own, x: 30000.0 }); } catch { failed += 1; }
    try { order_craft(own, "dance"); } catch { failed += 1; }
    try { order_craft(own, "go"); } catch { failed += 1; }
    try { send_craft(own, "go", [[1, 2]]); } catch { failed += 1; }
    try { set_craft_part(own, "engine_left", 2000); } catch { failed += 1; }
    try { set_craft_pilot(own, PILOT, "pirates"); } catch { failed += 1; }
    try { set_crew_skill(own, "pilot", 256); } catch { failed += 1; }
    try { start_travel(own, "jump"); } catch { failed += 1; }
    try { start_travel(own, "swim"); } catch { failed += 1; }
    try { create_object(#{ object: CAPSULE }); } catch { failed += 1; }
    try { create_object(#{ object: CAPSULE, near: own, vehicle: SHIP }); } catch { failed += 1; }
    try { create_object(#{ object: CAPSULE, near: own, vel_z: 3001 }); } catch { failed += 1; }
    failed
}

fn on_event(ctx) {
    let own = ctx.actors[0];
    switch ctx.topic {
        "vehicle.entered" => {
            create_craft(#{
                vehicle: SHIP, near: own, key: 5, pilot: PILOT, faction: "party",
                turn_deg: 90, x: 300, y: 0, z: 50.5,
            });
            dock_craft(own);
            undock_craft(own);
            start_travel(own, "cruise");
            start_travel(own, "cruise", "kjk.space:body/dantooine");
            unseat_character(ctx.actors[1]);
            set_crew_skill(own, "pilot", 9);
            set_craft_gunner(own, "pilot", "kjk.vehicles:gunner/veteran");
            create_object(#{
                object: CAPSULE, near: own, key: 6, y: -200, vel_x: 2, vel_z: 0.5,
                turn_deg: 45, stays_ms: 60000,
            });
            emit_event("escort.wrong", `count=${wrong(own)}`);
        }
        "vehicle.created" => {
            if ctx.data["key"] != "5" { return; }
            kv_set("near", ctx.actors[1]);
            change_craft_hull(own, -100);
            set_craft_part(own, "engine_right", 900);
            switch_craft_part(own, "gun_left", false);
            refit_craft_part(own, "utility_2", "kjk.vehicles:part/sensor_cloak");
            refit_craft_part(own, "utility_1", "");
            let ship = read_craft(own);
            order_craft(own, "free");
            order_craft(own, "follow", ctx.actors[1]);
            send_craft(own, "go", [[ship.x + 400, ship.y, ship.z]]);
        }
        "space.object.created" => {
            let thing = read_craft(own);
            emit_event("escort.capsule", `object=${thing.vehicle}
key=${ctx.data["key"]}
what=${thing.is_object}
speed=${thing.vel_x + thing.vel_z}`);
            remove_craft(own);
        }
        "vehicle.arrived" => {
            let ship = read_craft(own);
            let fitted = read_craft_parts(own);
            emit_event("escort.there", `hull=${ship.hull}
parts=${fitted.len()}
pilot=${ship.is_steered}`);
            set_craft_pilot(own, "", 0);
            seat_character(kv_get("near"), own, "pilot");
            remove_craft(own);
        }
    }
}
"#;

/// A script does the same with its own functions.
fn escorts(scratch: &Scratch, _: &Modules) -> Result<(bool, String), String> {
    let script: [(&str, &[u8]); 1] = [("main.rhai", ESCORT_SCRIPT.as_bytes())];
    let profile = Profile::of(&[scratch.with("escort", ESCORT, &script)?])?;
    let may = ESCORT.replace("kv = true", "kv = true\nremove_vehicles = true");
    let may = Profile::of(&[scratch.with("escort_may", &may, &script)?])?;
    let removers =
        [&profile, &may].map(|own| ModHooks::hooks(own.hooks.as_ref()).vehicle_removers.len());
    if removers != [0, 1] {
        return Err(format!(
            "{removers:?} mods may remove the vehicles of others"
        ));
    }
    let level = level_of("void", BoxWorld::new(), &Arc::new(profile.catalog));
    let level = level.with_mods(Some(profile.hooks));
    // The script hears of the player's ship in the tick in which the player gets in.
    let mut drive = Drive::in_level(level, true)?;
    drive.universe.keep_mod_events(true);
    let mut fight = Fight::with(drive, WHOLE)?;
    fight.wait(0.1);
    let heard = Heard::from(&mut fight.drive.universe);
    let mut said = answers(&heard);
    let wrong = heard.list(&["escort.wrong"], &["count"]);
    let capsule = heard.list(&["escort.capsule"], &["object", "key", "what", "speed"]);
    let left = fight.drive.snapshot()?.crafts;
    let left = left.iter().filter(|(_, craft)| craft.object.is_some());
    let left = left.count();
    let created = heard.of(topics::VEHICLE_CREATED);
    let ship = created.first().and_then(|event| event.actors[0]);
    let ship = ship.ok_or_else(|| {
        let costs = faults(&mut fight.drive, "escort");
        format!("no escort came: {said:?}, {costs:?}")
    })?;
    let state = (fight.drive.universe.craft(ship)).ok_or("the escort is gone")?;
    let (pilot, systems) = (
        state.pilot.ok_or("no pilot")?,
        state.systems.ok_or("no parts")?,
    );
    let is_right = systems.hull == 1_700
        && pilot.party
        && matches!(pilot.order, Order::Go(_))
        && systems
            .parts
            .iter()
            .all(|part| part.hardpoint != InternId::of("utility_1"))
        && systems
            .parts
            .iter()
            .any(|part| part.hardpoint == InternId::of("utility_2"));
    let mut there = Vec::new();
    for _ in 0..60 {
        fight.wait(1.0);
        let heard = Heard::from(&mut fight.drive.universe);
        there.extend(heard.list(&["escort.there"], &["hull", "parts", "pilot"]));
        said.extend(answers(&heard));
        if !there.is_empty() {
            break;
        }
    }
    let gone = fight.drive.universe.craft(ship).is_none();
    let (faults, calls) = faults(&mut fight.drive, "escort")?;
    said.sort();
    let mut wanted = [
        "vehicle.created 5 courier",
        "change.refused crew_skill seat",
        "change.refused gunner seat",
        "change.refused dock range",
        "change.refused undock not_now",
        "change.refused unseat room",
        "change.refused travel not_now",
        "change.refused travel not_now",
        // It is the player's ship, and only a character can take a seat.
        "change.refused seat actor",
    ]
    .map(String::from)
    .to_vec();
    wanted.sort();
    let parts = systems.parts.len();
    Ok((
        is_right
            && said == wanted
            && wrong == ["escort.wrong 15"]
            && capsule == ["escort.capsule cargo_capsule 6 true 2.5"]
            && left == 0
            && there == [format!("escort.there 1700 {parts} true")]
            && gone
            && faults == 0,
        format!(
            "{}, {}. {}. {}. The escort is gone afterwards: {gone}, and {left} objects are left. {faults} of {calls} calls went wrong",
            wrong.join(", "),
            capsule.join(", "),
            said.join(", "),
            there.join(", ")
        ),
    ))
}

/// The manifest of a mod whose module is `mechanic` and thinks for AI pilots, gunners and missiles.
const THINKS: &str = r#"tier = 1
[requires]
interfaces = ["kjk.vehicle@1", "kjk.space@1", "kjk.store@1"]
[capabilities]
wasm = true
records = true
[vehicle]
choices = ["careful", "raves"]
gunners = ["raves", "weakest"]
guides = ["climb", "raves"]
[vehicle.planners.hunter]
every_ms = 80
[vehicle.planners.raves]
[wasm]
module = "mechanic.wasm"
[wasm.hooks]
kjk_pilot_plan = 0
kjk_pilot_decide = 0
kjk_turret_choose = 0
kjk_missile_guide = 0
"#;

/// The records of that mod. Without `raves` each function is the one that works.
fn thoughts(raves: bool) -> String {
    let pilot = |name: &str, more: &str| {
        let numbers = crate::plans::FIGHTER;
        format!(
            "[[records]]\nrecord = \"mechanic:pilot/{name}\"\n[records.fields]{numbers}{more}\n"
        )
    };
    let of = |usual: &'static str| if raves { "raves" } else { usual };
    [
        "schema = 1\n".to_string(),
        pilot("led", &format!("planner = \"mechanic:{}\"", of("hunter"))),
        pilot("timid", &format!("choices = \"mechanic:{}\"", of("careful"))),
        pilot("plain", ""),
        format!(
            "[[records]]\nrecord = \"kjk.vehicles:gunner/regular\"\n[records.fields]\npolicy = \"mechanic:{}\"\n",
            of("weakest")
        ),
        format!(
            "[[records]]\nrecord = \"kjk.vehicles:guidance/seeker\"\n[records.fields]\nguide = \"mechanic:{}\"\n",
            of("climb")
        ),
    ]
    .concat()
}

/// Open space with the vehicles and the module of that mod.
fn thinking(scratch: &Scratch, modules: &Modules, raves: bool) -> Result<Space, String> {
    let bytes = read(&modules.mechanic)?;
    let records = thoughts(raves);
    let files: [(&str, &[u8]); 2] = [
        ("mechanic.wasm", &bytes),
        ("records/pilots.rec.toml", records.as_bytes()),
    ];
    let profile = Profile::of(&[scratch.with(MECHANIC, THINKS, &files)?])?;
    Ok(Space {
        id: MECHANIC,
        catalog: Arc::new(profile.catalog),
        mods: profile.hooks,
    })
}

/// A planner in a module reads what the sensors of its ship found, and its pilot attacks the
/// enemy that it picks. The planner that goes wrong leaves its pilot with its order.
fn leads(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let mut said = Vec::new();
    let mut is_right = true;
    for raves in [false, true] {
        let space = thinking(scratch, modules, raves)?;
        let mut fight = space.fight()?;
        let plain = space.pilot("plain");
        // It stands farther away than the player's ship and has less of its hull.
        let weak = plans::ship(&mut fight, (&plain, false), [-600.0, 0.0, 0.0], 0.0)?;
        plans::waits(&mut fight, weak)?;
        change_of(&mut fight, weak, |systems| systems.hull /= 2)?;
        let led = (space.pilot("led"), [1_500.0, 0.0, 0.0]);
        let led = plans::ship(&mut fight, (&led.0, true), led.1, 180.0)?;
        fight.wait(3.0);
        let pilot = plans::pilot(&mut fight, led)?;
        let (faults, calls) = faults(&mut fight.drive, MECHANIC)?;
        let player = fight.drive.craft;
        is_right &= match raves {
            false => {
                pilot.planned == Some(Order::Attack(weak))
                    && pilot.target == Some(weak)
                    && faults == 0
                    && calls > 30
            }
            true => pilot.planned.is_none() && pilot.target == Some(player) && faults == 15,
        };
        let whom = |id: Option<SimId>| match id {
            Some(id) if id == weak => "the weak ship",
            Some(id) if id == player => "the ship of the player",
            _ => "nobody",
        };
        said.push(format!(
            "{} attacks {} after {} calls and {faults} faults",
            if raves { "`raves`" } else { "`hunter`" },
            whom(pilot.target),
            calls + faults
        ));
        if !raves {
            said.push(goes_on_in(&mut fight.drive, ahead(0.3))?);
        }
    }
    Ok((is_right, said.join(", ")))
}

/// A module chooses when pilots flee, in the game and in the quick calculation of fights.
fn decides(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    plans::chooses(&thinking(scratch, modules, false)?)
}

/// A module picks the targets of gunners and guides missiles.
fn aims(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let space = thinking(scratch, modules, false)?;
    let (picks, whom) = plans::picks(&space)?;
    let (guides, how) = plans::guides(&space)?;
    let said = plans::guides_after_a_load(&space)?;
    Ok((
        picks && guides,
        format!("{whom}. A missile: {how}. After a load it is {said}"),
    ))
}

/// When these functions go wrong, everybody does what the records say, and the mod's line of costs
/// counts the calls.
fn raves(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let space = thinking(scratch, modules, true)?;
    // The pilots with the wrong function never flee, as their numbers say.
    let mut fight = space.fight()?;
    let timid = space.pilot("timid");
    let timid = plans::ship(&mut fight, (&timid, true), [1_500.0, 0.0, 0.0], 180.0)?;
    change_of(&mut fight, timid, |systems| systems.hull /= 2)?;
    fight.wait(2.0);
    let choice = plans::pilot(&mut fight, timid)?.choice;
    let (of_choices, _) = faults(&mut fight.drive, MECHANIC)?;
    // The gunners fire at the near ship, as the policy of kjk says.
    let before = of_choices;
    let (_, whom) = plans::picks(&space)?;
    let (of_gunners, _) = faults(&mut fight.drive, MECHANIC)?;
    // The missile hits without a climb.
    let (_, how) = plans::guides(&space)?;
    let (of_guides, _) = faults(&mut fight.drive, MECHANIC)?;
    Ok((
        choice == Choice::Fight
            && of_choices > 0
            && of_gunners > before
            && of_guides > of_gunners
            && !whom.contains("fire at []"),
        format!(
            "{of_choices} calls for choices went wrong and the pilot chose {choice:?}, then {} for gunners: {whom}. And {} for missiles: {how}",
            of_gunners - before,
            of_guides - of_gunners
        ),
    ))
}

/// Mods with wrong functions for pilots are refused, and the text names what is wrong.
fn wrong_thoughts(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let bytes = read(&modules.mechanic)?;
    let cases = [
        ("kjk_pilot_plan = 0\n", "", "[vehicle.planners.hunter]"),
        ("kjk_pilot_decide = 0\n", "", "[vehicle].choices"),
        ("kjk_turret_choose = 0\n", "", "[vehicle].gunners"),
        ("kjk_missile_guide = 0\n", "", "[vehicle].guides"),
        (
            "choices = [\"careful\", \"raves\"]\n",
            "",
            "kjk_pilot_decide",
        ),
        (
            "gunners = [\"raves\", \"weakest\"]\n",
            "",
            "kjk_turret_choose",
        ),
        ("guides = [\"climb\", \"raves\"]\n", "", "kjk_missile_guide"),
        (
            "[vehicle.planners.hunter]\nevery_ms = 80\n[vehicle.planners.raves]\n",
            "",
            "[vehicle.planners.<name>]",
        ),
        ("every_ms = 80", "every_ms = 0", "from 8 to 60000"),
        ("\"careful\", ", "\"Careful\", ", "Careful"),
        ("\"careful\", ", "\"raves\", ", "twice"),
        ("[\"careful\", \"raves\"]", "\"careful\"", "a list of names"),
        ("\"careful\", ", "", "mechanic:careful"),
        ("\"weakest\"", "\"nearest\"", "mechanic:weakest"),
        ("\"climb\", ", "", "mechanic:climb"),
        (
            "[vehicle.planners.hunter]",
            "[vehicle.planners.hunts]",
            "mechanic:hunter",
        ),
        ("\"kjk.vehicle@1\", ", "", "kjk.vehicle@1"),
    ];
    let records = thoughts(false);
    let mut said = Vec::new();
    for (old, new, word) in cases {
        if !THINKS.contains(old) {
            return Err(format!("the manifest has no {old:?}"));
        }
        let files: [(&str, &[u8]); 2] = [
            ("mechanic.wasm", &bytes),
            ("records/pilots.rec.toml", records.as_bytes()),
        ];
        let root = scratch.with(MECHANIC, &THINKS.replace(old, new), &files)?;
        let why = match catalog(&[root]) {
            Ok(_) => return Err(format!("{new:?} in the place of {old:?} was not refused")),
            Err(why) => why,
        };
        if !why.contains(word) {
            return Err(format!("{new:?} is refused without {word:?}: {why}"));
        }
        said.push(why);
    }
    Ok((true, said.join(" | ")))
}

/// The manifest of a mod whose module takes part in all six decisions about space.
const DECIDES: &str = r#"tier = 1
[requires]
interfaces = ["kjk.vehicle@1", "kjk.space@1", "kjk.store@1"]
[capabilities]
wasm = true
records = true
[space.sensors]
way = "modify"
reach = 2.0
[space.detail]
way = "modify"
[space.travel]
way = "modify"
[space.economy]
way = "modify"
[space.encounters]
way = "modify"
[space.generators.spiral]
versions = [1]
[space.generators.raves]
versions = [1, 2, 3, 4, 5]
[wasm]
module = "mechanic.wasm"
[wasm.hooks]
kjk_space_sensors = 0
kjk_space_detail = 0
kjk_space_travel = 0
kjk_space_prices = 0
kjk_space_trade = 0
kjk_space_encounter = 0
kjk_space_generate = 0
"#;

/// What the module of such a mod adds, and the records of the mod.
#[allow(clippy::type_complexity)]
fn deciding(
    scratch: &Scratch,
    modules: &Modules,
    manifests: &[(&str, &str)],
) -> Result<(Plugins, Vec<(String, Vec<RecordPatch>)>), String> {
    let bytes = read(&modules.mechanic)?;
    let records = providers::text(true);
    let mut roots = Vec::new();
    for (id, manifest) in manifests {
        let mut files: Vec<(&str, &[u8])> = vec![("mechanic.wasm", &bytes)];
        if *id == MECHANIC {
            files.push(("records/rules.rec.toml", records.as_bytes()));
        }
        roots.push(scratch.with(id, manifest, &files)?);
    }
    let (mods, patches) = opened(&roots)?;
    Ok((plugins(&mods)?, patches))
}

fn rules_of(scratch: &Scratch, modules: &Modules, manifest: &str) -> Result<Rules, String> {
    let (own, patches) = deciding(scratch, modules, &[(MECHANIC, manifest)])?;
    Rules::of((&own.vehicles, &own.space), &patches)
}

/// How many calls for decisions went wrong, and how many did not.
fn wrong_calls(models: &vehicle_api::VehicleModels) -> [u64; 2] {
    let cost: sim_core::costs::Cost = models.costs.iter().map(|cost| cost.meter.read()).sum();
    [cost.faults, cost.calls]
}

/// A module takes part in each decision about space, and everything goes as with the same rules
/// in native code.
fn decides_space(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let (own, patches) = deciding(scratch, modules, &[(MECHANIC, DECIDES)])?;
    let rules = Rules::of((&own.vehicles, &own.space), &patches)?;
    let found = providers::all(&rules)?;
    let native = providers::all(&Rules::native(How::Modifies)?)?;
    let mut wrong = Vec::new();
    for (own, native) in found.iter().zip(&native) {
        if own != native || !own.0 {
            wrong.push(format!(
                "the module: {}. The native rule: {}",
                own.1, native.1
            ));
        }
    }
    let [faults, calls] = wrong_calls(&own.vehicles);
    if faults > 0 {
        wrong.push(format!("{faults} calls went wrong"));
    }
    Ok((
        wrong.is_empty(),
        match wrong.is_empty() {
            true => format!(
                "the same as native rules in {} checks and {calls} calls",
                found.len()
            ),
            false => wrong.join(" | "),
        },
    ))
}

/// A module decides only about a bike, a lane, a good and a star system.
fn claims_space(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let mut manifest = DECIDES.to_string();
    for (section, claim) in [
        ("sensors", "kjk.vehicles:vehicle/speeder_bike"),
        ("detail", "kjk.vehicles:vehicle/speeder_bike"),
        ("travel", "mechanic:lane/halvane_orrin"),
        ("economy", "mechanic:good/ore"),
        ("encounters", "kjk.space:system/halvane"),
    ] {
        let of = |way: &str| format!("[space.{section}]\nway = \"{way}\"\n");
        let claims = format!("{}claims = [\"{claim}\"]\n", of("claim"));
        manifest = manifest.replace(&of("modify"), &claims);
    }
    let rules = rules_of(scratch, modules, &manifest)?;
    let found = providers::claims(&rules)?;
    let native = providers::claims(&Rules::native(How::Claims)?)?;
    let (mods, _) = opened(&[scratch.folder().join(MECHANIC)])?;
    let loose = |sections: &record::SpaceSections| {
        session::mod_space::loose_claims(sections, &rules.vehicles, &rules.universe)
    };
    let mut sections = mods[0].manifest.space.clone();
    let none = loose(&sections);
    let travel = sections.travel.as_mut().ok_or("no section")?;
    travel.claims.push("mechanic:lane/nowhere".to_string());
    let one = loose(&sections);
    Ok((
        found == native && found.0 && none.is_empty() && one.len() == 1,
        match found == native {
            true => format!("{}. A claim of nothing: {}", found.1, one.join(" ")),
            false => format!("the module: {}. The native rule: {}", found.1, native.1),
        },
    ))
}

/// Answers of a module that are not possible change nothing, and they are counted.
fn raves_space(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let (own, mut patches) = deciding(scratch, modules, &[(MECHANIC, DECIDES)])?;
    let faults = || wrong_calls(&own.vehicles)[0];
    let mut said = Vec::new();
    let mut is_right = true;
    // Each version of the generator does something else that is wrong.
    for version in 1..=5 {
        let before = faults();
        let raves = own.space.generators.get("mechanic:raves", version);
        let raves = raves.ok_or("the generator is missing")?;
        let made = raves.sector("mechanic:galaxy/spiral", 1, [0; 3]);
        is_right &= made.is_empty() && faults() == before + 1;
        said.push(format!(
            "version {version} of the generator made {} records",
            made.len()
        ));
    }
    let hold = providers::text(true).replace("hold = 30", "hold = 7");
    patches[0].1 = parse_record_toml(&hold, "rules.rec.toml")?;
    let rules = Rules::of((&own.vehicles, &own.space), &patches)?;
    let before = faults();
    let (is_usual, trade) = providers::keeps(&rules)?;
    is_right &= is_usual && faults() > before;
    said.push(format!("{trade} after {} wrong calls", faults() - before));
    Ok((is_right, said.join(", ")))
}

/// Wrong sections for space are refused, and the text names what is wrong. So are two mods that
/// want to replace the same thing.
fn wrong_space(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let travel = "[space.travel]\nway = \"modify\"\n";
    let with = |lines: &str| format!("[space.travel]\n{lines}\n");
    let cases = [
        (travel, String::new(), "[space.travel]"),
        (travel, with(""), "needs `way`"),
        (travel, with("way = \"claims\""), "needs `way`"),
        (travel, with("way = \"claim\""), "needs `claims`"),
        (
            travel,
            with("way = \"modify\"\nclaims = [\"kjk.space:system/halvane\"]"),
            "count only with",
        ),
        (
            travel,
            with("way = \"claim\"\nclaims = [\"mechanic:good/ore\"]"),
            "of the kinds vehicle, system, body, station, poi, lane",
        ),
        (
            travel,
            with("way = \"claim\"\nclaims = [\"mechanic:poi/a\", \"mechanic:poi/a\"]"),
            "twice",
        ),
        (travel, with("way = \"modify\"\nreach = 2.0"), "reach"),
        ("reach = 2.0", "reach = 11.0".to_string(), "from 1 to 10"),
        (
            "versions = [1]",
            "versions = [0]".to_string(),
            "needs `versions`",
        ),
        ("versions = [1]", String::new(), "needs `versions`"),
        (
            "kjk_space_travel = 0\n",
            String::new(),
            "`kjk_space_travel`",
        ),
        (
            "kjk_space_prices = 0\nkjk_space_trade = 0\n",
            String::new(),
            "`kjk_space_prices` or `kjk_space_trade`",
        ),
        ("\"kjk.space@1\", ", String::new(), "kjk.space@1"),
    ];
    let mut said = Vec::new();
    for (old, new, word) in cases {
        if !DECIDES.contains(old) {
            return Err(format!("the manifest has no {old:?}"));
        }
        let manifest = DECIDES.replacen(old, &new, 1);
        let why = match rules_of(scratch, modules, &manifest) {
            Ok(_) => return Err(format!("{new:?} in the place of {old:?} was not refused")),
            Err(why) => why,
        };
        if !why.contains(word) {
            return Err(format!("{new:?} is refused without {word:?}: {why}"));
        }
        said.push(why);
    }
    let replaces = DECIDES.replace(travel, "[space.travel]\nway = \"replace\"\n");
    let both = [(MECHANIC, &*replaces), ("tuner", &*replaces)];
    let both = deciding(scratch, modules, &both)
        .err()
        .unwrap_or_else(String::new);
    let names_both = both.contains("`mechanic`") && both.contains("`tuner`");
    said.push(both);
    Ok((names_both, said.join(" | ")))
}

type Check = fn(&Scratch, &Modules) -> Result<(bool, String), String>;

/// The checks whose names contain one of the words in `only`. Without a word it is all of them.
pub fn probes(modules: &Modules, only: &[String]) -> Checks {
    let all: [(&'static str, Check); 36] = [
        ("a module drives a racer", drives),
        ("a racer goes on after a load and in prediction", repeats),
        ("a handling model that goes wrong", goes_wrong),
        ("the trial of kjk mod check", tried),
        ("a module changes what hits do", hurts),
        ("wrong handling models are refused", refused),
        ("a module hides a ship", hides),
        ("a module reads its ship", looks),
        ("wrong part functions are refused", wrong_parts),
        ("a module orders a ship", orders),
        ("a script orders an escort", escorts),
        ("a module plans for a pilot", leads),
        ("a module chooses when pilots flee", decides),
        ("a module picks targets and guides missiles", aims),
        ("functions for pilots that go wrong", raves),
        ("wrong functions for pilots are refused", wrong_thoughts),
        ("a module decides about space", decides_space),
        ("a module decides about what it claims", claims_space),
        ("functions for space that go wrong", raves_space),
        ("wrong functions for space are refused", wrong_space),
        ("keys that belong to a seat", keys::reach),
        (
            "wrong channels of keys and seats are refused",
            keys::refused,
        ),
        ("a patrol finds smuggled goods", customs::finds),
        ("a patrol attacks who does not stop", customs::attacks),
        ("the star system of the patrol", customs::waits),
        ("the scanner display", customs::warns),
        ("a pilot collects cargo", salvage::collects),
        ("the wreck field", salvage::field),
        ("a garage sells parts", garage::sells),
        ("what a player knows of ships", display::knows),
        ("a module draws star systems", display::stars),
        ("wrong drawing modules are refused", display::refused),
        ("what a guest knows of ships", display::told),
        ("conflicts between fifty mods", crowd::conflicts),
        ("fifty mods in a battle", crowd::limits),
        ("fifty systems in a battle", crowd::systems),
    ];
    // The word `costs` measures times, and no check has it in its name.
    let is_known = |word: &str| word == "costs" || all.iter().any(|(name, _)| name.contains(word));
    if let Err(why) = sim::probe::all_fit(only, is_known) {
        return vec![("the words that choose checks", Err(why))];
    }
    let is_wanted =
        |name: &str| only.is_empty() || only.iter().any(|word| name.contains(word.as_str()));
    let wanted = all.into_iter().filter(|(name, _)| is_wanted(name));
    let checks = wanted.map(|(name, run)| {
        let result = Scratch::new("vehicle-mods")
            .and_then(|scratch| run(&scratch, modules))
            .and_then(|(is_right, says)| check(is_right, says));
        (name, result)
    });
    checks.collect()
}

/// What fifty mods cost in a battle.
pub fn cost_of_crowd(modules: &Modules) -> Result<String, String> {
    crowd::cost(modules)
}

/// How long one tick takes with 32 racers beside each other, and with as many bikes of kjk. The
/// difference is what the module costs.
pub fn cost_of_driving(modules: &Modules) -> Result<String, String> {
    const CRAFTS: u32 = 32;
    const TICKS: u32 = 1_000;
    let scratch = Scratch::new("vehicle-cost")?;
    let profile = Profile::of(&[racer(&scratch, modules)?])?;
    let mut said = Vec::new();
    let mut samples = Vec::new();
    for vehicle in [RACER, BIKE] {
        let mut drive = profile.riding(vehicle, 1.4)?;
        for nth in 1..CRAFTS {
            drive = drive.parked(vehicle, [0.0, f64::from(nth) * 12.0, 1.4], false)?;
        }
        drive.run(Command::default(), 1.0);
        let start = Instant::now();
        for _ in 0..TICKS {
            drive.step(Command::default(), None);
        }
        let micros = start.elapsed().as_secs_f64() * 1e6 / f64::from(TICKS * CRAFTS);
        said.push(format!("{micros:.2} µs for each `{vehicle}`"));
        samples.extend(cost_of_mod(&mut drive, "podracer"));
    }
    let (mut fight, _) = shadowed(&scratch, modules)?;
    fight.wait(60.0);
    samples.extend(cost_of_mod(&mut fight.drive, "cloak"));
    let (mut fight, _) = customs::meeting(&scratch, modules, 3)?;
    fight.wait(60.0);
    samples.extend(cost_of_mod(&mut fight.drive, "customs"));
    Ok(format!(
        "a tick with {CRAFTS} vehicles takes {}\n  {}",
        said.join(" and "),
        samples.join("\n  ")
    ))
}

/// What the mod `id` used. `None` when none of its functions was called.
fn used_by(drive: &mut Drive, id: &str) -> Option<sim::events::ModCost> {
    let mut costs = (drive.universe.cell_mut(CELL)?.sim().mod_costs()).into_iter();
    costs.find(|cost| cost.mod_id == id && cost.cost.calls > 0)
}

/// What a call of the functions of the mod `id` took on average. `None` when there was none.
fn cost_of_mod(drive: &mut Drive, id: &str) -> Option<String> {
    let own = used_by(drive, id)?;
    Some(session::interop_probes::cost_of_call(&own, false))
}

/// Experiment E11 with the samples for vehicles. `session::interop_probes` has the others.
pub fn fuel_goal(modules: &Modules) -> Checks {
    let raced = || -> Result<_, String> {
        let scratch = Scratch::new("fuel-racer")?;
        let profile = Profile::of(&[racer(&scratch, modules)?])?;
        let mut drive = profile.riding(RACER, 1.4)?;
        drive.run(Command::default(), 60.0);
        used_by(&mut drive, RACER_ID).ok_or("the podracer was not driven".to_string())
    };
    let hidden = || -> Result<_, String> {
        let scratch = Scratch::new("fuel-cloak")?;
        let (mut fight, _) = shadowed(&scratch, modules)?;
        fight.wait(60.0);
        used_by(&mut fight.drive, "cloak").ok_or("the cloak did nothing".to_string())
    };
    let judged = |of: Result<sim::events::ModCost, String>| {
        of.and_then(|of| session::interop_probes::within_goal(&of, false))
    };
    vec![
        ("the fuel of the podracer", judged(raced())),
        ("the fuel of the cloak", judged(hidden())),
    ]
}
