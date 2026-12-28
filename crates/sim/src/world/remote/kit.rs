//! The droids' kit (the spec's three buttons), on the authority after the
//! droids fly. Attack fires the shock bolt, and alternate attack fires the
//! Sonic Blast. The key of action bar slot 1 fires the stim dart. Every
//! effect on a creature goes through the gate (`gate`), and a hit is
//! credited to the party's leader (`super::credit`). The kit rolls no
//! dice. Its numbers are fixed (`rules::remote`), so a droid never shifts
//! what the story rolls next.

use crate::math::DetFloat as _;
use bevy_ecs::prelude::*;
use collision::UNIT;

use super::super::{
    Avatar, Clock, Fighting, Heal, Heals, Hit, Hits, Id, Inputs, Object, Player, PlayerSheet,
    Static, falls, in_party, sheet_of,
};
use super::{Remotes, gate};
use crate::combat::damage::Source;
use crate::input::{Command, buttons};
use crate::math::{self, Vec3, scale, short_to_degrees};
use crate::remote::{KIT_BOLT, KIT_DART, KIT_SONIC};
use crate::snapshot::SimId;

#[allow(dead_code)]
pub(crate) const BOLT_DAMAGE: u16 = rules::remote::bolt::DAMAGE;
#[cfg(feature = "probes")]
pub(crate) const HEAL_PERMILLE: i32 = rules::remote::dart::HEAL_PERMILLE;
#[cfg(feature = "probes")]
pub(crate) const REVIVE_PERMILLE: i32 = rules::remote::dart::REVIVE_PERMILLE;
/// The `visualeffects.2da` rows a stim dart shows on its patient: KOTOR's
/// medpac's (`VFX_IMP_HEALING_SMALL`), and its full heal's for one got up
/// (`VFX_IMP_HEAL`).
pub(crate) const HEALED_VISUAL: u16 = 1001;
pub(crate) const REVIVED_VISUAL: u16 = 1019;

/// What a shock bolt strikes with: its fixed points, untyped, the sim's
/// own (not a story's staged blow).
#[cfg(feature = "probes")]
pub(crate) fn bolt_source() -> Source {
    bolt_source_with_rules(&rules::DEFAULTS)
}

/// [`bolt_source`] reading a live [`rules::RuleBook`].
pub(crate) fn bolt_source_with_rules(book: &rules::RuleBook) -> Source {
    Source::Script {
        damage: book.remote.bolt.damage,
        damage_type: None,
        cast: false,
        shot: None,
        staged: false,
    }
}

/// A character as the kit sees it.
struct Body {
    id: SimId,
    motion: crate::motion::MotionState,
    alive: bool,
    downed: bool,
    party: bool,
    /// Hundredths of an HP.
    hp: i32,
    max_hp: i32,
    /// `appearance.2da` sizecategory (3, medium, where unknown).
    size: u8,
    /// Where its model is drawn, if JA does not pose it (`world::body`).
    bulk: Option<crate::module::Bulk>,
}

impl Body {
    /// Its box (m).
    fn bounds(&self) -> (Vec3, Vec3) {
        let body = super::super::body(self.id, &self.motion, self.bulk.as_ref());
        (body.min, body.max)
    }

    fn centre(&self) -> Vec3 {
        let (min, max) = self.bounds();
        std::array::from_fn(|axis| (min[axis] + max[axis]) * 0.5)
    }

    fn needs(&self) -> bool {
        self.downed || (self.alive && self.hp < self.max_hp)
    }
}

/// What the step's kit does, decided before any of it is done.
#[derive(Default)]
struct Deeds {
    hits: Vec<Hit>,
    heals: Vec<Heal>,
    /// Thrown from (units), knocked down or not.
    thrown: Vec<(SimId, Vec3, bool)>,
    /// Up again with hundredths of an HP.
    revived: Vec<(SimId, i32)>,
    /// Whom the droids help for.
    helper: Option<SimId>,
    /// A visual effect's row shown on a body.
    marked: Vec<(SimId, u16)>,
}

