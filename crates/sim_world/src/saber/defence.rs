//! Blocking and bolt deflection leaf helpers shared by `combat_action::bolts`
//! and `sim`'s saber modules.

use sim_core::SimRng;

use crate::combat::damage::{Outcome, fighter_in_hand_with_rules, held_with_rules};
use crate::combat::fighter::Event;
use crate::combat::passive;
use crate::combat::sheet::feats;
use crate::combat::{Fighter, Missile, Sheet};
use crate::input::buttons;
use crate::location::Location;
use crate::math::{self, Vec3};
use crate::motion::MotionState;
use crate::motion::anim;

use super::duel;
use super::{Block, Blocked, Change, Hand, Kit, Move, SaberRules, SaberState, Style};

/// What is being blocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Against {
    Bolt,
    Blade,
    Thrown,
}

/// A blade holder as blocking reads it.
#[derive(Debug, Clone, Copy)]
pub struct Guard<'a> {
    pub saber: &'a SaberState,
    pub ps: &'a MotionState,
    pub weapon_wait_ms: i32,
    /// Its defence level against this (0 to 3, the deflect property
    /// already applied for bolts).
    pub level: u8,
    /// Attack held on its last command.
    pub attack_held: bool,
    /// A Force hand held out (JA's hand extends).
    pub hand_out: bool,
}

/// One of the eight deflections, the bottom one included.
#[inline]
fn power_deflecting(saber_move: Move) -> bool {
    (Move::D1_BR..=Move::D1_B_).contains(&saber_move)
}

/// Whether the blade is attacking, matching `combat::saber::power::attacking`.
#[inline]
fn power_attacking(saber_move: Move, blocked: Blocked, weapon_wait_ms: i32) -> bool {
    let reeling = saber_move.parry()
        || saber_move.broken()
        || power_deflecting(saber_move)
        || saber_move.bounce()
        || saber_move.knockaway();
    if reeling {
        return false;
    }
    saber_move.special() || (saber_move.attack() && weapon_wait_ms > 0 && blocked == Blocked::None)
}

/// Ready and facing it: the holder blocks something arriving at `point`.
#[inline]
pub fn can_block(guard: &Guard, point: Vec3, against: Against, now: u64) -> bool {
    can_block_with_rules(guard, point, against, now, &::rules::DEFAULTS)
}

/// [`can_block`] reading a live [`rules::RuleBook`].
#[inline]
pub fn can_block_with_rules(
    guard: &Guard,
    point: Vec3,
    against: Against,
    now: u64,
    book: &::rules::RuleBook,
) -> bool {
    ready(guard, now)
        && in_arc_with_rules(
            guard.ps.origin,
            guard.ps.view[1],
            guard.level,
            point,
            against,
            book,
        )
}

/// How closely the flat way to a point must line up with the facing for a
/// defence level to block it; no level, no arc.
#[inline]
fn arc_threshold(level: u8, against: Against, book: &::rules::RuleBook) -> Option<f32> {
    let defence = &book.sabers.defence;
    let arc = match level {
        0 => return None,
        1 => defence.arc[0],
        2 => defence.arc[1],
        _ => defence.arc[2],
    };
    Some(match against {
        Against::Bolt => arc,
        Against::Blade | Against::Thrown => arc - defence.against_blades,
    })
}

/// `point`, seen from above, lies inside the arc a holder at `origin`
/// facing `yaw` covers at defence `level`.
#[inline]
pub fn in_arc(origin: Vec3, yaw: f32, level: u8, point: Vec3, against: Against) -> bool {
    in_arc_with_rules(origin, yaw, level, point, against, &::rules::DEFAULTS)
}

/// [`in_arc`] reading a live [`rules::RuleBook`].
#[inline]
pub fn in_arc_with_rules(
    origin: Vec3,
    yaw: f32,
    level: u8,
    point: Vec3,
    against: Against,
    book: &::rules::RuleBook,
) -> bool {
    let Some(threshold) = arc_threshold(level, against, book) else {
        return false;
    };
    let (forward, _, _) = math::angle_vectors([0.0, yaw, 0.0]);
    math::dot(flat_way(origin, point), forward) > threshold
}

