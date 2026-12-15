//! Builders of the `ValidatedSimCmd`s that Classic combat emits. Each returns
//! the host's status: 0, or a negative `SIM_ERR_*` code.

use mod_abi::NO_ID;
use mod_abi::sim_v7::{
    SimCmdApplyTempRoundMod, SimCmdCancelNavGoal, SimCmdEmitCombatLog, SimCmdEmitFloatingFeedback,
    SimCmdForceLeap, SimCmdLayMine, SimCmdPlayCombatExchange, SimCmdSetCombatUntil,
    SimCmdSetFighterTarget, SimCmdSetNavGoal, SimCmdStartCastPower, SimCmdSwitchWeaponSet,
    cast_flags, combat_log_category, nav_flags, sim_cmd, temp_mod_flags,
};
use sim_core::hooks::ValidatedSimCmd;

use crate::host::Host;

pub fn set_target(host: &mut Host<'_>, actor: u32, target: u32) -> i32 {
    host.emit(ValidatedSimCmd::SetFighterTarget(SimCmdSetFighterTarget {
        kind: sim_cmd::SET_FIGHTER_TARGET,
        flags: 0,
        actor,
        target,
    }))
}

pub fn combat_until(host: &mut Host<'_>, actor: u32, until_ms: u64) -> i32 {
    host.emit(ValidatedSimCmd::SetCombatUntil(SimCmdSetCombatUntil {
        kind: sim_cmd::SET_COMBAT_UNTIL,
        flags: 0,
        actor,
        until_ms,
    }))
}

/// Sends `actor` running to `target` until it stands within `range_m`.
pub fn chase(host: &mut Host<'_>, actor: u32, target: u32, range_m: f32) -> i32 {
    host.emit(ValidatedSimCmd::SetNavGoal(SimCmdSetNavGoal {
        kind: sim_cmd::SET_NAV_GOAL,
        flags: nav_flags::RUN | nav_flags::FACE_TARGET | nav_flags::USE_TARGET_ENTITY,
        actor,
        target,
        point_m: [0.0; 3],
        range_m,
    }))
}

/// Sends `actor` to `point_m` until it stands within `range_m`, running if
/// `run` is set and walking if not.
pub fn walk_to(host: &mut Host<'_>, actor: u32, point_m: [f32; 3], range_m: f32, run: bool) -> i32 {
    host.emit(ValidatedSimCmd::SetNavGoal(SimCmdSetNavGoal {
        kind: sim_cmd::SET_NAV_GOAL,
        flags: if run { nav_flags::RUN } else { 0 },
        actor,
        target: NO_ID,
        point_m,
        range_m,
    }))
}

pub fn stop(host: &mut Host<'_>, actor: u32) -> i32 {
    host.emit(ValidatedSimCmd::CancelNavGoal(SimCmdCancelNavGoal {
        kind: sim_cmd::CANCEL_NAV_GOAL,
        flags: 0,
        actor,
    }))
}

/// Launches a deterministic ballistic Force Jump arc toward `target` up to
/// `range_m` metres.
pub fn force_leap(host: &mut Host<'_>, actor: u32, target: u32, range_m: f32) -> i32 {
    host.emit(ValidatedSimCmd::ForceLeap(SimCmdForceLeap {
        kind: sim_cmd::FORCE_LEAP,
        flags: 0,
        actor,
        target,
        range_m,
    }))
}

pub fn exchange(
    host: &mut Host<'_>,
    attacker: u32,
    target: u32,
    swing_row: u16,
    answer_row: u16,
    hit_ms: u16,
    flags: u16,
) -> i32 {
    host.emit(ValidatedSimCmd::PlayCombatExchange(
        SimCmdPlayCombatExchange {
            kind: sim_cmd::PLAY_COMBAT_EXCHANGE,
            flags,
            attacker,
            target,
            swing_row,
            answer_row,
            hit_ms,
            duration_ms: 1500,
            bolt_style: 0,
            bolt_color: 0,
            pad: 0,
        },
    ))
}

/// Casts the Force power `spell_row` on `target`, or at `point_m` when
/// there is no target. The caster pays its Force points.
pub fn cast(
    host: &mut Host<'_>,
    caster: u32,
    target: u32,
    point_m: [f32; 3],
    spell_row: u16,
) -> i32 {
    host.emit(ValidatedSimCmd::StartCastPower(SimCmdStartCastPower {
        kind: sim_cmd::START_CAST_POWER,
        flags: if target == NO_ID {
            cast_flags::AT_POINT
        } else {
            0
        },
        caster,
        target,
        target_pos: point_m,
        spell_row,
        pad: 0,
    }))
}

