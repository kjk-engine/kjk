//! What a hit does to a craft, and how its shields get their points back.
//!
//! The shield of the side that was hit takes the damage first. The class of the
//! armour decides how much of the rest counts. That rest goes to the hull, and to
//! the part whose place was hit. These are the rules of [`PlainDamage`]. A crate can put
//! other rules in their place ([`DamageRules`]).

use sim_core::craft::Stat;
use sim_core::math::fmax;
use sim_world::craft::{CraftSystems, FittedPart};

use crate::catalog::{ShotDef, VehicleCatalog, VehicleDef};
use crate::power::{Channel, Effect, PartRules, whole};
use crate::records::{DisabledBy, ShieldSides};

/// The number of shields that a craft has at most.
pub const MOST_SIDES: usize = 4;

/// Where a shot hit a craft.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blow {
    /// In metres from the middle of the craft, along its axes.
    pub at: [f32; 3],
    /// The place in the list of hardpoints of the part that was hit.
    pub part: Option<usize>,
}

/// A hit on a craft, with everything that the rules can ask about it.
#[derive(Clone, Copy)]
pub struct Strike<'a> {
    pub catalog: &'a VehicleCatalog,
    /// What was hit.
    pub vehicle: &'a VehicleDef,
    pub shot: &'a ShotDef,
    pub blow: Blow,
    pub rules: &'a PartRules,
}

/// What a hit does to a craft. An engine has one set of these rules, and they decide
/// everything: the order of the steps, what the shields stop, and which parts break. Only
/// one crate can put others in the place of [`PlainDamage`].
///
/// The engine compares the craft before and after the hit. It tells the mods what
/// happened, and a mod's own hook can still change it (`sim_core::craft::CraftDamageHook`).
pub trait DamageRules: Send + Sync {
    /// Takes from `systems` what the hit costs. Returns how many points of damage were left
    /// when the hull had none any more.
    fn strike(&self, hit: &Strike<'_>, systems: &mut CraftSystems) -> i32;
}

/// The shield stops what it can, then the armour, and the rest goes to the hull and to the
/// part that was hit.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlainDamage;

/// The shield that the generators of a craft make on each of its sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shield {
    /// How many points a whole shield has.
    pub points: i32,
    /// How many points it gets back in a second.
    pub recharge_per_s: u32,
    /// How long after a hit it gets the first ones back.
    pub recharge_after_ms: u16,
}

/// `points` times each of `shares`, which are in thousandths.
fn part_of(points: u64, shares: [u16; 2]) -> u64 {
    (shares.iter()).fold(points, |points, share| points * u64::from(*share)) / 1_000_000
}

/// What a shield with `left` points does against `damage`. A point of the shot
/// costs the shield `share` thousandths of a point. Returns how many points the
/// shield loses and how much damage goes through.
fn stopped(left: i32, damage: u16, share: u16) -> (i32, u64) {
    let (left, damage) = (u64::try_from(left).unwrap_or(0), u64::from(damage));
    if left == 0 {
        return (0, damage);
    }
    let cost = damage * u64::from(share);
    if cost <= left * 1_000 {
        return (cost.div_ceil(1_000) as i32, 0);
    }
    (left as i32, damage - left * 1_000 / u64::from(share))
}

impl VehicleDef {
    /// How many shields the vehicle can have.
    pub fn sides(&self) -> usize {
        match self.record.shield_sides {
            ShieldSides::FrontRear => 2,
            ShieldSides::Quadrants => MOST_SIDES,
        }
    }

    /// The shield that covers the place `at` of the vehicle: 0 is the front, 1 the
    /// rear, 2 the left and 3 the right. A long ship has its left and its right
    /// along its whole length, and its front begins near the bow.
    pub fn side_of(&self, at: [f32; 3]) -> usize {
        let (low, high) = self.bounds;
        // From -1 at one end of the vehicle to 1 at the other.
        let [ahead, left] = [0, 1].map(|axis| {
            let (middle, half) = (low[axis] + high[axis], high[axis] - low[axis]);
            (at[axis] * 2.0 - middle) / fmax(half, f32::MIN_POSITIVE)
        });
        let is_across = left.abs() > ahead.abs();
        match self.record.shield_sides {
            ShieldSides::Quadrants if is_across => 2 + usize::from(left < 0.0),
            _ => usize::from(ahead < 0.0),
        }
    }

