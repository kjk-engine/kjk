//! The probes of the flags scripts set on creatures, which a story keeps
//! (`kjk sim probes`, group "save story"). Two copies of the proving ground
//! stand for the module the party is in and a module it has left. The
//! module the party is in has a creature placement that it places hurt.
//! The script library has a creature that scripts make and the templates
//! of two companions.
//! - A story sets every flag to other than its template's value on the
//!   creature placement, on a creature a script made, on the player's
//!   character and on the companion in the party. It sets Min1HP and Plot
//!   on the companion away from the party, and the flags the scripts' state
//!   keeps on a creature a script made in the module left. Restored and
//!   written again, the story is itself.
//! - Restored, the world has each of those flags where kjk keeps it: the
//!   creatures' sheets and fighters, the sheet the party table keeps for
//!   the companion away, and the scripts' state under each creature's id.
//! - A story that sets Min1HP on the creature a script made in the module
//!   left restores it with that creature's template's Min1HP, and the
//!   restore says so in a line.
//! - A story written before the flags were kept reads every flag as none,
//!   and it restores and writes again as itself.

use std::sync::Arc;

use sim::combat::Sheet;
use sim::combat::sheet::flags as sheet_flags;
use sim::module::{ObjectData, ObjectKind, Placement};
use sim::probe::check;
use sim::script::State;
use sim::{EntityState, Kind};

use super::{round_trip, saved};
use crate::story::{
    CreatureFlags, Flag, OriginKey, Story, StoryCharacter, StoryCreature, StoryFlags, StoryModule,
    StoryPlacement, StorySpawned,
};

/// The module the party is in, and the module it left.
const HERE: &str = "probe_flags";
const LEFT: &str = "probe_flags_left";

/// The creature placement, which the module places 3 hit points short of
/// its most.
const GUARD: &str = "probe_flag_guard";
const GUARD_HIT_POINTS: (i32, i32) = (7, 10);

/// The creature scripts make, and the companions by `NPC_*` number and
/// template: one in the party and one away from it.
const SPAWNLING: &str = "n_probe_flagged";
const MEMBER: (u8, &str) = (5, "p_probe_flag_member");
const AWAY: (u8, &str) = (6, "p_probe_flag_away");

/// The checks, in the order the module documentation lists them.
pub(super) fn checks() -> sim::probe::Checks {
    let made = (|| {
        let (here, left) = (level(HERE)?, level(LEFT)?);
        let story = story(&here, &left)?;
        Ok::<_, String>((here, story))
    })();
    let (here, story) = match made {
        Ok(made) => made,
        Err(why) => return vec![("story_flags_ground", Err(why))],
    };
    vec![
        (
            "story_keeps_creature_flags",
            round_trip(&story, &here, &[], &[]),
        ),
        ("story_restores_creature_flags", restores(&story, &here)),
        (
            "story_says_flags_a_module_left_lacks",
            left_lacks(&story, &here),
        ),
        ("story_without_flags_restores", without_flags(&story, &here)),
    ]
}

/// The proving ground as module `name`, with the creature placement, and
/// the library of the templates of the creature scripts make and of the
/// companions.
fn level(name: &str) -> Result<sim::Level, String> {
    let ground = sim::determinism::proving_ground_named(name);
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let [x, y, z] = data.entry.position;
    let creature =
        |tag: &str, position| ObjectData::creature(tag, tag, position, Sheet::dev_soldier());
    data.placements.push(Placement::Own(ObjectData {
        hit_points: Some(GUARD_HIT_POINTS),
        ..creature(GUARD, [x + 3.0, y, z])
    }));
    let templates = [SPAWNLING, MEMBER.1, AWAY.1].map(|template| {
        let facts = creature(template, [0.0; 3]);
        (template.to_string(), Arc::new(facts))
    });
    let library =
        sim::script::Library::new(Default::default(), Default::default(), Default::default())
            .with_creatures(templates.into());
    Ok(ground.with_module(data).with_scripts(library))
}

/// The key of `level`'s placement tagged `tag`.
fn key(level: &sim::Level, tag: &str) -> Result<OriginKey, String> {
    let roster = sim::reconcile::roster(level.placed());
    let (index, origin) = roster
        .iter()
        .enumerate()
        .find(|(_, origin)| origin.tag == tag)
        .ok_or(format!("the ground has no {tag}"))?;
    Ok(OriginKey::of(index as u32, origin))
}

/// Each flag set to other than its value on a creature that no template
/// and no script has set it on. The probes' templates set none.
fn every() -> StoryFlags {
    let placed = CreatureFlags::default();
    let mut flipped = placed;
    for flag in Flag::ALL {
        flipped.set(flag, !placed.get(flag));
    }
    StoryFlags::between(placed, flipped)
}

/// A companion of `number` and `template`, at full points.
fn companion((number, template): (u8, &str), member: bool) -> StoryCharacter {
    let sheet = Sheet::dev_soldier();
    StoryCharacter {
        npc: Some(number),
        template: template.into(),
        member,
        level: sheet.level,
        abilities: sheet.abilities,
        skills: sheet.skills,
        max_hp: sheet.max_hp,
        hp: i32::from(sheet.max_hp) * 100,
        max_fp: sheet.max_fp,
        ..StoryCharacter::default()
    }
}

