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

pub use crate::sim_v7::{
    CombatTickHook, ModCombatExchangeEntry, ModCombatLogEntry, ModFloatingFeedbackEntry,
    ModSettingDefault, ModeChangeHook, SimSettingValue, SimV7Host, ValidatedSimCmd,
};
use crate::universe::RigidXform;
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
    #[inline]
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

/// How a declared mod component is replicated across co-op peers (Phase 2B.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentSync {
    /// Synced to every peer in `Parts::mod_components`, covered by frame hashes,
    /// and readable by client-side prediction hooks (`SaberMove`).
    AllPeers,
    /// Host-only: saved and replayed on the host, never sent over the network,
    /// omitted from client frame hashes, and never exposed to `SaberMove`.
    AuthorityOnly,
}

/// Byte layout declared for a mod component (`[components.<id>]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentSize {
    Fixed(u16),
    Variable(u16),
}

impl ComponentSize {
    /// Maximum payload bytes for one row of this component.
    #[inline]
    pub const fn max_bytes(self) -> usize {
        match self {
            ComponentSize::Fixed(n) | ComponentSize::Variable(n) => n as usize,
        }
    }

    /// Padded row stride (multiple of 4 bytes) for `kjk_component_tick`.
    #[inline]
    pub const fn stride(self) -> u16 {
        wasm::align4(self.max_bytes()) as u16
    }

    /// Whether a payload of `len` bytes conforms to this size rule.
    #[inline]
    pub const fn matches_len(self, len: usize) -> bool {
        match self {
            ComponentSize::Fixed(n) => len == n as usize,
            ComponentSize::Variable(max) => len <= max as usize,
        }
    }

    #[inline]
    pub const fn is_variable(self) -> bool {
        matches!(self, ComponentSize::Variable(_))
    }

    #[inline]
    pub const fn wire_size(self) -> u16 {
        match self {
            ComponentSize::Fixed(n) | ComponentSize::Variable(n) => n,
        }
    }
}

/// Descriptor of one mod component built at profile mount (Phase 2B.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentDescriptor {
    pub mod_id: String,
    pub component_id: String,
    pub size: ComponentSize,
    pub sync: ComponentSync,
    /// The owning mod's position in profile load order (`HookKey::mod_index`).
    pub mod_index: u32,
    /// 0-based index of this component within its owning mod.
    pub local_index: u16,
}

/// How long a mod component's rows live across area changes and save loads
/// (`[components.<id>].lifetime`, Phase F).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ComponentLifetime {
    /// Lives with its entity; party rows move with the party into a new area.
    #[default]
    Entity,
    /// Dropped for every entity at every area change and every save load.
    Area,
    /// Kept for the whole game across area changes and save loads.
    Game,
}

/// What an entity is to a mod component (`[components.<id>].on`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum EntityKind {
    /// A player's character, a companion or a creature.
    Character = 0,
    /// A vehicle, a ship or a station.
    Craft = 1,
    /// Everything else, such as a door, a placeable or a cargo capsule in space.
    Object = 2,
}

impl EntityKind {
    pub const ALL: [Self; 3] = [Self::Character, Self::Craft, Self::Object];

    /// The kind as text for a message, in the plural.
    pub const fn plural(self) -> &'static str {
        match self {
            Self::Character => "characters",
            Self::Craft => "crafts",
            Self::Object => "objects",
        }
    }
}

/// The kinds of entities that can have a mod component. A component whose mod does not
/// say it belongs to all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityKinds(u8);

impl EntityKinds {
    pub const ALL: Self = Self(0b111);

    pub const fn has(self, kind: EntityKind) -> bool {
        self.0 & (1 << kind as u8) != 0
    }

    pub const fn is_all(self) -> bool {
        self.0 == Self::ALL.0
    }
}

impl Default for EntityKinds {
    fn default() -> Self {
        Self::ALL
    }
}

impl FromIterator<EntityKind> for EntityKinds {
    fn from_iter<I: IntoIterator<Item = EntityKind>>(kinds: I) -> Self {
        Self(kinds.into_iter().fold(0, |all, kind| all | 1 << kind as u8))
    }
}

