//! TSL's Forms: thin `Sheet` and `Weapon` adapters over
//! [`combat_rules::forms`].

pub use combat_rules::forms::{
    AFFINITY, ALL, ATARU, FOCUS, FORM_MASK, JUYO, MAKASHI, MASTERY, NIMAN, POTENCY, SABER_FORMS,
    SHIEN, SHII_CHO, SORESU, initiated,
};

use crate::combat::sheet::{Delivery, Sheet, Weapon};

/// Whether `sheet` has a lightsaber in its right hand.
#[inline]
pub fn saber(sheet: &Sheet) -> bool {
    matches!(
        sheet.weapons[0].map(|weapon| weapon.delivery),
        Some(Delivery::Saber(_))
    )
}

/// Whether `form` is `sheet`'s Form in force (`IsFormActive`).
#[inline]
pub fn is_active(sheet: &Sheet, form: u16) -> bool {
    combat_rules::forms::is_active_realtime(sheet.form, saber(sheet), form)
}

/// `sheet`'s Form in force, or `0` for none.
#[inline]
pub fn active(sheet: &Sheet) -> u16 {
    combat_rules::forms::active_realtime(sheet.form, saber(sheet))
}

/// What `attacker`'s Form adds to its attack on `target`.
#[inline]
pub fn to_hit(attacker: &Sheet, target: &Sheet) -> i32 {
    to_hit_with_rules(attacker, target, &rules::DEFAULTS)
}

/// [`to_hit`] reading a live [`rules::RuleBook`].
#[inline]
pub fn to_hit_with_rules(attacker: &Sheet, target: &Sheet, book: &rules::RuleBook) -> i32 {
    combat_rules::forms::to_hit_with_rules(active(attacker), saber(target), book)
}

/// What `defender`'s Form adds to its defence against an attacker that is its
/// own target (`targeted`) or another.
#[inline]
pub fn defence(defender: &Sheet, targeted: bool) -> i32 {
    defence_with_rules(defender, targeted, &rules::DEFAULTS)
}

/// [`defence`] reading a live [`rules::RuleBook`].
#[inline]
pub fn defence_with_rules(defender: &Sheet, targeted: bool, book: &rules::RuleBook) -> i32 {
    combat_rules::forms::defence_with_rules(active(defender), targeted, book)
}

/// `defender`'s sheet as it defends against one attacker (`defence`).
#[inline]
pub fn defending(defender: &Sheet, targeted: bool) -> Sheet {
    defending_with_rules(defender, targeted, &rules::DEFAULTS)
}

/// [`defending`] reading a live [`rules::RuleBook`].
#[inline]
pub fn defending_with_rules(defender: &Sheet, targeted: bool, book: &rules::RuleBook) -> Sheet {
    let mut sheet = *defender;
    let by = defence_with_rules(defender, targeted, book);
    sheet.defence = (i32::from(sheet.defence) + by).clamp(-128, 127) as i8;
    sheet
}

/// `weapon` in the hands of `sheet` as its Form changes it.
#[inline]
pub fn weapon(sheet: &Sheet, weapon: Weapon) -> Weapon {
    weapon_with_rules(sheet, weapon, &rules::DEFAULTS)
}

/// [`weapon`] reading a live [`rules::RuleBook`].
#[inline]
pub fn weapon_with_rules(sheet: &Sheet, mut weapon: Weapon, book: &rules::RuleBook) -> Weapon {
    let form = active(sheet);
    let damage = combat_rules::forms::damage_bonus_with_rules(form, book);
    if damage != 0 {
        weapon.damage_bonus = weapon.damage_bonus.saturating_add(damage);
    }
    let mult = combat_rules::forms::crit_mult_bonus_with_rules(form, book);
    if mult != 0 {
        weapon.crit_mult = weapon.crit_mult.saturating_add(mult);
    }
    weapon.crit_threat = combat_rules::forms::apply_weapon_threat_realtime_with_rules(
        form,
        weapon.crit_threat,
        book,
    );
    weapon
}

/// What `sheet`'s Form adds to a critical's confirmation roll.
#[inline]
pub fn confirm(sheet: &Sheet) -> i32 {
    confirm_with_rules(sheet, &rules::DEFAULTS)
}

/// [`confirm`] reading a live [`rules::RuleBook`].
#[inline]
pub fn confirm_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i32 {
    combat_rules::forms::confirm_with_rules(active(sheet), book)
}

/// The attacks per round `sheet`'s Form adds.
#[inline]
pub fn extra_attacks(sheet: &Sheet) -> i32 {
    extra_attacks_with_rules(sheet, &rules::DEFAULTS)
}

/// [`extra_attacks`] reading a live [`rules::RuleBook`].
#[inline]
pub fn extra_attacks_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i32 {
    combat_rules::forms::extra_attacks_with_rules(active(sheet), book)
}

/// What `sheet`'s Form adds to a lightsaber's bolt deflection.
#[inline]
pub fn deflection(sheet: &Sheet) -> i8 {
    deflection_with_rules(sheet, &rules::DEFAULTS)
}

/// [`deflection`] reading a live [`rules::RuleBook`].
#[inline]
pub fn deflection_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i8 {
    combat_rules::forms::deflection_with_rules(active(sheet), book)
}

/// A Force power's Force point requirement under `sheet`'s Form.
#[inline]
pub fn cost(sheet: &Sheet, cost: i32) -> i32 {
    cost_with_rules(sheet, cost, &rules::DEFAULTS)
}

/// [`cost`] reading a live [`rules::RuleBook`].
#[inline]
pub fn cost_with_rules(sheet: &Sheet, cost: i32, book: &rules::RuleBook) -> i32 {
    combat_rules::forms::cost_realtime_with_rules(active(sheet), cost, book)
}

/// Force point regeneration's base rate in a real fight under `sheet`'s Form.
#[inline]
pub fn fp_base(sheet: &Sheet, out_of_combat: f32, in_combat: f32) -> f32 {
    fp_base_with_rules(sheet, out_of_combat, in_combat, &rules::DEFAULTS)
}

/// [`fp_base`] reading a live [`rules::RuleBook`].
#[inline]
pub fn fp_base_with_rules(
    sheet: &Sheet,
    out_of_combat: f32,
    in_combat: f32,
    book: &rules::RuleBook,
) -> f32 {
    combat_rules::forms::fp_base_with_rules(active(sheet), out_of_combat, in_combat, book)
}

/// What `sheet`'s Form adds to the regeneration rate in or out of a fight.
#[inline]
pub fn fp_bonus(sheet: &Sheet) -> f32 {
    fp_bonus_with_rules(sheet, &rules::DEFAULTS)
}

/// [`fp_bonus`] reading a live [`rules::RuleBook`].
#[inline]
pub fn fp_bonus_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> f32 {
    combat_rules::forms::fp_bonus_with_rules(active(sheet), book)
}
