//! The ragdolls' world: their bodies and joints, the level's faces near
//! them, and the drives that pull them toward their targets.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use glam::{Mat3, Quat, Vec3};
use rapier3d::math::{Pose, Rotation, Vector};
use rapier3d::prelude::*;

use crate::Frame;
use crate::body::{Joint, JointKind, Part, Solid, Template};
use crate::slice::{Side, SlicePlane};

/// The physics step (s): 120 a second.
const STEP: f32 = 1.0 / 120.0;
/// At most this many steps per call: a long hitch slows the ragdolls
/// instead of piling up steps.
const MAX_STEPS: u32 = 6;
const GRAVITY: f32 = 9.81;
/// How quickly the drives close a gap (s): the time constant of the pull
/// toward the target, on top of moving as it moves.
const HOLD_TIME: f32 = 0.045;
const TONE_TIME: f32 = 0.05;
/// Ball joints swinging further than this (degrees) hold their twist
/// softly (`wide`).
const WIDE_CONE: f32 = 40.0;
/// How quickly a joint twisted past its limit is turned back (s), and by
/// how much (radians) it may be past before it is: a hard stop chatters
/// against the floor.
const TWIST_TIME: f32 = 0.12;
const TWIST_SLACK: f32 = 0.03;
/// The share of the velocity gap a drive at full strength closes each
/// step: below one half the pull settles without ringing.
const GAIN: f32 = 0.4;
/// The strongest turn a joint's muscle makes at full tone (N·m): anything
/// harder bends the joint.
const MAX_TORQUE: f32 = 450.0;
/// The strongest pull of the hold at full strength (m/s² of change,
/// times a body's mass).
const MAX_HOLD: f32 = 120.0;
/// The fastest a body is thrown (m/s): across, and up or down.
const MAX_THROW: (f32, f32) = (5.0, 3.5);
/// The level's friction and bounce (a body's own come from its material).
const FRICTION: f32 = 0.85;
const BOUNCE: f32 = 0.05;
/// Moving bodies lose speed to the air and their own floppiness.
const LINEAR_DAMPING: f32 = 0.05;
const ANGULAR_DAMPING: f32 = 0.6;
/// The smallest share of a body's largest inertia that it keeps about any
/// axis. A krayt dragon has a capsule 10 m long and 0.6 m across. Such a
/// capsule spins about its own axis far more freely than end over end.
/// The joint solver then blows the body apart within a second of free fall
/// (issue 558).
const ROUNDEST: f32 = 0.25;
/// A level face's `user_data`: no ragdoll's.
const LEVEL: u128 = u128::MAX;
/// The side of a cell of the grid that sorts the level's faces seen from
/// above (metres).
const CELL: f32 = 4.0;
/// A face over more cells than this is tested by every segment instead of
/// being filed in each cell. A level with no brushes gets one floor 1 km
/// across.
const MOST_CELLS: i64 = 64;
/// A ragdoll let go (no hold) none of whose bodies moves farther than this (metres,
/// radians) in `SETTLE` seconds is put to sleep: it has come to rest. By
/// place, not speed: a joint at its limit and the floor push against each
/// other at a standstill.
const STILL: (f32, f32) = (0.01, 0.05);
const SETTLE: f32 = 0.4;
/// A ragdoll let go and slower than this (m/s, every body) is all but down: its
/// damping rises to `RESTING_DAMPING` so it stops chattering on the floor.
const SLOW: f32 = 0.25;
const RESTING_DAMPING: (f32, f32) = (5.0, 12.0);
/// A ragdoll let go that has been that slow this long (s) is put to sleep
/// however it creeps: a limb whose joint is held at its limit against the
/// floor can roll on for ever, a little too fast to count as still.
const SLOW_FOR: f32 = 1.5;
/// A ragdoll touching one that falls asleep sleeps with it only when its
/// muscles are fully let go and it has been all but down this long (s). A
/// dying body can stand still for a moment, and asleep it would stand for
/// ever.
const SLOW_FOR_TOGETHER: f32 = 0.5;
/// A ragdoll let go is put to sleep after this long (s) whatever it does.
/// A body whose light parts hang on much heavier ones can shake on the
/// floor for ever: Kashyyyk's Czerka defense turrets did, and each one cost
/// a physics step every frame for as long as its wreck lay there.
const LIMP_AT_MOST: f32 = 6.0;

/// How strongly a ragdoll follows its targets: `hold` pulls each body to
/// its target in the world, `tone` turns each toward its target about its
/// parent (0 to 1 each).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Muscles {
    pub hold: f32,
    pub tone: f32,
}

impl Muscles {
    pub const LIMP: Muscles = Muscles {
        hold: 0.0,
        tone: 0.0,
    };
}

/// A body's mass (kg) and its inertia about its centre. The inertia is
/// kept twice. The drives use it as a matrix in the body's frame, and
/// Rapier takes it as mass properties. A box has a box's inertia. A
/// capsule has the inertia of a cylinder as long as the whole capsule. No
/// axis has less than `ROUNDEST` of the largest inertia.
#[derive(Debug, Clone, Copy)]
struct Mass {
    mass: f32,
    inertia: Mat3,
    props: MassProperties,
}

impl Mass {
    fn of(mass: f32, solid: &Solid) -> Mass {
        let (principal, frame) = match *solid {
            Solid::Capsule {
                ends: [a, b],
                radius,
            } => {
                let length = a.distance(b) + 2.0 * radius;
                let across = mass * (length * length / 12.0 + radius * radius / 4.0);
                let along = mass * radius * radius / 2.0;
                let axis = (b - a).try_normalize().unwrap_or(Vec3::Z);
                (
                    Vec3::new(along, across, across),
                    Quat::from_rotation_arc(Vec3::X, axis),
                )
            }
            Solid::Cuboid { turn, half, .. } => {
                let size = half * 2.0;
                let squared = size * size;
                let own = Vec3::new(
                    squared.y + squared.z,
                    squared.x + squared.z,
                    squared.x + squared.y,
                ) * (mass / 12.0);
                (own, turn)
            }
        };
        let principal = principal.max(Vec3::splat(principal.max_element() * ROUNDEST));
        let turn = Mat3::from_quat(frame);
        Mass {
            mass,
            inertia: turn * Mat3::from_diagonal(principal) * turn.transpose(),
            props: MassProperties::with_principal_inertia_frame(
                vector(solid.centre()),
                mass,
                vector(principal),
                rotation(frame),
            ),
        }
    }

    /// The impulse that changes its spin by `spin` (world) turned so.
    fn turning(&self, rotation: Quat, spin: Vec3) -> Vec3 {
        rotation * (self.inertia * (rotation.inverse() * spin))
    }

    /// Its inertia about `axis` (world, unit) turned so.
    fn about(&self, rotation: Quat, axis: Vec3) -> f32 {
        let local = rotation.inverse() * axis;
        local.dot(self.inertia * local).max(1e-5)
    }
}

/// The inertia two bodies share about `axis` turned against each other.
fn shared(a: (&Mass, Quat), b: (&Mass, Quat), axis: Vec3) -> f32 {
    let (a, b) = (a.0.about(a.1, axis), b.0.about(b.1, axis));
    a * b / (a + b)
}

/// A ragdoll in a world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(u32);

/// How an original template part was partitioned by [`World::slice`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartSplit {
    Neg,
    Pos,
    Split { neg_body: usize, pos_body: usize },
}

/// Summary returned by [`World::slice`] describing the dual-half ragdoll partition.
#[derive(Debug, Clone)]
pub struct SliceResult {
    /// Per original template part: whether it stays on `-`, moves to `+`, or split into both.
    pub part_split: Vec<PartSplit>,
    /// Per original template part: `(neg_body_idx, pos_body_idx)`.
    pub part_bodies: Vec<(Option<usize>, Option<usize>)>,
    /// Per template rider: `(live_body_idx, side)`.
    pub rider_bodies: Vec<(usize, Side)>,
    /// `true` when the cut separated the pelvis from the chest (legs should buckle fast).
    pub separated_pelvis_from_chest: bool,
    /// `true` for high-impact cuts (torso/waist bisection, decapitation, or heavy piece).
    pub heavy_bisection: bool,
    /// Number of disconnected `+`-side islands created.
    pub pos_islands: usize,
    /// Per live Rapier body index `0..total_bodies`: connected-component island ID
    /// (`0` for `-`-side bodies, `1..` for each independent `+`-side island).
    pub body_islands: Vec<u8>,
}

#[derive(Debug, Clone)]
struct BodyMeta {
    orig_part: usize,
    side: Side,
    island: u8,
    solid: Solid,
    grace_until_step: u32,
}

#[derive(Debug, Clone, Copy)]
struct ActiveJoint {
    parent_body: usize,
    child_body: usize,
    handle: ImpulseJointHandle,
    hung: Joint,
}

struct Ragdoll {
    template: Arc<Template>,
    bodies: Vec<RigidBodyHandle>,
    masses: Vec<Mass>,
    body_meta: Vec<BodyMeta>,
    /// Each original part's `(neg_body, pos_body)` indices in `bodies`.
    part_bodies: Vec<(Option<usize>, Option<usize>)>,
    /// Per template rider: `(live_body_idx, side)`.
    rider_bodies: Vec<(usize, Side)>,
    /// Each body's target (world) and the target's linear and angular
    /// velocity, and when they were set (s) — indexed by original template part.
    targets: Vec<Frame>,
    moving: Vec<(Vec3, Vec3)>,
    targets_at: Option<f64>,
    /// The velocity it was spawned with, and whether it has since been set
    /// moving as its animation moves.
    spawned: Vec3,
    launched: bool,
    muscles: Muscles,
    /// Where each body was when the ragdoll was put to sleep (`sleep`).
    laid: Vec<Frame>,
    /// Since when it has lain still: how long (s), and where it was then.
    still: Option<(f32, Vec<Frame>)>,
    /// How long it has been all but down (s).
    slow_for: f32,
    /// How long it has been let go and awake (s).
    limp_for: f32,
    /// Live impulse joints between bodies in `bodies`.
    active_joints: Vec<ActiveJoint>,
    /// Physics step counter for inter-island grace-period collision filtering.
    step_count: u32,
    /// Whether this ragdoll has been planar-sliced.
    sliced: bool,
}

impl Ragdoll {
    fn cut(&self, part: usize) -> bool {
        self.part_bodies
            .get(part)
            .is_some_and(|&(neg, pos)| neg.is_none() && pos.is_some())
            || self.body_meta.get(part).is_some_and(|m| m.island != 0)
    }

    fn body_is_cut(&self, body_idx: usize) -> bool {
        self.body_meta.get(body_idx).is_some_and(|m| m.island != 0)
    }
}

/// Ragdolls and the level they fall in.
pub struct World {
    physics: PhysicsWorld,
    ragdolls: Vec<Option<Ragdoll>>,
    /// The level's faces taken in so far, by their key.
    faces: BTreeSet<u32>,
    /// Their corners (world), for keeping a new ragdoll's parts on its
    /// root's side of them (`kept_near`).
    corners: Vec<[Vec3; 3]>,
    /// Each face's index in `corners`, filed by the cells it spans seen
    /// from above. A segment then tests only the faces of its own cells.
    cells: HashMap<(i32, i32), Vec<u32>>,
    /// The faces over more than `MOST_CELLS` cells.
    wide: Vec<u32>,
    /// Time not stepped yet (s).
    behind: f32,
}

impl Default for World {
    fn default() -> World {
        World::new()
    }
}

/// Which pairs collide: a ragdoll's own parts only as its template says,
/// and separated islands collide after a brief anti-pop grace period.
struct Touching<'a>(&'a [Option<Ragdoll>]);

impl PhysicsHooks for Touching<'_> {
    fn filter_contact_pair(&self, context: &PairFilterContext) -> Option<SolverFlags> {
        let data = |handle| context.colliders.get(handle).map_or(LEVEL, |c| c.user_data);
        let (a, b) = (data(context.collider1), data(context.collider2));
        if a == LEVEL || b == LEVEL || a >> 8 != b >> 8 {
            return Some(SolverFlags::COMPUTE_RIGID_IMPULSES);
        }
        let ragdoll = self.0.get((a >> 8) as usize)?.as_ref()?;
        let (ia, ib) = ((a & 0xff) as usize, (b & 0xff) as usize);
        let (ma, mb) = (ragdoll.body_meta.get(ia)?, ragdoll.body_meta.get(ib)?);
        if ma.island != mb.island {
            let grace = ma.grace_until_step.max(mb.grace_until_step);
            return (ragdoll.step_count >= grace).then_some(SolverFlags::COMPUTE_RIGID_IMPULSES);
        }
        (ma.orig_part != mb.orig_part && ragdoll.template.touches(ma.orig_part, mb.orig_part))
            .then_some(SolverFlags::COMPUTE_RIGID_IMPULSES)
    }
}