/// Where the rows of a mod component store places of the cell that they are in
/// (`[components.<id>].places`). These places move with the cell's origin, and
/// with a character into another cell.
#[derive(Debug, Clone, Default)]
pub enum ComponentPlaces {
    /// The mod does not say.
    #[default]
    Unknown,
    /// Each place is three little-endian `f32` in metres and begins at one of
    /// these bytes of a row. A row of a list without any stores no place.
    At(Vec<u16>),
    /// A built-in mode moves the places of a row itself. It returns `false` when
    /// a place no longer fits into the row.
    Native(fn(&mut Vec<u8>, RigidXform) -> bool),
}

impl PartialEq for ComponentPlaces {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Unknown, Self::Unknown) => true,
            (Self::At(one), Self::At(other)) => one == other,
            (Self::Native(one), Self::Native(other)) => std::ptr::fn_addr_eq(*one, *other),
            _ => false,
        }
    }
}

impl Eq for ComponentPlaces {}

impl ComponentPlaces {
    /// The rows store no place.
    pub const NONE: Self = Self::At(Vec::new());

    /// Moves the places of `row` along `way`. The error says why they cannot
    /// move.
    pub fn rebase(&self, row: &mut Vec<u8>, way: RigidXform) -> Result<(), &'static str> {
        match self {
            Self::Unknown => Err("the mod does not declare where they store places"),
            Self::At(places) => {
                for at in places.iter().map(|at| usize::from(*at)) {
                    // A row of a variable size may end before.
                    let Some(place) = row.get_mut(at..at + 12) else {
                        continue;
                    };
                    let (axes, _) = place.as_chunks_mut::<4>();
                    let at = std::array::from_fn(|axis| f32::from_le_bytes(axes[axis]));
                    for (axis, moved) in axes.iter_mut().zip(way.apply_metres(at)) {
                        *axis = moved.to_le_bytes();
                    }
                }
                Ok(())
            }
            Self::Native(rebase) => {
                (rebase(row, way).then_some(())).ok_or("one of their places no longer fits")
            }
        }
    }
}

/// Deterministic authority-to-`all_peers` component mirror rule run in
/// `Stage::ModMirror` (PR 4.2). Kept outside [`ComponentDescriptor`] identity
/// so adding or tuning mirror cadence never invalidates saved component schemas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComponentMirrorRule {
    /// Owning mod's `sim_mod_index`.
    pub mod_index: u32,
    /// Source `AuthorityOnly` component `local_index` within `mod_index`.
    pub from_local: u16,
    /// Target `AllPeers` component `local_index` within `mod_index`.
    pub to_local: u16,
    /// Minimum period in milliseconds between per-entity staggered copies.
    pub every_ms: u32,
}

/// Read-only view of one component row owned by a hook's mod.
#[derive(Debug, Clone, Copy)]
pub struct CompRowRef<'a> {
    pub entity: u32,
    pub comp_index: u16,
    pub bytes: &'a [u8],
}

/// A discrete mod-emitted notice routed from authority hooks to client views
/// over the reliable stream (Phase 3.1a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModNotice {
    pub mod_index: u16,
    pub tag: u16,
    pub payload: Vec<u8>,
}

/// A raw notice emitted by a hook before `ModNoticeSink` stamps `mod_index`
/// and applies per-mod / per-seat caps. `seat: None` means broadcast to all
/// active seats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingModNotice {
    pub seat: Option<u8>,
    pub tag: u16,
    pub payload: Vec<u8>,
}

/// A target component row write emitted by a damage hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompWrite {
    Set { comp_index: u16, bytes: Vec<u8> },
    Remove { comp_index: u16 },
}

/// Mutable component row passed to `ComponentTick::tick_component`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentRowMut {
    pub entity: u32,
    pub bytes: Vec<u8>,
    pub remove: bool,
}

/// A hook that runs when a character starts a lightsaber move, deals its
/// blow or spends block points on a block, and scales the move's numbers.
pub trait SaberMove: Send + Sync {
    fn eval_move(&self, actor: &MoveActor, out: &mut MoveMod);

