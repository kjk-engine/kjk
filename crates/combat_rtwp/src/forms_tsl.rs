//! All 7 TSL Lightsaber Forms (`spells.2da` 258..=264) and 4 Force Forms
//! (`265..=268`), matching `docs/rtwp-cleanroom-spec.md` §5.1 and
//! `data/rules/forms.toml`.
//!
//! Lightsaber Forms apply only in KOTOR 2 (`TSL`) while wielding a lightsaber
//! in the main hand. Force Forms apply in KOTOR 2 regardless of equipped
//! weapon. None of these Forms apply in KOTOR 1 (`K1`).

use mod_abi::sim_v7::{CombatSheetView, weapon_flags, weapon_flags_ext};

use crate::Rules;
use crate::d20::TSL;

/// `spells.2da` rows for all 7 Lightsaber Forms and 4 Force Forms.
pub mod rows {
    pub const SHII_CHO: u16 = 258;
    pub const MAKASHI: u16 = 259;
    pub const SORESU: u16 = 260;
    pub const ATARU: u16 = 261;
    pub const SHIEN: u16 = 262;
    pub const NIMAN: u16 = 263;
    pub const JUYO: u16 = 264;
    pub const FORCE_CHANNEL: u16 = 265;
    pub const FORCE_POTENCY: u16 = 266;
    pub const FORCE_AFFINITY: u16 = 267;
    pub const FORCE_MASTERY: u16 = 268;
}

/// Complete stat modifiers of one TSL Form.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct FormProfile {
    pub attack: i32,
    pub attack_vs_saber: i32,
    pub defense_vs_target: i32,
    pub defense_vs_others: i32,
    pub damage: i32,
    pub threat_delta: i32,
    pub crit_mult: i32,
    pub crit_confirm: i32,
    pub deflect: i32,
    pub extra_attacks: usize,
    /// TSL "Saves vs Force Powers" stat (`k_sp1_generic`). Positive lowers
    /// incoming enemy Force power DC by this amount; negative raises incoming
    /// enemy Force DC.
    pub saves_vs_fp: i32,
    /// Bonus added to this caster's own Force power save DC (`+2` Mastery).
    pub own_force_dc: i32,
    /// Flat bonus to each Force power damage roll (`+3` Force Focus / Channel).
    pub force_damage_flat: i32,
    /// Percentage bonus to Force power damage (`+30` Force Potency).
    pub force_damage_pct: i32,
    /// Percentage bonus to Force power duration (`+50` Mastery).
    pub force_duration_pct: i32,
    /// Force point cost multiplier in percent (`100` normal, `120` Potency & Mastery).
    pub fp_cost_pct: i32,
    /// Combat FP regen base as percent of OOC rate (`30` Niman, `60` Affinity, `0` default).
    pub combat_fp_regen_pct: i32,
    /// Flat FP regen bonus in tenths (`5` = `+0.5` for Force Channel).
    pub fp_regen_bonus_tenths: i32,
}

fn has_main_saber(sheet: &CombatSheetView) -> bool {
    let w = &sheet.weapons[0];
    w.weapon_flags & weapon_flags::PRESENT != 0
        && w.weapon_flags_ext & weapon_flags_ext::LIGHTSABER != 0
}

/// Whether `row` is one of the 7 Lightsaber Forms (`258..=264`).
pub const fn is_saber_form(row: u16) -> bool {
    row >= rows::SHII_CHO && row <= rows::JUYO
}

/// Whether `row` is one of the 4 Force Forms (`265..=268`).
pub const fn is_force_form(row: u16) -> bool {
    row >= rows::FORCE_CHANNEL && row <= rows::FORCE_MASTERY
}

/// The active TSL Form row on `sheet` in `game`, or `0` when inactive.
pub fn active_form(sheet: &CombatSheetView, game: u8) -> u16 {
    if game != TSL {
        return 0;
    }
    let row = sheet.tsl_form;
    if is_saber_form(row) {
        if has_main_saber(sheet) { row } else { 0 }
    } else if is_force_form(row) {
        row
    } else {
        0
    }
}

/// Lookup table for all 11 TSL Forms (`258..=268`).
pub const fn profile_of(row: u16) -> FormProfile {
    let base = FormProfile {
        attack: 0,
        attack_vs_saber: 0,
        defense_vs_target: 0,
        defense_vs_others: 0,
        damage: 0,
        threat_delta: 0,
        crit_mult: 0,
        crit_confirm: 0,
        deflect: 0,
        extra_attacks: 0,
        saves_vs_fp: 0,
        own_force_dc: 0,
        force_damage_flat: 0,
        force_damage_pct: 0,
        force_duration_pct: 0,
        fp_cost_pct: 100,
        combat_fp_regen_pct: 0,
        fp_regen_bonus_tenths: 0,
    };
    match row {
        rows::SHII_CHO => FormProfile {
            attack: 1,
            defense_vs_others: 3,
            ..base
        },
        rows::MAKASHI => FormProfile {
            attack_vs_saber: 3,
            damage: 3,
            deflect: -5,
            saves_vs_fp: 2,
            ..base
        },
        rows::SORESU => FormProfile {
            defense_vs_target: 2,
            threat_delta: -1,
            deflect: 4,
            ..base
        },
        rows::ATARU => FormProfile {
            defense_vs_target: 3,
            defense_vs_others: -2,
            threat_delta: 1,
            deflect: -4,
            ..base
        },
        rows::SHIEN => FormProfile {
            attack: 2,
            defense_vs_target: -5,
            crit_mult: 1,
            deflect: 2,
            ..base
        },
        rows::NIMAN => FormProfile {
            attack: 1,
            defense_vs_target: 1,
            defense_vs_others: 1,
            deflect: 1,
            saves_vs_fp: 1,
            combat_fp_regen_pct: 30,
            ..base
        },
        rows::JUYO => FormProfile {
            defense_vs_target: -2,
            defense_vs_others: -4,
            crit_confirm: 4,
            extra_attacks: 1,
            saves_vs_fp: -4,
            ..base
        },
        rows::FORCE_CHANNEL => FormProfile {
            force_damage_flat: 3,
            saves_vs_fp: 2,
            fp_regen_bonus_tenths: 5,
            ..base
        },
        rows::FORCE_POTENCY => FormProfile {
            force_damage_pct: 30,
            fp_cost_pct: 120,
            ..base
        },
        rows::FORCE_AFFINITY => FormProfile {
            combat_fp_regen_pct: 60,
            ..base
        },
        rows::FORCE_MASTERY => FormProfile {
            force_duration_pct: 50,
            own_force_dc: 2,
            saves_vs_fp: -4,
            fp_cost_pct: 120,
            ..base
        },
        _ => base,
    }
}