/// See the module documentation.
pub(crate) fn kit(world: &mut World) {
    if world.resource::<Remotes>().0.is_empty() {
        return;
    }
    let (now, tick) = {
        let clock = world.resource::<Clock>();
        (clock.time_ms, clock.tick)
    };
    let lost = world.resource::<falls::Lost>().0.is_some();
    let level = world.resource::<Static>().0.clone();
    let states = {
        let mut objects = world.query::<&Object>();
        level.states(
            objects
                .iter(world)
                .map(|object| (object.index, &object.state)),
        )
    };
    let bodies = bodies(world);
    let book = world.resource::<super::super::RuleBookRes>().0.clone();
    let mut remotes = world.resource::<Remotes>().0.clone();
    let inputs = world.resource::<Inputs>().0.clone();
    let deeds = {
        let gate = gate::of(world);
        let credit = gate.leader();
        let whole_party_down = !bodies.iter().any(|body| body.party && body.alive);
        let mut deeds = Deeds {
            helper: credit,
            ..Deeds::default()
        };
        let mut darted: Vec<SimId> = Vec::new();
        let scene = Scene {
            level: &level,
            states: states.as_deref(),
            bodies: &bodies,
        };
        let bolt = &book.remote.bolt;
        let sonic = &book.remote.sonic;
        let dart = &book.remote.dart;
        for remote in remotes.iter_mut().filter(|remote| !remote.hidden) {
            let Some(command) = inputs.get(remote.seat) else {
                continue;
            };
            let aim = aim(command);
            let ready = remote.ready_ms;
            let pressed =
                |button: u16, kit: usize| command.buttons & button != 0 && now >= ready[kit];
            if pressed(buttons::ATTACK, KIT_BOLT) {
                remote.ready_ms[KIT_BOLT] = now + bolt.cadence_ms;
                let met = scene.first(remote.at, aim, bolt.range_m, |_| true);
                remote.bolt_to = met.map_or_else(
                    || math::mad(remote.at, scene.open(remote.at, aim, bolt.range_m), aim),
                    |(_, point)| point,
                );
                if let (Some((at, point)), Some(credit)) = (met, credit)
                    && gate.fair(bodies[at].id) == gate::Fair::Yes
                {
                    deeds.hits.push(Hit {
                        attacker: credit,
                        target: bodies[at].id,
                        source: bolt_source_with_rules(&book),
                        point: Some(scale(point, 1.0 / UNIT)),
                        direction: Some(aim),
                    });
                }
            }
            if pressed(buttons::ALT_ATTACK, KIT_SONIC) {
                remote.ready_ms[KIT_SONIC] = now + sonic.cooldown_ms;
                for at in scene.cone(remote.at, aim, &book) {
                    let body = &bodies[at];
                    if gate.fair(body.id) == gate::Fair::Yes {
                        let from = scale(remote.at, 1.0 / UNIT);
                        deeds
                            .thrown
                            .push((body.id, from, body.size <= sonic.knockdown_size));
                    }
                }
            }
            if pressed(buttons::MEDPAC, KIT_DART) && !lost && !whole_party_down {
                let Some(at) = scene.dart(remote.at, aim, &gate, &book) else {
                    continue;
                };
                let body = &bodies[at];
                if darted.contains(&body.id) || gate.dueling(body.id) {
                    continue;
                }
                darted.push(body.id);
                let row = if body.downed {
                    REVIVED_VISUAL
                } else {
                    HEALED_VISUAL
                };
                deeds.marked.push((body.id, row));
                if body.downed {
                    deeds
                        .revived
                        .push((body.id, body.max_hp * dart.revive_permille / 1000));
                    remote.ready_ms[KIT_DART] = now + dart.revive_cooldown_ms;
                } else {
                    deeds.heals.push(Heal {
                        by: credit.unwrap_or(body.id),
                        to: body.id,
                        amount: body.max_hp * dart.heal_permille / 1000,
                    });
                    remote.ready_ms[KIT_DART] = now + dart.heal_cooldown_ms;
                }
            }
        }
        deeds
    };
    world.resource_mut::<Remotes>().0 = remotes;
    apply(world, deeds, now, tick);
}