    /// Extended entry point providing read-only access to this mod's
    /// `all_peers` component rows for `actor`.
    fn eval_move_with_components(
        &self,
        actor: &MoveActor,
        comp_rows: &[CompRowRef<'_>],
        out: &mut MoveMod,
    ) {
        let _ = comp_rows;
        self.eval_move(actor, out);
    }
}

impl<F: Fn(&MoveActor, &mut MoveMod) + Send + Sync> SaberMove for F {
    #[inline]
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

    /// Extended entry point providing read-only access to this mod's component
    /// rows for attacker & target and write access to target rows.
    fn on_damage_with_components(
        &self,
        ev: &DamageCtx,
        target_effects: &[LastingView],
        comp_rows: &[CompRowRef<'_>],
        acc: &mut DamageMod,
        writes: &mut Vec<CompWrite>,
    ) {
        let _ = (comp_rows, writes);
        self.on_damage(ev, target_effects, acc);
    }

    /// Drains any discrete mod notices emitted during recent damage hook calls.
    fn drain_notices(&self, _out: &mut Vec<PendingModNotice>) {}
}

/// Host-only per-step hook over a mod's own component rows (Phase 2B.3).
/// Runs once per step per non-empty component table of the mod, in `SimId`
/// order, returning updated/removed rows and per-row `StatDelta`s.
pub trait ComponentTick: Send + Sync {
    fn tick_component(
        &self,
        now_ms: u64,
        dt_ms: u32,
        comp_index: u16,
        stride: u16,
        rows: &mut [ComponentRowMut],
        deltas: &mut [StatDelta],
    );

    /// Drains any discrete mod notices emitted during recent component tick calls.
    fn drain_notices(&self, _out: &mut Vec<PendingModNotice>) {}
}

impl<F: Fn(&DamageCtx, &[LastingView], &mut DamageMod) + Send + Sync> DamageHook for F {
    fn on_damage(&self, ev: &DamageCtx, target_effects: &[LastingView], acc: &mut DamageMod) {
        self(ev, target_effects, acc)
    }
}

/// A hook that runs once each step on every lasting effect running on a
/// living character. The step is `dt_ms` long and ends at `now_ms`.
///
/// The host calls `tick_all` once per hook per step, with every entry of the
/// step (`StatusEntry`) and a slice `out` of the same length, all zero. The
/// hook writes what it adds to the bearer of `entries[i]` into `out[i]`. It
/// may change the `amount`, `of`, `third` and `until` of each entry's slot.
/// The host keeps those changes only for the kinds of effect that mods may
/// use (`sim::hooks`). Hooks run one after the other, each on the slots as
/// the hooks before it left them.
///
/// A native hook usually writes only `tick`, which sees one entry. The
/// provided `tick_all` calls `tick` on each entry in order, so the result is
/// the same as one call per entry. A host for another language, such as a
/// WASM mod, writes `tick_all` and copies the whole slice in one call.
pub trait StatusEffect: Send + Sync {
    /// Runs on one entry. The provided version does nothing.
    fn tick(&self, _entry: &mut StatusEntry, _now_ms: u64, _dt_ms: u32, _out: &mut StatDelta) {}

    /// Runs on every entry of the step.
    fn tick_all(
        &self,
        now_ms: u64,
        dt_ms: u32,
        entries: &mut [StatusEntry],
        out: &mut [StatDelta],
    ) {
        for (entry, out) in entries.iter_mut().zip(out) {
            self.tick(entry, now_ms, dt_ms, out);
        }
    }
}

/// A closure that sees only the slot and the step's length is a status hook
/// whose `tick` calls it.
impl<F: Fn(&mut LastingView, u32, &mut StatDelta) + Send + Sync> StatusEffect for F {
    fn tick(&self, entry: &mut StatusEntry, _now_ms: u64, dt_ms: u32, out: &mut StatDelta) {
        self(&mut entry.slot, dt_ms, out)
    }
}

/// The bit slice of `Command::extra` allocated to one mod's `held` inputs
/// at profile mount (Phase 2B.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModInputRange {
    pub mod_index: u32,
    /// First bit in `Command::extra` (from `MOD_INPUT_BIT_OFFSET`, 16).
    pub start: u8,
    /// Number of bits allocated to this mod (`0..=MOST_MOD_HELD_INPUTS`).
    pub count: u8,
}

impl ModInputRange {
    /// Extracts this mod's `held` input bits from `extra` and shifts them down
    /// to bit 0 so the mod never sees another mod's inputs.
    #[inline]
    pub fn extract(self, extra: u64) -> u64 {
        if self.count == 0 || self.start >= 64 {
            return 0;
        }
        let shifted = extra >> self.start;
        if self.count >= 64 {
            shifted
        } else {
            shifted & ((1u64 << self.count) - 1)
        }
    }
}

/// A hook that runs on the host when a seat sends `Action::Mod` for its mod
/// (`seats.rs`, Phase 2B.2). Its commands are applied like a power hook's.
pub trait ModAction: Send + Sync {
    fn on_action(&self, ctx: &ActionCtx, payload: &[u8], out: &mut EffectCmds);

