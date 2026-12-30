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
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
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

/// A seat's own character while the seat plays another body. A guest's
/// character in a multi-PC session that no seat plays carries its slot
/// here, never a seat (`PcSlot`): `own_seat` gives the seat bound to it.
#[derive(Component)]
pub struct Benched(pub PcSlot);

/// Disabling component for a benched character currently out of the area.
#[derive(Component)]
pub struct Away;

/// Maximum total player-created main characters in a co-op party
/// (1 Story Protagonist in slot 0 + up to 3 Guest Co-PCs in slots `1..4`).
pub const MAX_PARTY_PCS: u8 = 4;

/// A player character's slot, which every player character carries: the
/// protagonist's is 0. Outside a multi-PC session it is its seat's number.
/// In one, a guest's character keeps its slot (1 to 3) whatever seat plays
/// it, so its snapshot kind (`Kind::Avatar`) and its persona stay its own
/// (`sim`'s `co_pcs`). It is a type of its own because a slot is not a
/// seat: `Snapshot::slot_for_seat` and `PcSeats` turn one into the other.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PcSlot(pub u8);

impl PcSlot {
    /// The story's protagonist, whom the first seat plays.
    pub const PROTAGONIST: PcSlot = PcSlot(0);
}

/// Which seat each guest's character is bound to now, by slot, and whether
/// the session is a multi-PC one. `sim`'s roster of the guests' characters
/// (`PcRoster`) is the truth. `sim` copies it here whenever a binding
/// changes, and when it builds a world from a snapshot, so the combat
/// crates can read it. Never saved: a snapshot carries the roster.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcSeats {
    /// Whether the session is a multi-PC one (`Snapshot::multi_pc`).
    pub on: bool,
    /// The seat bound to the guest's character in each slot.
    pub seats: [Option<Seat>; MAX_PARTY_PCS as usize],
}

/// The seat whose own character a body is: the seat its `Avatar` or its
/// `Benched` names, or, for a guest's character in a multi-PC session, the
/// seat bound to its slot now (`PcSeats`), whose `Benched` names a slot.
pub fn own_seat(
    seats: &PcSeats,
    avatar: Option<&Avatar>,
    benched: Option<&Benched>,
    slot: Option<&PcSlot>,
) -> Option<Seat> {
    match slot.filter(|slot| seats.on && slot.0 > 0) {
        Some(slot) => seats.seats.get(usize::from(slot.0)).copied().flatten(),
        None => avatar
            .map(|avatar| avatar.0)
            // Outside a multi-PC session a slot is its seat's number.
            .or(benched.map(|benched| Seat(benched.0.0))),
    }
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

/// Pending squad-stim heals queued during `combat.fire` and applied in
/// `hit.hurt`: `(target_id, hp_hundredths)`.
#[derive(Resource, Default, Clone)]
pub struct Heals(pub Vec<(SimId, i32)>);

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
