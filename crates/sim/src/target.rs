//! What the player is looking at (`docs/UI.md`),
//! found render side each frame from the presented snapshot: the object
//! the screen's middle (the crosshair) rests on within `RANGE` of the
//! player, else the one nearest the crosshair within `CONE_DEGREES` and in
//! sight, else the nearest within `containers::REACH` in front of the
//! player (JA's camera sits high behind: what lies at the character's feet
//! is far below the crosshair). A placeable with action points is in sight
//! where its use would be (`seen_at_action_point`). A target holds
//! `HOLD_MS` after nothing picks it, so it does not flicker at an edge.
//! The crosshair rests on a placeable where its meshes are drawn (`Drawn`)
//! as well as on its volume, and on the nearest object along its ray.
//!
//! Targetable: doors but static ones (a static door that leads out is not
//! one either; `ObjectData::is_static_door`), useable placeables (one hung up a wall, as a door's panel, picked where
//! its console is drawn: `hung`), living creatures, a trap the party
//! detected, and a
//! downed party member (a seat's avatar or a companion, I30 P11), which a
//! standing one may revive (`Choice::Revive`, `Reviving`). A living
//! companion is one whoever drives it, a player or its AI, as KOTOR's party
//! members are clicked and talked to; never the looker's own body, and,
//! following close behind, only in front of the player (`Candidate::ahead`).
//! Seats' avatars are not: they have no conversation.

use crate::math::{DetFloat as _, fmin};
use collision::{Contents, Extents, UNIT};

use crate::instance::Instances;
use crate::math::{self, Vec3};
use crate::module::ObjectKind;
use crate::snapshot::{EntityState, SimId};
use crate::walk::WalkerExt as _;
use crate::world::Level;
use crate::{Kind, Snapshot};

/// How far from the player a target may be (metres; measured on Taris).
pub const RANGE: f32 = rules::targeting::pick::RANGE;
/// How far off the crosshair (degrees) a target may be when it meets
/// nothing.
pub const CONE_DEGREES: f32 = rules::targeting::pick::CONE_DEGREES;
/// How long a target holds after nothing picks it (ms).
pub const HOLD_MS: u64 = rules::targeting::pick::HOLD_MS;

/// How high a standing player's eyes are above its feet (metres), for the
/// near rule's sight.
pub const EYES: f32 = rules::targeting::pick::EYES;
/// A creature's pick volume: a standing cylinder (metres).
pub const CREATURE_RADIUS: f32 = rules::targeting::volumes::CREATURE_RADIUS;
pub const CREATURE_HEIGHT: f32 = rules::targeting::volumes::CREATURE_HEIGHT;
/// A placeable's, or a door's when the trace misses its brushes.
pub const PLACEABLE_RADIUS: f32 = rules::targeting::volumes::PLACEABLE_RADIUS;
pub const PLACEABLE_HEIGHT: f32 = rules::targeting::volumes::PLACEABLE_HEIGHT;
pub const DOOR_RADIUS: f32 = rules::targeting::volumes::DOOR_RADIUS;
pub const DOOR_HEIGHT: f32 = rules::targeting::volumes::DOOR_HEIGHT;
/// A downed body's: lying on the floor.
const BODY_RADIUS: f32 = rules::targeting::volumes::BODY_RADIUS;
const BODY_HEIGHT: f32 = rules::targeting::volumes::BODY_HEIGHT;
/// A trap's: a mine on the floor.
const TRAP_RADIUS: f32 = rules::targeting::volumes::TRAP_RADIUS;
const TRAP_HEIGHT: f32 = rules::targeting::volumes::TRAP_HEIGHT;

/// The numbers seats' avatars go by as targets, past any area's objects:
/// seat n's is `AVATARS + n`.
pub const AVATARS: u32 = u32::MAX - crate::world::MAX_SEATS as u32;

/// An entity's number as a target: an object's among the area's objects,
/// an avatar's `AVATARS` past its seat.
pub fn number(entity: &EntityState) -> Option<u32> {
    match entity.kind {
        Kind::Object(_, index) => Some(index),
        Kind::Avatar(seat) => Some(AVATARS + u32::from(seat.0)),
        _ => None,
    }
}

/// The entity of `snapshot` a target's number names.
pub fn entity(snapshot: &Snapshot, number: u32) -> Option<&EntityState> {
    snapshot
        .entities
        .iter()
        .find(|entity| self::number(entity) == Some(number))
}

/// Whether `entity` is a downed party member: a seat's avatar, or a
/// companion (one with a leader, driven or not).
pub fn revivable(entity: &EntityState) -> bool {
    entity.fighter.is_some_and(|fighter| {
        fighter.downed()
            && (matches!(entity.kind, Kind::Avatar(_)) || fighter.mind.leader.is_some())
    })
}

/// Whether the creature `entity` is an enemy of the player's character `who`. `None` stands for
/// the players in general. `faction` is the creature's faction of the game, and `is_enemy` is
/// what the caller makes of it. `is_enemy` counts unless one of the two has a faction of a mod, a
/// group of players, an agreement or a price on its head.
pub fn is_enemy_of(
    standing: crate::module::Standing<'_>,
    (entity, faction): (&EntityState, u8),
    who: Option<SimId>,
    is_enemy: bool,
) -> bool {
    let other = crate::module::Side {
        id: entity.id.0,
        faction,
        party: crate::party_member(entity),
    };
    let own = crate::module::Side {
        id: who.map_or(u32::MAX, |who| who.0),
        faction: crate::combat::sheet::factions::PLAYER,
        party: true,
    };
    standing.are_enemies(other, own, is_enemy)
}

/// What may be done to a party member's body: revived while it is down.
pub fn body_choices(entity: &EntityState) -> Vec<Choice> {
    if revivable(entity) {
        vec![Choice::Revive]
    } else {
        Vec::new()
    }
}

/// A targetable object: its number among the area's objects, its kind,
/// where its feet are (metres) and its pick volume.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub index: u32,
    pub kind: ObjectKind,
    pub feet: Vec3,
    pub radius: f32,
    pub height: f32,
    /// Picked only in front of the player, its feet more than its radius
    /// ahead of the player's along its facing (a living companion, whose body the player's
    /// passes through): one at its heels or inside its body, between it and
    /// the camera, takes no look meant past it.
    pub ahead: bool,
    /// A placeable's action points in the world (metres), at most two
    /// (`ObjectData::action_points`): where a use from beside it looks
    /// (`uses::Target::aimed`), so the crosshair sees it there too.
    pub points: [Option<Vec3>; 2],
    /// A placeable's drawn meshes where it stands, which the crosshair
    /// meets as well as its volume; `None` for the rest.
    pub drawn: Option<Drawn>,
}

/// A placeable's drawn meshes where it stands (`ObjectData::drawn`): boxes
/// in its own frame, that frame's origin at `at` (metres) and turned `yaw`
/// degrees about Z. KOTOR's executables pick an object where its meshes
/// are drawn, the nearest hit along the ray: a ship whose middle stands
/// under its hull is picked anywhere on the hull.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    pub boxes: std::sync::Arc<[crate::module::Bulk]>,
    pub at: Vec3,
    pub yaw: f32,
}

impl Drawn {
    /// `p` (metres, the world's axes) in the placeable's frame; with
    /// `moved` false, a direction turned only.
    fn local(&self, p: Vec3, moved: bool) -> Vec3 {
        let (sin, cos) = math::sin_cos_deg(self.yaw);
        let p = if moved { math::sub(p, self.at) } else { p };
        [cos * p[0] + sin * p[1], cos * p[1] - sin * p[0], p[2]]
    }

    /// Where along `look` (metres from its start) it enters the nearest of
    /// the boxes, if it does. A box round the look's start is passed: the
    /// camera stands inside it, and what is drawn round the camera is not
    /// what the crosshair rests on.
    fn entered(&self, look: &Look) -> Option<f32> {
        let (from, forward) = (self.local(look.from, true), self.local(look.forward, false));
        self.boxes
            .iter()
            .filter_map(|b| {
                let (mut near, mut far) = (f32::NEG_INFINITY, f32::INFINITY);
                for axis in 0..3 {
                    let (o, d) = (from[axis], forward[axis]);
                    if d.abs() < 1e-6 {
                        if o < b.min[axis] || o > b.max[axis] {
                            return None;
                        }
                        continue;
                    }
                    let (low, high) = ((b.min[axis] - o) / d, (b.max[axis] - o) / d);
                    near = near.fmax(low.fmin(high));
                    far = far.fmin(low.fmax(high));
                }
                (near > 0.0 && near <= far).then_some(near)
            })
            .min_by(f32::total_cmp)
    }

    /// How far across the floor (metres) `feet` stands from the nearest of
    /// the boxes; 0 over one.
    fn flat_distance(&self, feet: Vec3) -> f32 {
        let p = self.local(feet, true);
        self.boxes
            .iter()
            .map(|b| {
                let off = |axis: usize| {
                    (b.min[axis] - p[axis])
                        .fmax(p[axis] - b.max[axis])
                        .fmax(0.0)
                };
                (off(0) * off(0) + off(1) * off(1)).sqrt()
            })
            .fold(f32::INFINITY, fmin)
    }
}

impl Candidate {
    /// How far across the floor (metres) it stands from `feet`: from its
    /// nearest drawn mesh where it has them, else from its own feet.
    pub fn flat_distance(&self, feet: Vec3) -> f32 {
        let own = math::flat_distance(self.feet, feet);
        self.drawn
            .as_ref()
            .map_or(own, |drawn| own.fmin(drawn.flat_distance(feet)))
    }

