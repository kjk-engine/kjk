//! Passive feats (`feat.2da`): what a feat a character simply has does,
//! where its rule applies, by the rows K1 and TSL share. A line's tiers
//! replace each other and each needs the one before (`prereqfeat`), so how
//! many of a line's rows a sheet holds is its tier.
//!
//! Shared feat calculations live in [`combat_rules::combat_feats`] and
//! [`combat_rules::deflect`]; this module adapts `Sheet` and `Weapon`.

use combat_rules::combat_feats;
pub use combat_rules::rows::{Game, best_tier};

use crate::combat::sheet::{Delivery, Feats, Sheet, Weapon, build, feats};

/// The talk tables' (K1's and TSL's) "You do not have the proficiencies
/// required to equip that item.": an equip `may_equip` refuses.
pub const NOT_PROFICIENT: u32 = 1475;

/// Targeting I to VIII: their bonus to hit with a ranged weapon
/// (`rules::feats::targeting::ATTACK`).
pub fn targeting(feats: &Feats, weapon: &Weapon) -> i32 {
    targeting_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`targeting`] reading a live [`rules::RuleBook`].
pub fn targeting_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> i32 {
    combat_feats::targeting_with_rules(feats, weapon.delivery.ranged(), book)
}

/// Whether `feats` allows Stealth Mode without a stealth field generator in
/// `game`: KOTOR 1's Force Camouflage (`97`) or KOTOR 2's Personal Cloaking
/// Shield (`201`, since `97` is a cut row in KOTOR 2).
pub fn stealth_without_unit(feats: &Feats, game: Game) -> bool {
    combat_feats::stealth_without_unit(feats, game)
}

/// Whether Dexterity applies instead of Strength when hitting with `weapon`
/// in `game`: in KOTOR 1 lightsabers always use Dexterity when higher; in
/// KOTOR 2 they require Finesse: Lightsabers. Finesse: Melee Weapons applies
/// to other melee weapons (not unarmed) in both games.
pub fn finesse(feats: &Feats, weapon: &Weapon, game: Game) -> bool {
    combat_feats::finesse_realtime(feats, weapon.delivery, game)
}

/// Precise Shot I to V: their bonus to a ranged weapon's damage
/// (`rules::feats::precise_shot::DAMAGE`).
pub fn precise_shot(feats: &Feats, weapon: &Weapon) -> i64 {
    precise_shot_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`precise_shot`] reading a live [`rules::RuleBook`].
pub fn precise_shot_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> i64 {
    combat_feats::precise_shot_damage_with_rules(feats, weapon.delivery.ranged(), book)
}

/// Precise Shot I to V: the points their holder's bolts from `weapon` (a
/// ranged weapon) take off the deflection bonus of whoever tries to turn
/// them (`rules::feats::precise_shot::DEFLECT_PENALTY`).
pub fn deflect_penalty(feats: &Feats, weapon: &Weapon) -> i8 {
    deflect_penalty_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`deflect_penalty`] reading a live [`rules::RuleBook`].
pub fn deflect_penalty_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> i8 {
    combat_rules::deflect::precise_shot_penalty_with_rules(feats, weapon.delivery.ranged(), book)
}

/// `deflect` (a weapon's deflection bonus) with `penalty` taken off
/// (`deflect_penalty`), within the bonus's range.
pub fn deflect_after(deflect: i8, penalty: i8) -> i8 {
    combat_rules::deflect::deflect_after(deflect, penalty)
}

/// Close Combat and Improved Close Combat: their bonus to hit with a
/// ranged weapon at a target `distance_m` away, within short range
/// (`rules::feats::close_combat`).
pub fn close_combat(feats: &Feats, weapon: &Weapon, distance_m: f32) -> i32 {
    close_combat_with_rules(feats, weapon, distance_m, &rules::DEFAULTS)
}

/// [`close_combat`] reading a live [`rules::RuleBook`].
pub fn close_combat_with_rules(
    feats: &Feats,
    weapon: &Weapon,
    distance_m: f32,
    book: &rules::RuleBook,
) -> i32 {
    combat_feats::close_combat_realtime_with_rules(
        feats,
        weapon.delivery.ranged(),
        distance_m,
        book,
    )
}

/// Dual Strike, Improved and Master: their bonus to hit a target that
/// another of the attacker's side attacks (`rules::feats::dual_strike`).
pub fn dual_strike(feats: &Feats) -> i32 {
    dual_strike_with_rules(feats, &rules::DEFAULTS)
}

