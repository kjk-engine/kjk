//! The hook lists of a world, and the code that runs them at their sites
//! (`docs/SIM.md`, section "Hooks"). The hooks' traits and flat values are
//! `sim_core::hooks`, re-exported here.
//!
//! There are five sites:
//! - `combat::damage::assess_with_rules` runs the damage hooks on each hit
//!   after its damage is final.
//! - `world::harm::hurt` runs the status hooks on each running lasting effect
//!   of each character, once a step, before the effects are settled.
//! - `world::scripts::scripts` runs the power hooks on each cast after the
//!   cast's impact script has run.
//! - `world::minds::think` runs the enemy tactic hooks each time a character
//!   chooses a power, an item or a grenade, on the authority only.
//! - `MoveSite::eval` runs the lightsaber move hooks, together with the
//!   level's mod styles, where a character starts a lightsaber move
//!   (`motion::saber`), where its blow is dealt (`world::sabers`), and where
//!   a block spends block points (`world::sabers::duel`).
//!
//! A site with an empty list asks `HookList::is_empty` and does nothing
//! else, so a world with no hooks steps exactly as it did before hooks
//! existed.

pub use sim_core::hooks::*;

use std::cmp::Reverse;

use bevy_ecs::prelude::Resource;
use script_ncs::vm::ObjectId;

use crate::combat::Fighter;
use crate::combat::damage::Blow;
use crate::combat::effects::{self, Effects, LASTING_SLOTS, Lasting, Modifies};
use crate::combat::sheet::Delivery;
use crate::script::Cast;
use crate::script::effects::{Applied, Effect};
use crate::snapshot::SimId;

/// The hooks of a world, one ordered list for each kind.
///
/// A world built in a level that has a profile's mods (`Level::with_mods`)
/// starts with the hooks those mods make (`ModHooks::hooks`). A world built
/// in any other level starts with none. `SimWorld::set_hooks` replaces them
/// outside any step. No system changes them during a tick. They are not part
/// of a snapshot or a save.
#[derive(Resource, Default)]
pub struct Hooks {
    pub damage: HookList<dyn DamageHook>,
    pub status: HookList<dyn StatusEffect>,
    pub power: HookList<dyn PowerEffect>,
    pub tactic: HookList<dyn AiTactic>,
    pub saber_move: HookList<dyn SaberMove>,
}

impl Hooks {
    /// Whether no list has a hook.
    pub fn is_empty(&self) -> bool {
        self.damage.is_empty()
            && self.status.is_empty()
            && self.power.is_empty()
            && self.tactic.is_empty()
            && self.saber_move.is_empty()
    }
}

/// The mods of a profile, as a level carries them (`Level::with_mods`). The
/// game makes one when it opens an install with a mod profile
/// (`kjk_game::mod_hooks::hooks_of`), and every world built in a level that
/// carries it starts with the hooks it makes. A world built from a snapshot,
/// a save, a recording or a level change therefore has the profile's hooks
/// with no other step.
pub trait ModHooks: Send + Sync {
    /// The hooks of the profile's mods for one world. Each hook's key has
    /// its mod's position in the profile's load order as `mod_index`.
    fn hooks(&self) -> Hooks;

    /// The digest of the profile, which co-op peers compare and a recording
    /// keeps (`Recording::profile`).
    fn digest(&self) -> [u8; 32];

    /// Called after every step of a world built in a level that has these
    /// mods. The game uses it to warn in the log when a mod's hooks took too
    /// long in the step. Nothing it does reaches the world.
    fn stepped(&self) {}
}

/// The empty lightsaber move list, for a site that runs no hooks.
static NO_MOVE_HOOKS: HookList<dyn SaberMove> = HookList::new();

/// What scales a character's lightsaber moves: the code hooks `hooks` and
/// the level's mod styles `styles` (`Level::styles`). Both run as entries of
/// one list, in the order of their keys.
#[derive(Clone, Copy)]
pub struct MoveSite<'a> {
    pub hooks: &'a HookList<dyn SaberMove>,
    pub styles: &'a [crate::combat::saber::styles::Bound],
}

