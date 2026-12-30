//! Fifty mods at once (experiment E18 of the design). All of them change the same ship. Some have
//! only records, some a script, and some a module with functions for events, hits, sensors and
//! parts, or with a system. The checks look whether every conflict is named, and whether all of
//! them together keep the limits of a tick in a large battle. One more check gives all fifty mods
//! a system, which is more than a tick has room for.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use collision::BoxWorld;
use mod_abi::interop::FUEL_CALL;
use session::interop_probes::Scratch;
use sim::Command;
use sim::hooks::{Hooks, ModHooks};
use sim_core::InternId;
use sim_core::cold_cx::ColdCx;
use sim_core::costs::Cost;
use sim_core::craft::{MOST_FUEL_OF_CRAFTS, MOST_FUEL_OF_HITS};
use sim_core::events::MOST_FUEL_OF_EVENTS;
use sim_core::systems::{
    Cadence, Called, Cursor, MOST_FUEL_OF_CALL, MOST_FUEL_OF_TICK, System, SystemHook, Work,
};
use vehicle_api::VehicleCatalog;

use crate::battle::{line_up, spread};
use crate::docks::level_of;
use crate::guns::{Fight, WHOLE};
use crate::mods::{Modules, Profile, opened, plugins, read};
use crate::{CELL, COURIER, Drive, TICKS_A_SECOND};

const MODS: usize = 50;
/// The ships of the battle. Only 64 of them have full detail, so that the providers for detail have
/// work too.
const SHIPS: usize = 72;
/// How long the battle is, in seconds. The two sides meet after about 12.
const SECONDS: u64 = 20;
/// How long the battle is in which every mod has a system.
const SECONDS_OF_SYSTEMS: u64 = 4;
/// The most calls in which one system can be ahead of another one. That is the work of two
/// periods.
const MOST_AHEAD: u64 = 8;

/// What a mod of the profile has besides its records.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Role {
    Records,
    Script,
    /// It hears every hit and changes what it does.
    Hits,
    /// It takes part in what sensors find and in which ships have simple detail.
    Rules,
    /// It has a part with a function.
    Part,
    /// It has a system.
    System,
}

/// The mod number `nth`. Mods of different kinds come one after the other.
fn role(nth: usize) -> Role {
    match nth % 10 {
        0 | 2 | 5 | 7 => Role::Records,
        1 | 6 => Role::Script,
        3 => Role::Hits,
        4 => Role::Rules,
        8 => Role::System,
        // Four of them have parts, and the last one has a system too.
        _ if nth < 40 => Role::Part,
        _ => Role::System,
    }
}

/// The first part of the id of each mod.
const KINDS: [(&str, Role); 6] = [
    ("tune", Role::Records),
    ("script", Role::Script),
    ("hits", Role::Hits),
    ("rules", Role::Rules),
    ("part", Role::Part),
    ("system", Role::System),
];

fn id(nth: usize) -> String {
    id_as(role(nth), nth)
}

fn id_as(role: Role, nth: usize) -> String {
    let (kind, _) = KINDS[role as usize];
    format!("{kind}-{nth:02}")
}

/// What the mod with this id has.
fn role_of(id: &str) -> Option<Role> {
    let (kind, _) = id.rsplit_once('-')?;
    let found = KINDS.iter().find(|(own, _)| *own == kind)?;
    Some(found.1)
}

const MODULE: &str = r#"tier = 1
[requires]
interfaces = ["kjk.vehicle@1", "kjk.store@1", "kjk.interop@1", "kjk.systems@1"]
[capabilities]
wasm = true
records = true
components = true
[components.hits]
size = 4
sync = "authority_only"
"#;

/// A provider that works in the way `way`.
fn rules_manifest(way: &str) -> String {
    format!(
        r#"tier = 1
[requires]
interfaces = ["kjk.vehicle@1", "kjk.space@1", "kjk.store@1"]
[capabilities]
wasm = true
records = true
[space.sensors]
way = "{way}"
reach = 2.0
[space.detail]
way = "modify"
[wasm]
module = "mechanic.wasm"
[wasm.hooks]
kjk_space_sensors = 0
kjk_space_detail = 0
"#
    )
}

