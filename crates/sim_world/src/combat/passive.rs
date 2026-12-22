//! Passive feats (`feat.2da`): adapters from `Sheet` and `Weapon` to
//! [`combat_rules::combat_feats`] and [`combat_rules::deflect`].

use combat_rules::combat_feats;
pub use combat_rules::rows::{Game, best_tier};

use crate::combat::sheet::{Delivery, Feats, Powers, Sheet, Weapon, build, feats, flags, skills};

/// The talk tables' (K1's and TSL's) "You do not have the proficiencies
/// required to equip that item.".
pub const NOT_PROFICIENT: u32 = 1475;

#[inline]
pub fn targeting(feats: &Feats, weapon: &Weapon) -> i32 {
    targeting_with_rules(feats, weapon, &rules::DEFAULTS)
}

#[inline]
pub fn targeting_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> i32 {
    combat_feats::targeting_with_rules(feats, weapon.delivery.ranged(), book)
}

/// Whether `powers` includes any tier of KOTOR 2's Force Camouflage
/// (`FORCE_POWER_FORCE_CAMOUFLAGE`, Improved, or Master).
pub fn has_tsl_force_camouflage(powers: &Powers) -> bool {
    powers.has(crate::combat::spells::FORCE_POWER_FORCE_CAMOUFLAGE)
        || powers.has(crate::combat::spells::FORCE_POWER_IMPROVED_FORCE_CAMOUFLAGE)
        || powers.has(crate::combat::spells::FORCE_POWER_MASTER_FORCE_CAMOUFLAGE)
}

/// Stealth bonus from KOTOR 2's Improved or Master Force Camouflage
/// (`rules::force::routines::CAMOUFLAGE_BONUS`), 0 when neither is known.
pub fn force_camouflage_bonus(powers: &Powers, book: &rules::RuleBook) -> i32 {
    if powers.has(crate::combat::spells::FORCE_POWER_MASTER_FORCE_CAMOUFLAGE) {
        book.force.routines.camouflage_bonus[1]
    } else if powers.has(crate::combat::spells::FORCE_POWER_IMPROVED_FORCE_CAMOUFLAGE) {
        book.force.routines.camouflage_bonus[0]
    } else {
        0
    }
}

/// Whether `sheet` allows Stealth Mode without a stealth field generator in
/// `game`: KOTOR 1's Force Camouflage feat (`97`), or KOTOR 2's Personal
/// Cloaking Shield feat (`201`, since feat `97` is cut in KOTOR 2) or Force
/// Camouflage power (`156`..=`158`).
#[inline]
pub fn stealth_without_unit(sheet: &Sheet, game: Game) -> bool {
    combat_feats::stealth_feat_without_unit(&sheet.feats, game)
        || (game == Game::Tsl && has_tsl_force_camouflage(&sheet.powers))
}

/// Whether `sheet` has the gear or Force power and the Stealth training
/// needed to enter Stealth Mode in `game`.
pub fn can_enter_stealth(sheet: &Sheet, game: Game) -> bool {
    let has_unit = sheet.flags & flags::STEALTH_UNIT != 0 || stealth_without_unit(sheet, game);
    let has_rank = sheet.skills[skills::STEALTH] > 0
        || (game == Game::Tsl && has_tsl_force_camouflage(&sheet.powers));
    has_unit && has_rank
}

#[inline]
pub fn finesse(feats: &Feats, weapon: &Weapon, game: Game) -> bool {
    combat_feats::finesse_realtime(feats, weapon.delivery, game)
}

#[inline]
pub fn precise_shot(feats: &Feats, weapon: &Weapon) -> i64 {
    precise_shot_with_rules(feats, weapon, &rules::DEFAULTS)
}

#[inline]
pub fn precise_shot_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> i64 {
    combat_feats::precise_shot_damage_with_rules(feats, weapon.delivery.ranged(), book)
}

#[inline]
pub fn deflect_penalty(feats: &Feats, weapon: &Weapon) -> i8 {
    deflect_penalty_with_rules(feats, weapon, &rules::DEFAULTS)
}

#[inline]
pub fn deflect_penalty_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> i8 {
    combat_rules::deflect::precise_shot_penalty_with_rules(feats, weapon.delivery.ranged(), book)
}