/// Whether a swinging blade from `attacker`, contacting a defender at `origin`
/// facing `yaw` at `point` moving along `direction`, enters within the front
/// block arc `threshold` (cosine of half-angle).
#[inline]
pub fn blade_arc_check(
    origin: Vec3,
    yaw: f32,
    threshold: f32,
    attacker: Vec3,
    point: Vec3,
    direction: Vec3,
    book: &::rules::RuleBook,
) -> bool {
    let (forward, _, _) = math::angle_vectors([0.0, yaw, 0.0]);
    let to_attacker = flat_way(origin, attacker);
    let dot_att = math::dot(to_attacker, forward);
    if dot_att <= book.sabers.defence.rear_floor {
        return false;
    }
    let r = book.sabers.defence.torso_radius;
    let flat_dir_len = math::flat_length(direction);
    // Vertical and steep overhead swings (such as A_T2B) are judged by the
    // attacker's direction rather than a 2D horizontal cylinder entry.
    if flat_dir_len < 0.7 || r <= 0.0 {
        return dot_att > threshold;
    }
    let dx = direction[0] / flat_dir_len;
    let dy = direction[1] / flat_dir_len;
    let mx = point[0] - origin[0];
    let my = point[1] - origin[1];
    let b = mx * dx + my * dy;
    let c = mx * mx + my * my - r * r;
    let t = if c > 0.0 && b >= 0.0 {
        0.0
    } else {
        let disc = b * b - c;
        if disc >= 0.0 { -b - disc.sqrt() } else { -b }
    };
    let ex = mx + t * dx;
    let ey = my + t * dy;
    let elen = (ex * ex + ey * ey).sqrt();
    let dot_entry = if elen > 1e-6 {
        (ex * forward[0] + ey * forward[1]) / elen
    } else {
        dot_att
    };
    0.65 * dot_att + 0.35 * dot_entry > threshold
}

/// Whether a blade swing from `attacker` hitting `origin` (facing `yaw`) at
/// `point` along `direction` lies inside the arc covered at defence `level`.
#[inline]
pub fn blade_in_arc(
    origin: Vec3,
    yaw: f32,
    level: u8,
    attacker: Vec3,
    point: Vec3,
    direction: Vec3,
) -> bool {
    blade_in_arc_with_rules(
        origin,
        yaw,
        level,
        attacker,
        point,
        direction,
        &::rules::DEFAULTS,
    )
}

/// [`blade_in_arc`] reading a live [`rules::RuleBook`].
#[inline]
pub fn blade_in_arc_with_rules(
    origin: Vec3,
    yaw: f32,
    level: u8,
    attacker: Vec3,
    point: Vec3,
    direction: Vec3,
    book: &::rules::RuleBook,
) -> bool {
    let Some(threshold) = arc_threshold(level, Against::Blade, book) else {
        return false;
    };
    blade_arc_check(origin, yaw, threshold, attacker, point, direction, book)
}

/// Whether `guard` can block a swinging blade from `attacker` entering at
/// `point` along `direction` at `now`.
#[inline]
pub fn can_block_blade_with_rules(
    guard: &Guard,
    attacker: Vec3,
    point: Vec3,
    direction: Vec3,
    now: u64,
    book: &::rules::RuleBook,
) -> bool {
    ready(guard, now)
        && blade_in_arc_with_rules(
            guard.ps.origin,
            guard.ps.view[1],
            guard.level,
            attacker,
            point,
            direction,
            book,
        )
}

/// The unit way from `from` to `to` across the floor.
#[inline]
fn flat_way(from: Vec3, to: Vec3) -> Vec3 {
    let mut way = math::sub(to, from);
    way[2] = 0.0;
    math::normalize(&mut way);
    way
}

/// The blade is free to block.
#[inline]
pub fn ready(guard: &Guard, now: u64) -> bool {
    let saber = guard.saber;
    let current = saber.current_move;
    if current.attack() {
        return false;
    }
    let swinging = anim::is_saber_swing_anim(guard.ps.torso.anim)
        && saber.blocked == Blocked::None
        && !matches!(current, Move::READY | Move::NONE)
        && !current.parry()
        && !current.reflect();
    if swinging {
        return false;
    }
    let held_back = current.broken()
        || !saber.on
        || saber.thrown.is_some()
        || saber.change == Change::Raising
        || guard.attack_held
        || power_attacking(current, saber.blocked, guard.weapon_wait_ms)
        || (current != Move::READY && saber.blocking == Block::No)
        || saber.bolt_block_until >= now
        || guard.hand_out
        || saber.hand == Hand::Knockdown;
    !held_back
}

/// The parry that meets `point`: by where it is from the eye, high or low
/// and to which side; against a bolt, the same parry's shot form.
#[inline]
pub fn parry_for(ps: &MotionState, point: Vec3, bolt: bool) -> Blocked {
    parry_for_with_rules(ps, point, bolt, &::rules::DEFAULTS)
}

