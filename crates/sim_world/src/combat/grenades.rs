//! Grenade physics, flight, throw, and blast metadata.

use crate::math::DetFloat as _;
use sim_core::wire::{ByteReader, DecodeError, Writer};

use crate::combat::items::{self, Carried, KINDS, Pack, Use};
use crate::combat::passive;
use crate::combat::sheet::Sheet;

pub const PRIME_MS: u64 = rules::grenades::throw::PRIME_MS;
pub const CHARGE_MS: u64 = rules::grenades::throw::CHARGE_MS;
pub const MIN_STRENGTH: f32 = rules::grenades::throw::MIN_STRENGTH;
pub const SPEED: f32 = rules::grenades::throw::SPEED;
pub const LIFT: f32 = rules::grenades::throw::LIFT;
pub const LOB_DEGREES: f32 = rules::grenades::throw::LOB_DEGREES;
pub const MUZZLE: [f32; 3] = rules::grenades::throw::MUZZLE;
pub const FUSE_MS: u64 = rules::grenades::flight::FUSE_MS;
pub const BOUNCE: f32 = rules::grenades::flight::BOUNCE;
pub const REST_SPEED: f32 = rules::grenades::flight::REST_SPEED;
pub const REFIRE_MS: i32 = rules::grenades::throw::REFIRE_MS;
pub const RADIUS: f32 = rules::grenades::blast::RADIUS_M / collision::UNIT;
pub const HALF_SIZE: f32 = rules::grenades::throw::HALF_SIZE;

/// What a blast does to whom it catches beyond its damage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secondary {
    None,
    Held(u64),
    Fear(u64),
    Knockdown,
    Poison {
        points: u8,
        every_ms: u64,
        for_ms: u64,
    },
    Weaken {
        points: u8,
        for_ms: u64,
    },
}

/// A kind of grenade's blast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effect {
    pub points: u16,
    pub droid_points: u16,
    pub damage_type: u8,
    pub dc: Option<u8>,
    pub save_index: u8,
    pub save_halves: bool,
    pub secondary: Secondary,
    pub save_spares: bool,
}

pub fn effect(row: u16) -> Option<Effect> {
    effect_with_rules(row, &rules::DEFAULTS)
}

