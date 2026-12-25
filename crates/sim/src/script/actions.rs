//! Objects' action queues (I17): what `Action…` routines append to the
//! calling object's queue, and how a step moves each queue on
//! (`advance`).
//!
//! The front action runs; when it completes the next starts, the same
//! step, up to `ACTIONS_PER_STEP`:
//! - **code** (`ActionDoCommand`): the deferred code runs for the object,
//!   and its turn ends for the step (KOTOR starts one action a frame: code
//!   that queues itself again loops once a step);
//! - **wait** (`ActionWait`): until it is up;
//! - **animation** (`ActionPlayAnimation`): a wait for its time, the object
//!   playing it from its start (`Change::Animate`; a clear stops it): one
//!   play of its clip at its speed, or a looping one's duration
//!   (`engine::animation_ms`); one looping on (a duration under 0) plays at
//!   once instead, never queued;
//! - **move** (`ActionMoveToObject`, `…ToLocation`, the forced ones): done
//!   within its range (2D); until then the object's route goal
//!   (`Goal`, which its mind walks, `world::minds`); a forced move that
//!   runs out of time jumps there;
//! - **jump** (`ActionJumpTo…`): the object is put there;
//! - **door** (`ActionOpenDoor`, `ActionCloseDoor`): walks to within
//!   `DOOR_REACH` of the door, then opens or closes it. A creature opens a
//!   shut, locked door only with its key. Without the key the door stays
//!   shut and its `OnFailToOpen` runs. An object that is not a creature
//!   opens a locked door (`Step::open_door`);
//! - **use** (`ActionUseObject`, `ActionInteractObject`): walks to
//!   within `DOOR_REACH` of the object, then uses it: a door that is not
//!   locked opens, a locked door stays shut, and anything else runs its
//!   `OnUsed` with the object using it as its last user;
//! - **lock** (`ActionUnlockObject`, `ActionLockObject`): walks to within
//!   `DOOR_REACH` of the door or placeable, then unlocks or locks it unless
//!   `KeyRequired` is set (which both actions reject, leaving `SetLocked` for
//!   scripts), its `OnUnlock` or `OnLock` running;
//! - **attack** (`ActionAttack`; I22 C14): an intent on a target to the
//!   end of the object's combat round (`State::rounds`; one `ROUND_MS`
//!   before its first), done early when the target dies or is gone; meanwhile the object's mind fights that target (`Intent`,
//!   `world::minds`), a passive one facing it without swinging; a blade
//!   or fists with the target in reach are in combat (`Change::InCombat`),
//!   as after a blow (a gun is, by its shots), so its rounds run whether
//!   or not blows land;
//! - **talent** (`ActionUseTalentOnObject`, `…AtLocation`; C14): a power
//!   or feat used on a target, to the end of the object's round as an
//!   attack: its intent's `talent`, which the mind uses once within the
//!   power's reach (a power pressed or held, a ranged feat's special, a
//!   melee feat's saber style); begun on itself, it is in combat
//!   (`Change::InCombat`), as the exes' cast starts a combat round, so its
//!   end of round runs; a feat used on another creature with a blade or
//!   fists is in combat while that creature stands in reach, as an attack
//!   is;
//! - **random walk** (`ActionRandomWalk`): to random points within
//!   `WANDER_REACH_M` of where the walker stood as the walk began, one
//!   after another, until the queue is cleared. The walker only goes to a
//!   point it reaches in a straight line, so it never opens a door;
//! - **converse** (`ActionStartConversation`, after its move): asks for
//!   the conversation (`script::dialogue`) and completes;
//! - **hold** (`ActionResumeConversation`): the conversation its object
//!   is in goes on, and completes;
//! - **pause** (`ActionPauseConversation`): the conversation is held at
//!   once (`dialogue`), and this completes when it reaches the front; a
//!   queue cleared before then leaves the pause on, as the executables set
//!   it at once and queue nothing (reone queues both);
//! - **switch weapons** (TSL's `ActionSwitchWeapons`): the object's whole
//!   queue cleared (this one with it), its weapon sets exchanged at once
//!   (`items::State::switch_weapons`), and, in combat with a target, an
//!   attack on that target queued again (the executable's
//!   `AIActionSwitchWeapons`: no animation, done the update it starts);
//! - **cast** (`ActionCastSpellAtObject`, `…AtLocation`, the fake ones):
//!   turned to its target, the hand out, for the row's conjure and cast
//!   time; then a real one is paid and runs its impact script, a fake one
//!   nothing (`Step::cast`);
//! - **surrender** (`ActionSurrenderToEnemies`): `SurrenderToEnemies`, and
//!   completes;
//! - **bark** (`ActionBarkString`): the object barks the line as
//!   `BarkString` does, and completes;
//! - **sound** (`PlaySound`): the object plays the sound, and completes.
//!   TSL's executable queues `PlaySound` behind the object's other
//!   actions, so a sound waits for what is before it [verify in K1's
//!   exe]. A Tach on Kashyyyk wanders (`ActionRandomWalk`, which never
//!   completes), so the screech its conversation event queues for every
//!   combat shout it hears waits, and the next heartbeat clears it;
//! - **follow owner** (TSL's `ActionFollowOwner`, a puppet's): while its
//!   owner (`GetPUPOwner`) stands within its range (2D), or it has none, it
//!   holds the queue; farther, a run to where the owner stands, within the
//!   range, and the follow again are queued behind what waits, and it
//!   completes (the executable's `AIActionFollowOwner`: it never ends but
//!   by a clear); one that is no puppet in the party, or dead, fails;
//! - **force follow** (`ActionForceFollowObject`): held while its object
//!   stands within its range (2D); farther, a run to it, within the range,
//!   and the follow again are queued behind what waits (the executable's
//!   follow and its check, each queueing the other again: it never ends but
//!   by a clear); gone with its object, or failed when it is dead;
//! - **pick up** (`ActionPickUpItem`): an item lying on this area's floor;
//!   walks to within `PICK_UP_REACH` (3D) of it, plays the reach-low
//!   animation for `PICK_UP_MS` (the executable's height test reads a value
//!   it never set, so always the low one), then the item is its own, or the
//!   party's for a party member, and the module's acquire runs as for any;
//!   an item someone holds, or none, fails;
//! - **put down** (`ActionPutDownItem`): an item it holds or wears is laid
//!   at its feet after the same animation (the executable drops it at the
//!   caller's own position, so there is no walk); one it does not hold
//!   fails;
//! - **instant**: a routine queued as an action the sim cannot do yet (a
//!   gap), which completes at once.
//!
//! A player's queue moves on too, but its moves are dropped: a player's
//! legs are its seat's (I22 C14), except while it is held in a
//! conversation (a cinematic's), when a script walks it as a creature
//! (`world::Driven`). A walk begun in the conversation walks on after it
//! ends. The player's own character while a companion leads is no seat's,
//! and its queue runs as a companion's.
//!
//! A character's walk to a door (`ActionMoveToObject`) heads for the
//! door's action point nearest it and ends within its use range of that
//! point, as TSL's `CSWSCreature::AIActionMoveToPoint` sends it there.

