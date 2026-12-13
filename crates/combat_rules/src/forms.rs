//! All 7 TSL Lightsaber Forms (`spells.2da` 258..=264) and 4 Force Forms
//! (`265..=268`), shared between real-time combat (`sim`) and Classic combat
//! (`combat_rtwp`).
//!
//! Lightsaber Forms apply while wielding a lightsaber in the main hand; Force
//! Forms apply regardless of equipped weapon. Where Classic combat and
//! real-time combat differ (TSL-only gating, out-of-range row handling,
//! threat-range clamping, and FP cost rounding), both versions are kept side
//! by side with explicit names so neither mode changes behaviour.

use std::ops::RangeInclusive;

use crate::rows::Game;

pub const SHII_CHO: u16 = 258;
pub const MAKASHI: u16 = 259;
pub const SORESU: u16 = 260;
pub const ATARU: u16 = 261;
pub const SHIEN: u16 = 262;
pub const NIMAN: u16 = 263;
pub const JUYO: u16 = 264;
/// Force Focus (Force Channel in the talk table's later lines).
pub const FOCUS: u16 = 265;
pub const FORCE_CHANNEL: u16 = FOCUS;
pub const POTENCY: u16 = 266;
pub const FORCE_POTENCY: u16 = POTENCY;
pub const AFFINITY: u16 = 267;
pub const FORCE_AFFINITY: u16 = AFFINITY;
pub const MASTERY: u16 = 268;
pub const FORCE_MASTERY: u16 = MASTERY;

/// The lightsaber Forms, the Force Forms, and every Form.
pub const SABER_FORMS: RangeInclusive<u16> = SHII_CHO..=JUYO;
pub const FORCE_FORMS: RangeInclusive<u16> = FOCUS..=MASTERY;
pub const ALL: RangeInclusive<u16> = SHII_CHO..=MASTERY;

/// `spells.2da`'s `formmask` of a Form's row (`GetSpellFormMask`).
pub const FORM_MASK: u8 = 0x40;

/// Whether `row` is one of the 7 Lightsaber Forms (`258..=264`).
#[inline]
pub const fn is_saber_form(row: u16) -> bool {
    row >= SHII_CHO && row <= JUYO
}

/// Whether `row` is one of the 4 Force Forms (`265..=268`).
#[inline]
pub const fn is_force_form(row: u16) -> bool {
    row >= FOCUS && row <= MASTERY
}

/// The talk table's line telling `form` initiated as the player picks it
/// (TSL's 124098 for Shii-Cho to 124108 for Force Mastery).
#[inline]
pub const fn initiated(form: u16) -> u32 {
    124_098 + form.saturating_sub(SHII_CHO) as u32
}

/// Classic (`combat_rtwp`) active Form resolution: returns `0` outside TSL and
/// returns `0` for rows outside `258..=268`. Lightsaber Forms require a
/// main-hand lightsaber; Force Forms apply with any weapon.
#[inline]
pub const fn active_classic(form: u16, has_main_saber: bool, game: Game) -> u16 {
    if !matches!(game, Game::Tsl) {
        return 0;
    }
    if is_saber_form(form) {
        if has_main_saber { form } else { 0 }
    } else if is_force_form(form) {
        form
    } else {
        0
    }
}

/// Real-time (`sim`) `IsFormActive` check: ignores `game` and treats any
/// non-zero row outside `SABER_FORMS` as active if selected, while requiring a
/// main-hand lightsaber for `SABER_FORMS`.
#[inline]
pub const fn is_active_realtime(current_form: u16, has_main_saber: bool, form: u16) -> bool {
    current_form == form && form != 0 && (!is_saber_form(form) || has_main_saber)
}

