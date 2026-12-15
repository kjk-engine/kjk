//! Blaster bolt deflection and reflection rules shared between real-time
//! combat (`sim`) and Classic combat (`combat_rtwp`).
//!
//! Where both modes agree (Precise Shot deflection penalty, Force Redirection
//! bonus, Weapon Master Deflect formula), one implementation lives here.
//! Where they differ (Jedi Defense tier counting, TSL-only gating, Classic
//! d20 deflection/reflection resolution vs real-time JA bolt levels), both
//! versions live side by side with explicit names so neither mode changes
//! behaviour.

use rules::rows::spells::{FORCE_POWER_FORCE_REDIRECTION, FORCE_POWER_FORCE_REPULSION};
use sim_core::SimRng;

use crate::rows::{Feats, Game, Powers, best_tier, by_rank, by_tier, feats};

/// TSL `spells.2da` row for Force Deflection (`FORCE_POWER_FORCE_REPULSION`).
pub const POWER_FORCE_DEFLECTION: u16 = FORCE_POWER_FORCE_REPULSION;
/// TSL `spells.2da` row for Force Redirection (`FORCE_POWER_FORCE_REDIRECTION`).
pub const POWER_FORCE_REDIRECTION: u16 = FORCE_POWER_FORCE_REDIRECTION;

/// Classic (`combat_rtwp`) Jedi Defense rank (`0..=3`), reading the highest
/// tier held (`best_tier`).
#[inline]
pub fn jedi_defense_tier_classic(feats: &Feats) -> u8 {
    best_tier(feats, &feats::JEDI_DEFENSE) as u8
}

/// Real-time (`sim`) Jedi Defense rank (`0..=3`), counting how many Jedi
/// Defense rows the sheet holds.
#[inline]
pub fn jedi_defense_tier_realtime(feats: &Feats) -> u8 {
    feats.count(&feats::JEDI_DEFENSE)
}

/// Classic (`combat_rtwp`) Jedi Defense deflection roll bonus (`0 / 0 / +3 / +6`
/// for rank `0 / 1 / 2 / 3`).
#[inline]
pub const fn jedi_defense_bonus_classic(rank: u8) -> i32 {
    let idx = if rank > 3 { 3 } else { rank as usize };
    [0, 0, 3, 6][idx]
}

/// Precise Shot I to V penalty taken off enemy blaster bolt deflection, by
/// 1-based rank (`0..=5`).
#[inline]
pub fn precise_shot_penalty_by_rank_with_rules(rank: u8, book: &rules::RuleBook) -> i8 {
    by_rank(rank, &book.feats.precise_shot.deflect_penalty, 0)
}

/// Precise Shot I to V penalty taken off enemy blaster bolt deflection when
/// firing a ranged weapon.
#[inline]
pub fn precise_shot_penalty_with_rules(
    feats: &Feats,
    is_ranged: bool,
    book: &rules::RuleBook,
) -> i8 {
    if !is_ranged {
        return 0;
    }
    by_tier(
        feats,
        &feats::PRECISE_SHOT,
        &book.feats.precise_shot.deflect_penalty,
        0,
    )
}

/// `deflect` (a weapon's deflection bonus) with `penalty` taken off, saturating
/// within `i8`.
#[inline]
pub const fn deflect_after(deflect: i8, penalty: i8) -> i8 {
    deflect.saturating_sub(penalty)
}

/// Jedi Weapon Master Deflect (`feats::DEFLECT`) bonus in real-time combat
/// (`i8`, saturating): `+base` at Weapon Master level 1, plus `+1` every
/// `levels_per_step` levels after. Applied in both games when the feat is lent.
#[inline]
pub fn weapon_master_deflect_realtime_with_rules(
    has_deflect_feat: bool,
    weapon_master_level: u8,
    book: &rules::RuleBook,
) -> i8 {
    if !has_deflect_feat || weapon_master_level == 0 {
        return 0;
    }
    let deflect = &book.feats.deflect;
    let extra = (weapon_master_level - 1) / deflect.levels_per_step;
    deflect
        .base
        .saturating_add(i8::try_from(extra).unwrap_or(i8::MAX))
}