fn manifest(nth: usize) -> String {
    let wasm = "[wasm]\nmodule = \"crowd.wasm\"\n[wasm.hooks]\n";
    match role(nth) {
        Role::Records => "tier = 1\n[capabilities]\nrecords = true\n".to_string(),
        Role::Script => r#"tier = 2
[requires]
interfaces = ["kjk.vehicle@1"]
[capabilities]
scripts = true
records = true
kv = true
[kv]
max_bytes = 1024
max_keys = 8
all_peers_max_bytes = 0
[scripts]
entry = "main.rhai"
[events.subscribe]
"vehicle.part_changed" = true
"vehicle.disabled" = true
"crowd.hit" = true
"#
        .to_string(),
        Role::Hits => format!(
            "{MODULE}[events.subscribe]\n\"vehicle.damaged\" = {{}}\n{wasm}kjk_on_event = 0\nkjk_on_craft_damage = 0\n"
        ),
        Role::Rules => rules_manifest("modify"),
        Role::Part => format!("{MODULE}[vehicle.parts.reads]\n{wasm}kjk_part_tick = 0\n"),
        Role::System => system_manifest(if nth % 20 == 8 { "hz25" } else { "hz5" }),
    }
}

/// A mod with a system that runs at the rate `cadence`.
fn system_manifest(cadence: &str) -> String {
    format!(
        "{MODULE}[wasm]\nmodule = \"crowd.wasm\"\n[wasm.hooks]\nkjk_system_tick = 0\n[wasm.system]\ncadence = \"{cadence}\"\n"
    )
}

const SCRIPT: &str = r#"
const SLOWER = -20;

fn count(name) {
    let seen = kv_get(name);
    kv_set(name, if seen == () { 1 } else { seen + 1 });
}

fn on_event(ctx) {
    count(ctx.topic);
    let ship = read_craft(ctx.actors[0]);
    if ship == () || ship.is_out { return; }
    change_craft_stat(ctx.actors[0], "top", "top_speed", SLOWER, 1000);
}
"#;

/// The fields that not every mod changes. Each of them belongs to every fifth mod.
const FIELDS: [&str; 5] = ["sensors_m", "signature", "mass_kg", "name", "breaks_up_ms"];

/// The hardpoint into which the part of the mod number `nth` goes.
fn hardpoint(nth: usize) -> &'static str {
    ["utility_1", "utility_2"][nth / 10 % 2]
}

/// What the mod number `nth` changes in the courier.
fn change(nth: usize) -> String {
    let field = FIELDS[nth % 5];
    let value = match field {
        "sensors_m" => format!("{}.0", 8_000 + nth),
        "signature" => format!("1.{nth:02}"),
        "mass_kg" => format!("{}.0", 21_000 + nth),
        "name" => format!("\"Courier of {}\"", id(nth)),
        _ => format!("{}", 5_000 + nth),
    };
    format!(
        "schema = 1\n[[records]]\nrecord = \"{COURIER}\"\n[records.fields]\nhull_points = {}\n{field} = {value}\n",
        1_800 + nth
    )
}

/// What the mod number `nth` changes in the courier, and its own part.
fn records(nth: usize) -> String {
    let mut text = change(nth);
    if role(nth) == Role::Part {
        let own = id(nth);
        text += &format!(
            "[records.fields.loadout]\n{} = \"{own}:part/reader\"\n\n[[records]]\nrecord = \"{own}:part/reader\"\n[records.fields]\nname = \"Reader\"\nkind = \"utility\"\nsize = 1\nmass_kg = 50.0\nhook = \"{own}:reads\"\n",
            hardpoint(nth)
        );
    }
    text
}