fn vector(v: Vec3) -> Vector {
    Vector::new(v.x, v.y, v.z)
}

fn vec3(v: Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn rotation(q: Quat) -> Rotation {
    Rotation::from_xyzw(q.x, q.y, q.z, q.w)
}

fn quat(q: Rotation) -> Quat {
    Quat::from_xyzw(q.x, q.y, q.z, q.w)
}

fn pose(frame: Frame) -> Pose {
    Pose::from_parts(vector(frame.translation), rotation(frame.rotation))
}

fn frame(pose: &Pose) -> Frame {
    Frame::new(vec3(pose.translation), quat(pose.rotation))
}

/// The turn from `from` to `to` as a scaled axis (radians), the shorter
/// way.
fn turn(from: Quat, to: Quat) -> Vec3 {
    let mut delta = to * from.inverse();
    if delta.w < 0.0 {
        delta = -delta;
    }
    let (axis, angle) = delta.to_axis_angle();
    if angle.is_finite() {
        axis * angle
    } else {
        Vec3::ZERO
    }
}

impl World {
    pub fn new() -> World {
        let mut physics = PhysicsWorld::new();
        physics.gravity = Vector::new(0.0, 0.0, -GRAVITY);
        physics.integration_parameters.dt = STEP;
        physics.integration_parameters.num_solver_iterations = 8;
        World {
            physics,
            ragdolls: Vec::new(),
            faces: BTreeSet::new(),
            corners: Vec::new(),
            cells: HashMap::new(),
            wide: Vec::new(),
            behind: 0.0,
        }
    }

    /// Takes in the level's faces (world space), each with a key (its
    /// brush): faces under a key taken in by an earlier call are skipped.
    /// One fixed mesh of them.
    pub fn add_faces(&mut self, faces: impl IntoIterator<Item = (u32, [Vec3; 3])>) {
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let mut added = BTreeSet::new();
        for (key, corners) in faces {
            if self.faces.contains(&key) {
                continue;
            }
            added.insert(key);
            self.file(corners);
            let first = vertices.len() as u32;
            vertices.extend(corners.map(vector));
            indices.push([first, first + 1, first + 2]);
        }
        self.faces.extend(added);
        if indices.is_empty() {
            return;
        }
        let flags = TriMeshFlags::FIX_INTERNAL_EDGES_TWO_SIDED;
        if let Ok(mesh) = ColliderBuilder::trimesh_with_flags(vertices, indices, flags) {
            let mesh = mesh
                .friction(FRICTION)
                .restitution(BOUNCE)
                .user_data(LEVEL)
                .active_hooks(ActiveHooks::FILTER_CONTACT_PAIRS);
            self.physics.insert_collider(mesh, None);
        }
    }

    /// Counts every place from another origin from now on. `by` leads from
    /// the old places to the new ones. The faces taken in so far are dropped,
    /// because the ragdolls are in another level then.
    pub fn move_along(&mut self, by: Frame) {
        let is_level = |(handle, collider): (ColliderHandle, &Collider)| {
            (collider.user_data == LEVEL).then_some(handle)
        };
        let level: Vec<ColliderHandle> = (self.physics.colliders.iter())
            .filter_map(is_level)
            .collect();
        for handle in level {
            self.physics.remove_collider(handle);
        }
        self.faces.clear();
        self.corners.clear();
        self.cells.clear();
        self.wide.clear();
        for ragdoll in self.ragdolls.iter().flatten() {
            for handle in &ragdoll.bodies {
                let Some(body) = self.physics.bodies.get_mut(*handle) else {
                    continue;
                };
                let at = by.then(frame(body.position()));
                let along = by.rotation * vec3(body.linvel());
                let around = by.rotation * vec3(body.angvel());
                body.set_position(pose(at), true);
                body.set_linvel(vector(along), true);
                body.set_angvel(vector(around), true);
            }
        }
    }

    /// A ragdoll of `template`, with every body moving at `velocity`. Its
    /// bodies start where `places` puts them (world, by part). They are
    /// then moved to meet at their joints (`joined`). The whole body is
    /// lifted onto the floor when the root starts under it (`lifted`).
    /// Every body is kept on the root's side of the level's faces
    /// (`kept_near`).
    ///
    /// A `settled` ragdoll died before it was seen. It lies as its dead
    /// clip has it, and it is neither lifted nor kept near. A part that
    /// starts in the ground stays there (`buried`), because the ground
    /// holds it. The other parts sag onto the floor. The krayt dragon's
    /// dead clip lays it on its belly. The middle of its chest is then
    /// 0.8 m under the Dune Sea's sand, and its right legs are deeper. When
    /// the level threw those parts out, or when the body was lifted clear
    /// by 2.8 m and dropped, the corpse ended up humped and 2 m from where
    /// it lay (issue 558).
    pub fn spawn(
        &mut self,
        template: Arc<Template>,
        places: &[Frame],
        velocity: Vec3,
        settled: bool,
    ) -> Id {
        let joined = joined(&template, places);
        let kept = if settled {
            joined
        } else {
            self.kept_near(&template, &self.lifted(&template, &joined))
        };
        let places = kept.as_slice();
        let (friction, bounce) = template.material.surface();
        let top = template
            .parts
            .iter()
            .zip(places)
            .map(|(part, place)| place.point(part.solid.centre()).z)
            .fold(f32::MIN, f32::max);
        let slot = self
            .ragdolls
            .iter()
            .position(Option::is_none)
            .unwrap_or(self.ragdolls.len());
        let mut bodies: Vec<RigidBodyHandle> = Vec::with_capacity(template.parts.len());
        let mut masses = Vec::with_capacity(template.parts.len());
        let mut body_meta = Vec::with_capacity(template.parts.len());
        let mut part_bodies = Vec::with_capacity(template.parts.len());
        let mut active_joints = Vec::with_capacity(template.parts.len());
        for (index, (part, place)) in template.parts.iter().zip(places).enumerate() {
            let held = settled && self.buried(part, *place, top);
            let body = if held {
                RigidBodyBuilder::fixed()
            } else {
                RigidBodyBuilder::dynamic()
            };
            let body = body
                .pose(pose(*place))
                .linvel(vector(thrown(velocity)))
                .linear_damping(LINEAR_DAMPING)
                .angular_damping(ANGULAR_DAMPING)
                .ccd_enabled(true);
            let part_mass = part.mass * template.mass;
            let (shape, at) = collider_of(&part.solid);
            let mass = Mass::of(part_mass, &part.solid);
            // Rapier takes a collider's mass properties in the collider's
            // own frame.
            let collider = shape
                .position(at)
                .mass_properties(mass.props.transform_by(&at.inverse()))
                .friction(friction)
                .restitution(bounce)
                .user_data((slot as u128) << 8 | index as u128)
                .active_hooks(ActiveHooks::FILTER_CONTACT_PAIRS);
            let (handle, _) = self.physics.insert(body, collider);
            masses.push(mass);
            body_meta.push(BodyMeta {
                orig_part: index,
                side: Side::Neg,
                island: 0,
                solid: part.solid,
                grace_until_step: 0,
            });
            part_bodies.push((Some(index), None));
            let joint = part
                .parent
                .zip(part.joint)
                .map(|(parent, joint)| eased(joint, (places[parent], *place)));
            if let (Some(parent), Some(joint)) = (part.parent, joint) {
                let joint_handle = insert_joint(&mut self.physics, bodies[parent], handle, joint);
                active_joints.push(ActiveJoint {
                    parent_body: parent,
                    child_body: index,
                    handle: joint_handle,
                    hung: joint,
                });
            }
            bodies.push(handle);
        }
        let rider_bodies = template
            .riders
            .iter()
            .map(|r| (r.part, Side::Neg))
            .collect();
        let ragdoll = Ragdoll {
            targets: places.to_vec(),
            moving: vec![(thrown(velocity), Vec3::ZERO); places.len()],
            targets_at: None,
            spawned: thrown(velocity),
            launched: false,
            template,
            bodies,
            masses,
            body_meta,
            part_bodies,
            rider_bodies,
            muscles: Muscles::LIMP,
            laid: Vec::new(),
            still: None,
            slow_for: 0.0,
            limp_for: 0.0,
            active_joints,
            step_count: 0,
            sliced: false,
        };
        if slot == self.ragdolls.len() {
            self.ragdolls.push(Some(ragdoll));
        } else {
            self.ragdolls[slot] = Some(ragdoll);
        }
        Id(slot as u32)
    }

    /// `places` (world, by part) with each part moved back toward the
    /// root's middle where a level face stands between the root's middle
    /// and the part: its reach (a capsule's ends, a box's middle) then
    /// stops a radius short of the face. A creature killed against a wall
    /// can have a hand through it (the wall is a single face, and the
    /// sim's body is narrower than the arms). Such a part, behind the
    /// face, was held there by it and left the body stuck in the wall
    /// (issue 416).
    fn kept_near(&self, template: &Template, places: &[Frame]) -> Vec<Frame> {
        let mut kept = places.to_vec();
        let (Some(root), Some(root_place)) = (template.parts.first(), places.first()) else {
            return kept;
        };
        let from = root_place.point(root.solid.centre());
        for (part, place) in template.parts.iter().zip(kept.iter_mut()).skip(1) {
            let (reach, radius) = match part.solid {
                Solid::Capsule { ends, radius } => (ends.to_vec(), radius),
                Solid::Cuboid { centre, half, .. } => (vec![centre], half.min_element()),
            };
            let back = reach
                .into_iter()
                .filter_map(|end| {
                    let to = place.point(end);
                    let hit = self.first_face(from, to)?;
                    let way = (to - from).try_normalize()?;
                    let stop = (from.distance(to) * hit - radius).max(0.0);
                    Some(way * (stop - from.distance(to)))
                })
                .max_by(|a, b| a.length().total_cmp(&b.length()));
            if let Some(back) = back {
                place.translation += back;
            }
        }
        kept
    }

    /// `places` (world, by part) raised together so that the root's solid
    /// rests on the highest floor between the root's middle and the
    /// highest part's middle, when a floor is there. A body seen while its
    /// death animation still plays starts in that animation's pose, which
    /// can put the root under the ground. A root above every other part,
    /// or a body wholly under the floor, is left as it is.
    fn lifted(&self, template: &Template, places: &[Frame]) -> Vec<Frame> {
        let mut lifted = places.to_vec();
        let (Some(root), Some(root_place)) = (template.parts.first(), places.first()) else {
            return lifted;
        };
        let from = root_place.point(root.solid.centre());
        let top = template
            .parts
            .iter()
            .zip(places)
            .map(|(part, place)| place.point(part.solid.centre()).z)
            .fold(from.z, f32::max);
        if let Some(floor) = self.floor_between(from, top) {
            let lift = Vec3::Z * (floor - lowest(&root.solid, *root_place));
            for place in &mut lifted {
                place.translation += lift;
            }
        }
        lifted
    }

    /// The height of the highest floor between `from` and the point at
    /// height `top` straight above it.
    fn floor_between(&self, from: Vec3, top: f32) -> Option<f32> {
        self.crossings(from, from.with_z(top))
            .filter(|(_, corners)| faces_up(corners))
            .map(|(share, _)| from.z + (top - from.z) * share)
            .max_by(f32::total_cmp)
    }

    /// Raises each cut-off piece in `islands` (body indices of ragdoll
    /// `slot`) until none of its bodies dips under the floor. The solid of
    /// a foot cut near the ground is thinner than the foot was, so its
    /// middle can start under the floor, and it then fell out of the level.
    /// `places` is where each part was before the cut. A part whose middle
    /// was already under the floor is left where it is.
    fn clear_floor(&mut self, slot: usize, islands: &[Vec<usize>], places: &[Frame]) {
        for island in islands {
            let Some(ragdoll) = self.ragdolls.get(slot).and_then(Option::as_ref) else {
                return;
            };
            let lift = island
                .iter()
                .filter_map(|&b| {
                    let meta = &ragdoll.body_meta[b];
                    let place = frame(self.physics.bodies.get(ragdoll.bodies[b])?.position());
                    let whole = &ragdoll.template.parts[meta.orig_part].solid;
                    let top = places[meta.orig_part].point(whole.centre()).z;
                    let low = lowest(&meta.solid, place);
                    let from = place.point(meta.solid.centre()).with_z(low);
                    Some(self.floor_between(from, top.max(low))? - low)
                })
                .fold(0.0, f32::max);
            if lift <= 0.0 {
                continue;
            }
            for &b in island {
                if let Some(rigid) = self.physics.bodies.get_mut(ragdoll.bodies[b]) {
                    let to = rigid.translation() + vector(Vec3::Z * lift);
                    rigid.set_translation(to, true);
                }
            }
        }
    }

    /// Whether a part at `place` (world) dips under the floor beneath it.
    /// It does when an upward face lies between its lowest point and `top`,
    /// the body's highest point.
    fn buried(&self, part: &Part, place: Frame, top: f32) -> bool {
        let under = place
            .point(part.solid.centre())
            .with_z(lowest(&part.solid, place));
        self.crossings(under, under.with_z(top.max(under.z + 1e-3)))
            .any(|(_, corners)| faces_up(corners))
    }

    /// Where the segment from `from` to `to` first meets a level face, as
    /// a share of its length.
    fn first_face(&self, from: Vec3, to: Vec3) -> Option<f32> {
        self.crossings(from, to)
            .map(|(share, _)| share)
            .min_by(f32::total_cmp)
    }

    /// Adds a face to `corners` and files it in the cells it spans.
    fn file(&mut self, corners: [Vec3; 3]) {
        let index = self.corners.len() as u32;
        self.corners.push(corners);
        let (low, high) = cells_over(corners.iter().copied());
        if spanned(low, high) > MOST_CELLS {
            self.wide.push(index);
            return;
        }
        for x in low.0..=high.0 {
            for y in low.1..=high.1 {
                self.cells.entry((x, y)).or_default().push(index);
            }
        }
    }

    /// Each level face that the segment from `from` to `to` crosses. Each
    /// comes with the place of the crossing, as a share of the segment's
    /// length. The faces come in the order they were taken in.
    fn crossings(&self, from: Vec3, to: Vec3) -> impl Iterator<Item = (f32, &[Vec3; 3])> {
        let margin = Vec3::splat(1e-3);
        let (low, high) = cells_over([from.min(to) - margin, from.max(to) + margin].into_iter());
        let near: Vec<u32> = if spanned(low, high) > MOST_CELLS {
            (0..self.corners.len() as u32).collect()
        } else {
            let mut near = self.wide.clone();
            for x in low.0..=high.0 {
                for y in low.1..=high.1 {
                    near.extend(self.cells.get(&(x, y)).into_iter().flatten());
                }
            }
            near.sort_unstable();
            near.dedup();
            near
        };
        near.into_iter().filter_map(move |index| {
            let corners = &self.corners[index as usize];
            Some((crossing(from, to, corners)?, corners))
        })
    }

    /// Where each of the ragdoll's bodies should be at `seconds` (world, by
    /// part), and how strongly it follows: their velocities are taken from
    /// the last targets set.
    pub fn drive(&mut self, id: Id, targets: &[Frame], muscles: Muscles, seconds: f64) {
        let Some(ragdoll) = self
            .ragdolls
            .get_mut(id.0 as usize)
            .and_then(Option::as_mut)
        else {
            return;
        };
        let joined = joined(&ragdoll.template, targets);
        let targets = joined.as_slice();
        if let Some(was) = ragdoll.targets_at {
            let dt = (seconds - was) as f32;
            if dt > 1e-4 {
                for ((moving, old), new) in
                    ragdoll.moving.iter_mut().zip(&ragdoll.targets).zip(targets)
                {
                    *moving = (
                        (new.translation - old.translation) / dt,
                        turn(old.rotation, new.rotation) / dt,
                    );
                }
            }
        }
        ragdoll.targets.clear();
        ragdoll.targets.extend_from_slice(targets);
        let first_velocities = ragdoll.targets_at.is_some() && !ragdoll.launched;
        ragdoll.targets_at = Some(seconds);
        if first_velocities {
            ragdoll.launched = true;
            launch(&mut self.physics.bodies, ragdoll);
        }
        ragdoll.muscles = muscles;
        // Only the hold carries a body on: tone alone (a droid's locked
        // servos) leaves one at rest asleep.
        if muscles.hold > 0.0 {
            for &handle in &ragdoll.bodies {
                self.physics.wake_up(handle, true);
            }
        }
    }

    /// A blow: `impulse` (N·s, world) at `point` on part `part`.
    pub fn strike(&mut self, id: Id, part: usize, impulse: Vec3, point: Vec3) {
        let Some(ragdoll) = self.ragdolls.get(id.0 as usize).and_then(Option::as_ref) else {
            return;
        };
        if let Some(body) = ragdoll
            .bodies
            .get(part)
            .and_then(|&handle| self.physics.bodies.get_mut(handle))
        {
            body.apply_impulse_at_point(vector(impulse), vector(point), true);
        }
    }

    /// Cuts part `part` (and all that hangs on it) off the body: its joint
    /// goes, it goes limp, it touches what it was cut from, and it is sent
    /// off by `impulse` (N·s, world) at `point` with `spin` (N·m·s), as far
    /// on as that takes it in `ahead` (s: a cut seen late). False for the
    /// root, or a part already cut off or hanging from one.
    pub fn sever(
        &mut self,
        id: Id,
        part: usize,
        (impulse, point, spin): (Vec3, Vec3, Vec3),
        ahead: f32,
    ) -> bool {
        let Some(ragdoll) = self
            .ragdolls
            .get_mut(id.0 as usize)
            .and_then(Option::as_mut)
        else {
            return false;
        };
        if ragdoll.cut(part) {
            return false;
        }
        let Some(joint_idx) = ragdoll
            .active_joints
            .iter()
            .position(|j| j.child_body == part)
        else {
            return false;
        };
        let removed = ragdoll.active_joints.swap_remove(joint_idx);
        self.physics.remove_impulse_joint(removed.handle);
        let parts = &ragdoll.template.parts;
        let next_island = ragdoll
            .body_meta
            .iter()
            .map(|m| m.island)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let mut loose = Vec::new();
        for index in 0..parts.len() {
            let mut at = Some(index);
            while let Some(p) = at {
                if p == part {
                    loose.push(index);
                    break;
                }
                at = parts[p].parent;
            }
        }
        for &idx in &loose {
            if let Some(meta) = ragdoll.body_meta.get_mut(idx) {
                meta.side = Side::Pos;
                meta.island = next_island;
            }
            if let Some(pb) = ragdoll.part_bodies.get_mut(idx) {
                *pb = (None, Some(idx));
            }
        }
        for (ri, rider) in ragdoll.template.riders.iter().enumerate() {
            if loose.contains(&rider.part) {
                ragdoll.rider_bodies[ri] = (rider.part, Side::Pos);
            }
        }
        let Some(body) = self.physics.bodies.get_mut(ragdoll.bodies[part]) else {
            return true;
        };
        body.apply_impulse_at_point(vector(impulse), vector(point), true);
        body.apply_torque_impulse(vector(spin), true);
        let shift = vector(vec3(body.linvel()) * ahead);
        for &idx in &loose {
            if let Some(body) = self.physics.bodies.get_mut(ragdoll.bodies[idx]) {
                let to = body.translation() + shift;
                body.set_translation(to, true);
            }
        }
        true
    }

    /// Slices the ragdoll along an arbitrary 3D Game-Z-up [`SlicePlane`],
    /// splitting any straddling capsules or cuboids into independent `-` and
    /// `+` Rapier bodies, rewiring same-side joints so both halves remain
    /// articulated, classifying `Template::auto` riders, and launching each
    /// disconnected `+`-side island with weighty blade-aligned momentum.
    pub fn slice(
        &mut self,
        id: Id,
        plane: SlicePlane,
        blade_axis: Vec3,
        swing_vel: Vec3,
        ahead: f32,
    ) -> Option<SliceResult> {
        self.slice_parts(id, plane, blade_axis, swing_vel, ahead, None)
    }

    /// Slices the ragdoll along [`SlicePlane`], optionally restricting which
    /// template parts may split or enter `Side::Pos` (`part_mask = None` slices
    /// the whole body for lightsabers; `Some(mask)` keeps all masked-out parts,
    /// such as torso core and non-target limbs, intact on `Side::Neg` for
    /// vibroblades and other edged melee weapons).
    pub fn slice_parts(
        &mut self,
        id: Id,
        plane: SlicePlane,
        blade_axis: Vec3,
        swing_vel: Vec3,
        ahead: f32,
        part_mask: Option<&[bool]>,
    ) -> Option<SliceResult> {
        let slot = id.0 as usize;
        let ragdoll = self.ragdolls.get_mut(slot).and_then(Option::as_mut)?;
        if ragdoll.sliced || plane.normal.length_squared() < 0.5 {
            return None;
        }
        let template = ragdoll.template.clone();
        let n_parts = template.parts.len();
        let places: Vec<Frame> = (0..n_parts)
            .map(|i| {
                let b = self.physics.bodies.get(ragdoll.bodies[i])?;
                Some(frame(b.position()))
            })
            .collect::<Option<Vec<_>>>()?;

        let (friction, bounce) = template.material.surface();
        let mut part_split = vec![PartSplit::Neg; n_parts];
        let mut part_bodies: Vec<(Option<usize>, Option<usize>)> = vec![(None, None); n_parts];
        let mut any_neg = false;
        let mut any_pos = false;

        // First classify every part solid against the plane.
        let mut classes = Vec::with_capacity(n_parts);
        for (i, part) in template.parts.iter().enumerate() {
            let allowed = part_mask.is_none_or(|mask| mask.get(i).copied().unwrap_or(false));
            let class = if allowed {
                classify_and_split_solid(&part.solid, places[i], plane)
            } else {
                SolidClass::Neg
            };
            classes.push(class);
        }
        // For scoped limb/head cuts, keep allowed descendants of a severed `+`
        // parent coherent on `Side::Pos` so a bent elbow/knee never strands a
        // distal forearm/shin/foot back on `Side::Neg` or cuts it twice.
        if let Some(mask) = part_mask {
            for (i, part) in template.parts.iter().enumerate() {
                if !mask.get(i).copied().unwrap_or(false) {
                    continue;
                }
                let Some(p) = part.parent else {
                    continue;
                };
                if !mask.get(p).copied().unwrap_or(false) {
                    continue;
                }
                let parent_severed_to_pos = match classes[p] {
                    SolidClass::Pos => true,
                    SolidClass::Split { .. } => part.joint.is_some_and(|j| {
                        let anchor_w = places[p].then(j.on_parent).translation;
                        plane.signed_distance(anchor_w) >= 0.0
                    }),
                    SolidClass::Neg => false,
                };
                if parent_severed_to_pos {
                    classes[i] = SolidClass::Pos;
                }
            }
        }
        for class in &classes {
            match class {
                SolidClass::Neg => any_neg = true,
                SolidClass::Pos => any_pos = true,
                SolidClass::Split { .. } => {
                    any_neg = true;
                    any_pos = true;
                }
            }
        }
        if !any_neg || !any_pos {
            return None;
        }

        // Apply solid splits & spawn new `+`-side Rapier bodies for straddling parts.
        for (i, class) in classes.into_iter().enumerate() {
            let orig_mass = template.parts[i].mass * template.mass;
            match class {
                SolidClass::Neg => {
                    part_split[i] = PartSplit::Neg;
                    part_bodies[i] = (Some(i), None);
                    ragdoll.body_meta[i].side = Side::Neg;
                }
                SolidClass::Pos => {
                    part_split[i] = PartSplit::Pos;
                    part_bodies[i] = (None, Some(i));
                    ragdoll.body_meta[i].side = Side::Pos;
                }
                SolidClass::Split {
                    neg_solid,
                    pos_solid,
                    neg_frac,
                } => {
                    if ragdoll.bodies.len() >= 254 {
                        // Safety cap for 8-bit body index in Rapier user_data.
                        if neg_frac >= 0.5 {
                            part_split[i] = PartSplit::Neg;
                            part_bodies[i] = (Some(i), None);
                            ragdoll.body_meta[i].side = Side::Neg;
                        } else {
                            part_split[i] = PartSplit::Pos;
                            part_bodies[i] = (None, Some(i));
                            ragdoll.body_meta[i].side = Side::Pos;
                        }
                        continue;
                    }
                    let neg_mass_kg = (orig_mass * neg_frac).max(0.4);
                    let pos_mass_kg = (orig_mass * (1.0 - neg_frac)).max(0.4);
                    let neg_mass = Mass::of(neg_mass_kg, &neg_solid);
                    let pos_mass = Mass::of(pos_mass_kg, &pos_solid);

                    // Replace `-` body's collider shape & mass properties in place.
                    let neg_handle = ragdoll.bodies[i];
                    let (old_linvel, old_angvel) = self
                        .physics
                        .bodies
                        .get(neg_handle)
                        .map_or((Vec3::ZERO, Vec3::ZERO), |b| {
                            (vec3(b.linvel()), vec3(b.angvel()))
                        });
                    if let Some(body) = self.physics.bodies.get(neg_handle) {
                        let old_colliders: Vec<ColliderHandle> = body.colliders().to_vec();
                        for ch in old_colliders {
                            self.physics.remove_collider(ch);
                        }
                    }
                    let (neg_shape, neg_at) = collider_of(&neg_solid);
                    let neg_col = neg_shape
                        .position(neg_at)
                        .mass_properties(neg_mass.props.transform_by(&neg_at.inverse()))
                        .friction(friction)
                        .restitution(bounce)
                        .user_data((slot as u128) << 8 | i as u128)
                        .active_hooks(ActiveHooks::FILTER_CONTACT_PAIRS);
                    self.physics.insert_collider(neg_col, Some(neg_handle));
                    ragdoll.masses[i] = neg_mass;
                    ragdoll.body_meta[i].solid = neg_solid;
                    ragdoll.body_meta[i].side = Side::Neg;

                    // Spawn new dynamic `+` body at the same frame.
                    let pos_idx = ragdoll.bodies.len();
                    let pos_body = RigidBodyBuilder::dynamic()
                        .pose(pose(places[i]))
                        .linvel(vector(old_linvel))
                        .angvel(vector(old_angvel))
                        .linear_damping(LINEAR_DAMPING)
                        .angular_damping(ANGULAR_DAMPING)
                        .ccd_enabled(true);
                    let (pos_shape, pos_at) = collider_of(&pos_solid);
                    let pos_col = pos_shape
                        .position(pos_at)
                        .mass_properties(pos_mass.props.transform_by(&pos_at.inverse()))
                        .friction(friction)
                        .restitution(bounce)
                        .user_data((slot as u128) << 8 | pos_idx as u128)
                        .active_hooks(ActiveHooks::FILTER_CONTACT_PAIRS);
                    let (pos_handle, _) = self.physics.insert(pos_body, pos_col);
                    ragdoll.bodies.push(pos_handle);
                    ragdoll.masses.push(pos_mass);
                    ragdoll.body_meta.push(BodyMeta {
                        orig_part: i,
                        side: Side::Pos,
                        island: 1,
                        solid: pos_solid,
                        grace_until_step: 0,
                    });
                    part_split[i] = PartSplit::Split {
                        neg_body: i,
                        pos_body: pos_idx,
                    };
                    part_bodies[i] = (Some(i), Some(pos_idx));
                }
            }
        }

        // Rewire impulse joints: keep same-side joints whose anchor lies on that side.
        // When a vertical/steep cleave splits BOTH parent and child laterally near the
        // joint anchor, rewire the joint on BOTH `-` and `+` sides so both halves stay
        // articulated as coherent left/right halves instead of exploding apart.
        const DUAL_JOINT_BAND: f32 = 0.06;
        let old_joints = std::mem::take(&mut ragdoll.active_joints);
        for old in old_joints {
            self.physics.remove_impulse_joint(old.handle);
            let orig_p = ragdoll.body_meta[old.parent_body].orig_part;
            let orig_c = ragdoll.body_meta[old.child_body].orig_part;
            // If both parent and child stayed wholly on the same side (e.g. every
            // masked-out torso and non-target limb pair during a scoped vibroblade
            // cut), always keep their joint regardless of where the infinite plane
            // passes relative to the anchor.
            let p_only_neg = part_bodies[orig_p].0.is_some() && part_bodies[orig_p].1.is_none();
            let c_only_neg = part_bodies[orig_c].0.is_some() && part_bodies[orig_c].1.is_none();
            let p_only_pos = part_bodies[orig_p].0.is_none() && part_bodies[orig_p].1.is_some();
            let c_only_pos = part_bodies[orig_c].0.is_none() && part_bodies[orig_c].1.is_some();
            if (p_only_neg && c_only_neg)
                || (part_mask.is_some()
                    && p_only_neg
                    && part_bodies[orig_c].0.is_some()
                    && part_bodies[orig_c].1.is_some())
            {
                let pb = part_bodies[orig_p].0.unwrap();
                let cb = part_bodies[orig_c].0.unwrap();
                let handle = insert_joint(
                    &mut self.physics,
                    ragdoll.bodies[pb],
                    ragdoll.bodies[cb],
                    old.hung,
                );
                ragdoll.active_joints.push(ActiveJoint {
                    parent_body: pb,
                    child_body: cb,
                    handle,
                    hung: old.hung,
                });
                continue;
            }
            if p_only_pos && c_only_pos {
                let pb = part_bodies[orig_p].1.unwrap();
                let cb = part_bodies[orig_c].1.unwrap();
                let handle = insert_joint(
                    &mut self.physics,
                    ragdoll.bodies[pb],
                    ragdoll.bodies[cb],
                    old.hung,
                );
                ragdoll.active_joints.push(ActiveJoint {
                    parent_body: pb,
                    child_body: cb,
                    handle,
                    hung: old.hung,
                });
                continue;
            }
            let anchor_w = places[orig_p].then(old.hung.on_parent).translation;
            let anchor_d = plane.signed_distance(anchor_w);
            let both_split = part_bodies[orig_p].0.is_some()
                && part_bodies[orig_p].1.is_some()
                && part_bodies[orig_c].0.is_some()
                && part_bodies[orig_c].1.is_some();
            if both_split && anchor_d.abs() <= DUAL_JOINT_BAND {
                for (pb, cb) in [
                    (
                        part_bodies[orig_p].0.unwrap(),
                        part_bodies[orig_c].0.unwrap(),
                    ),
                    (
                        part_bodies[orig_p].1.unwrap(),
                        part_bodies[orig_c].1.unwrap(),
                    ),
                ] {
                    let handle = insert_joint(
                        &mut self.physics,
                        ragdoll.bodies[pb],
                        ragdoll.bodies[cb],
                        old.hung,
                    );
                    ragdoll.active_joints.push(ActiveJoint {
                        parent_body: pb,
                        child_body: cb,
                        handle,
                        hung: old.hung,
                    });
                }
                continue;
            }
            let anchor_side = if anchor_d >= 0.0 {
                Side::Pos
            } else {
                Side::Neg
            };
            let p_body = match anchor_side {
                Side::Neg => part_bodies[orig_p].0,
                Side::Pos => part_bodies[orig_p].1,
            };
            let c_body = match anchor_side {
                Side::Neg => part_bodies[orig_c].0,
                Side::Pos => part_bodies[orig_c].1,
            };
            if let (Some(pb), Some(cb)) = (p_body, c_body) {
                let handle = insert_joint(
                    &mut self.physics,
                    ragdoll.bodies[pb],
                    ragdoll.bodies[cb],
                    old.hung,
                );
                ragdoll.active_joints.push(ActiveJoint {
                    parent_body: pb,
                    child_body: cb,
                    handle,
                    hung: old.hung,
                });
            }
        }

        // Classify Template::auto riders against the plane.
        let mut rider_bodies = Vec::with_capacity(template.riders.len());
        for rider in &template.riders {
            let allowed =
                part_mask.is_none_or(|mask| mask.get(rider.part).copied().unwrap_or(false));
            let world_at = places[rider.part].then(rider.on_part).translation;
            let side = if allowed && plane.signed_distance(world_at) >= 0.0 {
                Side::Pos
            } else {
                Side::Neg
            };
            let chosen = match side {
                Side::Neg => part_bodies[rider.part]
                    .0
                    .map(|b| (b, Side::Neg))
                    .or_else(|| part_bodies[rider.part].1.map(|b| (b, Side::Pos))),
                Side::Pos => part_bodies[rider.part]
                    .1
                    .map(|b| (b, Side::Pos))
                    .or_else(|| part_bodies[rider.part].0.map(|b| (b, Side::Neg))),
            }
            .unwrap_or((rider.part, Side::Neg));
            rider_bodies.push(chosen);
        }

        // BFS connected components on BOTH sides to assign islands:
        // - Primary Neg component (containing pelvis/root if Neg, else heaviest Neg) = 0
        // - Secondary disconnected Neg components (e.g. a severed arm below a waist cut) = 128, 129, ...
        // - Pos connected components = 1, 2, ..., 127
        let total_bodies = ragdoll.bodies.len();
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); total_bodies];
        for j in &ragdoll.active_joints {
            adj[j.parent_body].push(j.child_body);
            adj[j.child_body].push(j.parent_body);
        }
        let mut visited = vec![false; total_bodies];
        let grace = ragdoll.step_count.saturating_add(5);
        for m in &mut ragdoll.body_meta {
            m.grace_until_step = grace;
            if m.side == Side::Neg {
                m.island = 0;
            }
        }
        let pelvis_idx = template
            .parts
            .iter()
            .position(|p| p.name == "pelvis")
            .unwrap_or(0);
        let mut neg_comps: Vec<Vec<usize>> = Vec::new();
        for start in 0..total_bodies {
            if visited[start] || ragdoll.body_meta[start].side != Side::Neg {
                continue;
            }
            let mut comp = Vec::new();
            let mut queue = vec![start];
            visited[start] = true;
            while let Some(u) = queue.pop() {
                comp.push(u);
                for &v in &adj[u] {
                    if !visited[v] && ragdoll.body_meta[v].side == Side::Neg {
                        visited[v] = true;
                        queue.push(v);
                    }
                }
            }
            neg_comps.push(comp);
        }
        let primary_neg = neg_comps
            .iter()
            .position(|c| c.contains(&pelvis_idx))
            .or_else(|| {
                neg_comps
                    .iter()
                    .enumerate()
                    .max_by(|(_, a), (_, b)| {
                        let ma: f32 = a.iter().map(|&i| ragdoll.masses[i].mass).sum();
                        let mb: f32 = b.iter().map(|&i| ragdoll.masses[i].mass).sum();
                        ma.total_cmp(&mb)
                    })
                    .map(|(i, _)| i)
            })
            .unwrap_or(0);
        let mut extra_neg_id = 128u8;
        let mut detached_neg_islands: Vec<Vec<usize>> = Vec::new();
        for (ci, comp) in neg_comps.into_iter().enumerate() {
            let isl = if ci == primary_neg {
                0u8
            } else {
                let id = extra_neg_id;
                extra_neg_id = extra_neg_id.saturating_add(1);
                id
            };
            for &b in &comp {
                ragdoll.body_meta[b].island = isl;
            }
            if isl != 0 {
                detached_neg_islands.push(comp);
            }
        }
        let mut pos_islands: Vec<Vec<usize>> = Vec::new();
        for start in 0..total_bodies {
            if visited[start] || ragdoll.body_meta[start].side != Side::Pos {
                continue;
            }
            let island_id = (pos_islands.len() + 1).min(127) as u8;
            let mut comp = Vec::new();
            let mut queue = vec![start];
            visited[start] = true;
            while let Some(u) = queue.pop() {
                ragdoll.body_meta[u].island = island_id;
                comp.push(u);
                for &v in &adj[u] {
                    if !visited[v] && ragdoll.body_meta[v].side == Side::Pos {
                        visited[v] = true;
                        queue.push(v);
                    }
                }
            }
            pos_islands.push(comp);
        }

        // Weighty blade impulses per Pos island (with lateral peel for vertical overhead cleaves).
        let swing_dir = swing_vel.normalize_or_zero();
        let vertical_cleave = plane.normal.z.abs() < 0.45 && swing_dir.z < -0.35;
        let effective_swing = if vertical_cleave {
            swing_dir.with_z(swing_dir.z.max(-0.18))
        } else {
            swing_dir
        };
        let (swing_w, normal_w) = if vertical_cleave {
            (0.35, 0.88)
        } else {
            (0.72, 0.42)
        };
        let spin_axis = blade_axis
            .try_normalize()
            .unwrap_or_else(|| plane.normal.cross(swing_dir).normalize_or_zero());
        let mut total_pos_mass = 0.0f32;
        for island in &pos_islands {
            let mut mass = 0.0f32;
            let mut com = Vec3::ZERO;
            for &b in island {
                if let Some(rigid) = self.physics.bodies.get(ragdoll.bodies[b]) {
                    let m = ragdoll.masses[b].mass;
                    let p = frame(rigid.position()).point(ragdoll.body_meta[b].solid.centre());
                    mass += m;
                    com += p * m;
                }
            }
            if mass > 1e-4 {
                com /= mass;
            }
            total_pos_mass += mass;
            // Smooth weight curve: light limbs (<5 kg) zip off briskly; heavy torsos (>12 kg)
            // cleave heavily and drop/slide under gravity without floating or twisting violently.
            let heavy_t = ((mass - 4.0) / 12.0).clamp(0.0, 1.0);
            let speed = 4.6 * (1.0 - heavy_t) + 1.85 * heavy_t;
            let tumble = 5.2 * (1.0 - heavy_t) + 2.2 * heavy_t;
            let lift = 0.24 * (1.0 - heavy_t) + 0.05 * heavy_t;
            let raw_dir = (effective_swing * swing_w + plane.normal * normal_w + Vec3::Z * lift)
                .try_normalize()
                .unwrap_or(plane.normal);
            let mut v_push = raw_dir * speed;
            // Cap upward pop on heavy pieces so bisected torsos slide/fall naturally.
            let max_z = 2.0 * (1.0 - heavy_t) + 0.50 * heavy_t;
            v_push.z = v_push.z.min(max_z);
            let w_push = spin_axis * tumble;
            let shift = vector(plane.normal * 0.004 + v_push * ahead.clamp(0.0, 0.03));

            // Apply coherent rigid-body velocity (`v_push + w_push × r`) across all
            // jointed bodies of the island so limbs tumble smoothly together instead
            // of fighting their joints in opposite directions.
            for &b in island {
                if let Some(rigid) = self.physics.bodies.get_mut(ragdoll.bodies[b]) {
                    let p = frame(rigid.position()).point(ragdoll.body_meta[b].solid.centre());
                    let lin = vec3(rigid.linvel()) + v_push + w_push.cross(p - com);
                    let ang = vec3(rigid.angvel()) + w_push;
                    rigid.set_linvel(vector(lin), true);
                    rigid.set_angvel(vector(ang), true);
                    let to = rigid.translation() + shift;
                    rigid.set_translation(to, true);
                }
            }
        }

        // Subtle opposing recoil on the primary `-` body (`island == 0`), plus clean
        // separation + tumble on any detached secondary `-` limbs (`island >= 128`,
        // such as a severed forearm hanging below a horizontal torso slice).
        let recoil_speed = if vertical_cleave { 0.95 } else { 0.45 };
        let neg_recoil =
            (-plane.normal * recoil_speed).with_z((-plane.normal.z * recoil_speed).max(-0.15));
        for b in 0..total_bodies {
            if ragdoll.body_meta[b].side == Side::Neg
                && ragdoll.body_meta[b].island == 0
                && let Some(rigid) = self.physics.bodies.get_mut(ragdoll.bodies[b])
            {
                let lin = vec3(rigid.linvel()) + neg_recoil;
                rigid.set_linvel(vector(lin), true);
            }
        }
        for island in &detached_neg_islands {
            let mut mass = 0.0f32;
            let mut com = Vec3::ZERO;
            for &b in island {
                if let Some(rigid) = self.physics.bodies.get(ragdoll.bodies[b]) {
                    let m = ragdoll.masses[b].mass;
                    let p = frame(rigid.position()).point(ragdoll.body_meta[b].solid.centre());
                    mass += m;
                    com += p * m;
                }
            }
            if mass > 1e-4 {
                com /= mass;
            }
            let v_sep = (-plane.normal * 0.75 + effective_swing * 0.45).with_z(-0.25);
            let w_sep = -spin_axis * 2.8;
            let shift = vector(-plane.normal * 0.004);
            for &b in island {
                if let Some(rigid) = self.physics.bodies.get_mut(ragdoll.bodies[b]) {
                    let p = frame(rigid.position()).point(ragdoll.body_meta[b].solid.centre());
                    let lin = vec3(rigid.linvel()) + v_sep + w_sep.cross(p - com);
                    let ang = vec3(rigid.angvel()) + w_sep;
                    rigid.set_linvel(vector(lin), true);
                    rigid.set_angvel(vector(ang), true);
                    let to = rigid.translation() + shift;
                    rigid.set_translation(to, true);
                }
            }
        }

        // Check whether pelvis was separated from chest or vertically bisected (legs buckle quickly).
        let chest_idx = template
            .parts
            .iter()
            .position(|p| p.name == "chest")
            .or_else(|| template.parts.iter().position(|p| p.name == "belly"));
        let pelvis_split =
            part_bodies[pelvis_idx].0.is_some() && part_bodies[pelvis_idx].1.is_some();
        let separated_pelvis_from_chest = pelvis_split
            || chest_idx.is_some_and(|ci| {
                part_bodies[pelvis_idx].0.is_some()
                    && (part_bodies[ci].0.is_none() || part_bodies[ci].1.is_some())
            });
        let head_severed = template
            .parts
            .iter()
            .position(|p| p.name == "head")
            .is_some_and(|hi| part_bodies[hi].1.is_some());
        let heavy_bisection = separated_pelvis_from_chest || head_severed || total_pos_mass >= 5.0;

        let body_islands: Vec<u8> = ragdoll.body_meta.iter().map(|m| m.island).collect();
        ragdoll.part_bodies = part_bodies.clone();
        ragdoll.rider_bodies = rider_bodies.clone();
        ragdoll.sliced = true;
        self.clear_floor(slot, &pos_islands, &places);
        self.clear_floor(slot, &detached_neg_islands, &places);

        Some(SliceResult {
            part_split,
            part_bodies,
            rider_bodies,
            separated_pelvis_from_chest,
            heavy_bisection,
            pos_islands: pos_islands.len(),
            body_islands,
        })
    }

    /// Whether ragdoll `id` has already been planar-sliced.
    pub fn is_sliced(&self, id: Id) -> bool {
        self.ragdolls
            .get(id.0 as usize)
            .and_then(Option::as_ref)
            .is_some_and(|r| r.sliced)
    }

    /// Attaches an auxiliary zero-mass collider (e.g. a held weapon capsule)
    /// to the live rigid body for `(orig_part, side)` so held guns and blades
    /// collide with the floor and walls instead of clipping underground.
    pub fn add_extra_solid(&mut self, id: Id, orig_part: usize, side: Side, solid: Solid) {
        let slot = id.0 as usize;
        let Some(ragdoll) = self.ragdolls.get(slot).and_then(Option::as_ref) else {
            return;
        };
        let Some(&(neg, pos)) = ragdoll.part_bodies.get(orig_part) else {
            return;
        };
        let body_idx = match side {
            Side::Neg => neg.or(pos),
            Side::Pos => pos.or(neg),
        };
        let Some(body_idx) = body_idx else {
            return;
        };
        let Some(&handle) = ragdoll.bodies.get(body_idx) else {
            return;
        };
        let (friction, bounce) = ragdoll.template.material.surface();
        let (shape, at) = collider_of(&solid);
        let collider = shape
            .position(at)
            .density(0.0)
            .friction(friction)
            .restitution(bounce)
            .user_data((slot as u128) << 8 | body_idx as u128)
            .active_hooks(ActiveHooks::FILTER_CONTACT_PAIRS);
        self.physics.insert_collider(collider, Some(handle));
    }

    /// World-space translation of part 0 (the pelvis / primary root body)
    /// without allocating, or `None` when `id` has no live bodies.
    pub fn root_translation(&self, id: Id) -> Option<Vec3> {
        let ragdoll = self.ragdolls.get(id.0 as usize)?.as_ref()?;
        let &handle = ragdoll.bodies.first()?;
        let body = self.physics.bodies.get(handle)?;
        Some(vec3(body.position().translation))
    }

    /// World-space translation of one representative body per active island
    /// (for multi-island level triangle gathering so sliding halves never clip
    /// through stairs or distant floors).
    pub fn island_roots(&self, id: Id) -> Vec<Vec3> {
        let Some(ragdoll) = self.ragdolls.get(id.0 as usize).and_then(Option::as_ref) else {
            return Vec::new();
        };
        let mut seen = BTreeSet::new();
        let mut roots = Vec::new();
        for (i, meta) in ragdoll.body_meta.iter().enumerate() {
            if seen.insert(meta.island)
                && let Some(body) = self.physics.bodies.get(ragdoll.bodies[i])
            {
                roots.push(vec3(body.position().translation));
            }
        }
        roots
    }

    /// Every live body's `(orig_part, side, world_frame)` for dual-half posing.
    pub fn body_frames(&self, id: Id) -> Option<Vec<(usize, Side, Frame)>> {
        let ragdoll = self.ragdolls.get(id.0 as usize)?.as_ref()?;
        ragdoll
            .bodies
            .iter()
            .zip(&ragdoll.body_meta)
            .map(|(&handle, meta)| {
                let body = self.physics.bodies.get(handle)?;
                Some((meta.orig_part, meta.side, frame(body.position())))
            })
            .collect()
    }

    /// Per template rider: `(orig_part, live_body_idx, side, world_frame)`.
    pub fn rider_frames(&self, id: Id) -> Option<Vec<(usize, Side, Frame)>> {
        let ragdoll = self.ragdolls.get(id.0 as usize)?.as_ref()?;
        ragdoll
            .rider_bodies
            .iter()
            .map(|&(body_idx, side)| {
                let body = self.physics.bodies.get(*ragdoll.bodies.get(body_idx)?)?;
                let orig_part = ragdoll.body_meta.get(body_idx)?.orig_part;
                Some((orig_part, side, frame(body.position())))
            })
            .collect()
    }

    /// Every live body's `(island, orig_part, side, world_frame, solid)` for
    /// dual-half shadow casting.
    pub fn active_solids(&self, id: Id) -> Vec<(u8, usize, Side, Frame, Solid)> {
        let Some(ragdoll) = self.ragdolls.get(id.0 as usize).and_then(Option::as_ref) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(ragdoll.bodies.len());
        for (&handle, meta) in ragdoll.bodies.iter().zip(&ragdoll.body_meta) {
            if let Some(body) = self.physics.bodies.get(handle) {
                out.push((
                    meta.island,
                    meta.orig_part,
                    meta.side,
                    frame(body.position()),
                    meta.solid,
                ));
            }
        }
        out
    }

    /// Fast ray segment hit against the level faces already gathered in this
    /// world's spatial grid: returns `(hit_point, unit_normal)` in Game Z-up metres.
    /// Zero heap allocations in the common single-cell ray case (e.g. spark bounces).
    pub fn ray_hit(&self, from: Vec3, to: Vec3) -> Option<(Vec3, Vec3)> {
        let margin = Vec3::splat(1e-3);
        let (low, high) = cells_over([from.min(to) - margin, from.max(to) + margin].into_iter());
        let mut best: Option<(f32, &[Vec3; 3])> = None;
        let mut test_idx = |index: u32| {
            let corners = &self.corners[index as usize];
            if let Some(share) = crossing(from, to, corners)
                && best.is_none_or(|(b, _)| share < b)
            {
                best = Some((share, corners));
            }
        };
        if low == high {
            for &idx in &self.wide {
                test_idx(idx);
            }
            if let Some(cell) = self.cells.get(&low) {
                for &idx in cell {
                    test_idx(idx);
                }
            }
        } else {
            for (share, corners) in self.crossings(from, to) {
                if best.is_none_or(|(b, _)| share < b) {
                    best = Some((share, corners));
                }
            }
        }
        let (share, corners) = best?;
        let hit = from.lerp(to, share);
        let mut normal = (corners[1] - corners[0])
            .cross(corners[2] - corners[0])
            .normalize_or_zero();
        if normal.dot(to - from) > 0.0 {
            normal = -normal;
        }
        Some((hit, normal))
    }

    /// Takes the ragdoll out of the world, its bodies and joints with it:
    /// its slot is free for the next.
    pub fn remove(&mut self, id: Id) {
        let Some(ragdoll) = self.ragdolls.get_mut(id.0 as usize).and_then(Option::take) else {
            return;
        };
        for handle in ragdoll.bodies {
            self.physics.remove_body(handle);
        }
    }

    /// Whether part `part` of the ragdoll is cut off its body.
    pub fn cut_off(&self, id: Id, part: usize) -> bool {
        self.ragdolls
            .get(id.0 as usize)
            .and_then(Option::as_ref)
            .is_some_and(|ragdoll| ragdoll.cut(part))
    }

    /// Whether part `part` on `side` currently shares a live physics joint with
    /// its template parent part on the same side.
    pub fn has_parent_joint(&self, id: Id, part: usize, side: Side) -> bool {
        let Some(ragdoll) = self.ragdolls.get(id.0 as usize).and_then(Option::as_ref) else {
            return false;
        };
        let Some(parent_part) = ragdoll.template.parts.get(part).and_then(|p| p.parent) else {
            return false;
        };
        let body_of = |p: usize| -> Option<usize> {
            ragdoll
                .part_bodies
                .get(p)
                .and_then(|&(neg, pos)| match side {
                    Side::Neg => neg,
                    Side::Pos => pos,
                })
        };
        let (Some(pb), Some(cb)) = (body_of(parent_part), body_of(part)) else {
            return false;
        };
        ragdoll.active_joints.iter().any(|j| {
            (j.parent_body == pb && j.child_body == cb)
                || (j.parent_body == cb && j.child_body == pb)
        })
    }

    /// The parts whose joints to their parents were cut (bit per part).
    /// Each one is the first part of a piece that lies apart from the
    /// body: the part itself and all that still hangs on it.
    pub fn severed(&self, id: Id) -> u64 {
        let Some(ragdoll) = self.ragdolls.get(id.0 as usize).and_then(Option::as_ref) else {
            return 0;
        };
        let parts = &ragdoll.template.parts;
        (0..parts.len().min(64))
            .filter(|&part| {
                parts[part].parent.is_some()
                    && !ragdoll
                        .active_joints
                        .iter()
                        .any(|j| ragdoll.body_meta[j.child_body].orig_part == part)
            })
            .fold(0, |severed, part| severed | 1 << part)
    }

    /// Each original part's primary body (world, by part).
    pub fn places(&self, id: Id) -> Option<Vec<Frame>> {
        let ragdoll = self.ragdolls.get(id.0 as usize)?.as_ref()?;
        let n = ragdoll.template.parts.len();
        (0..n)
            .map(|i| {
                Some(frame(
                    self.physics.bodies.get(ragdoll.bodies[i])?.position(),
                ))
            })
            .collect()
    }

    /// Whether every body of the ragdoll has come to rest (and sleeps).
    pub fn resting(&self, id: Id) -> bool {
        self.ragdolls
            .get(id.0 as usize)
            .and_then(Option::as_ref)
            .is_some_and(|ragdoll| asleep(&self.physics.bodies, ragdoll))
    }

    /// How many ragdolls there are, and how many bodies move.
    pub fn counts(&self) -> (usize, usize) {
        let ragdolls = self.ragdolls.iter().flatten().count();
        let moving = self
            .physics
            .bodies
            .iter()
            .filter(|(_, body)| body.is_dynamic() && !body.is_sleeping())
            .count();
        (ragdolls, moving)
    }

    /// Runs the world on by `seconds`, in fixed steps.
    pub fn step(&mut self, seconds: f32) {
        self.behind = (self.behind + seconds.max(0.0)).min(STEP * MAX_STEPS as f32);
        while self.behind >= STEP {
            self.behind -= STEP;
            for ragdoll in self.ragdolls.iter_mut().flatten() {
                ragdoll.step_count = ragdoll.step_count.wrapping_add(1);
                if asleep(&self.physics.bodies, ragdoll) {
                    continue;
                }
                drive(&mut self.physics.bodies, ragdoll);
                rub(&mut self.physics.bodies, ragdoll);
                for (child, parent, pull) in limit_twists(&self.physics.bodies, ragdoll) {
                    turn_apart(&mut self.physics.bodies, ragdoll, (child, parent), pull);
                }
            }
            let hooks = Touching(&self.ragdolls);
            self.physics.step_with_events(&hooks, &());
            let mut slept: Vec<usize> = Vec::new();
            for (slot, ragdoll) in self.ragdolls.iter_mut().enumerate() {
                let Some(ragdoll) = ragdoll else {
                    continue;
                };
                lie_still(&mut self.physics.bodies, ragdoll);
                if settle(&mut self.physics.bodies, ragdoll) {
                    slept.push(slot);
                }
            }
            // A sleeping body wakes at the touch of one awake. Bodies lying on
            // each other must therefore sleep together, or they wake each
            // other for as long as one of them still moves a little.
            while let Some(slot) = slept.pop() {
                for other in self.touching(slot) {
                    let bodies = &mut self.physics.bodies;
                    if let Some(ragdoll) = self.ragdolls[other].as_mut()
                        && ragdoll.muscles.hold == 0.0
                        && ragdoll.muscles.tone == 0.0
                        && ragdoll.slow_for >= SLOW_FOR_TOGETHER
                        && !asleep(bodies, ragdoll)
                        && slow(bodies, ragdoll)
                    {
                        sleep(bodies, ragdoll);
                        slept.push(other);
                    }
                }
            }
        }
    }

    /// The greatest speed (m/s) of a body that is marked as asleep.
    #[cfg(feature = "probes")]
    pub fn asleep_speed(&self) -> f32 {
        let handles = self.ragdolls.iter().flatten().flat_map(|r| &r.bodies);
        handles
            .filter_map(|&handle| self.physics.bodies.get(handle))
            .filter(|body| body.is_sleeping())
            .map(|body| body.linvel().length())
            .fold(0.0, f32::max)
    }

    /// The other ragdolls in contact with ragdoll `slot`, by slot.
    fn touching(&self, slot: usize) -> BTreeSet<usize> {
        let Some(ragdoll) = self.ragdolls.get(slot).and_then(Option::as_ref) else {
            return BTreeSet::new();
        };
        let owner = |handle| {
            let data = self.physics.colliders.get(handle)?.user_data;
            (data != LEVEL).then_some((data >> 8) as usize)
        };
        ragdoll
            .bodies
            .iter()
            .filter_map(|&handle| self.physics.bodies.get(handle))
            .flat_map(|body| body.colliders())
            .flat_map(|&collider| self.physics.narrow_phase.contact_pairs_with(collider))
            .filter(|pair| pair.has_any_active_contact())
            .flat_map(|pair| [owner(pair.collider1), owner(pair.collider2)])
            .flatten()
            .filter(|&other| other != slot)
            .collect()
    }
}