    /// Damage that began with `before` points of the hull does not leave it with fewer than
    /// `least_hull_points`. Returns whether the vehicle has such a number.
    pub fn spare_hull(&self, before: i32, systems: &mut CraftSystems) -> bool {
        let least = self.record.least_hull_points;
        systems.hull = systems.hull.max(least.min(before));
        least > 0
    }

    /// Whether a craft with these systems is out of action. Nobody can steer it or
    /// fire its guns, and other ships can dock with it.
    pub fn is_disabled(&self, systems: Option<&CraftSystems>) -> bool {
        let Some(systems) = systems.filter(|_| self.record.hull_points > 0) else {
            return false;
        };
        match self.record.disabled_by {
            DisabledBy::Hull => systems.hull <= 0,
            DisabledBy::Parts => (self.hardpoints.iter())
                .filter(|hardpoint| hardpoint.record.required)
                .all(|hardpoint| {
                    let part = systems.parts.iter().find(|p| p.hardpoint == hardpoint.id);
                    part.is_none_or(|part| part.integrity == 0)
                }),
        }
    }
}

impl VehicleCatalog {
    /// The shield of a craft with these parts. A worn generator charges more slowly,
    /// and one that does not work makes no shield. The power of the shields says how
    /// fast all of them charge.
    pub fn shield(&self, systems: &CraftSystems, rules: &PartRules) -> Shield {
        let mut all = Shield::default();
        let has_shield = |fitted: &FittedPart| {
            (self.part(fitted.part)).is_some_and(|part| part.record.shield.is_some())
        };
        if !systems.parts.iter().any(has_shield) {
            return all;
        }
        let supply = self.supply(systems, rules);
        for (nth, fitted) in systems.parts.iter().enumerate() {
            let Some(shield) = self
                .part(fitted.part)
                .and_then(|p| p.record.shield.as_ref())
            else {
                continue;
            };
            if !supply.works(nth) {
                continue;
            }
            let [part, of] = whole(fitted.integrity, rules.worn_at).map(u64::from);
            let per_s = u64::from(shield.recharge_per_s) * part / of;
            all.points = all.points.saturating_add(shield.points);
            all.recharge_per_s = all.recharge_per_s.saturating_add(per_s as u32);
            all.recharge_after_ms = all.recharge_after_ms.max(shield.recharge_after_ms);
        }
        let mut faster = supply.boosted(Channel::Shields, rules);
        if self.has_effect(systems, Effect::ShieldOvercharge) {
            faster *= rules.overcharge;
            all.recharge_after_ms = 0;
        }
        if self.has_rolls || !systems.effects.is_empty() {
            let times = |stat| self.times(systems, Some(&supply), stat, rules);
            faster *= times(Stat::ShieldRecharge);
            all.points = (all.points as f32 * times(Stat::Shield)) as i32;
        }
        all.recharge_per_s = (all.recharge_per_s as f32 * faster) as u32;
        all
    }