/// [`parry_for`] reading a live [`rules::RuleBook`].
#[inline]
pub fn parry_for_with_rules(
    ps: &MotionState,
    point: Vec3,
    bolt: bool,
    book: &::rules::RuleBook,
) -> Blocked {
    let defence = &book.sabers.defence;
    let eye = [ps.origin[0], ps.origin[1], ps.origin[2] + ps.eye_height];
    let (_, right, _) = math::angle_vectors([0.0, ps.view[1], 0.0]);
    let side = math::dot(right, flat_way(eye, point));
    let height = point[2] - eye[2];
    let edge = if height > 0.0 {
        defence.parry_edge[0]
    } else {
        defence.parry_edge[1]
    };
    let melee = if height > -defence.parry_low {
        if side > edge {
            Blocked::UpperRight
        } else if side < -edge {
            Blocked::UpperLeft
        } else {
            Blocked::Top
        }
    } else if side >= 0.0 {
        Blocked::LowerRight
    } else {
        Blocked::LowerLeft
    };
    if !bolt {
        return melee;
    }
    match melee {
        Blocked::UpperRight => Blocked::UpperRightShot,
        Blocked::UpperLeft => Blocked::UpperLeftShot,
        Blocked::LowerRight => Blocked::LowerRightShot,
        Blocked::LowerLeft => Blocked::LowerLeftShot,
        _ => Blocked::TopShot,
    }
}

/// What a blocked bolt does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BoltFate {
    /// Destroyed (defence 1).
    Absorbed,
    /// Sent on along this unit direction, now the defender's.
    Turned(Vec3),
}

/// The level a holder blocks bolts at.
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

/// Whether a holder with `defence` and `deflect` has a non-zero chance of
/// turning a bolt.
#[inline]
pub fn can_turn_bolt(defence: u8, deflect: i8) -> bool {
    can_turn_bolt_with_rules(defence, deflect, &::rules::DEFAULTS)
}

/// [`can_turn_bolt`] reading a live [`rules::RuleBook`].
#[inline]
pub fn can_turn_bolt_with_rules(defence: u8, deflect: i8, book: &::rules::RuleBook) -> bool {
    combat_rules::deflect::can_turn_bolt_with_rules(defence, deflect, book)
}

/// A level lower while the holder rises or backs away.
#[inline]
pub fn bolt_level_now(ps: &MotionState, back: bool, level: u8) -> u8 {
    if ps.velocity[2] > 0.0 || back {
        level.saturating_sub(1)
    } else {
        level
    }
}

/// A bolt blocked at `at` by a holder at `level`, shot from `shooter`.
#[inline]
pub fn bolt(
    ps: &MotionState,
    level: u8,
    at: Vec3,
    shooter: Vec3,
    rng: &mut SimRng,
    now: u64,
) -> (BoltFate, u64) {
    bolt_with_rules(ps, level, at, shooter, rng, now, &::rules::DEFAULTS)
}

/// [`bolt`] reading a live [`rules::RuleBook`].
#[inline]
pub fn bolt_with_rules(
    ps: &MotionState,
    level: u8,
    at: Vec3,
    shooter: Vec3,
    rng: &mut SimRng,
    now: u64,
    book: &::rules::RuleBook,
) -> (BoltFate, u64) {
    let bolts = &book.sabers.bolts;
    let fate = match level {
        1 => BoltFate::Absorbed,
        0 | 2 => {
            let (forward, _, _) = math::angle_vectors(ps.view);
            BoltFate::Turned(scatter(forward, bolts.deflect_spread, rng))
        }
        _ => {
            let mut back = math::sub(shooter, at);
            math::normalize(&mut back);
            BoltFate::Turned(scatter(back, bolts.reflect_spread, rng))
        }
    };
    (fate, cooldown_with_rules(level, now, book))
}

/// When a holder at `level` that turned a bolt at `now` may turn the next.
#[inline]
pub fn cooldown(level: u8, now: u64) -> u64 {
    cooldown_with_rules(level, now, &::rules::DEFAULTS)
}

/// [`cooldown`] reading a live [`rules::RuleBook`].
#[inline]
pub fn cooldown_with_rules(level: u8, now: u64, book: &::rules::RuleBook) -> u64 {
    let bolts = &book.sabers.bolts;
    if level >= 3 {
        0
    } else {
        now + bolts.cooldown_ms - bolts.cooldown_per_level * u64::from(level)
    }
}

/// How many bolts `fighter` chose to turn within `overwhelm_ms` before `tick`.
#[inline]
pub fn bolts_turned_lately(fighter: &Fighter, tick: u64, msec: u32) -> u32 {
    bolts_turned_lately_with_rules(fighter, tick, msec, &::rules::DEFAULTS)
}

/// [`bolts_turned_lately`] reading a live [`rules::RuleBook`].
#[inline]
pub fn bolts_turned_lately_with_rules(
    fighter: &Fighter,
    tick: u64,
    msec: u32,
    book: &::rules::RuleBook,
) -> u32 {
    let within = book
        .sabers
        .bolts
        .overwhelm_ms
        .div_ceil(u64::from(msec.max(1)));
    fighter
        .newest()
        .filter(|event| {
            event.result == Outcome::Deflected && !event.wild && event.tick + within > tick
        })
        .count() as u32
}

