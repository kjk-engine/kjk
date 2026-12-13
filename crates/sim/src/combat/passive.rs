//! Passive feats (`feat.2da`): what a feat a character simply has does,
//! where its rule applies, by the rows K1 and TSL share. A line's tiers
//! replace each other and each needs the one before (`prereqfeat`), so how
//! many of a line's rows a sheet holds is its tier.
//!
//! The rules are the feats' own descriptions (the talk table) and
//! `baseitems.2da`'s; the class defence feats (Scoundrel's Luck, Jedi
//! Sense, the droids' Logic Upgrades) are `acbonus.2da`'s class columns,
//! which the sheet already adds.

use crate::combat::sheet::{Delivery, Feats, Powers, Sheet, Weapon, build, feats, flags, skills};

/// The game whose rules a feat follows where K1 and TSL differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Game {
    #[default]
    K1,
    Tsl,
}

impl Game {
    /// From a module's game name (`k1`, `tsl`).
    pub fn named(name: &str) -> Game {
        if name.eq_ignore_ascii_case("tsl") {
            Game::Tsl
        } else {
            Game::K1
        }
    }
}

/// The talk tables' (K1's and TSL's) "You do not have the proficiencies
/// required to equip that item.": an equip `may_equip` refuses.
pub const NOT_PROFICIENT: u32 = 1475;

fn tier(feats: &Feats, line: &[u16]) -> i32 {
    i32::from(feats.count(line))
}

/// The highest tier of `line` a sheet holds, from 1; 0 for none. KOTOR 2
/// grants some lines' later tiers at class levels whatever the tiers
/// before them (a Scout's Targeting III at level 9), so a line's rule reads
/// its highest tier, not how many of its rows are held.
pub fn best_tier(feats: &Feats, line: &[u16]) -> usize {
    line.iter()
        .rposition(|row| feats.has(*row))
        .map_or(0, |at| at + 1)
}

/// `values`' entry for the highest tier of `line` the sheet holds
/// (`best_tier`), or `none` without one.
fn by_tier<T: Copy>(feats: &Feats, line: &[u16], values: &[T], none: T) -> T {
    best_tier(feats, line)
        .checked_sub(1)
        .and_then(|at| values.get(at).copied())
        .unwrap_or(none)
}

/// Targeting I to VIII: their bonus to hit with a ranged weapon
/// (`rules::feats::targeting::ATTACK`).
pub fn targeting(feats: &Feats, weapon: &Weapon) -> i32 {
    targeting_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`targeting`] reading a live [`rules::RuleBook`].