/// Jedi Weapon Master Deflect (`feats::DEFLECT`) bonus in Classic combat:
/// TSL-only, requires a lightsaber, computed in `i32`.
#[inline]
pub fn weapon_master_deflect_classic_with_rules(
    game: Game,
    has_saber: bool,
    has_deflect_feat: bool,
    weapon_master_level: u8,
    book: &rules::RuleBook,
) -> i32 {
    if game != Game::Tsl || !has_saber || !has_deflect_feat || weapon_master_level == 0 {
        return 0;
    }
    let deflect = &book.feats.deflect;
    i32::from(deflect.base)
        + i32::from(weapon_master_level - 1) / i32::from(deflect.levels_per_step)
}

/// Force Redirection (`FORCE_POWER_FORCE_REDIRECTION`) deflection bonus added
/// to every weapon in real-time combat (`0` without the power).
#[inline]
pub fn force_redirection_bonus_with_rules(powers: &Powers, book: &rules::RuleBook) -> i8 {
    if powers.has(FORCE_POWER_FORCE_REDIRECTION) {
        book.force.deflection.redirection_bonus
    } else {
        0
    }
}

/// Real-time (`sim`) bolt defence level: `defence`, raised a level for every
/// whole stretch of `book.sabers.bolts.deflect_per_level`, clamped to `0..=3`.
#[inline]
pub fn bolt_level_with_rules(defence: u8, deflect: i8, book: &rules::RuleBook) -> u8 {
    let level = i32::from(defence) + i32::from(deflect) / book.sabers.bolts.deflect_per_level;
    level.clamp(0, 3) as u8
}

/// Real-time (`sim`) bolt defence level with stochastic remainder roll out of
/// `book.sabers.bolts.deflect_per_level`.
#[inline]
pub fn bolt_level_roll_with_rules(
    defence: u8,
    deflect: i8,
    rng: &mut SimRng,
    book: &rules::RuleBook,
) -> u8 {
    let step = book.sabers.bolts.deflect_per_level;
    let whole = i32::from(deflect) / step;
    let rem = i32::from(deflect) % step;
    let mut level = i32::from(defence) + whole;
    if rem > 0 && level < 3 && rng.below(step as u32) < rem as u32 {
        level += 1;
    } else if rem < 0 && level > 0 && rng.below(step as u32) < (-rem) as u32 {
        level -= 1;
    }
    level.clamp(0, 3) as u8
}

/// Whether a holder with `defence` and `deflect` has a non-zero chance of
/// turning a bolt in real-time combat (`bolt_level_roll_with_rules` can return
/// `1` or more).
#[inline]
pub fn can_turn_bolt_with_rules(defence: u8, deflect: i8, book: &rules::RuleBook) -> bool {
    i32::from(defence) * book.sabers.bolts.deflect_per_level + i32::from(deflect) > 0
}

/// Real-time (`sim`) bolt level without a lightsaber from Force Deflection or
/// Force Redirection (`0` when neither power is known). Force Deflection caps
/// at its own level so it never reflects back at the shooter.
#[inline]
pub fn force_bolt_level_with_rules(powers: &Powers, deflect: i8, book: &rules::RuleBook) -> u8 {
    let [deflection, redirection] = book.force.deflection.level;
    if powers.has(FORCE_POWER_FORCE_REDIRECTION) {
        bolt_level_with_rules(redirection, deflect, book)
    } else if powers.has(FORCE_POWER_FORCE_REPULSION) {
        bolt_level_with_rules(deflection, deflect, book).min(deflection)
    } else {
        0
    }
}

/// Like [`force_bolt_level_with_rules`], rolling any remainder out of
/// `book.sabers.bolts.deflect_per_level` with `rng`.
#[inline]
pub fn force_bolt_level_roll_with_rules(
    powers: &Powers,
    deflect: i8,
    rng: &mut SimRng,
    book: &rules::RuleBook,
) -> u8 {
    let [deflection, redirection] = book.force.deflection.level;
    if powers.has(FORCE_POWER_FORCE_REDIRECTION) {
        bolt_level_roll_with_rules(redirection, deflect, rng, book)
    } else if powers.has(FORCE_POWER_FORCE_REPULSION) {
        bolt_level_roll_with_rules(deflection, deflect, rng, book).min(deflection)
    } else {
        0
    }
}