/// Percent chance that the next bolt gets past an NPC at Jedi Defense `tier`
/// after turning `turned` bolts lately.
#[inline]
pub fn overwhelm_percent(tier: u8, turned: u32) -> u32 {
    overwhelm_percent_with_rules(tier, turned, &::rules::DEFAULTS)
}

/// [`overwhelm_percent`] reading a live [`rules::RuleBook`].
#[inline]
pub fn overwhelm_percent_with_rules(tier: u8, turned: u32, book: &::rules::RuleBook) -> u32 {
    let overwhelm = &book.sabers.bolts.overwhelm;
    let last = overwhelm.len() - 1;
    (overwhelm[usize::from(tier).min(last)] * turned).min(100)
}

/// A bolt an NPC at Jedi Defense `tier` turned along `way`, strayed by
/// `creature_spread`.
#[inline]
pub fn creature_stray(way: Vec3, tier: u8, rng: &mut SimRng) -> Vec3 {
    creature_stray_with_rules(way, tier, rng, &::rules::DEFAULTS)
}

/// [`creature_stray`] reading a live [`rules::RuleBook`].
#[inline]
pub fn creature_stray_with_rules(
    way: Vec3,
    tier: u8,
    rng: &mut SimRng,
    book: &::rules::RuleBook,
) -> Vec3 {
    let spread = &book.sabers.bolts.creature_spread;
    let last = spread.len() - 1;
    scatter(way, spread[usize::from(tier).min(last)], rng)
}

/// `way` with each component nudged by up to `spread` either side, in
/// order, then made unit again.
#[inline]
fn scatter(mut way: Vec3, spread: f32, rng: &mut SimRng) -> Vec3 {
    for component in &mut way {
        *component += rng.range(-spread, spread);
    }
    math::normalize(&mut way);
    way
}

/// Duel-mode bolt deflection rules (`docs/SABER-RULES.md` 7).
pub mod shots {
    use sim_core::SimRng;

    use crate::combat::Fighter;
    use crate::math::{self, Vec3};
    use crate::muzzle;
    use crate::saber::Kit;

    /// The blocker as a deflection's stamina price reads it.
    #[derive(Debug, Clone, Copy, Default)]
    pub struct Blocker {
        pub player: bool,
        pub speeding: bool,
        pub running: bool,
        pub airborne: bool,
        /// Walking and moving.
        pub walking: bool,
        pub broken: bool,
        pub kicking: bool,
        /// Two sabers.
        pub pair: bool,
        /// Block and attack held `perfect::HELD_LONG_MS` or more.
        pub held_long: bool,
    }

    /// Whether `fighter` has a lit lightsaber in hand that is not thrown.
    #[inline]
    pub fn lit_lightsaber(kit: &Kit, fighter: &Fighter) -> bool {
        kit.blade(fighter.hand).is_some_and(|blade| blade.saber)
            && fighter.saber.on
            && fighter.saber.thrown.is_none()
    }

    /// Whether `fighter` turns bolts under duel rules: a lit lightsaber in
    /// hand and at least the first tier of Jedi Defense.
    #[inline]
    pub fn deflects(kit: &Kit, fighter: &Fighter) -> bool {
        lit_lightsaber(kit, fighter) && kit.jedi_defense >= 1
    }

    /// Stamina required to turn a bolt before feat and deflection discounts.
    #[inline]
    pub fn cost(blocker: &Blocker, aimed: bool) -> i32 {
        cost_with_rules(blocker, aimed, &::rules::DEFAULTS)
    }

    /// [`cost`] reading a live [`rules::RuleBook`].
    #[inline]
    pub fn cost_with_rules(blocker: &Blocker, aimed: bool, book: &::rules::RuleBook) -> i32 {
        let b = &book.duel.bolts;
        let [speed, run, air, walk] = b.adds;
        let [broken, kicking, running, airborne, air_pair, held] = b.times;
        let mut cost = b.base;
        for (on, add) in [
            (blocker.speeding, speed),
            (blocker.running, run),
            (blocker.airborne, air),
            (blocker.walking, walk),
        ] {
            if on {
                cost += add;
            }
        }
        for (on, times) in [
            (blocker.broken, broken),
            (blocker.kicking, kicking),
            (blocker.running && blocker.player, running),
            (blocker.airborne && !blocker.pair, airborne),
            (blocker.airborne && blocker.pair, air_pair),
            (blocker.held_long, held),
        ] {
            if on {
                cost *= times;
            }
        }
        if aimed {
            cost *= b.aimed;
        }
        cost as i32
    }

