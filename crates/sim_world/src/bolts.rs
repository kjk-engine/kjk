//! Ballistic grenade flight, throw/launch helpers, and bolt hit resolution
//! shared by `combat_action`, Classic grenades, and cutscene shots.

use crate::math::DetFloat as _;
use collision::{Bodies, Body, CollisionWorld as _, Contents, Extents, UNIT};
use sim_core::SimId;

use crate::combat::damage::Source;
use crate::combat::{Fighter, Hit, Missile, Sheet, grenades, items};
use crate::input::holds;
use crate::level::CombatLevel;
use crate::math::{self, scale};
use crate::motion::{self, Anim, MotionState, SOLE_Z};
use crate::muzzle::muzzle;
use crate::object::Object;
use crate::saber::Change;
use crate::step::{BODY, Id};
use crate::world::{
    Reached, Regard, SHOT, SceneStrikes, Sides, SpellCast, Targets, object_bodies, object_middle,
};

/// Speed (units per second) of a wrist-launched dart or rocket over `distance`,
/// read from `book`.
#[inline]
fn homing_speed_with_rules(distance: f32, book: &rules::RuleBook) -> f32 {
    let metres = (distance * UNIT).fmax(1.0);
    let launched = &book.grenades.launched;
    (launched.speed_per_log * collision::trig::ln(metres) + launched.speed_base)
        * launched.homing_times
        / UNIT
}

/// Checks whether `fighter` is stopped (gripped, stunned, floored), has a Force
/// power hand out, or is mid-weapon-change at `now`. When true, interrupts
/// shooting and item charging identically to `combat_action::fire`.
#[inline]
pub fn disabled_shooter(fighter: &mut Fighter, now: u64) -> bool {
    let force = &fighter.force;
    let stopped = force.gripped_by.is_some() || force.stunned(now) || fighter.saber.floored();
    if stopped || force.hand_out(now) || fighter.saber.change != Change::None {
        let held = fighter.last_command.buttons;
        fighter.shooting.interrupt();
        fighter.shooting.alt_held = fighter.last_command.holds & holds::FEAT != 0;
        fighter.pack.hold(held);
        fighter.pack.charging_from = None;
        if stopped {
            items::break_off(fighter, now);
        }
        return true;
    }
    false
}

/// Per-step inputs for pulling a grenade throw or wrist-launcher shot from a
/// fighter's pack.
pub struct GrenadePull {
    pub throwing: bool,
    pub firing_launcher: bool,
    pub scene_throw: bool,
    pub numbered: bool,
    pub now: u64,
}

/// One grenade throw or wrist-launcher shot pulled from a fighter's pack.
pub struct PulledShot {
    pub carried: items::Carried,
    pub strength: f32,
    pub scene_throw: bool,
    /// Whether this throw came from the fighter's inventory (false for an
    /// unheld cutscene grenade throw via [`grenades::pull_unheld`]).
    pub spend: bool,
}

/// Pulls a grenade throw (carried, or unheld in a held scene) or a
/// wrist-launcher shot from `fighter` when `pull.numbered` allows spawning a
/// new bolt, shared by `combat_action::fire` and
/// `sim::world::cutscene_combat::fire`. Returns the shot to spawn (if released
/// this step) and whether `fighter` is queued for an unheld scene grenade.
pub fn pull_grenade_shot(
    fighter: &mut Fighter,
    sheet: &Sheet,
    usable: &[Option<items::Carried>; items::KINDS],
    pull: GrenadePull,
    book: &rules::RuleBook,
) -> (Option<PulledShot>, bool) {
    // A thrower in a held scene that carries none of the grenade its talent
    // chose throws that grenade all the same, spending nothing
    // (`grenades::pull_unheld`). A grenade that could not be numbered stays in
    // the pack.
    let unheld = grenades::unheld_with_rules(&fighter.pack, usable, pull.scene_throw, book);
    let shot = pull
        .numbered
        .then(|| match unheld {
            Some(row) => grenades::pull_unheld(
                &mut fighter.pack,
                row,
                fighter.weapon_wait_ms,
                pull.throwing,
                pull.now,
                book,
            )
            .map(|(carried, strength)| PulledShot {
                carried,
                strength,
                scene_throw: pull.scene_throw,
                spend: false,
            }),
            None => grenades::pull_with_rules(
                &mut fighter.pack,
                (usable, sheet.picks.item(items::Shelf::Grenade)),
                fighter.weapon_wait_ms,
                pull.throwing,
                pull.now,
                book,
            )
            .map(|(carried, strength)| PulledShot {
                carried,
                strength,
                scene_throw: pull.scene_throw,
                spend: true,
            }),
        })
        .flatten()
        .or_else(|| {
            if !pull.firing_launcher || fighter.weapon_wait_ms > 0 {
                return None;
            }
            let (at, carried) = fighter
                .pack
                .keyed(sheet, items::Shelf::Launcher, pull.now)?;
            fighter.pack.spend(at, carried.row, pull.now);
            Some(PulledShot {
                carried,
                strength: 1.0,
                scene_throw: false,
                spend: true,
            })
        });
    (shot, unheld.is_some())
}