/// [`dual_strike`] reading a live [`rules::RuleBook`].
pub fn dual_strike_with_rules(feats: &Feats, book: &rules::RuleBook) -> i32 {
    combat_feats::dual_strike_with_rules(feats, book)
}

/// Unarmed Specialist I to VIII: the dice of
/// `rules::feats::unarmed_specialist::DIE` they add to an unarmed attack.
pub fn unarmed_dice(feats: &Feats, weapon: &Weapon) -> u8 {
    unarmed_dice_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`unarmed_dice`] reading a live [`rules::RuleBook`].
pub fn unarmed_dice_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> u8 {
    combat_feats::unarmed_dice_with_rules(feats, weapon.delivery == Delivery::Unarmed, book)
}

/// Whether Evasion spares `feats`' holder the half a successful Reflex
/// save leaves of a blast.
pub fn evades(feats: &Feats) -> bool {
    combat_feats::evades(feats)
}

/// Conditioning, Improved, Master: +1, +2, +3 to every save.
pub fn save_bonus(feats: &Feats) -> i32 {
    combat_feats::save_bonus(feats)
}

/// Uncanny Dodge 1 and 2: `rules::feats::saves::UNCANNY_DODGE` a tier to
/// saves against grenades.
pub fn grenade_save_bonus(feats: &Feats) -> i32 {
    grenade_save_bonus_with_rules(feats, &rules::DEFAULTS)
}

/// [`grenade_save_bonus`] reading a live [`rules::RuleBook`].
pub fn grenade_save_bonus_with_rules(feats: &Feats, book: &rules::RuleBook) -> i32 {
    combat_feats::grenade_save_bonus_with_rules(feats, book)
}

/// What feats add to `skill` (`skills` row): each line's tier by its own
/// step (`feats::SKILL_LINES`) and Skill Focus's
/// `rules::feats::skills::SKILL_FOCUS`.
pub fn skill_bonus(feats: &Feats, skill: usize) -> i32 {
    skill_bonus_with_rules(feats, skill, &rules::DEFAULTS)
}

/// [`skill_bonus`] reading a live [`rules::RuleBook`].
pub fn skill_bonus_with_rules(feats: &Feats, skill: usize, book: &rules::RuleBook) -> i32 {
    combat_feats::skill_bonus_with_rules(feats, skill, book)
}

/// Dueling, Improved, Master: +1, +2, +3 to hit and to defence with one
/// one-handed blade or pistol in the right hand and nothing in the left (never
/// a stun baton), and in KOTOR 2 (`flags::TSL`) when fighting unarmed
/// (`[None, None]`).
pub fn dueling(sheet: &Sheet) -> i32 {
    let tsl = sheet.flags & crate::combat::sheet::flags::TSL != 0;
    let eligible = match sheet.weapons {
        [Some(weapon), None] => {
            weapon.build & build::ONE_HANDED != 0 && weapon.delivery != Delivery::Baton
        }
        [None, None] => tsl,
        _ => false,
    };
    combat_feats::dueling_bonus(best_tier(&sheet.feats, &feats::DUELING) as u8, eligible)
}

/// To hit with the weapon in `hand` (0 right, 1 left; an empty hand
/// fights with the right's) for how the hands are filled.
pub fn hand_attack(sheet: &Sheet, hand: u8) -> i32 {
    hand_attack_with_rules(sheet, hand, &rules::DEFAULTS)
}

/// [`hand_attack`] reading a live [`rules::RuleBook`].
pub fn hand_attack_with_rules(sheet: &Sheet, hand: u8, book: &rules::RuleBook) -> i32 {
    let off = match sheet.weapons {
        [Some(_), Some(off)] => off,
        [Some(main), None] if main.build & build::DOUBLE != 0 => main,
        _ => return dueling(sheet),
    };
    let balanced = off.build & (build::SMALL | build::DOUBLE) != 0;
    combat_feats::two_weapon_mod_realtime_with_rules(
        &sheet.feats,
        balanced,
        sheet.pistol_pair(),
        hand,
        book,
    )
}

/// Whether one with `feats` may equip an item needing `needs`
/// (`baseitems.2da` `reqfeat0` to `reqfeat4`): every one held, a
/// proficiency also by Proficiency All.
pub fn may_equip(feats: &Feats, needs: &[u16]) -> bool {
    combat_feats::may_equip(feats, needs)
}