/// The creature scripts made in a module whose entry is at `entry`, with
/// `flags`, and its template's tag when the module is the one the party is
/// in (`here`).
fn spawnling(entry: [f32; 3], here: bool, flags: StoryFlags) -> StorySpawned {
    let [x, y, z] = entry.map(crate::story::to_mm);
    StorySpawned {
        kind: ObjectKind::Creature.name().into(),
        template: SPAWNLING.into(),
        tag: if here {
            SPAWNLING.into()
        } else {
            String::new()
        },
        position: [x + 1.0, y + 2.0, z],
        facing: 45.0,
        hp: Some(555),
        flags,
        ..StorySpawned::default()
    }
}

/// Where `level`'s module puts an arrival.
fn entry(level: &sim::Level) -> Result<[f32; 3], String> {
    Ok(level
        .module()
        .ok_or("the ground has no module")?
        .entry
        .position)
}

/// The story of a new world of `here` with both companions, restored and
/// written once so that its characters are as a restore makes them, then
/// with the flags the module documentation lists.
fn story(here: &sim::Level, left: &sim::Level) -> Result<Story, String> {
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), here.clone())
        .map_err(|error| error.to_string())?;
    let mut story = Story::of(&saved(&mut world, here), here);
    story
        .party
        .extend([companion(MEMBER, true), companion(AWAY, false)]);
    let (mut world, _) = story.restore(here, 1, &|_| None)?;
    let mut story = Story::of(&saved(&mut world, here), here);
    let on_sheet = every().only(Flag::on_sheet);
    for character in &mut story.party {
        character.flags = match character.npc {
            Some(number) if number == AWAY.0 => on_sheet,
            _ => every(),
        };
    }
    let kept = story
        .visited
        .get_mut(HERE)
        .ok_or("the story has no module here")?;
    kept.creatures = vec![StoryCreature {
        key: key(here, GUARD)?,
        flags: every(),
        ..StoryCreature::default()
    }];
    kept.spawned = vec![spawnling(entry(here)?, true, every())];
    let by_id = every().only(|flag| !flag.on_body());
    let roster = sim::reconcile::roster(left.placed());
    story.visited.insert(
        LEFT.into(),
        StoryModule {
            spawns_ran: true,
            roster: roster.iter().map(StoryPlacement::of).collect(),
            spawned: vec![spawnling(entry(left)?, false, by_id)],
            ..StoryModule::default()
        },
    );
    Ok(story)
}

/// The fields of the flags of creature `id` (with `entity`'s sheet and
/// fighter where it has them) in `state` that are not as `want` sets them,
/// read where the sim keeps each one.
fn wrong_flags(
    id: u32,
    entity: Option<&EntityState>,
    state: &State,
    want: &StoryFlags,
) -> Vec<&'static str> {
    let bits = entity
        .and_then(|entity| entity.sheet)
        .map(|sheet| sheet.flags);
    let hidden = entity
        .and_then(|entity| entity.fighter.as_ref())
        .map(|fighter| fighter.hidden);
    let is = |flag: Flag| match flag {
        Flag::MinOneHp => bits.map(|bits| bits & sheet_flags::MIN_ONE_HP != 0),
        Flag::Plot => bits.map(|bits| bits & sheet_flags::PLOT != 0),
        Flag::WillNotRender => hidden,
        Flag::Destroyable => Some(!state.kept.contains(&id)),
        Flag::Commandable => Some(!state.uncommandable.contains(&id)),
        Flag::Listening => Some(state.listening.contains(&id)),
        Flag::NotReorienting => state.orient_on_click.get(&id).map(|turns| !turns),
        Flag::AlwaysUpdate => Some(state.always_update.contains(&id)),
    };
    want.kept()
        .filter(|&(flag, on)| is(flag) != Some(on))
        .map(|(flag, _)| flag.field())
        .collect()
}

/// The first creature of the module the party is in that scripts made of
/// `template`.
fn made_of<'a>(
    here: &sim::Level,
    snapshot: &'a sim::Snapshot,
    template: &str,
) -> Option<&'a EntityState> {
    let instances = sim::instance::Instances::in_snapshot(here, snapshot);
    let placements = here.placed().len() as u32;
    snapshot.entities.iter().find(|entity| match entity.kind {
        Kind::Object(ObjectKind::Creature, number) => {
            number >= placements
                && instances
                    .made_from(number)
                    .is_some_and(|made| made.template == template)
        }
        _ => false,
    })
}

/// The first creature the stash keeps for module `module`.
fn awaited_in(snapshot: &sim::Snapshot, module: &str) -> Option<sim::Awaited> {
    let stashed = snapshot
        .stash
        .iter()
        .find(|stashed| stashed.place.module == module);
    stashed.and_then(|stashed| stashed.awaited.first().copied())
}