    /// Rounding margin for a bolt arriving exactly on the edge of an arc.
    const EDGE_SLACK: f32 = 8.0 * f32::EPSILON;

    /// Whether a shooter in direction `from_shooter` lies within the arc
    /// covered by Jedi Defense `tier` around `facing`.
    #[inline]
    pub fn in_arc(tier: u8, facing: Vec3, from_shooter: Vec3) -> bool {
        in_arc_with_rules(tier, facing, from_shooter, &::rules::DEFAULTS)
    }

    /// [`in_arc`] reading a live [`rules::RuleBook`].
    #[inline]
    pub fn in_arc_with_rules(
        tier: u8,
        facing: Vec3,
        from_shooter: Vec3,
        book: &::rules::RuleBook,
    ) -> bool {
        let arc_cos = &book.duel.bolts.arc_cos;
        let Some(&cos) = usize::from(tier)
            .checked_sub(1)
            .and_then(|row| arc_cos.get(row.min(arc_cos.len() - 1)))
        else {
            return false;
        };
        let flat = |mut way: Vec3| {
            way[2] = 0.0;
            (math::normalize(&mut way) > 0.0).then_some(way)
        };
        match (flat(facing), flat(from_shooter)) {
            (Some(facing), Some(way)) => math::dot(facing, way) >= cos - EDGE_SLACK,
            _ => false,
        }
    }

    /// Vector from `origin` toward `shooter`, or opposite `velocity` when unknown.
    #[inline]
    pub fn to_shooter(origin: Vec3, shooter: Option<Vec3>, velocity: Vec3) -> Vec3 {
        shooter.map_or_else(|| math::scale(velocity, -1.0), |at| math::sub(at, origin))
    }

    /// Discounted stamina price for a deflected bolt at Jedi Defense `tier`
    /// and deflection bonus `deflect`.
    #[inline]
    pub fn bolt_price(cost: i32, tier: u8, deflect: i8) -> i32 {
        bolt_price_with_rules(cost, tier, deflect, &::rules::DEFAULTS)
    }

    /// [`bolt_price`] reading a live [`rules::RuleBook`].
    #[inline]
    pub fn bolt_price_with_rules(
        cost: i32,
        tier: u8,
        deflect: i8,
        book: &::rules::RuleBook,
    ) -> i32 {
        let b = &book.duel.bolts;
        let percent = (100 - b.tier_off * i32::from(tier) - b.deflect_off * i32::from(deflect))
            .max(b.price_least);
        ((cost * percent + 50) / 100).max(1)
    }

    /// Where a turned bolt goes.
    #[derive(Debug, Clone, Copy)]
    pub enum Aim {
        /// Toward where the player looks (`forward`), strayed by degrees.
        Crosshair { forward: Vec3, back: bool },
        /// Back at the shooter's head or chest.
        Shooter { head: bool },
        /// Wild deflection from an unblocking blade.
        Wild { way: Vec3 },
    }

    /// A way within `least..=most` degrees either side of `degrees`.
    #[inline]
    fn stray(rng: &mut SimRng, degrees: f32, [least, most]: [f32; 2]) -> f32 {
        let by = rng.range(least, most);
        if rng.below(2) == 0 {
            degrees - by
        } else {
            degrees + by
        }
    }

    /// `way` nudged by up to `spread` on each axis, made unit again.
    #[inline]
    fn spread(rng: &mut SimRng, mut way: Vec3, spread: f32) -> Vec3 {
        for component in &mut way {
            *component += rng.range(-spread, spread);
        }
        math::normalize(&mut way);
        way
    }

    /// Outgoing unit direction for a bolt turned at `at` toward `shooter`.
    #[inline]
    pub fn aim(
        aim: Aim,
        at_shooter: (Vec3, Vec3),
        meter: i32,
        swinging: bool,
        rng: &mut SimRng,
    ) -> Vec3 {
        aim_with_rules(aim, at_shooter, meter, swinging, rng, &::rules::DEFAULTS)
    }