impl MoveSite<'static> {
    /// A site that runs no hooks.
    pub fn none() -> MoveSite<'static> {
        MoveSite {
            hooks: &NO_MOVE_HOOKS,
            styles: &[],
        }
    }
}

impl MoveSite<'_> {
    /// Whether nothing would scale a move. A site asks this first and does
    /// nothing else when it is true.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.hooks.is_empty() && self.styles.is_empty()
    }

    /// What the hooks and the styles make of the move `saber_move` of the
    /// character `id`, who fights in `style` and stands in stance set
    /// `stance_set`. The entries run in the order of their keys, and each
    /// scales the same value. The result is held within the bounds of
    /// `MoveMod::bounded`. None when the move plays as the base style's.
    pub fn eval(
        &self,
        id: crate::snapshot::SimId,
        style: Option<crate::combat::saber::Style>,
        stance_set: u8,
        saber_move: crate::combat::saber::Move,
    ) -> Option<MoveMod> {
        if self.is_empty() {
            return None;
        }
        let actor = MoveActor {
            id: id.0,
            saber_move: saber_move.index(),
            stance_set,
            style: style.map_or(0, |style| style as u8),
        };
        let mut out = MoveMod::default();
        let mut styles = self.styles.iter().peekable();
        for (key, hook) in self.hooks.keyed() {
            while let Some(style) = styles.next_if(|style| style.key < key) {
                style.eval(&actor, &mut out);
            }
            hook.eval_move(&actor, &mut out);
        }
        for style in styles {
            style.eval(&actor, &mut out);
        }
        let out = out.bounded();
        (!out.is_plain()).then_some(out)
    }
}

/// The empty damage list, for a hit that runs no hooks.
static NO_DAMAGE_HOOKS: HookList<dyn DamageHook> = HookList::new();

/// The damage hooks a hit runs, and what they see of its target: its ID,
/// its lasting effects (none for a door or a placeable) and the moment of
/// the hit (sim ms).
#[derive(Clone, Copy)]
pub struct DamageSite<'a> {
    pub hooks: &'a HookList<dyn DamageHook>,
    pub target: SimId,
    pub effects: Option<&'a Effects>,
    pub now: u64,
}

impl DamageSite<'static> {
    /// A hit that runs no hooks.
    pub fn none() -> DamageSite<'static> {
        DamageSite {
            hooks: &NO_DAMAGE_HOOKS,
            target: SimId(NO_ID),
            effects: None,
            now: 0,
        }
    }
}

impl DamageSite<'_> {
    /// Runs the damage hooks on `blow`, whose final damage is `damage`
    /// (hundredths) of the type row `damage_type`. Returns the damage the
    /// hooks leave and the status they ask for. The caller asks
    /// `hooks.is_empty()` first.
    pub(crate) fn run(
        &self,
        blow: &Blow,
        damage: i32,
        damage_type: Option<u8>,
    ) -> (i32, Option<StatusRequest>) {
        let ev = DamageCtx {
            now_ms: self.now,
            attacker: blow.attacker.map_or(NO_ID, |by| by.0),
            target: self.target.0,
            damage,
            source: blow.source.kind(),
            delivery: delivery_kind(blow.source.delivery()),
            damage_type: damage_type.unwrap_or(UNTYPED),
        };
        let mut views = [LastingView::default(); LASTING_SLOTS];
        let count = self
            .effects
            .map_or(0, |effects| running_views(effects, self.now, &mut views));
        let mut acc = DamageMod::default();
        for hook in self.hooks.iter() {
            hook.on_damage(&ev, &views[..count], &mut acc);
        }
        (acc.scaled(damage), acc.status())
    }
}