fn restores(story: &Story, here: &sim::Level) -> Result<String, String> {
    let (mut world, said) = story.restore(here, 1, &|_| None)?;
    let snapshot = world.snapshot();
    let state = world.script_state();
    let guard = key(here, GUARD)?.index;
    let guard = snapshot
        .entities
        .iter()
        .find(|entity| entity.kind == Kind::Object(ObjectKind::Creature, guard));
    let made = made_of(here, &snapshot, SPAWNLING);
    let player = snapshot.body(sim::Seat(0));
    let member = state
        .party
        .available
        .get(&MEMBER.0)
        .and_then(|npc| npc.object)
        .and_then(|id| snapshot.get(sim::SimId(id)));
    let away = state
        .party
        .available
        .get(&AWAY.0)
        .and_then(|npc| npc.kept.as_ref());
    let left = awaited_in(&snapshot, LEFT);
    let all = every();
    let in_world = |entity: Option<&EntityState>, want: &StoryFlags| match entity {
        Some(entity) => wrong_flags(entity.id.0, Some(entity), state, want),
        None => vec!["no such creature"],
    };
    let away_bits = away.map(|kept| kept.sheet.flags);
    let seen = [
        ("the creature placement", in_world(guard, &all)),
        ("the creature a script made", in_world(made, &all)),
        ("the player's character", in_world(player, &all)),
        ("the companion in the party", in_world(member, &all)),
        (
            "the creature a script made in the module left",
            match left {
                Some(awaited) => {
                    let by_id = all.only(|flag| !flag.on_body());
                    wrong_flags(awaited.id.0, None, state, &by_id)
                }
                None => vec!["no such creature"],
            },
        ),
        (
            "the companion away",
            match away_bits {
                Some(bits)
                    if bits & sheet_flags::MIN_ONE_HP != 0 && bits & sheet_flags::PLOT != 0 =>
                {
                    Vec::new()
                }
                _ => vec!["Min1HP or Plot"],
            },
        ),
    ];
    let wrong: Vec<_> = seen.iter().filter(|(_, wrong)| !wrong.is_empty()).collect();
    check(wrong.is_empty(), format!("wrong: {wrong:?}; said {said:?}"))
}

fn left_lacks(story: &Story, here: &sim::Level) -> Result<String, String> {
    let mut story = story.clone();
    let left = story
        .visited
        .get_mut(LEFT)
        .ok_or("the story has no module left")?;
    for made in &mut left.spawned {
        made.flags.min_one_hp = Some(true);
    }
    let (mut world, said) = story.restore(here, 1, &|_| None)?;
    let told = said
        .iter()
        .any(|line| line.contains("made creature") && line.contains("Min1HP"));
    let awaited = awaited_in(&world.snapshot(), LEFT);
    check(
        told && awaited.is_some(),
        format!("said {said:?}; awaited {awaited:?}"),
    )
}

/// Every set of flags `story` keeps: each character's, each creature
/// placement's and each creature's that scripts made.
fn flag_sets(story: &mut Story) -> impl Iterator<Item = &mut StoryFlags> {
    let party = story.party.iter_mut().map(|character| &mut character.flags);
    let modules = story.visited.values_mut().flat_map(|kept| {
        let placed = kept
            .creatures
            .iter_mut()
            .map(|creature| &mut creature.flags);
        placed.chain(kept.spawned.iter_mut().map(|made| &mut made.flags))
    });
    party.chain(modules)
}

/// `value` as JSON.
fn json(value: &impl serde::Serialize) -> Result<serde_json::Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

/// `story`'s JSON without the flags' fields, as a story written before
/// they were kept has it.
fn unflagged(story: &Story) -> Result<serde_json::Value, String> {
    let fields = json(&every())?;
    let fields: Vec<&String> = fields
        .as_object()
        .into_iter()
        .flatten()
        .map(|(field, _)| field)
        .collect();
    let mut value = json(story)?;
    let strip = |object: &mut serde_json::Value| {
        if let Some(object) = object.as_object_mut() {
            for field in &fields {
                object.remove(*field);
            }
        }
    };
    value["party"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .for_each(strip);
    let modules = value["visited"]
        .as_object_mut()
        .into_iter()
        .flat_map(|modules| modules.values_mut());
    for kept in modules {
        for list in ["creatures", "spawned"] {
            kept[list]
                .as_array_mut()
                .into_iter()
                .flatten()
                .for_each(strip);
        }
    }
    Ok(value)
}

fn without_flags(story: &Story, here: &sim::Level) -> Result<String, String> {
    let mut old: Story =
        serde_json::from_value(unflagged(story)?).map_err(|error| error.to_string())?;
    let mut want = story.clone();
    flag_sets(&mut want).for_each(|flags| *flags = StoryFlags::default());
    check(old == want, format!("read as {old:?}"))?;
    // A story does not write a creature placement that only its flags
    // set apart from how the module places it.
    for kept in old.visited.values_mut() {
        kept.creatures.retain(|creature| {
            creature.at.is_some() || creature.hp.is_some() || creature.faction.is_some()
        });
    }
    round_trip(&old, here, &[], &[])
}