/// Where a seat's view points: its full direction.
fn aim(command: &Command) -> Vec3 {
    let view = [
        short_to_degrees(command.angles[0]),
        short_to_degrees(command.angles[1]),
        0.0,
    ];
    math::angle_vectors(view).0
}

/// Every character, in id order.
#[allow(clippy::type_complexity)]
fn bodies(world: &mut World) -> Vec<Body> {
    let mut query = world.query::<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &Player,
        &Fighting,
    )>();
    let mut bodies: Vec<Body> = query
        .iter(world)
        .map(|(id, avatar, object, sheet, player, fighting)| {
            let fighter = &fighting.0;
            Body {
                id: id.0,
                motion: player.0,
                alive: fighter.alive(),
                downed: fighter.downed(),
                party: in_party(avatar, fighter),
                hp: fighter.hp,
                max_hp: i32::from(sheet_of(sheet, object).max_hp) * 100,
                size: object
                    .and_then(|object| object.facts.as_ref())
                    .and_then(|facts| facts.body)
                    .map_or(3, |body| body.size),
                bulk: super::super::object_bulk(object).copied(),
            }
        })
        .collect();
    bodies.sort_by_key(|body| body.id);
    bodies
}

/// What a droid's kit looks through.
struct Scene<'a> {
    level: &'a crate::Level,
    states: Option<&'a [u8]>,
    bodies: &'a [Body],
}

