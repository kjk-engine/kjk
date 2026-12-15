//! Sneak Attack rules shared between real-time combat (`sim`) and Classic
//! combat (`combat_rtwp`).
//!
//! Because Classic and real-time Sneak Attack currently differ in six ways
//! (dice count method, behind vs off-facing geometry and zero-distance
//! handling, 10 m reach on melee/helpless hits, Uncanny Dodge blocking,
//! immunity checking on off-facing hits, and helpless condition sets), both
//! versions live side by side here with explicit names so neither mode changes
//! behaviour.

use std::f32::consts::FRAC_1_SQRT_2;

use crate::rows::{Feats, best_tier, feats};

/// The die size rolled for each Sneak Attack die (`d6`).
#[inline]
pub fn sneak_die_with_rules(book: &rules::RuleBook) -> u8 {
    book.feats.sneak_attack.die
}

/// Classic (`combat_rtwp`) Sneak Attack dice count (`0..=10`), reading the
/// highest tier held (`best_tier`).
#[inline]
pub fn sneak_attack_dice_classic(feats: &Feats) -> u8 {
    best_tier(feats, &feats::SNEAK_ATTACK) as u8
}

/// Real-time (`sim`) Sneak Attack dice count (`0..=10`), counting how many
/// Sneak Attack rows the sheet holds.
#[inline]
pub fn sneak_attack_dice_realtime(feats: &Feats) -> u8 {
    feats.count(&feats::SNEAK_ATTACK)
}

/// Whether `feats` holds Uncanny Dodge (`sim` real-time behind check).
#[inline]
pub fn has_uncanny_dodge_realtime(feats: &Feats) -> bool {
    feats.count(&feats::UNCANNY_DODGE) > 0
}

/// Real-time (`sim`) rear 90-degree check in the horizontal (XY) plane.
///
/// Returns `true` when `from` is strictly within the rear 90-degree cone of a
/// character standing at `origin` facing `(cos_yaw, sin_yaw)`. Returns `false`
/// when `from` coincides with `origin` in XY.
#[inline]
pub fn behind_realtime(origin: [f32; 3], sin_yaw: f32, cos_yaw: f32, from: [f32; 3]) -> bool {
    let (dx, dy) = (from[0] - origin[0], from[1] - origin[1]);
    let length = (dx * dx + dy * dy).sqrt();
    length > 0.0 && dx * cos_yaw + dy * sin_yaw < -length * FRAC_1_SQRT_2
}

/// How a real-time (`sim`) sneak attack finds its target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Exposure {
    /// The attacker is in the target's rear 90° (`behind_realtime`).
    pub behind: bool,
    /// Stunned, knocked down or gripped.
    pub held: bool,
    /// A creature that had no one to fight, or not yet aware of its foe.
    pub unaware: bool,
    /// From attacker to target (units).
    pub distance: f32,
}

/// Real-time (`sim`) Sneak Attack d6 count added to a weapon's hit.
///
/// Enforces `exposure.distance <= reach_units` on all hits (including melee
/// and helpless) and lets Uncanny Dodge block `behind` sneak attacks.
#[inline]
pub fn sneak_dice_realtime(
    attacker_feats: &Feats,
    target_feats: &Feats,
    exposure: Exposure,
    reach_units: f32,
) -> u8 {
    let tier = sneak_attack_dice_realtime(attacker_feats);
    let dodges = has_uncanny_dodge_realtime(target_feats);
    let open = exposure.held || exposure.unaware || (exposure.behind && !dodges);
    if tier > 0 && open && exposure.distance <= reach_units {
        tier
    } else {
        0
    }
}

/// Classic (`combat_rtwp`) 3D off-facing check: whether `att_pos` stands more
/// than the limit angle (`cos_limit = cos(angle_deg)`) off the direction
/// `target_pos` faces `(cos_yaw, sin_yaw, 0)`. An attacker at the target's own
/// spot (`len_sq <= 1e-8`) counts as off its facing.
#[inline]
pub fn off_facing_classic(
    att_pos: [f32; 3],
    target_pos: [f32; 3],
    sin_yaw: f32,
    cos_yaw: f32,
    cos_limit: f32,
) -> bool {
    let d = [
        att_pos[0] - target_pos[0],
        att_pos[1] - target_pos[1],
        att_pos[2] - target_pos[2],
    ];
    let len_sq = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    if len_sq <= 1e-8 {
        return true;
    }
    let dot = d[0] * cos_yaw + d[1] * sin_yaw;
    dot < 0.0 || dot * dot < cos_limit * cos_limit * len_sq
}

/// Inputs to Classic (`combat_rtwp`) Sneak Attack eligibility.
#[derive(Clone, Copy, Debug)]
pub struct ClassicSneakInput {
    pub sneak_attack_dice: u8,
    pub target_is_object: bool,
    /// True when the target has `IMMUNE_SNEAK | IMMUNE_CRIT`.
    pub target_immune: bool,
    pub target_helpless: bool,
    pub target_sees_attacker: bool,
    pub is_ranged: bool,
    pub dist_cm: i32,
    pub range_cm: i32,
    pub off_facing: bool,
}

/// Classic (`combat_rtwp`) 3-case Sneak Attack eligibility:
/// - Target is helpless (no range check, blocked by `target_immune`).
/// - Target does not see attacker (`in_range` for ranged, blocked by
///   `target_immune`).
/// - Attacker is off target's facing (`in_range` for ranged, ignores
///   `target_immune` and Uncanny Dodge, matching K1).
#[inline]
pub const fn sneak_eligible_classic(input: &ClassicSneakInput) -> bool {
    if input.sneak_attack_dice == 0 || input.target_is_object {
        return false;
    }
    let in_range = !input.is_ranged || input.dist_cm <= input.range_cm;
    if input.target_helpless || (in_range && !input.target_sees_attacker) {
        return !input.target_immune;
    }
    in_range && input.off_facing
}
