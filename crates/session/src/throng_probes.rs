//! Fifty mods at once that work with factions and characters (experiment E18 of the design). The
//! check with ships is `vehicle_probes::crowd`.
//!
//! All of these mods change the same faction. Some have only records, some a script, and some a
//! module that works for every character of the area. In each round all modules ask for a move of
//! the same two characters. The checks look whether every conflict is named, whether each mod
//! that did not get its move is told so, and whether all of them together keep the limits of a
//! tick.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use sim::combat::Sheet;
use sim::events::ModCost;
use sim::module::{ObjectData, ObjectKind, Placement};
use sim::probe::mod_game::Game;
use sim::probe::{Checks, check};
use sim::{Level, SnapshotHash};
use sim_core::InternId;
use sim_core::campaign::Owner;
use sim_core::events::{MOST_FUEL_OF_EVENTS, topics};
use sim_core::interact::MOST_FUEL_OF_ACTORS;
use sim_core::systems::MOST_FUEL_OF_CALL;

use crate::interop_probes::{Modules, Scratch, opened};

const MODS: usize = 50;
/// The characters of the area besides the six players.
const PEOPLE: u8 = 40;
const PLAYERS: u8 = 6;
/// How often all mods ask for a move, and the ticks from one time to the next.
const ROUNDS: usize = 20;
const TICKS_OF_ROUND: u32 = 50;
/// The faction that every mod changes.
const TOWN: &str = "kjk.kotor:faction/neutral";

/// What a mod has besides its records.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Role {
    Records,
    Script,
    Module,
}

fn role(nth: usize) -> Role {
    match nth % 5 {
        0 | 3 => Role::Records,
        1 => Role::Script,
        _ => Role::Module,
    }
}

fn id(nth: usize) -> String {
    let kind = match role(nth) {
        Role::Records => "tune",
        Role::Script => "script",
        Role::Module => "module",
    };
    format!("{kind}-{nth:02}")
}

/// The fields that not every mod changes. Each of them belongs to every fourth mod.
const FIELDS: [&str; 4] = [
    "name",
    "friendly_at_fame",
    "ranks.captain.title",
    "ranks.captain.rank",
];

/// What the mod number `nth` changes in the faction, and the faction that it adds. Each new
/// faction thinks something else of the shared one.
fn records(nth: usize) -> String {
    let (own, field) = (id(nth), FIELDS[nth % 4]);
    let value = match field {
        "name" | "ranks.captain.title" => format!("\"Name by {own}\""),
        "friendly_at_fame" => format!("{}", 900 + nth),
        _ => format!("{nth}"),
    };
    format!(
        "schema = 1\n[[records]]\nrecord = \"{TOWN}\"\n[records.fields]\nattack_at_infamy = {}\n{field} = {value}\n\n[[records]]\nrecord = \"{own}:faction/guild\"\n[records.fields]\nname = \"Guild\"\ndefault_relations = {{ \"{TOWN}\" = {} }}\n",
        500 + nth,
        nth * 10
    )
}

const SCRIPT: &str = r#"
const TOWN = "kjk.kotor:faction/neutral";

fn on_event(ctx) {
    let who = ctx.actors[0];
    add_reputation(who, TOWN, 1, 0);
    let seen = kv_get("seen");
    kv_set("seen", if seen == () { 1 } else { seen + 1 });
    if read_actor_state(who) == () { throw "the character is not there"; }
}
"#;

fn manifest(nth: usize) -> String {
    let head = match role(nth) {
        Role::Records => return "tier = 1\n[capabilities]\nrecords = true\n".to_string(),
        Role::Script => {
            r#"tier = 2
[requires]
interfaces = ["kjk.store@1", "kjk.faction@1", "kjk.interact@1"]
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
"test.move" = true
"#
        }
        Role::Module => {
            r#"tier = 1
[requires]
interfaces = ["kjk.store@1", "kjk.interop@1", "kjk.faction@1", "kjk.interact@1"]
[capabilities]
wasm = true
records = true
components = true
[components.mark]
size = 4
sync = "authority_only"
[events.subscribe]
"test.*" = true
[wasm]
module = "throng.wasm"
[wasm.hooks]
kjk_on_event = 0
kjk_actor_tick = 0
[wasm.actors]
components = ["mark"]
"#
        }
    };
    // Only one mod of a profile can decide how a session works.
    let session = match nth {
        1 => "[session.belongs_to]\nreputation = \"character\"\n",
        _ => "",
    };
    format!("{head}{session}")
}

fn write_all(scratch: &Scratch, module: &[u8]) -> Result<Vec<PathBuf>, String> {
    let write = |nth: usize| {
        let records = records(nth);
        let mut files: Vec<(&str, &[u8])> = vec![("records/town.rec.toml", records.as_bytes())];
        match role(nth) {
            Role::Records => {}
            Role::Script => files.push(("main.rhai", SCRIPT.as_bytes())),
            Role::Module => files.push(("throng.wasm", module)),
        }
        scratch.with(&id(nth), &manifest(nth), &files)
    };
    (0..MODS).map(write).collect()
}