impl Scene<'_> {
    /// Whether nothing solid stands between `from` and `to` (m), nor
    /// around `from`.
    fn clear(&self, from: Vec3, to: Vec3) -> bool {
        let line = self.level.line(self.states, from, to);
        !line.start_solid && line.fraction >= 1.0
    }

    /// How far (m) a line from `from` along `aim` goes within `range`
    /// before the level stops it.
    fn open(&self, from: Vec3, aim: Vec3, range: f32) -> f32 {
        let to = math::mad(from, range, aim);
        let line = self.level.line(self.states, from, to);
        if line.start_solid {
            0.0
        } else {
            line.fraction * range
        }
    }

    /// The first body of those `taking` that a line from `from` (m) along
    /// `aim` meets within `range` before the level stops it: its index and
    /// where (m). The living only, and the downed: a corpse lets it by.
    fn first(
        &self,
        from: Vec3,
        aim: Vec3,
        range: f32,
        taking: impl Fn(&Body) -> bool,
    ) -> Option<(usize, Vec3)> {
        let open = self.open(from, aim, range);
        (self.bodies.iter().enumerate())
            .filter(|(_, body)| (body.alive || body.downed) && taking(body))
            .filter_map(|(at, body)| {
                let (min, max) = body.bounds();
                entry(from, aim, min, max)
                    .filter(|far| *far <= open)
                    .map(|far| (far, at))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(far, at)| (at, math::mad(from, far, aim)))
    }

    /// The living a Sonic Blast from `from` (m) along `aim` reaches: within
    /// `SONIC_REACH_M` (to the nearest point of its box), within half the
    /// cone of the aim and in clear sight.
    fn cone(&self, from: Vec3, aim: Vec3, book: &rules::RuleBook) -> Vec<usize> {
        let sonic = &book.remote.sonic;
        let half = crate::math::sin_cos_deg(sonic.cone_deg * 0.5).1;
        (0..self.bodies.len())
            .filter(|&at| self.bodies[at].alive)
            .filter(|&at| {
                let body = &self.bodies[at];
                let centre = body.centre();
                let mut toward = math::sub(centre, from);
                math::normalize(&mut toward);
                let (min, max) = body.bounds();
                let nearest: Vec3 = std::array::from_fn(|i| from[i].clamp(min[i], max[i]));
                math::dot(toward, aim) >= half
                    && math::length(math::sub(nearest, from)) <= sonic.reach_m
                    && self.clear(from, centre)
            })
            .collect()
    }

    /// A stim dart's party member: the one under the crosshair if it needs
    /// one, else the nearest downed, else the nearest hurt, in range and
    /// in clear sight. The gate says whom the droid may help.
    fn dart(
        &self,
        from: Vec3,
        aim: Vec3,
        gate: &gate::Gate<'_>,
        book: &rules::RuleBook,
    ) -> Option<usize> {
        let range = book.remote.dart.range_m;
        let takes = |body: &Body| body.party && body.needs() && gate.helps(body.id);
        let aimed = self
            .first(from, aim, range, |_| true)
            .map(|(at, _)| at)
            .filter(|&at| takes(&self.bodies[at]));
        aimed.or_else(|| {
            let away = |body: &Body| math::length(math::sub(body.centre(), from));
            (self.bodies.iter().enumerate())
                .filter(|(_, body)| takes(body))
                .filter(|(_, body)| away(body) <= range)
                .filter(|(_, body)| self.clear(from, body.centre()))
                .min_by(|(_, a), (_, b)| {
                    (!a.downed, away(a))
                        .partial_cmp(&(!b.downed, away(b)))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(at, _)| at)
        })
    }
}

/// How far along a line from `from` along unit `aim` it enters the box
/// `min`..`max` (0 when it starts inside), if it does going forward.
fn entry(from: Vec3, aim: Vec3, min: Vec3, max: Vec3) -> Option<f32> {
    let (mut near, mut far) = (0.0f32, f32::INFINITY);
    for i in 0..3 {
        if aim[i] == 0.0 {
            if from[i] < min[i] || from[i] > max[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((min[i] - from[i]) / aim[i], (max[i] - from[i]) / aim[i]);
        near = near.fmax(a.fmin(b));
        far = far.fmin(a.fmax(b));
    }
    (near <= far).then_some(near)
}

/// Does the step's deeds: the hits and heals for `hurt`, the throws and
/// revives on the bodies now.
fn apply(world: &mut World, deeds: Deeds, now: u64, tick: u64) {
    world.resource_mut::<Hits>().0.extend(deeds.hits);
    world.resource_mut::<Heals>().0.extend(deeds.heals);
    if deeds.thrown.is_empty() && deeds.revived.is_empty() && deeds.marked.is_empty() {
        return;
    }
    let changed = &world
        .resource::<super::super::scripts::Scripts>()
        .state
        .reputation;
    if let Some(by) = deeds.helper.filter(|_| changed.allegiances.is_some()) {
        let others = deeds.revived.iter().filter(|(to, _)| *to != by);
        let others: Vec<_> = others.map(|(to, _)| (by, *to)).collect();
        world.resource_mut::<sim_world::Helped>().0.extend(others);
    }
    let anims = world.resource::<Static>().0.anims.clone();
    let book = world.resource::<super::super::RuleBookRes>().0.clone();
    let strength = book.force.push.strength * book.remote.sonic.strength;
    let mut query = world.query::<(&Id, &mut Player, &mut Fighting)>();
    for (id, mut player, mut fighting) in query.iter_mut(world) {
        for (_, from, knocks) in deeds.thrown.iter().filter(|(of, ..)| *of == id.0) {
            let knockdown = knocks.then_some(book.remote.sonic.knockdown_ms);
            super::super::thrown(
                &mut player.0,
                &mut fighting.0,
                *from,
                now,
                strength,
                knockdown,
                &book,
            );
        }
        for (_, hp) in deeds.revived.iter().filter(|(of, _)| *of == id.0) {
            falls::get_up(&mut player.0, &mut fighting.0, &anims, *hp, now);
        }
        for (_, row) in deeds.marked.iter().filter(|(of, _)| *of == id.0) {
            let visual = crate::combat::fighter::Visual {
                row: *row,
                ms: 0,
                beam: false,
                part: 0,
            };
            (fighting.0).record(crate::combat::fighter::Event::visual(
                visual, None, None, tick,
            ));
        }
    }
}
