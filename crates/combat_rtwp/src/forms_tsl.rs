//! All 7 TSL Lightsaber Forms (`spells.2da` 258..=264) and 4 Force Forms
//! (`265..=268`), thin `CombatSheetView` adapters over [`combat_rules::forms`].

use combat_rules::forms as shared;
use combat_rules::rows::Game;
use mod_abi::sim_v7::{CombatSheetView, weapon_flags, weapon_flags_ext};

use crate::Rules;

pub use combat_rules::forms::{FormProfile, is_force_form, is_saber_form, profile_of};

/// `spells.2da` rows for all 7 Lightsaber Forms and 4 Force Forms.
#[allow(dead_code)]
pub mod rows {
    pub use combat_rules::forms::{
        ATARU, FORCE_AFFINITY, FORCE_CHANNEL, FORCE_MASTERY, FORCE_POTENCY, JUYO, MAKASHI, NIMAN,
        SHIEN, SHII_CHO, SORESU,
    };
}

fn has_main_saber(sheet: &CombatSheetView) -> bool {
    let w = &sheet.weapons[0];
    w.weapon_flags & weapon_flags::PRESENT != 0
        && w.weapon_flags_ext & weapon_flags_ext::LIGHTSABER != 0
}

/// The active TSL Form row on `sheet` in `game`, or `0` when inactive.
pub fn active_form(sheet: &CombatSheetView, game: u8) -> u16 {
    shared::active_classic(sheet.tsl_form, has_main_saber(sheet), Game::from_abi(game))
}

/// Active Form profile for `sheet` in `game`.
#[allow(dead_code)]
pub fn active_profile(sheet: &CombatSheetView, game: u8) -> FormProfile {
    shared::profile_of(active_form(sheet, game))
}

/// Form attack bonus against `target` (Shii-Cho `+1`, Makashi `+3` vs saber,
/// Shien `+2`, Niman `+1`).
pub fn to_hit(attacker: &CombatSheetView, target: &CombatSheetView, game: u8) -> i32 {
    shared::to_hit_with_rules(
        active_form(attacker, game),
        has_main_saber(target),
        &rules::DEFAULTS,
    )
}

/// Form defense modifier for `defender` depending on whether the attacker is
/// `defender`'s current combat target (`targeted`).
pub fn defense_mod(defender: &CombatSheetView, targeted: bool, game: u8) -> i32 {
    shared::defence_with_rules(active_form(defender, game), targeted, &rules::DEFAULTS)
}

/// Form flat weapon damage bonus (Makashi `+3`, multiplied on crit).
pub fn damage_bonus(attacker: &CombatSheetView, game: u8) -> i32 {
    i32::from(shared::damage_bonus_with_rules(
        active_form(attacker, game),
        &rules::DEFAULTS,
    ))
}

/// Form critical threat range shift (Ataru `+1`, Soresu `-1`).
pub fn threat_delta(attacker: &CombatSheetView, game: u8) -> i32 {
    shared::threat_delta_with_rules(active_form(attacker, game), &rules::DEFAULTS)
}

/// Form critical multiplier bonus (Shien `+1x`).
pub fn crit_mult_bonus(attacker: &CombatSheetView, game: u8) -> i32 {
    i32::from(shared::crit_mult_bonus_with_rules(
        active_form(attacker, game),
        &rules::DEFAULTS,
    ))
}

/// Form critical confirmation roll bonus (Juyo `+4` from `rtwp.toml`).
pub fn crit_confirm_bonus(attacker: &CombatSheetView, game: u8, rules: &Rules) -> i32 {
    let form = active_form(attacker, game);
    if form == shared::JUYO {
        rules.crit_confirm_juyo_bonus_tsl
    } else {
        shared::confirm_with_rules(form, &rules::DEFAULTS)
    }
}

/// Form blaster bolt deflection modifier (`+4` Soresu, `+2` Shien, `+1` Niman,
/// `-4` Ataru, `-5` Makashi).
pub fn deflect_bonus(defender: &CombatSheetView, game: u8) -> i32 {
    i32::from(shared::deflection_with_rules(
        active_form(defender, game),
        &rules::DEFAULTS,
    ))
}

/// Form extra main-hand attacks per round (`+1` for Juyo with lightsaber).
pub fn extra_attacks(attacker: &CombatSheetView, game: u8) -> usize {
    shared::extra_attacks_with_rules(active_form(attacker, game), &rules::DEFAULTS).max(0) as usize
}

/// Adjusted Force power save DC incorporating both caster's Force Form DC bonus
/// (Force Mastery `+2`) and target's TSL Saves-vs-Force-Powers DC inversion.
#[allow(dead_code)]
pub fn adjusted_force_dc(
    base_dc: i32,
    caster: &CombatSheetView,
    target: &CombatSheetView,
    game: u8,
) -> i32 {
    shared::adjusted_force_dc(
        base_dc,
        active_form(caster, game),
        active_form(target, game),
    )
}

/// Adjusted Force power FP cost (floor-rounded; Potency & Mastery multiply by 1.2x).
#[allow(dead_code)]
pub fn adjusted_fp_cost(base_cost: i32, caster: &CombatSheetView, game: u8) -> i32 {
    shared::cost_classic(active_form(caster, game), base_cost)
}

/// Adjusted Force power damage (`k_sp1_generic`: Force Focus adds `+3` flat,
/// Force Potency adds `+30%` truncated).
#[allow(dead_code)]
pub fn adjusted_force_damage(base_damage: i32, caster: &CombatSheetView, game: u8) -> i32 {
    shared::adjusted_force_damage(base_damage, active_form(caster, game))
}

/// Adjusted Force power duration in ms (Mastery adds +50%).
#[allow(dead_code)]
pub fn adjusted_force_duration_ms(base_ms: u64, caster: &CombatSheetView, game: u8) -> u64 {
    shared::adjusted_force_duration_ms(base_ms, active_form(caster, game))
}
