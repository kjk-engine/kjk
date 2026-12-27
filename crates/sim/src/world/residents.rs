//! The residents a living area has beside the module's own creatures
//! (`crates/living`): they are put into the area once, by the authority, as
//! things made in play, so a save, a stash and a co-op guest have them like
//! any other. The module's scripts never get to know them
//! (`ObjectData::resident`). One who begins a conversation is known to the
//! scripts of that conversation alone, by its id (`View::unlisted`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy_ecs::prelude::*;
use script_ncs::vm::ObjectId;
use sim_core::cold_cx::KvSync;
use sim_world::ModNavGoals;
use sim_world::combat::idle::{Acting, of_life};
use sim_world::kv::ModKvStore;
use sim_world::object::{LIVING_GOALS, LIVING_STORE, RESIDENT};
use sim_world::parley::Parley;

use super::{Fighting, Id, Level, Lifetime, Module, NextId, Object, Placed, Player, Static};
use crate::SimId;
use crate::module::{ObjectData, ObjectKind};
use crate::script::dialogue::{Said, Start, says_over};
use crate::script::{Cast, Library, Report, State, Thing, View};
use crate::snapshot::{Going, ObjectState, Snapshot, Spawned};

/// The residents of a level, by template: the facts of each, with the spot
/// it is first put on.
#[derive(Default)]
pub struct Residents(pub BTreeMap<String, Arc<ObjectData>>);

/// The world has yet to be looked over for residents that are missing or
/// too many. A world is made from a snapshot far more often than an area is
/// entered, and most levels have no residents: there this is never put in.
#[derive(Resource)]
pub(super) struct Unsettled;

/// Whether a character plays a living area's clip.
fn lives(acting: Option<Acting>) -> bool {
    acting.is_some_and(|acting| of_life(acting.animation))
}

/// Whether `template` is a resident's whom `level` does not have. The one
/// that `settle` leaves in the place of such a resident's is nobody's.
fn gone(level: &Level, template: &str) -> bool {
    template.starts_with(RESIDENT)
        && template != RESIDENT
        && !level.residents.0.contains_key(template)
}

/// Makes `world`, which is made from `snapshot`, ready for the residents of
/// `level`.
pub(super) fn await_all(world: &mut World, level: &Level, snapshot: &Snapshot) {
    match unsettled(level, snapshot) {
        true => world.insert_resource(Unsettled),
        false => drop(world.remove_resource::<Unsettled>()),
    }
    // What they have been told is read from the scripts' own state, which a
    // save has (`listen`).
    match level.residents.0.is_empty() {
        true => drop(world.remove_resource::<Parley>()),
        false => world.insert_resource(Parley::default()),
    }
}

/// Whether a world of `level` made from `snapshot` has to be looked over.
fn unsettled(level: &Level, snapshot: &Snapshot) -> bool {
    let made = |template: &str| (snapshot.spawned.iter()).any(|made| made.template == template);
    (snapshot.spawned.iter()).any(|made| gone(level, &made.template))
        || match level.residents.0.is_empty() {
            true => {
                (snapshot.entities.iter())
                    .any(|entity| lives(entity.fighter.as_ref().and_then(|it| it.acting)))
                    || (snapshot.mod_nav_goals.iter())
                        .any(|(_, goal)| goal.owner_mod == LIVING_GOALS)
                    || (snapshot.mod_kv.iter())
                        .any(|told| told.mod_id == LIVING_STORE && !told.entries.is_empty())
            }
            false => level.residents.0.keys().any(|template| !made(template)),
        }
}

