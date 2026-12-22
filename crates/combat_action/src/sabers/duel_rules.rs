//! Real-time lightsaber duel rules used by `combat.sabers`.
//!
//! Shared duel state and leaf helpers live in [`sim_world::saber::duel`].

use sim_world::combat::pace::Tier;
use sim_world::math::{self, Vec3};
use sim_world::saber::{Duel, Move, Style};
use sim_world::skeleton;

pub use sim_world::saber::duel::{
    AimSide, DuelGuard, DuelTook, Near, Turn, aim_side, aim_sides, aim_sides_with_rules, aimed,
    in_front, in_front_with_rules, play_speed, play_speed_with_rules, swing_side,
    swing_side_with_rules, swing_speed, swing_speed_with_rules, swinging, threat, threat_range,
    threat_range_with_rules, unblockable,
};
pub use sim_world::saber::{DuelPace as Pace, SaberRules};

/// A fighter's last hit point (hundredths). At this level a creature the AI
/// fights for stops guarding. A player's held block still holds
/// (`motion::saber::duel_block`).
pub const LAST_HEALTH: i32 = 100;

/// Returns true when a block remains active while running under default rules.
#[inline]
pub fn runs_blocking(meter: i32) -> bool {
    runs_blocking_with_rules(meter, &rules::DEFAULTS)
}

/// [`runs_blocking`] reading a live [`rules::RuleBook`].
#[inline]
pub fn runs_blocking_with_rules(meter: i32, book: &rules::RuleBook) -> bool {
    meter >= book.duel.meters.run_least
}

/// Returns the base perfect block window in milliseconds for the active difficulty.
#[inline]
pub fn window() -> u64 {
    window_with_rules(&rules::DEFAULTS)
}

/// [`window`] reading a live [`rules::RuleBook`].
#[inline]
pub fn window_with_rules(book: &rules::RuleBook) -> u64 {
    let w = &book.duel.perfect.window_ms;
    w[book.duel.difficulty.level.min(w.len() - 1)]
}

/// Requirements checked in the weapon step for a held block button.
#[derive(Debug, Clone, Copy)]
pub struct Hold {
    pub blade: bool,
    pub meter: i32,
    pub on_ground: bool,
    pub busy: bool,
}

/// Returns true when a held block button is active under default rules.
#[inline]
pub fn can_hold(hold: &Hold) -> bool {
    can_hold_with_rules(hold, &rules::DEFAULTS)
}

/// [`can_hold`] reading a live [`rules::RuleBook`].
#[inline]
pub fn can_hold_with_rules(hold: &Hold, book: &rules::RuleBook) -> bool {
    hold.blade && hold.meter >= book.duel.meters.least && hold.on_ground && !hold.busy
}

/// Returns the targeted-block perfect window in milliseconds.
#[inline]
pub fn aim_window_ms(normal_ms: u64) -> u64 {
    aim_window_ms_with_rules(normal_ms, &rules::DEFAULTS)
}

/// [`aim_window_ms`] reading a live [`rules::RuleBook`].
#[inline]
pub fn aim_window_ms_with_rules(normal_ms: u64, book: &rules::RuleBook) -> u64 {
    normal_ms * book.duel.targeted.window_percent / 100
}

/// Returns extra guard delay in milliseconds when a creature of `tier` faces a
/// follow-up swing from a different side within `switch_window_ms`.
#[inline]
pub fn side_switch_ms(tier: Tier) -> u64 {
    side_switch_ms_with_rules(tier, &rules::DEFAULTS)
}

/// [`side_switch_ms`] reading a live [`rules::RuleBook`].
#[inline]
pub fn side_switch_ms_with_rules(tier: Tier, book: &rules::RuleBook) -> u64 {
    book.ai.duelling.tiers.side_switch_ms[tier as usize]
}

/// A lunge or a spin: what a tired blocker cannot stop.
pub fn lunge_or_spin(mv: Move) -> bool {
    matches!(
        mv,
        Move::A_LUNGE | Move::SPINATTACK | Move::SPINATTACK_DUAL | Move::SPINATTACK_ALORA
    )
}

/// A heavy style's blow for fatigued parries (Strong and Desann; `docs/SABER-RULES.md` 4.3).
pub fn heavy(style: Style) -> bool {
    style.spec().heavy_parry
}

/// Whether blocked blows from `style` deal heavy hilt wear (Strong, Desann and
/// Tavion; `docs/SABER-RULES.md` 7.5).
pub fn heavy_wear(style: Style) -> bool {
    style.spec().heavy_wear
}

/// Whether the disarm guard refuses a disarm at `now` (`docs/SABER-RULES.md`
/// 4.6): the first starts the guard and is refused, as is any during it;
/// one after it (within as long again) takes the saber, and a later one
/// starts a guard anew. None at the hard difficulty.
pub fn guarded(duel: &mut Duel, now: u64) -> bool {
    guarded_with_rules(duel, now, &rules::DEFAULTS)
}