    pub fn middle(&self) -> Vec3 {
        self.up(0.5)
    }

    /// Where a use by a player with its feet at `user` (metres) looks at
    /// this placeable: `uses::ACTION_SIGHT_M` above its action point
    /// nearest the player, as `uses::Target::aimed` aims; `None` without
    /// action points.
    fn action_sight(&self, user: Vec3) -> Option<Vec3> {
        let far = |p: &Vec3| math::length(math::sub(*p, user));
        let point = self
            .points
            .iter()
            .flatten()
            .min_by(|a, b| far(a).total_cmp(&far(b)))?;
        Some([point[0], point[1], point[2] + crate::uses::ACTION_SIGHT_M])
    }

    /// The point of its axis `share` of the way up its volume.
    pub fn up(&self, share: f32) -> Vec3 {
        [
            self.feet[0],
            self.feet[1],
            self.feet[2] + self.height * share,
        ]
    }
}

/// Where the crosshair looks from (metres) and along (a unit vector).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub from: Vec3,
    pub forward: Vec3,
}

/// The player looking: where it stands (feet, metres) and its facing
/// across the floor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Looker {
    pub feet: Vec3,
    pub facing: [f32; 2],
}

/// The targetable objects of `snapshot` (see the module documentation) for
/// the player whose body is `me`.
pub fn candidates(level: &Level, snapshot: &Snapshot, me: Option<SimId>) -> Vec<Candidate> {
    let instances = Instances::in_snapshot(level, snapshot);
    let sees_invisible = me.is_some_and(|me| {
        snapshot.get(me).is_some_and(|entity| {
            entity
                .fighter
                .is_some_and(|f| f.effects.sees_invisible(snapshot.time_ms))
                || entity
                    .sheet
                    .is_some_and(|s| s.gear.has(crate::combat::gear::traits::TRUE_SEEING))
                || instances
                    .of_entity(entity)
                    .and_then(|facts| facts.sheet)
                    .is_some_and(|s| s.gear.has(crate::combat::gear::traits::TRUE_SEEING))
        })
    });
    // An invisible enemy is left out when the player does not see invisible
    // creatures. An invisible creature that is not hostile to the party,
    // such as a neutral character who speaks, stays in. The player can still
    // talk to it or use it.
    let standing = level.module().map(|module| snapshot.standings(module));
    let viewer = crate::module::Side {
        id: me.map_or(u32::MAX, |me| me.0),
        faction: crate::combat::sheet::factions::PLAYER,
        party: true,
    };
    let unseen_foe = |entity: &EntityState| {
        let Some(fighter) = entity.fighter.as_ref() else {
            return false;
        };
        if sees_invisible || !fighter.effects.invisible(snapshot.time_ms).0 {
            return false;
        }
        let faction = fighter.faction.or_else(|| {
            (entity.sheet)
                .or_else(|| instances.of_entity(entity).and_then(|facts| facts.sheet))
                .map(|sheet| sheet.faction)
        });
        faction.is_some_and(|faction| {
            let side = crate::module::Side {
                id: entity.id.0,
                faction,
                party: snapshot.in_party(entity),
            };
            crate::module::relation(standing, viewer, side) == crate::combat::Relation::Hostile
        })
    };
    snapshot
        .entities
        .iter()
        .filter(|entity| {
            Some(entity.id) != me
                && !entity.fighter.is_some_and(|f| f.hidden)
                && !unseen_foe(entity)
                && !entity.object.is_some_and(|o| o.hidden)
        })
        .filter_map(|entity| {
            if revivable(entity) {
                return Some(Candidate {
                    index: number(entity)?,
                    kind: ObjectKind::Creature,
                    feet: feet_of(&entity.player?),
                    radius: BODY_RADIUS,
                    height: BODY_HEIGHT,
                    ahead: false,
                    points: [None; 2],
                    drawn: None,
                });
            }
            let Kind::Object(kind, index) = entity.kind else {
                return None;
            };
            let facts = instances.of_entity(entity)?;
            let (radius, height) = match kind {
                // A static door is never a target, open or closed.
                ObjectKind::Door if facts.is_static_door() => return None,
                // An open door is picked by its brushes or at the feet: a
                // volume of its own would fill its doorway.
                ObjectKind::Door if entity.object.is_some_and(|object| object.state != 0) => {
                    (0.0, DOOR_HEIGHT)
                }
                ObjectKind::Door => (DOOR_RADIUS, DOOR_HEIGHT),
                ObjectKind::Placeable
                    if facts.useable || {
                        let fallback = crate::snapshot::ObjectState::default();
                        let state = entity.object.as_ref().unwrap_or(&fallback);
                        hostile_placeable(
                            facts,
                            state,
                            level.module().map(|module| snapshot.standings(module)),
                        )
                    } =>
                {
                    (PLACEABLE_RADIUS, PLACEABLE_HEIGHT)
                }
                ObjectKind::Creature => {
                    entity.fighter.as_ref()?.alive().then_some(())?;
                    (CREATURE_RADIUS, CREATURE_HEIGHT)
                }
                ObjectKind::Trigger if seen_trap(facts, entity) => {
                    return Some(Candidate {
                        index,
                        kind,
                        feet: crate::traps::centre(&facts.geometry, entity.position),
                        radius: TRAP_RADIUS,
                        height: TRAP_HEIGHT,
                        ahead: false,
                        points: [None; 2],
                        drawn: None,
                    });
                }
                _ => return None,
            };
            // A character's position is its body's origin, above its soles;
            // an object's is where it stands (its facts' for one placed, but
            // one play made, as remains, stands where it was made: its
            // template's facts are not there).
            let mut feet = entity.player.as_ref().map_or(entity.position, feet_of);
            // A creature JA does not pose is picked where its model is
            // drawn (`world::body`): as far across as it reaches, from its
            // lowest to its highest (a probe droid floats).
            let (radius, mut height) = match crate::world::bulk_of(Some(facts)) {
                Some(bulk) if kind == ObjectKind::Creature => {
                    feet[2] += bulk.min[2];
                    (bulk.reach(), bulk.max[2] - bulk.min[2])
                }
                _ => (radius, height),
            };
            let mut points = [None; 2];
            let mut drawn = None;
            if kind == ObjectKind::Placeable {
                drawn = (!facts.drawn.is_empty()).then(|| Drawn {
                    boxes: facts.drawn.clone(),
                    at: entity.position,
                    yaw: facts.yaw,
                });
                (feet[2], height) = hung(level, feet, height);
                for (slot, point) in points.iter_mut().zip(facts.action_points(feet)) {
                    *slot = Some(point);
                }
            }
            Some(Candidate {
                index,
                kind,
                feet,
                radius,
                height,
                ahead: kind == ObjectKind::Creature && crate::world::party_member(entity),
                points,
                drawn,
            })
        })
        .collect()
}

/// Where a placeable standing at `at` (metres) with a volume `height` tall
/// is picked from, and how tall: from its own height on the floor; one
/// hung over the floor (Yavin Station's door panels, invisible before
/// their consoles, 1.1 to 1.7 m up) from the floor up past it; one over
/// no floor (in a wall's alcove) about where it hangs. Its height and
/// the volume's as they are with no navigation mesh to tell.
pub fn hung(level: &Level, at: Vec3, height: f32) -> (f32, f32) {
    let Some(nav) = level.nav() else {
        return (at[2], height);
    };
    match nav.height(at, height, height) {
        Some(floor) if floor < at[2] => (floor, height + at[2] - floor),
        Some(_) => (at[2], height),
        None => (at[2] - height * 0.5, height),
    }
}

/// Whether `entity` is a trap the party detected that still springs.
fn seen_trap(facts: &crate::module::ObjectData, entity: &EntityState) -> bool {
    use crate::snapshot::trap;
    facts.trap.is_some()
        && entity.object.is_some_and(|object| {
            object.trap & trap::PARTY_SEES != 0 && object.trap & trap::DISABLED == 0
        })
}

/// Whether nothing solid stands between `from` and `to` (metres), doors as
/// `states` has them, but object `index` itself.
pub fn in_sight(level: &Level, states: Option<&[u8]>, from: Vec3, to: Vec3, index: u32) -> bool {
    let trace = level.line(states, from, to);
    crate::world::unobstructed(&trace) || trace.entity == Some(index)
}

/// `in_sight`, or the line gets within `SIGHT_SLACK` of `to`: a point on or
/// just inside the object's own body, the bench it stands on or the wall it
/// is fixed to does not hide it, while a wall in front still does. The
/// crosshair picks by it (`seen`), and a use goes by it (`uses::may_use`),
/// so what the crosshair offers to use is used: the Ebon Hawk's lift
/// controls, flush with the wall, were offered and never used (issue 237).
/// Placeables never hide anything from it (`Level::sight_states`): the
/// Ithorian held in the force cage of the Exchange on Telos is talked to
/// through the cage's walls, as in TSL.
pub fn in_sight_near(
    level: &Level,
    states: Option<&[u8]>,
    from: Vec3,
    to: Vec3,
    index: u32,
) -> bool {
    in_sight_near_with_rules(level, states, from, to, index, &rules::DEFAULTS)
}