/// The hooks' kind of a weapon's delivery.
fn delivery_kind(delivery: Option<Delivery>) -> DeliveryKind {
    match delivery {
        None => DeliveryKind::None,
        Some(Delivery::Unarmed) => DeliveryKind::Unarmed,
        Some(Delivery::Baton) => DeliveryKind::Baton,
        Some(Delivery::Melee) => DeliveryKind::Melee,
        Some(Delivery::Saber(_)) => DeliveryKind::Lightsaber,
        Some(Delivery::Blaster(_)) => DeliveryKind::Blaster,
    }
}

/// What a hook sees of `lasting`.
fn view(lasting: &Lasting) -> LastingView {
    LastingView {
        until: lasting.until,
        by: lasting.by,
        id: lasting.id,
        third: lasting.third,
        spell: lasting.spell,
        amount: lasting.amount,
        modifies: lasting.modifies.index(),
        of: lasting.of,
    }
}

/// Writes the lasting effects running on `effects` at `now` into `into`, in
/// slot order, and returns how many there are.
fn running_views(effects: &Effects, now: u64, into: &mut [LastingView; LASTING_SLOTS]) -> usize {
    let mut count = 0;
    for (slot, lasting) in into.iter_mut().zip(effects.running(now)) {
        *slot = view(lasting);
        count += 1;
    }
    count
}

/// Puts the status a damage hook asked for on `fighter`, applied by `by`
/// at `now`. Its ID is the next of the scripts' effect IDs (`next_effect`),
/// so a script can find and remove it. A request whose `modifies` names no
/// kind of effect is dropped.
pub(crate) fn put_status(
    fighter: &mut Fighter,
    status: StatusRequest,
    by: SimId,
    next_effect: &mut u32,
    now: u64,
) {
    let Some(modifies) = Modifies::of_index(status.modifies) else {
        return;
    };
    let id = *next_effect;
    *next_effect = next_effect.wrapping_add(1);
    let lasting = Lasting {
        modifies,
        amount: status.amount,
        of: status.of,
        until: now.saturating_add(u64::from(status.duration_ms)),
        spell: status.spell,
        by: by.0,
        id,
        at: now,
        third: 0,
    };
    effects::add(fighter, lasting, now);
}

/// Runs the status hooks `hooks` on each lasting effect running on
/// `fighter` at `now`, in slot order, in a step `dt_ms` long. Each hook may
/// change the slot's amount, `of`, third integer and end. What the hooks add
/// to vitality and Force points is applied after all slots: never past the
/// most (`most`: vitality and Force points, whole points), and never below
/// 1 vitality point or 0 Force points. A dead character is left alone.
pub(crate) fn tick_status(
    hooks: &HookList<dyn StatusEffect>,
    fighter: &mut Fighter,
    most: (u16, u16),
    (now, dt_ms): (u64, u32),
) {
    if !fighter.alive() {
        return;
    }
    let mut delta = StatDelta::default();
    for lasting in fighter.effects.lasting.iter_mut().flatten() {
        if lasting.until <= now {
            continue;
        }
        let mut slot = view(lasting);
        for hook in hooks.iter() {
            let mut out = StatDelta::default();
            hook.tick(&mut slot, dt_ms, &mut out);
            let out = out.bounded();
            delta.vitality = delta.vitality.saturating_add(out.vitality);
            delta.force_points = delta.force_points.saturating_add(out.force_points);
        }
        lasting.amount = slot.amount;
        lasting.of = slot.of;
        lasting.third = slot.third;
        lasting.until = slot.until;
    }
    let (most_hp, most_fp) = (i32::from(most.0) * 100, i32::from(most.1) * 100);
    let moved = |now: i32, by: i32, most: i32, least: i32| {
        if by > 0 {
            now.saturating_add(by).min(most.max(now))
        } else {
            now.saturating_add(by).max(least.min(now))
        }
    };
    fighter.hp = moved(fighter.hp, delta.vitality, most_hp, 100);
    fighter.fp = moved(fighter.fp, delta.force_points, most_fp, 0);
}

