//! The hooks a mod adds to the fight (`docs/SIM.md`, section "Hooks").
//!
//! The flat values the hooks take are in the crate `mod_abi`, which this
//! module re-exports, so `sim_core::hooks::DamageCtx` and
//! `mod_abi::DamageCtx` are the same type. This module adds the hook traits
//! and the ordered list of hooks.
//!
//! Each kind of hook runs from a `HookList`. A list runs its hooks in the
//! order of their `HookKey`: the priority first, lowest first, then the
//! mod's load index, then the entry ID.

pub use mod_abi::*;

/// Where a hook stands in its list. Lists run their hooks in the order of
/// this key, which compares the priority first (lowest first), then the
/// mod's load index (its position in the profile's layers), then the entry
/// ID that the mod gives the hook.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HookKey {
    pub priority: i32,
    pub mod_index: u32,
    pub entry: u32,
}

/// The hooks of one kind, in the order of their keys. `H` is the hook's
/// trait (`dyn DamageHook`, `dyn StatusEffect`, `dyn PowerEffect`,
/// `dyn AiTactic` or `dyn SaberMove`).
pub struct HookList<H: ?Sized> {
    entries: Vec<(HookKey, Box<H>)>,
}

impl<H: ?Sized> Default for HookList<H> {
    fn default() -> Self {
        HookList::new()
    }
}

impl<H: ?Sized> HookList<H> {
    /// A list with no hooks.
    pub const fn new() -> Self {
        HookList {
            entries: Vec::new(),
        }
    }

    /// Whether the list has no hooks. A hook site asks this first and does
    /// nothing else when it is true.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many hooks the list has.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Adds `hook` at the place its `key` names. A key that the list already
    /// has is refused and returned, so that two hooks never tie.
    pub fn insert(&mut self, key: HookKey, hook: Box<H>) -> Result<(), HookKey> {
        match self.entries.binary_search_by(|(own, _)| own.cmp(&key)) {
            Ok(_) => Err(key),
            Err(at) => {
                self.entries.insert(at, (key, hook));
                Ok(())
            }
        }
    }

    /// The keys of the hooks, in the order they run.
    pub fn keys(&self) -> impl Iterator<Item = HookKey> + '_ {
        self.entries.iter().map(|(key, _)| *key)
    }

    /// The hooks, in the order they run.
    pub fn iter(&self) -> impl Iterator<Item = &H> + '_ {
        self.entries.iter().map(|(_, hook)| &**hook)
    }

    /// The hooks with their keys, in the order they run.
    pub fn keyed(&self) -> impl Iterator<Item = (HookKey, &H)> + '_ {
        self.entries.iter().map(|(key, hook)| (*key, &**hook))
    }
}

/// A hook that runs when a character starts a lightsaber move, deals its
/// blow or spends block points on a block, and scales the move's numbers.
pub trait SaberMove: Send + Sync {
    fn eval_move(&self, actor: &MoveActor, out: &mut MoveMod);
}

impl<F: Fn(&MoveActor, &mut MoveMod) + Send + Sync> SaberMove for F {
    fn eval_move(&self, actor: &MoveActor, out: &mut MoveMod) {
        self(actor, out)
    }
}

/// A hook that runs when an enemy chooses a power and bids for the powers
/// it would like the enemy to cast.
pub trait AiTactic: Send + Sync {
    fn score(&self, view: &AiView, out: &mut TacticBids);
}

impl<F: Fn(&AiView, &mut TacticBids) + Send + Sync> AiTactic for F {
    fn score(&self, view: &AiView, out: &mut TacticBids) {
        self(view, out)
    }
}

/// A hook that changes a hit's damage. `target_effects` are the lasting
/// effects running on the target, and it is empty when the target is a
/// door or a placeable.
pub trait DamageHook: Send + Sync {
    fn on_damage(&self, ev: &DamageCtx, target_effects: &[LastingView], acc: &mut DamageMod);
}

impl<F: Fn(&DamageCtx, &[LastingView], &mut DamageMod) + Send + Sync> DamageHook for F {
    fn on_damage(&self, ev: &DamageCtx, target_effects: &[LastingView], acc: &mut DamageMod) {
        self(ev, target_effects, acc)
    }
}

/// A hook that runs each step on each lasting effect running on a
/// character. It may change the slot's `amount`, `of`, `third` and `until`,
/// and add vitality or Force points to its bearer through `out`.
pub trait StatusEffect: Send + Sync {
    fn tick(&self, slot: &mut LastingView, dt_ms: u32, out: &mut StatDelta);
}

impl<F: Fn(&mut LastingView, u32, &mut StatDelta) + Send + Sync> StatusEffect for F {
    fn tick(&self, slot: &mut LastingView, dt_ms: u32, out: &mut StatDelta) {
        self(slot, dt_ms, out)
    }
}

/// A hook that runs after each cast of a Force power and gives commands on
/// the caster and the characters the cast names.
pub trait PowerEffect: Send + Sync {
    fn apply(&self, ctx: &CastCtx, out: &mut EffectCmds);
}

impl<F: Fn(&CastCtx, &mut EffectCmds) + Send + Sync> PowerEffect for F {
    fn apply(&self, ctx: &CastCtx, out: &mut EffectCmds) {
        self(ctx, out)
    }
}