fn write(scratch: &Scratch, modules: &Modules, nth: usize) -> Result<PathBuf, String> {
    let records = records(nth);
    let mut files: Vec<(&str, &[u8])> = vec![("records/ship.rec.toml", records.as_bytes())];
    let (crowd, mechanic);
    match role(nth) {
        Role::Records => {}
        Role::Script => files.push(("main.rhai", SCRIPT.as_bytes())),
        Role::Rules => {
            mechanic = read(&modules.mechanic)?;
            files.push(("mechanic.wasm", &mechanic));
        }
        _ => {
            crowd = read(&modules.crowd)?;
            files.push(("crowd.wasm", &crowd));
        }
    }
    scratch.with(&id(nth), &manifest(nth), &files)
}

fn write_all(scratch: &Scratch, modules: &Modules) -> Result<Vec<PathBuf>, String> {
    (0..MODS).map(|nth| write(scratch, modules, nth)).collect()
}

/// Which mods change the same field: the field, the mod whose value counts and the one before it.
type Clash = (String, String, String);

fn wanted_clashes() -> Vec<Clash> {
    let mut last: BTreeMap<String, String> = BTreeMap::new();
    let mut clashes = Vec::new();
    for nth in 0..MODS {
        let mut fields = vec!["hull_points".to_string(), FIELDS[nth % 5].to_string()];
        if role(nth) == Role::Part {
            fields.push(format!("loadout.{}", hardpoint(nth)));
        }
        for field in fields {
            if let Some(before) = last.insert(field.clone(), id(nth)) {
                clashes.push((field, id(nth), before));
            }
        }
    }
    clashes.sort();
    clashes
}

/// Every conflict between the mods is named with both mods, and the last mod wins. Two mods that
/// want to replace the same rule are refused, and the message names both.
pub(crate) fn conflicts(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let mut roots = write_all(scratch, modules)?;
    let (mods, _) = opened(&roots)?;
    let (files, patches, found) = record::scan_static_conflicts(vfs::Game::Kotor2, &mods)?;
    let mut clashes: Vec<Clash> = found
        .iter()
        .map(|one| {
            (
                one.field.clone(),
                one.winner_mod.clone(),
                one.previous_mod.clone(),
            )
        })
        .collect();
    clashes.sort();
    let is_named = clashes == wanted_clashes();

    let catalog = Profile::of(&roots)?.catalog;
    let courier = catalog.vehicle(InternId::of(COURIER)).ok_or("no courier")?;
    let own = &courier.record;
    let last = |field: &str| (0..MODS).rev().find(|nth| FIELDS[nth % 5] == field);
    let is_last = own.hull_points == 1_800 + MODS as i32 - 1
        && Some(own.sensors_m) == last("sensors_m").map(|nth| (8_000 + nth) as f32)
        && Some(own.mass_kg) == last("mass_kg").map(|nth| (21_000 + nth) as f32);

    let way = rules_manifest("replace");
    let mechanic = read(&modules.mechanic)?;
    for own in ["first", "second"] {
        roots.push(scratch.with(own, &way, &[("mechanic.wasm", &mechanic)])?);
    }
    let both = (plugins(&opened(&roots)?.0).err()).ok_or("two rules for sensors were allowed")?;
    let names_both = both.contains("`first`") && both.contains("`second`");
    Ok((
        is_named && is_last && names_both && clashes.len() == 96,
        format!(
            "{files} files of {MODS} mods have {patches} records, and {} conflicts are named with both mods. Expected: {is_named}. The values of the last mod count: {is_last}. Two more mods: {both}",
            clashes.len()
        ),
    ))
}

/// What the functions of the mods of one kind used.
#[derive(Default, Clone)]
struct Used {
    /// The most fuel in one tick, and what all ticks cost.
    most: u64,
    all: Cost,
    /// The most events that they received in one tick, and those of all ticks.
    most_events: u64,
    events: u64,
    /// How long they took in each tick, in milliseconds by rising time.
    ms: Vec<f64>,
}

/// A battle, and what the mods cost in it.
struct Fought {
    used: BTreeMap<Role, Used>,
    /// How long the functions of all mods took in each tick, in milliseconds by rising time.
    mods_ms: Vec<f64>,
    /// How long the ticks took.
    ticks_ms: Vec<f64>,
    faults: Vec<String>,
    /// Events that were lost, turns that were left out and periods that were late.
    dropped: u64,
    missed: u64,
    late: u64,
    /// How often the functions of each mod were called.
    calls: Vec<u64>,
    hash: String,
}