use script_ncs::vm::{Deferred, ObjectId};

/// Where an action goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    Object(ObjectId),
    /// Metres, game space; a facing (degrees) for a jump.
    Point([f32; 3], f32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Code {
        script: String,
        deferred: Deferred,
        /// Queued by a run of its caller's own AI (`Event::ai`): it runs as
        /// that AI still.
        ai: bool,
        /// The digest of `script`'s bytes the code was queued from
        /// (`Library::script_digest`); none for a save from before it was kept.
        code: Option<[u8; 32]>,
        /// The cell whose script library owns this queued closure (`PR 4.0b` / `M1`).
        origin_cell: crate::CellId,
    },
    Wait {
        ms: u32,
    },
    /// `ActionPlayAnimation`: a wait of `ms` while the object plays
    /// `animation` (an `ANIMATION_…` constant), which views draw.
    Animate {
        animation: u16,
        ms: u32,
    },
    Move {
        to: Target,
        run: bool,
        /// Metres.
        range: f32,
        /// A forced move's time before it jumps (ms).
        force_ms: Option<u32>,
    },
    Jump {
        to: Target,
    },
    Door {
        door: ObjectId,
        open: bool,
    },
    Lock {
        object: ObjectId,
        locked: bool,
    },
    /// `ActionUseObject`, `ActionInteractObject`.
    UseObject {
        object: ObjectId,
    },
    /// `DoDoorAction(DOOR_ACTION_BASH)`: walk to the door and strike it a
    /// blow a round with what is in hand until it breaks (`world::objects`).
    Bash {
        door: ObjectId,
    },
    Attack {
        target: ObjectId,
        passive: bool,
    },
    Talent {
        talent: Use,
        target: ObjectId,
    },
    /// `ActionRandomWalk`: where the walker stood as it began, and where
    /// it walks now (metres), picked afresh when reached or after
    /// `WANDER_MS`. `to` is none while no straight line was clear, and the
    /// walker stands until it picks again. It never completes.
    RandomWalk {
        from: Option<[f32; 3]>,
        to: Option<[f32; 3]>,
    },
    /// `ActionStartConversation`: with whom, the DLG (empty: the owner's
    /// own), the body whose use queued it (`Event::asker`), the trigger's
    /// `OnEnter` it stems from (`Event::cue`), and any conversation whose
    /// script queued it (`dialogue::running`).
    Converse {
        with: ObjectId,
        dialog: String,
        asker: Option<ObjectId>,
        cue: Option<super::Cue>,
        after_talk: Option<u32>,
    },
    /// `ActionResumeConversation`, and the conversation whose script queued
    /// it (`dialogue::running`).
    Hold {
        talk: Option<u32>,
    },
    /// `ActionPauseConversation`'s place in the queue (the pause itself held
    /// at once), and the conversation whose script queued it: cleared
    /// before it reaches the front, the pause stays on.
    Pause {
        talk: Option<u32>,
    },
    /// `ActionSwitchWeapons`.
    SwitchWeapons,
    Instant {
        routine: String,
    },
    /// `ActionCastSpellAtObject`, `…AtLocation` and their fake forms: a
    /// `spells.2da` row cast at a target; a fake one only looks cast, a
    /// cheat's needs no knowing the power nor paying for it.
    Cast {
        row: u16,
        target: Target,
        fake: bool,
        cheat: bool,
    },
    /// `ActionSurrenderToEnemies`: `SurrenderToEnemies` when it is reached.
    Surrender,
    /// `ActionBarkString`: the object barks a talk-table line, as
    /// `BarkString` would, when its turn comes.
    Bark {
        strref: u32,
    },
    /// `PlaySound`: the object plays the sound `resref` when its turn
    /// comes.
    Sound {
        resref: String,
    },
    /// TSL's `ActionFollowOwner`: a puppet keeps within `range` (metres) of
    /// its owner.
    FollowOwner {
        range: f32,
    },
    /// `ActionForceFollowObject`: keeps within `range` (metres) of `object`.
    Follow {
        object: ObjectId,
        range: f32,
    },
    /// `ActionPickUpItem`: `item` off the floor; `played` once its
    /// animation has been queued before it.
    PickUp {
        item: ObjectId,
        played: bool,
    },
    /// `ActionPutDownItem`: `item` laid at the feet; `played` as `PickUp`'s.
    PutDown {
        item: ObjectId,
        played: bool,
    },
    /// `ActionEnterSeat`: walks to the vehicle and sits down in a seat. With
    /// `InternId::NONE` it is the first free one.
    EnterSeat {
        vehicle: ObjectId,
        seat: sim_core::InternId,
        run: bool,
    },
    /// `ActionLeaveVehicle`.
    LeaveSeat,
}