/// [`in_sight_near`] reading a live [`rules::RuleBook`].
pub fn in_sight_near_with_rules(
    level: &Level,
    states: Option<&[u8]>,
    from: Vec3,
    to: Vec3,
    index: u32,
    book: &rules::RuleBook,
) -> bool {
    let sight = level.sight_states(states, Some(index));
    let trace = level.line(sight.as_deref().or(states), from, to);
    crate::world::unobstructed(&trace)
        || trace.entity == Some(index)
        || (!trace.start_solid
            && math::length(math::sub(to, trace.end)) <= book.targeting.pick.sight_slack)
}

/// Whether `candidate` is in sight of `from` (metres) for the crosshair of a
/// player with its feet at `user`: the line to its middle or its top
/// (`in_sight_near`, Peragus' consoles), or the line a use looks along
/// (`seen_at_action_point`).
fn seen(sight: &Sight<'_>, from: Vec3, user: Vec3, candidate: &Candidate) -> bool {
    body_seen(sight, from, candidate) || seen_at_action_point(sight, from, user, candidate)
}

/// Whether the line from `from` (metres) to `candidate`'s middle or its top
/// is clear (`in_sight_near`).
fn body_seen(sight: &Sight<'_>, from: Vec3, candidate: &Candidate) -> bool {
    [0.5, 1.0]
        .into_iter()
        .any(|share| sight.sees(from, candidate.up(share), candidate.index))
}

/// Whether the line from `from` to where a use by a player with its feet at
/// `user` looks at `candidate` (`Candidate::action_sight`) is clear. A use
/// goes by that line (`uses::may_use`), so the crosshair offers what is
/// used from its action point though a solid stands round its body: the
/// force cage round Lonna Vash's body on Korriban, which a player could
/// search only by jumping over the cage. One with its action point behind
/// a wall stays hidden.
fn seen_at_action_point(sight: &Sight<'_>, from: Vec3, user: Vec3, candidate: &Candidate) -> bool {
    candidate
        .action_sight(user)
        .is_some_and(|to| sight.sees(from, to, candidate.index))
}

/// Where along `look` (metres from its start) it enters `candidate`'s
/// cylinder, if it does.
fn enters(look: &Look, candidate: &Candidate) -> Option<f32> {
    let (o, d) = (look.from, look.forward);
    let (px, py) = (o[0] - candidate.feet[0], o[1] - candidate.feet[1]);
    let a = d[0] * d[0] + d[1] * d[1];
    let b = 2.0 * (px * d[0] + py * d[1]);
    let c = px * px + py * py - candidate.radius * candidate.radius;
    let inside_z = |t: f32| {
        let z = o[2] + d[2] * t - candidate.feet[2];
        (0.0..=candidate.height).contains(&z)
    };
    if a < 1e-6 {
        // Straight up or down: inside the circle, through its top or foot.
        return (c <= 0.0).then(|| {
            let t = if d[2] > 0.0 {
                candidate.feet[2] - o[2]
            } else {
                o[2] - candidate.feet[2] - candidate.height
            };
            t.fmax(0.0)
        });
    }
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return None;
    }
    let root = disc.sqrt();
    [(-b - root) / (2.0 * a), (-b + root) / (2.0 * a)]
        .into_iter()
        .find(|&t| t >= 0.0 && inside_z(t))
}

/// What the player can see: the level with its doors as `states` has them, and whoever is seen
/// through a doorway into another cell.
///
/// `elsewhere` answers for a line from one place to another (metres) that ends at the object with
/// this number, when one of its ends is in another cell. It says whether the line gets there, and
/// `None` for a line that stays in this level.
#[derive(Clone, Copy)]
pub struct Sight<'a> {
    pub level: &'a Level,
    pub states: Option<&'a [u8]>,
    pub elsewhere: &'a dyn Fn(Vec3, Vec3, u32) -> Option<bool>,
}

impl<'a> Sight<'a> {
    /// In this level alone.
    pub fn here(level: &'a Level, states: Option<&'a [u8]>) -> Self {
        Sight {
            level,
            states,
            elsewhere: &|_, _, _| None,
        }
    }

    /// `in_sight_near`, also from one cell into another.
    pub fn sees(&self, from: Vec3, to: Vec3, index: u32) -> bool {
        (self.elsewhere)(from, to, index)
            .unwrap_or_else(|| in_sight_near(self.level, self.states, from, to, index))
    }
}

/// The object `look` picks among `candidates` (see the module
/// documentation), by its number.
pub fn pick(
    level: &Level,
    states: Option<&[u8]>,
    look: &Look,
    looker: &Looker,
    candidates: &[Candidate],
) -> Option<u32> {
    pick_in_sight(&Sight::here(level, states), look, looker, candidates)
}

/// `pick` with whoever is seen through a doorway.
pub fn pick_in_sight(
    sight: &Sight<'_>,
    look: &Look,
    looker: &Looker,
    candidates: &[Candidate],
) -> Option<u32> {
    let (level, states) = (sight.level, sight.states);
    // Clear of the player's body where it must be (`Candidate::ahead`).
    let clear = |candidate: &&Candidate| {
        let (dx, dy) = (
            candidate.feet[0] - looker.feet[0],
            candidate.feet[1] - looker.feet[1],
        );
        !candidate.ahead || dx * looker.facing[0] + dy * looker.facing[1] > candidate.radius
    };
    let near =
        |candidate: &&Candidate| candidate.flat_distance(looker.feet) <= RANGE && clear(candidate);
    // The crosshair's ray, as far as the range reaches past the camera.
    let length = RANGE + math::flat_distance(look.from, looker.feet);
    let end = math::mad(look.from, length, look.forward);
    let ray = |states: Option<&[u8]>| {
        level.with(states, |world| {
            world.trace(look.from, end, &Extents::POINT, Contents::SOLID)
        })
    };
    // The ray as it meets objects (a placeable is picked by its own body),
    // and as far as the player sees along it, past every placeable.
    let trace = ray(states);
    let past = level.sight_states(states, None);
    let solid = ray(past.as_deref().or(states)).fraction * length;
    // Whether the ray gets as far as `t` to a candidate in another cell, or from one.
    let elsewhere = |t: f32, index: u32| {
        let at = math::mad(look.from, t, look.forward);
        (sight.elsewhere)(look.from, at, index).map(|reaches| reaches && t <= length)
    };
    // The nearest of all hits along the ray wins, as in KOTOR: a creature
    // before a placeable's drawn mesh is picked, one behind it is not.
    let hit = candidates
        .iter()
        .filter(near)
        .filter_map(|candidate| {
            let at = if trace.fraction < 1.0 && trace.entity == Some(candidate.index) {
                trace.fraction * length
            } else {
                // A volume poking through a wall is not hit through it, but
                // one used from an action point in sight is.
                let volume = enters(look, candidate).filter(|t| {
                    elsewhere(*t, candidate.index).unwrap_or_else(|| {
                        (*t <= solid && body_seen(sight, look.from, candidate))
                            || seen_at_action_point(sight, look.from, looker.feet, candidate)
                    })
                });
                // A drawn mesh is hit where the ray meets it before a wall.
                let drawn = candidate
                    .drawn
                    .as_ref()
                    .and_then(|drawn| drawn.entered(look))
                    .filter(|t| elsewhere(*t, candidate.index).unwrap_or(*t <= solid.fmin(length)));
                volume.into_iter().chain(drawn).reduce(fmin)?
            };
            Some((at, candidate.index))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, index)) = hit {
        return Some(index);
    }
    // Soft aim: the nearest the crosshair, in sight.
    let cone = math::sin_cos_deg(CONE_DEGREES).1;
    let soft = candidates
        .iter()
        .filter(near)
        .filter_map(|candidate| {
            let to = math::sub(candidate.middle(), look.from);
            let cos = math::dot(to, look.forward) / math::length(to).fmax(1e-6);
            (cos >= cone && seen(sight, look.from, looker.feet, candidate))
                .then_some((cos, candidate.index))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, index)) = soft {
        return Some(index);
    }
    // At its feet: the nearest within reach in front, in sight of its
    // eyes.
    let eyes = [looker.feet[0], looker.feet[1], looker.feet[2] + EYES];
    candidates
        .iter()
        .filter(clear)
        .filter(|candidate| seen(sight, eyes, looker.feet, candidate))
        .filter_map(|candidate| {
            crate::containers::ahead(looker.feet, looker.facing, candidate.feet)
                .map(|distance| (distance, candidate.index))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, index)| index)
}

/// The objects that Swap to previous and next interaction step through once
/// the target's own interactions run out: every object within `pick`'s
/// range of the player and in sight of its eyes, in any direction (a
/// companion beside or behind the player too), left to right round the
/// player as the view faces, from straight behind on the left to straight
/// behind on the right. Each comes with its bearing from the way the view
/// faces (degrees across the floor, to the right above 0). The game may
/// leave some out (only enemies while one is in reach) before it steps
/// (`step_order`, `nearest_step`).
pub fn stepping(
    level: &Level,
    states: Option<&[u8]>,
    look: &Look,
    looker: &Looker,
    candidates: &[Candidate],
) -> Vec<(f32, u32)> {
    stepping_in_sight(&Sight::here(level, states), look, looker, candidates)
}

/// The objects of `stepping`'s list, by their numbers, in its order.
pub fn step_order(placed: &[(f32, u32)]) -> Vec<u32> {
    placed.iter().map(|(_, index)| *index).collect()
}

/// The object of `stepping`'s list nearest the way the view faces (the
/// least turn across the floor): the one Swap to previous or next
/// interaction picks while there is no target.
pub fn nearest_step(placed: &[(f32, u32)]) -> Option<u32> {
    placed
        .iter()
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()).then(a.1.cmp(&b.1)))
        .map(|(_, index)| *index)
}

