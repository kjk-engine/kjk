//! Built-in stages that `[sim]` mods replace, the switch between such mods
//! during play, and the actions that run while the party is paused
//! (PR 5.1, `docs/MODS.md`).
//!
//! - **Active modes** (`ActiveSimModes`): a `[sim]` mod that is not
//!   switchable is always active. A switchable one is active while its
//!   `sim_mod_index` is in `Snapshot::active_sim_modes`. The resource keeps
//!   that list and, from the profile's `[sim]` sections (`Hooks::sim_modes`),
//!   which built-in stages the active mods replace.
//! - **The switch** (`mode_switch`, `Stage::ModModeSwitch`): the first
//!   seat's `Action::SetModMode` turns a switchable mod on or off. Turning
//!   one on turns off every other switchable mod that replaces or provides
//!   one of the same capabilities (`hooks::ModeCaps`). When the switch
//!   changes who runs the combat actions
//!   (`"combat.action"`), every character's combat moves under way are
//!   dropped (`drop_combat_moves`). Hit points, Force points, effects,
//!   items, positions and targets stay as they are. In a universe of several
//!   cells, the primary cell makes the switch, and the others follow it
//!   (`follow_switch`). It waits until no cell blocks it.
//! - **Paused actions** (`paused_actions`, `Stage::ModPausedActions`): in a
//!   zero-time step (`party::zero_dt`), the first seat's leader and solo
//!   orders, any seat's equipment and weapon-set swaps, and the mod actions
//!   that may run during a pause take effect. No time passes, and
//!   characters, projectiles, effects and scripts stay frozen.
//! - **The combat seams** (`pre_combat_reset`, `mod_combat`): the step's
//!   shared item-use list is cleared before combat whether the game's own
//!   combat runs or a mod replaces it, and the mods' combat stage runs after
//!   that.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use script_ncs::vm::ObjectId;

use super::{
    Avatar, Benched, Bolt, Clock, Fighting, Id, Inputs, Lifetime, Object, Player, PlayerSheet,
};
use crate::action::Action;
use crate::combat::Sheet;
use crate::hooks::{Hooks, ModeCaps, SimModeSpec};
use crate::input::{Command, Seat, buttons, holds};
use crate::module::ObjectData;
use crate::notice::Notice;
use crate::snapshot::SimId;

use sim_world::UniversePartyView;
pub use sim_world::modes::{ActiveSimModes, LocomotionMode, PendingModeSwitch};

/// Per-capability button and hold masks stripped from every command at the top
/// of the step (`strip_command`).
const STRIP_TABLE: [(ModeCaps, u16, u16); 3] = [
    (
        ModeCaps::COMBAT_ACTION,
        buttons::ATTACK | buttons::ALT_ATTACK | buttons::SABER_STYLE,
        holds::BLOCK
            | holds::KICK
            | holds::GRAB
            | holds::FEAT
            | holds::AIM
            | holds::KEEP_OUT
            | holds::LOWERED,
    ),
    (
        ModeCaps::FORCE_CAST,
        buttons::FORCE_POWER
            | buttons::FORCE_GRIP
            | buttons::FORCE_LIGHTNING
            | buttons::FORCE_DRAIN,
        0,
    ),
    (
        ModeCaps::ITEMS_COMBAT,
        buttons::GRENADE | buttons::LAY_MINE | buttons::MEDPAC | buttons::SHIELD | buttons::STIM,
        holds::LAUNCHER,
    ),
];

/// Strips the command buttons, holds, Force choice, roll and vertical axis
/// owned by any active sim capability or ground-nav locomotion mode.
///
/// When no sim mode replaces a capability and `ground_nav` is off, returns at
/// once without touching `command`. While a conversation holds the world
/// (`held`), capabilities gated by `replaced_now` are left untouched so
/// cutscene fights play out under the game's own rules.
pub(crate) fn strip_command(command: &mut Command, modes: &ActiveSimModes, held: bool) {
    if modes.caps.is_empty() && !modes.ground_nav {
        return;
    }
    for (cap, button_mask, hold_mask) in STRIP_TABLE {
        if modes.replaced_now(cap, held) {
            command.buttons &= !button_mask;
            command.holds &= !hold_mask;
        }
    }
    // Classic combat never keeps a weapon manually drawn or held low, even
    // while a cutscene fight holds the world.
    if modes.replaced(ModeCaps::COMBAT_ACTION) {
        command.holds &= !(holds::KEEP_OUT | holds::LOWERED);
    }
    if modes.replaced_now(ModeCaps::COMBAT_ACTION, held)
        && command.up < 0
        && (command.forward != 0 || command.right != 0)
    {
        command.up = 0;
    }
    if modes.replaced_now(ModeCaps::FORCE_CAST, held) {
        command.force = 0;
    }
    if modes.ground_nav {
        command.up = 0;
    }
}

/// The game's own combat actions run: no active `[sim]` mod replaces
/// `"combat.action"`, or a conversation holds the world
/// (`ActiveSimModes::replaced_now`). The firing, lightsaber, strike,
/// grapple, stance and feat-style stages run under it.
pub(super) fn combat_action_live(
    modes: Res<ActiveSimModes>,
    held: Res<super::scene::Held>,
) -> bool {
    !modes.replaced_now(ModeCaps::COMBAT_ACTION, held.world)
}

/// Whether a mode switch must wait because a blocking state is active.
///
/// Reads ONLY snapshot-backed resources (`Talking`, `Minigame`, `Tabled`,
/// `Module`, `Scripts`, `Avatar` entities) so the answer is identical in a
/// running step, a paused step, and right after a snapshot restore (never
/// reads `scene::Held`).
pub(crate) fn is_switch_blocked(world: &mut World) -> bool {
    if world.resource::<super::minigame::Minigame>().0.is_some() {
        return true;
    }
    if world.resource::<super::Module>().pending.is_some() {
        return true;
    }
    let lent = super::lent(&world.resource::<super::scripts::Scripts>().state.party);
    let avatars: Vec<(Seat, SimId)> = {
        let mut q = world.query::<(&Id, &Avatar)>();
        q.iter(world).map(|(id, avatar)| (avatar.0, id.0)).collect()
    };
    let talking = world.resource::<super::Talking>();
    if !talking.0.conversations.is_empty() {
        let seats = super::scene::seat_bodies(avatars.iter().copied(), lent);
        if super::scene::held(talking, &seats) {
            return true;
        }
    }
    let tabled = world.resource::<super::Tabled>();
    if !tabled.0.is_empty() {
        let driven: Vec<(Seat, u32)> = avatars
            .iter()
            .map(|&(seat, own)| (seat, super::acting_body(seat, own, lent).0))
            .collect();
        if crate::pazaak::played_by(&tabled.0, super::LEADER_SEAT, driven.iter().copied()).is_some()
        {
            return true;
        }
    }
    false
}