/// [`guarded`] reading a live [`rules::RuleBook`].
pub fn guarded_with_rules(duel: &mut Duel, now: u64, book: &rules::RuleBook) -> bool {
    let g = &book.duel.disarm.guard_ms;
    let guard = g[book.duel.difficulty.level.min(g.len() - 1)];
    if guard == 0 {
        return false;
    }
    if duel.guard_until == 0 || now >= duel.guard_until + guard {
        duel.guard_until = now + guard;
        return true;
    }
    if now < duel.guard_until {
        return true;
    }
    duel.guard_until = 0;
    false
}

/// Whether a swinging blade from `attacker` hitting `origin` (facing `yaw`) at
/// `point` along `direction` enters within the duel blocking arc (`duel.block.cone`
/// for players, `duel.block.npc_cone` for NPCs).
pub fn blade_in_front(
    origin: Vec3,
    yaw: f32,
    npc: bool,
    attacker: Vec3,
    point: Vec3,
    direction: Vec3,
) -> bool {
    blade_in_front_with_rules(
        origin,
        yaw,
        npc,
        attacker,
        point,
        direction,
        &rules::DEFAULTS,
    )
}

/// [`blade_in_front`] reading a live [`rules::RuleBook`].
pub fn blade_in_front_with_rules(
    origin: Vec3,
    yaw: f32,
    npc: bool,
    attacker: Vec3,
    point: Vec3,
    direction: Vec3,
    book: &rules::RuleBook,
) -> bool {
    let threshold = if npc {
        book.duel.block.npc_cone
    } else {
        book.duel.block.cone
    };
    super::defence::blade_arc_check(origin, yaw, threshold, attacker, point, direction, book)
}

/// Where a blow met at `point` (units) meets a blocker standing at
/// `origin` with its eyes `eye_height` above it and facing `yaw`
/// (`docs/SABER-RULES.md` 3.1). Behind is tested first, and only for a
/// blocker that `guards_behind` (one with Jedi Defense). Then the point's
/// height against the eyes gives the band, and its side against the
/// blocker's right gives the side.
pub fn parry_met(
    origin: Vec3,
    eye_height: f32,
    yaw: f32,
    point: Vec3,
    guards_behind: bool,
) -> skeleton::Met {
    parry_met_with_rules(
        origin,
        eye_height,
        yaw,
        point,
        guards_behind,
        &rules::DEFAULTS,
    )
}

/// [`parry_met`] reading a live [`rules::RuleBook`].
pub fn parry_met_with_rules(
    origin: Vec3,
    eye_height: f32,
    yaw: f32,
    point: Vec3,
    guards_behind: bool,
    book: &rules::RuleBook,
) -> skeleton::Met {
    use skeleton::Met;
    let p = &book.duel.perfect;
    let (forward, right, _) = math::angle_vectors([0.0, yaw, 0.0]);
    let flat = |from: Vec3| {
        let mut way = math::sub(point, from);
        way[2] = 0.0;
        math::normalize(&mut way);
        way
    };
    if guards_behind && math::dot(flat(origin), forward) <= p.behind {
        return Met::Behind;
    }
    let eyes = [origin[0], origin[1], origin[2] + eye_height];
    let height = point[2] - eyes[2];
    let side = math::dot(flat(eyes), right);
    let [upper, middle] = p.bands;
    let edge = if height > upper {
        p.sides[0]
    } else if height >= middle {
        p.sides[1]
    } else {
        return if side >= 0.0 {
            Met::LowRight
        } else {
            Met::LowLeft
        };
    };
    if side > edge {
        Met::Right
    } else if side < -edge {
        Met::Left
    } else {
        Met::Centre
    }
}

/// The weapon a perfect parry's table column names (`skeleton::stance::
/// PERFECT`): two blades for the dual style, a staff for the staff style,
/// and one blade for every other.
pub fn parry_blades(style: Option<Style>) -> usize {
    match style {
        Some(Style::Dual) => 1,
        Some(Style::Staff) => 2,
        _ => 0,
    }
}

/// A perfect parry's weapon timer (`docs/SABER-RULES.md` 3.1): a roll of
/// `roll` between the shortest and longest of `perfect::BLOCK_WAIT_MS`
/// after a `perfect` block, else of `perfect::PARRY_WAIT_MS` (a creature's
/// good parry).
pub fn parry_wait(perfect: bool, roll: impl FnOnce(i32, i32) -> i32) -> i32 {
    parry_wait_with_rules(perfect, roll, &rules::DEFAULTS)
}

/// [`parry_wait`] reading a live [`rules::RuleBook`].
pub fn parry_wait_with_rules(
    perfect: bool,
    roll: impl FnOnce(i32, i32) -> i32,
    book: &rules::RuleBook,
) -> i32 {
    let [shortest, longest] = if perfect {
        book.duel.perfect.block_wait_ms
    } else {
        book.duel.perfect.parry_wait_ms
    };
    roll(shortest, longest)
}