/// Puts in the residents the area has never had, and takes out those it has
/// no more: the mod is another since the save, or the option was turned off.
/// Should they come back they are new. Where no people live, nobody does what
/// they do, and no player's view is told of any.
pub(super) fn settle(world: &mut World) {
    world.remove_resource::<Unsettled>();
    let level = world.resource::<Static>().0.clone();
    let had = world.resource::<Module>().instances.clone();
    let left: Vec<Entity> = (world.query::<(Entity, &Object)>().iter(world))
        .filter(|(_, object)| {
            (had.made_from(object.index)).is_some_and(|made| gone(&level, &made.template))
        })
        .map(|(entity, _)| entity)
        .collect();
    for entity in left {
        world.despawn(entity);
    }
    let placed = level.placed().len() as u32;
    for (number, made) in (placed..).zip(had.made()) {
        if gone(&level, &made.template) {
            (world.resource_mut::<Module>().instances).retire(number, RESIDENT);
        }
    }
    if level.residents.0.is_empty() {
        for mut fighting in world.query::<&mut Fighting>().iter_mut(world) {
            if lives(fighting.0.acting) {
                fighting.0.acting = None;
            }
        }
        (world.resource_mut::<ModNavGoals>().0).retain(|_, goal| goal.owner_mod != LIVING_GOALS);
        forget(&mut world.resource_mut::<ModKvStore>(), level.name());
        return;
    }
    let missing = (level.residents.0.iter())
        .filter(|(template, _)| had.made().iter().all(|made| made.template != **template));
    for (template, facts) in missing {
        let id = {
            let mut next = world.resource_mut::<NextId>();
            next.0 += 1;
            SimId(next.0 - 1)
        };
        let made = Spawned {
            kind: ObjectKind::Creature,
            template: template.clone(),
            yaw: facts.yaw,
            holds: Vec::new(),
        };
        let index = (world.resource_mut::<Module>().instances).make(&level, made);
        let entity = crate::install::placed(id, index, facts);
        let (Some(player), Some(fighter)) = (entity.player, entity.fighter) else {
            continue;
        };
        world.spawn((
            Id(id),
            Object {
                kind: ObjectKind::Creature,
                index,
                state: entity.object.unwrap_or(ObjectState::default()),
                facts: Some(facts.clone()),
            },
            Placed(entity.position),
            Player(player),
            Fighting(fighter),
        ));
    }
}

/// Takes what is known of the people of `module` out of `store`, and what the
/// players' views are told of anybody.
fn forget(store: &mut ModKvStore, module: &str) {
    let Some(own) = store.namespaces().get(LIVING_STORE) else {
        return;
    };
    let module = module.to_ascii_lowercase();
    let known = (own.authority_only.keys())
        .filter(|key| key.split_once('/').is_some_and(|(of, _)| of == module))
        .map(|key| (KvSync::AuthorityOnly, key.clone()));
    let told = (own.all_peers.keys()).map(|key| (KvSync::AllPeers, key.clone()));
    let gone: Vec<(KvSync, String)> = known.chain(told).collect();
    for (sync, key) in gone {
        store.remove(LIVING_STORE, sync, &key);
    }
}

/// Takes the dead residents away a while after, as other creatures are
/// (`super::remains`). They leave nothing behind.
pub(super) fn bury(world: &mut World) {
    /// It looks for them every so many steps of so many ms. The steps' own
    /// number starts anew in every session.
    const EVERY: u64 = 64;
    const STEP: u64 = 8;
    let none = world.resource::<Static>().0.residents.0.is_empty();
    let step = world.resource::<super::Clock>().time_ms / STEP;
    if none || !step.is_multiple_of(EVERY) {
        return;
    }
    let remains = &world.resource::<super::RuleBookRes>().0.items.remains;
    let (stays, fades) = (remains.destroy_ms, remains.fade_ms);
    let dead: Vec<(Entity, u32)> = world
        .query_filtered::<(Entity, &Object, &Fighting), Without<Lifetime>>()
        .iter(world)
        .filter(|(_, object, fighting)| is_one(Some(object)) && fighting.0.dead())
        .map(|(entity, object, _)| {
            let body = object.facts.as_ref().and_then(|facts| facts.body);
            (entity, body.map_or(stays, |body| body.destroy_ms))
        })
        .collect();
    for (entity, stays) in dead {
        world.entity_mut(entity).insert(Lifetime {
            left_ms: stays + fades,
            going: Some(Going::Fades(fades)),
        });
    }
}

/// Whether a resident may open the level's thing `index`. To them any other
/// shut door is a wall.
pub(super) fn opens(level: &Level, index: u32) -> bool {
    (level.placed().get(index as usize)).is_some_and(|object| object.opens_unheard())
}

