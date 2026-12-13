//! The probes of what story schema 2 added (`kjk sim probes`, group "save
//! story"), on the proving ground with two creatures, two triggers and a
//! waypoint added, a script for its module's load and entry and for its
//! area's entry, and the templates of two companions and a puppet:
//! - a story with every fact schema 2 added, restored and written again,
//!   is the story. The facts are the party table's settings, the companion
//!   the first seat plays with the XP put aside, two puppets, the
//!   characters' locals and unspent skill points, the module's and the
//!   area's locals here and in a module left, a creature moved, hurt and
//!   put in another faction, a trigger destroyed and a trigger with a
//!   local;
//! - restored over a module the party had been in, with a creature added
//!   to the module since, the world queues no spawn script of the
//!   placements the story had. The module's load script waits, as K1 runs
//!   it on every load, and so does the added creature's spawn script. The
//!   flag `GetLoadFromSaveGame` reads is set. The module's entry script
//!   waits for the companion played, and the area's for it and for the
//!   other companion, and for no creature that was already there. The
//!   trigger destroyed has no object;
//! - restored over a module the party had not been in, every spawn script
//!   and the module's load script wait, and the flag is not set;
//! - a story asking the party to arrive at a waypoint puts the leader on
//!   it, facing its way. One naming a waypoint the module lacks puts the
//!   leader at the story's position and says so;
//! - a story of schema 1 reads every field schema 2 added as empty, and it
//!   restores and writes again as itself;
//! - a story of schema 2 written before the module objects were kept (by
//!   phase 2a of the import) reads them as empty, and it restores and
//!   writes again as itself.

use std::sync::Arc;

use sim::combat::Sheet;
use sim::module::{ObjectData, ObjectKind, Placement};
use sim::probe::check;

use super::{round_trip, saved};
use crate::story::{
    OriginKey, PLACE_SLACK_M, Story, StoryCharacter, StoryCreature, StoryModule, StoryPuppet,
};

/// The module's load and entry scripts, and its area's entry script.
const MODULE_LOAD: &str = "probe_mod_load";
const MODULE_ENTER: &str = "probe_mod_enter";
const AREA_ENTER: &str = "probe_area_enter";

/// The creature placements added, by tag: the guard the story moves, hurts
/// and puts in another faction, one left as it is placed, and one the
/// module gains after the story was written. Each has a spawn script
/// (`spawn_script`).
const GUARD: &str = "probe_guard";
const IDLE: &str = "probe_idle";
const NEWCOMER: &str = "probe_newcomer";

/// The triggers added: one the story destroys, one with a local.
const TRAP: &str = "probe_trap";
const TRAP_KEPT: &str = "probe_trap_kept";

/// The waypoint added, and which way it faces (degrees).
const ARRIVAL: &str = "wp_probe_arrival";
const ARRIVAL_YAW: f32 = 90.0;

/// The companions, by `NPC_*` number and template: the first seat plays the
/// first. The puppets' template.
const PLAYED: (u8, &str) = (2, "p_probe_played");
const OTHER: (u8, &str) = (3, "p_probe_other");
const PUPPET: &str = "p_probe_puppet";

/// A module the story left, known only by its locals.
const LEFT: &str = "probe_left";

/// The spawn script of the creature tagged `tag`.
fn spawn_script(tag: &str) -> String {
    format!("{tag}_spawn")
}

/// The checks, in the order the module documentation lists them.
pub(super) fn checks() -> sim::probe::Checks {
    let made = probe_level(false).and_then(|level| Ok((base(&level)?, level)));
    let (base, level) = match made {
        Ok(made) => made,
        Err(why) => return vec![("story_schema_2_ground", Err(why))],
    };
    vec![
        ("story_keeps_schema_2", keeps_every_fact(&base, &level)),
        ("story_resumes_a_module", resumes(&base, &level)),
        ("story_arrives_at_a_waypoint", arrives(&base, &level)),
        ("story_schema_1_restores", schema_1(&base, &level)),
        (
            "story_without_module_objects_restores",
            phase_2a(&base, &level),
        ),
    ]
}