#[inline]
pub fn deflect_after(deflect: i8, penalty: i8) -> i8 {
    combat_rules::deflect::deflect_after(deflect, penalty)
}

#[inline]
pub fn close_combat(feats: &Feats, weapon: &Weapon, distance_m: f32) -> i32 {
    close_combat_with_rules(feats, weapon, distance_m, &rules::DEFAULTS)
}

#[inline]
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

#[inline]
pub fn dual_strike(feats: &Feats) -> i32 {
    dual_strike_with_rules(feats, &rules::DEFAULTS)
}

#[inline]
pub fn dual_strike_with_rules(feats: &Feats, book: &rules::RuleBook) -> i32 {
    combat_feats::dual_strike_with_rules(feats, book)
}

#[inline]
pub fn unarmed_dice(feats: &Feats, weapon: &Weapon) -> u8 {
    unarmed_dice_with_rules(feats, weapon, &rules::DEFAULTS)
}

#[inline]
pub fn unarmed_dice_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> u8 {
    combat_feats::unarmed_dice_with_rules(feats, weapon.delivery == Delivery::Unarmed, book)
}

#[inline]
pub fn evades(feats: &Feats) -> bool {
    combat_feats::evades(feats)
}

#[inline]
pub fn save_bonus(feats: &Feats) -> i32 {
    combat_feats::save_bonus(feats)
}

#[inline]
pub fn grenade_save_bonus(feats: &Feats) -> i32 {
    grenade_save_bonus_with_rules(feats, &rules::DEFAULTS)
}

#[inline]
pub fn grenade_save_bonus_with_rules(feats: &Feats, book: &rules::RuleBook) -> i32 {
    combat_feats::grenade_save_bonus_with_rules(feats, book)
}

#[inline]
pub fn skill_bonus(feats: &Feats, skill: usize) -> i32 {
    skill_bonus_with_rules(feats, skill, &rules::DEFAULTS)
}

#[inline]
pub fn skill_bonus_with_rules(feats: &Feats, skill: usize, book: &rules::RuleBook) -> i32 {
    combat_feats::skill_bonus_with_rules(feats, skill, book)
}

#[inline]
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

#[inline]
pub fn hand_attack(sheet: &Sheet, hand: u8) -> i32 {
    hand_attack_with_rules(sheet, hand, &rules::DEFAULTS)
}

#[inline]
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

#[inline]
pub fn may_equip(feats: &Feats, needs: &[u16]) -> bool {
    combat_feats::may_equip(feats, needs)
}

#[inline]
pub fn hp_per_level(feats: &Feats) -> i32 {
    hp_per_level_with_rules(feats, &rules::DEFAULTS)
}

#[inline]
pub fn hp_per_level_with_rules(feats: &Feats, book: &rules::RuleBook) -> i32 {
    combat_feats::hp_per_level_with_rules(feats, book)
}

pub fn learn(sheet: &mut Sheet, feat: u16, levels: u8) {
    learn_with_rules(sheet, feat, levels, &rules::DEFAULTS)
}

pub fn learn_with_rules(sheet: &mut Sheet, feat: u16, levels: u8, book: &rules::RuleBook) {
    if feats::TOUGHNESS.contains(&feat) {
        sheet.max_hp = sheet.max_hp.saturating_add(u16::from(levels));
    } else if feat == feats::FORCE_SENSITIVE {
        sheet.max_fp = sheet
            .max_fp
            .saturating_add(book.feats.force_sensitive.points);
    } else if feat == feats::WAR_VETERAN {
        sheet.max_hp = sheet.max_hp.saturating_add(book.feats.war_veteran.points);
    }
}

pub fn unlearn(sheet: &mut Sheet, feat: u16, levels: u8) {
    unlearn_with_rules(sheet, feat, levels, &rules::DEFAULTS)
}

pub fn unlearn_with_rules(sheet: &mut Sheet, feat: u16, levels: u8, book: &rules::RuleBook) {
    if feats::TOUGHNESS.contains(&feat) {
        sheet.max_hp = sheet.max_hp.saturating_sub(u16::from(levels));
    } else if feat == feats::FORCE_SENSITIVE {
        sheet.max_fp = sheet
            .max_fp
            .saturating_sub(book.feats.force_sensitive.points);
    } else if feat == feats::WAR_VETERAN {
        sheet.max_hp = sheet.max_hp.saturating_sub(book.feats.war_veteran.points);
    }
}