fn battle(profile: Profile, has_mods: bool) -> Result<Fought, String> {
    let mods = has_mods.then_some(profile.hooks as _);
    fought_with(profile.catalog, mods, SECONDS)
}

fn fought_with(
    catalog: VehicleCatalog,
    mods: Option<Arc<dyn ModHooks>>,
    seconds: u64,
) -> Result<Fought, String> {
    let level = level_of("void", BoxWorld::new(), &Arc::new(catalog)).with_mods(mods);
    let mut fight = Fight::with(Drive::in_level(level, true)?, WHOLE)?;
    crate::detail::fewer(&mut fight)?;
    line_up(&mut fight, SHIPS - 1, 0.0)?;
    let costs = |fight: &mut Fight| {
        let cell = fight.drive.universe.cell_mut(CELL).ok_or("no cell")?;
        Ok::<_, String>(cell.sim().mod_costs())
    };
    let mut fought = Fought {
        used: BTreeMap::new(),
        mods_ms: Vec::new(),
        ticks_ms: Vec::new(),
        faults: Vec::new(),
        dropped: 0,
        missed: 0,
        late: 0,
        calls: Vec::new(),
        hash: String::new(),
    };
    let mut before = costs(&mut fight)?;
    for _ in 0..seconds * TICKS_A_SECOND {
        let start = Instant::now();
        fight.drive.step(Command::default(), None);
        fought.ticks_ms.push(start.elapsed().as_secs_f64() * 1e3);
        let now = costs(&mut fight)?;
        let mut of_tick: BTreeMap<Role, (Vec<Cost>, u64)> = BTreeMap::new();
        for (now, before) in now.iter().zip(&before) {
            let cost = now.cost.since(before.cost);
            let role = role_of(&now.mod_id).ok_or("a mod has another name")?;
            let (costs, events) = of_tick.entry(role).or_default();
            costs.push(cost);
            *events += now.events.received - before.events.received;
        }
        let mut nanos = 0;
        for (role, (costs, events)) in of_tick {
            let cost: Cost = costs.into_iter().sum();
            let used = fought.used.entry(role).or_default();
            used.most = used.most.max(cost.fuel);
            used.all = [used.all, cost].into_iter().sum();
            used.most_events = used.most_events.max(events);
            used.events += events;
            used.ms.push(cost.nanos as f64 / 1e6);
            nanos += cost.nanos;
        }
        fought.mods_ms.push(nanos as f64 / 1e6);
        before = now;
    }
    for cost in &before {
        fought.dropped += cost.events.dropped;
        fought.missed += cost.vehicles.missed;
        fought.late += cost.system.late;
        fought.calls.push(cost.cost.calls);
        let why = (cost.events.last_fault.as_ref())
            .or(cost.vehicles.last_fault.as_ref())
            .or(cost.system.last_fault.as_ref());
        if cost.cost.faults > 0 {
            fought.faults.push(format!("{}: {why:?}", cost.mod_id));
        }
    }
    let (_, hash) = fight.drive.hashes.last().ok_or("there is no hash")?;
    fought.hash = hash.to_string();
    let of_roles = fought.used.values_mut().map(|used| &mut used.ms);
    for times in of_roles.chain([&mut fought.mods_ms, &mut fought.ticks_ms]) {
        times.sort_by(f64::total_cmp);
    }
    Ok(fought)
}