/// The proving ground with the probes' placements, scripts and templates,
/// and with the newcomer at the end when `grown`.
fn probe_level(grown: bool) -> Result<sim::Level, String> {
    let ground = sim::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let [x, y, z] = data.entry.position;
    let at = |dx: f32, dy: f32| [x + dx, y + dy, z];
    let creature = |tag: &str, dx: f32| ObjectData {
        scripts: vec![("ScriptSpawn".into(), spawn_script(tag))],
        ..ObjectData::creature(tag, tag, at(dx, 0.0), Sheet::dev_soldier())
    };
    let other = |kind, tag: &str, position, yaw| ObjectData {
        kind,
        tag: tag.into(),
        ..ObjectData::unknown(tag, position, yaw)
    };
    let mut placed = vec![
        creature(GUARD, 3.0),
        creature(IDLE, -3.0),
        other(ObjectKind::Trigger, TRAP, at(-1.0, -3.0), 0.0),
        other(ObjectKind::Trigger, TRAP_KEPT, at(1.0, -3.0), 0.0),
        other(ObjectKind::Waypoint, ARRIVAL, at(0.0, 3.0), ARRIVAL_YAW),
    ];
    if grown {
        placed.push(creature(NEWCOMER, 5.0));
    }
    data.placements
        .extend(placed.into_iter().map(Placement::Own));
    data.module_scripts = vec![
        ("Mod_OnModLoad".into(), MODULE_LOAD.into()),
        ("Mod_OnClientEntr".into(), MODULE_ENTER.into()),
    ];
    data.area_scripts = vec![("OnEnter".into(), AREA_ENTER.into())];
    let templates = [PLAYED.1, OTHER.1, PUPPET]
        .map(|template| {
            let facts = ObjectData::creature(template, template, [0.0; 3], Sheet::dev_soldier());
            (template.to_string(), Arc::new(facts))
        })
        .into();
    let library =
        sim::script::Library::new(Default::default(), Default::default(), Default::default())
            .with_creatures(templates);
    Ok(ground.with_module(data).with_scripts(library))
}

/// The origin key of `level`'s placement tagged `tag`.
fn key(level: &sim::Level, tag: &str) -> Result<OriginKey, String> {
    let roster = sim::reconcile::roster(level.placed());
    let (index, origin) = roster
        .iter()
        .enumerate()
        .find(|(_, origin)| origin.tag == tag)
        .ok_or(format!("the ground has no {tag}"))?;
    Ok(OriginKey::of(index as u32, origin))
}

/// The story of a new world of `level` with the two companions in the
/// party, restored and written once, so that its characters are as a
/// restore makes them.
fn base(level: &sim::Level) -> Result<Story, String> {
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), level.clone())
        .map_err(|error| error.to_string())?;
    let mut story = Story::of(&saved(&mut world, level), level);
    let sheet = Sheet::dev_soldier();
    story
        .party
        .extend([PLAYED, OTHER].map(|(number, template)| StoryCharacter {
            npc: Some(number),
            template: template.into(),
            member: true,
            level: sheet.level,
            abilities: sheet.abilities,
            skills: sheet.skills,
            max_hp: sheet.max_hp,
            hp: i32::from(sheet.max_hp) * 100,
            max_fp: sheet.max_fp,
            ..StoryCharacter::default()
        }));
    let (mut world, _) = story.restore(level, 1, &|_| None)?;
    Ok(Story::of(&saved(&mut world, level), level))
}

/// `base` (of `level`) with every fact schema 2 added.
fn every_fact(base: &Story, level: &sim::Level) -> Result<Story, String> {
    let mut story = base.clone();
    story.unselectable = vec![OTHER.0];
    (story.switched, story.switched_xp) = (Some(PLAYED.0), Some(1_234));
    (story.solo, story.no_map, story.no_regen) = (true, true, true);
    story.tutorials = vec![0, 0b101, 1];
    let puppet = |number, owner, joined| StoryPuppet {
        number,
        template: PUPPET.into(),
        owner: Some(owner),
        joined,
    };
    story.puppets = vec![puppet(0, OTHER.0, true), puppet(1, 7, false)];
    for (character, n) in story.party.iter_mut().zip(1u8..) {
        character.locals = vec![
            (0, u32::from(n), 1),
            (1, u32::from(n) + 10, i32::from(n) * 7),
        ];
        character.unspent = n;
    }
    let guard = key(level, GUARD)?;
    let [x, y, z] = level.placed()[guard.index as usize].position;
    let (trap, trap_kept) = (key(level, TRAP)?, key(level, TRAP_KEPT)?);
    let here = story.place.module.to_ascii_lowercase();
    let kept = story
        .visited
        .get_mut(&here)
        .ok_or("the story has no module here")?;
    kept.destroyed.push(trap);
    kept.locals.push((trap_kept, 1, 2, 11));
    (kept.module_locals, kept.area_locals) = (vec![(1, 1, 5)], vec![(0, 2, 1)]);
    kept.creatures = vec![StoryCreature {
        key: guard,
        at: Some(([x + 1.0, y + 1.0, z].map(crate::story::to_mm), 45.0)),
        hp: Some(1_234),
        faction: Some(2),
        ..StoryCreature::default()
    }];
    story.visited.insert(
        LEFT.into(),
        StoryModule {
            spawns_ran: true,
            module_locals: vec![(1, 3, 4)],
            area_locals: vec![(0, 1, 1)],
            ..StoryModule::default()
        },
    );
    Ok(story)
}