/// What a set of active modes means for the characters.
struct InForce {
    /// The mode that provides `ModeCaps::COMBAT_ACTION`, if any.
    combat: Option<u16>,
    ground_nav: bool,
}

impl InForce {
    fn of(specs: &[SimModeSpec], is_active: impl Fn(&SimModeSpec) -> bool) -> InForce {
        let mut active = specs.iter().filter(|spec| is_active(spec));
        InForce {
            ground_nav: active.clone().any(|spec| spec.ground_nav),
            combat: active
                .find(|spec| spec.caps.contains(ModeCaps::COMBAT_ACTION))
                .map(|spec| spec.mod_index),
        }
    }
}

/// Runs one mode switch transaction in exact deterministic order:
/// 1. Validate request (switchable spec, party not wiped, unblocked, state changes).
/// 2. Record new active modes, refresh capabilities, raise `epoch`.
/// 3. Run stage plugin mode-switch cleanup (`StagePlugin::on_mode_switch_cleanup`, finishing grapples and setting `Fighter::finisher` on dead victims).
/// 4. Stop all real-time Force effects, purge deferred Grip code, restore gripped gravity/speed/CARRIED.
/// 5. Cancel all Force leaps (`ground_nav::cancel_all_force_leaps`).
/// 6. Break off all item uses (`items::break_off`) and clear `Pack::queued`.
/// 7. Stow all readied grenades, clear `GrenadeHolsterKeys`, cancel mines being laid (`traps::cancel_laying`).
/// 8. End combat moves (`end_combat_moves`, preserving scripted/skill/death `Acting`).
/// 9. If the `combat.action` provider changed, clear `ActiveCombatExchanges` and expire `Bolt`s.
/// 10. If `ground_nav` changed, transition locomotion (`ground_nav::on_locomotion_mode_switch`).
/// 11. Clean up every deactivated mod's own state (`sim_v7::cleanup_deactivated_mod`).
/// 12. (Reserved for Phase G Classic cast cancellation.)
/// 13. Notify mods via `sim_v7::dispatch_mode_changes`.
/// 14. Never resume a pause.
pub(super) fn transition(
    world: &mut World,
    specs: &[SimModeSpec],
    mod_index: u16,
    active: bool,
    now: u64,
    tick: u64,
    paused: bool,
) -> bool {
    // 1. Validate the request.
    let Some(spec) = specs
        .iter()
        .find(|spec| spec.mod_index == mod_index && spec.switchable)
    else {
        return false;
    };
    if world.resource::<super::falls::Lost>().0.is_some() {
        return false;
    }
    if is_switch_blocked(world) {
        return false;
    }

    // 2. Record the new set of active modes and raise the mode counter.
    let before = {
        let mut modes = world.resource_mut::<ActiveSimModes>();
        if modes.is_mode_active(mod_index) == active {
            return false;
        }
        let before = InForce::of(specs, |spec| modes.spec_active(spec));
        modes.set(spec, active, specs);
        modes.refresh(specs);
        modes.epoch = modes.epoch.wrapping_add(1);
        before
    };
    carry_out_switch(world, specs, &before, (now, tick, paused));
    true
}

/// Carries out a switch that another cell of the universe made in the tick
/// before. The campaign has brought the new modes here
/// (`CampaignState::apply_to_world`), and this cell's characters still do what
/// the modes `before` allowed.
fn follow_switch(world: &mut World, specs: &[SimModeSpec], at: (u64, u64, bool)) {
    if !world.resource::<UniversePartyView>().several_cells {
        return;
    }
    let before = {
        let modes = world.resource::<ActiveSimModes>();
        let was_active = |spec: &SimModeSpec| modes.notified_active.contains(&spec.mod_index);
        if (specs.iter()).all(|spec| modes.spec_active(spec) == was_active(spec)) {
            return;
        }
        InForce::of(specs, was_active)
    };
    carry_out_switch(world, specs, &before, at);
}