/// Starts a grenade throw animation without deducting the item or spawning its
/// ballistic projectile until the release threshold.
#[allow(clippy::too_many_arguments)]
pub(crate) fn start_grenade_throw(
    host: &mut Host<'_>,
    actor: u32,
    target: u32,
    item_id: u32,
    spell_row: u16,
    release_ms: u16,
    duration_ms: u16,
    close: bool,
) -> crate::host::ItemUseStatus {
    host.start_grenade_throw(
        actor,
        target,
        item_id,
        spell_row,
        release_ms,
        duration_ms,
        close,
    )
}

/// Deducts one grenade and spawns its ballistic projectile from `actor` toward
/// `target`.
pub fn lob_grenade(
    host: &mut Host<'_>,
    actor: u32,
    target: u32,
    target_pos_m: [f32; 3],
    item_id: u32,
    spell_row: u16,
) -> i32 {
    host.lob_grenade(actor, target, target_pos_m, item_id, spell_row)
}

/// Starts a consumable item-use animation without deducting the item or
/// running its impact script until the impact threshold.
#[allow(clippy::too_many_arguments)]
pub(crate) fn start_item_use(
    host: &mut Host<'_>,
    actor: u32,
    target: u32,
    item_id: u32,
    spell_row: u16,
    impact_ms: u16,
    duration_ms: u16,
) -> crate::host::ItemUseStatus {
    host.start_item_use(actor, target, item_id, spell_row, impact_ms, duration_ms)
}

/// Deducts one consumable item and applies its spell impact script and audio
/// without pushing an animation exchange.
pub(crate) fn apply_item_use(
    host: &mut Host<'_>,
    actor: u32,
    target: u32,
    item_id: u32,
    spell_row: u16,
    instant: bool,
) -> i32 {
    host.apply_item_use(actor, target, item_id, spell_row, instant)
}

/// Clears any active item-use or grenade-throw exchange started by `actor`.
pub(crate) fn cancel_item_exchange(host: &mut Host<'_>, actor: u32) -> i32 {
    host.cancel_item_exchange(actor)
}

/// Sets mine kit `item_id` for `actor` at `point_m` (actor's position when `flags == 0`).
pub fn lay_mine(host: &mut Host<'_>, actor: u32, item_id: u32, point_m: [f32; 3]) -> i32 {
    host.emit(ValidatedSimCmd::LayMine(SimCmdLayMine {
        kind: sim_cmd::LAY_MINE,
        flags: 0,
        actor,
        item_id,
        point_m,
    }))
}

pub fn swap_weapons(host: &mut Host<'_>, actor: u32) -> i32 {
    host.emit(ValidatedSimCmd::SwitchWeaponSet(SimCmdSwitchWeaponSet {
        kind: sim_cmd::SWITCH_WEAPON_SET,
        flags: 0,
        actor,
    }))
}

/// Lowers `actor`'s defense by `penalty` for `ms` milliseconds, as an
/// active feat does for the round it is used in.
pub fn defense_penalty(host: &mut Host<'_>, actor: u32, penalty: i16, ms: u64) -> i32 {
    host.emit(ValidatedSimCmd::ApplyTempRoundMod(
        SimCmdApplyTempRoundMod {
            kind: sim_cmd::APPLY_TEMP_ROUND_MOD,
            flags: temp_mod_flags::DURATION_MS,
            actor,
            expires_ms: ms,
            ac_delta: penalty,
            ..SimCmdApplyTempRoundMod::default()
        },
    ))
}

/// Stuns `actor` for `ms` milliseconds.
pub fn stun(host: &mut Host<'_>, actor: u32, ms: u64) -> i32 {
    host.emit(ValidatedSimCmd::ApplyTempRoundMod(
        SimCmdApplyTempRoundMod {
            kind: sim_cmd::APPLY_TEMP_ROUND_MOD,
            flags: temp_mod_flags::DURATION_MS | temp_mod_flags::STUN,
            actor,
            expires_ms: ms,
            ..SimCmdApplyTempRoundMod::default()
        },
    ))
}

/// Knocks `actor` down for `ms` milliseconds (TSL Power Attack / Power Blast
/// critical knockback).
pub fn knockdown(host: &mut Host<'_>, actor: u32, ms: u64) -> i32 {
    host.emit(ValidatedSimCmd::ApplyTempRoundMod(
        SimCmdApplyTempRoundMod {
            kind: sim_cmd::APPLY_TEMP_ROUND_MOD,
            flags: temp_mod_flags::DURATION_MS | temp_mod_flags::KNOCKDOWN,
            actor,
            expires_ms: ms,
            ..SimCmdApplyTempRoundMod::default()
        },
    ))
}