fn keeps_every_fact(base: &Story, level: &sim::Level) -> Result<String, String> {
    round_trip(&every_fact(base, level)?, level, &[], &[])
}

/// A world just restored, as the hook checks see it.
struct Waiting {
    /// Each script waiting to run, with who enters for it.
    pending: Vec<(String, Option<u32>)>,
    /// Whether `GetLoadFromSaveGame` returns 1 in the first step.
    flag: bool,
    /// Whether the trigger the story destroyed has an object.
    trap_there: bool,
    /// The creatures of the companion the first seat plays and of the
    /// other companion.
    played: Option<u32>,
    other: Option<u32>,
}

impl Waiting {
    /// `story` restored in `level`.
    fn after(story: &Story, level: &sim::Level) -> Result<Waiting, String> {
        let (mut world, _) = story.restore(level, 1, &|_| None)?;
        let trap = key(level, TRAP)?.index;
        let trap_there = world
            .snapshot()
            .entities
            .iter()
            .any(|entity| entity.kind == sim::Kind::Object(ObjectKind::Trigger, trap));
        let state = world.script_state();
        let pending = state.pending.iter();
        Ok(Waiting {
            pending: pending
                .map(|pending| (pending.script.clone(), pending.entering.map(|id| id.0)))
                .collect(),
            flag: state.load_from_save,
            trap_there,
            played: state.party.switched_body(),
            other: state
                .party
                .available
                .get(&OTHER.0)
                .and_then(|npc| npc.object),
        })
    }

    /// Whether `script` waits.
    fn waits(&self, script: &str) -> bool {
        self.pending.iter().any(|(waiting, _)| waiting == script)
    }

    /// Who enters for each run of `script` waiting.
    fn entering(&self, script: &str) -> Vec<Option<u32>> {
        let found = self.pending.iter().filter(|(waiting, _)| waiting == script);
        found.map(|(_, entering)| *entering).collect()
    }
}

fn resumes(base: &Story, level: &sim::Level) -> Result<String, String> {
    let grown = probe_level(true)?;
    let story = every_fact(base, level)?;
    let mut fresh = story.clone();
    fresh
        .visited
        .remove(&story.place.module.to_ascii_lowercase());
    let (resumed, first) = (
        Waiting::after(&story, &grown)?,
        Waiting::after(&fresh, &grown)?,
    );
    let (played, other) = (resumed.played, resumed.other);
    let named = [
        (
            "no spawn script of a placement the story had",
            !resumed.waits(&spawn_script(GUARD)) && !resumed.waits(&spawn_script(IDLE)),
        ),
        (
            "the newcomer's spawn script",
            resumed.waits(&spawn_script(NEWCOMER)),
        ),
        ("the module load script", resumed.waits(MODULE_LOAD)),
        (
            "the module's entry script for the companion played",
            played.is_some() && resumed.entering(MODULE_ENTER) == [played],
        ),
        (
            "the area's for it and the other companion",
            other.is_some() && resumed.entering(AREA_ENTER) == [played, other],
        ),
        ("the load flag", resumed.flag),
        ("no trigger destroyed", !resumed.trap_there),
        (
            "on a first visit every spawn script",
            [GUARD, IDLE, NEWCOMER]
                .iter()
                .all(|tag| first.waits(&spawn_script(tag))),
        ),
        (
            "on a first visit the module load script",
            first.waits(MODULE_LOAD),
        ),
        ("on a first visit no load flag", !first.flag),
    ];
    let wrong: Vec<&str> = named
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(name, _)| *name)
        .collect();
    check(
        wrong.is_empty(),
        format!(
            "wrong: {wrong:?}; waiting {:?}; on a first visit {:?}",
            resumed.pending, first.pending
        ),
    )
}