/// In a battle of 72 ships all functions of the mods together keep the limits of each tick, none
/// of them goes wrong, and a second run is the same. The systems use less than half of their
/// limits, so each of them is done with a period before the next one begins.
pub(crate) fn limits(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let roots = write_all(scratch, modules)?;
    let fought = battle(Profile::of(&roots)?, true)?;
    let again = battle(Profile::of(&roots)?, true)?;
    let of = |role: Role| {
        fought
            .used
            .get(&role)
            .cloned()
            .unwrap_or_else(Used::default)
    };
    let limits = [
        (Role::Script, MOST_FUEL_OF_EVENTS),
        // The hits have an event function too.
        (Role::Hits, MOST_FUEL_OF_HITS + MOST_FUEL_OF_EVENTS),
        (Role::Part, MOST_FUEL_OF_CRAFTS),
        (Role::System, MOST_FUEL_OF_TICK),
    ];
    let mut lines = Vec::new();
    let mut is_kept = true;
    for (role, limit) in limits {
        let used = of(role);
        // The last call of a tick can begin just below the limit.
        is_kept &= used.most > 0 && used.most <= limit + MOST_FUEL_OF_CALL;
        lines.push(format!("{role:?} {} of {limit}", used.most));
    }
    is_kept &= of(Role::Rules).most > 0;
    lines.push(format!("Rules {}", of(Role::Rules).most));
    let heard = [Role::Hits, Role::Script].map(|role| (of(role).events, of(role).most_events));
    is_kept &= heard.iter().all(|(all, _)| *all > 0);
    Ok((
        is_kept && fought.late == 0 && fought.faults.is_empty() && again.hash == fought.hash,
        format!(
            "the most fuel in one tick: {}. The mods with hits and with scripts heard {heard:?} events (all and the most in a tick). {} were lost, {} turns, hits and looks were left out and {} periods of systems were late. Mods that went wrong: {:?}. The hash {}, and the same again: {}",
            lines.join(", "),
            fought.dropped,
            fought.missed,
            fought.late,
            fought.faults,
            fought.hash,
            again.hash == fought.hash
        ),
    ))
}

/// All fifty mods have a system that runs 25 times a second, which is much more than a tick has
/// room for. The calls wait for a later tick, none of them goes wrong, and the systems
/// take turns.
pub(crate) fn systems(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let crowd = read(&modules.crowd)?;
    let roots: Vec<PathBuf> = (0..MODS)
        .map(|nth| {
            let records = change(nth);
            let files: [(&str, &[u8]); 2] = [
                ("records/ship.rec.toml", records.as_bytes()),
                ("crowd.wasm", &crowd),
            ];
            scratch.with(&id_as(Role::System, nth), &system_manifest("hz25"), &files)
        })
        .collect::<Result<_, _>>()?;
    let profile = Profile::of(&roots)?;
    let mods: Arc<dyn ModHooks> = profile.hooks;
    let fought = fought_with(profile.catalog, Some(mods), SECONDS_OF_SYSTEMS)?;
    let used = fought.used.get(&Role::System).ok_or("no system ran")?;
    let least = fought.calls.iter().min().copied().unwrap_or(0);
    let most = fought.calls.iter().max().copied().unwrap_or(0);
    // The last call of a tick begins only when all of its own fuel is left.
    let is_kept = used.most <= MOST_FUEL_OF_TICK + FUEL_CALL;
    Ok((
        is_kept
            && fought.faults.is_empty()
            && fought.late > 0
            && fought.calls.len() == MODS
            && least > 0
            && most <= least + MOST_AHEAD,
        format!(
            "the systems used {} of {MOST_FUEL_OF_TICK} units in the busiest tick. {} periods were late. Each system was called between {least} and {most} times. Mods that went wrong: {:?}",
            used.most, fought.late, fought.faults
        ),
    ))
}

/// The functions with which a mod reads a ship.
const READS: [&str; 7] = [
    "the first read of a tick",
    "read",
    "parts",
    "seats",
    "contacts",
    "read_ship",
    "read again",
];

/// How often each of [`READS`] was called, how many rows it gave, and how long it took in
/// nanoseconds.
type Reads = Arc<Mutex<[[u64; 3]; READS.len()]>>;

/// A system in native code that reads every ship in each tick.
struct ReadsShips(Reads);