/// HP every level gives beside its hit die and CON: Toughness's and
/// Master Toughness's 1 each, Wookiee Toughness's by its tier (`WOOKIEE_HP`).
pub fn hp_per_level(feats: &Feats) -> i32 {
    hp_per_level_with_rules(feats, &rules::DEFAULTS)
}

/// [`hp_per_level`] reading a live [`rules::RuleBook`].
pub fn hp_per_level_with_rules(feats: &Feats, book: &rules::RuleBook) -> i32 {
    combat_feats::hp_per_level_with_rules(feats, book)
}

/// What learning `feat` gives a sheet once, for `levels` levels gained
/// before it: Toughness and Master Toughness their HP for each
/// (retroactive), Force Sensitive its Force points.
pub fn learn(sheet: &mut Sheet, feat: u16, levels: u8) {
    learn_with_rules(sheet, feat, levels, &rules::DEFAULTS)
}

/// [`learn`] reading a live [`rules::RuleBook`].
pub fn learn_with_rules(sheet: &mut Sheet, feat: u16, levels: u8, book: &rules::RuleBook) {
    if feats::TOUGHNESS.contains(&feat) {
        sheet.max_hp = sheet.max_hp.saturating_add(u16::from(levels));
    } else if feat == feats::FORCE_SENSITIVE {
        sheet.max_fp = sheet
            .max_fp
            .saturating_add(book.feats.force_sensitive.points);
    }
}

/// What `learn` gave a sheet of `levels` levels, taken back, for a tool
/// that takes a feat away outside play (the save editor; KOTOR never
/// does).
pub fn unlearn(sheet: &mut Sheet, feat: u16, levels: u8) {
    unlearn_with_rules(sheet, feat, levels, &rules::DEFAULTS)
}

/// [`unlearn`] reading a live [`rules::RuleBook`].
pub fn unlearn_with_rules(sheet: &mut Sheet, feat: u16, levels: u8, book: &rules::RuleBook) {
    if feats::TOUGHNESS.contains(&feat) {
        sheet.max_hp = sheet.max_hp.saturating_sub(u16::from(levels));
    } else if feat == feats::FORCE_SENSITIVE {
        sheet.max_fp = sheet
            .max_fp
            .saturating_sub(book.feats.force_sensitive.points);
    }
}

/// Ignore Pain I to III (`feats::IGNORE_PAIN`) and Inner Strength I to III
/// (`feats::INNER_STRENGTH`): the higher percentage reduction across both
/// lines (`rules::feats::damage_reduction::PERCENT`), 0 when neither is held.
pub fn damage_reduction_percent(feats: &Feats) -> i64 {
    damage_reduction_percent_with_rules(feats, &rules::DEFAULTS)
}

/// [`damage_reduction_percent`] reading a live [`rules::RuleBook`].
pub fn damage_reduction_percent_with_rules(feats: &Feats, book: &rules::RuleBook) -> i64 {
    combat_feats::damage_reduction_percent_with_rules(feats, book)
}

/// Increase Combat Damage I to III (all weapon attacks) and Increase Melee
/// Damage I to III (melee, lightsaber, stun baton, and unarmed attacks):
/// flat points added to the hit's weapon damage roll (`damage::weapon_roll`).
pub fn increase_damage(feats: &Feats, weapon: &Weapon) -> i64 {
    increase_damage_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`increase_damage`] reading a live [`rules::RuleBook`].
pub fn increase_damage_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> i64 {
    combat_feats::increase_damage_with_rules(feats, weapon.delivery.ranged(), book)
}

/// Superior Weapon Focus: Lightsaber I to III: +1, +2, +3 to hit with a
/// lightsaber (`rules::feats::superior_focus::ATTACK`), by highest rank held.
pub fn superior_weapon_focus(feats: &Feats, weapon: &Weapon) -> i32 {
    superior_weapon_focus_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`superior_weapon_focus`] reading a live [`rules::RuleBook`].
pub fn superior_weapon_focus_with_rules(
    feats: &Feats,
    weapon: &Weapon,
    book: &rules::RuleBook,
) -> i32 {
    combat_feats::superior_weapon_focus_with_rules(
        feats,
        matches!(weapon.delivery, Delivery::Saber(_)),
        book,
    )
}

