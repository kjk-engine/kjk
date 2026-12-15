//! Shared bolt-level and deflection capability predicates used across `sim`,
//! `launcher`, and `combat_action`. Real-time bolt and blade defence live in
//! `combat_action::sabers::defence`.

use sim_core::SimRng;

/// Effective bolt defence level after the weapon's deflect bonus (or penalty).
#[inline]
pub fn bolt_level(defence: u8, deflect: i8) -> u8 {
    bolt_level_with_rules(defence, deflect, &::rules::DEFAULTS)
}

/// [`bolt_level`] reading a live [`rules::RuleBook`].
#[inline]
pub fn bolt_level_with_rules(defence: u8, deflect: i8, book: &::rules::RuleBook) -> u8 {
    combat_rules::deflect::bolt_level_with_rules(defence, deflect, book)
}

/// Like `bolt_level`, rolling any fractional remainder with `rng`.
#[inline]
pub fn bolt_level_roll(defence: u8, deflect: i8, rng: &mut SimRng) -> u8 {
    bolt_level_roll_with_rules(defence, deflect, rng, &::rules::DEFAULTS)
}

/// [`bolt_level_roll`] reading a live [`rules::RuleBook`].
#[inline]
pub fn bolt_level_roll_with_rules(
    defence: u8,
    deflect: i8,
    rng: &mut SimRng,
    book: &::rules::RuleBook,
) -> u8 {
    combat_rules::deflect::bolt_level_roll_with_rules(defence, deflect, rng, book)
}

/// Returns whether a holder with `defence` and `deflect` can turn a bolt.
#[inline]
pub fn can_turn_bolt(defence: u8, deflect: i8) -> bool {
    can_turn_bolt_with_rules(defence, deflect, &::rules::DEFAULTS)
}

/// [`can_turn_bolt`] reading a live [`rules::RuleBook`].
#[inline]
pub fn can_turn_bolt_with_rules(defence: u8, deflect: i8, book: &::rules::RuleBook) -> bool {
    combat_rules::deflect::can_turn_bolt_with_rules(defence, deflect, book)
}

/// Shared bolt deflection capability predicates.
pub mod shots {
    use crate::combat::Fighter;
    use crate::saber::Kit;

    /// Returns true when `fighter` has a lit lightsaber in hand that is not thrown.
    #[inline]
    pub fn lit_lightsaber(kit: &Kit, fighter: &Fighter) -> bool {
        kit.blade(fighter.hand).is_some_and(|blade| blade.saber)
            && fighter.saber.on
            && fighter.saber.thrown.is_none()
    }

    /// Returns true when `fighter` can turn bolts under duel rules.
    #[inline]
    pub fn deflects(kit: &Kit, fighter: &Fighter) -> bool {
        lit_lightsaber(kit, fighter) && kit.jedi_defense >= 1
    }
}