/// Classic (`combat_rtwp`) front 180-degree hemisphere check
/// (`dot(target_facing, att_pos - target_pos) >= 0.0`, returning `true` when
/// `dx^2 + dy^2 <= 1e-8`).
#[inline]
pub fn in_front_arc(att_pos: [f32; 2], target_pos: [f32; 2], sin_yaw: f32, cos_yaw: f32) -> bool {
    let dx = att_pos[0] - target_pos[0];
    let dy = att_pos[1] - target_pos[1];
    if dx * dx + dy * dy <= 1e-8 {
        return true;
    }
    dx * cos_yaw + dy * sin_yaw >= 0.0
}

/// Inputs to Classic (`combat_rtwp`) Blaster Bolt Deflection and Reflection.
#[derive(Clone, Copy, Debug)]
pub struct ClassicBbdInput {
    pub game: Game,
    pub target_debilitated: bool,
    pub non_deflectable: bool,
    pub has_saber: bool,
    pub front_arc: bool,
    pub jd_rank: u8,
    pub has_force_deflect: bool,
    pub has_force_redirect: bool,
    pub has_wm_deflect: bool,
    pub weapon_master_level: u8,
    pub target_bab: i32,
    pub saber_deflect: i32,
    pub form_deflect: i32,
    pub precise_shot_rank: u8,
    pub attack_total: i32,
    pub reflect_margin: i32,
    pub force_redirection_bonus: i32,
}

/// Result of Classic (`combat_rtwp`) Blaster Bolt Deflection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClassicBbdOutcome {
    None,
    Deflected { deflect_total: i32 },
    Reflected { deflect_total: i32 },
}

/// Evaluates Classic (`combat_rtwp`) Blaster Bolt Deflection and Reflection.
///
/// Calls `roll_d20` only when the target is eligible to attempt deflection,
/// preserving exact RNG consumption.
#[inline]
pub fn resolve_classic_bbd<F>(
    input: &ClassicBbdInput,
    roll_d20: F,
    book: &rules::RuleBook,
) -> ClassicBbdOutcome
where
    F: FnOnce() -> i32,
{
    if input.target_debilitated {
        return ClassicBbdOutcome::None;
    }
    if input.game == Game::Tsl && input.non_deflectable {
        return ClassicBbdOutcome::None;
    }
    let has_force_deflect = input.game == Game::Tsl && input.has_force_deflect;
    let has_force_redirect = input.game == Game::Tsl && input.has_force_redirect;
    let saber_eligible = input.has_saber && input.jd_rank > 0 && input.front_arc;
    if !saber_eligible && !has_force_deflect && !has_force_redirect {
        return ClassicBbdOutcome::None;
    }
    let wm_deflect = weapon_master_deflect_classic_with_rules(
        input.game,
        input.has_saber,
        input.has_wm_deflect,
        input.weapon_master_level,
        book,
    );
    let jd_bonus = if input.has_saber {
        jedi_defense_bonus_classic(input.jd_rank)
    } else {
        0
    };
    let saber_bonus = if input.has_saber {
        input.saber_deflect
    } else {
        0
    };
    let redirect_bonus = if has_force_redirect {
        input.force_redirection_bonus
    } else {
        0
    };
    let precise_penalty = if input.game == Game::Tsl {
        i32::from(precise_shot_penalty_by_rank_with_rules(
            input.precise_shot_rank,
            book,
        ))
    } else {
        0
    };
    let deflect_total = roll_d20()
        + input.target_bab
        + jd_bonus
        + saber_bonus
        + input.form_deflect
        + wm_deflect
        + redirect_bonus
        - precise_penalty;
    if deflect_total < input.attack_total {
        return ClassicBbdOutcome::None;
    }
    let can_reflect = saber_eligible || has_force_redirect;
    if can_reflect && deflect_total >= input.attack_total + input.reflect_margin {
        ClassicBbdOutcome::Reflected { deflect_total }
    } else {
        ClassicBbdOutcome::Deflected { deflect_total }
    }
}