/// Jedi Weapon Master Deflect (`feats::DEFLECT`): +1 deflection bonus at
/// Weapon Master level 1, and +1 more every `LEVELS_PER_STEP` levels after.
pub fn deflect_bonus(sheet: &Sheet) -> i8 {
    deflect_bonus_with_rules(sheet, &rules::DEFAULTS)
}

/// [`deflect_bonus`] reading a live [`rules::RuleBook`].
pub fn deflect_bonus_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i8 {
    combat_rules::deflect::weapon_master_deflect_realtime_with_rules(
        sheet.feats.has(feats::DEFLECT),
        sheet.weapon_master_level,
        book,
    )
}

/// Whole points of a KOTOR attack's `points` of damage type `row` its
/// target's feats take off.
pub fn toughness(feats: &Feats, game: Game, row: Option<usize>, points: i64) -> i64 {
    toughness_with_rules(feats, game, row, points, &rules::DEFAULTS)
}

/// [`toughness`] reading a live [`rules::RuleBook`].
pub fn toughness_with_rules(
    feats: &Feats,
    game: Game,
    _row: Option<usize>,
    points: i64,
    book: &rules::RuleBook,
) -> i64 {
    combat_feats::toughness_realtime_with_rules(feats, game, points, book)
}

/// Echani Strike I to III: extra dice of `rules::feats::echani_strike::DIE`
/// added to an unarmed attack (`by_tier`), stacking with Unarmed Specialist.
pub fn echani_strike_dice(feats: &Feats, weapon: &Weapon) -> u8 {
    echani_strike_dice_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`echani_strike_dice`] reading a live [`rules::RuleBook`].
pub fn echani_strike_dice_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> u8 {
    combat_feats::echani_strike_dice_with_rules(feats, weapon.delivery == Delivery::Unarmed, book)
}

/// Echani Strike I to III: percentage chance to attempt knockdown on an unarmed
/// attack.
pub fn echani_strike_knockdown(feats: &Feats, weapon: &Weapon) -> u8 {
    echani_strike_knockdown_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`echani_strike_knockdown`] reading a live [`rules::RuleBook`].
pub fn echani_strike_knockdown_with_rules(
    feats: &Feats,
    weapon: &Weapon,
    book: &rules::RuleBook,
) -> u8 {
    combat_feats::echani_strike_knockdown_with_rules(
        feats,
        weapon.delivery == Delivery::Unarmed,
        book,
    )
}

/// Repulsor, Electrical and Gravitonic Strike: extra dice of
/// `rules::feats::repulsor_strike::DIE` of electrical damage on an unarmed
/// attack.
pub fn repulsor_strike_dice(feats: &Feats, weapon: &Weapon) -> u8 {
    repulsor_strike_dice_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`repulsor_strike_dice`] reading a live [`rules::RuleBook`].
pub fn repulsor_strike_dice_with_rules(
    feats: &Feats,
    weapon: &Weapon,
    book: &rules::RuleBook,
) -> u8 {
    combat_feats::repulsor_strike_dice_with_rules(feats, weapon.delivery == Delivery::Unarmed, book)
}

/// Repulsor, Electrical and Gravitonic Strike: percentage chance to attempt
/// Slow on an unarmed attack.
pub fn repulsor_strike_slow(feats: &Feats, weapon: &Weapon) -> u8 {
    repulsor_strike_slow_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`repulsor_strike_slow`] reading a live [`rules::RuleBook`].
pub fn repulsor_strike_slow_with_rules(
    feats: &Feats,
    weapon: &Weapon,
    book: &rules::RuleBook,
) -> u8 {
    combat_feats::repulsor_strike_slow_with_rules(feats, weapon.delivery == Delivery::Unarmed, book)
}

/// Assassin Protocols I to III: divisor of the target's remaining vitality on
/// a critical hit (`4`, `3` or `2`).
pub fn assassin_protocol_divisor(feats: &Feats) -> Option<i32> {
    assassin_protocol_divisor_with_rules(feats, &rules::DEFAULTS)
}

/// [`assassin_protocol_divisor`] reading a live [`rules::RuleBook`].
pub fn assassin_protocol_divisor_with_rules(feats: &Feats, book: &rules::RuleBook) -> Option<i32> {
    combat_feats::assassin_protocol_divisor_with_rules(feats, book)
}