pub fn effect_with_rules(row: u16, book: &rules::RuleBook) -> Option<Effect> {
    use crate::combat::spells::*;
    let row = match row {
        ITEM_ABILITY_GRENADE_LAUNCHED_FRAGMENTATION => ITEM_ABILITY_GRENADE_FRAGMENTATION,
        ITEM_ABILITY_GRENADE_LAUNCHED_STUN => ITEM_ABILITY_GRENADE_STUN,
        ITEM_ABILITY_GRENADE_LAUNCHED_THERMAL_DETONATOR => ITEM_ABILITY_GRENADE_THERMAL_DETONATOR,
        ITEM_ABILITY_GRENADE_LAUNCHED_POISON => ITEM_ABILITY_GRENADE_POISON,
        ITEM_ABILITY_GRENADE_LAUNCHED_ADHESIVE => ITEM_ABILITY_GRENADE_ADHESIVE,
        ITEM_ABILITY_GRENADE_LAUNCHED_CRYOBAN => ITEM_ABILITY_GRENADE_CRYOBAN,
        ITEM_ABILITY_GRENADE_LAUNCHED_FIRE => ITEM_ABILITY_GRENADE_FIRE,
        ITEM_ABILITY_GRENADE_LAUNCHED_ION => ITEM_ABILITY_GRENADE_ION,
        ITEM_ABILITY_GRENADE_LAUNCHED_SONIC => ITEM_ABILITY_GRENADE_SONIC,
        ITEM_ABILITY_GRENADE_LAUNCHED_SONIC_2 => ITEM_ABILITY_GRENADE_SONIC_2,
        ITEM_ABILITY_GRENADE_LAUNCHED_SONIC_3 => ITEM_ABILITY_GRENADE_SONIC_3,
        row => row,
    };
    let blast = |points: u16, damage_type: u8, secondary: Secondary| Effect {
        points,
        droid_points: points,
        damage_type,
        dc: Some(book.grenades.blast.dc),
        save_index: 1,
        save_halves: true,
        secondary,
        save_spares: true,
    };
    Some(match row {
        ITEM_ABILITY_GRENADE_FRAGMENTATION => {
            blast(book.grenades.fragmentation.points, 1, Secondary::None)
        }
        ITEM_ABILITY_GRENADE_STUN => Effect {
            save_index: 2,
            save_halves: false,
            ..blast(0, 0, Secondary::Held(book.grenades.stun.hold_ms))
        },
        ITEM_ABILITY_GRENADE_THERMAL_DETONATOR => Effect {
            save_spares: false,
            ..blast(
                book.grenades.thermal_detonator.points,
                12,
                Secondary::Knockdown,
            )
        },
        ITEM_ABILITY_GRENADE_POISON => {
            let p = &book.grenades.poison;
            Effect {
                dc: Some(p.dc),
                save_index: 0,
                save_halves: false,
                ..blast(
                    0,
                    0,
                    Secondary::Poison {
                        points: p.points,
                        every_ms: p.every_ms,
                        for_ms: p.for_ms,
                    },
                )
            }
        }
        ITEM_ABILITY_GRENADE_SONIC => {
            let s = &book.grenades.sonic;
            Effect {
                save_index: 2,
                ..blast(
                    s.points,
                    10,
                    Secondary::Weaken {
                        points: s.dex,
                        for_ms: s.for_ms,
                    },
                )
            }
        }
        ITEM_ABILITY_GRENADE_SONIC_2 => {
            let s = &book.grenades.sonic;
            Effect {
                save_index: 2,
                ..blast(
                    s.points_2,
                    10,
                    Secondary::Weaken {
                        points: s.dex_2,
                        for_ms: s.for_ms,
                    },
                )
            }
        }
        ITEM_ABILITY_GRENADE_SONIC_3 => {
            let s = &book.grenades.sonic;
            Effect {
                save_index: 2,
                ..blast(
                    s.points_3,
                    10,
                    Secondary::Weaken {
                        points: s.dex_3,
                        for_ms: s.for_ms,
                    },
                )
            }
        }
        ITEM_ABILITY_GRENADE_ADHESIVE => Effect {
            dc: None,
            save_halves: false,
            save_spares: false,
            ..blast(0, 0, Secondary::Held(book.grenades.adhesive.hold_ms))
        },
        ITEM_ABILITY_GRENADE_CRYOBAN => {
            let c = &book.grenades.cryoban;
            blast(c.points, 5, Secondary::Held(c.hold_ms))
        }
        ITEM_ABILITY_GRENADE_FIRE => blast(
            book.grenades.fire.points,
            8,
            Secondary::Fear(book.grenades.fire.fear_ms),
        ),
        ITEM_ABILITY_GRENADE_ION => {
            let i = &book.grenades.ion;
            Effect {
                droid_points: i.droid_points,
                ..blast(i.points, 11, Secondary::None)
            }
        }
        _ => return None,
    })
}

