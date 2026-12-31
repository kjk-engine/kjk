//! An entity between two worlds ([`Traveller`]): it has left the world of one
//! cell and has not arrived in that of another.
//!
//! The universe moves every entity that crosses this way. A player's client
//! moves its own character the same way ahead of the host ([`take_through`]).

use std::sync::Arc;

use bevy_ecs::prelude::Entity;
use bevy_ecs::query::Allow;
use sim_core::SimId;
use sim_core::hooks::ComponentSync;
use sim_core::universe::{Rebase, RigidXform};
use sim_world::components::ComponentSection;
use sim_world::contacts::{ContactList, Contacts};
use sim_world::craft::CraftState;
use sim_world::craft_history::{CraftHistory, CraftPast};
use sim_world::history::{History, RehomedHistory};
use sim_world::motion::Ground;
use sim_world::{
    Absent, Avatar, Away, Benched, Bolt, Clock, Fighting, Id, Object, Placed, Player, PlayerSheet,
    Silent,
};

use crate::anchor::Moving;
use crate::components::ModComponentTables;
use crate::hooks::Hooks;
use crate::kept::KeepsQueries as _;
use crate::module::ObjectData;
use crate::snapshot::{EntityState, Kind, Spawned};
use crate::universe_crossing::{Baggage, speed_up};
use crate::world::crafts;
use crate::world::ground_nav::{FacingGoalEntry, NavGoalEntry};
use crate::world::scripts::Scripts;
use crate::world::sim_v7::{ModFacingGoals, ModNavGoals};
use crate::world::{Lifetime, Module, Motion, SimWorld, Wanderer};

/// What an object was made from, and its facts. The level that the object goes to
/// has no template for it.
type Made = (Spawned, Option<Arc<ObjectData>>);

/// An entity with everything that belongs to it. Its places are in the frame of
/// the cell it goes to.
pub(crate) struct Traveller {
    state: EntityState,
    object: Option<(Object, Made)>,
    placed: Option<Placed>,
    benched: Option<Benched>,
    away: Option<Away>,
    silent: Option<Silent>,
    absent: Option<Absent>,
    wanderer: Option<Wanderer>,
    motion: Option<Motion>,
    lifetime: Option<Lifetime>,
    /// What it is as a craft, or what it has to do with the craft that it is in.
    craft: Option<CraftState>,
    history: Option<RehomedHistory>,
    craft_past: Option<CraftPast>,
    contacts: Option<ContactList>,
    all_peers: Vec<ComponentSection>,
    authority: Vec<ComponentSection>,
    nav_goal: Option<NavGoalEntry>,
    facing_goal: Option<FacingGoalEntry>,
    baggage: Baggage,
}

impl Traveller {
    /// Takes the entity `id` out of the world `from`. `way` leads from the
    /// frame of that cell to the frame of the other. `None` when the world does
    /// not have the entity, and when it is a craft that has no place in the other
    /// frame.
    pub fn leave(from: &mut SimWorld, id: SimId, way: RigidXform) -> Option<Traveller> {
        let mut state = from.entity_state(id)?;
        let mut craft = from.craft(id);
        let body = craft.as_ref().and_then(|craft| craft.body.as_ref());
        if body.is_some_and(|body| !body.reaches(way)) {
            return None;
        }
        let world = &mut from.world;
        let mut all = world.kept_filtered::<(Entity, &Id), Allow<Away>>();
        let (entity, _) = all.iter(world).find(|(_, of)| of.0 == id)?;
        let object = world.get::<Object>(entity).cloned();
        let mut placed = world.get::<Placed>(entity).map(|placed| Placed(placed.0));
        let benched = world
            .get::<Benched>(entity)
            .map(|benched| Benched(benched.0));
        let away = world.get::<Away>(entity).map(|_| Away);
        let silent = world.get::<Silent>(entity).map(|own| Silent(own.0));
        let absent = world.get::<Absent>(entity).copied();
        let wanderer = world.get::<Wanderer>(entity).copied();
        let mut motion = world.get::<Motion>(entity).copied();
        let lifetime = world.get::<Lifetime>(entity).copied();
        world.despawn(entity);
        let object = object.map(|object| {
            let instances = &mut world.resource_mut::<Module>().instances;
            let left = instances.leave(id, object.index);
            (
                object,
                left.expect("every object is in the table of its cell"),
            )
        });
        let history = world.resource_mut::<History>().take_and_rebase(id, way);
        let craft_past =
            (craft.is_some()).then(|| world.resource_mut::<CraftHistory>().take(id, way));
        let contacts = world.resource_mut::<Contacts>().take(id);
        let mut tables = world.resource_mut::<ModComponentTables>();
        let (mut all_peers, mut authority) = tables.take_non_game_entities(|of| of == id);
        let hooks = world.resource::<Hooks>();
        hooks.rebase_crossing_rows(&mut all_peers, way);
        hooks.rebase_crossing_rows(&mut authority, way);
        let mut nav_goal = world.resource_mut::<ModNavGoals>().0.remove(&id.0);
        let mut facing_goal = world.resource_mut::<ModFacingGoals>().0.remove(&id.0);
        let baggage = Baggage::take(&mut world.resource_mut::<Scripts>().state, id.0, way);

        if let Some(player) = &mut state.player
            && matches!(player.ground, Some(Ground::Entity(_)))
        {
            player.ground = None;
        }
        if let Some(fighter) = &mut state.fighter {
            // The path it walked belongs to the mesh of the cell it left. It
            // finds a new one to its goal in the other cell.
            fighter.mind.walker = None;
            fighter.mind.yield_step = None;
        }
        state.rebase(way);
        placed.rebase(way);
        motion.rebase(way);
        nav_goal.rebase(way);
        facing_goal.rebase(way);
        craft.rebase(way);
        Some(Traveller {
            state,
            object,
            placed,
            benched,
            away,
            silent,
            absent,
            wanderer,
            motion,
            lifetime,
            craft,
            history,
            craft_past,
            contacts,
            all_peers,
            authority,
            nav_goal,
            facing_goal,
            baggage,
        })
    }