/// `stepping` with whoever is seen through a doorway.
pub fn stepping_in_sight(
    sight: &Sight<'_>,
    look: &Look,
    looker: &Looker,
    candidates: &[Candidate],
) -> Vec<(f32, u32)> {
    let flat = [look.forward[0], look.forward[1]];
    let norm = (flat[0] * flat[0] + flat[1] * flat[1]).sqrt().fmax(1e-6);
    let (ahead, right) = (
        [flat[0] / norm, flat[1] / norm],
        [flat[1] / norm, -flat[0] / norm],
    );
    let eyes = [looker.feet[0], looker.feet[1], looker.feet[2] + EYES];
    let mut placed: Vec<(f32, u32)> = candidates
        .iter()
        .filter(|candidate| candidate.flat_distance(looker.feet) <= RANGE)
        .filter(|candidate| seen(sight, eyes, looker.feet, candidate))
        .map(|candidate| {
            let to = math::sub(candidate.middle(), looker.feet);
            let along = to[0] * ahead[0] + to[1] * ahead[1];
            let across = to[0] * right[0] + to[1] * right[1];
            (math::atan2_deg(across, along), candidate.index)
        })
        .collect();
    placed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    placed
}

/// Those of `candidates` that `pick` may choose for `looker`: within its
/// range, or within reach in front (its last resort). It traces a line of
/// sight to each it weighs, and the rest could never be chosen.
pub fn weighed(candidates: &[Candidate], looker: &Looker) -> Vec<Candidate> {
    candidates
        .iter()
        .filter(|candidate| {
            candidate.flat_distance(looker.feet) <= RANGE
                || crate::containers::ahead(looker.feet, looker.facing, candidate.feet).is_some()
        })
        .cloned()
        .collect()
}

/// What may be done to a target (T8), the first the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// A shut door, a container (a locked one tries the party's key).
    Open,
    /// A useable placeable; an open door (its click script).
    Use,
    /// An open door the player could open again, closed (QUIRKS.md
    /// Q-0330: KOTOR's player never closes a door).
    Close,
    /// A creature that speaks.
    Talk,
    /// A creature that carries characters: the first free seat on it
    /// (`Action::EnterSeat`).
    Ride {
        seat: u8,
    },
    /// Security, with a spike the party carries (by script object id) or
    /// none.
    Unlock {
        spike: Option<u32>,
    },
    /// A downed party member, revived by holding use on it (`Reviving`).
    Revive,
    /// A hostile creature, an item the player's body wears used on it (a
    /// droid's utility item: `Action::UseItem`), from within its spell's
    /// reach (decimetres).
    Item {
        item: u32,
        reach_dm: u16,
    },
    /// A trap the party detected: disarmed, or recovered for its kit.
    Disarm,
    Recover,
    /// TSL's: a mine the party carries set on a locked door or placeable,
    /// to blast its lock (`Action::Mine`): the kit item chosen (`kits`),
    /// else the one the sim picks.
    Mine {
        kit: Option<u32>,
    },
    /// A locked door or placeable that may be bashed, attacked with what
    /// the character has in hand until it breaks (`Action::Bash`). KOTOR's
    /// menu offers it as "Bash" (string 368) beside Open and Security.
    /// Only the classic mode offers it (`bash`): in the action combat the
    /// player breaks a lock with the attack button.
    Bash,
}

/// Whether Bash may be picked on `facts` as `state` has it. The object is a
/// door or placeable that may be bashed (`ObjectState::bashable`: locked,
/// not `Plot`, with hit points left). A door that stands open is not
/// offered, because KOTOR lets no one target an open door.
pub fn bashable(facts: &crate::module::ObjectData, state: &crate::snapshot::ObjectState) -> bool {
    let object = matches!(facts.kind, ObjectKind::Door | ObjectKind::Placeable);
    let open_door = facts.kind == ObjectKind::Door && state.state != 0;
    object && !open_door && state.bashable(facts)
}

/// `choices` with Bash added last where it may be picked (`bashable`),
/// when `offered`. The caller offers it while a mod replaces the game's
/// combat actions (the classic mode), because the attack button does not
/// swing then.
pub fn bash(
    mut choices: Vec<Choice>,
    facts: &crate::module::ObjectData,
    state: &crate::snapshot::ObjectState,
    offered: bool,
) -> Vec<Choice> {
    if offered && bashable(facts, state) {
        choices.push(Choice::Bash);
    }
    choices
}

/// The first free seat on the creature `id`, when a mod's record says that
/// characters can ride it.
pub fn saddle(level: &Level, snapshot: &Snapshot, id: SimId) -> Option<u8> {
    let (body, seats) = craft_of(snapshot, id)?;
    let mount = level.vehicles().mount(body.class)?;
    let mut both = mount.seats.seats.iter().zip(&seats.0);
    let free = both.position(|(seat, taken)| taken.occupant.is_none() && !seat.is_locked(taken))?;
    u8::try_from(free).ok()
}

fn craft_of(
    snapshot: &Snapshot,
    id: SimId,
) -> Option<(&sim_world::craft::CraftBody, &sim_world::craft::Seats)> {
    let (_, state) = snapshot.crafts.iter().find(|(craft, _)| *craft == id)?;
    state.body.as_ref().zip(state.seats.as_ref())
}

/// `choices` with the ride on a creature that has a free `seat` (`saddle`). A
/// creature with a conversation is talked to first, because a quest may need it.
/// Any other creature is ridden first.
pub fn ride(
    mut choices: Vec<Choice>,
    facts: &crate::module::ObjectData,
    seat: Option<u8>,
    hostile: bool,
) -> Vec<Choice> {
    if let Some(seat) = seat.filter(|_| !hostile) {
        let first = facts.conversation.is_empty();
        let at = if first { 0 } else { choices.len() };
        choices.insert(at, Choice::Ride { seat });
    }
    choices
}

/// What the character choosing brings to a lock: offered Security only
/// with ranks in it (K1 lists the skill for no one else), with the best
/// spike the party carries, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Security {
    pub spike: Option<u32>,
}

/// What the character choosing brings to a mine: offered only with ranks in
/// Demolitions (K1's menu asks the skill's use as it does Security's), with
/// whether the mine's row has a kit to recover (`recover`) and, in TSL,
/// whether the party carries a kit to set on a lock (`lock_mine`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Demolitions {
    pub recover: bool,
    pub lock_mine: bool,
}

/// Whether `facts` in `state` is a placeable with a `hostile` appearance whose
/// effective faction is currently hostile to the player under `standing`.
pub fn hostile_placeable(
    facts: &crate::module::ObjectData,
    state: &crate::snapshot::ObjectState,
    standing: Option<crate::module::Standing>,
) -> bool {
    crate::world::objects::attackable(
        facts,
        state,
        state.faction.unwrap_or(facts.faction),
        standing,
    )
}