const LAUNCHED: [(u16, u16); 11] = {
    use crate::combat::spells::*;
    [
        (
            ITEM_ABILITY_GRENADE_FRAGMENTATION,
            ITEM_ABILITY_GRENADE_LAUNCHED_FRAGMENTATION,
        ),
        (
            ITEM_ABILITY_GRENADE_STUN,
            ITEM_ABILITY_GRENADE_LAUNCHED_STUN,
        ),
        (
            ITEM_ABILITY_GRENADE_THERMAL_DETONATOR,
            ITEM_ABILITY_GRENADE_LAUNCHED_THERMAL_DETONATOR,
        ),
        (
            ITEM_ABILITY_GRENADE_POISON,
            ITEM_ABILITY_GRENADE_LAUNCHED_POISON,
        ),
        (
            ITEM_ABILITY_GRENADE_SONIC,
            ITEM_ABILITY_GRENADE_LAUNCHED_SONIC,
        ),
        (
            ITEM_ABILITY_GRENADE_ADHESIVE,
            ITEM_ABILITY_GRENADE_LAUNCHED_ADHESIVE,
        ),
        (
            ITEM_ABILITY_GRENADE_CRYOBAN,
            ITEM_ABILITY_GRENADE_LAUNCHED_CRYOBAN,
        ),
        (
            ITEM_ABILITY_GRENADE_FIRE,
            ITEM_ABILITY_GRENADE_LAUNCHED_FIRE,
        ),
        (ITEM_ABILITY_GRENADE_ION, ITEM_ABILITY_GRENADE_LAUNCHED_ION),
        (
            ITEM_ABILITY_GRENADE_SONIC_2,
            ITEM_ABILITY_GRENADE_LAUNCHED_SONIC_2,
        ),
        (
            ITEM_ABILITY_GRENADE_SONIC_3,
            ITEM_ABILITY_GRENADE_LAUNCHED_SONIC_3,
        ),
    ]
};

#[inline]
pub fn launched(row: u16) -> u16 {
    LAUNCHED
        .iter()
        .find(|(thrown, _)| *thrown == row)
        .map_or(row, |&(_, launched)| launched)
}

#[inline]
pub fn needs_launcher(row: u16) -> bool {
    use crate::combat::spells::*;
    matches!(
        row,
        ITEM_ABILITY_ROCKET_EXPLOSIVE
            | ITEM_ABILITY_ROCKET_PIERCING
            | ITEM_ABILITY_ROCKET_POISON
            | ITEM_ABILITY_ROCKET_ION
            | ITEM_ABILITY_ROCKET_PLASMA
            | ITEM_ABILITY_ROCKET_CONCUSSION
            | ITEM_ABILITY_DART_POISON
            | ITEM_ABILITY_DART_KYBER
            | ITEM_ABILITY_DART_PARALYSIS
            | ITEM_ABILITY_DART_TRANQUILIZER
            | ITEM_ABILITY_DART_LAWN
    )
}

#[inline]
pub fn is_grenade(row: u16) -> bool {
    is_grenade_with_rules(row, &rules::DEFAULTS)
}

#[inline]
pub fn is_grenade_with_rules(row: u16, book: &rules::RuleBook) -> bool {
    effect_with_rules(row, book).is_some() || needs_launcher(row)
}

#[inline]
pub fn homing(row: u16) -> bool {
    needs_launcher(row) || LAUNCHED.iter().any(|&(_, launched)| launched == row)
}

pub fn usable(items: &[Option<Carried>; KINDS], launcher: bool) -> [Option<Carried>; KINDS] {
    items.map(|carried| carried.filter(|carried| launcher || !needs_launcher(carried.row)))
}

pub const LAUNCH_REACH: f32 = rules::grenades::launched::REACH_M / collision::UNIT;

#[inline]
pub fn strength(held_ms: u64) -> f32 {
    strength_with_rules(held_ms, &rules::DEFAULTS)
}

#[inline]
pub fn strength_with_rules(held_ms: u64, book: &rules::RuleBook) -> f32 {
    let t = &book.grenades.throw;
    let charged = held_ms.saturating_sub(t.prime_ms).min(t.charge_ms);
    (charged as f32 / t.charge_ms as f32).fmax(t.min_strength)
}

#[inline]
pub fn primed(held_ms: u64) -> bool {
    primed_with_rules(held_ms, &rules::DEFAULTS)
}

#[inline]
pub fn primed_with_rules(held_ms: u64, book: &rules::RuleBook) -> bool {
    held_ms >= book.grenades.throw.prime_ms
}

pub fn hold_ms(strength: f32) -> u64 {
    hold_ms_with_rules(strength, &rules::DEFAULTS)
}

pub fn hold_ms_with_rules(strength: f32, book: &rules::RuleBook) -> u64 {
    let t = &book.grenades.throw;
    let charge = (strength.clamp(0.0, 1.0) * t.charge_ms as f32) as u64;
    t.prime_ms + charge.clamp(1, t.charge_ms)
}