/// Puts a ragdoll that was let go to sleep. This happens once it has lain
/// still for `SETTLE`, has been all but down for `SLOW_FOR`, or has been
/// let go for `LIMP_AT_MOST`. A ragdoll that is all but down is damped hard
/// until then. Returns whether the ragdoll was put to sleep.
fn settle(bodies: &mut RigidBodySet, ragdoll: &mut Ragdoll) -> bool {
    if ragdoll.muscles.hold > 0.0 || asleep(bodies, ragdoll) {
        ragdoll.still = None;
        ragdoll.slow_for = 0.0;
        ragdoll.limp_for = 0.0;
        return false;
    }
    ragdoll.limp_for += STEP;
    let slow = slow(bodies, ragdoll);
    ragdoll.slow_for = if slow { ragdoll.slow_for + STEP } else { 0.0 };
    let mut places = Vec::with_capacity(ragdoll.bodies.len());
    if ragdoll.sliced {
        // Apply resting damping per island so a still-tipping or airborne half
        // never gets slowed down in mid-air because another island has landed.
        let mut island_moving = [false; 256];
        for (idx, &handle) in ragdoll.bodies.iter().enumerate() {
            if let Some(body) = bodies.get(handle)
                && (body.linvel().length() >= SLOW || body.angvel().length() >= 0.45)
            {
                let isl = usize::from(ragdoll.body_meta[idx].island);
                island_moving[isl] = true;
            }
        }
        for (idx, &handle) in ragdoll.bodies.iter().enumerate() {
            let isl = usize::from(ragdoll.body_meta[idx].island);
            let (linear, angular) = if island_moving[isl] {
                (LINEAR_DAMPING, ANGULAR_DAMPING)
            } else {
                RESTING_DAMPING
            };
            if let Some(body) = bodies.get_mut(handle) {
                body.set_linear_damping(linear);
                body.set_angular_damping(angular);
                places.push(frame(body.position()));
            }
        }
    } else {
        let (linear, angular) = if slow {
            RESTING_DAMPING
        } else {
            (LINEAR_DAMPING, ANGULAR_DAMPING)
        };
        for &handle in &ragdoll.bodies {
            if let Some(body) = bodies.get_mut(handle) {
                body.set_linear_damping(linear);
                body.set_angular_damping(angular);
                places.push(frame(body.position()));
            }
        }
    }
    let still = |then: &[Frame]| {
        then.iter().zip(&places).all(|(a, b)| {
            a.translation.distance(b.translation) < STILL.0
                && a.rotation.angle_between(b.rotation) < STILL.1
        })
    };
    let settled = match &mut ragdoll.still {
        Some((seconds, then)) if still(then) => {
            *seconds += STEP;
            *seconds >= SETTLE
        }
        _ => {
            ragdoll.still = Some((0.0, places));
            false
        }
    };
    let settling = settled || ragdoll.slow_for >= SLOW_FOR || ragdoll.limp_for >= LIMP_AT_MOST;
    if settling {
        sleep(bodies, ragdoll);
    }
    settling
}