    /// [`aim`] reading a live [`rules::RuleBook`].
    #[inline]
    pub fn aim_with_rules(
        aim: Aim,
        (at, shooter): (Vec3, Vec3),
        meter: i32,
        swinging: bool,
        rng: &mut SimRng,
        book: &::rules::RuleBook,
    ) -> Vec3 {
        let b = &book.duel.bolts;
        let [spent, full] = b.bands_scatter;
        match aim {
            Aim::Crosshair { forward, back } => {
                let [least, most, low_least, low_most] = b.scatter;
                let range = match () {
                    _ if back && meter >= full => [0.0, b.back_scatter],
                    _ if meter < spent => [low_least, low_most],
                    _ => [least, most],
                };
                let (pitch, yaw) = muzzle::aim([0.0; 3], forward);
                let turned = [stray(rng, pitch, range), stray(rng, yaw, range), 0.0];
                math::angle_vectors(turned).0
            }
            Aim::Shooter { head } => {
                let [side, below, above] = b.head;
                let mut target = shooter;
                if head {
                    let (_, yaw) = muzzle::aim(at, shooter);
                    let (_, right, _) = math::angle_vectors([0.0, yaw, 0.0]);
                    target = math::mad(target, rng.range(-side, side), right);
                    target[2] += b.head_height + rng.range(-below, above);
                } else {
                    target[2] += b.head_height * b.chest;
                }
                let mut way = math::sub(target, at);
                math::normalize(&mut way);
                let [plain, wide] = b.aimed_spread;
                let by = match () {
                    _ if meter < spent => wide,
                    _ if swinging || meter < b.aimed_from => plain,
                    _ => return way,
                };
                spread(rng, way, by)
            }
            Aim::Wild { way } => spread(rng, way, b.wild_spread),
        }
    }
}

/// Whether `fighter` has a lit lightsaber in hand that is not thrown.
#[inline]
fn saber_out(fighter: &Fighter, sheet: &Sheet) -> bool {
    Kit::of(sheet)
        .blade(fighter.hand)
        .is_some_and(|blade| blade.saber)
        && fighter.saber.on
        && fighter.saber.thrown.is_none()
}

/// Bolt deflection level for `fighter` without a lightsaber via Force
/// Deflection or Force Redirection.
#[inline]
fn bare_level(fighter: &Fighter, sheet: &Sheet, penalty: i8, book: &::rules::RuleBook) -> u8 {
    let deflect = passive::deflect_after(held_with_rules(sheet, fighter, book).deflect, penalty);
    combat_rules::deflect::force_bolt_level_with_rules(&sheet.powers, deflect, book)
}

/// Whether `fighter` could turn `bolt` at `now` under `rules`.
#[inline]
pub fn could_turn_with_rules(
    rules: SaberRules,
    fighter: &Fighter,
    sheet: &Sheet,
    bolt: &Missile,
    now: u64,
    book: &::rules::RuleBook,
) -> bool {
    if !bolt.blockable || !fighter.can_defend(now) {
        return false;
    }
    let kit = Kit::of(sheet);
    match kit
        .blade(fighter.hand)
        .filter(|_| saber_out(fighter, sheet))
    {
        Some(_) if rules.bolt_blocks() => kit.jedi_defense > 0,
        Some(blade) => can_turn_bolt_with_rules(
            kit.defence(blade),
            held_with_rules(sheet, fighter, book).deflect,
            book,
        ),
        None => bare_level(fighter, sheet, 0, book) > 0,
    }
}

/// Whether an NPC defender is overwhelmed by recent bolt deflections.
#[inline]
pub fn overwhelmed_with_rules(
    fighter: &Fighter,
    sheet: &Sheet,
    (tick, msec): (u64, u32),
    rng: &mut SimRng,
    book: &::rules::RuleBook,
) -> bool {
    let turned = bolts_turned_lately_with_rules(fighter, tick, msec, book);
    let percent = overwhelm_percent_with_rules(Kit::of(sheet).jedi_defense, turned, book);
    percent > 0 && rng.below(100) < percent
}

/// Applies NPC deflection spread to a turned bolt's `fate`.
#[inline]
pub fn creature_fate_with_rules(
    fate: BoltFate,
    sheet: &Sheet,
    rng: &mut SimRng,
    book: &::rules::RuleBook,
) -> BoltFate {
    match fate {
        BoltFate::Turned(way) => BoltFate::Turned(creature_stray_with_rules(
            way,
            Kit::of(sheet).jedi_defense,
            rng,
            book,
        )),
        BoltFate::Absorbed => BoltFate::Absorbed,
    }
}