pub fn lob_strength(distance: f32) -> f32 {
    lob_strength_with_rules(distance, &rules::DEFAULTS)
}

pub fn lob_strength_with_rules(distance: f32, book: &rules::RuleBook) -> f32 {
    let t = &book.grenades.throw;
    let (forward, ..) = crate::math::angle_vectors([-t.lob_degrees, 0.0, 0.0]);
    let steep = forward[2] / forward[0];
    let g = book.movement.air.gravity;
    let d = distance.fmax(1.0);
    let root = (t.lift * t.lift * d * d + 2.0 * g * d * d * d * steep).sqrt();
    let flat = g * d * d / (t.lift * d + root);
    (flat / (t.speed * forward[0])).clamp(t.min_strength, 1.0)
}

pub fn lob_seconds(velocity_up: f32, drop: f32) -> f32 {
    lob_seconds_with_rules(velocity_up, drop, &rules::DEFAULTS)
}

pub fn lob_seconds_with_rules(velocity_up: f32, drop: f32, book: &rules::RuleBook) -> f32 {
    let g = book.movement.air.gravity;
    (velocity_up + (velocity_up * velocity_up + 2.0 * g * drop.fmax(0.0)).sqrt()) / g
}

pub fn reflex(target: &Sheet, dc: u8, d20: i32) -> bool {
    reflex_with_rules(target, dc, d20, &rules::DEFAULTS)
}

pub fn reflex_with_rules(target: &Sheet, dc: u8, d20: i32, book: &rules::RuleBook) -> bool {
    let bonus = target.save(1) + passive::grenade_save_bonus_with_rules(&target.feats, book);
    crate::combat::check(d20, bonus, i32::from(dc))
}

pub fn save_with_rules(target: &Sheet, effect: &Effect, d20: i32, book: &rules::RuleBook) -> bool {
    let Some(base_dc) = effect.dc else {
        return false;
    };
    let ud_tier = passive::best_tier(&target.feats, &crate::combat::sheet::feats::UNCANNY_DODGE);
    let dc_drop = if effect.save_index != 0 && ud_tier > 0 {
        i32::from(book.grenades.blast.uncanny_dodge_dc[(ud_tier - 1).min(1)])
    } else {
        0
    };
    let dc = i32::from(base_dc) - dc_drop;
    crate::combat::check(d20, target.save(usize::from(effect.save_index)), dc)
}

#[inline]
pub fn bounce(velocity: [f32; 3], normal: [f32; 3]) -> Option<[f32; 3]> {
    bounce_with_rules(velocity, normal, &rules::DEFAULTS)
}

#[inline]
pub fn bounce_with_rules(
    velocity: [f32; 3],
    normal: [f32; 3],
    book: &rules::RuleBook,
) -> Option<[f32; 3]> {
    let f = &book.grenades.flight;
    crate::math::bounce(velocity, normal, f.bounce, f.rest_speed, f.floor)
}

/// A grenade in flight (a `Missile` carries one): its row, and whether it rests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lob {
    pub row: u16,
    pub resting: bool,
}

impl Lob {
    pub const BLANK: Lob = Lob {
        row: 0,
        resting: false,
    };

    pub fn encode(&self, out: &mut Writer) {
        out.u16(self.row);
        out.u8(u8::from(self.resting));
    }

    pub fn decode(input: &mut ByteReader) -> Result<Lob, DecodeError> {
        let row = input.u16()?;
        let at = input.at();
        let resting = match input.u8()? {
            0 => false,
            1 => true,
            _ => return Err(input.invalid("resting flag", at)),
        };
        Ok(Lob { row, resting })
    }
}

pub fn pull(
    pack: &mut Pack,
    (items, picked): (&[Option<Carried>; KINDS], Option<u16>),
    timer_ms: i32,
    held: bool,
    now: u64,
) -> Option<(Carried, f32)> {
    pull_with_rules(pack, (items, picked), timer_ms, held, now, &rules::DEFAULTS)
}