pub fn targeting_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> i32 {
    if !weapon.delivery.ranged() {
        return 0;
    }
    by_tier(feats, &feats::TARGETING, &book.feats.targeting.attack, 0)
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
pub fn stealth_without_unit(sheet: &Sheet, game: Game) -> bool {
    match game {
        Game::K1 => sheet.feats.has(feats::FORCE_CAMOUFLAGE),
        Game::Tsl => {
            sheet.feats.has(feats::PERSONAL_CLOAKING_SHIELD)
                || has_tsl_force_camouflage(&sheet.powers)
        }
    }
}

/// Whether `sheet` has the gear or Force power and the Stealth training
/// needed to enter Stealth Mode in `game`.
pub fn can_enter_stealth(sheet: &Sheet, game: Game) -> bool {
    let has_unit = sheet.flags & flags::STEALTH_UNIT != 0 || stealth_without_unit(sheet, game);
    let has_rank = sheet.skills[skills::STEALTH] > 0
        || (game == Game::Tsl && has_tsl_force_camouflage(&sheet.powers));
    has_unit && has_rank
}

/// Whether Dexterity applies instead of Strength when hitting with `weapon`
/// in `game`: in KOTOR 1 lightsabers always use Dexterity when higher; in
/// KOTOR 2 they require Finesse: Lightsabers. Finesse: Melee Weapons applies
/// to other melee weapons (not unarmed) in both games.
pub fn finesse(feats: &Feats, weapon: &Weapon, game: Game) -> bool {
    match weapon.delivery {
        Delivery::Saber(_) => game == Game::K1 || feats.has(feats::FINESSE_LIGHTSABERS),
        Delivery::Melee | Delivery::Baton => feats.has(feats::FINESSE_MELEE_WEAPONS),
        Delivery::Unarmed | Delivery::Blaster(_) => false,
    }
}

/// Precise Shot I to V: their bonus to a ranged weapon's damage
/// (`rules::feats::precise_shot::DAMAGE`).
pub fn precise_shot(feats: &Feats, weapon: &Weapon) -> i64 {
    precise_shot_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`precise_shot`] reading a live [`rules::RuleBook`].
pub fn precise_shot_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> i64 {
    if !weapon.delivery.ranged() {
        return 0;
    }
    by_tier(
        feats,
        &feats::PRECISE_SHOT,
        &book.feats.precise_shot.damage,
        0,
    )
}

/// Precise Shot I to V: the points their holder's bolts from `weapon` (a
/// ranged weapon) take off the deflection bonus of whoever tries to turn
/// them (`rules::feats::precise_shot::DEFLECT_PENALTY`).
pub fn deflect_penalty(feats: &Feats, weapon: &Weapon) -> i8 {
    deflect_penalty_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`deflect_penalty`] reading a live [`rules::RuleBook`].
pub fn deflect_penalty_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> i8 {
    if !weapon.delivery.ranged() {
        return 0;
    }
    by_tier(
        feats,
        &feats::PRECISE_SHOT,
        &book.feats.precise_shot.deflect_penalty,
        0,
    )
}

/// `deflect` (a weapon's deflection bonus) with `penalty` taken off
/// (`deflect_penalty`), within the bonus's range.
pub fn deflect_after(deflect: i8, penalty: i8) -> i8 {
    deflect.saturating_sub(penalty)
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
    let cc = &book.feats.close_combat;
    if !weapon.delivery.ranged() || distance_m > cc.short_range_m {
        return 0;
    }
    by_tier(feats, &feats::CLOSE_COMBAT, &cc.attack, 0)
}

/// Dual Strike, Improved and Master: their bonus to hit a target that
/// another of the attacker's side attacks (`rules::feats::dual_strike`).
pub fn dual_strike(feats: &Feats) -> i32 {
    dual_strike_with_rules(feats, &rules::DEFAULTS)
}

/// [`dual_strike`] reading a live [`rules::RuleBook`].
pub fn dual_strike_with_rules(feats: &Feats, book: &rules::RuleBook) -> i32 {
    by_tier(
        feats,
        &feats::DUAL_STRIKE,
        &book.feats.dual_strike.attack,
        0,
    )
}

/// Unarmed Specialist I to VIII: the dice of
/// `rules::feats::unarmed_specialist::DIE` they add to an unarmed attack.
pub fn unarmed_dice(feats: &Feats, weapon: &Weapon) -> u8 {
    unarmed_dice_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`unarmed_dice`] reading a live [`rules::RuleBook`].
pub fn unarmed_dice_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> u8 {
    if weapon.delivery != Delivery::Unarmed {
        return 0;
    }
    by_tier(
        feats,
        &feats::UNARMED_SPECIALIST,
        &book.feats.unarmed_specialist.dice,
        0,
    )
}

/// Whether Evasion spares `feats`' holder the half a successful Reflex
/// save leaves of a blast.
pub fn evades(feats: &Feats) -> bool {
    feats.has(feats::EVASION)
}

/// Conditioning, Improved, Master: +1, +2, +3 to every save.
pub fn save_bonus(feats: &Feats) -> i32 {
    tier(feats, &feats::CONDITIONING)
}

/// Uncanny Dodge 1 and 2: `rules::feats::saves::UNCANNY_DODGE` a tier to
/// saves against grenades.
pub fn grenade_save_bonus(feats: &Feats) -> i32 {
    grenade_save_bonus_with_rules(feats, &rules::DEFAULTS)
}

/// [`grenade_save_bonus`] reading a live [`rules::RuleBook`].
pub fn grenade_save_bonus_with_rules(feats: &Feats, book: &rules::RuleBook) -> i32 {
    book.feats.saves.uncanny_dodge * tier(feats, &feats::UNCANNY_DODGE)
}

/// What feats add to `skill` (`skills` row): each line's tier by its own
/// step (`feats::SKILL_LINES`) and Skill Focus's
/// `rules::feats::skills::SKILL_FOCUS`. Both games' executables add them
/// whether or not the character has ranks in the skill. A skill only the
/// trained may use is 0 without ranks of its own, whatever the feats add,
/// and `stealth::total` applies that rule.
pub fn skill_bonus(feats: &Feats, skill: usize) -> i32 {
    skill_bonus_with_rules(feats, skill, &rules::DEFAULTS)
}

/// [`skill_bonus`] reading a live [`rules::RuleBook`].
pub fn skill_bonus_with_rules(feats: &Feats, skill: usize, book: &rules::RuleBook) -> i32 {
    let per_tier = &book.feats.skills.line_per_tier;
    let lines: i32 = feats::SKILL_LINES
        .iter()
        .enumerate()
        .filter(|(_, (_, _, raised))| raised.contains(&skill))
        .map(|(index, (line, _, _))| per_tier[index] * tier(feats, line))
        .sum();
    let focus = feats::SKILL_FOCUS
        .iter()
        .filter(|(row, of)| *of == skill && feats.has(*row))
        .count() as i32;
    lines + book.feats.skills.skill_focus * focus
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
    if eligible {
        best_tier(&sheet.feats, &feats::DUELING) as i32
    } else {
        0
    }
}

/// To hit with the weapon in `hand` (0 right, 1 left; an empty hand
/// fights with the right's) for how the hands are filled.
///
/// A character with a weapon in each hand, or with a double weapon
/// (`build::DOUBLE`), takes two-weapon fighting's penalty at their Two-Weapon
/// Fighting tier: `MAIN_HAND` for hand 0 and `OFF_HAND` for hand 1. A
/// balanced off-hand weapon eases the main hand's penalty by `BALANCED`. A
/// small weapon in the left hand is balanced, and so is a double weapon,
/// which is its own off-hand weapon. Both games' attack rolls count a
/// double weapon's ends this way. TSL's Superior Two-Weapon Fighting eases
/// them further by its highest rank (`SUPERIOR_MAIN`, `SUPERIOR_OFF`), with
/// blasters as with blades. A pistol in each hand eases both penalties by
/// `PAIR_AIM`. A character with one one-handed weapon alone gains Dueling's
/// bonus instead.
pub fn hand_attack(sheet: &Sheet, hand: u8) -> i32 {
    hand_attack_with_rules(sheet, hand, &rules::DEFAULTS)
}

/// [`hand_attack`] reading a live [`rules::RuleBook`].
pub fn hand_attack_with_rules(sheet: &Sheet, hand: u8, book: &rules::RuleBook) -> i32 {
    let tier = tier(&sheet.feats, &feats::TWO_WEAPON_FIGHTING).min(3) as usize;
    let off = match sheet.weapons {
        [Some(_), Some(off)] => off,
        [Some(main), None] if main.build & build::DOUBLE != 0 => main,
        _ => return dueling(sheet),
    };
    let pair = if sheet.pistol_pair() {
        book.weapons.pistol.pair_aim
    } else {
        0
    };
    let tw = &book.feats.two_weapon;
    let superior =
        |by_rank: &[i32; 3]| by_tier(&sheet.feats, &feats::SUPERIOR_TWO_WEAPON, by_rank, 0);
    if hand == 1 {
        return tw.off_hand[tier] + superior(&tw.superior_off) + pair;
    }
    let balanced = if off.build & (build::SMALL | build::DOUBLE) != 0 {
        tw.balanced
    } else {
        0
    };
    tw.main_hand[tier] + balanced + superior(&tw.superior_main) + pair
}

/// Whether one with `feats` may equip an item needing `needs`
/// (`baseitems.2da` `reqfeat0` to `reqfeat4`): every one held, a
/// proficiency also by Proficiency All.
pub fn may_equip(feats: &Feats, needs: &[u16]) -> bool {
    let all = feats.has(feats::PROFICIENCY_ALL);
    needs
        .iter()
        .all(|need| feats.has(*need) || (all && feats::PROFICIENCIES.contains(need)))
}

/// HP every level gives beside its hit die and CON: Toughness's and
/// Master Toughness's 1 each, Wookiee Toughness's by its tier (`WOOKIEE_HP`).
pub fn hp_per_level(feats: &Feats) -> i32 {
    hp_per_level_with_rules(feats, &rules::DEFAULTS)
}

/// [`hp_per_level`] reading a live [`rules::RuleBook`].
pub fn hp_per_level_with_rules(feats: &Feats, book: &rules::RuleBook) -> i32 {
    let wookiee = tier(feats, &feats::WOOKIEE_TOUGHNESS).min(3) as usize;
    tier(feats, &feats::TOUGHNESS) + book.feats.toughness.wookiee_hp[wookiee]
}

/// What learning `feat` gives a sheet once, for `levels` levels gained
/// before it: Toughness and Master Toughness their HP for each
/// (retroactive), Force Sensitive its Force points, and War Veteran its
/// Vitality points.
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
    } else if feat == feats::WAR_VETERAN {
        sheet.max_hp = sheet.max_hp.saturating_add(book.feats.war_veteran.points);
    }
}

