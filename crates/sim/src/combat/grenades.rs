//! Grenades (`docs/COMBAT.md`): JA's thermal
//! detonator physics, KOTOR's effects. A character holds the grenade button
//! to prime the grenade (`PRIME_MS`) and then to charge a throw (JA:
//! strength = time held since it was primed / `CHARGE_MS`, within
//! `MIN_STRENGTH` and 1) and lets go to throw the first kind it still
//! carries. Letting go before the grenade is primed throws nothing. The
//! throw: `SPEED` × the strength along its view, `LIFT` more upward, from
//! its muzzle point (`MUZZLE`); it falls with gravity, bounces off walls and
//! floors keeping `BOUNCE` of its speed and comes to rest when slow on a
//! floor, and goes off `FUSE_MS` after the throw (JA's fuse and its
//! warning) or at once on touching a body (`rules::grenades`).
//!
//! The blast is KOTOR's: its row's impact script (`k_sup_grenade`) cast
//! where it bursts wherever the level has it (`world`); where no script can
//! run, `effect` stands in for it with the numbers the items' descriptions
//! give: everyone within `RADIUS` in its line of sight, the thrower too, takes
//! its damage of its type through the pipeline (`damage::Source::Blast`:
//! guards, friendly fire's area rule), halved by a Reflex save against its
//! DC; a save also spares its secondary effect where KOTOR says so. Stuns,
//! paralysis and entanglement are C11's holds, as the Force's are: their
//! own time, a Reflex save each round, a second of immunity after.

use crate::combat::Fighter;
use crate::combat::items::{self, Carried, Course, KINDS, Pack, Poisoned, Use};
use crate::combat::passive;
use crate::combat::sheet::{Ability, Sheet};
use crate::snapshot::SimId;
use crate::wire::{DecodeError, Reader, Writer};

/// How long the button is held before the grenade is primed (ms). A
/// release before that throws nothing, and the charge is counted from it.
pub const PRIME_MS: u64 = rules::grenades::throw::PRIME_MS;
/// The longest charge (ms) and the weakest throw (JA's thermal).
pub const CHARGE_MS: u64 = rules::grenades::throw::CHARGE_MS;
pub const MIN_STRENGTH: f32 = rules::grenades::throw::MIN_STRENGTH;
/// Throw speed at full strength, and the lift every throw gets (units/s).
pub const SPEED: f32 = rules::grenades::throw::SPEED;
pub const LIFT: f32 = rules::grenades::throw::LIFT;
/// How far up a mind's lob goes (degrees).
pub const LOB_DEGREES: f32 = rules::grenades::throw::LOB_DEGREES;
/// Where it leaves the hand: units forward, right and up of the eye.
pub const MUZZLE: [f32; 3] = rules::grenades::throw::MUZZLE;
/// From the throw to the blast (ms).
pub const FUSE_MS: u64 = rules::grenades::flight::FUSE_MS;
/// What a bounce keeps of the speed, and below what speed (units/s) on a
/// floor (`rules::grenades::flight::FLOOR`) it rests.
pub const BOUNCE: f32 = rules::grenades::flight::BOUNCE;
pub const REST_SPEED: f32 = rules::grenades::flight::REST_SPEED;
/// The weapon timer a throw takes (ms; JA's thermal refire).
pub const REFIRE_MS: i32 = rules::grenades::throw::REFIRE_MS;
/// KOTOR's blast radius, in units.
pub const RADIUS: f32 = rules::grenades::blast::RADIUS_M / collision::UNIT;
/// The box a grenade flies as: this many units either side.
pub const HALF_SIZE: f32 = rules::grenades::throw::HALF_SIZE;

/// What a blast does to whom it catches beyond its damage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secondary {
    None,
    /// Cannot act: stun, paralysis, entanglement (ms asked; C11 holds it).
    Held(u64),
    /// Horrified (Plasma grenade, 2 s on failed Reflex save).
    Fear(u64),
    /// Knocked down (JA's knockdown).
    Knockdown,
    /// Poisoned: `points` every `every_ms` for `for_ms`.
    Poison {
        points: u8,
        every_ms: u64,
        for_ms: u64,
    },
    /// Its DEX lowered by `points` for `for_ms`.
    Weaken {
        points: u8,
        for_ms: u64,
    },
}

/// A kind of grenade's blast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effect {
    /// Whole points of `damage_type` (a `sheet::DAMAGE_TYPES` row), and
    /// on droids, if different.
    pub points: u16,
    pub droid_points: u16,
    pub damage_type: u8,
    /// The saving throw's base DC; `None` for no save.
    pub dc: Option<u8>,
    /// Which saving throw (`0` Fortitude, `1` Reflex, `2` Will).
    pub save_index: u8,
    /// Whether a save halves the damage (else it spares the secondary
    /// only), and whether it spares the secondary.
    pub save_halves: bool,
    pub secondary: Secondary,
    pub save_spares: bool,
}