/// Returns whether `fighter` is priming a grenade or wrist launcher at `now`.
#[inline]
pub fn priming_grenade(
    fighter: &Fighter,
    sheet: &Sheet,
    usable: &[Option<items::Carried>; items::KINDS],
    (throwing, firing_launcher, unheld): (bool, bool, bool),
    now: u64,
    book: &rules::RuleBook,
) -> bool {
    let readying = (throwing
        && !fighter.pack.charge_off
        && (unheld
            || fighter
                .pack
                .next(usable, |u| u == items::Use::Grenade)
                .is_some()
            || fighter.pack.queued.is_some_and(|row| {
                items::use_of_with_rules(row, book).is_some_and(items::Use::thrown)
                    && fighter.pack.left_of(usable, row).is_some()
            })))
        || (firing_launcher
            && fighter
                .pack
                .keyed(sheet, items::Shelf::Launcher, now)
                .is_some());
    readying || fighter.pack.charging_from.is_some()
}

/// Parameters describing one grenade throw or wrist-launcher shot.
pub struct GrenadeThrow {
    pub carried: items::Carried,
    pub strength: f32,
    pub launcher: bool,
    pub scene_throw: bool,
    pub readied: bool,
    pub now: u64,
    pub authority: bool,
}

/// Applies fighter side effects and constructs the [`Missile`] for a thrown
/// grenade or wrist-launched dart/rocket, shared by `combat_action::fire` and
/// `sim::world::cutscene_combat::fire`.
#[allow(clippy::too_many_arguments)]
pub fn throw_grenade(
    level: &CombatLevel,
    states: Option<&[u8]>,
    shots: &Sides,
    targets: &Targets,
    id: SimId,
    sheet: &Sheet,
    player: &mut MotionState,
    fighter: &mut Fighter,
    throw: GrenadeThrow,
    spent: &mut Vec<(SimId, u16)>,
    book: &rules::RuleBook,
) -> Missile {
    if throw.authority {
        spent.push((id, throw.carried.row));
    }
    if throw.readied {
        items::stow_grenade(fighter, items::Readied::Off, false);
    }
    let throw_rules = &book.grenades.throw;
    let fuse_ms_rule = book.grenades.flight.fuse_ms;
    fighter.weapon_wait_ms = fighter.weapon_wait_ms.max(0) + throw_rules.refire_ms;
    fighter.combat_until = throw.now + book.combat.timing.combat_ms;
    fighter.covert.attacked(throw.now);
    fighter.force.tricked = 0;
    motion::react(player, &level.anims, Anim::BOTH_ATTACK3, true);
    let ps = &*player;
    let (forward, ..) = math::angle_vectors(ps.view);
    let base = muzzle(ps, throw_rules.muzzle);
    let row = if throw.launcher {
        grenades::launched(throw.carried.row)
    } else {
        throw.carried.row
    };
    fighter.pack.last.0 = row;
    let homing = grenades::homing(row);
    let (velocity, fuse_ms) = if homing {
        let launch_reach = book.grenades.launched.reach_m / UNIT;
        let end = math::mad(base, launch_reach, forward);
        let bodies = shots.met(id, targets.met_by(id));
        let met = level.with(states, |world| {
            Bodies::new(world, &bodies).skipping(id.0 | BODY).trace(
                scale(base, UNIT),
                scale(end, UNIT),
                &Extents::POINT,
                SHOT,
            )
        });
        let speed = homing_speed_with_rules(launch_reach * met.fraction, book);
        let reach_ms = (launch_reach / speed * 1000.0) as u64;
        (scale(forward, speed), reach_ms)
    } else {
        let mut velocity = scale(forward, throw_rules.speed * throw.strength);
        velocity[2] += throw_rules.lift;
        let fuse_ms = if throw.scene_throw {
            let drop = base[2] - (ps.origin[2] + SOLE_Z) - throw_rules.half_size;
            let flight = grenades::lob_seconds_with_rules(velocity[2], drop, book);
            ((flight * 1000.0) as u64).min(fuse_ms_rule)
        } else {
            fuse_ms_rule
        };
        (velocity, fuse_ms)
    };
    fighter.shooting.lower();
    Missile {
        owner: id,
        weapon: sheet.main_weapon(),
        cadence_ms: 0,
        share: 1000,
        base,
        from_ms: throw.now,
        velocity: velocity.map(f32::round_ties_even),
        half_size: throw_rules.half_size,
        blockable: false,
        until_ms: throw.now + fuse_ms,
        lob: Some(grenades::Lob {
            row,
            resting: false,
        }),
        held: None,
        scripted: throw.scene_throw && !homing,
        power: false,
    }
}

