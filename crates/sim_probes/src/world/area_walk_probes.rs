//! A script's search that begins with the whole area and goes on with a shape
//! (`kjk sim probes --only "area walk"`), on the proving ground, no install.
//!
//! TSL's repaired protocol droids blow up with such a script. Its loop begins
//! with `GetFirstObjectInArea` and goes on with `GetNextObjectInShape`. KOTOR
//! keeps one place in the area's list of objects for the two, and the list runs
//! along X. So the blast reaches the first creature of the list, wherever it
//! stands, and then everyone in the sphere round the droid.
//!
//! - The blast here hurts the first of the list and the two beside the one that
//!   sets it off. It hurts neither the player, who comes first by id but not by
//!   X, nor the one who stands out of reach.
//! - It hurts the same ones when the script searched a shape to its end before,
//!   as an AI script in the same step does.
//! - A search of a shape inside a walk of the whole area does not end the walk,
//!   which gives each creature once, in the order of X.

use super::SimWorld;
use crate::combat::Sheet;
use crate::input::{Command, Seat, TickInput};
use crate::module::{ObjectData, ObjectKind, Placement};
use crate::probe::{Checks, check};
use crate::script::Pending;
use crate::snapshot::Snapshot;
use crate::{Level, StepReason, WorldConfig};
use script_ncs::vm::ObjectId;

const MSEC: u32 = 8;
/// How many steps a blast is given to land.
const LANDS: usize = 4;
/// What the blast takes, in hundredths of a hit point.
const BLAST: i32 = 500;
/// The one that sets the blast off.
const DROID: &str = "droid";
/// Every creature, and where it stands on the proving ground's axes (metres).
/// The blast reaches 2 m. The ground is turned, so the probe reads their X
/// coordinates from the world.
const SPOTS: [(&str, [f32; 2]); 5] = [
    ("first", [-7.0, 4.0]),
    (DROID, [6.0, 0.0]),
    ("beside", [6.0, 1.5]),
    ("beside_too", [7.0, -1.0]),
    ("out_of_reach", [6.0, -4.5]),
];

const ROUTINES: &str = "
int FALSE = 0;
int DURATION_TYPE_INSTANT = 0;
int OBJECT_TYPE_CREATURE = 1;
int DAMAGE_TYPE_PIERCING = 2;
int SHAPE_SPHERE = 4;
// 0
void SetCustomToken(int nCustomTokenNumber, string sTokenValue);
// 1
string GetTag(object oObject);
// 2
int GetIsObjectValid(object oObject);
// 3
location GetLocation(object oObject);
// 4
object GetFirstObjectInArea(object oArea = OBJECT_INVALID, int nObjectFilter = OBJECT_TYPE_CREATURE);
// 5
object GetNextObjectInArea(object oArea = OBJECT_INVALID, int nObjectFilter = OBJECT_TYPE_CREATURE);
// 6
object GetFirstObjectInShape(int nShape, float fSize, location lTarget, int bLineOfSight = FALSE, int nObjectFilter = OBJECT_TYPE_CREATURE, vector vOrigin = [0.0, 0.0, 0.0]);
// 7
object GetNextObjectInShape(int nShape, float fSize, location lTarget, int bLineOfSight = FALSE, int nObjectFilter = OBJECT_TYPE_CREATURE, vector vOrigin = [0.0, 0.0, 0.0]);
// 8
effect EffectDamage(int nDamageAmount, int nDamageType = DAMAGE_TYPE_PIERCING, int nDamagePower = 0);
// 9
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration = 0.0f);
";

/// The scripts: a blast, one after a search of a shape, and a walk of the area
/// with a search in it that writes the tags it meets into token 1.
const SCRIPTS: [(&str, &str); 3] = [
    ("blast", "void main() { Blast(); }"),
    ("search_and_blast", "void main() { Search(); Blast(); }"),
    (
        "walk",
        "void main() {
            string sMet;
            object oMet = GetFirstObjectInArea();
            while (GetIsObjectValid(oMet)) {
                Search();
                sMet = sMet + GetTag(oMet) + \",\";
                oMet = GetNextObjectInArea();
            }
            SetCustomToken(1, sMet);
        }",
    ),
];
const FUNCTIONS: &str = "
void Search() {
    location lHere = GetLocation(OBJECT_SELF);
    object oNear = GetFirstObjectInShape(SHAPE_SPHERE, 2.0, lHere);
    while (GetIsObjectValid(oNear))
        oNear = GetNextObjectInShape(SHAPE_SPHERE, 2.0, lHere);
}