/// What may be done to an object of `kind` with `facts` in `state`: a
/// locked door or container is opened (tried with the party's key, else
/// its fail-to-open script) or unlocked by a character with `security`
/// (and the spike carried, if any) unless only its key opens it;
/// a shut door or a container opened; an open door closed where it may be
/// (`uses::closable`), and used; a useable placeable used; a creature not
/// hostile and not stunned that speaks (a conversation or a dialogue hook)
/// talked to; by a character with `demolitions`, a disarmable trap the party
/// sees recovered where its row has a kit, and in TSL a mine set on a
/// locked door or placeable a mine may blast (`traps::blastable`) where the
/// party carries one. Nothing else. Such a trap is also disarmed when it is
/// hostile to the party (`trap::HOSTILE`). Recovering asks nothing of the
/// trap's faction.
pub fn choices(
    kind: ObjectKind,
    facts: &crate::module::ObjectData,
    state: crate::snapshot::ObjectState,
    hostile: bool,
    stunned: bool,
    security: Option<Security>,
    demolitions: Option<Demolitions>,
) -> Vec<Choice> {
    let Demolitions { recover, lock_mine } = demolitions.unwrap_or(Demolitions {
        recover: false,
        lock_mine: false,
    });
    let skilled = demolitions.is_some();
    let locked = state.locked(facts.opens);
    let key_only = facts.lock.as_ref().is_some_and(|lock| lock.key_required);
    let unlock = || {
        let mut all = vec![Choice::Open];
        if let Some(Security { spike }) = security.filter(|_| !key_only) {
            all.push(Choice::Unlock { spike: None });
            all.extend(spike.map(|spike| Choice::Unlock { spike: Some(spike) }));
        }
        all
    };
    let mined = |mut all: Vec<Choice>| {
        all.extend(
            (skilled && lock_mine && crate::traps::blastable(facts, locked))
                .then_some(Choice::Mine { kit: None }),
        );
        all
    };
    match kind {
        ObjectKind::Door if locked && state.state == 0 => mined(unlock()),
        ObjectKind::Door if state.state == 0 => vec![Choice::Open],
        ObjectKind::Door if crate::uses::closable(facts, &state) => {
            vec![Choice::Close, Choice::Use]
        }
        ObjectKind::Door => vec![Choice::Use],
        ObjectKind::Placeable if hostile => Vec::new(),
        ObjectKind::Placeable if facts.container && locked => mined(unlock()),
        ObjectKind::Placeable if locked => mined(vec![Choice::Use]),
        ObjectKind::Placeable if facts.container => vec![Choice::Open],
        ObjectKind::Placeable => vec![Choice::Use],
        ObjectKind::Trigger
            if skilled
                && state.trap & crate::snapshot::trap::PARTY_SEES != 0
                && facts.trap.as_ref().is_some_and(|trap| trap.disarmable) =>
        {
            let mut all = Vec::new();
            if state.trap & crate::snapshot::trap::HOSTILE != 0 {
                all.push(Choice::Disarm);
            }
            if recover {
                all.push(Choice::Recover);
            }
            all
        }
        ObjectKind::Creature => {
            if crate::script::hooks::speaks(facts) && !hostile && !stunned {
                vec![Choice::Talk]
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    }
}

/// `choices` with the mine on a lock offered once for each kit item the
/// party carries (`kits`, by script object id), as TSL's menu lists each
/// kit the party has, in place of the one mine `choices` offers.
pub fn kits(choices: Vec<Choice>, kits: &[u32]) -> Vec<Choice> {
    choices
        .into_iter()
        .flat_map(|choice| match choice {
            Choice::Mine { kit: None } if !kits.is_empty() => kits
                .iter()
                .map(|kit| Choice::Mine { kit: Some(*kit) })
                .collect(),
            _ => vec![choice],
        })
        .collect()
}

/// What a choice asks of the host (`crate::action`): none for a revive,
/// whose body goes as `Action::Revive` when its hold begins and which the
/// player's held use does (`Reviving`), nor for an item, whose user and
/// target go as `Action::UseItem`, nor for a ride, which goes as
/// `Action::EnterSeat`.
pub fn ask(choice: Choice, object: u32, kind: ObjectKind) -> Option<crate::action::Action> {
    use crate::action::{Action, Verb};
    let verb = match (choice, kind) {
        (Choice::Unlock { spike }, _) => return Some(Action::Unlock { object, spike }),
        (Choice::Revive | Choice::Item { .. } | Choice::Ride { .. }, _) => return None,
        (Choice::Disarm, _) => return Some(Action::Disarm(object)),
        (Choice::Recover, _) => return Some(Action::Recover(object)),
        (Choice::Mine { kit }, _) => return Some(Action::Mine { object, kit }),
        (Choice::Bash, _) => return Some(Action::Bash(object)),
        (Choice::Open, _) | (Choice::Use, ObjectKind::Door) => Verb::Open,
        (Choice::Close, _) => Verb::Close,
        (Choice::Use, _) => Verb::Use,
        (Choice::Talk, _) => Verb::Talk,
    };
    Some(Action::Use { object, verb })
}

/// How far (metres, across the floor) a choice reaches: its verb's
/// (`world::uses::reach`); an item its spell's; a mine's disarm or recover
/// `traps::REACH_M` from its middle; Security and a revive a container's.
pub fn reach(choice: Choice, kind: ObjectKind) -> f32 {
    match choice {
        Choice::Item { reach_dm, .. } => return f32::from(reach_dm) / 10.0,
        Choice::Disarm | Choice::Recover => return crate::traps::REACH_M,
        Choice::Ride { .. } => return rules::vehicles::seats::REACH_M,
        _ => {}
    }
    match ask(choice, 0, kind) {
        Some(crate::action::Action::Use { verb, .. }) => crate::uses::reach(kind, verb),
        _ => crate::containers::REACH,
    }
}

/// How far from a door's action point (metres, across the floor) a
/// character uses it, past its personal space (K1's and TSL's
/// `CSWSCreature::GetUseRange`).
pub const DOOR_POINT_REACH: f32 = rules::interaction::using::DOOR_POINT_REACH_M;

/// How far from its action point (metres, across the floor) a player uses
/// a door: `DOOR_POINT_REACH` past a humanoid's personal space.
pub fn door_point_reach() -> f32 {
    door_point_reach_with_rules(&rules::DEFAULTS)
}

/// [`door_point_reach`] reading a live [`rules::RuleBook`].
pub fn door_point_reach_with_rules(book: &rules::RuleBook) -> f32 {
    book.interaction.using.door_point_reach_m + crate::world::strikes::humanoid_space(0.0)
}

fn floored_point(
    level: &Level,
    points: impl IntoIterator<Item = Vec3>,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let origin = |at: Vec3| {
        let [x, y, z] = math::scale(at, 1.0 / UNIT);
        [x, y, z - crate::motion::SOLE_Z]
    };
    // A point is on the floor by its x and y, as `walk::on_floor` stands it:
    // an object's points keep its own height, under a ramp rising to it (Taris'
    // Upper Sewers door before the rancor, 0.5 m under its floor).
    let floored: Vec<Vec3> = points
        .into_iter()
        .map(|point| crate::walk::on_floor_with_rules(level, origin(point), book))
        .collect();
    let point = floored
        .iter()
        .find(|point| crate::walk::on_mesh_with_rules(level, **point, book))
        .or(floored.first())?;
    Some(feet_at(*point))
}

/// A door's action point for a user at `from` (feet, metres), on the
/// floor (feet, metres): of its two (`ObjectData::action_points`) the
/// nearer, unless only the other stands on the walkable floor, as the
/// exes' `CSWSDoor::GetNearestActionPoint` picks it; `None` for a door
/// without them (or anything else).
pub fn action_point(level: &Level, facts: &crate::module::ObjectData, from: Vec3) -> Option<Vec3> {
    action_point_with_rules(level, facts, from, &rules::DEFAULTS)
}

/// [`action_point`] reading a live [`rules::RuleBook`].
pub fn action_point_with_rules(
    level: &Level,
    facts: &crate::module::ObjectData,
    from: Vec3,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    if facts.kind != ObjectKind::Door {
        return None;
    }
    floored_point(level, facts.action_points(from), book)
}

/// A placeable's action point for a user at `from` (feet, metres), on the
/// floor (feet, metres), translated to where the placeable stands at
/// `feet` so dynamically spawned placeables keep their action points around
/// them: of its `ObjectData::action_points` the nearer, unless only another
/// stands on the walkable floor; `None` without them (or anything else).
pub fn placeable_point(
    level: &Level,
    facts: &crate::module::ObjectData,
    feet: Vec3,
    from: Vec3,
) -> Option<Vec3> {
    if facts.kind != ObjectKind::Placeable || facts.use_points.is_empty() {
        return None;
    }
    let shift = math::sub(feet, facts.position);
    let from_in_facts = math::sub(from, shift);
    let points = facts
        .action_points(from_in_facts)
        .into_iter()
        .map(|point| std::array::from_fn(|axis| point[axis] + shift[axis]));
    floored_point(level, points, &rules::DEFAULTS)
}

/// Where a walk to do a choice heads (feet, metres), how near it must
/// come (metres, across the floor) for the choice to be done there, and
/// the farthest the choice reaches from it (`reach`), where a walk that
/// can come no nearer does it (`Walk::stride`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub at: Vec3,
    pub within: f32,
    pub reach: f32,
}

impl Spot {
    /// `choice` on an object of `kind` standing at `feet`: within the
    /// choice's `arrival`.
    pub fn plain(feet: Vec3, choice: Choice, kind: ObjectKind) -> Spot {
        Spot {
            at: feet,
            within: arrival(choice, kind),
            reach: reach(choice, kind),
        }
    }

    /// `choice` on the object of `facts` standing at `feet`, by a player
    /// at `from` (feet, metres): a door with action points from the one on
    /// the player's side (`action_point`), within `ARRIVE` of
    /// `door_point_reach`, as KOTOR walks a creature to it, never into a
    /// wide door's face; a placeable with action points (`placeable_point`)
    /// when used, opened, or unlocked from the nearest walkable one;
    /// anything else `plain`.
    pub fn of(
        level: &Level,
        choice: Choice,
        facts: &crate::module::ObjectData,
        feet: Vec3,
        from: Vec3,
    ) -> Spot {
        if let Some(at) = action_point(level, facts, from) {
            return Spot {
                at,
                within: door_point_reach() * ARRIVE,
                reach: door_point_reach(),
            };
        }
        if matches!(
            choice,
            Choice::Use | Choice::Open | Choice::Unlock { .. } | Choice::Bash
        ) && let Some(at) = placeable_point(level, facts, feet, from)
        {
            return Spot::plain(at, choice, facts.kind);
        }
        Spot::plain(feet, choice, facts.kind)
    }

    /// `choice` on target `index` of `snapshot`, of `kind` standing at
    /// `feet`, by `player`: `of` with its facts, else `plain`; for a
    /// placeable without action points whose drawn shape stands nearer, its
    /// walk targets the shape's front point (`uses::body_point`).
    pub fn in_snapshot(
        level: &Level,
        snapshot: &Snapshot,
        (index, kind): (u32, ObjectKind),
        choice: Choice,
        feet: Vec3,
        player: &crate::motion::MotionState,
    ) -> Spot {
        let target = (index, kind);
        let book = &rules::DEFAULTS;
        Spot::in_snapshot_with_rules(level, snapshot, target, choice, feet, player, book)
    }

    /// [`Self::in_snapshot`] reading a live [`rules::RuleBook`] for the reach of a ride.
    pub fn in_snapshot_with_rules(
        level: &Level,
        snapshot: &Snapshot,
        (index, kind): (u32, ObjectKind),
        choice: Choice,
        feet: Vec3,
        player: &crate::motion::MotionState,
        book: &rules::RuleBook,
    ) -> Spot {
        let from = feet_of(player);
        let instances = Instances::in_snapshot(level, snapshot);
        let facts = entity(snapshot, index).and_then(|entity| instances.of_entity(entity));
        let mut spot = match facts {
            Some(facts) => Spot::of(level, choice, facts, feet, from),
            None => Spot::plain(feet, choice, kind),
        };
        if kind == ObjectKind::Placeable
            && matches!(choice, Choice::Use | Choice::Open)
            && facts.is_none_or(|facts| facts.use_points.is_empty())
            && let Some(body) = crate::uses::body_point(level, index, feet, from)
            && math::flat_distance(body, from) < math::flat_distance(spot.at, from)
        {
            spot.at = body;
        }
        // A rider gets on beside the creature and not at its feet.
        if let Choice::Ride { seat } = choice
            && let Some((body, _)) =
                entity(snapshot, index).and_then(|creature| craft_of(snapshot, creature.id))
            && let Some(mount) = level.vehicles().vehicle(body.class)
        {
            let far = |at: &Vec3| math::length(math::sub(*at, from));
            let beside = (mount.exits(usize::from(seat)).into_iter())
                .map(|at| body.body.point(at).map(|metres| metres as f32))
                .min_by(|a, b| far(a).total_cmp(&far(b)));
            spot.at = beside.unwrap_or(spot.at);
            spot.reach = ride_reach(book.vehicles.seats.reach_m);
            spot.within = spot.reach * ARRIVE;
        }
        spot
    }

    /// How far from `at` (metres, across the floor) a walk to do `choice`
    /// here heads: halfway into the arrival; a trap's `TRAP_CLEAR_M`
    /// outside the trap's circle (`traps::RADIUS_M`), as KOTOR disarms from
    /// beside a mine, never on it: the stop of a run slides on.
    pub fn stand_off(&self, choice: Choice) -> f32 {
        match choice {
            Choice::Disarm | Choice::Recover => trap_stand_off(),
            _ => self.within * rules::targeting::walk::SHARE,
        }
    }
}

/// How far from a mine (metres, across the floor) a walk to disarm or
/// recover it stops.
fn trap_stand_off() -> f32 {
    crate::traps::RADIUS_M + TRAP_CLEAR_M
}

/// How near its target (metres, across the floor) a walk to do `choice`
/// has arrived: `ARRIVE` of its reach; a trap's `TRAP_ARRIVE_M` beyond
/// where it stops (`trap_stand_off`), still outside the trap.
fn arrival(choice: Choice, kind: ObjectKind) -> f32 {
    match choice {
        Choice::Disarm | Choice::Recover => trap_stand_off() + TRAP_ARRIVE_M,
        _ => reach(choice, kind) * ARRIVE,
    }
}

/// How far across the floor (metres) a character rides a creature from, when it
/// reaches `reach` metres. The reach counts from the middle of the character,
/// which is over the floor.
fn ride_reach(reach: f32) -> f32 {
    let high = crate::motion::SOLE_Z * UNIT;
    (reach * reach - high * high).fmax(0.0).sqrt()
}

/// Whether `choice` is a skill's use the host breaks off when its user
/// moves (Security, a mine disarmed, recovered or set on a door:
/// `world::traps::skill_uses`), so a walk to do it ends standing still.
fn stands_for(choice: Choice) -> bool {
    matches!(
        choice,
        Choice::Unlock { .. } | Choice::Disarm | Choice::Recover | Choice::Mine { .. }
    )
}

/// How long a walk to a target may last (ms), and how many times its
/// walker may stall.
pub const WALK_MS: u64 = rules::targeting::walk::WALK_MS;
const STALLS: u8 = rules::targeting::walk::STALLS;
/// What share of a choice's reach a walk ends within.
const ARRIVE: f32 = rules::targeting::walk::ARRIVE;
/// How far outside a mine's circle a walk to it stops, and how much
/// farther it has arrived (metres).
const TRAP_CLEAR_M: f32 = rules::targeting::walk::TRAP_CLEAR_M;
const TRAP_ARRIVE_M: f32 = rules::targeting::walk::TRAP_ARRIVE_M;
/// How far (metres) a target may move before its walk is planned again.
const MOVED: f32 = rules::targeting::walk::MOVED;
/// The rings round a target a walk no way leads to the front of looks for
/// a stand on (shares of its arrival), and how many places to a ring.
const ROUND_RINGS: [f32; 3] = rules::targeting::walk::ROUND_RINGS;
const ROUND_DIRECTIONS: u8 = rules::targeting::walk::ROUND_DIRECTIONS;

/// A walk to a target to do a choice there (T16, T17): a walker to a point
/// before the target inside the choice's reach, or, where no route leads
/// (a door that leads out stands on the faces before it), straight at that
/// point; planned again when the target moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Walk {
    pub object: u32,
    pub choice: Choice,
    walker: crate::walk::Walker,
    /// Where the target stood when the walk was planned (metres).
    toward: Vec3,
    direct: bool,
    started_ms: u64,
    /// The nearest the walk has come to its target (metres, across the
    /// floor), and since when.
    nearest: f32,
    nearest_ms: u64,
    /// Link crossing `(link_index, reverse)` already requested via
    /// `Action::CrossLink` in `GroundNav` mode.
    cross_sent: Option<(u32, bool)>,
    /// Whether the authority snapshot has already reflected the active
    /// `GroundNav` crossing for `cross_sent`, so a mid-arc server abort is
    /// recognized immediately without waiting for timeout.
    cross_observed: bool,
    /// Number of times authority aborted a `GroundNav` link crossing for this
    /// walk, preventing infinite retries on a permanently blocked arc.
    cross_aborts: u8,
}