/// The blast of `spells.2da` row `row` (K1's and TSL's grenade rows, TSL's
/// launched rows and its two stronger sonic rows); `None` for a row that is
/// not a grenade.
pub fn effect(row: u16) -> Option<Effect> {
    effect_with_rules(row, &rules::DEFAULTS)
}

/// [`effect`] reading a live [`rules::RuleBook`].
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
        // Piercing (Reflex half).
        ITEM_ABILITY_GRENADE_FRAGMENTATION => {
            blast(book.grenades.fragmentation.points, 1, Secondary::None)
        }
        // Stunned: Will save negates.
        ITEM_ABILITY_GRENADE_STUN => Effect {
            save_index: 2,
            save_halves: false,
            ..blast(0, 0, Secondary::Held(book.grenades.stun.hold_ms))
        },
        // Energy, and an unconditional knockdown (even on save).
        ITEM_ABILITY_GRENADE_THERMAL_DETONATOR => Effect {
            save_spares: false,
            ..blast(
                book.grenades.thermal_detonator.points,
                12,
                Secondary::Knockdown,
            )
        },
        // Poisoned, Fortitude DC 25 negates.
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
        // Sonic (Will save half + DEX loss on fail).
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
        // Entangled, no save.
        ITEM_ABILITY_GRENADE_ADHESIVE => Effect {
            dc: None,
            save_halves: false,
            save_spares: false,
            ..blast(0, 0, Secondary::Held(book.grenades.adhesive.hold_ms))
        },
        // Cold, and paralysed (Reflex half + Paralyze on fail).
        ITEM_ABILITY_GRENADE_CRYOBAN => {
            let c = &book.grenades.cryoban;
            blast(c.points, 5, Secondary::Held(c.hold_ms))
        }
        // Fire (Reflex half + 2 s Horrified on fail).
        ITEM_ABILITY_GRENADE_FIRE => blast(
            book.grenades.fire.points,
            8,
            Secondary::Fear(book.grenades.fire.fear_ms),
        ),
        // Ion, worse on droids (Reflex half).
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

/// TSL's grenades and the rows a wrist launcher fires them as, by the
/// executable's `ConvertGrenadeSpellID`.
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

/// The row a character wearing a wrist launcher fires for a grenade of row
/// `row`: its launched row (`LAUNCHED`); any other row as it is.
pub fn launched(row: u16) -> u16 {
    LAUNCHED
        .iter()
        .find(|(thrown, _)| *thrown == row)
        .map_or(row, |&(_, launched)| launched)
}

/// Whether row `row` is TSL's rocket or dart, which only a wrist launcher
/// fires (the executable's `IsHostileUsableItem`).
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

/// Whether row `row` is thrown or fired by the grenade button: a grenade
/// (`effect`), a rocket or a dart.
pub fn is_grenade(row: u16) -> bool {
    is_grenade_with_rules(row, &rules::DEFAULTS)
}

/// [`is_grenade`] reading a live [`rules::RuleBook`].
pub fn is_grenade_with_rules(row: u16, book: &rules::RuleBook) -> bool {
    effect_with_rules(row, book).is_some() || needs_launcher(row)
}

/// Whether row `row` flies as `spells.2da`'s `projtype` `homing` (the
/// launched rows, the rockets, the darts): straight at what it was aimed
/// at, bursting on the first thing it meets; not JA's bouncing lob.
pub fn homing(row: u16) -> bool {
    needs_launcher(row) || LAUNCHED.iter().any(|&(_, launched)| launched == row)
}

/// The kinds among `items` the grenade button may take: rockets and darts
/// only with a wrist `launcher` worn (else they stay carried, unused).
pub fn usable(items: &[Option<Carried>; KINDS], launcher: bool) -> [Option<Carried>; KINDS] {
    items.map(|carried| carried.filter(|carried| launcher || !needs_launcher(carried.row)))
}

/// A homing shot's speed to a target `distance` units away (units/s): the
/// executable's `3 ln d + 2` m/s, doubled for homing.
pub fn homing_speed(distance: f32) -> f32 {
    homing_speed_with_rules(distance, &rules::DEFAULTS)
}

/// [`homing_speed`] reading a live [`rules::RuleBook`].
pub fn homing_speed_with_rules(distance: f32, book: &rules::RuleBook) -> f32 {
    let metres = (distance * collision::UNIT).max(1.0);
    let launched = &book.grenades.launched;
    (launched.speed_per_log * collision::trig::ln(metres) + launched.speed_base)
        * launched.homing_times
        / collision::UNIT
}

/// How far a launched shot is aimed (units).
pub const LAUNCH_REACH: f32 = rules::grenades::launched::REACH_M / collision::UNIT;