/// Whether `object` is one of the residents.
pub(super) fn is_one(object: Option<&Object>) -> bool {
    object
        .and_then(|object| object.facts.as_deref())
        .is_some_and(ObjectData::resident)
}

/// The ids of the residents among `objects`.
pub(super) fn ids<'a>(objects: impl Iterator<Item = (&'a Id, &'a Object)>) -> BTreeSet<SimId> {
    (objects.filter(|(_, object)| is_one(Some(object))))
        .map(|(id, _)| id.0)
        .collect()
}

/// `cast` as the scripts hear of it, who know none of `residents`: aimed at
/// nobody if it was aimed at one of them. They hear of none by a resident.
pub(super) fn heard(residents: &BTreeSet<SimId>, cast: &Cast) -> Option<Cast> {
    let known = |id: ObjectId| !residents.contains(&SimId(id.0));
    let mut cast = known(cast.caster).then(|| cast.clone())?;
    if !known(cast.target) {
        cast.target = ObjectId::INVALID;
    }
    cast.caught.retain(|id| known(*id));
    cast.rolled.retain(|(id, _)| known(*id));
    Some(cast)
}

/// The local booleans scripts have set on object `id`.
fn locals(state: &State, id: u32) -> impl Iterator<Item = (i32, i32)> + '_ {
    /// Which of an object's locals the booleans are.
    const BOOLEANS: u8 = 0;
    (state.locals)
        .range((id, BOOLEANS, i32::MIN)..=(id, BOOLEANS, i32::MAX))
        .map(|(&(_, _, index), &value)| (index, value))
}

/// Whether resident `id` begins a conversation, is in one or was in one.
pub(super) fn talks(id: SimId, state: &State, parley: Option<&Parley>) -> bool {
    parley.is_some_and(|parley| parley.hails.iter().any(|hail| hail.by == id))
        || (state.talk.conversations.iter()).any(|talk| talk.owner.0 == id.0)
        || locals(state, id.0).next().is_some()
}

/// Takes the residents off the list of the things that scripts find.
pub(super) fn take_off(list: &mut Vec<Thing>) -> Vec<Thing> {
    let is_one = |thing: &mut Thing| thing.facts.as_ref().is_some_and(|facts| facts.resident());
    list.extract_if(.., is_one).collect()
}

/// The conversations that residents begin. What an earlier one left on the
/// resident is gone.
pub(super) fn hail(view: &View, state: &mut State, parley: &mut Parley) {
    for hail in parley.hails.drain(..) {
        let owner = ObjectId(hail.by.0);
        state.locals.retain(|(object, ..), _| *object != hail.by.0);
        parley.answers.remove(&hail.by.0);
        state.talk.asked.push(Start {
            owner,
            pc: view.pc_for(&state.party, ObjectId(hail.whom.0)),
            asker: ObjectId::INVALID,
            partner: ObjectId::INVALID,
            dialog: hail.dialog,
            bark: false,
            cue: None,
            after_talk: None,
        });
    }
}

/// What residents say in passing, to nobody who has to answer. While a
/// conversation or a cutscene holds the world (`held`) nobody does.
pub(super) fn say(
    library: &Library,
    (state, report): (&mut State, &mut Report),
    parley: &mut Parley,
    (now, held): (u64, bool),
    book: &rules::RuleBook,
) {
    for say in parley.says.drain(..).filter(|_| !held) {
        let entry = say.entry as usize;
        let known = (library.dialogue(&say.dialog)).is_some_and(|dlg| dlg.entries.len() > entry);
        if known {
            let text = Said::Entry {
                dialog: say.dialog,
                entry: say.entry,
            };
            let said = (ObjectId(say.by.0), text);
            says_over(library, state, report, now, said, book);
        }
    }
}

/// What the conversations' scripts have set on the residents who talk.
pub(super) fn listen(unlisted: &[Thing], state: &State, parley: &mut Parley) {
    for thing in unlisted {
        let bits = (locals(state, thing.id.0))
            .filter(|&(index, value)| value != 0 && (0..64).contains(&index))
            .fold(0, |bits, (index, _)| bits | 1u64 << index);
        parley.answers.insert(thing.id.0, bits);
    }
}