/// Whether every body of the ragdoll is all but down (slower than `SLOW`,
/// and for sliced ragdolls not still tipping over under gravity).
fn slow(bodies: &RigidBodySet, ragdoll: &Ragdoll) -> bool {
    ragdoll
        .bodies
        .iter()
        .filter_map(|&handle| bodies.get(handle))
        .all(|body| {
            body.linvel().length() < SLOW && (!ragdoll.sliced || body.angvel().length() < 0.45)
        })
}

fn sleep(bodies: &mut RigidBodySet, ragdoll: &mut Ragdoll) {
    ragdoll.laid.clear();
    for &handle in &ragdoll.bodies {
        let laid = bodies.get_mut(handle).map(|body| {
            body.sleep();
            frame(body.position())
        });
        ragdoll.laid.push(laid.unwrap_or(Frame::IDENTITY));
    }
    ragdoll.still = None;
    ragdoll.slow_for = 0.0;
    ragdoll.limp_for = 0.0;
}

/// Puts each sleeping body that moved in the last step back where `sleep`
/// left it. Rapier puts bodies to sleep only together with all the bodies
/// they touch. Until then it still moves a body that `sleep` marked, but
/// without its contact with the floor. The body then fell, and once it was
/// fast enough Rapier never put it to sleep and it left the level.
fn lie_still(bodies: &mut RigidBodySet, ragdoll: &Ragdoll) {
    for (&handle, laid) in ragdoll.bodies.iter().zip(&ragdoll.laid) {
        let moved = bodies.get(handle).is_some_and(|body| {
            body.is_dynamic() && body.is_sleeping() && body.linvel() != Vector::ZERO
        });
        if moved && let Some(body) = bodies.get_mut(handle) {
            body.set_position(pose(*laid), false);
            body.sleep();
        }
    }
}