/// Active Form profile for `sheet` in `game`.
pub fn active_profile(sheet: &CombatSheetView, game: u8) -> FormProfile {
    profile_of(active_form(sheet, game))
}

/// Form attack bonus against `target` (Shii-Cho `+1`, Makashi `+3` vs saber,
/// Shien `+2`, Niman `+1`).
pub fn to_hit(attacker: &CombatSheetView, target: &CombatSheetView, game: u8) -> i32 {
    let p = active_profile(attacker, game);
    p.attack
        + if has_main_saber(target) {
            p.attack_vs_saber
        } else {
            0
        }
}

/// Form defense modifier for `defender` depending on whether the attacker is
/// `defender`'s current combat target (`targeted`).
pub fn defense_mod(defender: &CombatSheetView, targeted: bool, game: u8) -> i32 {
    let p = active_profile(defender, game);
    if targeted {
        p.defense_vs_target
    } else {
        p.defense_vs_others
    }
}

/// Form flat weapon damage bonus (Makashi `+3`, multiplied on crit).
pub fn damage_bonus(attacker: &CombatSheetView, game: u8) -> i32 {
    active_profile(attacker, game).damage
}

/// Form critical threat range shift (Ataru `+1`, Soresu `-1`).
pub fn threat_delta(attacker: &CombatSheetView, game: u8) -> i32 {
    active_profile(attacker, game).threat_delta
}

/// Form critical multiplier bonus (Shien `+1x`).
pub fn crit_mult_bonus(attacker: &CombatSheetView, game: u8) -> i32 {
    active_profile(attacker, game).crit_mult
}

/// Form critical confirmation roll bonus (Juyo `+4` from `rtwp.toml`).
pub fn crit_confirm_bonus(attacker: &CombatSheetView, game: u8, rules: &Rules) -> i32 {
    if active_form(attacker, game) == rows::JUYO {
        rules.crit_confirm_juyo_bonus_tsl
    } else {
        active_profile(attacker, game).crit_confirm
    }
}

/// Form blaster bolt deflection modifier (`+4` Soresu, `+2` Shien, `+1` Niman,
/// `-4` Ataru, `-5` Makashi).
pub fn deflect_bonus(defender: &CombatSheetView, game: u8) -> i32 {
    active_profile(defender, game).deflect
}

/// Form extra main-hand attacks per round (`+1` for Juyo with lightsaber).
pub fn extra_attacks(attacker: &CombatSheetView, game: u8) -> usize {
    active_profile(attacker, game).extra_attacks
}

/// Adjusted Force power save DC incorporating both caster's Force Form DC bonus
/// (Force Mastery `+2`) and target's TSL Saves-vs-Force-Powers DC inversion:
/// `+2` Saves vs FP subtracts `2` from incoming enemy DC; `-4` Saves vs FP
/// adds `4` to incoming enemy DC!
#[allow(dead_code)]
pub fn adjusted_force_dc(
    base_dc: i32,
    caster: &CombatSheetView,
    target: &CombatSheetView,
    game: u8,
) -> i32 {
    let caster_p = active_profile(caster, game);
    let target_p = active_profile(target, game);
    base_dc + caster_p.own_force_dc - target_p.saves_vs_fp
}

/// Adjusted Force power FP cost (floor-rounded; Potency & Mastery multiply by 1.2x).
#[allow(dead_code)]
pub fn adjusted_fp_cost(base_cost: i32, caster: &CombatSheetView, game: u8) -> i32 {
    let p = active_profile(caster, game);
    base_cost * p.fp_cost_pct / 100
}

/// Adjusted Force power damage (`k_sp1_generic`: Force Focus adds `+3` flat,
/// Force Potency adds `+30%` truncated).
#[allow(dead_code)]
pub fn adjusted_force_damage(base_damage: i32, caster: &CombatSheetView, game: u8) -> i32 {
    let p = active_profile(caster, game);
    base_damage * (100 + p.force_damage_pct) / 100 + p.force_damage_flat
}

/// Adjusted Force power duration in ms (Mastery adds +50%).
#[allow(dead_code)]
pub fn adjusted_force_duration_ms(base_ms: u64, caster: &CombatSheetView, game: u8) -> u64 {
    let p = active_profile(caster, game);
    base_ms * (100 + p.force_duration_pct as u64) / 100
}