/// Which mods change the same field: the field, the mod whose value counts and the one before it.
type Clash = (String, String, String);

fn wanted_clashes() -> Vec<Clash> {
    let mut last: BTreeMap<&str, String> = BTreeMap::new();
    let mut clashes = Vec::new();
    for nth in 0..MODS {
        for field in ["attack_at_infamy", FIELDS[nth % 4]] {
            if let Some(before) = last.insert(field, id(nth)) {
                clashes.push((field.to_string(), id(nth), before));
            }
        }
    }
    clashes.sort();
    clashes
}

/// The area with [`PEOPLE`] characters in rows, and with the factions of the mods.
fn town(level: Level) -> Result<Level, String> {
    let patches = (0..MODS)
        .map(|nth| Ok((id(nth), record::parse_record_toml(&records(nth), &id(nth))?)))
        .collect::<Result<Vec<_>, String>>()?;
    let records = faction_builtin::records()?.with(&patches)?;
    let catalog =
        faction_builtin::catalog(&records).map_err(|problems| record::list_problems(&problems))?;
    let mut data = (**level.module().ok_or("the ground has no module")?).clone();
    for nth in 0..PEOPLE {
        let place = sim::determinism::ground_point(
            -7.0 + 0.8 * f32::from(nth % 8),
            -2.5 + f32::from(nth / 8),
            0.0,
        );
        data.placements.push(Placement::Own(ObjectData {
            sheet: Some(Sheet::dev_soldier()),
            ..ObjectData::bare(ObjectKind::Creature, "citizen", place)
        }));
    }
    Ok(level
        .with_module(data)
        .with_faction_records(Arc::new(catalog)))
}

/// What happened in an area with all mods.
struct Seen {
    /// The most fuel that the functions for events and those for characters used in one tick.
    most_fuel: [u64; 2],
    /// How often a function for characters ran at least, and at most, for one mod.
    turns: [u64; 2],
    /// The moves that began, and the requests for a move that were refused because another mod
    /// held the characters.
    moves: usize,
    refused: usize,
    /// In every round one mod got the move, and all others were told that they did not.
    is_everybody_told: bool,
    /// How much fame the first player has at the end.
    fame: u16,
    /// Events that were lost, turns that were left out, and mods that went wrong.
    dropped: u64,
    missed: u64,
    faults: Vec<String>,
    hash: SnapshotHash,
}

/// The fuel that the functions for events used, and that of the functions for characters. The
/// modules have both, so everything that a script did not use counts for the second number.
fn fuel_of(now: &[ModCost], before: &[ModCost]) -> [u64; 2] {
    let mut fuel = [0; 2];
    for (now, before) in now.iter().zip(before) {
        let nth = usize::from(now.mod_id.starts_with("module"));
        fuel[nth] += now.cost.since(before.cost).fuel;
    }
    fuel
}

fn played(roots: &[PathBuf]) -> Result<Seen, String> {
    let mods = Arc::new(opened(roots)?);
    let mut level = Err("the level was not made".to_string());
    let mut game = Game::with_mods_on(PLAYERS, mods, |ground| {
        level = town(ground.clone());
        level.clone().unwrap_or(ground)
    })?;
    level?;
    let (a, b) = (game.players[0], game.players[1]);
    game.steps(2);
    game.world.keep_mod_events(true);
    game.tell("test.mark", &[], [Some(a), None]);
    let modules: Vec<String> = (0..MODS)
        .filter(|nth| role(*nth) == Role::Module)
        .map(id)
        .collect();
    let mut seen = Seen {
        most_fuel: [0; 2],
        turns: [u64::MAX, 0],
        moves: 0,
        refused: 0,
        is_everybody_told: true,
        fame: 0,
        dropped: 0,
        missed: 0,
        faults: Vec::new(),
        hash: game.last.hash(),
    };
    let mut before = game.world.mod_costs();
    for _ in 0..ROUNDS {
        for tick in 0..TICKS_OF_ROUND {
            match tick {
                0 => game.tell("test.move", &[], [Some(a), Some(b)]),
                _ => game.step([]),
            }
            let now = game.world.mod_costs();
            let fuel = fuel_of(&now, &before);
            seen.most_fuel = [0, 1].map(|nth: usize| seen.most_fuel[nth].max(fuel[nth]));
            before = now;
        }
        let events = game.world.take_mod_events();
        let mut answered = Vec::new();
        for event in &events {
            let facts = String::from_utf8_lossy(&event.payload);
            let has_reason = facts.lines().any(|line| line == "reason=held");
            match event.topic.as_str() {
                topics::ACTOR_HELD => seen.moves += 1,
                topics::CHANGE_REFUSED if has_reason => seen.refused += 1,
                _ => continue,
            }
            let of_mod = facts.lines().find_map(|line| line.strip_prefix("mod="));
            answered.push(of_mod.unwrap_or("").to_string());
        }
        answered.sort();
        seen.is_everybody_told &= answered == modules;
    }
    for cost in &before {
        seen.dropped += cost.events.dropped;
        seen.missed += cost.characters.missed;
        if cost.cost.faults > 0 {
            let why = (cost.events.last_fault.as_ref()).or(cost.characters.last_fault.as_ref());
            seen.faults.push(format!("{}: {why:?}", cost.mod_id));
        }
        if cost.mod_id.starts_with("module") {
            let turns = cost.cost.calls - cost.events.received;
            seen.turns = [seen.turns[0].min(turns), seen.turns[1].max(turns)];
        }
    }
    let ledger = &game.world.script_state().mods.factions;
    let key = (Owner::Holder(a), InternId::of(TOWN));
    seen.fame = ledger.reputations.get(&key).map_or(0, |of| of.fame);
    seen.hash = game.last.hash();
    Ok(seen)
}