/// What a walk does this step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stride {
    /// The player's command in place of its own.
    Steer(crate::Command),
    /// Within reach (and, for a skill's use, standing still): the choice
    /// is asked now, the walk over.
    Arrived,
    /// Stalled or out of time: the walk is over.
    Unreachable,
}

/// Where the player stands for a walk: its body (`origin`, units) and
/// feet (metres).
fn feet_of(player: &crate::motion::MotionState) -> Vec3 {
    feet_at(player.origin)
}

/// The feet (metres) of a body whose origin is `origin` (units).
pub fn feet_at(origin: Vec3) -> Vec3 {
    math::scale(
        [origin[0], origin[1], origin[2] + crate::motion::SOLE_Z],
        UNIT,
    )
}

impl Walk {
    /// Whether the target still offers the walk's choice (`choices`): a
    /// door opened, a lock picked, a creature turned hostile on the way
    /// ends it.
    pub fn wanted(&self, choices: &[Choice]) -> bool {
        choices.contains(&self.choice)
    }

    /// Whether `player` is near enough `spot` to do its choice without
    /// walking.
    pub fn near(player: &crate::motion::MotionState, spot: Spot) -> bool {
        math::flat_distance(feet_of(player), spot.at) <= spot.within
    }

    /// [`Self::near`] with height-aware multi-storey checking whenever `level`
    /// carries navigation links (Finding 22).
    pub fn near_on_level(
        level: &Level,
        player: &crate::motion::MotionState,
        spot: Spot,
        book: &rules::RuleBook,
    ) -> bool {
        if !Self::near(player, spot) {
            return false;
        }
        if level.nav().is_some_and(|nav| !nav.links.is_empty()) {
            let spot_origin = crate::walk::floor_to_origin(spot.at);
            crate::walk::on_floor_of(player.origin, spot_origin, book)
        } else {
            true
        }
    }

    /// Whether the walk fell back to a direct straight-line approach rather
    /// than a planned navigation mesh route.
    pub fn direct(&self) -> bool {
        self.direct
    }

    /// The underlying path walker.
    pub fn walker(&self) -> &crate::walk::Walker {
        &self.walker
    }

    /// Returns `Some((link_index, reverse))` once when the walk's walker enters
    /// `LinkPhase::InTransit` in `GroundNav` mode so the client can emit
    /// [`crate::action::Action::CrossLink`].
    pub fn take_pending_link_cross(&mut self) -> Option<(u32, bool)> {
        let crossing = self
            .walker
            .link
            .filter(|c| c.phase == crate::walk::LinkPhase::InTransit)?;
        let key = (crossing.link_index, crossing.reverse);
        if self.cross_sent == Some(key) {
            return None;
        }
        self.cross_sent = Some(key);
        self.cross_observed = false;
        Some(key)
    }

    /// A walk from `player` to object `object` to do `choice` at `spot`,
    /// from `now_ms`.
    pub fn new(
        level: &Level,
        ways: &dyn crate::walk::Ways,
        player: &crate::motion::MotionState,
        object: u32,
        spot: Spot,
        choice: Choice,
        now_ms: u64,
    ) -> Walk {
        let mut walk = Walk {
            object,
            choice,
            walker: crate::walk::Walker::new(player.origin),
            toward: spot.at,
            direct: false,
            started_ms: now_ms,
            nearest: f32::MAX,
            nearest_ms: now_ms,
            cross_sent: None,
            cross_observed: false,
            cross_aborts: 0,
        };
        walk.plan(level, ways, player, spot);
        walk
    }

