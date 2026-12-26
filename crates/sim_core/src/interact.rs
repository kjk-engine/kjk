//! What mods ask for with `kjk.interact@1`: moves that two characters do together, unconscious
//! characters, stealth and noise.
//!
//! Every change is an [`InteractRequest`], which the host carries out with the other requests of
//! the tick. `crate::campaign::Campaign` reads what holds a character and how it is.

pub use mod_abi::interact::{
    ActorRow, MOST_ACTORS_OF_CALL, MOST_ANIMATION_NAME_BYTES, MOST_HOLD_MS, MOST_NEAR,
    MOST_NEAR_METRES, MOST_NOISE_METRES, MOST_PAIR_METRES, PairFacing, actor_state, hold_flags,
};

use crate::cold_cx::ColdCx;
use crate::{InternId, SimId};

/// The most fuel of the hooks of all mods for characters in one tick.
pub const MOST_FUEL_OF_ACTORS: u64 = 400_000;

/// Runs in every tick for the characters that have a component of the mod. The host asks it on
/// the authority only. All characters of a mod come in one call. When there are more than
/// [`MOST_ACTORS_OF_CALL`], they come in several ones.
pub trait ActorHook: Send + Sync {
    /// The components whose characters the hook wants, counted from 0 in the order of `mod.toml`.
    fn components(&self) -> &[u16];
    /// Everything that the hook changes goes through `cx`. When it fails, all of that is undone.
    fn on_actors(&self, dt_ms: u32, actors: &[ActorRow], cx: &mut ColdCx<'_>)
    -> Result<(), String>;
}

/// A move that two characters do together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedMove {
    /// The character who does the move, and the one that it is done to.
    pub actors: [SimId; 2],
    /// Where the first character stands from the second one, in millimetres. The numbers go
    /// forward from where the second one looks, to its left, and up.
    pub offset_mm: [i32; 3],
    pub facing: PairFacing,
    pub duration_ms: u32,
    /// The names of the two animations. An empty name leaves the character in its pose.
    pub animations: [String; 2],
    pub flags: u16,
}

/// A change that `kjk.interact@1` can ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InteractRequest {
    Begin(PairedMove),
    /// The move that holds the character ends for both.
    Cancel {
        who: SimId,
    },
    Faint {
        who: SimId,
        /// `None` when the character does not wake by itself.
        duration_ms: Option<u32>,
        wakes_on_damage: bool,
    },
    Wake {
        who: SimId,
    },
    Stealth {
        who: SimId,
        enabled: bool,
        /// Also when the character could not begin to hide by itself, such as in a fight.
        force: bool,
    },
    Noise {
        source: SimId,
        at_mm: [i32; 3],
        radius_mm: u32,
    },
    Blow {
        by: SimId,
        to: SimId,
        damage: u32,
        /// Nobody raises an alarm because of the blow.
        is_silent: bool,
    },
}

impl InteractRequest {
    /// The word for the request in the event `change.refused`.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Begin(_) => "paired_action",
            Self::Cancel { .. } => "release",
            Self::Faint { .. } => "unconscious",
            Self::Wake { .. } => "wake",
            Self::Stealth { .. } => "stealth",
            Self::Noise { .. } => "noise",
            Self::Blow { .. } => "blow",
        }
    }

    /// The character that the request is about. The request is carried out where it is.
    pub fn who(&self) -> SimId {
        match self {
            Self::Begin(paired) => paired.actors[0],
            Self::Cancel { who }
            | Self::Faint { who, .. }
            | Self::Wake { who }
            | Self::Stealth { who, .. } => *who,
            Self::Noise { source, .. } => *source,
            Self::Blow { to, .. } => *to,
        }
    }
}

/// Where a character is and how it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActorState {
    pub at_m: [f32; 3],
    pub yaw_deg: f32,
    /// What is left of its vitality, in whole points. A living character has at least 1.
    pub vitality: i32,
    pub most_vitality: i32,
    /// [`actor_state`].
    pub state: u32,
}

/// What holds a character, and whether it is unconscious.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hold {
    pub partner: Option<SimId>,
    /// 0 when no move holds the character.
    pub hold_left_ms: u32,
    /// `None` when the character is awake.
    pub faint: Option<FaintLeft>,
    pub flags: u16,
    /// The mod whose move holds the character.
    pub of_mod: Option<InternId>,
}

impl Hold {
    /// Whether a move holds the character or it is unconscious.
    pub const fn is_bound(&self) -> bool {
        self.of_mod.is_some() || self.faint.is_some()
    }
}

/// Lengths in whole millimetres. `None` when one is no number or longer than 1,000 kilometres.
pub fn millimetres<const N: usize>(metres: [f32; N]) -> Option<[i32; N]> {
    let is_length = |metres: &f32| metres.is_finite() && metres.abs() <= 1_000_000.0;
    let all = metres.iter().all(is_length);
    all.then(|| metres.map(|metres| (f64::from(metres) * 1000.0).round() as i32))
}

/// How long a character stays unconscious.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaintLeft {
    Ms(u32),
    UntilWoken,
}