    /// Extended variant passing the mod's own read-only component rows and
    /// collecting optional actor component writes (`ABI_VERSION >= 5`).
    fn on_action_with_components(
        &self,
        ctx: &ActionCtx,
        payload: &[u8],
        _comp_rows: &[CompRowRef<'_>],
        out: &mut EffectCmds,
        _comp_writes: &mut Vec<CompWrite>,
    ) {
        self.on_action(ctx, payload, out);
    }

    /// Extended ABI v7 variant also exposing deterministic `"kjk_sim"` queries
    /// and validated `SimCmd` emission (including pause-safe `RunZeroDt` calls).
    fn on_action_v7(
        &self,
        ctx: &ActionCtx,
        payload: &[u8],
        comp_rows: &[CompRowRef<'_>],
        out: &mut EffectCmds,
        comp_writes: &mut Vec<CompWrite>,
        _host: &mut dyn SimV7Host,
    ) {
        self.on_action_with_components(ctx, payload, comp_rows, out, comp_writes);
    }

    /// Drains any discrete mod notices emitted during recent action hook calls.
    fn drain_notices(&self, _out: &mut Vec<PendingModNotice>) {}
}

impl<F: Fn(&ActionCtx, &[u8], &mut EffectCmds) + Send + Sync> ModAction for F {
    fn on_action(&self, ctx: &ActionCtx, payload: &[u8], out: &mut EffectCmds) {
        self(ctx, payload, out)
    }
}

/// A predicted per-tick motion hook (`kjk_move_tick`, ABI v5) running in
/// `Stage::MoveActors` on both authority and client prediction for eligible
/// actors (seats or entities carrying a row in this mod's `all_peers` tables).
/// `predict` is a host-side flag used solely to drop discrete notices on
/// prediction ticks; guests never observe it.
pub trait MotionHook: Send + Sync {
    fn on_motion(
        &self,
        ctx: &MotionCtx,
        predict: bool,
        comp_rows: &[CompRowRef<'_>],
        out: &mut MotionOut,
        comp_writes: &mut Vec<CompWrite>,
    );

    /// Drains any discrete mod notices emitted during authority motion calls.
    /// Prediction calls must never enqueue notices.
    fn drain_notices(&self, _out: &mut Vec<PendingModNotice>) {}
}

impl<F: Fn(&MotionCtx, &[CompRowRef<'_>], &mut MotionOut, &mut Vec<CompWrite>) + Send + Sync>
    MotionHook for F
{
    fn on_motion(
        &self,
        ctx: &MotionCtx,
        _predict: bool,
        comp_rows: &[CompRowRef<'_>],
        out: &mut MotionOut,
        comp_writes: &mut Vec<CompWrite>,
    ) {
        self(ctx, comp_rows, out, comp_writes)
    }
}

/// A hook that runs after each cast of a Force power and gives commands on
/// the caster and the characters the cast names. Each hook fills in its own
/// `EffectCmds`, which starts empty, so one hook never sees or changes
/// another hook's commands.
pub trait PowerEffect: Send + Sync {
    fn apply(&self, ctx: &CastCtx, out: &mut EffectCmds);
}

impl<F: Fn(&CastCtx, &mut EffectCmds) + Send + Sync> PowerEffect for F {
    fn apply(&self, ctx: &CastCtx, out: &mut EffectCmds) {
        self(ctx, out)
    }
}