/// Advances a lobbed grenade or launched projectile and resolves its burst
/// (impact spell cast or direct blast) when it detonates. Returns true when the
/// projectile burst and must be despawned.
#[allow(clippy::too_many_arguments)]
pub fn step_lob<'a>(
    level: &CombatLevel,
    states: Option<&[u8]>,
    bolt: &mut Missile,
    bodies: &[Body],
    placed: impl IntoIterator<Item = (&'a Id, &'a Object)>,
    regard: Regard<'_>,
    chests: &[Reached],
    (now, msec, authority): (u64, u32, bool),
    casts: &mut Vec<SpellCast>,
    hits: &mut Vec<Hit>,
    book: &rules::RuleBook,
) -> bool {
    let Some((at, struck)) = lob(level, states, bolt, bodies, now, msec, book) else {
        return false;
    };
    let row = bolt.lob.map(|lob| lob.row);
    let scripted = row.filter(|row| level.has_impact_spell(*row));
    let bashed: Vec<Reached> = object_bodies(placed.into_iter(), regard)
        .iter()
        .map(|body| Reached::point(SimId(body.entity & !BODY), object_middle(body)))
        .collect();
    match scripted {
        Some(row) if authority => {
            casts.push(SpellCast {
                caster: bolt.owner,
                row,
                target: struck.filter(|_| grenades::homing(row)),
                at: scale(at, UNIT),
                caught: caught_by_blast(level, states, chests, at, book)
                    .into_iter()
                    .map(|(id, _)| id)
                    .collect(),
                from_item: true,
            });
            blast(level, states, &bashed, bolt, at, hits, book);
        }
        Some(_) => {}
        None => {
            let caught: Vec<Reached> = chests.iter().chain(&bashed).copied().collect();
            blast(level, states, &caught, bolt, at, hits, book);
        }
    }
    true
}

/// Builds the weapon [`Source`] for `bolt`.
#[inline]
pub fn bolt_source(bolt: &Missile) -> Source {
    Source::Weapon {
        weapon: bolt.weapon,
        cadence_ms: bolt.cadence_ms,
        share: bolt.share,
        area: false,
        second: None,
        sure: false,
    }
}

/// Builds a [`Hit`] for `bolt` striking `target` at `at`.
#[inline]
pub fn bolt_hit(bolt: &Missile, target: SimId, at: [f32; 3]) -> Hit {
    let mut direction = bolt.velocity;
    math::normalize(&mut direction);
    Hit {
        attacker: bolt.owner,
        target,
        source: bolt_source(bolt),
        point: Some(at),
        direction: Some(direction),
    }
}

/// Resolves a scripted shot striking `target` at `at` against waiting
/// `CutsceneAttack` strikes.
#[inline]
pub fn scripted_hit(
    strikes: &mut SceneStrikes,
    bolt: &Missile,
    target: SimId,
    at: [f32; 3],
) -> Option<(Hit, u16)> {
    let strike = strikes.take_landed(bolt.owner, target)?;
    let mut direction = bolt.velocity;
    math::normalize(&mut direction);
    let hit = Hit {
        attacker: bolt.owner,
        target,
        source: Source::Script {
            damage: strike.amount,
            damage_type: None,
            cast: false,
            shot: Some(bolt.weapon.delivery),
            staged: true,
        },
        point: Some(at),
        direction: Some(direction),
    };
    Some((hit, strike.answer))
}