/// Whether every body of the ragdoll sleeps. A body held in the ground
/// always counts as asleep.
fn asleep(bodies: &RigidBodySet, ragdoll: &Ragdoll) -> bool {
    ragdoll.bodies.iter().all(|&handle| {
        bodies
            .get(handle)
            .is_none_or(|body| !body.is_dynamic() || body.is_sleeping())
    })
}

/// A turn `pull` (N·m·s) on part `child`, and the same the other way on
/// `parent`: what a joint's own forces do.
fn turn_apart(
    bodies: &mut RigidBodySet,
    ragdoll: &Ragdoll,
    (child, parent): (usize, usize),
    pull: Vec3,
) {
    for (part, pull) in [(child, pull), (parent, -pull)] {
        if let Some(body) = bodies.get_mut(ragdoll.bodies[part]) {
            body.apply_torque_impulse(vector(pull), true);
        }
    }
}

/// Each joint's friction, once the hold has let go: it takes a share of
/// the joint's relative spin and holds it fast below a spin, so a limp
/// arm on the floor does not roll on for ever under its forearm's weight.
fn rub(bodies: &mut RigidBodySet, ragdoll: &Ragdoll) {
    if ragdoll.muscles.hold > 0.0 {
        return;
    }
    let (share, fast) = ragdoll.template.material.joint_friction();
    for joint in &ragdoll.active_joints {
        let (index, parent) = (joint.child_body, joint.parent_body);
        let (Some(child), Some(held)) = (
            bodies.get(ragdoll.bodies[index]),
            bodies.get(ragdoll.bodies[parent]),
        ) else {
            continue;
        };
        let spin = vec3(child.angvel()) - vec3(held.angvel());
        let Some(axis) = spin.try_normalize() else {
            continue;
        };
        // On sliced ragdolls, never lock slow joints at 100% (`taken = 1.0`):
        // a severed leg or half-torso tipping down under gravity starts below
        // `fast` and would otherwise weld itself stuck at 45° in mid-air!
        let taken = if ragdoll.sliced {
            (share * 1.5).min(0.18)
        } else if spin.length() < fast {
            1.0
        } else {
            share
        };
        let inertia = shared(
            (&ragdoll.masses[index], quat(*child.rotation())),
            (&ragdoll.masses[parent], quat(*held.rotation())),
            axis,
        );
        turn_apart(bodies, ragdoll, (index, parent), -spin * inertia * taken);
    }
}