/// What `learn` gave a sheet of `levels` levels, taken back, for a tool
/// that takes a feat away outside play (the save editor; KOTOR never
/// does). Toughness's HP are one a level whenever it was learned (learning
/// gives those before, each level after its own), so they all go.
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
    } else if feat == feats::WAR_VETERAN {
        sheet.max_hp = sheet.max_hp.saturating_sub(book.feats.war_veteran.points);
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
    let percents = &book.feats.damage_reduction.percent;
    let pain = by_tier(feats, &feats::IGNORE_PAIN, percents, 0);
    let inner = by_tier(feats, &feats::INNER_STRENGTH, percents, 0);
    pain.max(inner)
}

/// Increase Combat Damage I to III (all weapon attacks) and Increase Melee
/// Damage I to III (melee, lightsaber, stun baton, and unarmed attacks):
/// flat points added to the hit's weapon damage roll (`damage::weapon_roll`).
pub fn increase_damage(feats: &Feats, weapon: &Weapon) -> i64 {
    increase_damage_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`increase_damage`] reading a live [`rules::RuleBook`]. Only the highest
/// rank across Increase Combat Damage and Increase Melee Damage applies; the
/// two lines do not stack.
pub fn increase_damage_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> i64 {
    let inc = &book.feats.increase_damage;
    let combat = by_tier(feats, &feats::INCREASE_COMBAT_DAMAGE, &inc.combat, 0);
    let melee = if weapon.delivery.ranged() {
        0
    } else {
        by_tier(feats, &feats::INCREASE_MELEE_DAMAGE, &inc.melee, 0)
    };
    combat.max(melee)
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
    if !matches!(weapon.delivery, Delivery::Saber(_)) {
        return 0;
    }
    by_tier(
        feats,
        &feats::SUPERIOR_WEAPON_FOCUS_LIGHTSABER,
        &book.feats.superior_focus.attack,
        0,
    )
}