/// Real-time (`sim`) active Form resolution (`0` for none).
#[inline]
pub const fn active_realtime(form: u16, has_main_saber: bool) -> u16 {
    if is_active_realtime(form, has_main_saber, form) {
        form
    } else {
        0
    }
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

/// Lookup table for all 11 TSL Forms (`258..=268`) using default rule values.
#[inline]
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
        SHII_CHO => FormProfile {
            attack: rules::forms::shii_cho::TO_HIT,
            defense_vs_others: rules::forms::shii_cho::DEFENCE_OTHERS,
            ..base
        },
        MAKASHI => FormProfile {
            attack_vs_saber: rules::forms::makashi::TO_HIT_SABER,
            damage: rules::forms::makashi::DAMAGE as i32,
            deflect: rules::forms::makashi::DEFLECTION as i32,
            saves_vs_fp: 2,
            ..base
        },
        SORESU => FormProfile {
            defense_vs_target: rules::forms::soresu::DEFENCE_TARGET,
            threat_delta: -(rules::forms::soresu::THREAT as i32),
            deflect: rules::forms::soresu::DEFLECTION as i32,
            ..base
        },
        ATARU => FormProfile {
            defense_vs_target: rules::forms::ataru::DEFENCE_TARGET,
            defense_vs_others: rules::forms::ataru::DEFENCE_OTHERS,
            threat_delta: rules::forms::ataru::THREAT as i32,
            deflect: rules::forms::ataru::DEFLECTION as i32,
            ..base
        },
        SHIEN => FormProfile {
            attack: rules::forms::shien::TO_HIT,
            defense_vs_target: rules::forms::shien::DEFENCE_TARGET,
            crit_mult: rules::forms::shien::CRIT_MULT as i32,
            deflect: rules::forms::shien::DEFLECTION as i32,
            ..base
        },
        NIMAN => FormProfile {
            attack: rules::forms::niman::TO_HIT,
            defense_vs_target: rules::forms::niman::DEFENCE,
            defense_vs_others: rules::forms::niman::DEFENCE,
            deflect: rules::forms::niman::DEFLECTION as i32,
            saves_vs_fp: 1,
            combat_fp_regen_pct: 30,
            ..base
        },
        JUYO => FormProfile {
            defense_vs_target: rules::forms::juyo::DEFENCE_TARGET,
            defense_vs_others: rules::forms::juyo::DEFENCE_OTHERS,
            crit_confirm: rules::forms::juyo::CONFIRM,
            extra_attacks: rules::forms::juyo::EXTRA_ATTACKS as usize,
            saves_vs_fp: -4,
            ..base
        },
        FOCUS => FormProfile {
            force_damage_flat: 3,
            saves_vs_fp: 2,
            fp_regen_bonus_tenths: 5,
            ..base
        },
        POTENCY => FormProfile {
            force_damage_pct: 30,
            fp_cost_pct: 120,
            ..base
        },
        AFFINITY => FormProfile {
            combat_fp_regen_pct: 60,
            ..base
        },
        MASTERY => FormProfile {
            force_duration_pct: 50,
            own_force_dc: 2,
            saves_vs_fp: -4,
            fp_cost_pct: 120,
            ..base
        },
        _ => base,
    }
}

/// Form attack bonus against a target (Shii-Cho `+1`, Makashi `+3` vs saber,
/// Shien `+2`, Niman `+1`).
#[inline]
pub fn to_hit_with_rules(active_form: u16, target_has_saber: bool, book: &rules::RuleBook) -> i32 {
    match active_form {
        SHII_CHO => book.forms.shii_cho.to_hit,
        NIMAN => book.forms.niman.to_hit,
        MAKASHI if target_has_saber => book.forms.makashi.to_hit_saber,
        SHIEN => book.forms.shien.to_hit,
        _ => 0,
    }
}

/// Form defense modifier depending on whether the attacker is the defender's
/// current combat target (`targeted`).
#[inline]
pub fn defence_with_rules(active_form: u16, targeted: bool, book: &rules::RuleBook) -> i32 {
    match (active_form, targeted) {
        (SHII_CHO, false) => book.forms.shii_cho.defence_others,
        (SORESU, true) => book.forms.soresu.defence_target,
        (ATARU, true) => book.forms.ataru.defence_target,
        (ATARU, false) => book.forms.ataru.defence_others,
        (SHIEN, true) => book.forms.shien.defence_target,
        (NIMAN, _) => book.forms.niman.defence,
        (JUYO, true) => book.forms.juyo.defence_target,
        (JUYO, false) => book.forms.juyo.defence_others,
        _ => 0,
    }
}

/// Form flat weapon damage bonus (Makashi `+3`).
#[inline]
pub fn damage_bonus_with_rules(active_form: u16, book: &rules::RuleBook) -> i8 {
    if active_form == MAKASHI {
        book.forms.makashi.damage
    } else {
        0
    }
}

/// Form critical multiplier bonus (Shien `+1x`).
#[inline]
pub fn crit_mult_bonus_with_rules(active_form: u16, book: &rules::RuleBook) -> u8 {
    if active_form == SHIEN {
        book.forms.shien.crit_mult
    } else {
        0
    }
}

/// Form critical threat range delta (Ataru `+1`, Soresu `-1`).
#[inline]
pub fn threat_delta_with_rules(active_form: u16, book: &rules::RuleBook) -> i32 {
    match active_form {
        SORESU => -i32::from(book.forms.soresu.threat),
        ATARU => i32::from(book.forms.ataru.threat),
        _ => 0,
    }
}