    /// The points of the shields after a tick of `msec` that ends at `now_ms`, and
    /// how long each of them still waits. An overcharged shield does not wait. A
    /// craft that is out of action has no shields.
    pub fn charged(
        &self,
        vehicle: &VehicleDef,
        systems: &CraftSystems,
        (now_ms, msec): (u64, u32),
        rules: &PartRules,
    ) -> ([i32; MOST_SIDES], [u16; MOST_SIDES]) {
        let mut points = [0; MOST_SIDES];
        let mut waits = [0; MOST_SIDES];
        if vehicle.is_disabled(Some(systems)) {
            return (points, waits);
        }
        let shield = self.shield(systems, rules);
        for side in 0..vehicle.sides() {
            let wait = systems.shield_wait_ms[side].min(shield.recharge_after_ms);
            let wait = u32::from(wait);
            let spare = msec.saturating_sub(wait);
            // The points come at whole moments of the clock, so nothing gets lost
            // when a tick brings less than one point.
            let until = |ms: u64| ms * u64::from(shield.recharge_per_s) / 1_000;
            let more = until(now_ms) - until(now_ms.saturating_sub(u64::from(spare)));
            let more = i32::try_from(more).unwrap_or(i32::MAX);
            points[side] = systems.shields[side]
                .saturating_add(more)
                .min(shield.points);
            waits[side] = wait.saturating_sub(msec) as u16;
        }
        (points, waits)
    }

    /// Whether a hit with `shot` takes points from the hull of `vehicle` when no shield stops it.
    pub fn can_hurt(&self, vehicle: &VehicleDef, shot: &ShotDef) -> bool {
        let [armour, hull] = self.damage_type(shot).map_or([1_000; 2], |kind| {
            let armour = kind.armour_thousandths.of(vehicle.record.armour);
            [armour, kind.hull_thousandths]
        });
        vehicle.record.hull_points > 0 && part_of(u64::from(shot.record.damage), [armour, hull]) > 0
    }

    /// A hit with `shot` on a craft takes points from its shield, its hull and its
    /// part, by the rules of the engine ([`DamageRules`]). Returns how many points of damage
    /// were left when the hull had none any more. A craft whose record has no hull points
    /// cannot be damaged.
    pub fn strike(
        &self,
        vehicle: &VehicleDef,
        systems: &mut CraftSystems,
        shot: &ShotDef,
        blow: &Blow,
        rules: &PartRules,
    ) -> i32 {
        if vehicle.record.hull_points == 0 {
            return 0;
        }
        let hit = Strike {
            catalog: self,
            vehicle,
            shot,
            blow: *blow,
            rules,
        };
        let before = systems.hull;
        let over = self.damage().strike(&hit, systems);
        match vehicle.spare_hull(before, systems) {
            true => 0,
            false => over,
        }
    }
}

impl DamageRules for PlainDamage {
    fn strike(&self, hit: &Strike<'_>, systems: &mut CraftSystems) -> i32 {
        let Strike {
            catalog,
            vehicle,
            shot,
            blow,
            rules,
        } = *hit;
        let kind = catalog.damage_type(shot);
        let [shield, armour, hull, part] = kind.map_or([1_000; 4], |kind| {
            [
                kind.shield_thousandths,
                kind.armour_thousandths.of(vehicle.record.armour),
                kind.hull_thousandths,
                kind.part_thousandths,
            ]
        });
        let side = vehicle.side_of(blow.at);
        let (lost, rest) = stopped(systems.shields[side], shot.record.damage, shield);
        systems.shields[side] -= lost;
        systems.shield_wait_ms[side] = catalog.shield(systems, rules).recharge_after_ms;
        let points = |of: u16| part_of(rest, [armour, of]);
        let hull = i32::try_from(points(hull)).unwrap_or(i32::MAX);
        let over = hull.saturating_sub(systems.hull.max(0)).max(0);
        systems.hull = systems.hull.saturating_sub(hull).max(0);
        let Some(hardpoint) = blow.part.and_then(|nth| vehicle.hardpoints.get(nth)) else {
            return over;
        };
        let fitted = (systems.parts.iter_mut()).find(|p| p.hardpoint == hardpoint.id);
        if let Some(fitted) = fitted {
            let whole = catalog
                .part(fitted.part)
                .map_or(1, |part| part.record.points);
            let share = points(part) * 1_000 / u64::from(whole.max(1));
            let share = u16::try_from(share).unwrap_or(u16::MAX);
            fitted.integrity = fitted.integrity.saturating_sub(share);
        }
        over
    }
}