/// Steps 3 to 14 of [`transition`]. The new modes are in `ActiveSimModes`
/// already, and those `before` are what the characters still do.
fn carry_out_switch(
    world: &mut World,
    specs: &[SimModeSpec],
    before: &InForce,
    (now, tick, paused): (u64, u64, bool),
) {
    let (after, deactivated, transitions) = {
        let mut modes = world.resource_mut::<ActiveSimModes>();
        let after = InForce::of(specs, |spec| modes.spec_active(spec));
        let mut deactivated: Vec<u16> = Vec::new();
        let mut transitions: Vec<(u16, bool, bool)> = Vec::new();
        for s in specs {
            let now_active = modes.spec_active(s);
            let was_notified = modes.notified_active.contains(&s.mod_index);
            if was_notified && !now_active {
                modes.notified_active.remove(&s.mod_index);
                deactivated.push(s.mod_index);
                transitions.push((s.mod_index, false, false));
            }
        }
        for s in specs {
            let now_active = modes.spec_active(s);
            let was_notified = modes.notified_active.contains(&s.mod_index);
            if !was_notified && now_active {
                modes.notified_active.insert(s.mod_index);
                transitions.push((s.mod_index, true, false));
            }
        }
        (after, deactivated, transitions)
    };
    let combat_provider_changed = before.combat != after.combat;
    let ground_nav_changed = before.ground_nav != after.ground_nav;

    // 3. Run every registered stage plugin's mode-switch cleanup (finishes
    //    active grapples and stores pending finishers on dead-marked victims).
    let stage_plugins = world.resource::<super::Static>().0.stage_plugins();
    for plugin in stage_plugins.iter() {
        plugin.on_mode_switch_cleanup(world);
    }

    // 4. End every real-time Force effect, purge Grip deferred code, restore
    //    gripped gravity & run speed, clear CARRIED, and stop Force jump lift.
    let (base_gravity, base_speed) = {
        let book = &world.resource::<super::RuleBookRes>().0;
        (book.movement.air.gravity, book.movement.ground.base_speed)
    };
    let mut grip_let_go: Vec<(ObjectId, u16, ObjectId)> = Vec::new();
    {
        let mut actors = world.query::<(&Id, &mut Player, &mut Fighting)>();
        for (id, mut player, mut fighting) in actors.iter_mut(world) {
            let fighter = &mut fighting.0;
            if let Some(ch) = fighter.force.channel
                && ch.power == crate::combat::force::Power::Grip
                && let Some(target) = ch.target
            {
                grip_let_go.push((ObjectId(id.0.0), ch.row, ObjectId(target.0)));
            }
            let was_jumping = fighter.force.jumping;
            let was_gripped = fighter.force.stop_realtime(now);
            if was_gripped {
                player.0.gravity = base_gravity;
                player.0.run_speed = base_speed;
            }
            if was_jumping && player.0.velocity[2] > 0.0 {
                player.0.velocity[2] = 0.0;
            }
            player.0.flags &= !crate::motion::motion_flags::CARRIED;
        }
    }
    if !grip_let_go.is_empty() {
        let mut scripts = world.resource_mut::<super::scripts::Scripts>();
        scripts.state.delayed.retain(|delayed| {
            !delayed
                .spell
                .as_ref()
                .is_some_and(|cast| grip_let_go.contains(&(cast.caster, cast.row, cast.target)))
        });
    }

    // 5. Cancel every Force leap in flight (both directions).
    super::ground_nav::cancel_all_force_leaps(world);

    // 6. Break off every item use under way and clear queued item uses.
    {
        let mut fighters = world.query::<&mut Fighting>();
        for mut fighting in fighters.iter_mut(world) {
            crate::combat::items::break_off(&mut fighting.0, now);
            fighting.0.pack.queued = None;
        }
    }

    // 7. Put away every readied grenade, clear GrenadeHolsterKeys, and cancel
    //    any mine being set (mine stays in inventory).
    //    When combat or locomotion changes hands, reset manual JA sheath
    //    overrides (`Drawn` / `Holstered` / `Holstering`) back to `Sheath::Fight`
    //    before `stow_grenade` so pressing Holster/Draw in Real-Time never
    //    leaves an actor stuck in combat stance out of combat in Classic RTwP,
    //    while a readied grenade with `redraw` still restores `Sheath::Drawn`.
    {
        let reset_sheath = combat_provider_changed || ground_nav_changed;
        let mut fighters = world.query::<&mut Fighting>();
        for mut fighting in fighters.iter_mut(world) {
            if reset_sheath
                && matches!(
                    fighting.0.sheath,
                    crate::combat::Sheath::Drawn
                        | crate::combat::Sheath::Holstered
                        | crate::combat::Sheath::Holstering
                )
            {
                fighting.0.sheath = crate::combat::Sheath::Fight;
            }
            super::movement::stow_grenade(
                &mut fighting.0,
                crate::combat::items::Readied::Off,
                false,
            );
            fighting.0.pack.charging_from = None;
            fighting.0.pack.charge_off = false;
        }
    }
    world.resource_mut::<super::GrenadeHolsterKeys>().0.clear();
    super::traps::cancel_laying(world);

    // 8. End the combat moves of every fighter (keeping scripted/skill/death poses).
    //    When a combat mode replaces the game's own combat actions, drop the
    //    real-time weapon-out timer, clear out-of-combat attack timers, and
    //    match every living fighter's blade to its combat state immediately,
    //    including while paused.
    {
        let entering_combat_mode = combat_provider_changed && after.combat.is_some();
        let party_in_combat = world.resource::<super::InCombat>().0;
        let mut fighters = world.query::<(&mut Fighting, Option<&PlayerSheet>, Option<&Object>)>();
        for (mut fighting, sheet, object) in fighters.iter_mut(world) {
            end_combat_moves(&mut fighting.0);
            if entering_combat_mode {
                fighting.0.saber.out_until = 0;
                if !party_in_combat && fighting.0.target.is_none() && !fighting.0.faking(now) {
                    fighting.0.combat_until = fighting.0.combat_until.min(now);
                }
                if fighting.0.alive() && fighting.0.sheath != crate::combat::Sheath::Lit {
                    if fighting.0.weapon_away(now) {
                        fighting.0.saber.on = false;
                    } else if !fighting.0.covert.stealth && fighting.0.force.gripped_by.is_none() {
                        let worn = super::sheet_of(sheet, object);
                        let hand = usize::from(fighting.0.hand.min(1));
                        let has_saber = matches!(
                            worn.weapons[hand].as_ref().map(|w| w.delivery),
                            Some(crate::combat::sheet::Delivery::Saber(_))
                        );
                        if has_saber {
                            fighting.0.saber.on = true;
                        }
                    }
                }
            }
        }
    }

    // 9. If the provider of `combat.action` changed, clear paired choreography
    //    and expire non-grenade bolts in flight (thrown grenades finish their
    //    flight intact).
    if combat_provider_changed {
        world
            .resource_mut::<super::ground_nav::ActiveCombatExchanges>()
            .clear();
        let mut to_expire: Vec<Entity> = Vec::new();
        {
            let mut bolts = world.query::<(Entity, &mut Bolt, Option<&mut Lifetime>)>();
            for (entity, mut bolt, life) in bolts.iter_mut(world) {
                if bolt.0.lob.is_some() {
                    continue;
                }
                bolt.0.until_ms = bolt.0.until_ms.min(now);
                if let Some(mut life) = life {
                    life.left_ms = life.left_ms.min(1);
                } else {
                    to_expire.push(entity);
                }
            }
        }
        for entity in to_expire {
            world.entity_mut(entity).insert(Lifetime {
                left_ms: 1,
                going: None,
            });
        }
    }

    // 10. Transition locomotion if `ground_nav` changed.
    if ground_nav_changed {
        super::ground_nav::on_locomotion_mode_switch(world, after.ground_nav);
    }

    // 11. Clean up each deactivated mod's own state.
    for mod_idx in &deactivated {
        super::sim_v7::cleanup_deactivated_mod(world, *mod_idx);
        world
            .resource_mut::<ActiveSimModes>()
            .transitions
            .retain(|t| !(t.mod_index == *mod_idx && t.is_active));
    }

    // 12. Drop any pending Classic split cast so switching modes before the
    //     cast point spends nothing and runs no impact script (F8).
    {
        let mut fighters = world.query::<&mut Fighting>();
        for mut fighting in fighters.iter_mut(world) {
            fighting.0.force.pending_cast = None;
        }
    }

    // 13. Tell the mods about the change.
    if !transitions.is_empty() {
        {
            let mut modes = world.resource_mut::<ActiveSimModes>();
            for &(mod_index, is_active, is_initial) in &transitions {
                modes.transitions.push(sim_world::ModeTransition {
                    mod_index,
                    is_active,
                    is_initial,
                    paused,
                });
            }
        }
        super::sim_v7::dispatch_mode_changes(world, &transitions, now, tick, paused);
    }

    // 14. Never resume a pause.
}

