//! The layout of the hooks' flat values (`mod_abi`, `docs/WASM.md`). A WASM
//! mod reads and writes these structs in its own memory, so their sizes,
//! alignments and field offsets are part of the mod interface. A change to
//! any number here breaks every built mod. The types are `mod_abi`'s, read
//! through their re-export in `sim_core::hooks`. These tests need no game
//! data, and no Wasmtime.

use std::mem::{align_of, offset_of, size_of};

use sim_core::hooks::view::{ViewEntityExt, ViewInputState};
use sim_core::hooks::wasm::{
    ComponentRowHeader, ComponentStep, IO_BYTES, MOST_STATUS_ENTRIES, StatusStep, output_offset,
};
use sim_core::hooks::{
    ActionCtx, AiSeen, AiView, CastCtx, CombatSheetView, CombatStepCtx, CombatantEntry, CompHeader,
    CompWriteHeader, ConsumableEntry, DamageCtx, DamageMod, DeliveryKind, EffectCmd, EffectCmds,
    ExtraDamageView, LastingView, ModSettingHeader, ModeChangeCtx, MotionCtx, MotionOut, MoveActor,
    MoveMod, OnHitView, RoundAnimResult, ScriptQueueHead, SimActorSummary,
    SimCmdAdvanceScriptAction, SimCmdApplyTempRoundMod, SimCmdCancelNavGoal, SimCmdDealCombatBlow,
    SimCmdEmitCombatLog, SimCmdEmitFloatingFeedback, SimCmdEmitModNotice, SimCmdFireScriptEvent,
    SimCmdForceLeap, SimCmdHeader, SimCmdPlayCombatExchange, SimCmdRequestPause,
    SimCmdSetCombatUntil, SimCmdSetFighterTarget, SimCmdSetNavGoal, SimCmdStartCastPower,
    SimCmdSwitchWeaponSet, SimCmdUseConsumable, SourceKind, StatDelta, StatusEntry, StatusRequest,
    TacticBid, TacticBids, WeaponView,
};