/// Whether a ball joint swings so far that its twist is held by
/// `limit_twists`: Rapier's twist limit pushes about the parent's axis,
/// which fights the cone once the bone swings far from it; below this a
/// hard limit holds (a droid's stiff joints).
/// The lowest and highest cells (`CELL`) that `points` reach, seen from
/// above.
fn cells_over(points: impl Iterator<Item = Vec3>) -> ((i32, i32), (i32, i32)) {
    let (low, high) = points.fold((Vec3::MAX, Vec3::MIN), |(low, high), point| {
        (low.min(point), high.max(point))
    });
    let cell = |at: f32| (at / CELL).floor().clamp(i32::MIN as f32, i32::MAX as f32) as i32;
    ((cell(low.x), cell(low.y)), (cell(high.x), cell(high.y)))
}

/// How many cells lie from `low` to `high`.
fn spanned(low: (i32, i32), high: (i32, i32)) -> i64 {
    (i64::from(high.0) - i64::from(low.0) + 1) * (i64::from(high.1) - i64::from(low.1) + 1)
}

/// Where the segment from `from` to `to` crosses triangle `corners`, as a
/// share of its length (either face of it).
fn crossing(from: Vec3, to: Vec3, [a, b, c]: &[Vec3; 3]) -> Option<f32> {
    let way = to - from;
    let (ab, ac) = (*b - *a, *c - *a);
    let p = way.cross(ac);
    let det = ab.dot(p);
    if det.abs() < f32::EPSILON {
        return None;
    }
    let off = from - *a;
    let u = off.dot(p) / det;
    let q = off.cross(ab);
    let v = way.dot(q) / det;
    let t = ac.dot(q) / det;
    ((0.0..=1.0).contains(&u) && v >= 0.0 && u + v <= 1.0 && (0.0..=1.0).contains(&t)).then_some(t)
}