/// Resolves a bolt deflection without a lightsaber via Force Deflection or
/// Force Redirection.
#[allow(clippy::too_many_arguments)]
fn bare_block(
    fighter: &mut Fighter,
    ps: &MotionState,
    sheet: &Sheet,
    bolt: &Missile,
    at: Vec3,
    (shooter, penalty): (Option<Vec3>, i8),
    (now, tick): (u64, u64),
    rng: &mut SimRng,
    book: &::rules::RuleBook,
) -> Option<BoltFate> {
    let deflect = passive::deflect_after(held_with_rules(sheet, fighter, book).deflect, penalty);
    let level =
        combat_rules::deflect::force_bolt_level_roll_with_rules(&sheet.powers, deflect, rng, book);
    let now_level = bolt_level_now(ps, fighter.last_command.forward < 0, level);
    let ready = !fighter.saber.floored()
        && fighter.last_command.buttons & buttons::ATTACK == 0
        && !fighter.force.hand_out(now)
        && fighter.saber.bolt_block_until < now;
    if !ready || !in_arc_with_rules(ps.origin, ps.view[1], now_level, at, Against::Bolt, book) {
        return None;
    }
    let away = shooter.unwrap_or_else(|| math::sub(math::scale(at, 2.0), ps.origin));
    let (fate, cooldown) = bolt_with_rules(ps, now_level, at, away, rng, now, book);
    fighter.saber.bolt_block_until = cooldown;
    fighter.record(Event {
        sequence: 0,
        tick,
        by: Some(bolt.owner),
        result: Outcome::Deflected,
        location: Location::None,
        damage: 0,
        weapon: Some(bolt.weapon.delivery),
        at: Some(Event::units(at)),
        visual: None,
        wild: false,
    });
    Some(fate)
}

/// Resolves a bolt deflection under Advanced duel rules.
#[allow(clippy::too_many_arguments)]
pub fn duel_bolt_block_with_rules(
    player: bool,
    fighter: &mut Fighter,
    ps: &MotionState,
    sheet: &Sheet,
    bolt: &Missile,
    at: Vec3,
    on_blade: bool,
    (shooter, penalty): (Option<Vec3>, i8),
    (now, tick): (u64, u64),
    rng: &mut SimRng,
    book: &::rules::RuleBook,
) -> Option<BoltFate> {
    let kit = Kit::of_with_rules(sheet, book);
    if !bolt.blockable || !fighter.alive() || !shots::lit_lightsaber(&kit, fighter) {
        return None;
    }
    let state = fighter.saber.duel;
    let current = fighter.saber.current_move;
    let tier = kit.jedi_defense;
    let top = feats::JEDI_DEFENSE.len() as u8;
    let top_tier = tier >= top;
    let cap = duel::cap_with_rules(sheet.level, book);
    let running = anim::is_run(ps.legs.anim);
    let moving = math::flat_length(ps.velocity) > 0.0;
    let blocker = shots::Blocker {
        player,
        speeding: fighter.force.speed_until > now,
        running,
        airborne: ps.ground.is_none(),
        walking: !running && moving,
        broken: current.broken(),
        kicking: current.kick(),
        pair: fighter.saber.style == Some(Style::Dual),
        held_long: state.aimed && now >= state.aimed_at + book.duel.perfect.held_long_ms,
    };
    let aimed = player && state.aimed;
    let deflect = fighter_in_hand_with_rules(sheet, fighter, fighter.hand, book).deflect;
    let deflect = passive::deflect_after(deflect, penalty);
    let cost = shots::bolt_price_with_rules(
        shots::cost_with_rules(&blocker, aimed, book),
        tier,
        deflect,
        book,
    );
    let left = duel::meter(fighter);
    let steady = !(current.broken() || current.kick() || fighter.saber.floored())
        && !(running && blocker.speeding);
    let (forward, ..) = math::angle_vectors(ps.view);
    let to_shooter = shots::to_shooter(ps.origin, shooter, bolt.velocity);
    let covers = shots::in_arc_with_rules(tier, forward, to_shooter, book);
    let from_ahead = shots::in_arc_with_rules(top, forward, to_shooter, book);
    let blocking = covers && left >= cost && (!player || (state.block_held && steady));
    let back = math::sub(math::scale(at, 2.0), ps.origin);
    let toward = shooter.unwrap_or(back);
    let swinging = !current.idle();
    let way = if blocking {
        duel::spend(fighter, cost.min(left), cap);
        if player {
            fighter.saber.duel.perfect_until = 0;
        }
        let aim = match (player, aimed, shooter) {
            (true, false, _) | (_, _, None) => shots::Aim::Crosshair {
                forward,
                back: fighter.last_command.forward < 0,
            },
            (true, true, Some(_)) => shots::Aim::Shooter { head: true },
            (false, _, Some(_)) => shots::Aim::Shooter { head: false },
        };
        shots::aim_with_rules(aim, (at, toward), left, swinging, rng, book)
    } else if on_blade && from_ahead {
        let [wild, master_wild] = book.duel.bolts.wild;
        let wild = if top_tier { master_wild } else { wild };
        duel::spend(fighter, wild.min(left), cap);
        let mut way = if player {
            forward
        } else {
            math::sub(toward, at)
        };
        math::normalize(&mut way);
        shots::aim_with_rules(
            shots::Aim::Wild { way },
            (at, toward),
            left,
            swinging,
            rng,
            book,
        )
    } else {
        return None;
    };
    if blocking && fighter.weapon_wait_ms <= 0 {
        let [aside, well] = book.duel.bolts.bands;
        let left = duel::meter(fighter);
        if left >= aside {
            fighter.saber.blocked = parry_for_with_rules(ps, at, left >= well, book);
        }
    }
    fighter.record(Event {
        sequence: 0,
        tick,
        by: Some(bolt.owner),
        result: Outcome::Deflected,
        location: Location::None,
        damage: 0,
        weapon: Some(bolt.weapon.delivery),
        at: Some(Event::units(at)),
        visual: None,
        wild: !blocking,
    });
    Some(BoltFate::Turned(way))
}