    /// Puts the entity into the world `into`. `gained` is how much faster the
    /// cell it left moves than this one.
    pub fn arrive(self, into: &mut SimWorld, gained: Moving, now_ms: u64) {
        let Traveller {
            mut state,
            object,
            placed,
            benched,
            away,
            silent,
            absent,
            wanderer,
            mut motion,
            lifetime,
            mut craft,
            history,
            craft_past,
            contacts,
            all_peers,
            authority,
            nav_goal,
            facing_goal,
            baggage,
        } = self;
        let has_charts = craft.as_ref().is_some_and(|craft| craft.charts.is_some());
        let body = craft.as_mut().and_then(|craft| craft.body.as_mut());
        speed_up((&mut state, motion.as_mut(), body), gained, now_ms);
        let id = state.id;
        let world = &mut into.world;
        // The arrival keeps its id. The cell's own counter stays where it is,
        // because each cell numbers only from what it leased (`B3`).
        let object = object.map(|(mut object, (mut made, facts))| {
            made.yaw = state.player.map_or(made.yaw, |player| player.view[1]);
            let instances = &mut world.resource_mut::<Module>().instances;
            object.index = instances.arrive(id, made, facts);
            object.facts = instances.facts(object.index).cloned();
            object
        });
        let avatar = match state.kind {
            // The character of a player who is away waits here too.
            Kind::Avatar(seat) if absent.is_none() => Some(Avatar(seat)),
            _ => None,
        };

        let mut spawned = world.spawn(Id(id));
        macro_rules! insert {
            ($($component:expr),+ $(,)?) => {
                $(if let Some(component) = $component {
                    spawned.insert(component);
                })+
            };
        }
        insert!(
            avatar,
            object,
            placed,
            benched,
            away,
            silent,
            absent,
            wanderer,
            motion,
            lifetime,
            state.player.map(Player),
            state.fighter.map(Fighting),
            state.sheet.map(PlayerSheet),
            state.missile.map(Bolt),
        );
        if craft.is_some() {
            crafts::put(&mut spawned, craft.as_ref());
        }
        if let Some(history) = history {
            world.resource_mut::<History>().insert_rehomed(id, history);
        }
        if let Some(past) = craft_past {
            world.resource_mut::<CraftHistory>().put(id, past);
        }
        // Who stayed behind is no contact any more. The next look of the sensors
        // takes these out.
        if let Some(contacts) = contacts {
            world.resource_mut::<Contacts>().put(contacts);
        }
        if let Some(goal) = nav_goal {
            world.resource_mut::<ModNavGoals>().0.insert(id.0, goal);
        }
        if let Some(goal) = facing_goal {
            world.resource_mut::<ModFacingGoals>().0.insert(id.0, goal);
        }
        let mut tables = world.resource_mut::<ModComponentTables>();
        tables.insert_sections(&all_peers, ComponentSync::AllPeers);
        tables.insert_sections(&authority, ComponentSync::AuthorityOnly);
        baggage.put(&mut world.resource_mut::<Scripts>().state, id.0);
        if has_charts {
            // The cell knows the star systems around the ship at once, and not only in the
            // next tick. The ship can already be on its way to one of them.
            into.follow_charts();
        }
    }
}

/// Moves the character `id` from the world `from` into the world `into`, as the
/// universe does when a character crosses. A client calls this for the
/// character that it moves ahead of the host, when `goes_through` says that it
/// goes. `way` leads from the frame of the first cell to the frame of the
/// second. `gained` is how much faster the first cell moves, in metres per
/// second. Returns whether the character is in `into` now.
///
/// The client did not step `into`, so that world goes on from the clock of
/// `from`. In a universe both have the same clock.
pub fn take_through(
    from: &mut SimWorld,
    into: &mut SimWorld,
    id: SimId,
    way: RigidXform,
    gained: [f32; 3],
) -> bool {
    let has_room = into
        .world
        .resource::<Module>()
        .instances
        .has_room_for(&[id]);
    if !has_room || into.entity_state(id).is_some() {
        return false;
    }
    let Some(traveller) = Traveller::leave(from, id, way) else {
        return false;
    };
    let gained = Moving {
        velocity: gained,
        spin: [0.0; 3],
    };
    let clock = *from.world.resource::<Clock>();
    into.world.insert_resource(clock);
    traveller.arrive(into, gained, clock.time_ms);
    true
}