/// One value type: its name, its size and alignment in bytes, and the
/// offset of each field, as the type has them and as they are pinned.
struct Layout {
    name: &'static str,
    actual: (usize, usize, Vec<(&'static str, usize)>),
    pinned: (usize, usize, Vec<(&'static str, usize)>),
}

/// A `Layout` row: the type, its pinned size and alignment, and each field
/// with its pinned offset.
macro_rules! layout {
    ($ty:ty, $size:expr, $align:expr, [$($field:ident: $offset:expr),* $(,)?]) => {
        Layout {
            name: stringify!($ty),
            actual: (
                size_of::<$ty>(),
                align_of::<$ty>(),
                vec![$((stringify!($field), offset_of!($ty, $field))),*],
            ),
            pinned: ($size, $align, vec![$((stringify!($field), $offset)),*]),
        }
    };
}

/// Every value type that crosses into a hook has the pinned size,
/// alignment and field offsets. (proposed 2026-12-05, awaiting approval)
#[test]
fn value_types_keep_their_layout() {
    approved_tests::init_stage_plugins();
    let rows = [
        layout!(SourceKind, 1, 1, []),
        layout!(DeliveryKind, 1, 1, []),
        layout!(LastingView, 32, 8, [
            until: 0, by: 8, id: 12, third: 16, spell: 20, amount: 22, modifies: 24, of: 25,
        ]),
        layout!(DamageCtx, 32, 8, [
            now_ms: 0, attacker: 8, target: 12, damage: 16, spell: 20, source: 22, delivery: 23,
            damage_type: 24, lasting_count: 25, comp_count: 26, reserved: 27, pad: 28,
        ]),
        layout!(CompHeader, 8, 4, [entity: 0, comp_index: 4, len: 6]),
        layout!(CompWriteHeader, 8, 2, [comp_index: 0, len: 2, op: 4, pad: 5]),
        layout!(ComponentStep, 24, 8, [
            now_ms: 0, dt_ms: 8, comp_index: 12, count: 14, stride: 16, reserved: 18, pad: 20,
        ]),
        layout!(ComponentRowHeader, 8, 4, [entity: 0, len: 4, flags: 6]),
        layout!(StatusRequest, 12, 4, [
            duration_ms: 0, spell: 4, amount: 6, modifies: 8, of: 9, wanted: 10,
        ]),
        layout!(DamageMod, 16, 4, [scale_permille: 0, status: 4]),
        layout!(StatDelta, 8, 4, [vitality: 0, force_points: 4]),
        layout!(StatusEntry, 40, 8, [slot: 0, bearer: 32, reserved: 36]),
        layout!(StatusStep, 16, 8, [now_ms: 0, dt_ms: 8, count: 12]),
        layout!(CastCtx, 96, 8, [
            now_ms: 0, at: 8, caster: 20, target: 24, caught: 28, row: 92, caught_count: 94,
        ]),
        layout!(EffectCmd, 20, 4, [
            who: 0, amount: 4, duration_ms: 8, id: 12, kind: 16, modifies: 17, of: 18,
            damage_type: 19,
        ]),
        layout!(EffectCmds, 164, 4, [len: 0, cmds: 4]),
        layout!(AiSeen, 64, 4, [
            id: 0, distance_m: 4, vitality_permille: 8, spell_count: 10, spells: 12,
            spells_left_ms: 28, statuses: 60, foe: 62,
        ]),
        layout!(AiView, 1048, 8, [now_ms: 0, me: 8, target: 12, seen_count: 16, seen: 20]),
        layout!(TacticBid, 8, 4, [score_permille: 0, row: 4, tag: 6]),
        layout!(TacticBids, 68, 4, [len: 0, bids: 4]),
        layout!(MoveActor, 16, 8, [id: 0, saber_move: 4, stance_set: 6, style: 7, inputs: 8]),
        layout!(MoveMod, 12, 4, [
            damage_permille: 0, swing_time_permille: 4, block_cost_permille: 8,
        ]),
        layout!(ActionCtx, 32, 8, [
            now_ms: 0, inputs: 8, actor: 16, target: 20, tag: 24, payload_len: 26, reserved: 28,
        ]),
        layout!(MotionCtx, 120, 8, [
            struct_size: 0, comp_offset: 2, cc_flags: 4, motion_flags: 6, now_ms: 8,
            mod_inputs: 16, feat_mask: 24, origin: 32, velocity: 44, view: 56,
            ground_normal: 68, takeoff_z: 80, gravity: 84, run_speed: 88, dt_ms: 92,
            entity: 96, fp: 100, max_fp: 104, buttons: 108, holds: 110, grounded: 111,
            forward: 112, right: 113, up: 114, comp_count: 115, pad: 116,
        ]),
        layout!(MotionOut, 56, 4, [
            struct_size: 0, writes_offset: 2, notices_offset: 4, claim_priority: 6, pad_hdr: 7,
            accel: 8, impulse: 20, gravity_permille: 32, air_accel_permille: 36,
            max_speed_permille: 40, flags: 44, legs_anim: 48, torso_anim: 50, pad: 52,
        ]),
        layout!(ViewEntityExt, 40, 4, [
            id: 0, aim_pos: 4, velocity: 16, saber_style: 28, saber_lit: 29, grounded: 30,
            pad0: 31, flags_ext: 32, pad1: 36,
        ]),
        layout!(ViewInputState, 64, 8, [
            pressed_mask: 0, held_mask: 8, camera_pos: 16, camera_yaw: 28, camera_pitch: 32,
            camera_fov: 36, mouse_dx: 40, mouse_dy: 44, stick_rx: 48, stick_ry: 52,
            viewport_w: 56, viewport_h: 60,
        ]),
        // Sim ABI v7 structs (PR 5.2).
        layout!(CombatStepCtx, 40, 8, [
            now_ms: 0, tick: 8, dt_ms: 16, flags: 20, active_count: 24, game: 26, difficulty: 27,
            friendly_fire: 28, pad: 29, party_damage_pct: 30, enemy_damage_pct: 32, pad2: 34,
            conversations: 36,
        ]),
        layout!(ModeChangeCtx, 24, 8, [
            now_ms: 0, tick: 8, mod_index: 16, is_active: 18, game: 19, flags: 20,
        ]),
        layout!(CombatantEntry, 8, 4, [entity_id: 0, side_flags: 4, faction: 6, pad: 7]),
        layout!(SimActorSummary, 112, 8, [
            pos_m: 0, vel_m: 12, yaw_deg: 24, personal_space_m: 28, combat_until_ms: 32,
            aware_at_ms: 40, entity_id: 48, target_id: 52, hp: 56, max_hp: 60, fp: 64, max_fp: 68,
            actor_flags: 72, cc_flags: 76, main_range_m: 80, off_range_m: 84, npc_ai_style: 88,
            faction: 92, life: 93, driver_seat: 94, weapon_set_active: 95, main_delivery: 96,
            off_delivery: 97, script_queue_len: 98, weapon_wait_ms: 100, reserved: 104,
        ]),
        layout!(ExtraDamageView, 4, 1, [damage_type: 0, dice: 1, die: 2, bonus: 3]),
        layout!(OnHitView, 6, 1, [present: 0, kind: 1, chance: 2, seconds: 3, dc: 4, param: 5]),
        layout!(WeaponView, 64, 4, [
            base_item: 0, damage_types: 2, range_m: 4, extra_damage_types: 8, versus_race: 10,
            versus_attack: 11, versus_damage: 12, dice: 13, die: 14, bonus_dice: 15, bonus_die: 16,
            damage_bonus: 17, attack_bonus: 18, deflect: 19, crit_threat: 20, crit_mult: 21,
            delivery: 22, wield_number: 23, enhancement: 24, weapon_flags: 25, weapon_flags_ext: 26,
            targeting_rank: 27, massive_dice: 28, massive_die: 29, massive_bonus: 30,
            versus_damage_type: 31, versus_dice: 32, versus_die: 33, pad: 34, extras: 36,
            on_hits: 48, reserved: 60,
        ]),
        layout!(CombatSheetView, 248, 8, [
            immunity_mask: 0, weapons: 8, abilities: 136, ability_mods: 142, saves: 148,
            defense: 154, bab: 156, shield_remaining: 158, shield_damage_type_mask: 160,
            tsl_form: 162, attack_effect_mod: 164, damage_effect_mod: 166, force_resistance: 168,
            classes: 170, class_levels: 173, damage_resist: 176, damage_immunity_pct: 189,
            level_total: 202, size: 203, race: 204, good_evil: 205, extra_attacks: 206,
            armor_dex_cap: 207, sneak_attack_dice: 208, dual_strike_rank: 209,
            close_combat_rank: 210, twf_rank: 211, superior_twf_rank: 212, dueling_rank: 213,
            sheet_flags: 214, flanking_allies: 216, threatened_by: 217, weapon_master_level: 218,
            mastery_mask: 219, defense_base: 220, defense_dex: 222, defense_effects: 224,
            shield_vulnerable_mask: 226, shield_resist: 228, shield_row: 230,
            shield_until_ms: 232, reserved: 240,
        ]),
        layout!(ConsumableEntry, 16, 4, [
            item_id: 0, label_hash: 4, spell_row: 8, base_item: 10, stack_count: 12, kind: 14,
            dc: 15,
        ]),
        layout!(RoundAnimResult, 16, 4, [
            swing_row: 0, answer_row: 2, hit_ms: 4, round_kind: 6, anim_phase: 7,
            acting_remaining_ms: 8, acting_row: 12, pad: 14,
        ]),
        layout!(ScriptQueueHead, 40, 8, [
            target_id: 0, target_pos: 4, param_a: 16, param_b: 20, spell_or_feat_row: 24,
            queue_len: 26, kind: 28, flags: 29, pad: 30, started_ms: 32,
        ]),
        layout!(ModSettingHeader, 16, 4, [
            kind: 0, pad: 1, int_or_bits: 4, text_len: 8, reserved: 12,
        ]),
        layout!(SimCmdHeader, 4, 2, [kind: 0, flags: 2]),
        layout!(SimCmdDealCombatBlow, 40, 4, [
            kind: 0, flags: 2, attacker: 4, target: 8, damage: 12, roll_bonus: 16, target_dc: 18,
            damage_type: 20, outcome: 21, delivery: 22, roll_d20: 23, shield_drain: 24, pad: 26,
            reserved: 28,
        ]),
        layout!(SimCmdPlayCombatExchange, 24, 4, [
            kind: 0, flags: 2, attacker: 4, target: 8, swing_row: 12, answer_row: 14, hit_ms: 16,
            duration_ms: 18, bolt_style: 20, bolt_color: 21, pad: 22,
        ]),
        layout!(SimCmdStartCastPower, 28, 4, [
            kind: 0, flags: 2, caster: 4, target: 8, target_pos: 12, spell_row: 24, pad: 26,
        ]),
        layout!(SimCmdUseConsumable, 20, 4, [
            kind: 0, flags: 2, actor: 4, target: 8, item_id: 12, spell_row: 16, pad: 18,
        ]),
        layout!(SimCmdSetNavGoal, 28, 4, [
            kind: 0, flags: 2, actor: 4, target: 8, point_m: 12, range_m: 24,
        ]),
        layout!(SimCmdCancelNavGoal, 8, 4, [kind: 0, flags: 2, actor: 4]),
        layout!(SimCmdForceLeap, 16, 4, [kind: 0, flags: 2, actor: 4, target: 8, range_m: 12]),
        layout!(SimCmdAdvanceScriptAction, 12, 4, [
            kind: 0, flags: 2, actor: 4, status: 8, pad: 9,
        ]),
        layout!(SimCmdFireScriptEvent, 24, 4, [
            kind: 0, flags: 2, actor: 4, event_kind: 8, spell_row: 10, user_event_number: 12,
            other: 16, perception: 20, pad: 21,
        ]),
        layout!(SimCmdSetFighterTarget, 12, 4, [kind: 0, flags: 2, actor: 4, target: 8]),
        layout!(SimCmdSetCombatUntil, 16, 8, [kind: 0, flags: 2, actor: 4, until_ms: 8]),
        layout!(SimCmdSwitchWeaponSet, 8, 4, [kind: 0, flags: 2, actor: 4]),
        layout!(SimCmdApplyTempRoundMod, 32, 8, [
            kind: 0, flags: 2, actor: 4, expires_ms: 8, ac_delta: 16, attack_delta: 18,
            save_delta: 20, shield_delta: 22, damage_delta: 24, attacks_delta: 26, reserved: 28,
        ]),
        layout!(SimCmdEmitCombatLog, 44, 4, [
            kind: 0, flags: 2, actor: 4, target: 8, strref_or_key: 12, category: 16, pad: 18,
            args: 20,
        ]),
        layout!(SimCmdEmitFloatingFeedback, 20, 4, [
            kind: 0, flags: 2, entity: 4, strref_or_key: 8, value: 12, feedback_kind: 16, pad: 18,
        ]),
        layout!(SimCmdRequestPause, 8, 2, [
            kind: 0, flags: 2, reason_tag: 4, caller_seat: 6, pad: 7,
        ]),
        layout!(SimCmdEmitModNotice, 12, 2, [
            kind: 0, flags: 2, seat: 4, pad0: 5, tag: 6, payload_len: 8, pad1: 10,
        ]),
    ];
    for row in rows {
        assert_eq!(row.actual, row.pinned, "the layout of {}", row.name);
    }
}

/// A call of the status hook covers at most 85 entries. Its input, a
/// `StatusStep` of 16 bytes, and its output, 85 entries of 40 bytes and 85
/// deltas of 8 bytes, then fill the I/O buffer of 4,096 bytes exactly. One
/// entry more would not fit. (proposed 2026-12-06, awaiting approval)
#[test]
fn status_calls_fit_the_io_buffer() {
    approved_tests::init_stage_plugins();
    let call = |entries: usize| {
        output_offset(size_of::<StatusStep>())
            + entries * (size_of::<StatusEntry>() + size_of::<StatDelta>())
    };
    assert_eq!(IO_BYTES, 4096);
    assert_eq!(MOST_STATUS_ENTRIES, 85);
    assert_eq!(call(MOST_STATUS_ENTRIES), 4096);
    assert!(call(MOST_STATUS_ENTRIES + 1) > IO_BYTES);
}