/// Every conflict between the mods is named with both mods.
fn conflicts(scratch: &Scratch, module: &[u8]) -> Result<(bool, String), String> {
    let roots = write_all(scratch, module)?;
    let solved = |(nth, root): (usize, &PathBuf)| {
        Ok(record::SolvedMod {
            manifest: record::ModManifest::from_file(&root.join("mod.toml"))?,
            root: root.clone(),
            profile_index: Some(nth),
        })
    };
    let mods = (roots.iter().enumerate().map(solved)).collect::<Result<Vec<_>, String>>()?;
    let game = mods[0].manifest.game;
    let (files, patches, found) = record::scan_static_conflicts(game, &mods)?;
    let names = |one: &record::ConflictDiagnostic| {
        (
            one.field.clone(),
            one.winner_mod.clone(),
            one.previous_mod.clone(),
        )
    };
    let mut clashes: Vec<Clash> = found.iter().map(names).collect();
    clashes.sort();
    let wanted = wanted_clashes();
    Ok((
        clashes == wanted && files == MODS && patches == 2 * MODS,
        format!(
            "{files} files of {MODS} mods have {patches} records, and {} of {} conflicts are named with both mods",
            clashes.len(),
            wanted.len()
        ),
    ))
}

/// All mods together keep the limits of each tick, and a second run is the same.
fn limits(scratch: &Scratch, module: &[u8]) -> Result<(bool, String), String> {
    let roots = write_all(scratch, module)?;
    let (seen, again) = (played(&roots)?, played(&roots)?);
    let modules = (0..MODS).filter(|nth| role(*nth) == Role::Module).count();
    let scripts = (0..MODS).filter(|nth| role(*nth) == Role::Script).count();
    // The last call of a tick can begin just below the limit.
    let most = MOST_FUEL_OF_EVENTS + MOST_FUEL_OF_ACTORS + 2 * MOST_FUEL_OF_CALL;
    let [of_scripts, of_modules] = seen.most_fuel;
    let is_right = of_scripts > 0
        && of_modules > 0
        && of_scripts + of_modules <= most
        && seen.is_everybody_told
        && (seen.moves, seen.refused) == (ROUNDS, ROUNDS * (modules - 1))
        && usize::from(seen.fame) == ROUNDS * (modules + scripts)
        && seen.dropped == 0
        && seen.turns[0] > 0
        && seen.faults.is_empty()
        && seen.hash == again.hash;
    Ok((
        is_right,
        format!(
            "In {ROUNDS} rounds {} moves began and {} requests were refused because another mod had the characters. Everybody was told: {}. The player got {} fame. The most fuel in one tick was {of_scripts} for the scripts and {of_modules} for the modules, and the limit is {most}. The function for characters ran {} to {} times for a mod, and {} turns were left out. {} events were lost. Mods that went wrong: {:?}. The same again: {}",
            seen.moves,
            seen.refused,
            seen.is_everybody_told,
            seen.fame,
            seen.turns[0],
            seen.turns[1],
            seen.missed,
            seen.dropped,
            seen.faults,
            seen.hash == again.hash
        ),
    ))
}

type Uses = fn(&Scratch, &[u8]) -> Result<(bool, String), String>;

/// The checks of the group "fifty mods".
pub fn probes(modules: &Modules) -> Checks {
    let of = |uses: Uses| {
        let module = std::fs::read(&modules.throng)
            .map_err(|why| format!("{}: {why}", modules.throng.display()))?;
        let scratch = Scratch::new("throng")?;
        let (is_good, said) = uses(&scratch, &module)?;
        check(is_good, said)
    };
    vec![
        ("conflicts between fifty mods with factions", of(conflicts)),
        ("fifty mods with factions and characters", of(limits)),
    ]
}