/// Sweeps residual real-time / Jedi Academy combat state when a save made in
/// real-time combat is loaded into a JA-free (`odyssey_only`) session where
/// Classic KOTOR is fixed active from the start.
pub(super) fn reconcile_odyssey_load(world: &mut World, now: u64) {
    let stage_plugins = world.resource::<super::Static>().0.stage_plugins();
    for plugin in stage_plugins.iter() {
        plugin.on_mode_switch_cleanup(world);
    }

    let (base_gravity, base_speed) = {
        let book = &world.resource::<super::RuleBookRes>().0;
        (book.movement.air.gravity, book.movement.ground.base_speed)
    };
    let mut grip_let_go: Vec<(ObjectId, u16, ObjectId)> = Vec::new();
    {
        let mut actors = world.query::<(&Id, &mut Player, &mut Fighting)>();
        for (id, mut player, mut fighting) in actors.iter_mut(world) {
            let fighter = &mut fighting.0;
            if let Some(ch) = fighter.force.channel
                && ch.power == crate::combat::force::Power::Grip
                && let Some(target) = ch.target
            {
                grip_let_go.push((ObjectId(id.0.0), ch.row, ObjectId(target.0)));
            }
            let was_jumping = fighter.force.jumping;
            let was_gripped = fighter.force.stop_realtime(now);
            if was_gripped {
                player.0.gravity = base_gravity;
                player.0.run_speed = base_speed;
            }
            if was_jumping && player.0.velocity[2] > 0.0 {
                player.0.velocity[2] = 0.0;
            }
            player.0.flags &= !crate::motion::motion_flags::CARRIED;
        }
    }
    if !grip_let_go.is_empty() {
        let mut scripts = world.resource_mut::<super::scripts::Scripts>();
        scripts.state.delayed.retain(|delayed| {
            !delayed
                .spell
                .as_ref()
                .is_some_and(|cast| grip_let_go.contains(&(cast.caster, cast.row, cast.target)))
        });
    }

    super::ground_nav::cancel_all_force_leaps(world);

    let party_in_combat = world.resource::<super::InCombat>().0;
    {
        let mut fighters = world.query::<(&mut Fighting, Option<&PlayerSheet>, Option<&Object>)>();
        for (mut fighting, sheet, object) in fighters.iter_mut(world) {
            crate::combat::items::break_off(&mut fighting.0, now);
            fighting.0.pack.queued = None;
            if matches!(
                fighting.0.sheath,
                crate::combat::Sheath::Drawn
                    | crate::combat::Sheath::Holstered
                    | crate::combat::Sheath::Holstering
            ) {
                fighting.0.sheath = crate::combat::Sheath::Fight;
            }
            super::movement::stow_grenade(
                &mut fighting.0,
                crate::combat::items::Readied::Off,
                false,
            );
            fighting.0.pack.charging_from = None;
            fighting.0.pack.charge_off = false;
            end_combat_moves(&mut fighting.0);
            fighting.0.pain_until = 0;
            fighting.0.saber.out_until = 0;
            fighting.0.force.pending_cast = None;
            if !party_in_combat && fighting.0.target.is_none() && !fighting.0.faking(now) {
                fighting.0.combat_until = fighting.0.combat_until.min(now);
            }
            if fighting.0.alive() && fighting.0.sheath != crate::combat::Sheath::Lit {
                if fighting.0.weapon_away(now) {
                    fighting.0.saber.on = false;
                } else if !fighting.0.covert.stealth && fighting.0.force.gripped_by.is_none() {
                    let worn = super::sheet_of(sheet, object);
                    let hand = usize::from(fighting.0.hand.min(1));
                    let has_saber = matches!(
                        worn.weapons[hand].as_ref().map(|w| w.delivery),
                        Some(crate::combat::sheet::Delivery::Saber(_))
                    );
                    if has_saber {
                        fighting.0.saber.on = true;
                    }
                }
            }
        }
    }
    world.resource_mut::<super::GrenadeHolsterKeys>().0.clear();
    super::traps::cancel_laying(world);

    world
        .resource_mut::<super::ground_nav::ActiveCombatExchanges>()
        .clear();
    let mut to_expire: Vec<Entity> = Vec::new();
    {
        let mut bolts = world.query::<(Entity, &mut Bolt, Option<&mut Lifetime>)>();
        for (entity, mut bolt, life) in bolts.iter_mut(world) {
            if bolt.0.lob.is_some() {
                continue;
            }
            bolt.0.until_ms = bolt.0.until_ms.min(now);
            if let Some(mut life) = life {
                life.left_ms = life.left_ms.min(1);
            } else {
                to_expire.push(entity);
            }
        }
    }
    for entity in to_expire {
        world.entity_mut(entity).insert(Lifetime {
            left_ms: 1,
            going: None,
        });
    }

    super::ground_nav::on_locomotion_mode_switch(world, true);

    let mut modes = world.resource_mut::<ActiveSimModes>();
    modes.pending = None;
}