pub fn pull_with_rules(
    pack: &mut Pack,
    (items, picked): (&[Option<Carried>; KINDS], Option<u16>),
    timer_ms: i32,
    held: bool,
    now: u64,
    book: &rules::RuleBook,
) -> Option<(Carried, f32)> {
    let grenade = |u| u == Use::Grenade;
    let thrown = |row: u16| items::use_of_with_rules(row, book).is_some_and(Use::thrown);
    let unthrowable = |row: u16| thrown(row) && pack.left_of(items, row).is_none();
    if pack.queued.is_some_and(unthrowable) {
        pack.queued = None;
        pack.charging_from = None;
        if held {
            pack.charge_off = true;
        }
    }
    if pack.charge_off {
        pack.charge_off = held;
        return None;
    }
    match pack.charging_from {
        Some(_) if held => None,
        Some(from) if !primed_with_rules(now.saturating_sub(from), book) => {
            pack.charging_from = None;
            if pack.queued.is_some_and(thrown) {
                pack.queued = None;
            }
            None
        }
        Some(from) => {
            pack.charging_from = None;
            let chosen = pack
                .queued
                .filter(|row| thrown(*row))
                .and_then(|row| pack.left_of(items, row));
            if chosen.is_some() {
                pack.queued = None;
            }
            let (at, kind) = chosen
                .or_else(|| {
                    picked
                        .and_then(|row| pack.left_of(items, row))
                        .filter(|(_, kind)| grenade(kind.kind()))
                })
                .or_else(|| pack.next(items, grenade))?;
            pack.spend(at, kind.row, now);
            Some((kind, strength_with_rules(now.saturating_sub(from), book)))
        }
        None => {
            if held
                && timer_ms <= 0
                && (pack.next(items, grenade).is_some()
                    || pack
                        .queued
                        .is_some_and(|row| thrown(row) && pack.left_of(items, row).is_some()))
            {
                pack.charging_from = Some(now);
            }
            None
        }
    }
}

/// The grenade that a thrower in a held scene throws without carrying it.
/// This is the kind its script's talent chose (`Pack::queued`), when that
/// kind is a grenade and the thrower carries none of it. KOTOR's scene
/// thrower throws the talent's grenade whether or not it carries one. The
/// Sith trooper in the Endar Spire's cutscene (`k_pend_cut2_3`) carries
/// none. The answer is None outside a held scene and for a kind the thrower
/// carries.
pub fn unheld_with_rules(
    pack: &Pack,
    items: &[Option<Carried>; KINDS],
    scene_throw: bool,
    book: &rules::RuleBook,
) -> Option<u16> {
    pack.queued
        .filter(|_| scene_throw)
        .filter(|&row| items::use_of_with_rules(row, book) == Some(Use::Grenade))
        .filter(|&row| pack.left_of(items, row).is_none())
}

/// `pull_with_rules` for a thrower in a held scene that carries none of
/// `row`, the grenade its script's talent chose (`unheld_with_rules`). The
/// charge and the release work as they do in `pull_with_rules`. The release
/// throws `row` and spends nothing from the pack.
pub fn pull_unheld(
    pack: &mut Pack,
    row: u16,
    timer_ms: i32,
    held: bool,
    now: u64,
    book: &rules::RuleBook,
) -> Option<(Carried, f32)> {
    if pack.charge_off {
        pack.charge_off = held;
        return None;
    }
    match pack.charging_from {
        Some(_) if held => None,
        Some(from) if !primed_with_rules(now.saturating_sub(from), book) => {
            pack.charging_from = None;
            pack.queued = None;
            None
        }
        Some(from) => {
            pack.charging_from = None;
            pack.queued = None;
            pack.last = (row, now);
            Some((
                Carried { row, count: 1 },
                strength_with_rules(now.saturating_sub(from), book),
            ))
        }
        None => {
            if held && timer_ms <= 0 {
                pack.charging_from = Some(now);
            }
            None
        }
    }
}