/// Real-time (`sim`) weapon critical threat adjustment: shrinks for Soresu
/// (floor `1`) and widens for Ataru (ceiling `20`).
#[inline]
pub fn apply_weapon_threat_realtime_with_rules(
    active_form: u16,
    crit_threat: u8,
    book: &rules::RuleBook,
) -> u8 {
    match active_form {
        SORESU if crit_threat > 1 => crit_threat.saturating_sub(book.forms.soresu.threat).max(1),
        ATARU if crit_threat < 20 => crit_threat.saturating_add(book.forms.ataru.threat).min(20),
        _ => crit_threat,
    }
}

/// Form critical confirmation roll bonus (Juyo `+4`).
#[inline]
pub fn confirm_with_rules(active_form: u16, book: &rules::RuleBook) -> i32 {
    if active_form == JUYO {
        book.forms.juyo.confirm
    } else {
        0
    }
}

/// Form extra main-hand attacks per round (Juyo `+1`).
#[inline]
pub fn extra_attacks_with_rules(active_form: u16, book: &rules::RuleBook) -> i32 {
    if active_form == JUYO {
        book.forms.juyo.extra_attacks
    } else {
        0
    }
}

/// Form blaster bolt deflection modifier (`+4` Soresu, `+2` Shien, `+1` Niman,
/// `-4` Ataru, `-5` Makashi).
#[inline]
pub fn deflection_with_rules(active_form: u16, book: &rules::RuleBook) -> i8 {
    match active_form {
        MAKASHI => book.forms.makashi.deflection,
        SORESU => book.forms.soresu.deflection,
        ATARU => book.forms.ataru.deflection,
        SHIEN => book.forms.shien.deflection,
        NIMAN => book.forms.niman.deflection,
        _ => 0,
    }
}

/// Real-time (`sim`) Force power FP cost under `active_form`: float multiply
/// by `book.forms.costs.multiplier` (`1.2f32`) truncated to `i32`.
#[inline]
pub fn cost_realtime_with_rules(active_form: u16, cost: i32, book: &rules::RuleBook) -> i32 {
    match active_form {
        POTENCY | MASTERY => (cost as f32 * book.forms.costs.multiplier) as i32,
        _ => cost,
    }
}

/// Classic (`combat_rtwp`) Force power FP cost under `active_form`: integer
/// percent `cost * fp_cost_pct / 100` (`120` for Potency and Mastery).
#[inline]
pub const fn cost_classic(active_form: u16, cost: i32) -> i32 {
    cost * profile_of(active_form).fp_cost_pct / 100
}

/// Force point regeneration base rate in combat under `active_form`.
#[inline]
pub fn fp_base_with_rules(
    active_form: u16,
    out_of_combat: f32,
    in_combat: f32,
    book: &rules::RuleBook,
) -> f32 {
    match active_form {
        NIMAN => out_of_combat * book.forms.niman.fp_base,
        AFFINITY => out_of_combat * book.forms.affinity.fp_base,
        _ => in_combat,
    }
}

/// Flat Force point regeneration bonus under `active_form` (Force Focus `+0.5`).
#[inline]
pub fn fp_bonus_with_rules(active_form: u16, book: &rules::RuleBook) -> f32 {
    if active_form == FOCUS {
        book.forms.focus.fp_bonus
    } else {
        0.0
    }
}

/// Adjusted Force power save DC incorporating caster's Force Form DC bonus
/// (Force Mastery `+2`) and target's TSL Saves-vs-Force-Powers DC inversion.
#[inline]
pub const fn adjusted_force_dc(base_dc: i32, caster_form: u16, target_form: u16) -> i32 {
    let caster_p = profile_of(caster_form);
    let target_p = profile_of(target_form);
    base_dc + caster_p.own_force_dc - target_p.saves_vs_fp
}

/// Adjusted Force power damage (`k_sp1_generic`: Force Focus `+3` flat, Force
/// Potency `+30%` truncated).
#[inline]
pub const fn adjusted_force_damage(base_damage: i32, caster_form: u16) -> i32 {
    let p = profile_of(caster_form);
    base_damage * (100 + p.force_damage_pct) / 100 + p.force_damage_flat
}

/// Adjusted Force power duration in ms (Force Mastery `+50%`).
#[inline]
pub const fn adjusted_force_duration_ms(base_ms: u64, caster_form: u16) -> u64 {
    let p = profile_of(caster_form);
    base_ms * (100 + p.force_duration_pct as u64) / 100
}
