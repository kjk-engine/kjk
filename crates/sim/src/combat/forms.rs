//! TSL's Forms (`context/artifacts/i35/combat-force.md` section 3, from its
//! executable): the lightsaber Forms and the Force Forms a Jedi fights in.
//! A Form is a `spells.2da` row (258 to 268, `formmask` 0x40): known as any
//! power is known (`Sheet::powers`), in use as the sheet's `form`
//! (`CurrentForm`), chosen from the HUD's stance column with no action and
//! no cost (`Action::Form`), set by scripts (`SetCurrentForm`) and granted at
//! a Jedi's levels 11 to 14 (`levels::granted_forms`) and by the Masters
//! (`GrantSpell`).
//!
//! A lightsaber Form counts only while a lightsaber is in the right hand
//! (`saber`, the executable's `IsWieldingLightsaber`); a Force Form always.
//! What each does where our fight has the counterpart of the executable's
//! rule: to hit (`to_hit`), defence against the attacker that is its own
//! target or another (`defence`), the weapon's damage, critical multiplier
//! and threat range (`weapon`), the critical's confirmation (`confirm`), an
//! extra attack a round (`extra_attacks`, as Speed's), bolt deflection
//! (`deflection`), Force point regeneration (`fp_base`, `fp_bonus`) and
//! the powers' cost (`cost`), by the numbers of the book's chapter `forms`.
//! The Force powers' damage, duration and saves under a Form are the
//! powers' own impact script's (`k_sp1_generic` asks `IsFormActive`).

use crate::combat::sheet::{Delivery, Sheet, Weapon};

pub const SHII_CHO: u16 = 258;
pub const MAKASHI: u16 = 259;
pub const SORESU: u16 = 260;
pub const ATARU: u16 = 261;
pub const SHIEN: u16 = 262;
pub const NIMAN: u16 = 263;
pub const JUYO: u16 = 264;
/// Force Focus (Force Channel in the talk table's later lines).
pub const FOCUS: u16 = 265;
pub const POTENCY: u16 = 266;
pub const AFFINITY: u16 = 267;
pub const MASTERY: u16 = 268;

/// The lightsaber Forms, and every Form.
pub const SABER_FORMS: std::ops::RangeInclusive<u16> = SHII_CHO..=JUYO;
pub const ALL: std::ops::RangeInclusive<u16> = SHII_CHO..=MASTERY;

/// `spells.2da`'s `formmask` of a Form's row (`GetSpellFormMask`).
pub const FORM_MASK: u8 = 0x40;

/// The talk table's line telling `form` initiated as the player picks it
/// (TSL's 124098 for Shii-Cho to 124108 for Force Mastery, "{Shii-Cho}
/// Determination Initiated" and what it is for).
pub fn initiated(form: u16) -> u32 {
    124_098 + u32::from(form.saturating_sub(SHII_CHO))
}

/// Whether `sheet` holds a lightsaber in its right hand.
pub fn saber(sheet: &Sheet) -> bool {
    matches!(
        sheet.weapons[0].map(|weapon| weapon.delivery),
        Some(Delivery::Saber(_))
    )
}

/// Whether `form` is `sheet`'s in force (`IsFormActive`): its Form in use,
/// a lightsaber Form only with a lightsaber in the right hand.
pub fn is_active(sheet: &Sheet, form: u16) -> bool {
    sheet.form == form && form != 0 && (!SABER_FORMS.contains(&form) || saber(sheet))
}

/// `sheet`'s Form in force, 0 for none.
pub fn active(sheet: &Sheet) -> u16 {
    if is_active(sheet, sheet.form) {
        sheet.form
    } else {
        0
    }
}

/// What `attacker`'s Form adds to its attack on `target`: Shii-Cho's,
/// Makashi's against a lightsaber, Shien's, Niman's.
pub fn to_hit(attacker: &Sheet, target: &Sheet) -> i32 {
    to_hit_with_rules(attacker, target, &rules::DEFAULTS)
}

/// [`to_hit`] reading a live [`rules::RuleBook`].
pub fn to_hit_with_rules(attacker: &Sheet, target: &Sheet, book: &rules::RuleBook) -> i32 {
    match active(attacker) {
        SHII_CHO => book.forms.shii_cho.to_hit,
        NIMAN => book.forms.niman.to_hit,
        MAKASHI if saber(target) => book.forms.makashi.to_hit_saber,
        SHIEN => book.forms.shien.to_hit,
        _ => 0,
    }
}

/// What `defender`'s Form adds to its defence against an attacker that is
/// its own target (`targeted`) or another: Shii-Cho's against others,
/// Soresu's against its target, Ataru's against its target and against
/// others, Shien's against its target, Niman's against anyone, Juyo's
/// against its target and against others.
pub fn defence(defender: &Sheet, targeted: bool) -> i32 {
    defence_with_rules(defender, targeted, &rules::DEFAULTS)
}