impl Action {
    /// Its kind, for reports.
    pub fn kind(&self) -> &'static str {
        match self {
            Action::Code { .. } => "code",
            Action::Wait { .. } => "wait",
            Action::Animate { .. } => "animation",
            Action::Move { .. } => "move",
            Action::Jump { .. } => "jump",
            Action::Door { .. } => "door",
            Action::Lock { .. } => "lock",
            Action::UseObject { .. } => "use",
            Action::Bash { .. } => "bash",
            Action::Attack { .. } => "attack",
            Action::Talent { .. } => "talent",
            Action::RandomWalk { .. } => "random walk",
            Action::Converse { .. } => "converse",
            Action::Hold { .. } => "hold",
            Action::Pause { .. } => "pause",
            Action::SwitchWeapons => "switch weapons",
            Action::Instant { .. } => "instant",
            Action::Cast { .. } => "cast",
            Action::Surrender => "surrender",
            Action::Bark { .. } => "bark",
            Action::Sound { .. } => "sound",
            Action::FollowOwner { .. } => "follow owner",
            Action::Follow { .. } => "force follow",
            Action::PickUp { .. } => "pick up",
            Action::PutDown { .. } => "put down",
            Action::EnterSeat { .. } => "enter seat",
            Action::LeaveSeat => "leave seat",
        }
    }

    /// `GetCurrentAction`'s name for it (the catalog's `ACTION_…`).
    pub fn constant(&self) -> &'static str {
        match self {
            Action::Move { .. } | Action::EnterSeat { .. } => "ACTION_MOVETOPOINT",
            Action::Wait { .. } | Action::Animate { .. } => "ACTION_WAIT",
            Action::Door { open: true, .. } => "ACTION_OPENDOOR",
            Action::Door { open: false, .. } => "ACTION_CLOSEDOOR",
            Action::Lock { locked: false, .. } => "ACTION_OPENLOCK",
            Action::Lock { locked: true, .. } => "ACTION_LOCK",
            Action::UseObject { .. } => "ACTION_USEOBJECT",
            Action::Attack { .. } | Action::Bash { .. } => "ACTION_ATTACKOBJECT",
            Action::Talent {
                talent: Use::Power(_),
                ..
            }
            | Action::Cast { .. } => "ACTION_CASTSPELL",
            Action::Talent { .. } => "ACTION_USETALENTONOBJECT",
            Action::RandomWalk { .. } => "ACTION_RANDOMWALK",
            Action::Converse { .. } => "ACTION_DIALOGOBJECT",
            Action::FollowOwner { .. } => "ACTION_FOLLOWOWNER",
            Action::Follow { .. } => "ACTION_FOLLOW",
            Action::PickUp { .. } => "ACTION_PICKUPITEM",
            Action::PutDown { .. } => "ACTION_DROPITEM",
            Action::Jump { .. }
            | Action::Code { .. }
            | Action::Hold { .. }
            | Action::Pause { .. }
            | Action::SwitchWeapons
            | Action::Instant { .. }
            | Action::Surrender
            | Action::Bark { .. }
            | Action::Sound { .. }
            | Action::LeaveSeat => "ACTION_INVALID",
        }
    }
}