impl SystemHook for ReadsShips {
    fn run(&self, _: Work, _: Cursor, _: u64, cx: &mut ColdCx<'_>) -> Called {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut time = |nth: usize, read: &mut dyn FnMut() -> usize| {
            let start = Instant::now();
            let rows = read() as u64;
            let nanos = start.elapsed().as_nanos() as u64;
            let of = &mut all[nth];
            *of = [of[0] + 1, of[1] + rows, of[2] + nanos];
        };
        let crafts = cx.campaign().ok().and_then(|campaign| campaign.crafts());
        if let Some(crafts) = crafts {
            let mut ships = Vec::new();
            time(0, &mut || {
                ships = crafts.list(0, usize::MAX);
                ships.len()
            });
            for ship in ships {
                time(1, &mut || usize::from(crafts.craft(ship).is_some()));
                time(2, &mut || crafts.parts(ship).len());
                time(3, &mut || crafts.seats(ship).len());
                time(4, &mut || crafts.contacts(ship).len());
                time(5, &mut || usize::from(crafts.ship(ship).is_some()));
                time(6, &mut || crafts.contacts(ship).len());
            }
        }
        Called {
            fuel: 0,
            more: Ok(None),
        }
    }
}

struct ReadsAll(Reads);

impl ModHooks for ReadsAll {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks::default();
        hooks.mod_ids.insert(0, "reads-0".to_string());
        hooks.systems.push(System {
            mod_index: 0,
            mod_id: "reads-0".to_string(),
            cadence: Cadence::EveryTick,
            run_in_dialogue: false,
            on_time_advance: false,
            hook: Arc::new(ReadsShips(Arc::clone(&self.0))),
        });
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [50; 32]
    }
}

/// How long it takes to read a ship in the battle, without the way into a module and back.
fn cost_of_reads() -> Result<String, String> {
    let reads = Reads::default();
    let mods: Arc<dyn ModHooks> = Arc::new(ReadsAll(Arc::clone(&reads)));
    let catalog = Profile::of(&[])?.catalog;
    fought_with(catalog, Some(mods), SECONDS)?;
    let reads = *reads.lock().unwrap_or_else(PoisonError::into_inner);
    let lines: Vec<String> = (READS.iter().zip(reads))
        .map(|(name, [calls, rows, nanos])| {
            let of = calls.max(1) as f64;
            format!(
                "{name} {:.0} ns with {:.1} rows",
                nanos as f64 / of,
                rows as f64 / of
            )
        })
        .collect();
    Ok(format!("In native code: {}", lines.join(", ")))
}

/// How long the functions of 50 mods take in each tick of the battle, and how long the ticks are
/// with and without them.
pub fn cost(modules: &Modules) -> Result<String, String> {
    let scratch = Scratch::new("vehicle-crowd")?;
    let roots = write_all(&scratch, modules)?;
    let with = battle(Profile::of(&roots)?, true)?;
    // Without the functions for sensors, parts and detail too.
    let alone = battle(Profile::of(&[])?, false)?;
    let roles: Vec<String> = (with.used.iter())
        .map(|(role, used)| {
            let [mean, _, slow] = spread(&used.ms);
            format!(
                "{role:?} {mean:.3} ms and {slow:.3} ms in the slowest 1%, {} calls, {:.3} ns for a unit",
                used.all.calls,
                used.all.nanos as f64 / used.all.fuel.max(1) as f64
            )
        })
        .collect();
    let [mean, middle, slow] = spread(&with.mods_ms);
    let most = with.mods_ms.last().copied().unwrap_or(0.0);
    let [with, _, with_slow] = spread(&with.ticks_ms);
    let [alone, _, alone_slow] = spread(&alone.ticks_ms);
    let reads = cost_of_reads()?;
    Ok(format!(
        "the functions of {MODS} mods take {mean:.3} ms in a tick with {SHIPS} ships, {middle:.3} ms in the middle one, {slow:.3} ms in the slowest 1% and {most:.3} ms at most. A tick takes {with:.2} ms with them (slowest 1% {with_slow:.2} ms) and {alone:.2} ms without mods ({alone_slow:.2} ms). {}. {reads}",
        roles.join(". ")
    ))
}