/// The story asking to arrive at the waypoint, and at one the module
/// lacks, 3 m from where the leader stood: the leader stands at the
/// waypoint facing its way, else at the story's position facing the
/// story's way with a line said.
fn arrives(base: &Story, level: &sim::Level) -> Result<String, String> {
    let waypoint = level.placed()[key(level, ARRIVAL)?.index as usize].position;
    let [x, y, z] = base.place.position;
    let away = [x, y - 3.0, z];
    let mut seen = Vec::new();
    for (tag, want, facing) in [
        (ARRIVAL, waypoint, ARRIVAL_YAW),
        ("wp_probe_missing", away, 0.0),
    ] {
        let mut story = base.clone();
        story.place.position = away;
        (story.place.facing, story.place.waypoint) = (0.0, tag.into());
        story.place.at_waypoint = true;
        let (mut world, said) = story.restore(level, 1, &|_| None)?;
        let snapshot = world.snapshot();
        let leader = snapshot
            .body(sim::Seat(0))
            .ok_or("the restore has no leader")?;
        let off = (leader.position[0] - want[0]).hypot(leader.position[1] - want[1]);
        let turned = leader.player.map_or(f32::NAN, |player| player.view[1]) - facing;
        let told = tag == ARRIVAL || said.iter().any(|line| line.contains("no waypoint"));
        let ok = off <= PLACE_SLACK_M && turned.abs() < 1.0 && told;
        seen.push((tag, ok, off, turned));
    }
    check(
        seen.iter().all(|(_, ok, ..)| *ok),
        format!("(waypoint, right, metres off, degrees turned): {seen:?}"),
    )
}

/// Every field schema 2 added to the story, by where it is in the JSON.
const SCHEMA_2_TOP: [&str; 8] = [
    "unselectable",
    "switched",
    "switched_xp",
    "solo",
    "no_map",
    "no_regen",
    "tutorials",
    "puppets",
];
const SCHEMA_2_PLACE: [&str; 1] = ["at_waypoint"];
const SCHEMA_2_CHARACTER: [&str; 2] = ["locals", "unspent"];
const SCHEMA_2_MODULE: [&str; 3] = ["module_locals", "area_locals", "creatures"];
const SCHEMA_2_ITEM: [&str; 1] = ["infinite"];
/// The module objects, the last fields schema 2 added.
const MODULE_OBJECTS: [&str; 4] = ["spawned", "contents", "stores", "encounters"];

/// `value` (a JSON object) without `keys`.
fn without(value: &mut serde_json::Value, keys: &[&str]) {
    if let Some(fields) = value.as_object_mut() {
        for key in keys {
            fields.remove(*key);
        }
    }
}

/// Each module of `value` (a story's JSON) without `keys`.
fn modules_without(value: &mut serde_json::Value, keys: &[&str]) {
    let modules = value["visited"].as_object_mut();
    for kept in modules.into_iter().flat_map(|modules| modules.values_mut()) {
        without(kept, keys);
    }
}

/// Each item the party holds in `value` (a story's JSON) without `keys`.
fn items_without(value: &mut serde_json::Value, keys: &[&str]) {
    let holders = value["items"].as_object_mut();
    let items = holders
        .into_iter()
        .flat_map(|holders| holders.values_mut())
        .filter_map(|items| items.as_array_mut())
        .flatten();
    for item in items {
        without(item, keys);
    }
}

fn schema_1(base: &Story, level: &sim::Level) -> Result<String, String> {
    let story = every_fact(base, level)?;
    let mut value = serde_json::to_value(&story).map_err(|error| error.to_string())?;
    without(&mut value, &SCHEMA_2_TOP);
    value["schema"] = serde_json::json!(1);
    without(&mut value["place"], &SCHEMA_2_PLACE);
    for character in value["party"].as_array_mut().into_iter().flatten() {
        without(character, &SCHEMA_2_CHARACTER);
    }
    modules_without(&mut value, &SCHEMA_2_MODULE);
    modules_without(&mut value, &MODULE_OBJECTS);
    items_without(&mut value, &SCHEMA_2_ITEM);
    let old: Story = serde_json::from_value(value).map_err(|error| error.to_string())?;
    let mut want = story;
    want.schema = 1;
    want.without_schema_2();
    check(
        old == want,
        "a story of schema 1 reads schema 2's fields as empty".into(),
    )?;
    round_trip(&old, level, &[], &[])
}

/// `every_fact` as phase 2a of the import wrote it: schema 2, without the
/// module objects and without whether an item never runs out.
fn phase_2a(base: &Story, level: &sim::Level) -> Result<String, String> {
    let story = every_fact(base, level)?;
    let mut value = serde_json::to_value(&story).map_err(|error| error.to_string())?;
    modules_without(&mut value, &MODULE_OBJECTS);
    items_without(&mut value, &SCHEMA_2_ITEM);
    let old: Story = serde_json::from_value(value).map_err(|error| error.to_string())?;
    let mut want = story;
    for kept in want.visited.values_mut() {
        (kept.spawned, kept.contents, kept.stores, kept.encounters) = Default::default();
    }
    for item in want.items.values_mut().flatten() {
        item.infinite = None;
    }
    check(
        old == want,
        "a story without the module objects reads them as empty".into(),
    )?;
    round_trip(&old, level, &[], &[])
}