/// An action in a queue, and when it started (sim ms).
#[derive(Debug, Clone, PartialEq)]
pub struct Queued {
    pub action: Action,
    pub started_ms: Option<u64>,
}

/// Whether the script action first in `queue` walks to/through doors during
/// a scene (`ActionMoveToObject` or `ActionOpenDoor`/`ActionCloseDoor`).
/// When `include_forced` is `false`, timed forced moves (`force_ms.is_some()`)
/// are excluded because they jump on timeout rather than waiting at shut
/// doors (`walk::ThroughShut`). Plain `ActionMoveToLocation` (`Target::Point`)
/// is always excluded so held companions stop short of shut doors (`party_waits_for_door`,
/// `door_goal_ends`), while `ActionMoveToObject` and `ActionOpenDoor` let
/// companions walk up to or open unlocked doors along their path during held
/// scenes (`101per` `a_sithspawn`, `106per` `a_openhintdoor`).
pub fn walks_to_doors(queue: Option<&Vec<Queued>>, include_forced: bool) -> bool {
    queue.and_then(|queue| queue.first()).is_some_and(|queued| {
        matches!(
            queued.action,
            Action::Move {
                to: Target::Object(_),
                force_ms,
                ..
            } if include_forced || force_ms.is_none()
        ) || matches!(queued.action, Action::Door { .. })
    })
}

/// Where a moving object's mind should route it this step (units).
pub use sim_world::ground_nav::Goal;

/// A talent used (`Action::Talent`): a `spells.2da` row or a `feat.2da`
/// row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    Power(u16),
    Feat(u16),
}

/// Whom a creature's mind fights for its script (`Action::Attack`), and
/// the talent it uses on it now (`Action::Talent`), if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Intent {
    pub target: ObjectId,
    pub passive: bool,
    pub talent: Option<Use>,
}

/// KOTOR's combat round: an attack intent's length and the end-of-round
/// event's period.
pub use crate::combat::ROUND_MS;

/// A random walk's next point: at most this many whole metres off along
/// each axis, picked again after this long (ms) if not reached.
pub const WANDER_REACH_M: u32 = rules::scripts::wander::REACH_M;
pub const WANDER_MS: u64 = rules::scripts::wander::REPICK_MS;

/// How near an item (3D) a character picks it up or puts it down
/// (metres), and how long its animation plays first (ms).
pub const PICK_UP_REACH: f32 = rules::scripts::moves::PICK_UP_REACH;
pub const PICK_UP_MS: u32 = rules::scripts::moves::PICK_UP_MS;
/// `ANIMATION_LOOPING_GET_LOW`, the reach-low animation a pick-up and a
/// put-down play (the executables' own animation for that constant).
pub const GET_LOW: u16 = 10;

/// How near a door an object opens or closes it (metres).
pub const DOOR_REACH: f32 = rules::scripts::moves::DOOR_REACH;
/// The most actions one object's queue completes in a step.
pub const ACTIONS_PER_STEP: usize = 16;