/// `places` (world, by part) with each part moved so that its joint meets
/// its parent's anchor, parents first. A dead clip can move a node that
/// has no part. The parts below that node are then apart from the body.
fn joined(template: &Template, places: &[Frame]) -> Vec<Frame> {
    let mut joined = places.to_vec();
    for (index, part) in template.parts.iter().enumerate() {
        if let (Some(parent), Some(joint)) = (part.parent, part.joint)
            && parent < index
        {
            let anchor = joined[parent].then(joint.on_parent).translation;
            let place = &mut joined[index];
            place.translation = anchor - place.rotation * joint.on_child.translation;
        }
    }
    joined
}

/// Whether a level face faces up, as a floor does. A face's corners turn
/// anticlockwise seen from outside its brush.
fn faces_up([a, b, c]: &[Vec3; 3]) -> bool {
    (*b - *a).cross(*c - *a).z > 0.0
}

/// The lowest point of a solid placed at `place` (world z).
fn lowest(solid: &Solid, place: Frame) -> f32 {
    match *solid {
        Solid::Capsule { ends, radius } => {
            ends.iter()
                .map(|end| place.point(*end).z)
                .fold(f32::MAX, f32::min)
                - radius
        }
        Solid::Cuboid { centre, turn, half } => (0..8)
            .map(|corner| {
                let sign = |bit: i32| if corner & bit == 0 { -1.0 } else { 1.0 };
                place
                    .point(centre + turn * (Vec3::new(sign(1), sign(2), sign(4)) * half))
                    .z
            })
            .fold(f32::MAX, f32::min),
    }
}

fn wide(cone: f32) -> bool {
    cone > WIDE_CONE.to_radians()
}

/// Turns back each wide ball joint twisted past its limit, about the bone's own
/// axis (the joint frame's X on the child), the parent turned the other
/// way.
fn limit_twists(bodies: &RigidBodySet, ragdoll: &Ragdoll) -> Vec<(usize, usize, Vec3)> {
    let mut pulls = Vec::new();
    for active in &ragdoll.active_joints {
        let (index, parent, joint) = (active.child_body, active.parent_body, active.hung);
        let JointKind::Ball { twist: limit, cone } = joint.kind else {
            continue;
        };
        if !wide(cone) {
            continue;
        }
        let (Some(child), Some(held)) = (
            bodies.get(ragdoll.bodies[index]),
            bodies.get(ragdoll.bodies[parent]),
        ) else {
            continue;
        };
        let on_child = quat(*child.rotation()) * joint.on_child.rotation;
        let on_parent = quat(*held.rotation()) * joint.on_parent.rotation;
        let relative = on_parent.inverse() * on_child;
        let relative = if relative.w < 0.0 {
            -relative
        } else {
            relative
        };
        let twist = 2.0 * relative.x.atan2(relative.w);
        let excess = twist - twist.clamp(-limit, limit);
        if excess.abs() <= TWIST_SLACK {
            continue;
        }
        let axis = on_child * Vec3::X;
        let spin = (vec3(child.angvel()) - vec3(held.angvel())).dot(axis);
        let wanted = -excess / TWIST_TIME;
        // Only ever back toward the limit.
        let change = if excess > 0.0 {
            (wanted - spin).min(0.0)
        } else {
            (wanted - spin).max(0.0)
        };
        let inertia = shared(
            (&ragdoll.masses[index], quat(*child.rotation())),
            (&ragdoll.masses[parent], quat(*held.rotation())),
            axis,
        );
        pulls.push((index, parent, axis * change * inertia * GAIN));
    }
    pulls
}

/// `joint` with its limits turned to take in the bodies where they start
/// (`parent` and `child`, world). A ball joint's cone is turned toward the
/// child's bone by as much as the bone's swing exceeds the cone. The
/// middle of its twist is turned by as much as the twist exceeds its
/// limit. A start pose outside the limits therefore sits at a limit, never
/// beyond it. A dead clip bends a krayt dragon's paws 60° to 100° from
/// their rest on its forearms. The solver snapped them back and threw a
/// leg 8 m into the air (issue 558).
fn eased(joint: Joint, (parent, child): (Frame, Frame)) -> Joint {
    let JointKind::Ball { cone, twist: limit } = joint.kind else {
        return joint;
    };
    let mut on_parent = parent.rotation * joint.on_parent.rotation;
    let on_child = child.rotation * joint.on_child.rotation;
    let (from, to) = (on_parent * Vec3::X, on_child * Vec3::X);
    let swing = from.angle_between(to);
    if swing > cone
        && let Some(axis) = from.cross(to).try_normalize()
    {
        on_parent = Quat::from_axis_angle(axis, swing - cone) * on_parent;
    }
    let relative = on_parent.inverse() * on_child;
    let relative = if relative.w < 0.0 {
        -relative
    } else {
        relative
    };
    let twist = 2.0 * relative.x.atan2(relative.w);
    let excess = twist - twist.clamp(-limit, limit);
    if excess != 0.0 {
        on_parent = Quat::from_axis_angle(to, excess) * on_parent;
    }
    Joint {
        on_parent: Frame::new(
            joint.on_parent.translation,
            parent.rotation.inverse() * on_parent,
        ),
        ..joint
    }
}

/// `velocity` as fast as a body is ever thrown: JA flings its dead at the
/// speed of its knockback, far past what a blow does to a person.
fn thrown(velocity: Vec3) -> Vec3 {
    let across = velocity.with_z(0.0).clamp_length_max(MAX_THROW.0);
    across.with_z(velocity.z.clamp(-MAX_THROW.1, MAX_THROW.1))
}

/// Sets the whole body moving as its animation moves it (its centre of
/// mass's velocity), once, in place of the velocity it was spawned with:
/// what struck it since (the killing blow) stays. From then on only
/// momentum, gravity and what it hits carry it, the drives being internal.
fn launch(bodies: &mut RigidBodySet, ragdoll: &Ragdoll) {
    let (mut mass, mut wanted) = (0.0, Vec3::ZERO);
    for (index, (&handle, body)) in ragdoll.bodies.iter().zip(&ragdoll.masses).enumerate() {
        if ragdoll.body_is_cut(index) {
            continue;
        }
        let orig = ragdoll.body_meta[index].orig_part;
        let Some(&(target, _)) = ragdoll.moving.get(orig) else {
            continue;
        };
        if bodies.get(handle).is_some() {
            mass += body.mass;
            wanted += target * body.mass;
        }
    }
    if mass <= 0.0 {
        return;
    }
    let change = thrown(wanted / mass) - ragdoll.spawned;
    for (index, &handle) in ragdoll.bodies.iter().enumerate() {
        if ragdoll.body_is_cut(index) {
            continue;
        }
        if let Some(rigid) = bodies.get_mut(handle) {
            let linvel = vec3(rigid.linvel()) + change;
            rigid.set_linvel(vector(linvel), true);
        }
    }
}

