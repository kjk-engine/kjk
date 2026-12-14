//! Real-time duel standing block chance calculation.
//!
//! Shared level cap, refill wait, window, and proficiency helpers remain in
//! [`sim_world::saber::duel`].

use sim_world::combat::damage;
use sim_world::combat::forms;
use sim_world::combat::passive::Game;
use sim_world::combat::sheet::{Sheet, Weapon};

pub use sim_world::saber::duel::{
    cap, cap_with_rules, may_start_special, may_start_special_with_rules, proficient, refill_wait,
    refill_wait_with_rules, special_cost, standing_window_ms as window_ms,
    standing_window_ms_with_rules as window_ms_with_rules,
};

/// KOTOR's chance, in thousandths, that `attacker`'s swing with `weapon`
/// hits `blocker`, who blocks it with `blocker_weapon` (`damage::odds`
/// through `damage::margin`, the blocker's sheet as it defends against one
/// attacker). The chance is what a blocked swing's cost is multiplied by
/// (`exchange::blocked_cost`), so a strong attacker takes more block points
/// from a blocker than a weak one does. A blocker without the proficiency
/// feat for the weapon in their hand counts their Defense
/// `sheet::NOT_PROFICIENT` points lower, which raises the chance and so
/// costs them more.
pub fn block_chance(
    attacker: &Sheet,
    weapon: &Weapon,
    blocker: &Sheet,
    blocker_weapon: &Weapon,
    game: Game,
) -> i64 {
    block_chance_with_rules(
        attacker,
        weapon,
        blocker,
        blocker_weapon,
        game,
        &rules::DEFAULTS,
    )
}

/// [`block_chance`] reading a live [`rules::RuleBook`].
pub fn block_chance_with_rules(
    attacker: &Sheet,
    weapon: &Weapon,
    blocker: &Sheet,
    blocker_weapon: &Weapon,
    game: Game,
    book: &rules::RuleBook,
) -> i64 {
    let defending = forms::defending_with_rules(blocker, true, book);
    let (attack, mut defence) = damage::odds_with_rules(attacker, weapon, &defending, game, book);
    if !proficient(blocker, blocker_weapon) {
        defence -= book.duel.sheet.not_proficient;
    }
    damage::margin_with_rules(attack, defence, book)
}