/// Resolves a bolt meeting `fighter` on its body or saber box under `rules`.
#[allow(clippy::too_many_arguments)]
pub fn bolt_block_with_rules(
    (rules, player): (SaberRules, bool),
    fighter: &mut Fighter,
    ps: &MotionState,
    sheet: &Sheet,
    bolt: &Missile,
    at: Vec3,
    on_blade: bool,
    (shooter, penalty): (Option<Vec3>, i8),
    (now, tick): (u64, u64),
    rng: &mut SimRng,
    book: &::rules::RuleBook,
) -> Option<BoltFate> {
    if !bolt.blockable || !fighter.can_defend(now) {
        return None;
    }
    let lit_saber = saber_out(fighter, sheet);
    if let Some(reflect) = fighter.effects.assured_deflection(now)
        && (lit_saber || !on_blade)
    {
        let away = shooter.unwrap_or_else(|| math::sub(math::scale(at, 2.0), ps.origin));
        let level = if reflect > 0 && shooter.is_some() {
            3
        } else {
            2
        };
        let (fate, _) = bolt_with_rules(ps, level, at, away, rng, now, book);
        fighter.saber.bolt_block_until = 0;
        if lit_saber && (!on_blade || fighter.weapon_wait_ms <= 0) {
            fighter.saber.blocked = parry_for_with_rules(ps, at, true, book);
        }
        fighter.record(Event {
            sequence: 0,
            tick,
            by: Some(bolt.owner),
            result: Outcome::Deflected,
            location: Location::None,
            damage: 0,
            weapon: Some(bolt.weapon.delivery),
            at: Some(Event::units(at)),
            visual: None,
            wild: false,
        });
        return Some(fate);
    }
    if !lit_saber {
        let shot = (shooter, penalty);
        return (!on_blade)
            .then(|| bare_block(fighter, ps, sheet, bolt, at, shot, (now, tick), rng, book))
            .flatten();
    }
    let kit = Kit::of(sheet);
    let blade = kit.blade(fighter.hand)?;
    let deflect = passive::deflect_after(held_with_rules(sheet, fighter, book).deflect, penalty);
    if rules.bolt_blocks() {
        let fate = duel_bolt_block_with_rules(
            player,
            fighter,
            ps,
            sheet,
            bolt,
            at,
            on_blade,
            (shooter, penalty),
            (now, tick),
            rng,
            book,
        );
        if !player && fate.is_some() {
            let level = bolt_level_roll_with_rules(kit.defence(blade), deflect, rng, book);
            let now_level = bolt_level_now(ps, fighter.last_command.forward < 0, level);
            fighter.saber.bolt_block_until = cooldown_with_rules(now_level, now, book);
        }
        return fate;
    }
    let level = bolt_level_roll_with_rules(kit.defence(blade), deflect, rng, book);
    let now_level = bolt_level_now(ps, fighter.last_command.forward < 0, level);
    let guard = Guard {
        saber: &fighter.saber,
        ps,
        weapon_wait_ms: fighter.weapon_wait_ms,
        level,
        attack_held: fighter.last_command.buttons & buttons::ATTACK != 0,
        hand_out: fighter.force.hand_out(now),
    };
    if !(on_blade || (now_level > 0 && can_block_with_rules(&guard, at, Against::Bolt, now, book)))
    {
        return None;
    }
    let away = shooter.unwrap_or_else(|| math::sub(math::scale(at, 2.0), ps.origin));
    let (fate, cooldown) = bolt_with_rules(ps, now_level, at, away, rng, now, book);
    fighter.saber.bolt_block_until = cooldown;
    if !on_blade || fighter.weapon_wait_ms <= 0 {
        fighter.saber.blocked = parry_for_with_rules(ps, at, true, book);
    }
    fighter.record(Event {
        sequence: 0,
        tick,
        by: Some(bolt.owner),
        result: Outcome::Deflected,
        location: Location::None,
        damage: 0,
        weapon: Some(bolt.weapon.delivery),
        at: Some(Event::units(at)),
        visual: None,
        wild: false,
    });
    Some(fate)
}