/// Jedi Weapon Master Deflect (`feats::DEFLECT`): +1 deflection bonus at
/// Weapon Master level 1, and +1 more every `LEVELS_PER_STEP` levels after.
pub fn deflect_bonus(sheet: &Sheet) -> i8 {
    deflect_bonus_with_rules(sheet, &rules::DEFAULTS)
}

/// [`deflect_bonus`] reading a live [`rules::RuleBook`].
pub fn deflect_bonus_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i8 {
    if !sheet.feats.has(feats::DEFLECT) || sheet.weapon_master_level == 0 {
        return 0;
    }
    let deflect = &book.feats.deflect;
    let extra = (sheet.weapon_master_level - 1) / deflect.levels_per_step;
    deflect
        .base
        .saturating_add(i8::try_from(extra).unwrap_or(i8::MAX))
}

/// Whole points of a KOTOR attack's `points` of damage type `row` its
/// target's feats take off: Improved Toughness (K1: points off physical
/// damage; TSL: a share of what is over a threshold), Wookiee Toughness
/// (points; TSL's II and III points and a share of the rest), and then
/// Ignore Pain / Inner Strength's percentage (`damage_reduction_percent`) on
/// the damage remaining, as `rules::feats::toughness` and
/// `rules::feats::damage_reduction` give them.
pub fn toughness(feats: &Feats, game: Game, row: Option<usize>, points: i64) -> i64 {
    toughness_with_rules(feats, game, row, points, &rules::DEFAULTS)
}