    fn plan(
        &mut self,
        level: &Level,
        ways: &dyn crate::walk::Ways,
        player: &crate::motion::MotionState,
        spot: Spot,
    ) {
        let to = spot.at;
        let feet = feet_of(player);
        let (dx, dy) = (feet[0] - to[0], feet[1] - to[1]);
        let length = (dx * dx + dy * dy).sqrt().fmax(1e-3);
        let stand = spot.stand_off(self.choice);
        let goal = math::scale(
            [
                to[0] + dx / length * stand,
                to[1] + dy / length * stand,
                to[2],
            ],
            1.0 / UNIT,
        );
        let line = [goal[0], goal[1], goal[2] - crate::motion::SOLE_Z];
        let routed =
            |goal: Vec3| crate::walk::route_ways(level, player.origin, goal, ways).is_some();
        let goal = if routed(line) {
            Some(line)
        } else {
            self.round_stand(level, player, spot, &routed)
        };
        self.direct = goal.is_none();
        self.walker = crate::walk::Walker::new(goal.unwrap_or(line));
        self.toward = to;
        self.cross_sent = None;
        self.cross_observed = false;
        self.cross_aborts = 0;
    }

    /// Where a walk heads when no way leads to the stand before its target
    /// (the target stands deep behind a counter, as Mika Dorin does at the
    /// back of Dreshdae's cantina bar on Korriban): the place round the target
    /// nearest the player that a way leads to, on rings `ROUND_RINGS` of the
    /// arrival out from it, `ROUND_DIRECTIONS` places to a ring. Arrived
    /// there, the walk is near enough to do the choice. Only a talk and a
    /// placeable's use look round: any other walk (a door, a lock, a mine)
    /// heads straight at its stand. None when no place round it is led to.
    fn round_stand(
        &self,
        level: &Level,
        player: &crate::motion::MotionState,
        spot: Spot,
        routed: &dyn Fn(Vec3) -> bool,
    ) -> Option<Vec3> {
        if !matches!(self.choice, Choice::Talk | Choice::Use) {
            return None;
        }
        let feet = feet_of(player);
        let mut stands: Vec<(f32, Vec3)> = ROUND_RINGS
            .iter()
            .flat_map(|share| {
                (0..ROUND_DIRECTIONS).map(move |k| {
                    let (sin, cos) =
                        math::sin_cos_deg(360.0 * f32::from(k) / f32::from(ROUND_DIRECTIONS));
                    let far = share * spot.within;
                    [spot.at[0] + far * cos, spot.at[1] + far * sin, spot.at[2]]
                })
            })
            .map(|at| (math::flat_distance(at, feet), at))
            .collect();
        stands.sort_by(|a, b| a.0.total_cmp(&b.0));
        stands.into_iter().find_map(|(_, at)| {
            let origin = math::scale(at, 1.0 / UNIT);
            let origin = [origin[0], origin[1], origin[2] - crate::motion::SOLE_Z];
            let goal = crate::walk::on_floor(level, origin);
            routed(goal).then_some(goal)
        })
    }

    /// Whether the walk has come no nearer `spot` for a walker's stall
    /// (`walk::STALL_MS`) while within the choice's own reach of it: a
    /// counter or a desk between, where no way leads round (Greeta Holda
    /// in Anchorhead's Czerka office, 3.4 m off across hers), as KOTOR's
    /// walk to talk ends where its path does and the conversation starts
    /// there, within range [verify in the exe].
    fn no_nearer(&mut self, player: &crate::motion::MotionState, spot: Spot, now_ms: u64) -> bool {
        let off = math::flat_distance(feet_of(player), spot.at);
        if off < self.nearest - rules::walking::route::HEADWAY * UNIT {
            self.nearest = off;
            self.nearest_ms = now_ms;
        }
        off <= spot.reach && now_ms >= self.nearest_ms + crate::walk::STALL_MS
    }

    /// This step of the walk for `player`, its target's `spot` now, at
    /// `now_ms`, using the default rule book.
    pub fn stride(
        &mut self,
        level: &Level,
        ways: &dyn crate::walk::Ways,
        player: &crate::motion::MotionState,
        spot: Spot,
        now_ms: u64,
    ) -> Stride {
        self.stride_with_rules(level, ways, player, spot, now_ms, &rules::DEFAULTS, false)
    }

    /// Like [`Self::stride`], using the active session's `book` and
    /// observing whether authority currently holds an `InTransit` crossing
    /// for this body (`server_crossing`).
    #[allow(clippy::too_many_arguments)]
    pub fn stride_with_rules(
        &mut self,
        level: &Level,
        ways: &dyn crate::walk::Ways,
        player: &crate::motion::MotionState,
        spot: Spot,
        now_ms: u64,
        book: &rules::RuleBook,
        server_crossing: bool,
    ) -> Stride {
        let late = now_ms >= self.started_ms + WALK_MS;
        if ways.ground_nav()
            && let Some(crossing) = self
                .walker
                .link
                .filter(|c| c.phase == crate::walk::LinkPhase::InTransit)
        {
            if server_crossing {
                self.cross_observed = true;
            } else if self.cross_observed
                && player.ground.is_some()
                && !crate::walk::link_landed(level, player, &crossing, book)
            {
                // Authority aborted the GroundNav arc mid-flight (e.g. wall or
                // NPC hit) and dropped the actor grounded: abort and replan
                // immediately instead of stalling until timeout.
                self.walker.abort_link_crossing(now_ms);
                self.cross_sent = None;
                self.cross_observed = false;
                self.cross_aborts = self.cross_aborts.saturating_add(1);
                if self.cross_aborts >= STALLS {
                    return Stride::Unreachable;
                }
            }
        }
        let in_ground_nav_crossing = ways.ground_nav() && self.walker.in_link_transit();
        if Walk::near_on_level(level, player, spot, book)
            || (!in_ground_nav_crossing && self.no_nearer(player, spot, now_ms))
        {
            return self.arrived(player, late);
        }
        if !in_ground_nav_crossing
            && (late || self.walker.stalls >= STALLS || self.cross_aborts >= STALLS)
        {
            return Stride::Unreachable;
        }
        if !self.walker.is_crossing_link() && math::flat_distance(spot.at, self.toward) > MOVED {
            self.plan(level, ways, player, spot);
        }
        let command = if self.direct {
            crate::walk::toward(player, self.walker.goal)
        } else {
            let cmd = self
                .walker
                .command_with_rules(level, player, now_ms, ways, book);
            if !self.walker.in_link_transit() {
                self.cross_sent = None;
                self.cross_observed = false;
            }
            if ways.ground_nav() && self.walker.in_link_transit() {
                // In GroundNav mode, the authority executes the ballistic arc
                // once `Action::CrossLink` arrives; pause stall tracking and
                // keep the character steady while the arc runs.
                self.walker.pause_stall(now_ms);
                self.nearest_ms = now_ms;
                return Stride::Steer(still(player));
            }
            cmd
        };
        // KOTOR's walk to a clicked target never leaves the area (only a
        // click on the transition does): before a way out it stops, and,
        // stopped, does the choice there if it reaches (C8-42 knocked back
        // behind the Crystal Cave's exit on Dantooine, #255), else is out
        // of reach. Stopped short by its run's slide, it walks on.
        if leaves(ways, player, &command) {
            if moving(player) {
                self.walker.keep_headway(now_ms, player);
                return Stride::Steer(still(player));
            }
            return if math::flat_distance(feet_of(player), spot.at) <= spot.reach {
                self.arrived(player, late)
            } else {
                Stride::Unreachable
            };
        }
        Stride::Steer(command)
    }

    /// The walk arrived: the choice is done, but a skill's use first stops
    /// a run (the slide would carry its user past where it breaks off on
    /// moving).
    fn arrived(&self, player: &crate::motion::MotionState, late: bool) -> Stride {
        if moving(player) && stands_for(self.choice) && !late {
            return Stride::Steer(still(player));
        }
        Stride::Arrived
    }
}

/// Whether `player` moves across the floor.
fn moving(player: &crate::motion::MotionState) -> bool {
    math::length([player.velocity[0], player.velocity[1], 0.0])
        >= rules::movement::ground::STILL_BELOW
}

/// The command that lets `player`'s run slide to a stop, looking as it
/// does.
fn still(player: &crate::motion::MotionState) -> crate::Command {
    let [pitch, yaw, _] = player.view;
    crate::combat::mind::looking(player, pitch, yaw)
}

/// How far past where its run's slide would end (metres) a walk looks for a
/// way out it is not to take.
const EXIT_MARGIN_M: f32 = rules::targeting::walk::EXIT_MARGIN_M;
/// How often along the way it looks (metres): a trigger may be thin.
const EXIT_STEP_M: f32 = 0.25;

/// Whether `command` (or, let go, its run's slide) would carry `player`
/// into a way out `ways` keeps it from (`Ways::leads_out`), looked for
/// every `EXIT_STEP_M` as far as the slide at its speed reaches and
/// `EXIT_MARGIN_M` on: never one it stands in already (where it arrived),
/// whose way the sim has taken or not.
fn leaves(
    ways: &dyn crate::walk::Ways,
    player: &crate::motion::MotionState,
    command: &crate::Command,
) -> bool {
    let body = math::scale(player.origin, UNIT);
    if ways.leads_out(body) {
        return false;
    }
    let speed = math::length([player.velocity[0], player.velocity[1], 0.0]);
    let ahead = speed / crate::motion::FRICTION * UNIT + EXIT_MARGIN_M;
    let steps = (ahead / EXIT_STEP_M).ceil() as usize;
    let out_along = |way: [f32; 2]| {
        let length = math::length([way[0], way[1], 0.0]);
        length > f32::EPSILON
            && (1..=steps).any(|step| {
                let d = ahead * step as f32 / steps as f32;
                ways.leads_out([
                    body[0] + way[0] / length * d,
                    body[1] + way[1] / length * d,
                    body[2],
                ])
            })
    };
    let yaw = math::short_to_degrees(command.angles[1].wrapping_add(player.view_offset[1]));
    let (ahead_of, side, _) = math::angle_vectors([0.0, yaw, 0.0]);
    let (f, r) = (f32::from(command.forward), f32::from(command.right));
    let driven = [ahead_of[0] * f + side[0] * r, ahead_of[1] * f + side[1] * r];
    out_along(driven) || out_along([player.velocity[0], player.velocity[1]])
}