void Blast() {
    location lHere = GetLocation(OBJECT_SELF);
    object oHurt = GetFirstObjectInArea();
    while (GetIsObjectValid(oHurt)) {
        if (oHurt != OBJECT_SELF)
            ApplyEffectToObject(DURATION_TYPE_INSTANT, EffectDamage(5), oHurt);
        oHurt = GetNextObjectInShape(SHAPE_SPHERE, 2.0, lHere);
    }
}
";

pub fn probes() -> Checks {
    vec![
        ("blast_from_the_area", blast("blast")),
        ("blast_after_a_search", blast("search_and_blast")),
        ("walk_round_a_search", walk()),
    ]
}

fn level() -> Result<Level, String> {
    let catalog = script_ncs::catalog::Catalog::parse(ROUTINES).map_err(|e| format!("{e:?}"))?;
    let mut scripts = Vec::new();
    for (name, main) in SCRIPTS {
        let source = format!("{FUNCTIONS}{main}");
        let compiled = script_ncs::compile::compile(name, source.as_bytes(), &|_| None, &catalog);
        scripts.push((
            name,
            compiled.map_err(|error| format!("{name}: {error:?}"))?,
        ));
    }
    let ground = crate::determinism::proving_ground();
    let mut module = (**ground.module().ok_or("the ground has no module")?).clone();
    for (tag, [x, y]) in SPOTS {
        let at = crate::determinism::ground_point(x, y, 0.0);
        module.placements.push(Placement::Own(ObjectData {
            sheet: Some(Sheet::dev_soldier()),
            ..ObjectData::bare(ObjectKind::Creature, tag, at)
        }));
    }
    Ok(ground
        .with_module(module)
        .with_scripts(crate::probe::library(ROUTINES, scripts)))
}

fn step(world: &mut SimWorld) -> Snapshot {
    let mut input = TickInput::default();
    input.insert(Seat(0), Command::default());
    let tick = world.tick() + 1;
    crate::step(world, tick, &input, MSEC, StepReason::Authority)
}

/// Everybody by tag, in the order of their X coordinates, with their hit
/// points. The player has no tag.
fn everybody(world: &SimWorld, snapshot: &Snapshot) -> Vec<(String, u32, i32)> {
    let objects = crate::Instances::in_snapshot(world.level(), snapshot);
    let mut found: Vec<_> = (snapshot.entities.iter())
        .filter_map(|entity| Some((entity, entity.fighter.as_ref()?.hp)))
        .map(|(entity, hp)| {
            let tag = (objects.of_entity(entity)).map_or(String::new(), |data| data.tag.clone());
            (entity.position[0], (tag, entity.id.0, hp))
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, who)| who).collect()
}

/// The world a step in, and everybody in it, once `script` has run for the
/// droid. The snapshot is the one of the step it ran in.
type Ran = (Vec<(String, u32, i32)>, Snapshot, SimWorld);

fn ran(script: &str) -> Result<Ran, String> {
    let mut world =
        SimWorld::new(WorldConfig::one_seat(), level()?).map_err(|error| error.to_string())?;
    let start = step(&mut world);
    let before = everybody(&world, &start);
    let droid = (before.iter())
        .find(|(tag, ..)| tag == DROID)
        .ok_or("no droid")?
        .1;
    let mut state = world.script_state().clone();
    state
        .pending
        .push_back(Pending::new(script, ObjectId(droid)));
    world.set_script_state(state);
    let after = step(&mut world);
    Ok((before, after, world))
}

fn blast(script: &str) -> Result<String, String> {
    let (before, _, mut world) = ran(script)?;
    let mut after = step(&mut world);
    for _ in 1..LANDS {
        after = step(&mut world);
    }
    let after = everybody(&world, &after);
    let hurt: Vec<&str> = (before.iter())
        .filter(|(_, id, hp)| (after.iter()).any(|(_, who, now)| who == id && *now == hp - BLAST))
        .map(|(tag, ..)| tag.as_str())
        .collect();
    let order: Vec<&str> = before.iter().map(|(tag, ..)| tag.as_str()).collect();
    let mut wanted = vec!["beside", "beside_too", order[0]];
    let mut got = hurt.clone();
    wanted.sort_unstable();
    got.sort_unstable();
    check(
        order[0] == "first" && got == wanted && after.len() == before.len(),
        format!("along X {order:?} (the player has no tag), hurt {hurt:?}"),
    )
}

fn walk() -> Result<String, String> {
    let (before, after, _) = ran("walk")?;
    let met = (after.talk.tokens.get(&1)).map_or("", String::as_str);
    let wanted: String = before.iter().map(|(tag, ..)| format!("{tag},")).collect();
    check(met == wanted, format!("met {met:?} of {wanted:?}"))
}