#[inline]
pub fn damage_reduction_percent(feats: &Feats) -> i64 {
    damage_reduction_percent_with_rules(feats, &rules::DEFAULTS)
}

#[inline]
pub fn damage_reduction_percent_with_rules(feats: &Feats, book: &rules::RuleBook) -> i64 {
    combat_feats::damage_reduction_percent_with_rules(feats, book)
}

#[inline]
pub fn increase_damage(feats: &Feats, weapon: &Weapon) -> i64 {
    increase_damage_with_rules(feats, weapon, &rules::DEFAULTS)
}

#[inline]
pub fn increase_damage_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> i64 {
    combat_feats::increase_damage_with_rules(feats, weapon.delivery.ranged(), book)
}

#[inline]
pub fn superior_weapon_focus(feats: &Feats, weapon: &Weapon) -> i32 {
    superior_weapon_focus_with_rules(feats, weapon, &rules::DEFAULTS)
}

#[inline]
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

#[inline]
pub fn deflect_bonus(sheet: &Sheet) -> i8 {
    deflect_bonus_with_rules(sheet, &rules::DEFAULTS)
}

#[inline]
pub fn deflect_bonus_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i8 {
    combat_rules::deflect::weapon_master_deflect_realtime_with_rules(
        sheet.feats.has(feats::DEFLECT),
        sheet.weapon_master_level,
        book,
    )
}

#[inline]
pub fn toughness(feats: &Feats, game: Game, row: Option<usize>, points: i64) -> i64 {
    toughness_with_rules(feats, game, row, points, &rules::DEFAULTS)
}

#[inline]
pub fn toughness_with_rules(
    feats: &Feats,
    game: Game,
    _row: Option<usize>,
    points: i64,
    book: &rules::RuleBook,
) -> i64 {
    combat_feats::toughness_realtime_with_rules(feats, game, points, book)
}

#[inline]
pub fn echani_strike_dice(feats: &Feats, weapon: &Weapon) -> u8 {
    echani_strike_dice_with_rules(feats, weapon, &rules::DEFAULTS)
}

#[inline]
pub fn echani_strike_dice_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> u8 {
    combat_feats::echani_strike_dice_with_rules(feats, weapon.delivery == Delivery::Unarmed, book)
}

#[inline]
pub fn echani_strike_knockdown(feats: &Feats, weapon: &Weapon) -> u8 {
    echani_strike_knockdown_with_rules(feats, weapon, &rules::DEFAULTS)
}

#[inline]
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

#[inline]
pub fn repulsor_strike_dice(feats: &Feats, weapon: &Weapon) -> u8 {
    repulsor_strike_dice_with_rules(feats, weapon, &rules::DEFAULTS)
}

#[inline]
pub fn repulsor_strike_dice_with_rules(
    feats: &Feats,
    weapon: &Weapon,
    book: &rules::RuleBook,
) -> u8 {
    combat_feats::repulsor_strike_dice_with_rules(feats, weapon.delivery == Delivery::Unarmed, book)
}

#[inline]
pub fn repulsor_strike_slow(feats: &Feats, weapon: &Weapon) -> u8 {
    repulsor_strike_slow_with_rules(feats, weapon, &rules::DEFAULTS)
}

#[inline]
pub fn repulsor_strike_slow_with_rules(
    feats: &Feats,
    weapon: &Weapon,
    book: &rules::RuleBook,
) -> u8 {
    combat_feats::repulsor_strike_slow_with_rules(feats, weapon.delivery == Delivery::Unarmed, book)
}

#[inline]
pub fn assassin_protocol_divisor(feats: &Feats) -> Option<i32> {
    assassin_protocol_divisor_with_rules(feats, &rules::DEFAULTS)
}

#[inline]
pub fn assassin_protocol_divisor_with_rules(feats: &Feats, book: &rules::RuleBook) -> Option<i32> {
    combat_feats::assassin_protocol_divisor_with_rules(feats, book)
}