/// The switch between `[sim]` modes (`Stage::ModModeSwitch`, see the
/// module documentation). It runs in every step that runs and in every
/// zero-time step. A client's predicted step takes no switch: the host's
/// snapshot brings it.
pub(super) fn mode_switch(world: &mut World) {
    world.resource_mut::<ActiveSimModes>().transitions.clear();
    world.resource_mut::<sim_world::ClassicStepView>().clear();
    let clock_reason = world.resource::<Clock>().reason;
    let now = world.resource::<Clock>().time_ms;
    let tick = world.resource::<Clock>().tick;
    let paused = world
        .resource::<super::party::PartyState>()
        .paused_by
        .is_some();
    let specs: Vec<SimModeSpec> = world.resource::<Hooks>().sim_modes.clone();
    if specs.is_empty() {
        let mut modes = world.resource_mut::<ActiveSimModes>();
        // No `[sim]` mod: nothing is replaced, whatever the snapshot lists.
        if !modes.caps.is_empty() || modes.ground_nav {
            modes.refresh(&specs);
        }
        modes.notified_active.clear();
        modes.pending = None;
        return;
    }
    if clock_reason == super::StepReason::Predict {
        world.resource_mut::<ActiveSimModes>().refresh(&specs);
        return;
    }

    let actions: Vec<(u16, bool)> = world
        .resource::<Inputs>()
        .0
        .actions()
        .iter()
        .filter_map(|(seat, action)| {
            let Action::SetModMode { mod_index, active } = *action else {
                return None;
            };
            (*seat == super::LEADER_SEAT).then_some((mod_index, active))
        })
        .collect();

    // Deliver initial `kjk_on_mode_change(is_active = 1, is_initial = 1)` once
    // at world start (`tick <= 1`) for any mod already active before processing
    // player switches (does not bump `epoch`).
    let mut initial_transitions: Vec<(u16, bool, bool)> = Vec::new();
    {
        let mut modes = world.resource_mut::<ActiveSimModes>();
        modes.refresh(&specs);
        if tick <= 1 {
            for spec in &specs {
                if modes.spec_active(spec) && !modes.notified_active.contains(&spec.mod_index) {
                    modes.notified_active.insert(spec.mod_index);
                    initial_transitions.push((spec.mod_index, true, true));
                }
            }
        }
    }
    if !initial_transitions.is_empty() {
        {
            let mut modes = world.resource_mut::<ActiveSimModes>();
            for &(mod_index, is_active, is_initial) in &initial_transitions {
                modes.transitions.push(sim_world::ModeTransition {
                    mod_index,
                    is_active,
                    is_initial,
                    paused,
                });
            }
        }
        super::sim_v7::dispatch_mode_changes(world, &initial_transitions, now, tick, paused);
    }
    follow_switch(world, &specs, (now, tick, paused));

    let lost = world.resource::<super::falls::Lost>().0.is_some();
    let blocked =
        is_switch_blocked(world) || world.resource::<UniversePartyView>().mode_switch_waits;

    if lost {
        // Whole party is dead: refuse requests and do not queue pending switches.
        super::sim_v7::stage_builtin_mode_transitions(world);
        return;
    }

    if blocked {
        // Store incoming valid requests as pending: a new request replaces the
        // pending one; a request for the already-active state cancels pending.
        {
            let mut modes = world.resource_mut::<ActiveSimModes>();
            for (mod_index, active) in actions {
                if !specs
                    .iter()
                    .any(|spec| spec.mod_index == mod_index && spec.switchable)
                {
                    continue;
                }
                if modes.is_mode_active(mod_index) == active {
                    modes.pending = None;
                } else {
                    modes.pending = Some(PendingModeSwitch { mod_index, active });
                }
            }
        }
        super::sim_v7::stage_builtin_mode_transitions(world);
        return;
    }

    // Unblocked: if there is a pending switch and no new incoming request
    // overrides it, run the pending switch first; then run any incoming
    // requests in order.
    let pending = world.resource_mut::<ActiveSimModes>().pending.take();
    if let Some(pending) = pending
        && actions.is_empty()
    {
        transition(
            world,
            &specs,
            pending.mod_index,
            pending.active,
            now,
            tick,
            paused,
        );
    } else if let Some(pending) = pending {
        // If incoming actions arrive on the exact unblocking step, apply the
        // pending switch only if no incoming action targets the same mod or
        // overrides it; otherwise process the incoming actions directly.
        let mut queue = Vec::with_capacity(1 + actions.len());
        queue.push((pending.mod_index, pending.active));
        queue.extend(actions);
        for (mod_index, active) in queue {
            transition(world, &specs, mod_index, active, now, tick, paused);
        }
    } else {
        for (mod_index, active) in actions {
            transition(world, &specs, mod_index, active, now, tick, paused);
        }
    }
    super::sim_v7::stage_builtin_mode_transitions(world);
}

/// Ends `fighter`'s combat moves under way when combat actions change hands
/// (mode switch or end of a world-holding conversation): a grapple, a punch
/// chain, a charged kick, a blaster's charge or burst, a grenade throw charge,
/// held blade grace hits, a lightsaber swing, block, lock, chain, queued style,
/// stance/duel/turn timers or throw, and the weapon's wait.
///
/// Keeps `fighter.acting` when it must outlive a clear (scripted poses,
/// non-combat skill clips, death poses and indefinite loops). Hit points, Force
/// points, effects, items, target, mind and position stay as they are.
pub(crate) fn end_combat_moves(fighter: &mut crate::combat::Fighter) {
    fighter.grapple = None;
    fighter.grab_pick = 0;
    fighter.fists = Default::default();
    fighter.unarmed = Default::default();
    fighter.shooting.interrupt();
    if fighter
        .acting
        .is_some_and(|acting| !acting.outlives_combat_clear())
    {
        fighter.acting = None;
    }
    fighter.force.cast_loop = None;
    fighter.trails = [None; 2];
    fighter.swing = Default::default();
    fighter.grace = Default::default();
    fighter.weapon_wait_ms = 0;
    fighter.punched_at = 0;
    fighter.swung_at = 0;
    fighter.stance_queued = None;
    fighter.shield_breaker = false;
    fighter.pack.charging_from = None;
    fighter.pack.charge_off = false;
    let saber = &mut fighter.saber;
    saber.current_move = Default::default();
    saber.blocking = Default::default();
    saber.blocked = Default::default();
    saber.chain = 0;
    saber.queued = None;
    saber.lock_until = 0;
    saber.lock = None;
    saber.thrown = None;
    saber.kicked = None;
    saber.change = Default::default();
    saber.duel = Default::default();
    saber.turn = Default::default();
}

