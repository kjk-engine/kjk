//! Core step resources, identity components, and geometric bitflags/helpers.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use sim_core::wire::{ByteReader, DecodeError, Writer};
use sim_core::{EntityIds, SimId, SimRng};

use crate::input::Seat;
use crate::motion::Anim;

/// Why a step runs. All three run the same systems on the same state; only
/// what the authority alone may do differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StepReason {
    /// The host's step: its result is the truth clients receive.
    #[default]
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
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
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

/// The own character of a player whose seat gives no commands since this time of the simulation,
/// in milliseconds. Only a project that wants something for absent players has it.
#[derive(Component)]
pub struct Silent(pub u64);

/// The own character of a player who is away, and what became of it. It has [`Benched`] and no
/// [`Avatar`].
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Absent {
    pub seat: Seat,
    /// When the player's last command came.
    pub since_ms: u64,
    pub is: Absence,
}

/// What became of the character of a player who is away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Absence {
    /// Nothing yet, because the player can come back at once ([`Silent`]).
    Waits,
    /// It is out of the area.
    Gone,
    /// It sits in a craft and does nothing.
    Asleep,
    /// It follows its group, and its mind plays it.
    Follows,
}

impl Absence {
    pub const ALL: [Self; 4] = [Self::Waits, Self::Gone, Self::Asleep, Self::Follows];
}

/// Where a module object stands (metres).
#[derive(Component)]
pub struct Placed(pub [f32; 3]);

/// Mines that players' bolts met this step (`combat_action::bolts`,
/// `combat_action::fire`), detonated in the scripts' step (`world::traps::shot`).
#[derive(Resource, Default, Clone)]
pub struct ShotTraps(pub Vec<SimId>);

/// Numbers the entities that this world makes, such as shots, wanderers and
/// objects.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NextId {
    pub own: EntityIds,
    /// One past the highest number that a cell of this universe has leased. An
    /// entity that came from another cell has a number below it. A world alone
    /// has none.
    pub shared_end: Option<u32>,
}

/// Marks a saved `NextId` of a universe with several cells. A world alone
/// saves only its next number, which is always lower.
const SHARED_IDS: u32 = 1 << 31;

impl NextId {
    /// The numbers of a world alone, from `next` on.
    pub const fn alone(next: u32) -> Self {
        Self {
            own: EntityIds::alone(next),
            shared_end: None,
        }
    }

    /// The number of one more entity, or `None` when this world has none left.
    pub fn take(&mut self) -> Option<SimId> {
        self.own.take().map(SimId)
    }

    /// Whether [`Self::take`] has a number. Whoever uses something up to make
    /// an entity asks first.
    pub fn any_left(&self) -> bool {
        self.own.left() > 0
    }

    /// One past the highest number that an entity in this world can have.
    pub fn end(&self) -> u32 {
        self.shared_end.unwrap_or_else(|| self.own.peek())
    }

    pub fn encode(&self, out: &mut Writer) {
        match self.shared_end {
            None => out.u32(self.own.peek()),
            Some(end) => {
                out.u32(end | SHARED_IDS);
                self.own.encode(out);
            }
        }
    }

    pub fn decode(input: &mut ByteReader) -> Result<Self, DecodeError> {
        let raw = input.u32()?;
        if raw & SHARED_IDS == 0 {
            return Ok(Self::alone(raw));
        }
        Ok(Self {
            own: EntityIds::decode(input)?,
            shared_end: Some(raw ^ SHARED_IDS),
        })
    }
}

/// Torso animation each character showed at the start of the step, for
/// restarting repeated shot animations (`motion::begin_torso`).
#[derive(Resource, Default, Clone)]
pub struct TorsoSent(pub BTreeMap<SimId, Anim>);

/// Vitality that one character gives another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heal {
    pub by: SimId,
    pub to: SimId,
    /// In hundredths of a point.
    pub amount: i32,
}

/// Pending heals, such as those of a squad stim, queued during `combat.fire` and applied in
/// `hit.hurt`.
#[derive(Resource, Default, Clone)]
pub struct Heals(pub Vec<Heal>);

/// Who healed or revived whom in this tick: the helper, and the one who got help. A project can
/// say that a helper joins a duel or a war (`HelperRule::Joins`). It is only noted while somebody
/// here has more than a faction of the game, and the stage of the mods' events takes it.
#[derive(Resource, Default, Clone)]
pub struct Helped(pub Vec<(SimId, SimId)>);

/// Item rows spent during combat this step: `(actor_id, spells.2da row)`.
#[derive(Resource, Default, Clone)]
pub struct Spent(pub Vec<(SimId, u16)>);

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