/// [`toughness`] reading a live [`rules::RuleBook`].
///
/// - KOTOR 1: Improved Toughness removes `improved_k1` (2) from **every**
///   damage type, and Wookiee Toughness removes `wookiee_flat[0]` (2).
/// - KOTOR 2: applies in verified order: (1) Ignore Pain / Inner Strength
///   percentage (truncated), (2) Improved Toughness (`max(improved_tsl_least,
///   left / improved_tsl_share)`), (3) Wookiee Toughness (`2`,
///   `5 + (left - 5) / 20`, `8 + (left - 8) / 10`).
pub fn toughness_with_rules(
    feats: &Feats,
    game: Game,
    _row: Option<usize>,
    points: i64,
    book: &rules::RuleBook,
) -> i64 {
    if points <= 0 {
        return 0;
    }
    let t = &book.feats.toughness;
    let [one, two, three] = t.wookiee_flat;
    let [two_share, three_share] = t.wookiee_share;
    match game {
        Game::K1 => {
            let improved = if feats.has(feats::IMPROVED_TOUGHNESS) {
                t.improved_k1
            } else {
                0
            };
            let wookiee = if feats.count(&feats::WOOKIEE_TOUGHNESS) > 0 {
                one
            } else {
                0
            };
            (improved + wookiee).min(points)
        }
        Game::Tsl => {
            let mut left = points;
            // 1. Ignore Pain / Inner Strength (5%/10%/15%, truncated).
            let pct = damage_reduction_percent_with_rules(feats, book);
            if pct > 0 {
                left = (left - left * pct / 100).max(0);
            }
            // 2. Improved Toughness: 10% of remaining damage, at least 2.
            if feats.has(feats::IMPROVED_TOUGHNESS) && left > 0 {
                let cut = (left / t.improved_tsl_share).max(t.improved_tsl_least);
                left = (left - cut).max(0);
            }
            // 3. Wookiee Toughness I / II / III.
            if left > 0 {
                let wookiee = match feats.count(&feats::WOOKIEE_TOUGHNESS) {
                    0 => 0,
                    1 => one,
                    2 => two + (left - two).max(0) / two_share,
                    _ => three + (left - three).max(0) / three_share,
                };
                left = (left - wookiee).max(0);
            }
            (points - left).clamp(0, points)
        }
    }
}

/// Echani Strike I to III: extra dice of `rules::feats::echani_strike::DIE`
/// added to an unarmed attack (`by_tier`), stacking with Unarmed Specialist.
pub fn echani_strike_dice(feats: &Feats, weapon: &Weapon) -> u8 {
    echani_strike_dice_with_rules(feats, weapon, &rules::DEFAULTS)
}

/// [`echani_strike_dice`] reading a live [`rules::RuleBook`].
pub fn echani_strike_dice_with_rules(feats: &Feats, weapon: &Weapon, book: &rules::RuleBook) -> u8 {
    if weapon.delivery != Delivery::Unarmed {
        return 0;
    }
    by_tier(
        feats,
        &feats::ECHANI_STRIKE,
        &book.feats.echani_strike.dice,
        0,
    )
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
    if weapon.delivery != Delivery::Unarmed {
        return 0;
    }
    by_tier(
        feats,
        &feats::ECHANI_STRIKE,
        &book.feats.echani_strike.chance,
        0,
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
    if weapon.delivery != Delivery::Unarmed {
        return 0;
    }
    by_tier(
        feats,
        &feats::REPULSOR_STRIKE,
        &book.feats.repulsor_strike.dice,
        0,
    )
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
    if weapon.delivery != Delivery::Unarmed {
        return 0;
    }
    by_tier(
        feats,
        &feats::REPULSOR_STRIKE,
        &book.feats.repulsor_strike.chance,
        0,
    )
}

/// Assassin Protocols I to III: divisor of the target's remaining vitality on
/// a critical hit (`4`, `3` or `2`).
pub fn assassin_protocol_divisor(feats: &Feats) -> Option<i32> {
    assassin_protocol_divisor_with_rules(feats, &rules::DEFAULTS)
}

/// [`assassin_protocol_divisor`] reading a live [`rules::RuleBook`].
pub fn assassin_protocol_divisor_with_rules(feats: &Feats, book: &rules::RuleBook) -> Option<i32> {
    let divisor = by_tier(
        feats,
        &feats::ASSASSIN_PROTOCOLS,
        &book.feats.assassin_protocols.divisor,
        0,
    );
    (divisor > 0).then_some(divisor)
}