/// The actions that run while the party is paused (`Stage::ModPausedActions`,
/// see the module documentation), in a zero-time step only: the first
/// seat's leader and solo orders (`scripts::party_orders`, handing the view
/// directly to the new leader), any seat's equipment and weapon-set changes
/// (`paused_equip`), and each mod action whose input may run during a pause,
/// in seat order. A companion another seat takes (`Action::Play`) is the
/// drivers' stage's, which runs in a zero-time step too.
///
/// Runs as an exclusive system (like `drivers::assign`) so equipping a
/// companion without an existing `PlayerSheet` inserts the updated sheet
/// directly without introducing a deferred-command sync point.
pub(super) fn paused_actions(world: &mut World) {
    world.resource_mut::<sim_world::ClassicStepView>().clear();
    let actions = world.resource::<Inputs>().0.actions().to_vec();
    if actions.is_empty() {
        return;
    }
    let now = world.resource::<Clock>().time_ms;
    let held_world = world.resource::<super::scene::Held>().world;
    let leader_angles = world
        .resource::<Inputs>()
        .0
        .get(super::LEADER_SEAT)
        .map(|command| command.angles);
    let mut rows: Vec<PausedRow> = world
        .query_filtered::<(
            Entity,
            &Id,
            Option<&Avatar>,
            Option<&Object>,
            Option<&Benched>,
            Option<&Player>,
            Option<&Fighting>,
            Option<&PlayerSheet>,
        ), bevy_ecs::query::Allow<super::Away>>()
        .iter(world)
        .map(
            |(entity, id, avatar, object, benched, player, fighting, sheet)| {
                let facts = object.and_then(|object| object.facts.clone());
                let is_container = facts.as_ref().is_some_and(|facts| facts.container);
                let open_container =
                    is_container && object.is_some_and(|object| object.state.tenants != 0);
                PausedRow {
                    entity,
                    id: id.0,
                    avatar: avatar.map(|avatar| avatar.0),
                    is_object: object.is_some(),
                    benched: benched.map(|benched| benched.0),
                    view: player.map(|player| player.0.view),
                    fighter: fighting.map(|fighting| fighting.0),
                    worn: (fighting.is_some() || player.is_some())
                        .then(|| super::sheet_of(sheet, object)),
                    facts,
                    is_container,
                    open_container,
                }
            },
        )
        .collect();
    rows.sort_by_key(|row| row.id);

    // 1. Leader, solo and AI style orders (`Action::Lead`, `Action::Solo`,
    //    `Action::AiStyle`).
    let has_scripts = world.resource::<super::Static>().0.scripts().is_some();
    if has_scripts
        && actions.iter().any(|(seat, action)| {
            matches!(action, Action::AiStyle { .. })
                || (*seat == super::LEADER_SEAT
                    && matches!(action, Action::Lead(_) | Action::Solo(_)))
        })
    {
        // The first seat's own character, as the scripts' step finds it: its
        // player, or the character it left on the bench.
        let leader_own = rows
            .iter()
            .find(|row| {
                (row.avatar == Some(super::LEADER_SEAT) && !row.is_object)
                    || row.benched == Some(super::LEADER_SEAT)
            })
            .map(|row| row.id.0);
        let fighters: BTreeMap<u32, &crate::combat::Fighter> = rows
            .iter()
            .filter_map(|row| Some((row.id.0, row.fighter.as_ref()?)))
            .collect();
        let (before, after) = {
            let mut scripts = world.resource_mut::<super::scripts::Scripts>();
            let before = super::scripts::party_orders(
                &mut scripts.state,
                &actions,
                leader_own,
                &fighters,
                held_world,
            );
            let after = super::lent(&scripts.state.party)
                .map(|body| body.0)
                .or(leader_own);
            (before, after)
        };
        // Keep the mirrored `PartyLeader` resource in sync with `scripts.state.party`
        // because zero-dt paused steps do not run `scene::hold`.
        let lent = super::lent(&world.resource::<super::scripts::Scripts>().state.party);
        world.resource_mut::<sim_world::PartyLeader>().0 = lent;
        // Hand the first seat's view directly to the new leader so the camera
        // does not snap while paused (in a zero-dt step `scripts::apply` does
        // not run).
        if let (Some(before), Some(after)) = (before, after)
            && before != after
            && let Some(angles) = leader_angles
            && let Some(view) = rows
                .iter()
                .find_map(|row| (row.id.0 == before).then_some(row.view)?)
            && let Some(target_entity) = rows
                .iter()
                .find_map(|row| (row.id.0 == after).then_some(row.entity))
            && let Some(mut player) = world.entity_mut(target_entity).get_mut::<Player>()
        {
            player.0.command_angles = angles;
            player.0.set_view(view);
        }
    }

    // 2. Equipment and weapon-set changes while paused (K1 Classic blocks swaps).
    let allow_swap = !(world.resource::<super::Static>().0.game()
        == crate::combat::passive::Game::K1
        && world
            .resource::<ActiveSimModes>()
            .replaced_now(ModeCaps::RULES_KOTOR, held_world));
    if actions
        .iter()
        .any(|(_, action)| is_paused_equip(action, allow_swap))
    {
        paused_equip(world, &actions, &rows, now, allow_swap);
    }

    // 3. Mod actions whose input declares `pause_policy = "run_zero_dt"`,
    //    plus combat `Action::UseItem` forwarded to the active mode replacing
    //    `items.combat` (Phase E, Part 4.3).
    super::sim_v7::run_paused_mod_actions(world, &actions, now);
}

/// One entity as `paused_actions` snapshots it before mutating the world.
struct PausedRow {
    entity: Entity,
    id: SimId,
    avatar: Option<Seat>,
    is_object: bool,
    benched: Option<Seat>,
    view: Option<crate::math::Vec3>,
    fighter: Option<crate::combat::Fighter>,
    worn: Option<Sheet>,
    facts: Option<Arc<ObjectData>>,
    is_container: bool,
    open_container: bool,
}

/// Whether `action` is an equipment or weapon-set action that runs in a
/// zero-time paused step (`party::passes_break`). Weapon-set swaps are
/// refused while `!allow_swap` (K1 Classic mode).
fn is_paused_equip(action: &Action, allow_swap: bool) -> bool {
    match action {
        Action::Equip { .. }
        | Action::Unequip(_)
        | Action::EquipOn { .. }
        | Action::UnequipFrom { .. } => true,
        Action::SwitchWeapons | Action::SwitchWeaponsOn { .. } => allow_swap,
        _ => false,
    }
}

