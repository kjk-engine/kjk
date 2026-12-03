//! Blocking with the blade: whether a holder is ready to block and the
//! thing comes from inside its arc (a defence level's arc, narrower
//! against blades and thrown sabers than against bolts), which of the five
//! parries meets a point, and what a blocked bolt does (destroyed at
//! defence 1, sent on roughly where the holder looks at 0 and 2, back at
//! its shooter at 3 and above), with the cooldown before the body blocks
//! another.

use crate::combat::Fighter;
use crate::combat::fighter::Outcome;
use crate::math::{self, Vec3};
use crate::motion::{Anim, MotionState};
use crate::rng::SimRng;

use super::power;
use super::{Blocked, Change, Hand, Move, SaberState};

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

/// Ready and facing it: the holder blocks something arriving at `point`.
pub fn can_block(guard: &Guard, point: Vec3, against: Against, now: u64) -> bool {
    can_block_with_rules(guard, point, against, now, &rules::DEFAULTS)
}

/// [`can_block`] reading a live [`rules::RuleBook`].
pub fn can_block_with_rules(
    guard: &Guard,
    point: Vec3,
    against: Against,
    now: u64,
    book: &rules::RuleBook,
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
fn arc_threshold(level: u8, against: Against, book: &rules::RuleBook) -> Option<f32> {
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
pub fn in_arc(origin: Vec3, yaw: f32, level: u8, point: Vec3, against: Against) -> bool {
    in_arc_with_rules(origin, yaw, level, point, against, &rules::DEFAULTS)
}

/// [`in_arc`] reading a live [`rules::RuleBook`].
pub fn in_arc_with_rules(
    origin: Vec3,
    yaw: f32,
    level: u8,
    point: Vec3,
    against: Against,
    book: &rules::RuleBook,
) -> bool {
    let Some(threshold) = arc_threshold(level, against, book) else {
        return false;
    };
    let (forward, _, _) = math::angle_vectors([0.0, yaw, 0.0]);
    math::dot(flat_way(origin, point), forward) > threshold
}

/// The unit way from `from` to `to` across the floor.
fn flat_way(from: Vec3, to: Vec3) -> Vec3 {
    let mut way = math::sub(to, from);
    way[2] = 0.0;
    math::normalize(&mut way);
    way
}

/// The blade is free to block: not attacking or about to, not swinging
/// an animation of its own, lit and in hand, the weapon not being raised,
/// the move one that blocks, and the holder neither on the bolt cooldown,
/// holding a hand out nor knocked down.
pub fn ready(guard: &Guard, now: u64) -> bool {
    let saber = guard.saber;
    let current = saber.current_move;
    if current.attack() {
        return false;
    }
    let swinging = guard
        .ps
        .torso
        .anim
        .between(Anim::BOTH_A1_T__B_, Anim::BOTH_H1_S1_BR)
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
        || power::attacking(current, saber.blocked, guard.weapon_wait_ms)
        || (current != Move::READY && saber.blocking == super::Block::No)
        || saber.bolt_block_until >= now
        || guard.hand_out
        || saber.hand == Hand::Knockdown;
    !held_back
}

/// The parry that meets `point`: by where it is from the eye, high or low
/// and to which side (the sides open wider below the eye than above it);
/// against a bolt, the same parry's shot form.
pub fn parry_for(ps: &MotionState, point: Vec3, bolt: bool) -> Blocked {
    parry_for_with_rules(ps, point, bolt, &rules::DEFAULTS)
}

/// [`parry_for`] reading a live [`rules::RuleBook`].
pub fn parry_for_with_rules(
    ps: &MotionState,
    point: Vec3,
    bolt: bool,
    book: &rules::RuleBook,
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

/// The level a holder blocks bolts at: its defence, raised a level for
/// every whole stretch of the deflect property, from none to the top.
pub fn bolt_level(defence: u8, deflect: i8) -> u8 {
    bolt_level_with_rules(defence, deflect, &rules::DEFAULTS)
}

/// [`bolt_level`] reading a live [`rules::RuleBook`].
pub fn bolt_level_with_rules(defence: u8, deflect: i8, book: &rules::RuleBook) -> u8 {
    let level = i32::from(defence) + i32::from(deflect) / book.sabers.bolts.deflect_per_level;
    level.clamp(0, 3) as u8
}

/// Like `bolt_level`, turning any remainder out of `bolts::DEFLECT_PER_LEVEL`
/// into a proportional chance to shift the bolt level by 1 (`authority` stream).
pub fn bolt_level_roll(defence: u8, deflect: i8, rng: &mut SimRng) -> u8 {
    bolt_level_roll_with_rules(defence, deflect, rng, &rules::DEFAULTS)
}

/// [`bolt_level_roll`] reading a live [`rules::RuleBook`].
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
/// turning a bolt (`bolt_level_roll` can return 1 or more).
pub fn can_turn_bolt(defence: u8, deflect: i8) -> bool {
    can_turn_bolt_with_rules(defence, deflect, &rules::DEFAULTS)
}

/// [`can_turn_bolt`] reading a live [`rules::RuleBook`].
pub fn can_turn_bolt_with_rules(defence: u8, deflect: i8, book: &rules::RuleBook) -> bool {
    i32::from(defence) * book.sabers.bolts.deflect_per_level + i32::from(deflect) > 0
}

/// A level lower while the holder rises or backs away.
pub fn bolt_level_now(ps: &MotionState, back: bool, level: u8) -> u8 {
    if ps.velocity[2] > 0.0 || back {
        level.saturating_sub(1)
    } else {
        level
    }
}

/// A bolt blocked at `at` by a holder at `level`, shot from `shooter`:
/// where it goes, and when the holder's bolt cooldown ends (0 at the top
/// level, which has none).
pub fn bolt(
    ps: &MotionState,
    level: u8,
    at: Vec3,
    shooter: Vec3,
    rng: &mut SimRng,
    now: u64,
) -> (BoltFate, u64) {
    bolt_with_rules(ps, level, at, shooter, rng, now, &rules::DEFAULTS)
}

/// [`bolt`] reading a live [`rules::RuleBook`].
pub fn bolt_with_rules(
    ps: &MotionState,
    level: u8,
    at: Vec3,
    shooter: Vec3,
    rng: &mut SimRng,
    now: u64,
    book: &rules::RuleBook,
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

/// When a holder at `level` that turned a bolt at `now` may turn the next:
/// at once at the top level, else after `bolts::COOLDOWN_MS`, shorter a level.
pub fn cooldown(level: u8, now: u64) -> u64 {
    cooldown_with_rules(level, now, &rules::DEFAULTS)
}

/// [`cooldown`] reading a live [`rules::RuleBook`].
pub fn cooldown_with_rules(level: u8, now: u64, book: &rules::RuleBook) -> u64 {
    let bolts = &book.sabers.bolts;
    if level >= 3 {
        0
    } else {
        now + bolts.cooldown_ms - bolts.cooldown_per_level * u64::from(level)
    }
}

/// How many bolts `fighter` chose to turn within `bolts::OVERWHELM_MS`
/// before tick `tick`, each tick lasting `msec`. A bolt that only met a
/// blade which was not blocking (`Event::wild`) is not counted. Only the
/// fighter's last few events are kept (`fighter::EVENTS`), so the count
/// stops there.
pub fn bolts_turned_lately(fighter: &Fighter, tick: u64, msec: u32) -> u32 {
    bolts_turned_lately_with_rules(fighter, tick, msec, &rules::DEFAULTS)
}

/// [`bolts_turned_lately`] reading a live [`rules::RuleBook`].
pub fn bolts_turned_lately_with_rules(
    fighter: &Fighter,
    tick: u64,
    msec: u32,
    book: &rules::RuleBook,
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

/// The chance, in percent, that the next bolt gets past an NPC whose Jedi
/// Defense feat stands at `tier` after it turned `turned` bolts lately
/// (`bolts::OVERWHELM`, one step for each bolt).
pub fn overwhelm_percent(tier: u8, turned: u32) -> u32 {
    overwhelm_percent_with_rules(tier, turned, &rules::DEFAULTS)
}

/// [`overwhelm_percent`] reading a live [`rules::RuleBook`].
pub fn overwhelm_percent_with_rules(tier: u8, turned: u32, book: &rules::RuleBook) -> u32 {
    let overwhelm = &book.sabers.bolts.overwhelm;
    let last = overwhelm.len() - 1;
    (overwhelm[usize::from(tier).min(last)] * turned).min(100)
}

/// A bolt an NPC whose Jedi Defense feat stands at `tier` turned along
/// `way`, strayed by its `bolts::CREATURE_SPREAD`.
pub fn creature_stray(way: Vec3, tier: u8, rng: &mut SimRng) -> Vec3 {
    creature_stray_with_rules(way, tier, rng, &rules::DEFAULTS)
}

/// [`creature_stray`] reading a live [`rules::RuleBook`].
pub fn creature_stray_with_rules(
    way: Vec3,
    tier: u8,
    rng: &mut SimRng,
    book: &rules::RuleBook,
) -> Vec3 {
    let spread = &book.sabers.bolts.creature_spread;
    let last = spread.len() - 1;
    scatter(way, spread[usize::from(tier).min(last)], rng)
}

/// `way` with each component nudged by up to `spread` either side, in
/// order, then made unit again.
fn scatter(mut way: Vec3, spread: f32, rng: &mut SimRng) -> Vec3 {
    for component in &mut way {
        *component += rng.range(-spread, spread);
    }
    math::normalize(&mut way);
    way
}