/// [`defence`] reading a live [`rules::RuleBook`].
pub fn defence_with_rules(defender: &Sheet, targeted: bool, book: &rules::RuleBook) -> i32 {
    match (active(defender), targeted) {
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

/// `defender`'s sheet as it defends against one attacker (`defence`).
pub fn defending(defender: &Sheet, targeted: bool) -> Sheet {
    defending_with_rules(defender, targeted, &rules::DEFAULTS)
}

/// [`defending`] reading a live [`rules::RuleBook`].
pub fn defending_with_rules(defender: &Sheet, targeted: bool, book: &rules::RuleBook) -> Sheet {
    let mut sheet = *defender;
    let by = defence_with_rules(defender, targeted, book);
    sheet.defence = (i32::from(sheet.defence) + by).clamp(-128, 127) as i8;
    sheet
}

/// `weapon` in the hands of `sheet` as its Form changes it: Makashi's
/// damage, Shien's critical multiplier, Soresu's threat range narrower and
/// Ataru's wider (never past a natural 20 alone, nor every roll).
pub fn weapon(sheet: &Sheet, weapon: Weapon) -> Weapon {
    weapon_with_rules(sheet, weapon, &rules::DEFAULTS)
}

/// [`weapon`] reading a live [`rules::RuleBook`].
pub fn weapon_with_rules(sheet: &Sheet, mut weapon: Weapon, book: &rules::RuleBook) -> Weapon {
    match active(sheet) {
        MAKASHI => {
            weapon.damage_bonus = weapon
                .damage_bonus
                .saturating_add(book.forms.makashi.damage)
        }
        SHIEN => weapon.crit_mult = weapon.crit_mult.saturating_add(book.forms.shien.crit_mult),
        SORESU if weapon.crit_threat > 1 => {
            weapon.crit_threat = weapon
                .crit_threat
                .saturating_sub(book.forms.soresu.threat)
                .max(1);
        }
        ATARU if weapon.crit_threat < 20 => {
            weapon.crit_threat = weapon
                .crit_threat
                .saturating_add(book.forms.ataru.threat)
                .min(20);
        }
        _ => {}
    }
    weapon
}

/// What `sheet`'s Form adds to a critical's confirmation roll: Juyo's.
pub fn confirm(sheet: &Sheet) -> i32 {
    confirm_with_rules(sheet, &rules::DEFAULTS)
}

/// [`confirm`] reading a live [`rules::RuleBook`].
pub fn confirm_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i32 {
    if active(sheet) == JUYO {
        book.forms.juyo.confirm
    } else {
        0
    }
}

/// The attacks a round `sheet`'s Form adds: Juyo's (on-hand).
pub fn extra_attacks(sheet: &Sheet) -> i32 {
    extra_attacks_with_rules(sheet, &rules::DEFAULTS)
}

/// [`extra_attacks`] reading a live [`rules::RuleBook`].
pub fn extra_attacks_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i32 {
    if active(sheet) == JUYO {
        book.forms.juyo.extra_attacks
    } else {
        0
    }
}

/// What `sheet`'s Form adds to a lightsaber's bolt deflection: Makashi's,
/// Soresu's, Ataru's, Shien's, Niman's.
pub fn deflection(sheet: &Sheet) -> i8 {
    deflection_with_rules(sheet, &rules::DEFAULTS)
}

/// [`deflection`] reading a live [`rules::RuleBook`].
pub fn deflection_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i8 {
    match active(sheet) {
        MAKASHI => book.forms.makashi.deflection,
        SORESU => book.forms.soresu.deflection,
        ATARU => book.forms.ataru.deflection,
        SHIEN => book.forms.shien.deflection,
        NIMAN => book.forms.niman.deflection,
        _ => 0,
    }
}

/// A Force power's cost under `sheet`'s Form (whole FP): Force Potency and
/// Force Mastery multiply it (`rules::forms::costs::MULTIPLIER`), rounded
/// down.
pub fn cost(sheet: &Sheet, cost: i32) -> i32 {
    cost_with_rules(sheet, cost, &rules::DEFAULTS)
}

/// [`cost`] reading a live [`rules::RuleBook`].
pub fn cost_with_rules(sheet: &Sheet, cost: i32, book: &rules::RuleBook) -> i32 {
    match active(sheet) {
        POTENCY | MASTERY => (cost as f32 * book.forms.costs.multiplier) as i32,
        _ => cost,
    }
}

/// Force point regeneration's base rate in a real fight under `sheet`'s
/// Form, from `regeneration.2da`'s out-of-combat and in-combat bases: Niman
/// and Force Affinity a share of the out-of-combat base, else the in-combat
/// base.
pub fn fp_base(sheet: &Sheet, out_of_combat: f32, in_combat: f32) -> f32 {
    fp_base_with_rules(sheet, out_of_combat, in_combat, &rules::DEFAULTS)
}

/// [`fp_base`] reading a live [`rules::RuleBook`].
pub fn fp_base_with_rules(
    sheet: &Sheet,
    out_of_combat: f32,
    in_combat: f32,
    book: &rules::RuleBook,
) -> f32 {
    match active(sheet) {
        NIMAN => out_of_combat * book.forms.niman.fp_base,
        AFFINITY => out_of_combat * book.forms.affinity.fp_base,
        _ => in_combat,
    }
}

/// What `sheet`'s Form adds to the regeneration rate in or out of a
/// fight: Force Focus's.
pub fn fp_bonus(sheet: &Sheet) -> f32 {
    fp_bonus_with_rules(sheet, &rules::DEFAULTS)
}

/// [`fp_bonus`] reading a live [`rules::RuleBook`].
pub fn fp_bonus_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> f32 {
    if active(sheet) == FOCUS {
        book.forms.focus.fp_bonus
    } else {
        0.0
    }
}