/// How strong a throw is with the button held `held_ms` (JA's thermal).
/// The charge is counted from when the grenade was primed (`PRIME_MS`).
pub fn strength(held_ms: u64) -> f32 {
    strength_with_rules(held_ms, &rules::DEFAULTS)
}

/// [`strength`] reading a live [`rules::RuleBook`].
pub fn strength_with_rules(held_ms: u64, book: &rules::RuleBook) -> f32 {
    let t = &book.grenades.throw;
    let charged = held_ms.saturating_sub(t.prime_ms).min(t.charge_ms);
    (charged as f32 / t.charge_ms as f32).max(t.min_strength)
}

/// Whether a grenade whose button has been held `held_ms` is primed. A
/// release before that throws nothing (`pull`).
pub fn primed(held_ms: u64) -> bool {
    primed_with_rules(held_ms, &rules::DEFAULTS)
}

/// [`primed`] reading a live [`rules::RuleBook`].
pub fn primed_with_rules(held_ms: u64, book: &rules::RuleBook) -> bool {
    held_ms >= book.grenades.throw.prime_ms
}

/// How long the button is held for a throw of `strength` (0 to 1): the
/// priming and then that share of the full charge. A mind holds it so
/// (`ai::throw`).
pub fn hold_ms(strength: f32) -> u64 {
    hold_ms_with_rules(strength, &rules::DEFAULTS)
}

/// [`hold_ms`] reading a live [`rules::RuleBook`].
pub fn hold_ms_with_rules(strength: f32, book: &rules::RuleBook) -> u64 {
    let t = &book.grenades.throw;
    let charge = (strength.clamp(0.0, 1.0) * t.charge_ms as f32) as u64;
    t.prime_ms + charge.clamp(1, t.charge_ms)
}

/// How strong a lob (`LOB_DEGREES` up, with `LIFT`) carries `distance` units
/// to its own height. KOTOR's thrower has no
/// farthest throw (`AIActionItemCastSpell` only plays its long throw past
/// 10 m), and a scene's may be far (end_m01aa's, 18 m).
pub fn lob_strength(distance: f32) -> f32 {
    lob_strength_with_rules(distance, &rules::DEFAULTS)
}

/// [`lob_strength`] reading a live [`rules::RuleBook`].
pub fn lob_strength_with_rules(distance: f32, book: &rules::RuleBook) -> f32 {
    let t = &book.grenades.throw;
    let (forward, ..) = crate::math::angle_vectors([-t.lob_degrees, 0.0, 0.0]);
    let steep = forward[2] / forward[0];
    let g = book.movement.air.gravity;
    let d = distance.max(1.0);
    // Flat speed a: d × steep + LIFT × d / a − g/2 × (d / a)² = 0, in 1 / a.
    let root = (t.lift * t.lift * d * d + 2.0 * g * d * d * d * steep).sqrt();
    let flat = g * d * d / (t.lift * d + root);
    (flat / (t.speed * forward[0])).clamp(t.min_strength, 1.0)
}

/// From a lob's release to its landing where it was thrown from (seconds):
/// `velocity` up, `drop` units above the floor.
pub fn lob_seconds(velocity_up: f32, drop: f32) -> f32 {
    lob_seconds_with_rules(velocity_up, drop, &rules::DEFAULTS)
}

/// [`lob_seconds`] reading a live [`rules::RuleBook`].
pub fn lob_seconds_with_rules(velocity_up: f32, drop: f32, book: &rules::RuleBook) -> f32 {
    let g = book.movement.air.gravity;
    (velocity_up + (velocity_up * velocity_up + 2.0 * g * drop.max(0.0)).sqrt()) / g
}

/// Whether `target` makes its Reflex save against `dc` with `d20` (1 to
/// 20): a natural 20 always, a natural 1 never, else d20 + its Reflex
/// (`Sheet::save`) + Uncanny Dodge's ≥ DC.
pub fn reflex(target: &Sheet, dc: u8, d20: i32) -> bool {
    reflex_with_rules(target, dc, d20, &rules::DEFAULTS)
}

/// [`reflex`] reading a live [`rules::RuleBook`].
pub fn reflex_with_rules(target: &Sheet, dc: u8, d20: i32, book: &rules::RuleBook) -> bool {
    let bonus = target.save(1) + passive::grenade_save_bonus_with_rules(&target.feats, book);
    crate::combat::check(d20, bonus, i32::from(dc))
}

/// Whether `target` makes `effect`'s saving throw (`0` Fortitude, `1` Reflex,
/// `2` Will) against `dc` with `d20`, applying Uncanny Dodge's DC reduction
/// (`grenades.blast.uncanny_dodge_dc`) for non-poison grenade saves.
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