/// One step of a ragdoll's drives, as impulses: the hold on each body
/// toward its place in the animation, less their sum (so it shapes the
/// body but never carries it: a puppet's strings would hold it up in the
/// air), and the tone between each body and its parent (equal and
/// opposite, as a muscle pulls).
fn drive(bodies: &mut RigidBodySet, ragdoll: &Ragdoll) {
    let Muscles { hold, tone } = ragdoll.muscles;
    if hold <= 0.0 && tone <= 0.0 {
        return;
    }
    let state: Vec<Option<(Frame, Vec3, Vec3)>> = ragdoll
        .bodies
        .iter()
        .map(|&handle| {
            let body = bodies.get(handle)?;
            Some((
                frame(body.position()),
                vec3(body.linvel()),
                vec3(body.angvel()),
            ))
        })
        .collect();
    let mut pushes = vec![Vec3::ZERO; state.len()];
    if hold > 0.0 {
        for index in 0..state.len() {
            if ragdoll.body_is_cut(index) {
                continue;
            }
            let Some((place, linvel, angvel)) = state[index] else {
                continue;
            };
            let orig = ragdoll.body_meta[index].orig_part;
            let (Some(&target), Some(&(target_linvel, target_angvel))) =
                (ragdoll.targets.get(orig), ragdoll.moving.get(orig))
            else {
                continue;
            };
            let body = &ragdoll.masses[index];
            let wanted = target_linvel + (target.translation - place.translation) / HOLD_TIME;
            let push = ((wanted - linvel) * body.mass * GAIN * hold)
                .clamp_length_max(MAX_HOLD * body.mass * STEP * hold);
            let wanted = target_angvel + turn(place.rotation, target.rotation) / HOLD_TIME;
            let twist = body.turning(place.rotation, (wanted - angvel) * GAIN * hold);
            pushes[index] = push;
            if let Some(rigid) = bodies.get_mut(ragdoll.bodies[index]) {
                rigid.apply_torque_impulse(vector(twist), true);
            }
        }
    }
    // The muscle about each active joint on the uncut `-` side.
    if tone > 0.0 {
        for active in &ragdoll.active_joints {
            let (index, parent) = (active.child_body, active.parent_body);
            if ragdoll.body_is_cut(index) || ragdoll.body_is_cut(parent) {
                continue;
            }
            let (Some((place, _, angvel)), Some((parent_place, _, parent_angvel))) =
                (state[index], state[parent])
            else {
                continue;
            };
            let orig_c = ragdoll.body_meta[index].orig_part;
            let orig_p = ragdoll.body_meta[parent].orig_part;
            let (Some(&target), Some(&parent_target)) =
                (ragdoll.targets.get(orig_c), ragdoll.targets.get(orig_p))
            else {
                continue;
            };
            let (_, target_angvel) = ragdoll.moving[orig_c];
            let (_, parent_target_angvel) = ragdoll.moving[orig_p];
            let wanted_relative = parent_target.rotation.inverse() * target.rotation;
            let wanted = parent_place.rotation * wanted_relative;
            let error = turn(place.rotation, wanted);
            let wanted_spin = (target_angvel - parent_target_angvel) + error / TONE_TIME;
            let change = wanted_spin - (angvel - parent_angvel);
            let body = &ragdoll.masses[index];
            let inertia = change.try_normalize().map_or(0.0, |axis| {
                shared(
                    (body, place.rotation),
                    (&ragdoll.masses[parent], parent_place.rotation),
                    axis,
                )
            });
            let muscle =
                (change * inertia * GAIN * tone).clamp_length_max(MAX_TORQUE * STEP * tone);
            turn_apart(bodies, ragdoll, (index, parent), muscle);
        }
    }
    if hold > 0.0 {
        // Netted over the body still whole: what was cut off goes its own way.
        let whole = |index: &usize| !ragdoll.body_is_cut(*index);
        let mass: f32 = (0..pushes.len())
            .filter(whole)
            .map(|i| ragdoll.masses[i].mass)
            .sum();
        if mass > 1e-3 {
            let net = pushes.iter().sum::<Vec3>() / mass;
            for index in (0..pushes.len()).filter(whole) {
                if let Some(rigid) = bodies.get_mut(ragdoll.bodies[index]) {
                    let push = pushes[index] - net * ragdoll.masses[index].mass;
                    rigid.apply_impulse(vector(push), true);
                }
            }
        }
    }
}

fn collider_of(solid: &Solid) -> (ColliderBuilder, Pose) {
    match *solid {
        Solid::Capsule {
            ends: [a, b],
            radius,
        } => (
            ColliderBuilder::capsule_from_endpoints(vector(a), vector(b), radius),
            pose(Frame::IDENTITY),
        ),
        Solid::Cuboid { centre, turn, half } => (
            ColliderBuilder::cuboid(half.x.max(0.01), half.y.max(0.01), half.z.max(0.01)),
            pose(Frame::new(centre, turn)),
        ),
    }
}

fn insert_joint(
    physics: &mut PhysicsWorld,
    parent: RigidBodyHandle,
    child: RigidBodyHandle,
    joint: Joint,
) -> ImpulseJointHandle {
    let data = match joint.kind {
        JointKind::Ball { cone, twist } => {
            let ball = GenericJointBuilder::new(JointAxesMask::LOCKED_SPHERICAL_AXES)
                .coupled_axes(JointAxesMask::ANG_Y | JointAxesMask::ANG_Z)
                .limits(JointAxis::AngY, [0.0, cone])
                .limits(JointAxis::AngZ, [0.0, cone]);
            if wide(cone) {
                ball
            } else {
                ball.limits(JointAxis::AngX, [-twist, twist])
            }
        }
        JointKind::Hinge { max } => GenericJointBuilder::new(JointAxesMask::LOCKED_REVOLUTE_AXES)
            .limits(JointAxis::AngX, [0.0, max]),
    };
    let data = data
        .local_frame1(pose(joint.on_parent))
        .local_frame2(pose(joint.on_child))
        .contacts_enabled(false)
        .build();
    physics.insert_impulse_joint(parent, child, data)
}

enum SolidClass {
    Neg,
    Pos,
    Split {
        neg_solid: Solid,
        pos_solid: Solid,
        neg_frac: f32,
    },
}

/// Classifies `solid` placed at `place` against `plane`, splitting straddling
/// capsules and cuboids into valid `-` and `+` sub-solids with a small clearance gap.
fn classify_and_split_solid(solid: &Solid, place: Frame, plane: SlicePlane) -> SolidClass {
    const STRADDLE_MARGIN: f32 = 0.015;
    match *solid {
        Solid::Capsule {
            ends: [a, b],
            radius,
        } => {
            let wa = place.point(a);
            let wb = place.point(b);
            let da = plane.signed_distance(wa);
            let db = plane.signed_distance(wb);
            let cap_axis = (wb - wa).normalize_or_zero();
            // Lateral split only applies when the plane runs roughly parallel to
            // the capsule axis (e.g. vertical overhead cleave down the spine/head),
            // never for a transverse cut across a neck or limb!
            let lateral_plane =
                cap_axis.length_squared() < 0.5 || cap_axis.dot(plane.normal).abs() < 0.55;
            if da <= STRADDLE_MARGIN && db <= STRADDLE_MARGIN {
                // Check for lateral split (e.g. vertical overhead chop cleaving straight
                // down the spine/head parallel to the capsule axis).
                let mid_d = 0.5 * (da + db);
                if lateral_plane
                    && radius >= 0.055
                    && mid_d > -radius * 0.78
                    && da.max(db) > -radius * 0.85
                {
                    let local_n = (place.rotation.inverse() * plane.normal).normalize_or_zero();
                    let w_neg = (radius - mid_d).max(0.03);
                    let w_pos = (radius + mid_d).max(0.03);
                    let off_neg = mid_d - 0.5 * w_neg - 0.003;
                    let off_pos = mid_d + 0.5 * w_pos + 0.003;
                    let r_neg = (w_neg * 0.5).clamp(0.035, radius * 0.90);
                    let r_pos = (w_pos * 0.5).clamp(0.035, radius * 0.90);
                    let neg_frac = (w_neg / (w_neg + w_pos)).clamp(0.2, 0.8);
                    return SolidClass::Split {
                        neg_solid: Solid::Capsule {
                            ends: [a + local_n * off_neg, b + local_n * off_neg],
                            radius: r_neg,
                        },
                        pos_solid: Solid::Capsule {
                            ends: [a + local_n * off_pos, b + local_n * off_pos],
                            radius: r_pos,
                        },
                        neg_frac,
                    };
                }
                return SolidClass::Neg;
            }
            if da >= -STRADDLE_MARGIN && db >= -STRADDLE_MARGIN {
                let mid_d = 0.5 * (da + db);
                if lateral_plane
                    && radius >= 0.055
                    && mid_d < radius * 0.78
                    && da.min(db) < radius * 0.85
                {
                    let local_n = (place.rotation.inverse() * plane.normal).normalize_or_zero();
                    let w_neg = (radius - mid_d).max(0.03);
                    let w_pos = (radius + mid_d).max(0.03);
                    let off_neg = mid_d - 0.5 * w_neg - 0.003;
                    let off_pos = mid_d + 0.5 * w_pos + 0.003;
                    let r_neg = (w_neg * 0.5).clamp(0.035, radius * 0.90);
                    let r_pos = (w_pos * 0.5).clamp(0.035, radius * 0.90);
                    let neg_frac = (w_neg / (w_neg + w_pos)).clamp(0.2, 0.8);
                    return SolidClass::Split {
                        neg_solid: Solid::Capsule {
                            ends: [a + local_n * off_neg, b + local_n * off_neg],
                            radius: r_neg,
                        },
                        pos_solid: Solid::Capsule {
                            ends: [a + local_n * off_pos, b + local_n * off_pos],
                            radius: r_pos,
                        },
                        neg_frac,
                    };
                }
                return SolidClass::Pos;
            }
            let raw_t = (da / (da - db)).clamp(0.0, 1.0);
            if raw_t < 0.12 {
                return if da < 0.0 {
                    SolidClass::Pos
                } else {
                    SolidClass::Neg
                };
            }
            if raw_t > 0.88 {
                return if da < 0.0 {
                    SolidClass::Neg
                } else {
                    SolidClass::Pos
                };
            }
            let c = a.lerp(b, raw_t);
            let (neg_end, pos_end, neg_frac) = if da < 0.0 {
                (a, b, raw_t)
            } else {
                (b, a, 1.0 - raw_t)
            };
            let tuck = |far: Vec3, cut: Vec3| -> [Vec3; 2] {
                let seg = cut - far;
                let len = seg.length();
                if len < 1.0e-4 {
                    return [far, far];
                }
                let back = (radius * 0.30).min(len * 0.35);
                [far, cut - (seg / len) * back]
            };
            let r_sub = (radius * 0.96).max(0.035);
            SolidClass::Split {
                neg_solid: Solid::Capsule {
                    ends: tuck(neg_end, c),
                    radius: r_sub,
                },
                pos_solid: Solid::Capsule {
                    ends: tuck(pos_end, c),
                    radius: r_sub,
                },
                neg_frac,
            }
        }
        Solid::Cuboid { centre, turn, half } => {
            let mut d_min = f32::MAX;
            let mut d_max = f32::MIN;
            for corner in 0..8 {
                let s = |bit: i32| if corner & bit == 0 { -1.0 } else { 1.0 };
                let p = place.point(centre + turn * (Vec3::new(s(1), s(2), s(4)) * half));
                let d = plane.signed_distance(p);
                d_min = d_min.min(d);
                d_max = d_max.max(d);
            }
            if d_max <= STRADDLE_MARGIN {
                return SolidClass::Neg;
            }
            if d_min >= -STRADDLE_MARGIN {
                return SolidClass::Pos;
            }
            // Split cuboid along the local axis most aligned with the slice normal.
            let box_rot = place.rotation * turn;
            let local_n = box_rot.inverse() * plane.normal;
            let abs_n = local_n.abs();
            let axis_idx = if abs_n.x >= abs_n.y && abs_n.x >= abs_n.z {
                0
            } else if abs_n.y >= abs_n.z {
                1
            } else {
                2
            };
            let mut axis_vec = Vec3::ZERO;
            axis_vec[axis_idx] = if local_n[axis_idx] >= 0.0 { 1.0 } else { -1.0 };
            let h = half[axis_idx];
            if h < 0.02 {
                return if (d_min + d_max) * 0.5 < 0.0 {
                    SolidClass::Neg
                } else {
                    SolidClass::Pos
                };
            }
            // Signed coordinate of plane along `axis_vec` relative to cuboid centre.
            let center_d = plane.signed_distance(place.point(centre));
            let denom = local_n[axis_idx].abs().max(0.25);
            let cut_coord = (-center_d / denom).clamp(-h, h);
            let neg_frac = ((cut_coord + h) / (2.0 * h)).clamp(0.0, 1.0);
            if neg_frac < 0.15 {
                return SolidClass::Pos;
            }
            if neg_frac > 0.85 {
                return SolidClass::Neg;
            }
            let gap = 0.005f32.min(h * 0.1);
            let neg_len = (cut_coord + h - gap).max(0.015);
            let pos_len = (h - cut_coord - gap).max(0.015);
            let mut neg_half = half;
            let mut pos_half = half;
            neg_half[axis_idx] = neg_len * 0.5;
            pos_half[axis_idx] = pos_len * 0.5;
            let neg_off = -h + neg_len * 0.5;
            let pos_off = h - pos_len * 0.5;
            SolidClass::Split {
                neg_solid: Solid::Cuboid {
                    centre: centre + turn * (axis_vec * neg_off),
                    turn,
                    half: neg_half,
                },
                pos_solid: Solid::Cuboid {
                    centre: centre + turn * (axis_vec * pos_off),
                    turn,
                    half: pos_half,
                },
                neg_frac,
            }
        }
    }
}