/// Keys for structured combat log lines (`SimCmdEmitCombatLog::strref_or_key`).
pub mod log_key {
    pub const ATTACK: u32 = 1;
    pub const CRIT_DAMAGE: u32 = 2;
    pub const SNEAK_DAMAGE: u32 = 3;
    pub const REFLECT_DAMAGE: u32 = 4;
    pub const SAVE_STUN: u32 = 5;
    pub const SAVE_KNOCKBACK: u32 = 6;
    pub const DEFLECT: u32 = 7;
    pub const REFLECT: u32 = 8;
    pub const SHIELD: u32 = 9;
    pub const INEFFECTIVE: u32 = 10;
    #[allow(dead_code)]
    pub const FORCE_CAST: u32 = 11;
    pub const ITEM_MISSING: u32 = 12;
}

/// Writes one line of `category` with the key `key` and the numbers `args`
/// to the combat log.
fn log(
    host: &mut Host<'_>,
    actor: u32,
    target: u32,
    category: u16,
    key: u32,
    args: [i32; 6],
) -> i32 {
    host.emit(ValidatedSimCmd::EmitCombatLog(SimCmdEmitCombatLog {
        kind: sim_cmd::EMIT_COMBAT_LOG,
        flags: 0,
        actor,
        target,
        strref_or_key: key,
        category,
        pad: 0,
        args,
    }))
}

/// Writes an attack roll to the combat log. `args` holds `[d20, roll_bonus,
/// target_defense, landed (0/1), damage, crit (0/1)]`.
pub fn log_attack(host: &mut Host<'_>, actor: u32, target: u32, args: [i32; 6]) -> i32 {
    log(
        host,
        actor,
        target,
        combat_log_category::ATTACK,
        log_key::ATTACK,
        args,
    )
}

/// Writes a damage breakdown line (critical hit, sneak attack, or reflected
/// damage) to the combat log.
pub fn log_damage(
    host: &mut Host<'_>,
    actor: u32,
    target: u32,
    key: u32,
    damage: i32,
    crit: bool,
    sneak: bool,
) -> i32 {
    let args = [damage, i32::from(crit), i32::from(sneak), 0, 0, 0];
    log(host, actor, target, combat_log_category::DAMAGE, key, args)
}

/// Writes a Fortitude saving throw line (Critical Strike / Sniper Shot Stun or
/// TSL Power Attack / Power Blast Knockback) to the combat log.
#[allow(clippy::too_many_arguments)]
pub fn log_save(
    host: &mut Host<'_>,
    actor: u32,
    target: u32,
    key: u32,
    d20: i32,
    bonus: i32,
    dc: i32,
    saved: bool,
) -> i32 {
    let args = [d20, bonus, dc, i32::from(saved), key as i32, 0];
    log(host, actor, target, combat_log_category::SAVE, key, args)
}

/// Writes a Blaster Bolt Deflection / Reflection line to the combat log.
pub fn log_deflect(
    host: &mut Host<'_>,
    actor: u32,
    target: u32,
    deflect_total: i32,
    attack_total: i32,
    reflected: bool,
    reflected_damage: i32,
) -> i32 {
    let key = if reflected {
        log_key::REFLECT
    } else {
        log_key::DEFLECT
    };
    let args = [
        deflect_total,
        attack_total,
        i32::from(reflected),
        reflected_damage,
        0,
        0,
    ];
    log(host, actor, target, combat_log_category::DEFLECT, key, args)
}

/// Writes an Energy Shield absorption line to the combat log.
pub fn log_shield(
    host: &mut Host<'_>,
    actor: u32,
    target: u32,
    absorbed: i32,
    remaining: i32,
) -> i32 {
    let args = [absorbed, remaining, 0, 0, 0, 0];
    log(
        host,
        actor,
        target,
        combat_log_category::SHIELD,
        log_key::SHIELD,
        args,
    )
}

/// Writes a combat status line (e.g., weapon ineffective) to the combat log.
pub fn log_status(host: &mut Host<'_>, actor: u32, target: u32, key: u32, args: [i32; 6]) -> i32 {
    log(host, actor, target, combat_log_category::STATUS, key, args)
}

pub fn feedback(host: &mut Host<'_>, entity: u32, feedback_kind: u16, value: i32) -> i32 {
    host.emit(ValidatedSimCmd::EmitFloatingFeedback(
        SimCmdEmitFloatingFeedback {
            kind: sim_cmd::EMIT_FLOATING_FEEDBACK,
            flags: 0,
            entity,
            strref_or_key: 0,
            value,
            feedback_kind,
            pad: 0,
        },
    ))
}
