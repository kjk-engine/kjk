//! Core step resources, identity components, and geometric bitflags/helpers.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use sim_core::{SimId, SimRng};

use crate::input::Seat;
use crate::motion::Anim;

/// Why a step runs. All three run the same systems on the same state; only
/// what the authority alone may do differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepReason {
    /// The host's step: its result is the truth clients receive.
    Authority,
    /// A client running ahead of the host with its own inputs. Skips what
    /// only the authority runs (scripts from I16, the placeholder spawner,
    /// module transitions), and is corrected by the next authority
    /// snapshot.
    Predict,
    /// Re-running recorded authority steps: the same systems as `Authority`,
    /// so a replay reproduces the recording.
    Replay,
}

/// The step's tick, elapsed time, step length, and execution reason.
#[derive(Resource)]
pub struct Clock {
    pub tick: u64,
    pub time_ms: u64,
    /// The current step's length.
    pub msec: u32,
    pub reason: StepReason,
}

/// Deterministic RNG streams for shared and authority-only rolls.
#[derive(Resource)]
pub struct Streams {
    pub shared: SimRng,
    pub authority: SimRng,
}

/// Runtime rulebook resource (`rules::RuleBook`) borrowed once per system.
#[derive(Resource, Clone)]
pub struct RuleBookRes(pub Arc<rules::RuleBook>);

/// Entities whose [`Id`] was removed during the current step while mod
/// components are active, drained at the end of `SimWorld::advance` so
/// steady-state modded ticks never allocate/scan all live entities.
#[derive(Resource, Default)]
pub struct DespawnedIds {
    pub track: bool,
    pub ids: Vec<SimId>,
}

fn record_despawned_id(
    mut world: bevy_ecs::world::DeferredWorld,
    context: bevy_ecs::lifecycle::HookContext,
) {
    if world
        .get_resource::<DespawnedIds>()
        .is_some_and(|despawned| despawned.track)
        && let Some(id) = world.get::<Id>(context.entity).map(|id| id.0)
        && let Some(mut despawned) = world.get_resource_mut::<DespawnedIds>()
    {
        despawned.ids.push(id);
    }
}

/// Stable simulation entity identifier.
#[derive(Component)]
#[component(on_remove = record_despawned_id)]
pub struct Id(pub SimId);

/// Marks an entity owned by a player seat.
#[derive(Component)]
pub struct Avatar(pub Seat);

/// A seat's own character while the seat plays another body.
#[derive(Component)]
pub struct Benched(pub Seat);

/// Disabling component for a benched character currently out of the area.
#[derive(Component)]
pub struct Away;

/// Where a module object stands (metres).
#[derive(Component)]
pub struct Placed(pub [f32; 3]);

/// Mines that players' bolts met this step (`combat_action::bolts`,
/// `combat_action::fire`), detonated in the scripts' step (`world::traps::shot`).
#[derive(Resource, Default)]
pub struct ShotTraps(pub Vec<SimId>);

/// Next entity number allocated for spawned bolts, wanderers, and objects.
#[derive(Resource)]
pub struct NextId(pub u32);

/// Torso animation each character showed at the start of the step, for
/// restarting repeated shot animations (`motion::begin_torso`).
#[derive(Resource, Default)]
pub struct TorsoSent(pub BTreeMap<SimId, Anim>);

/// Pending squad-stim heals queued during `combat.fire` and applied in
/// `hit.hurt`: `(target_id, hp_hundredths)`.
#[derive(Resource, Default)]
pub struct Heals(pub Vec<(SimId, i32)>);

/// Item rows spent during combat this step: `(actor_id, spells.2da row)`.
#[derive(Resource, Default)]
pub struct Spent(
    pub Vec<(SimId, u16)>,
    /// Tool presses already animated while the trigger stays held.
    pub std::collections::BTreeSet<SimId>,
    /// Actors currently holding a Sandbox tool.
    pub std::collections::BTreeSet<SimId>,
);

/// A body's entity number in traces: its `SimId` with the top bit set,
/// apart from the level's own entities (the module's object indices).
pub const BODY: u32 = 1 << 31;

/// A saber entity's entity number in bolt traces: its holder's body's with
/// this bit too.
pub const SABER: u32 = 1 << 30;

/// A humanoid's personal space (metres): its own, else `HUMAN_SPACE_M`.
#[inline]
pub fn humanoid_space(personal_space: f32) -> f32 {
    humanoid_space_with_rules(personal_space, &rules::DEFAULTS)
}

/// [`humanoid_space`] reading a live [`rules::RuleBook`].
#[inline]
pub fn humanoid_space_with_rules(personal_space: f32, book: &rules::RuleBook) -> f32 {
    if personal_space > 0.0 {
        personal_space
    } else {
        book.creatures.fists.human_space_m
    }
}