/// Applies `Equip`, `Unequip`, `EquipOn`, `UnequipFrom`, `SwitchWeapons` and
/// `SwitchWeaponsOn` during a zero-time pause step, matching `scripts::seats`
/// without advancing sim time or running any scripts (TSL duel forfeit
/// violations queue onto `state.pending` for the next running tick).
fn paused_equip(
    world: &mut World,
    actions: &[(Seat, Action)],
    rows: &[PausedRow],
    now: u64,
    allow_swap: bool,
) {
    let Some(library) = world.resource::<super::Static>().0.scripts().cloned() else {
        return;
    };
    let Some(module) = world.resource::<super::Static>().0.module().cloned() else {
        return;
    };
    if super::movement::screen_blacked_out(world.resource::<super::Module>(), now) {
        return;
    }
    let book = Arc::clone(&world.resource::<super::RuleBookRes>().0);
    let personas = world.resource::<super::Personas>().0.clone();
    let module_name = module.name.clone();
    let tsl =
        crate::combat::passive::Game::named(&module.game) == crate::combat::passive::Game::Tsl;
    let area_user_defined = crate::script::Hook::UserDefined
        .in_scripts(crate::script::Holder::Area, &module.area_scripts)
        .map(str::to_string);

    // The seats' own characters (benched too), sorted by seat, for `is_pc`
    // and `host`, matching `View::main_characters` and `View::host`.
    let mut own: Vec<(Seat, ObjectId)> = rows
        .iter()
        .filter(|row| !row.is_object)
        .filter_map(|row| Some((row.avatar.or(row.benched)?, ObjectId(row.id.0))))
        .collect();
    own.sort_by_key(|(seat, _)| *seat);
    let party_pcs: Vec<ObjectId> = own.iter().map(|&(_, id)| id).collect();

    let by_id = |who: ObjectId| -> Option<&PausedRow> {
        rows.binary_search_by_key(&SimId(who.0), |row| row.id)
            .ok()
            .map(|at| &rows[at])
    };

    let catalog = library.items();
    let mut out = crate::script::Out::default();
    let mut refused: Vec<(Seat, Notice)> = Vec::new();
    let mut handled = false;
    let mut updated_sheets: Vec<(Entity, Sheet)> = Vec::new();
    let mut swapped_ids: Vec<SimId> = Vec::new();
    let mut switched_ids: Vec<SimId> = Vec::new();

    {
        let mut scripts = world.resource_mut::<super::scripts::Scripts>();
        let state = &mut scripts.state;
        let lent = super::lent(&state.party);
        let mut mains = party_pcs.clone();
        if let Some(body) = state.party.switched_body().map(ObjectId) {
            match mains.first_mut() {
                Some(first) => *first = body,
                None => mains.push(body),
            }
        }
        let first_pc = mains.first().copied().unwrap_or(ObjectId::INVALID);
        let leader_seated = seat_body(rows, super::LEADER_SEAT).is_some();
        let host = [
            first_pc,
            lent.filter(|_| leader_seated)
                .map_or(first_pc, |body| ObjectId(body.0)),
        ];

        let may_dress = |state: &crate::script::State,
                         seat: Seat,
                         player: ObjectId,
                         who: ObjectId|
         -> Result<(), Notice> {
            if who == player {
                return Ok(());
            }
            let row = by_id(who).ok_or(Notice::CannotEquip)?;
            let fighter = row.fighter.as_ref().ok_or(Notice::CannotEquip)?;
            let driver = if row.is_object {
                fighter.mind.driver
            } else {
                row.avatar
            };
            if let Some(by) = driver {
                return Err(Notice::NotYours { by: Some(by) });
            }
            let companion = state
                .party
                .available
                .values()
                .any(|npc| npc.object == Some(who.0));
            match (companion, seat == super::LEADER_SEAT) {
                (true, true) => Ok(()),
                (true, false) => Err(Notice::NotYours { by: None }),
                (false, _) => Err(Notice::CannotEquip),
            }
        };

        let make_wearer =
            |state: &crate::script::State, who: ObjectId| -> crate::inventory::properties::Wearer {
                let row = by_id(who);
                let worn = row.and_then(|row| row.worn);
                let fighter = row.and_then(|row| row.fighter.as_ref());
                let affected = worn.zip(fighter).map(|(worn, fighter)| {
                    crate::combat::effects::sheet_now_with_rules(worn, fighter, now, &book)
                });
                let sheet = worn.zip(affected).map(|(worn, affected)| Sheet {
                    good_evil: worn.good_evil,
                    ..affected
                });
                let data = row.and_then(|row| row.facts.as_deref());
                let persona = row
                    .filter(|row| !row.is_object)
                    .and_then(|row| row.avatar.or(row.benched))
                    .and_then(|seat| crate::persona::of(&personas, seat));
                let classes = std::array::from_fn(|at| {
                    let template = data.map_or(&[][..], |data| &data.classes[..]);
                    match state.careers.get(&who.0) {
                        Some(career) => career.get(at).copied(),
                        None => worn.and_then(|worn| {
                            crate::levels::untaken_class(template, worn.level, at)
                        }),
                    }
                    .map_or(u8::MAX, |(class, _)| class)
                });
                let look = fighter.map_or_else(Default::default, |fighter| fighter.look);
                let locked = crate::script::body_row(look, data, persona)
                    .map_or(0, |appearance| library.locked_slots(appearance));
                crate::inventory::properties::Wearer {
                    good_evil: sheet.map_or(crate::combat::sheet::NEUTRAL, |sheet| sheet.good_evil),
                    classes,
                    race: sheet.map_or(0, |sheet| sheet.race),
                    subrace: data.map_or(0, |data| data.subrace),
                    feats: sheet.map_or_else(Default::default, |sheet| sheet.feats),
                    gender: persona
                        .map_or(data.map_or(0, |data| data.gender), |persona| persona.gender),
                    abilities: sheet.map_or([10; 6], |sheet| sheet.abilities),
                    is_pc: mains.contains(&who),
                    tag: data.map_or_else(String::new, |data| data.tag.clone()),
                    tsl,
                    locked,
                }
            };

        let check_forfeit =
            |state: &mut crate::script::State, who: ObjectId, (item, slot): (u32, u8)| {
                let in_party =
                    party_pcs.contains(&who) || state.party.creatures().any(|id| id == who.0);
                if state.party.forfeit == 0 || !in_party {
                    return;
                }
                let broken = state
                    .items
                    .get(&item)
                    .and_then(|held| state.item_facts(catalog, &held.template))
                    .and_then(|facts| {
                        let delivery = facts.weapon.map(|weapon| weapon.delivery);
                        crate::script::party::forfeit::equipping(
                            state.party.forfeit,
                            slot,
                            &facts.tag,
                            delivery,
                        )
                    });
                if let Some(broken) = broken
                    && state.party.forfeit & broken != 0
                {
                    state.party.violation = broken;
                    if let Some(script) = &area_user_defined {
                        let mut pending = crate::script::Pending::new(script, crate::script::AREA);
                        pending.number = crate::script::party::forfeit::EVENT;
                        state.pending.push_back(pending);
                    }
                }
            };

        let do_swap =
            |state: &mut crate::script::State, out: &mut crate::script::Out, who: ObjectId| {
                if state.talk.with(who, host).is_some() {
                    return;
                }
                if by_id(who)
                    .and_then(|row| row.fighter.as_ref())
                    .is_some_and(|fighter| fighter.grapple.is_some())
                {
                    return;
                }
                for moved in state.switch_weapons(out, who.0) {
                    check_forfeit(state, who, moved);
                }
                out.changes.push(crate::script::Change::Swapped { who });
            };

        for (seat, action) in actions {
            if !is_paused_equip(action, allow_swap) {
                continue;
            }
            let Some(player_id) = seat_body(rows, *seat) else {
                continue;
            };
            let player = ObjectId(player_id.0);
            if state.party.restrict {
                refused.push((*seat, Notice::Line(super::SUITED)));
                continue;
            }
            let done = match action {
                Action::Equip { .. } | Action::Unequip(_) => {
                    let wearer = make_wearer(state, player);
                    state
                        .wear_with_rules(
                            catalog,
                            &mut out,
                            (player.0, &wearer),
                            action.clone(),
                            &book,
                        )
                        .inspect(|()| {
                            if let Action::Equip { item, slot } = *action {
                                check_forfeit(state, player, (item, slot));
                            }
                        })
                }
                Action::EquipOn { who, .. } | Action::UnequipFrom { who, .. } => {
                    let who = ObjectId(*who);
                    let wearer = make_wearer(state, who);
                    may_dress(state, *seat, player, who)
                        .and_then(|()| {
                            state.wear_with_rules(
                                catalog,
                                &mut out,
                                (who.0, &wearer),
                                action.clone(),
                                &book,
                            )
                        })
                        .inspect(|()| {
                            if let Action::EquipOn { item, slot, .. } = *action {
                                check_forfeit(state, who, (item, slot));
                            }
                        })
                }
                Action::SwitchWeapons => {
                    let actor = ObjectId(super::acting_body(*seat, player_id, lent).0);
                    do_swap(state, &mut out, actor);
                    Ok(())
                }
                Action::SwitchWeaponsOn { who } => {
                    let who = ObjectId(*who);
                    may_dress(state, *seat, player, who).map(|()| do_swap(state, &mut out, who))
                }
                _ => continue,
            };
            match done {
                Ok(()) => handled = true,
                Err(notice) => refused.push((*seat, notice)),
            }
        }

        // Redress any character whose worn slots changed.
        for (who, before) in std::mem::take(&mut out.worn_before) {
            let after = state.worn(who);
            if after == before {
                continue;
            }
            if let Some(row) = by_id(ObjectId(who))
                && let Some(worn) = row.worn
            {
                updated_sheets.push((row.entity, state.redress(catalog, worn, &before, &after)));
            }
        }
        for change in out.changes {
            match change {
                crate::script::Change::Swapped { who } => swapped_ids.push(SimId(who.0)),
                crate::script::Change::WeaponSetsSwitched { who } => {
                    switched_ids.push(SimId(who.0));
                }
                _ => {}
            }
        }

        if handled {
            scripts.invalidate_goods();
        }
    }

    for (entity, sheet) in updated_sheets {
        world.entity_mut(entity).insert(PlayerSheet(sheet));
    }
    for who in swapped_ids {
        if let Some(row) = by_id(ObjectId(who.0))
            && let Some(mut fighting) = world.entity_mut(row.entity).get_mut::<Fighting>()
            && fighting.0.combat_until > now
        {
            fighting.0.weapon_wait_ms = fighting.0.weapon_wait_ms.max(0) + crate::combat::SWAP_MS;
        }
    }
    for who in switched_ids {
        if let Some(row) = by_id(ObjectId(who.0))
            && let Some(mut fighting) = world.entity_mut(row.entity).get_mut::<Fighting>()
        {
            fighting.0.mind.feat_at = 0;
        }
    }
    if !refused.is_empty() {
        world
            .resource_mut::<crate::notice::Notices>()
            .0
            .extend(refused);
    }
    if handled {
        // Refresh `Holding` (`Snapshot::goods`) immediately so the paused UI
        // reflects the newly equipped or swapped items without waiting for resume.
        let mut shown: Vec<u32> = rows
            .iter()
            .filter(|row| {
                row.fighter.as_ref().is_some_and(|fighter| {
                    super::in_party(row.avatar.map(Avatar).as_ref(), fighter)
                })
            })
            .map(|row| row.id.0)
            .collect();
        let here: Vec<u32> = rows.iter().map(|row| row.id.0).collect();
        let open: Vec<u32> = rows
            .iter()
            .filter(|row| row.open_container)
            .map(|row| row.id.0)
            .collect();
        let containers: Vec<u32> = rows
            .iter()
            .filter(|row| row.is_container)
            .map(|row| row.id.0)
            .collect();
        let goods = {
            let scripts = world.resource::<super::scripts::Scripts>();
            if crate::script::party::at_base(&module_name) {
                shown.extend(scripts.state.party.waiting_creatures());
            }
            scripts.state.goods(
                &shown,
                here.iter().copied(),
                &open,
                &containers,
                &module_name,
            )
        };
        let mut holding = world.resource_mut::<super::Holding>();
        if *holding.0 != goods {
            *Arc::make_mut(&mut holding.0) = goods;
        }
    }
}