/// Advances a lobbed grenade or launched projectile by one step (`msec`),
/// tracing against the level and `bodies`. Returns the burst point in units
/// and any body struck directly when the projectile bursts.
#[inline]
pub fn lob(
    level: &CombatLevel,
    states: Option<&[u8]>,
    bolt: &mut Missile,
    bodies: &[Body],
    now: u64,
    msec: u32,
    book: &rules::RuleBook,
) -> Option<([f32; 3], Option<SimId>)> {
    let resting = bolt.lob.is_some_and(|lob| lob.resting);
    // A scene's flies to where it was thrown, as KOTOR's projectile moves to
    // its position on a timer (`CSWCProjectile::MoveProjectileToPosition`
    // traces nothing); a fight's bounces.
    if !resting && !bolt.scripted {
        let (from, to) = (bolt.at(now - u64::from(msec)), bolt.at(now));
        let half = bolt.half_size * UNIT;
        let extents = Extents {
            mins: [-half; 3],
            maxs: [half; 3],
        };
        let met = level.with(states, |world| {
            Bodies::new(world, bodies)
                .skipping(bolt.owner.0 | BODY)
                .trace(scale(from, UNIT), scale(to, UNIT), &extents, SHOT)
        });
        let at = scale(met.end, 1.0 / UNIT);
        if let Some(entity) = met.entity.filter(|entity| entity & BODY != 0) {
            // It bursts where the body stands, as KOTOR's grenade thrown at
            // a creature goes off at the creature's location. A rancor's box
            // is 14.5 m across, so a burst on its face would be farther than
            // the blast's 4 m from the rancor.
            let at = bodies
                .iter()
                .find(|body| body.entity == entity)
                .map_or(at, |body| {
                    let middle = |axis: usize| (body.min[axis] + body.max[axis]) * 0.5;
                    scale([middle(0), middle(1), body.min[2]], 1.0 / UNIT)
                });
            return Some((at, Some(SimId(entity & !BODY))));
        }
        let homing = bolt.lob.is_some_and(|lob| grenades::homing(lob.row));
        if met.hit() && homing {
            return Some((at, None));
        }
        if met.hit() {
            // Off the surface a little, so the next trace starts clear.
            let normal = met.plane.normal;
            let bounced = grenades::bounce_with_rules(bolt.velocity_at(now), normal, book);
            bolt.base = math::mad(at, 0.25, normal);
            bolt.from_ms = now;
            bolt.velocity = bounced.unwrap_or([0.0; 3]);
            if let (None, Some(lob)) = (bounced, bolt.lob.as_mut()) {
                lob.resting = true;
            }
        }
    }
    (now >= bolt.until_ms).then(|| (bolt.at(now), None))
}

/// Returns every entry in `reached` within blast radius of `at` (units) with
/// an unobstructed line to its chest, paired with the unit push direction.
#[inline]
pub fn caught_by_blast(
    level: &CombatLevel,
    states: Option<&[u8]>,
    reached: &[Reached],
    at: [f32; 3],
    book: &rules::RuleBook,
) -> Vec<(SimId, [f32; 3])> {
    // From a little above where it lies, so a floor does not hide it.
    let centre = [at[0], at[1], at[2] + 8.0];
    let radius = book.grenades.blast.radius_m / UNIT;
    reached
        .iter()
        .filter_map(
            |&Reached {
                 id: target,
                 chest,
                 bottom,
             }| {
                let nearest = [chest[0], chest[1], centre[2].clamp(bottom, chest[2])];
                if math::length(math::sub(nearest, centre)) > radius {
                    return None;
                }
                let mut away = math::sub(chest, centre);
                let clear = level.with(states, |world| {
                    world
                        .trace(
                            scale(centre, UNIT),
                            scale(chest, UNIT),
                            &Extents::POINT,
                            Contents::SOLID,
                        )
                        .fraction
                        >= 1.0
                });
                math::normalize(&mut away);
                clear.then_some((target, away))
            },
        )
        .collect()
}

/// Records blast hits on every target found by [`caught_by_blast`] at `at`.
#[inline]
pub fn blast(
    level: &CombatLevel,
    states: Option<&[u8]>,
    reached: &[Reached],
    bolt: &Missile,
    at: [f32; 3],
    hits: &mut Vec<Hit>,
    book: &rules::RuleBook,
) {
    let Some(lob) = bolt.lob else {
        return;
    };
    for (target, direction) in caught_by_blast(level, states, reached, at, book) {
        hits.push(Hit {
            attacker: bolt.owner,
            target,
            source: Source::Blast { row: lob.row },
            point: None,
            direction: Some(direction),
        });
    }
}