/// The ways a walk to target `object` keeps out of (`Walk::stride`), over
/// the walk's own `ways`: every trigger and door of the snapshot that leads
/// out of the module but the target itself.
pub struct KeptIn<'a> {
    ways: &'a dyn crate::walk::Ways,
    level: &'a Level,
    triggers: Vec<std::sync::Arc<crate::module::ObjectData>>,
    doors: Vec<u32>,
}

impl<'a> KeptIn<'a> {
    pub fn new(
        level: &'a Level,
        ways: &'a dyn crate::walk::Ways,
        snapshot: &Snapshot,
        object: u32,
    ) -> Self {
        let instances = Instances::in_snapshot(level, snapshot);
        let (mut triggers, mut doors) = (Vec::new(), Vec::new());
        for entity in &snapshot.entities {
            let Kind::Object(kind, index) = entity.kind else {
                continue;
            };
            let Some(facts) = instances
                .facts(index)
                .filter(|facts| facts.exit().is_some())
            else {
                continue;
            };
            match kind {
                ObjectKind::Trigger => triggers.push(facts.clone()),
                ObjectKind::Door if index != object => doors.push(index),
                _ => {}
            }
        }
        KeptIn {
            ways,
            level,
            triggers,
            doors,
        }
    }
}

impl crate::walk::Ways for KeptIn<'_> {
    fn door(&self, index: u32) -> crate::ObjectState {
        self.ways.door(index)
    }

    fn walls(&self, face: u32) -> bool {
        self.ways.walls(face)
    }

    fn leads_out(&self, body: Vec3) -> bool {
        self.triggers
            .iter()
            .any(|facts| self.level.in_trigger(facts, body))
            || self
                .doors
                .iter()
                .any(|&index| self.level.at_door(index, body))
    }

    fn link_caps(&self) -> collision::nav::LinkCaps {
        self.ways.link_caps()
    }

    fn link_ok(&self, land_m: Vec3) -> bool {
        self.ways.link_ok(land_m)
    }

    fn ground_nav(&self) -> bool {
        self.ways.ground_nav()
    }

    fn effective_run_mps(&self) -> f32 {
        self.ways.effective_run_mps()
    }
}

/// Computes the controlled body's navigation link capabilities and effective
/// running speed (m/s) from a presented snapshot for client-side target walks
/// (`target_view`, Finding 19, D3, D27).
pub fn body_link_caps(
    level: &Level,
    snapshot: &Snapshot,
    me: &EntityState,
    ground_nav: bool,
    book: &rules::RuleBook,
) -> (collision::nav::LinkCaps, f32) {
    let Some(ps) = me.player.as_ref() else {
        return (collision::nav::LinkCaps::NONE, 0.0);
    };
    let Some(fighter) = me.fighter.as_ref() else {
        return (collision::nav::LinkCaps::NONE, 0.0);
    };
    let instances = Instances::in_snapshot(level, snapshot);
    let (own_body, facts_sheet, is_avatar) = match me.kind {
        Kind::Avatar(seat) => (None, None, Some(seat)),
        Kind::Object(_, index) => {
            let facts = instances.facts(index);
            (
                facts.and_then(|f| f.body.as_ref()),
                facts.and_then(|f| f.sheet.as_ref()),
                None,
            )
        }
        _ => (None, None, None),
    };
    let appearance = own_body.map(|body| body.appearance).or_else(|| {
        is_avatar
            .and_then(|seat| crate::persona::of(&snapshot.personas, seat))
            .map(|persona| persona.appearance)
    });
    let sheet = me.sheet.as_ref().or(facts_sheet);
    let table = crate::world::move_rates(level);
    let disguise = fighter
        .effects
        .disguise(snapshot.time_ms)
        .or_else(|| sheet.and_then(|s| s.gear.disguise))
        .and_then(|app| crate::world::disguise_rates(level, app, fighter.covert.stealth));
    let rates = if disguise.is_some() {
        disguise
    } else {
        let drive_walk = appearance
            .filter(|_| fighter.covert.stealth)
            .and_then(|app| crate::world::drive_walk(level, app));
        crate::walk::rates(
            own_body,
            is_avatar.is_some() || snapshot.leading == Some(me.id),
            drive_walk,
            table,
        )
    };
    let is_legless = appearance.is_some_and(|app| crate::world::legless(level, app, book));
    let walk_only = fighter.effects.worn_traits & crate::combat::gear::traits::WALK_ONLY != 0;
    let stealth_walk = fighter.covert.stealth
        && !sheet.is_some_and(|s| s.feats.has(crate::combat::sheet::feats::STEALTH_RUN));
    crate::world::ground_nav::actor_link_caps(
        rates,
        fighter,
        ps,
        is_legless,
        walk_only,
        stealth_walk,
        false,
        ground_nav,
        snapshot.time_ms,
        book,
    )
}

/// What of the player's own cancels a walk besides moving and jumping: an
/// attack (T17). `steer` counts a blaster's [Feat attack] as one too.
pub const WALK_BREAKS: u16 = crate::buttons::ATTACK | crate::buttons::ALT_ATTACK;
/// What cancels a revive's hold besides moving and jumping: any action,
/// as the host breaks a revive off for one (`falls::ACTING`).
pub const HOLD_BREAKS: u16 = crate::falls::ACTING;

/// The command the player's tick takes: its own (`base`: the keys', a
/// script's), or a walk's or a revive's hold (`piloted`) in its place; and
/// whether `base` cancels it. It cancels it when it moves, jumps, attacks
/// (`Command::attacks`, a blaster's [Feat attack] too) or presses one of
/// `breaks`.
pub fn steer(
    piloted: Option<crate::Command>,
    base: crate::Command,
    breaks: u16,
) -> (crate::Command, bool) {
    let Some(command) = piloted else {
        return (base, false);
    };
    let moved = base.forward != 0 || base.right != 0 || base.up > 0;
    if moved || base.attacks() || base.buttons & breaks != 0 {
        return (base, true);
    }
    (
        crate::Command {
            reply: base.reply,
            weapon: base.weapon,
            force: base.force,
            ..command
        },
        false,
    )
}

/// How long a chosen revive waits for the host to show it under way (ms
/// of the sim): past it, another player revives the body or it is not
/// ahead, and the hold ends.
pub const REVIVE_WAIT_MS: u64 = rules::targeting::revive::WAIT_MS;
/// How far down a reviver looks at the body (degrees).
const REVIVE_PITCH: f32 = rules::targeting::revive::PITCH;

/// A revive chosen in the target block (E on Revive, after any walk
/// there): the body is asked for (`Action::Revive`), and the player's
/// commands hold use (`buttons::USE_HELD`) facing it, standing still,
/// until it stands (`world::falls` does the revive
/// and keeps its rules). It ends on the player's own move, jump or action
/// (`steer` with `HOLD_BREAKS`), on the body standing or going, and when
/// the host's revive by this player breaks off (a hit, the body out of
/// reach) or begins again, or never begins (`REVIVE_WAIT_MS`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reviving {
    /// The body's number as a target.
    pub object: u32,
    began_ms: u64,
    /// When the host's revive by this player began, once seen.
    seen: Option<u64>,
}

impl Reviving {
    /// A hold on target `object` from `now_ms` (the sim's).
    pub fn new(object: u32, now_ms: u64) -> Reviving {
        Reviving {
            object,
            began_ms: now_ms,
            seen: None,
        }
    }

    /// This step's command for `me` reviving `body` (as the snapshot of
    /// `now_ms` has them), or `None` when the hold is over.
    pub fn keep(
        &mut self,
        body: Option<&EntityState>,
        me: &EntityState,
        now_ms: u64,
    ) -> Option<crate::Command> {
        let body = body.filter(|body| revivable(body))?;
        let (lies, player) = (body.player?, me.player?);
        let ours = body
            .fighter
            .and_then(|fighter| fighter.fallen?.revive)
            .filter(|revive| revive.by == me.id);
        match (ours, self.seen) {
            (Some(revive), None) => self.seen = Some(revive.from_ms),
            (Some(revive), Some(from)) if revive.from_ms != from => return None,
            (None, Some(_)) => return None,
            (None, None) if now_ms >= self.began_ms + REVIVE_WAIT_MS => return None,
            _ => {}
        }
        let (_, yaw) = crate::combat::mind::aim(player.origin, lies.origin);
        Some(crate::Command {
            buttons: crate::buttons::USE_HELD,
            ..crate::combat::mind::looking(&player, REVIVE_PITCH, yaw)
        })
    }
}

/// A target held `HOLD_MS` after nothing picks it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hold {
    target: Option<u32>,
    seen_ms: u64,
}

impl Hold {
    /// The target now, given what was picked at `now_ms`.
    pub fn update(&mut self, picked: Option<u32>, now_ms: u64) -> Option<u32> {
        match picked {
            Some(index) => {
                self.target = Some(index);
                self.seen_ms = now_ms;
            }
            None if now_ms >= self.seen_ms + HOLD_MS => self.target = None,
            None => {}
        }
        self.target
    }
}