/// What a power hook sees of `cast`, at `now`.
fn cast_ctx(cast: &Cast, now: u64) -> CastCtx {
    let mut caught = [NO_ID; MOST_CAST_TARGETS];
    for (slot, who) in caught.iter_mut().zip(&cast.caught) {
        *slot = who.0;
    }
    CastCtx {
        now_ms: now,
        at: cast.at,
        caster: cast.caster.0,
        target: cast.target.0,
        caught,
        row: cast.row,
        caught_count: cast.caught.len().min(MOST_CAST_TARGETS) as u16,
    }
}

/// Runs the power hooks `hooks` on each of `casts`, whose impact scripts
/// have run, at `now`. Each command becomes an effect for the next step's
/// pipeline, as a script's effect does (`State::applied`), or a removal
/// (`State::removed`). A command that names a character the cast does not
/// name, or that has an unknown kind, is dropped.
pub(crate) fn run_power(
    hooks: &HookList<dyn PowerEffect>,
    casts: &[Cast],
    state: &mut crate::script::State,
    now: u64,
) {
    for cast in casts {
        let ctx = cast_ctx(cast, now);
        let mut out = EffectCmds::default();
        for hook in hooks.iter() {
            hook.apply(&ctx, &mut out);
        }
        for cmd in out.given().iter().filter(|cmd| ctx.names(cmd.who)) {
            let Some(kind) = CmdKind::of(cmd.kind) else {
                continue;
            };
            let (effect, until) = match kind {
                CmdKind::Damage => {
                    let kind = 1u16.checked_shl(u32::from(cmd.damage_type)).unwrap_or(0);
                    let amount = cmd.amount.clamp(0, i32::from(u16::MAX)) as u16;
                    (Effect::Damage { amount, kind }, None)
                }
                CmdKind::AddLasting => {
                    let Some(modifies) = Modifies::of_index(cmd.modifies) else {
                        continue;
                    };
                    let amount = cmd.amount.clamp(i32::from(i16::MIN), i32::from(i16::MAX));
                    let of = cmd.of;
                    let modifier = Effect::Modifier {
                        modifies,
                        amount: amount as i16,
                        of,
                    };
                    (
                        modifier,
                        Some(now.saturating_add(u64::from(cmd.duration_ms))),
                    )
                }
                CmdKind::RemoveLasting => {
                    let after = state.applied.len() as u32;
                    state.removed.push((cmd.who, Some(cmd.id), after));
                    continue;
                }
                CmdKind::Push => (Effect::Pushed { from: None }, None),
            };
            let id = state.next_effect;
            state.next_effect = state.next_effect.wrapping_add(1);
            state.applied.push(Applied {
                target: ObjectId(cmd.who),
                by: cast.caster,
                effect,
                until,
                spell: cast.row,
                id,
                at: None,
                save: None,
                laid: false,
            });
        }
    }
}

/// The winning bid of the enemy tactic hooks `hooks` on `view`, of the bids
/// whose row `castable` accepts. The highest score wins. Of bids with the
/// same score, the one from the mod with the lowest load index wins, then
/// the one with the lowest tag, then the one made first.
pub(crate) fn best_bid(
    hooks: &HookList<dyn AiTactic>,
    view: &AiView,
    castable: &dyn Fn(u16) -> bool,
) -> Option<TacticBid> {
    let mut best: Option<(TacticBid, u32)> = None;
    for (key, hook) in hooks.keyed() {
        let mut out = TacticBids::default();
        hook.score(view, &mut out);
        for bid in out.given().iter().filter(|bid| castable(bid.row)) {
            let rank = |(bid, mod_index): (TacticBid, u32)| {
                (bid.score_permille, Reverse(mod_index), Reverse(bid.tag))
            };
            if best.is_none_or(|held| rank((*bid, key.mod_index)) > rank(held)) {
                best = Some((*bid, key.mod_index));
            }
        }
    }
    best.map(|(bid, _)| bid)
}