/// The body that `seat` plays, as the scripts' step finds it: the first
/// character, by id, that carries the seat's `Avatar`.
fn seat_body(rows: &[PausedRow], seat: Seat) -> Option<SimId> {
    rows.iter()
        .find(|row| row.avatar == Some(seat))
        .map(|row| row.id)
}

/// Clears the step's shared item-use list (`Stage::PreCombatReset`) before
/// the combat stages, whether the game's own combat runs or a `[sim]` mod
/// replaces it, and expires finished replicated combat exchanges.
pub(super) fn pre_combat_reset(
    clock: Res<Clock>,
    saber_move_hooks: Res<sim_world::SaberMoveHooks>,
    mod_components: Res<crate::components::ModComponentTables>,
    mut move_components: ResMut<sim_world::MoveComponents>,
    mut spent: ResMut<super::scripts::Spent>,
    mut active_exchanges: ResMut<super::ground_nav::ActiveCombatExchanges>,
) {
    spent.0.clear();
    active_exchanges.prune_expired(clock.time_ms);
    if saber_move_hooks.mod_indices.is_empty() {
        move_components.clear();
    } else if clock.reason == super::StepReason::Predict {
        // On every other step `mod_combat` runs next and fills the rows
        // after the mods' combat stage, so only a predicted step, which
        // skips that stage, fills them here.
        mod_components.fill_move_components(&saber_move_hooks.mod_indices, &mut move_components);
    }
}

fn refresh_move_components(world: &mut World) {
    let has_hooks = !world
        .resource::<sim_world::SaberMoveHooks>()
        .mod_indices
        .is_empty();
    if has_hooks {
        let mut move_components =
            std::mem::take(&mut *world.resource_mut::<sim_world::MoveComponents>());
        let saber_move_hooks = world.resource::<sim_world::SaberMoveHooks>();
        let mod_components = world.resource::<crate::components::ModComponentTables>();
        mod_components.fill_move_components(&saber_move_hooks.mod_indices, &mut move_components);
        *world.resource_mut::<sim_world::MoveComponents>() = move_components;
    }
}

/// The `[sim]` mods' combat stage (`Stage::ModCombat`, PR 5.2): dispatches
/// live WASM `Action::Mod` and `kjk_combat_tick` hooks, and prepares
/// [`sim_world::ClassicStepView`] for built-in ECS combat mode plugins.
/// Refreshes `sim_world::MoveComponents` right afterwards when no combat stage
/// plugin runs in `StageFlushSet(Stage::ModCombat)`.
pub(super) fn mod_combat(world: &mut World) {
    super::sim_v7::run_mod_combat_stage(world);
    let has_flush = world
        .resource::<super::Static>()
        .0
        .stage_plugins()
        .iter()
        .any(|plugin| plugin.needs_mod_combat_flush());
    if !has_flush {
        refresh_move_components(world);
    }
}

/// Finishes `Stage::ModCombat` after built-in ECS combat mode plugins run:
/// refreshes `sim_world::MoveComponents` so `CombatSabers` reads any component
/// rows changed by plugins, and clears `ClassicStepView`.
pub(super) fn finish_mod_combat(world: &mut World) {
    refresh_move_components(world);
    world.resource_mut::<sim_world::ClassicStepView>().clear();
}