/// The velocity after a bounce off a surface with `normal`: reflected,
/// keeping `BOUNCE` of it; `None` when it comes to rest there.
pub fn bounce(velocity: [f32; 3], normal: [f32; 3]) -> Option<[f32; 3]> {
    bounce_with_rules(velocity, normal, &rules::DEFAULTS)
}

/// [`bounce`] reading a live [`rules::RuleBook`].
pub fn bounce_with_rules(
    velocity: [f32; 3],
    normal: [f32; 3],
    book: &rules::RuleBook,
) -> Option<[f32; 3]> {
    let f = &book.grenades.flight;
    crate::math::bounce(velocity, normal, f.bounce, f.rest_speed, f.floor)
}

/// A grenade in flight (a `Missile` carries one): its row, and whether it
/// rests where its flight's base is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lob {
    pub row: u16,
    pub resting: bool,
}

impl Lob {
    pub(crate) const BLANK: Lob = Lob {
        row: 0,
        resting: false,
    };

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u16(self.row);
        out.u8(u8::from(self.resting));
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Lob, DecodeError> {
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

/// One step of the grenade button for a character whose weapon timer is
/// `timer_ms`: a press with the timer run out and a grenade left starts the
/// charge; the release throws the kind an item talent chose
/// (`Pack::queued`) if one is left, else the one its thrower `picked`, else
/// the first kind left. A release before the grenade is primed (`primed`)
/// throws nothing and spends nothing: the grenade stays in the hand. A pick
/// while it is held drops the charge (`Pack::charge_off`): nothing is
/// thrown, and none begins until it is let go. The throw: the kind, and its
/// strength.
pub fn pull(
    pack: &mut Pack,
    (items, picked): (&[Option<Carried>; KINDS], Option<u16>),
    timer_ms: i32,
    held: bool,
    now: u64,
) -> Option<(Carried, f32)> {
    pull_with_rules(pack, (items, picked), timer_ms, held, now, &rules::DEFAULTS)
}

/// [`pull`] reading a live [`rules::RuleBook`].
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
    // A queued grenade or rocket row that cannot be thrown is forgotten.
    // Otherwise it would stay queued and count as a coming throw forever
    // (`Pack::not_yet_taken`). A rocket without a wrist launcher is such a
    // row, and so is a kind that has run out.
    let unthrowable = |row: u16| thrown(row) && pack.left_of(items, row).is_none();
    if pack.queued.is_some_and(unthrowable) {
        pack.queued = None;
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

/// What a blast's `secondary` (thrown `by`) does to a fighter it caught at
/// `now`. A hold rolls the blast's Reflex save against `dc` each round, or
/// none when the blast allowed none (C11). Whether a hold was refused for
/// the fighter's recent holds (`ForceState::weary`).
pub fn afflict(
    fighter: &mut Fighter,
    secondary: Secondary,
    dc: Option<u8>,
    by: SimId,
    now: u64,
) -> bool {
    afflict_with_rules(fighter, secondary, dc, by, now, &rules::DEFAULTS)
}

/// [`afflict`] reading a live [`rules::RuleBook`].
pub fn afflict_with_rules(
    fighter: &mut Fighter,
    secondary: Secondary,
    dc: Option<u8>,
    by: SimId,
    now: u64,
    book: &rules::RuleBook,
) -> bool {
    match secondary {
        Secondary::None => {}
        Secondary::Held(ms) => {
            let save = dc.map(|dc| crate::combat::force::HoldSave {
                index: 1,
                dc: i32::from(dc),
            });
            let kind = crate::combat::force::HoldKind::Combat(save);
            if !fighter.force.hold_with_rules(now, ms, kind, book) {
                return fighter.force.weary_with_rules(now, book);
            }
        }
        Secondary::Fear(ms) => {
            let save = dc.map(|dc| crate::combat::force::HoldSave {
                index: 1,
                dc: i32::from(dc),
            });
            let kind = crate::combat::force::HoldKind::Combat(save);
            if fighter.force.hold_with_rules(now, ms, kind, book) {
                fighter.force.hold = crate::script::effects::Hold::Fear;
            } else {
                return fighter.force.weary_with_rules(now, book);
            }
        }
        Secondary::Knockdown => fighter.knock_down(now, book.force.push.knockdown_ms),
        // Knight and Master Valor and the improved Energy Resistance keep
        // poison off, and so does one already running.
        Secondary::Poison { .. }
            if fighter.effects.poison_immune(now) || fighter.pack.poison.is_some() => {}
        Secondary::Poison {
            points,
            every_ms,
            for_ms,
        } => {
            let course = Course {
                points,
                every_ms: every_ms as u32,
                for_ms: for_ms as u32,
                ..Course::default()
            };
            fighter.pack.poison = Some(Poisoned::new(by, course, now, None));
        }
        Secondary::Weaken { points, for_ms } => {
            fighter.pack.drained = (items::drain(Ability::Dexterity, points), now + for_ms);
        }
    }
    false
}
