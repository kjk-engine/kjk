//! The XPBD solver: small substeps of game time, one pass over the
//! constraints in each (Macklin and others, "Small Steps in Physics
//! Simulation", 2019).

use std::sync::Arc;

use glam::{Quat, Vec3, Vec4};
use ragdoll::closest_on_segment;

use crate::air::{Air, Gusts, Puff};
use crate::body::{
    Capsule, Collision, INSIDE_MARGIN, Resting, SMALLEST, Touched, axis_share, closest_between,
    contacts, respond,
};
use crate::trace::{self, Push, Record, Touch};
use crate::{Body, Frame, Place, Rig, Skeleton};

/// How the solver steps. The defaults are the ones the plan starts from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// Substeps per second of game time. A frame of 1/60 s takes 4 of the
    /// default 240, and a frame of 1/30 s takes 8. The cloth takes a half or
    /// a quarter of them while its body moves slowly (`Cloth::paced`).
    pub rate: f32,
    /// The most substeps in one frame. A longer frame loses the rest of its
    /// time.
    pub most: u32,
    /// Gravity in the world (metres per second squared, +Z up).
    pub gravity: Vec3,
    /// An anchor that moves farther than this in one frame (metres) has
    /// teleported. Every point then goes back to its target pose.
    pub teleport: f32,
    /// The most that the anchor's movement through the world can move a
    /// point in one substep (metres).
    pub anchor_travel: f32,
    /// The most that the anchor's turn in the world can turn a point in one
    /// substep (radians).
    pub anchor_turn: f32,
    /// How much longer than its rest path a tether may grow, as a share of
    /// that path.
    pub tether_slack: f32,
    /// How far a free point may move in one substep (metres). This stops a
    /// point from passing through a thin capsule in a fast move.
    pub max_step: f32,
    /// Whether the points are hair. Its strands are threads and not cloth, so
    /// air drags them along without the lift that makes a flag flutter, and
    /// they meet the slow swells of the wind (`Air::breeze`). They keep off
    /// the head and the trunk as they are drawn (`Body::relieve`) and not off
    /// those capsules. The pull toward the rest shape grows with the distance
    /// from it, so a lock slows down before it reaches its limit.
    pub hair: bool,
    /// Whether each step records what each substep did, in `Solver::trace`
    /// (`trace`). It is a debugging aid.
    pub trace: bool,
}

/// What a debugging overlay draws: the points, their targets and the
/// capsules, in the anchor's space, and the anchor's place in the world.
#[derive(Debug, Clone)]
pub struct View {
    pub anchor: Frame,
    pub positions: Vec<Vec3>,
    pub targets: Vec<Vec3>,
    pub parents: Vec<Option<usize>>,
    /// Each capsule's ends and radius, and whether it is a leg's.
    pub capsules: Vec<([Vec3; 2], f32, bool)>,
    pub links: Vec<(usize, usize)>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            rate: 240.0,
            most: 32,
            gravity: Vec3::new(0.0, 0.0, -9.81),
            teleport: 5.0,
            anchor_travel: 0.05,
            anchor_turn: 15f32.to_radians(),
            tether_slack: 0.02,
            max_step: 0.08,
            hair: false,
            trace: false,
        }
    }
}

/// What one frame's step gives back.
#[derive(Debug, Clone, Copy)]
pub struct Step<'a> {
    /// Each loose bone's new local turn, by its skeleton node. A bone keeps
    /// its translation.
    pub turns: &'a [(usize, Quat)],
    pub substeps: u32,
    /// Whether the points went back to their target pose. This happens on
    /// the first frame and after a teleport. It also happens after time ran
    /// backwards, after a frame of more than a second, and when a point was
    /// no longer a finite number.
    pub reset: bool,
}

/// A distance kept between two points.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Distance {
    pub(crate) a: usize,
    pub(crate) b: usize,
    pub(crate) rest: f32,
    /// Metres per newton.
    compliance: f32,
}

/// A free point kept away from a bone of another tree of its garment: the
/// segment between the points `ends`. Without it, two chains of a robe can
/// pass through each other, and the skin between them folds through
/// itself. A robe that turns upside down would gather its hem into a point
/// above the body, where a real skirt keeps its hem a ring around it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Apart {
    pub(crate) point: usize,
    pub(crate) ends: [usize; 2],
    /// The least distance kept (metres): `APART` of the rest distance.
    pub(crate) least: f32,
}

/// The share of its rest distance from another tree's bone that a point
/// keeps at least. Two chains of a robe may close up to half their rest
/// gap, and no more.
const APART: f32 = 0.5;
/// A point keeps away from the bones of another tree that are at most this
/// many times as far at rest as that tree's nearest bone. These are the
/// bones beside it, not those far above or below.
const APART_NEAR: f32 = 1.5;

/// One point, worked out against the skeleton.
#[derive(Debug, Clone, Copy)]
struct Resolved {
    parent: Option<usize>,
    /// The node whose joint the point is. A tip has none.
    node: Option<usize>,
    /// The node a root hangs on.
    attach: Option<usize>,
    /// Where the point sits in its parent bone's frame at rest.
    offset: Vec3,
    weight: f32,
    max_distance: f32,
    stretch: f32,
    drive: Option<f32>,
    damping: f32,
    inertia: f32,
    aero: f32,
    thickness: f32,
    hang: f32,
}

/// The frame before, in its own anchor space.
#[derive(Debug, Clone)]
pub(crate) struct Before {
    pub(crate) anchor: Frame,
    pub(crate) targets: Vec<Vec3>,
    pub(crate) capsules: Vec<Capsule>,
}

impl Before {
    /// Moved `share` of the way to the frame with `anchor`, `targets` and
    /// `capsules`, so that it holds the body where the last substep ended.
    /// `false`, with nothing moved, when the lists do not match.
    pub(crate) fn part(
        &mut self,
        (anchor, targets, capsules): (Frame, &[Vec3], &[Capsule]),
        share: f32,
    ) -> bool {
        if self.capsules.len() != capsules.len() || self.targets.len() != targets.len() {
            return false;
        }
        self.anchor = blend(self.anchor, anchor, share);
        for (was, now) in self.targets.iter_mut().zip(targets) {
            *was = was.lerp(*now, share);
        }
        for (was, now) in self.capsules.iter_mut().zip(capsules) {
            *was = was.lerp(now, share);
        }
        true
    }
}

/// The substeps of a frame `seconds` long at `rate` a second, at most
/// `most`: how many, their length, and the time they span (with `carried`)
/// when that is not exactly the frame.
///
/// Every substep keeps the same length. A resting
/// cloth's sag, and a point's sag against one pass of a stiff pull, follow
/// the substep's length. A frame of five shorter substeps among frames of
/// four therefore jolted them. The time left over is `carried` to the next
/// frame. When the substeps reach `most`, the frame's time is shared evenly.
pub(crate) fn schedule(
    carried: &mut f32,
    seconds: f32,
    rate: f32,
    most: u32,
) -> (u32, f32, Option<f32>) {
    let h = 1.0 / rate;
    let due = *carried + seconds;
    let substeps = ((due / h + SUBSTEP_SLACK).floor() as u32).min(most);
    match substeps == most {
        true => {
            *carried = 0.0;
            (substeps, h, None)
        }
        false => {
            *carried = (due - substeps as f32 * h).max(0.0);
            (substeps, h, Some(due))
        }
    }
}

/// What every body that wears one model shares: its points, its
/// constraints and what each point meets, made once by `Solver::new`.
#[derive(Debug)]
struct Shape {
    points: Vec<Resolved>,
    parents: Vec<Option<usize>>,
    anchor: usize,
    body: Option<Body>,
    children: Vec<Vec<usize>>,
    lengths: Vec<Distance>,
    bends: Vec<Distance>,
    /// Pairs of children of one point, kept at their rest distance so that
    /// one turn of the parent bone can aim at all of them.
    siblings: Vec<Distance>,
    links: Vec<Distance>,
    apart: Vec<Apart>,
    /// The pinned point each point is tethered to, with the tether's length.
    tethers: Vec<Distance>,
    collision: Option<Collision>,
    /// How far each point keeps outside each of the body's reliefs (metres).
    /// It is the point's thickness, or less for a point that starts closer.
    keeps: Vec<Vec<f32>>,
    /// Each point's way out of its garment at rest, in the frame of the
    /// node its tree hangs on: level and away from that node.
    outward_rest: Vec<(usize, Vec3)>,
    /// Straight up in the frame of the node each point's tree hangs on, at
    /// rest.
    rest_up: Vec<Vec3>,
}

/// The state of one body's loose points. A clone shares the model's
/// `Shape` and copies only the state.
#[derive(Debug, Clone)]
pub struct Solver {
    settings: Settings,
    shape: Arc<Shape>,
    /// Each point's way out of its garment in the anchor's space this
    /// frame.
    outward: Vec<Vec3>,
    /// Each point's way around the body, level and square to its way out,
    /// in the anchor's space this frame. With the point's chain, it gives
    /// the face of the cloth that the air meets.
    around: Vec<Vec3>,
    /// Each point's speed through the air in the last substep (metres
    /// per second), before the air's drag.
    airflow: Vec<f32>,
    positions: Vec<Vec3>,
    previous: Vec<Vec3>,
    targets: Vec<Vec3>,
    targets_now: Vec<Vec3>,
    /// Each point where the animated skeleton puts it, before the hang.
    posed: Vec<Vec3>,
    capsules: Vec<Capsule>,
    capsules_now: Vec<Capsule>,
    capsules_was: Vec<Capsule>,
    /// The body's reliefs in the anchor's space: this frame, at the last
    /// substep's end, and in this substep and the one before it.
    reliefs: Vec<Frame>,
    reliefs_before: Vec<Frame>,
    reliefs_now: Vec<Frame>,
    reliefs_was: Vec<Frame>,
    /// Which points of hair the reliefs moved in this substep.
    pushed: Vec<bool>,
    /// The air that each point of hair meets this frame.
    breezes: Vec<Vec3>,
    /// The length of the last substep (seconds). A point's speed is its
    /// move over that substep, which may be longer or shorter than the next
    /// one.
    h_was: f32,
    /// With fixed substeps (`schedule`), the time from the last substep's
    /// end to the last frame's end. `before` then holds the body at the last
    /// substep's end, and the next frame's substeps start there.
    carried: f32,
    /// Each point's place before the contacts of the substep pushed it.
    uncollided: Vec<Vec3>,
    touched: Vec<Option<Touched>>,
    frames: Vec<Frame>,
    turns: Vec<(usize, Quat)>,
    before: Option<Before>,
    record: Record,
    trace: Vec<String>,
    anchor_world: Frame,
    air: Air,
}

/// Each node's frame in model space, from each node's frame in its parent's.
pub(crate) fn walk(parents: &[Option<usize>], locals: &[Frame], frames: &mut Vec<Frame>) {
    frames.clear();
    for (node, &local) in locals.iter().enumerate() {
        let frame = match parents[node] {
            Some(parent) => frames[parent].then(local),
            None => local,
        };
        frames.push(frame);
    }
}

fn finite(values: &[f32]) -> bool {
    values
        .iter()
        .all(|value| value.is_finite() && *value >= 0.0)
}

impl Solver {
    /// A solver for `rig` on `skeleton`, colliding with `body` when given.
    /// It fails when a node comes before its parent, when a point names a
    /// node the skeleton lacks or comes before the point it hangs from, or
    /// when a value is not a finite number in its range.
    pub fn new(
        rig: &Rig,
        skeleton: &Skeleton,
        body: Option<Body>,
        settings: Settings,
    ) -> Result<Solver, String> {
        let nodes = skeleton.parents.len();
        if skeleton.rest.len() != nodes || skeleton.anchor >= nodes {
            return Err("the skeleton's lists do not match".into());
        }
        if (0..nodes).any(|node| skeleton.parents[node].is_some_and(|parent| parent >= node)) {
            return Err("a node comes before its parent".into());
        }
        let mut rest = Vec::new();
        walk(&skeleton.parents, &skeleton.rest, &mut rest);
        let mut point_of = vec![None; nodes];
        let mut points: Vec<Resolved> = Vec::with_capacity(rig.points.len());
        let mut at: Vec<Vec3> = Vec::with_capacity(rig.points.len());
        for (index, point) in rig.points.iter().enumerate() {
            let values = [
                point.freedom,
                point.max_distance,
                point.stretch,
                point.bend,
                point.drive.unwrap_or(0.0),
                point.damping,
                point.inertia,
                point.aero,
                point.thickness,
                point.hang,
            ];
            if !finite(&values) || point.freedom > 1.0 || point.inertia > 1.0 || point.hang > 1.0 {
                return Err(format!("point {index} has a value out of its range"));
            }
            let (parent, node, attach, offset, place) = match point.place {
                Place::Joint(node) => {
                    if node >= nodes || point_of[node].is_some() {
                        return Err(format!(
                            "point {index} names node {node} twice or not at all"
                        ));
                    }
                    point_of[node] = Some(index);
                    let above = skeleton.parents[node];
                    let parent = above.and_then(|above| point_of[above]);
                    let attach = if parent.is_some() { None } else { above };
                    (
                        parent,
                        Some(node),
                        attach,
                        skeleton.rest[node].translation,
                        rest[node].translation,
                    )
                }
                Place::Tip {
                    point: bone,
                    offset,
                } => {
                    let Some(node) = points.get(bone).and_then(|p| p.node) else {
                        return Err(format!("point {index} is a tip after no earlier joint"));
                    };
                    if !offset.is_finite() {
                        return Err(format!("point {index} has an offset that is not finite"));
                    }
                    (Some(bone), None, None, offset, rest[node].point(offset))
                }
            };
            points.push(Resolved {
                parent,
                node,
                attach,
                offset,
                weight: if parent.is_some() { point.freedom } else { 0.0 },
                max_distance: point.max_distance,
                stretch: point.stretch,
                drive: point.drive,
                damping: point.damping,
                inertia: point.inertia,
                aero: point.aero,
                thickness: point.thickness,
                hang: point.hang,
            });
            at.push(place);
        }
        let count = points.len();
        let mut children = vec![Vec::new(); count];
        let mut lengths = Vec::new();
        let mut bends = Vec::new();
        let mut tethers = Vec::new();
        let mut root_of: Vec<usize> = Vec::with_capacity(count);
        let mut path = vec![0.0f32; count];
        for (index, point) in points.iter().enumerate() {
            let Some(parent) = point.parent else {
                root_of.push(index);
                continue;
            };
            children[parent].push(index);
            root_of.push(root_of[parent]);
            path[index] = path[parent] + point.offset.length();
            lengths.push(Distance {
                a: parent,
                b: index,
                rest: point.offset.length(),
                compliance: point.stretch,
            });
            if let Some(grandparent) = points[parent].parent {
                bends.push(Distance {
                    a: grandparent,
                    b: index,
                    rest: at[index].distance(at[grandparent]),
                    compliance: rig.points[index].bend,
                });
            }
            tethers.push(Distance {
                a: root_of[index],
                b: index,
                rest: path[index] * (1.0 + settings.tether_slack),
                compliance: 0.0,
            });
        }
        let mut siblings = Vec::new();
        for kids in &children {
            for pair in kids.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                siblings.push(Distance {
                    a,
                    b,
                    rest: at[a].distance(at[b]),
                    compliance: points[a].stretch.min(points[b].stretch),
                });
            }
        }
        let mut links = Vec::new();
        for link in &rig.links {
            if link.a == link.b || link.a >= count || link.b >= count || !finite(&[link.compliance])
            {
                return Err(format!(
                    "the link from {} to {} is not sound",
                    link.a, link.b
                ));
            }
            links.push(Distance {
                a: link.a,
                b: link.b,
                rest: at[link.a].distance(at[link.b]),
                compliance: link.compliance,
            });
        }
        let apart = apart(&points, &links, &root_of, &at);
        let collision = body.as_ref().map(|body| {
            let mut posed = Vec::new();
            body.pose(|node| rest[node], &mut posed);
            let resting: Vec<Resting> = rig
                .points
                .iter()
                .enumerate()
                .map(|(index, point)| Resting {
                    thickness: point.thickness,
                    at: at[index],
                    parent_at: points[index].parent.map(|parent| at[parent]),
                    pinned: points[index].weight == 0.0,
                    cape: false,
                })
                .collect();
            let mut collision = contacts(&resting, body, &posed);
            if settings.hair && !body.reliefs.is_empty() {
                // The arms' capsules are thicker than the arms, and a
                // ponytail that met one was thrown off with a jolt.
                for list in (collision.contacts.iter_mut()).chain(&mut collision.segments) {
                    list.clear();
                }
                collision.backstops.fill(None);
            }
            collision
        });
        let keeps = (rig.points.iter().zip(&at).enumerate())
            .map(|(index, (point, &at))| {
                let reliefs = body.iter().flat_map(|body| &body.reliefs);
                let held_by = points[root_of[index]].attach.unwrap_or(skeleton.anchor);
                reliefs
                    .map(|relief| {
                        // The trunk turns under the head, so the rest pose
                        // does not say how near a ponytail may come to it.
                        if relief.node != held_by {
                            return point.thickness * RELIEF_FLAT;
                        }
                        let place = rest[relief.node].then(relief.place);
                        let resting = relief.beside(place.inverse().point(at));
                        let start = resting.map_or(f32::MAX, |(out, _)| out - RELIEF_MARGIN);
                        point.thickness.min(start)
                    })
                    .collect()
            })
            .collect();
        let outward_rest = (0..count)
            .map(|index| {
                let node = points[root_of[index]].attach.unwrap_or(skeleton.anchor);
                let level = (at[index] - rest[node].translation).with_z(0.0);
                let way = if level.length() >= LEAST_LEVEL {
                    rest[node].rotation.inverse() * level.normalize()
                } else {
                    Vec3::ZERO
                };
                (node, way)
            })
            .collect();
        let rest_up = (0..count)
            .map(|index| {
                let node = points[root_of[index]].attach.unwrap_or(skeleton.anchor);
                rest[node].rotation.inverse() * Vec3::Z
            })
            .collect();
        let shape = Shape {
            points,
            parents: skeleton.parents.clone(),
            anchor: skeleton.anchor,
            body,
            children,
            lengths,
            bends,
            siblings,
            links,
            apart,
            tethers,
            collision,
            keeps,
            outward_rest,
            rest_up,
        };
        Ok(Solver {
            settings,
            shape: Arc::new(shape),
            outward: vec![Vec3::ZERO; count],
            around: vec![Vec3::ZERO; count],
            airflow: vec![0.0; count],
            positions: vec![Vec3::ZERO; count],
            previous: vec![Vec3::ZERO; count],
            targets: vec![Vec3::ZERO; count],
            targets_now: vec![Vec3::ZERO; count],
            posed: Vec::with_capacity(count),
            capsules: Vec::new(),
            capsules_now: Vec::new(),
            capsules_was: Vec::new(),
            reliefs: Vec::new(),
            reliefs_before: Vec::new(),
            reliefs_now: Vec::new(),
            reliefs_was: Vec::new(),
            pushed: Vec::new(),
            breezes: Vec::new(),
            h_was: 1.0 / settings.rate,
            carried: 0.0,
            uncollided: Vec::with_capacity(count),
            touched: vec![None; count],
            frames: Vec::with_capacity(nodes),
            turns: Vec::with_capacity(count),
            before: None,
            record: Record::default(),
            trace: Vec::new(),
            anchor_world: Frame::IDENTITY,
            air: Air::default(),
        })
    }

    /// One JSON line for each substep of the last step, when the settings
    /// ask for a trace (`Settings::trace`). Each step starts the list
    /// again.
    pub fn trace(&self) -> &[String] {
        &self.trace
    }

    /// Each point's speed through the air in the last substep (metres per
    /// second).
    pub fn airflow(&self) -> &[f32] {
        &self.airflow
    }

    /// Each point's chain, numbered by its root in the order of the points,
    /// and the skeleton node whose joint the point is, if any. A chain is
    /// one pinned root and every point that hangs from it.
    pub fn chains(&self) -> Vec<(usize, Option<usize>)> {
        let mut root_of: Vec<usize> = Vec::with_capacity(self.shape.points.len());
        let mut number = Vec::new();
        for (index, point) in self.shape.points.iter().enumerate() {
            let root = point.parent.map_or(index, |parent| root_of[parent]);
            root_of.push(root);
            if root == index {
                number.push(index);
            }
        }
        (root_of.iter().zip(&self.shape.points))
            .map(|(root, point)| (number.binary_search(root).unwrap_or(0), point.node))
            .collect()
    }

    /// Each link between neighbouring chains: its two points, its rest
    /// length and its length now (metres).
    pub fn links(&self) -> impl Iterator<Item = (usize, usize, f32, f32)> + '_ {
        (self.shape.links.iter()).map(|link| {
            let now = self.positions[link.a].distance(self.positions[link.b]);
            (link.a, link.b, link.rest, now)
        })
    }

    pub fn len(&self) -> usize {
        self.shape.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shape.points.is_empty()
    }

    /// Forgets the points' motion. The next step puts them at their target
    /// pose.
    pub fn reset(&mut self) {
        self.before = None;
    }

    /// The body stepped up a stair by `metres` (along the world's Z) since
    /// the last step. The game lifts a body onto a stair within one frame,
    /// so the next step carries the points through that rise with the body
    /// instead of feeling it as a kick. The game steps a body down stairs
    /// by falling, which needs no carry.
    pub fn rise(&mut self, metres: f32) {
        if let Some(before) = &mut self.before {
            before.anchor.translation.z += metres;
        }
    }

    /// The longest frame a step solves (seconds). A longer frame's time
    /// past it is dropped.
    pub fn longest(&self) -> f32 {
        self.settings.most.max(1) as f32 / self.settings.rate
    }

    pub fn rate(&self) -> f32 {
        self.settings.rate
    }

    pub fn set_rate(&mut self, rate: f32) {
        self.settings.rate = rate;
    }

    /// The wind blowing through the world for the next steps (metres per
    /// second, +Z up). The air drag meets this air instead of still air.
    pub fn set_wind(&mut self, wind: Vec3) {
        self.air.set_wind(wind);
    }

    /// The puffs of air near the body for the next steps, on top of the
    /// wind.
    pub fn set_puffs(&mut self, puffs: &[Puff]) {
        self.air.set_puffs(puffs);
    }

    /// Where the body's gusts are at the start of the next step.
    pub fn set_gusts(&mut self, gusts: Gusts) {
        self.air.set_gusts(gusts);
    }

    /// Steps the points by `seconds` of game time. `model` is the model's
    /// place in the world, and `locals` is each skeleton node's animated
    /// frame in its parent's frame. The floor is a height in the world.
    pub fn step(
        &mut self,
        seconds: f32,
        model: Frame,
        locals: &[Frame],
        floor: Option<f32>,
    ) -> Step<'_> {
        assert_eq!(
            locals.len(),
            self.shape.parents.len(),
            "a step has one frame for each node of the skeleton"
        );
        let mut frames = std::mem::take(&mut self.frames);
        walk(&self.shape.parents, locals, &mut frames);
        let anchor = model.then(frames[self.shape.anchor]);
        self.anchor_world = anchor;
        self.trace.clear();
        let to_anchor = frames[self.shape.anchor].inverse();
        let down = (anchor.rotation.inverse() * self.settings.gravity).normalize_or_zero();
        self.target_pose(&frames, to_anchor, down);
        for (index, &(node, way)) in self.shape.outward_rest.iter().enumerate() {
            let turn = to_anchor.rotation * frames[node].rotation;
            self.outward[index] = turn * way;
            let up = turn * self.shape.rest_up[index];
            self.around[index] = up.cross(self.outward[index]).normalize_or_zero();
        }
        let mut capsules = std::mem::take(&mut self.capsules);
        if let Some(body) = &self.shape.body {
            body.pose(|node| to_anchor.then(frames[node]), &mut capsules);
            self.reliefs.clear();
            (self.reliefs).extend(
                (body.reliefs.iter())
                    .map(|relief| to_anchor.then(frames[relief.node]).then(relief.place)),
            );
        }
        let (substeps, reset) = self.advance(seconds, anchor, &capsules, floor);
        self.capsules = capsules;
        self.aim(&frames, to_anchor, locals);
        self.frames = frames;
        Step {
            turns: &self.turns,
            substeps,
            reset,
        }
    }

    /// The substeps that `seconds` brings due, and whether the points went
    /// back to their targets instead.
    fn advance(
        &mut self,
        seconds: f32,
        anchor: Frame,
        capsules: &[Capsule],
        floor: Option<f32>,
    ) -> (u32, bool) {
        let jumped = self.before.as_ref().is_none_or(|before| {
            before.anchor.translation.distance(anchor.translation) > self.settings.teleport
        });
        let bad_time = !seconds.is_finite() || !(0.0..=1.0).contains(&seconds);
        if jumped || bad_time {
            self.start_over(anchor, capsules);
            return (0, true);
        }
        if seconds == 0.0 {
            return (0, false);
        }
        let most = self.settings.most.max(1);
        if self.settings.hair {
            self.breezes.clear();
            (self.breezes)
                .extend((self.positions.iter()).map(|&at| self.air.breeze(anchor.point(at))));
        }
        let (substeps, h, span) = schedule(&mut self.carried, seconds, self.settings.rate, most);
        let share = |k: u32| match span {
            Some(due) => (k as f32 * h / due).min(1.0),
            None => k as f32 / substeps as f32,
        };
        let before = self
            .before
            .take()
            .expect("a step after the first has the frame before");
        for k in 0..substeps {
            let last = k + 1 == substeps;
            self.substep(
                &before,
                (anchor, capsules, floor),
                (share(k), share(k + 1), last),
                h,
            );
        }
        let finite = self
            .positions
            .iter()
            .chain(&self.previous)
            .all(|p| p.is_finite());
        self.before = Some(before);
        if !finite {
            self.start_over(anchor, capsules);
            return (substeps, true);
        }
        match span {
            Some(_) => self.remember_part(anchor, capsules, share(substeps)),
            None => self.remember(anchor, capsules),
        }
        (substeps, false)
    }

    /// Every point at its target, at rest.
    fn start_over(&mut self, anchor: Frame, capsules: &[Capsule]) {
        self.positions.clone_from(&self.targets);
        self.previous.clone_from(&self.targets);
        self.capsules_now.clear();
        self.capsules_now.extend_from_slice(capsules);
        self.reliefs_now.clone_from(&self.reliefs);
        self.h_was = 1.0 / self.settings.rate;
        self.carried = 0.0;
        self.remember(anchor, capsules);
    }

    fn remember(&mut self, anchor: Frame, capsules: &[Capsule]) {
        let before = self.before.get_or_insert_with(|| Before {
            anchor,
            targets: Vec::new(),
            capsules: Vec::new(),
        });
        before.anchor = anchor;
        before.targets.clone_from(&self.targets);
        before.capsules.clear();
        before.capsules.extend_from_slice(capsules);
        self.reliefs_before.clone_from(&self.reliefs);
    }

    /// The body `share` of the way from the frame before to this frame,
    /// kept as the frame before, where the last substep ended.
    fn remember_part(&mut self, anchor: Frame, capsules: &[Capsule], share: f32) {
        let parted = (self.before.as_mut())
            .is_some_and(|before| before.part((anchor, &self.targets, capsules), share));
        if !parted {
            self.remember(anchor, capsules);
            return;
        }
        for (was, &now) in self.reliefs_before.iter_mut().zip(&self.reliefs) {
            *was = blend(*was, now, share);
        }
    }

    /// Each point where the animated skeleton puts it, in anchor space,
    /// then each free point's bone turned by its share of the way toward
    /// `down`, from the top of each tree.
    fn target_pose(&mut self, frames: &[Frame], to_anchor: Frame, down: Vec3) {
        self.posed.clear();
        for point in &self.shape.points {
            self.posed.push(match (point.node, point.parent) {
                (Some(node), _) => to_anchor.then(frames[node]).translation,
                (None, Some(bone)) => {
                    let node = self.shape.points[bone]
                        .node
                        .expect("a tip hangs after a joint");
                    to_anchor.then(frames[node]).point(point.offset)
                }
                (None, None) => unreachable!("a point is a joint or a tip"),
            });
        }
        for (index, point) in self.shape.points.iter().enumerate() {
            self.targets[index] = match point.parent.filter(|_| point.weight > 0.0) {
                Some(parent) => {
                    let bone = self.posed[index] - self.posed[parent];
                    self.targets[parent] + hung(bone, down, point.hang)
                }
                None => self.posed[index],
            };
        }
    }

    /// One substep, from share `from` to share `to` of the way from the
    /// frame before to this one. The frame's `last` substep also keeps the
    /// trees of each garment apart (`Apart`). Two chains cannot pass through
    /// each other in one frame, and in every substep the test doubled the
    /// solver's time on a robe of 10 chains.
    fn substep(
        &mut self,
        before: &Before,
        (anchor, capsules, floor): (Frame, &[Capsule], Option<f32>),
        (from, to, last): (f32, f32, bool),
        h: f32,
    ) {
        let anchor_from = blend(before.anchor, anchor, from);
        let anchor_to = blend(before.anchor, anchor, to);
        let delta = anchor_to.inverse().then(anchor_from);
        let felt = self.limited(delta);
        let tracing = self.settings.trace;
        if tracing {
            self.record.start(self.shape.points.len());
            self.record.from.extend_from_slice(&self.capsules_now);
        }
        // A pinned point is carried too, though its target then replaces
        // it. Its move in the substep is then measured as a free point's
        // move is. A child's chain then does not read the body's own
        // movement as a turn of the bone.
        for index in 0..self.shape.points.len() {
            let inertia = self.shape.points[index].inertia;
            if inertia == 0.0 {
                continue;
            }
            for p in [&mut self.positions[index], &mut self.previous[index]] {
                *p += (felt.point(*p) - *p) * inertia;
            }
        }
        for (index, target) in self.targets_now.iter_mut().enumerate() {
            *target = before.targets[index].lerp(self.targets[index], to);
        }
        std::mem::swap(&mut self.capsules_was, &mut self.capsules_now);
        self.capsules_now.clear();
        if before.capsules.len() == capsules.len() {
            self.capsules_now.extend(
                before
                    .capsules
                    .iter()
                    .zip(capsules)
                    .map(|(a, b)| a.lerp(b, to)),
            );
        }
        std::mem::swap(&mut self.reliefs_was, &mut self.reliefs_now);
        self.reliefs_now.clear();
        (self.reliefs_now).extend(
            (self.reliefs_before.iter().zip(&self.reliefs)).map(|(&a, &b)| blend(a, b, to)),
        );
        let gravity = anchor_to.rotation.inverse() * self.settings.gravity;
        self.air.tick(h);
        let to_anchor = anchor_to.rotation.inverse();
        for index in 0..self.shape.points.len() {
            let start = self.positions[index];
            if self.shape.points[index].weight == 0.0 {
                self.previous[index] = start;
                self.positions[index] = self.targets_now[index];
                continue;
            }
            let keep = (-self.shape.points[index].damping * h).exp();
            let mut velocity = (start - self.previous[index]) / self.h_was * keep + gravity * h;
            let felt_move = (felt.point(start) - start) * self.shape.points[index].inertia;
            let point = self.shape.points[index];
            let wind = match (self.settings.hair, point.aero > 0.0) {
                (true, _) => self.breezes[index],
                (false, true) => self.air.at(anchor_to.point(start)),
                (false, false) => self.air.wind(),
            };
            let air = (delta.point(start) - start - felt_move) / h + to_anchor * wind;
            self.airflow[index] = air.distance(velocity);
            let chain = match point.parent {
                Some(parent) => start - self.previous[parent],
                None => Vec3::ZERO,
            };
            let face = chain.cross(self.around[index]).try_normalize();
            if self.settings.hair {
                velocity = dragged(velocity, air, chain, point.aero, h);
            } else if point.aero > 0.0 {
                velocity = match face {
                    Some(face) => {
                        aerodynamic(velocity, air, face, (point.aero, AERO_ALONG, 1.0), h)
                    }
                    None => {
                        let against = air - velocity;
                        velocity + against * (1.0 - (-point.aero * against.length() * h).exp())
                    }
                };
            }
            if tracing {
                self.record.speed[index] = velocity.length();
            }
            self.previous[index] = start;
            self.positions[index] = start + velocity * h;
        }
        self.constrain(h);
        if last {
            for index in 0..self.shape.apart.len() {
                keep_apart(
                    &mut self.positions,
                    &self.shape.points,
                    &self.targets_now,
                    self.shape.apart[index],
                );
            }
        }
        self.limit(anchor_to, floor, (delta, felt));
        self.h_was = h;
        if tracing {
            let bones: Vec<Option<(usize, f32)>> = (self.shape.points.iter())
                .map(|p| p.parent.map(|parent| (parent, p.offset.length())))
                .collect();
            let points = trace::Points {
                positions: &self.positions,
                previous: &self.previous,
                targets: &self.targets_now,
                bones: &bones,
            };
            let line = trace::line(
                &self.record,
                (from, to),
                (delta, felt),
                &points,
                &self.capsules_now,
            );
            self.trace.push(line);
        }
    }

    pub fn view(&self) -> View {
        let body = self.shape.body.as_ref();
        View {
            anchor: self.anchor_world,
            positions: self.positions.clone(),
            targets: self.targets.clone(),
            parents: self.shape.points.iter().map(|p| p.parent).collect(),
            capsules: self
                .capsules
                .iter()
                .enumerate()
                .filter(|&(i, _)| !body.is_some_and(|b| b.parts[i].cape_only))
                .map(|(i, c)| (c.ends, c.radius, body.is_some_and(|b| b.parts[i].leg)))
                .collect(),
            links: self.shape.links.iter().map(|l| (l.a, l.b)).collect(),
        }
    }

    /// The points, their values and what each meets, for the log.
    pub fn describe(&self) -> String {
        let mut out = String::new();
        let names = |i: usize| {
            self.shape
                .body
                .as_ref()
                .map_or(String::new(), |b| b.parts[i].name.to_string())
        };
        for (i, p) in self.shape.points.iter().enumerate() {
            out += &format!(
                "point {i}: node {:?} parent {:?} weight {:.2} max_distance {:.3} drive {:?} damping {:.2} inertia {:.2} thickness {:.3} rest_len {:.3}\n",
                p.node,
                p.parent,
                p.weight,
                p.max_distance,
                p.drive,
                p.damping,
                p.inertia,
                p.thickness,
                p.offset.length()
            );
            if let Some(c) = &self.shape.collision {
                let list = |l: &Vec<crate::body::Contact>| {
                    l.iter()
                        .map(|k| format!("{}({:.3})", names(k.capsule), k.radius))
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                out += &format!(
                    "   contacts: {}\n   segments: {}\n   backstop: {}\n",
                    list(&c.contacts[i]),
                    list(&c.segments[i]),
                    c.backstops[i].map_or("none".into(), |k| format!(
                        "{}({:.3})",
                        names(k.capsule),
                        k.radius
                    ))
                );
            }
        }
        for l in &self.shape.links {
            out += &format!(
                "link {}-{} rest {:.3} compliance {}\n",
                l.a, l.b, l.rest, l.compliance
            );
        }
        for l in &self.shape.bends {
            out += &format!(
                "bend {}-{} rest {:.3} compliance {}\n",
                l.a, l.b, l.rest, l.compliance
            );
        }
        for l in &self.shape.siblings {
            out += &format!("sibling {}-{} rest {:.3}\n", l.a, l.b, l.rest);
        }
        for a in &self.shape.apart {
            out += &format!(
                "apart {} from {}-{} least {:.3}\n",
                a.point, a.ends[0], a.ends[1], a.least
            );
        }
        out
    }

    /// The anchor's movement in one substep, as the points feel it. It
    /// moves and turns them no more than the settings allow.
    fn limited(&self, delta: Frame) -> Frame {
        limited(delta, &self.settings)
    }

    /// One pass over the constraints that keep the shape. They are the
    /// lengths, the bends, the siblings, the links, the pull toward the
    /// target and the tethers. A link pulls two strands together, as cloth
    /// that barely stretches but folds freely, and pushes them apart only
    /// nearer than `FOLD_LEAST` of its rest length. A link that pushed at
    /// any length held a robe's skirt flared at its rest pose's width,
    /// wider than its hanging target.
    ///
    /// Each substep makes exactly one pass. The constraints keep no
    /// multiplier between passes, so a second pass would stiffen every
    /// compliance without saying so.
    fn constrain(&mut self, h: f32) {
        let scale = 1.0 / (h * h);
        for list in [&self.shape.lengths, &self.shape.siblings, &self.shape.bends] {
            for &distance in list {
                keep_distance(&mut self.positions, &self.shape.points, distance, scale);
            }
        }
        for index in 0..self.shape.links.len() {
            let link = self.shape.links[index];
            let now = self.positions[link.a].distance(self.positions[link.b]);
            let least = Distance {
                rest: link.rest * FOLD_LEAST,
                ..link
            };
            if now < least.rest {
                keep_distance(&mut self.positions, &self.shape.points, least, scale);
            } else if now > link.rest {
                keep_distance(&mut self.positions, &self.shape.points, link, scale);
            }
        }
        for index in 0..self.shape.points.len() {
            if let Some(drive) = self.shape.points[index].drive {
                let target = self.targets_now[index];
                let was = self.positions[index];
                let far = match self.settings.hair {
                    true => {
                        let most = self.shape.points[index].max_distance.max(1e-6);
                        let share = was.distance(target) / most;
                        1.0 + (share / STIFFENS).powi(4)
                    }
                    false => 1.0,
                };
                self.toward(index, target, drive * scale / far);
                if self.settings.trace {
                    self.record.drive[index] += was.distance(self.positions[index]);
                }
            }
        }
        // One pass left a tree 11% longer or shorter in a flip, after the
        // bends and links had pulled on its lengths.
        for &distance in &self.shape.lengths {
            keep_distance(&mut self.positions, &self.shape.points, distance, scale);
        }
        for index in 0..self.shape.tethers.len() {
            self.tether(self.shape.tethers[index]);
        }
    }

    /// The limits come last. First the most a point moves in one substep,
    /// then the hard limits, which the step limit never undoes. They are
    /// the tethers and the maximum distance from the target, so a point
    /// outside either comes back at once. Then the bones against the
    /// capsules, and each point against the backstop, the capsules and the
    /// floor. A point that hangs from a pinned root ends at its bone's
    /// length from the root, so a push from a capsule only turns its bone.
    /// A capsule over the root would otherwise push that point out along
    /// the bone, past its tether. Such a point is pushed out and put back at
    /// its length a few times (`ROOT_PASSES`), so that it ends outside a
    /// capsule next to the root.
    fn limit(&mut self, anchor: Frame, floor: Option<f32>, (delta, felt): (Frame, Frame)) {
        let tracing = self.settings.trace;
        for index in 0..self.shape.points.len() {
            if self.shape.points[index].weight == 0.0 {
                continue;
            }
            let start = self.previous[index];
            let was = self.positions[index];
            self.positions[index] = start + (was - start).clamp_length_max(self.settings.max_step);
            if tracing {
                self.record.max_step[index] = was.distance(self.positions[index]);
            }
        }
        for index in 0..self.shape.tethers.len() {
            self.tether(self.shape.tethers[index]);
        }
        for index in 0..self.shape.points.len() {
            if self.shape.points[index].weight == 0.0 {
                continue;
            }
            let target = self.targets_now[index];
            let was = self.positions[index];
            self.positions[index] =
                target + (was - target).clamp_length_max(self.shape.points[index].max_distance);
            if tracing {
                self.record.max_distance[index] = was.distance(self.positions[index]);
            }
        }
        if tracing {
            self.record.before_bones(&self.positions);
        }
        self.uncollided.clone_from(&self.positions);
        self.touched.fill(None);
        self.segments();
        if tracing {
            self.record.after_bones(&self.positions);
        }
        let floor = floor_plane(floor, anchor);
        for index in 0..self.shape.points.len() {
            if self.shape.points[index].weight == 0.0 {
                continue;
            }
            let mut at = self.positions[index];
            if let Some((up, height)) = floor {
                let above = at.dot(up) - height;
                let margin = self.shape.points[index].thickness.max(FLOOR_MARGIN);
                if above < margin {
                    at += up * (margin - above);
                    self.touched[index] = Some(Touched::floor(up));
                    if tracing {
                        self.record.floor[index] = margin - above;
                    }
                }
            }
            if let Some(collision) = &self.shape.collision {
                let target = self.targets_now[index];
                if let Some(contact) = collision.backstops[index]
                    && let Some(capsule) = self.capsules_now.get(contact.capsule)
                {
                    let was = at;
                    at = backstop(at, target, capsule, contact.radius);
                    if at != was {
                        self.touched[index] = Touched::capsule(contact.capsule, capsule, at);
                    }
                    if tracing {
                        self.record.backstop[index] = was != at;
                    }
                }
                for _ in 0..CONTACT_PASSES {
                    let start = at;
                    for contact in &collision.contacts[index] {
                        if let Some(capsule) = self.capsules_now.get(contact.capsule) {
                            let was = at;
                            let lower = self
                                .shape
                                .body
                                .as_ref()
                                .is_some_and(|b| b.lower_leg(contact.capsule));
                            let along = lower
                                .then(|| {
                                    out_along(at, capsule, contact.radius, self.outward[index])
                                })
                                .flatten()
                                .unwrap_or(at);
                            at = pushed_out(along, target, capsule, contact.radius);
                            if at != was {
                                self.touched[index] =
                                    Touched::capsule(contact.capsule, capsule, at);
                            }
                            if tracing {
                                let touch = touch(
                                    (self.previous[index], was, at),
                                    (contact.capsule, contact.radius),
                                    (self.record.from.get(contact.capsule), capsule),
                                );
                                self.record.touches[index].extend(touch);
                            }
                        }
                    }
                    if at == start {
                        break;
                    }
                }
            }
            if let Some(parent) = self.shape.points[index].parent
                && self.shape.points[parent].weight == 0.0
            {
                let root = self.positions[parent];
                let length = self.shape.points[index].offset.length();
                let target = self.targets_now[index];
                for pass in 0..=ROOT_PASSES {
                    if let Some(way) = (at - root).try_normalize() {
                        at = root + way * length;
                    }
                    let Some(collision) =
                        self.shape.collision.as_ref().filter(|_| pass < ROOT_PASSES)
                    else {
                        break;
                    };
                    let was = at;
                    for contact in &collision.contacts[index] {
                        if let Some(capsule) = self.capsules_now.get(contact.capsule) {
                            let before = at;
                            at = pushed_out(at, target, capsule, contact.radius);
                            if at != before {
                                self.touched[index] =
                                    Touched::capsule(contact.capsule, capsule, at);
                            }
                        }
                    }
                    if was == at {
                        break;
                    }
                }
            }
            self.positions[index] = at;
        }
        self.points_off_reliefs(felt);
        for index in 0..self.shape.points.len() {
            if let Some(touched) = self.touched[index] {
                let depth = self.positions[index].distance(self.uncollided[index]);
                let inertia = self.shape.points[index].inertia;
                let surface = touched.surface_moved(
                    (&self.capsules_was, &self.capsules_now),
                    (delta, felt, inertia),
                    self.uncollided[index],
                );
                self.previous[index] = respond(
                    (self.previous[index], self.positions[index]),
                    (touched.normal, depth, surface),
                    FRICTION,
                );
            }
        }
    }

    /// How deep `at` lies inside relief `relief` with `keep` around it, and
    /// the way out, both in the anchor's space.
    fn in_relief(&self, relief: usize, at: Vec3, keep: f32) -> Option<(f32, Vec3)> {
        let body = self.shape.body.as_ref()?;
        let place = *self.reliefs_now.get(relief)?;
        let (deep, way) = body.reliefs[relief].within(place.inverse().point(at), keep)?;
        Some((deep, place.rotation * way))
    }

    /// Each point of hair kept off the reliefs and at its bone's length from
    /// the point above it. The way out adds no speed. A point that lies on
    /// the surface keeps its speed along it, less a little, and loses its
    /// speed into it, so it never bounces. A strand that was pushed longer
    /// than it is would spring back in the next substep, and tremble.
    fn points_off_reliefs(&mut self, felt: Frame) {
        if self.reliefs_now.is_empty() {
            return;
        }
        self.pushed.clear();
        self.pushed.resize(self.shape.points.len(), false);
        for index in 0..self.shape.points.len() {
            if self.shape.points[index].weight == 0.0 {
                continue;
            }
            let from = self.positions[index];
            let mut at = from;
            let parent = self.shape.points[index].parent;
            let hung = parent.is_some_and(|parent| self.pushed[parent]);
            let mut met = None;
            for pass in 0..=RELIEF_PASSES {
                let was = at;
                if let Some(parent) = parent
                    && (hung || met.is_some())
                {
                    let root = self.positions[parent];
                    let length = self.shape.points[index].offset.length();
                    if let Some(way) = (at - root).try_normalize() {
                        at = root + way * length;
                    }
                }
                for relief in 0..self.reliefs_now.len() {
                    let keep = self.shape.keeps[index][relief];
                    if let Some((deep, way)) = self.in_relief(relief, at, keep) {
                        at += way * deep;
                        met = Some((relief, way));
                    }
                }
                if pass > 0 && at.distance_squared(was) < 1e-9 {
                    break;
                }
            }
            if at == from {
                continue;
            }
            self.pushed[index] = true;
            let moved = from - self.previous[index];
            let moved = match met {
                None => moved,
                Some((relief, way)) => {
                    let carried = self.reliefs_was[relief]
                        .point(self.reliefs_now[relief].inverse().point(from));
                    // The substep began by moving the point along with the body
                    // by its inertia, so a point that rests on the surface has
                    // that much less far to go.
                    let inertia = self.shape.points[index].inertia;
                    let surface = from - carried - (felt.point(carried) - carried) * inertia;
                    let along = moved - surface;
                    surface + (along - way * along.dot(way).min(0.0)) * RELIEF_GLIDE
                }
            };
            self.positions[index] = at;
            self.previous[index] = at - moved;
        }
    }

    /// Each bone kept out of the capsules it meets. The bone's closest
    /// point to a capsule's axis is pushed out to the bone's radius. The two
    /// ends share the push by how near that point is to each, and by how
    /// freely each moves. Neither end moves farther than the depth. Without
    /// that bound, a contact next to a pinned root would throw the free end
    /// by the depth divided by its tiny share of the bone, metres away in
    /// one substep. Such a contact is then only partly cleared, and the free
    /// point's own capsule test does the rest. A bone is never kept farther
    /// from a capsule's axis than its target bone is. A KOTOR robe's back
    /// strands hang from inside the fitted thigh, and the thigh held them
    /// out behind the body as rods.
    fn segments(&mut self) {
        let Some(collision) = &self.shape.collision else {
            return;
        };
        for index in 0..self.shape.points.len() {
            let Some(parent) = self.shape.points[index].parent else {
                continue;
            };
            for contact in &collision.segments[index] {
                let Some(capsule) = self.capsules_now.get(contact.capsule) else {
                    continue;
                };
                let (share, on_bone, on_axis) = closest_between(
                    (self.positions[parent], self.positions[index]),
                    (capsule.ends[0], capsule.ends[1]),
                );
                let out = on_bone - on_axis;
                let distance = out.length();
                let (_, on_target, on_target_axis) = closest_between(
                    (self.targets_now[parent], self.targets_now[index]),
                    (capsule.ends[0], capsule.ends[1]),
                );
                let radius = contact
                    .radius
                    .min(on_target.distance(on_target_axis) - INSIDE_MARGIN);
                if radius < SMALLEST {
                    continue;
                }
                if distance >= radius {
                    continue;
                }
                let way = if distance > 1e-6 {
                    out / distance
                } else {
                    let target = self.targets_now[parent].lerp(self.targets_now[index], share);
                    (target - on_axis).try_normalize().unwrap_or(Vec3::Z)
                };
                let near_parent = self.shape.points[parent].weight * (1.0 - share);
                let near_point = self.shape.points[index].weight * share;
                let sum = (near_parent * (1.0 - share) + near_point * share)
                    .max(near_parent)
                    .max(near_point);
                if sum < 1e-6 {
                    continue;
                }
                let lower = self
                    .shape
                    .body
                    .as_ref()
                    .is_some_and(|b| b.lower_leg(contact.capsule));
                let outward = self.outward[index];
                let out = (lower && self.shape.points[parent].weight > 0.0)
                    .then(|| out_along(on_bone, capsule, radius, outward))
                    .flatten()
                    .map_or(way * (radius - distance), |exit| exit - on_bone);
                let push = out / sum;
                self.positions[parent] += push * near_parent;
                self.positions[index] += push * near_point;
                if let Some(normal) = push.try_normalize() {
                    let along = axis_share(on_axis, capsule);
                    let pushed = [(parent, near_parent), (index, near_point)];
                    for (point, _) in pushed.into_iter().filter(|&(_, near)| near > 1e-6) {
                        self.touched[point] = Some(Touched {
                            capsule: Some(contact.capsule),
                            normal,
                            along,
                        });
                    }
                }
                if self.settings.trace {
                    self.record.pushes[index].push(Push {
                        capsule: contact.capsule,
                        share,
                        depth: radius - distance,
                        point: (push * near_point).length(),
                        parent: (push * near_parent).length(),
                    });
                }
            }
        }
    }

    /// A tether only pulls a point toward its root, never pushes it away.
    fn tether(&mut self, tether: Distance) {
        if self.positions[tether.b].distance(self.positions[tether.a]) > tether.rest {
            keep_distance(&mut self.positions, &self.shape.points, tether, 0.0);
        }
    }

    /// The XPBD pull of a point toward a place that does not move.
    fn toward(&mut self, index: usize, place: Vec3, compliance: f32) {
        let weight = self.shape.points[index].weight;
        let between = self.positions[index] - place;
        let length = between.length();
        if weight == 0.0 || length < 1e-9 {
            return;
        }
        let lambda = -length / (weight + compliance);
        self.positions[index] += between / length * (lambda * weight);
    }

    /// Each loose bone, from the top of each tree down, turns to point at
    /// its children's solved places. It keeps the twist about its own length
    /// that the animation gave it.
    ///
    /// With fixed substeps the last substep can end up to one substep
    /// before the frame, and by a different time each frame at a high frame
    /// rate. A free point is therefore aimed at where it would be at the
    /// frame's end, carried on at its speed over the `carried` time, and a
    /// pinned one at its target at the frame's end.
    fn aim(&mut self, frames: &[Frame], to_anchor: Frame, locals: &[Frame]) {
        self.turns.clear();
        let count = self.shape.points.len();
        let ahead = self.carried / self.h_was.max(1e-6);
        let at_end = |index: usize| {
            let (now, was) = (self.positions[index], self.previous[index]);
            match self.shape.points[index].weight > 0.0 {
                true => now + (now - was) * ahead,
                false => self.targets[index],
            }
        };
        let mut world: Vec<Quat> = Vec::with_capacity(count);
        let mut heads: Vec<Vec3> = Vec::with_capacity(count);
        for index in 0..count {
            let point = self.shape.points[index];
            let Some(node) = point.node else {
                world.push(Quat::IDENTITY);
                heads.push(at_end(index));
                continue;
            };
            let local = locals[node];
            let (above, head) = match (point.parent, point.attach) {
                (Some(parent), _) => (
                    world[parent],
                    heads[parent] + world[parent] * local.translation,
                ),
                (None, attach) => {
                    let frame =
                        attach.map_or(Frame::IDENTITY, |attach| to_anchor.then(frames[attach]));
                    (frame.rotation, frame.point(local.translation))
                }
            };
            let animated = (above * local.rotation).normalize();
            let mut swing = Vec4::ZERO;
            let mut first: Option<Quat> = None;
            for &child in &self.shape.children[index] {
                let offset = match self.shape.points[child].node {
                    Some(node) => locals[node].translation,
                    None => self.shape.points[child].offset,
                };
                let (Some(was), Some(now)) = (
                    (animated * offset).try_normalize(),
                    (at_end(child) - head).try_normalize(),
                ) else {
                    continue;
                };
                let mut arc = Quat::from_rotation_arc(was, now);
                let reference = *first.get_or_insert(arc);
                if arc.dot(reference) < 0.0 {
                    arc = -arc;
                }
                swing += Vec4::from(arc) * offset.length();
            }
            let new = match swing.try_normalize() {
                Some(swing) => (Quat::from_vec4(swing) * animated).normalize(),
                None => animated,
            };
            if !self.shape.children[index].is_empty() {
                self.turns.push((node, (above.inverse() * new).normalize()));
            }
            world.push(new);
            heads.push(head);
        }
    }

    #[cfg(feature = "probes")]
    pub(crate) fn positions(&self) -> &[Vec3] {
        &self.positions
    }

    #[cfg(feature = "probes")]
    pub(crate) fn targets(&self) -> &[Vec3] {
        &self.targets
    }

    /// Each point's length from its parent, and each point's tether.
    #[cfg(feature = "probes")]
    pub(crate) fn measures(&self) -> (&[Distance], &[Distance]) {
        (&self.shape.lengths, &self.shape.tethers)
    }

    #[cfg(feature = "probes")]
    pub(crate) fn max_distance(&self, index: usize) -> f32 {
        self.shape.points[index].max_distance
    }

    #[cfg(feature = "probes")]
    pub(crate) fn collision(&self) -> Option<&Collision> {
        self.shape.collision.as_ref()
    }

    #[cfg(feature = "probes")]
    pub(crate) fn capsules(&self) -> &[Capsule] {
        &self.capsules
    }
}

/// How much of the air's speed the drag along the cloth's face takes,
/// against the drag on it.
pub(crate) const AERO_ALONG: f32 = 0.1;
/// How strong the lift across the airflow is, against the drag on the face.
const AERO_LIFT: f32 = 0.5;

/// A point's `velocity` after one substep `h` of air that moves at `air`,
/// on cloth whose face is `face`, with the drag `aero` on that face (per
/// metre) and `lift_share` of the lift. The air's speed against the cloth
/// is split into its part along the face's normal and its part along the
/// face. Each part decays toward the air's speed at a rate that grows with
/// that part's speed. The decay is exact for a rate held through the
/// substep, so it never passes the air's speed. The lift pushes across the airflow, in the plane of the flow
/// and the face's normal, and it is held to half the speed against the air.
#[inline]
pub(crate) fn aerodynamic(
    velocity: Vec3,
    air: Vec3,
    face: Vec3,
    (aero, along_share, lift_share): (f32, f32, f32),
    h: f32,
) -> Vec3 {
    let against = air - velocity;
    if against == Vec3::ZERO {
        return velocity;
    }
    let dot_face = against.dot(face);
    let on_face = face * dot_face;
    let along = against - on_face;
    let along_len = along.length();
    let mut out = velocity
        + on_face * (1.0 - (-aero * on_face.length() * h).exp())
        + along * (1.0 - (-aero * along_share * along_len * h).exp());
    let speed = against.length();
    if let Some(across) = against.cross(face).cross(against).try_normalize() {
        let lift = across * (aero * AERO_LIFT * lift_share * dot_face * along_len * h);
        out += lift.clamp_length_max(0.5 * speed);
    }
    out
}

/// How much of the air's speed the drag along a thread takes, against the
/// drag across it.
const DRAG_ALONG: f32 = 0.15;

/// A point's `velocity` after one substep `h` of air that moves at `air`, on
/// a thread that runs along `chain`, with the drag `aero` (per metre) across
/// it. As in `aerodynamic`, the speed decays toward the air's and never
/// passes it. A thread has no face, so the air never lifts it across the
/// flow.
#[inline]
fn dragged(velocity: Vec3, air: Vec3, chain: Vec3, aero: f32, h: f32) -> Vec3 {
    let against = air - velocity;
    let along = against.project_onto_normalized(chain.normalize_or(Vec3::Z));
    let taken = 1.0 - (-aero * against.length() * h).exp();
    velocity + (against - along + along * DRAG_ALONG) * taken
}

/// The XPBD distance constraint between two points.
fn keep_distance(positions: &mut [Vec3], points: &[Resolved], distance: Distance, scale: f32) {
    let Distance {
        a,
        b,
        rest,
        compliance,
    } = distance;
    let (wa, wb) = (points[a].weight, points[b].weight);
    let between = positions[b] - positions[a];
    let length = between.length();
    if wa + wb == 0.0 || length < 1e-9 {
        return;
    }
    let way = between / length;
    let lambda = -(length - rest) / (wa + wb + compliance * scale);
    positions[a] -= way * (lambda * wa);
    positions[b] += way * (lambda * wb);
}

/// The free points kept away from the bones of the other trees of their
/// garment (`Apart`). The trees of a garment are those that links join,
/// directly or through other trees. `root_of` is each point's root, which
/// names its tree, and `at` each point's rest place.
fn apart(points: &[Resolved], links: &[Distance], root_of: &[usize], at: &[Vec3]) -> Vec<Apart> {
    let mut garment: Vec<usize> = (0..points.len()).collect();
    let find = |garment: &mut Vec<usize>, mut tree: usize| {
        while garment[tree] != tree {
            garment[tree] = garment[garment[tree]];
            tree = garment[tree];
        }
        tree
    };
    for link in links {
        let (a, b) = (
            find(&mut garment, root_of[link.a]),
            find(&mut garment, root_of[link.b]),
        );
        garment[a.max(b)] = a.min(b);
    }
    let roots: Vec<usize> = (0..points.len()).filter(|&p| root_of[p] == p).collect();
    let bones_of = |root: usize| -> Vec<[usize; 2]> {
        (0..points.len())
            .filter(|&index| root_of[index] == root)
            .filter_map(|index| Some([points[index].parent?, index]))
            .collect()
    };
    let mut out = Vec::new();
    for &own in &roots {
        for &other in &roots {
            if own == other || find(&mut garment, own) != find(&mut garment, other) {
                continue;
            }
            let bones = bones_of(other);
            for point in (0..points.len()).filter(|&p| root_of[p] == own && points[p].weight > 0.0)
            {
                let rest: Vec<f32> = bones
                    .iter()
                    .map(|&[q0, q1]| {
                        at[point].distance(closest_on_segment(at[point], at[q0], at[q1]))
                    })
                    .collect();
                let nearest = rest.iter().copied().fold(f32::MAX, f32::min);
                for (&ends, &rest) in bones.iter().zip(&rest) {
                    if rest <= nearest * APART_NEAR && rest > 0.0 {
                        out.push(Apart {
                            point,
                            ends,
                            least: rest * APART,
                        });
                    }
                }
            }
        }
    }
    out
}

/// A point pushed off a segment to its least distance. The point and the
/// segment's two ends share the push by how freely each moves, the ends by
/// how near each is to the segment's closest point.
///
/// A point on the other side of the segment from the side its target is on
/// is left alone. Two chains that crossed in a flip would
/// otherwise be held crossed, each kept off the other on the wrong side,
/// and the robe would stay bunched against the body. Left alone, the pull
/// toward the targets takes them back through each other.
fn keep_apart(positions: &mut [Vec3], points: &[Resolved], targets: &[Vec3], apart: Apart) {
    let Apart {
        point,
        ends: [q0, q1],
        least,
    } = apart;
    let (a, b) = (positions[q0], positions[q1]);
    let ab = b - a;
    let t = ((positions[point] - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
    let between = positions[point] - (a + ab * t);
    let distance = between.length();
    if distance >= least || distance < 1e-9 {
        return;
    }
    let (ta, tb) = (targets[q0], targets[q1]);
    let side = targets[point] - closest_on_segment(targets[point], ta, tb);
    if between.dot(side) < 0.0 {
        return;
    }
    let (wp, w0, w1) = (points[point].weight, points[q0].weight, points[q1].weight);
    let sum = wp + w0 * (1.0 - t) * (1.0 - t) + w1 * t * t;
    if sum < 1e-9 {
        return;
    }
    let push = between / distance * ((least - distance) / sum);
    positions[point] += push * wp;
    positions[q0] -= push * (w0 * (1.0 - t));
    positions[q1] -= push * (w1 * t);
}

/// The friction of cloth against the body and the floor, as a share of
/// how deep a point was pushed (`respond`). Blender's cloth folded on
/// itself and stuck to the body at a friction of 5, and behaved at 0.5
/// (`docs/research/2026-11-19-loose-parts-plan.md`, 2026-11-24).
pub(crate) const FRICTION: f32 = 0.3;
/// How much closer to a relief than at rest a point of hair may come that
/// starts nearer to it than its thickness (metres).
const RELIEF_MARGIN: f32 = 0.001;
/// How deep a lock is from front to back, as a share of its width. A ponytail
/// lies against the back with its flat side.
const RELIEF_FLAT: f32 = 0.86;
/// The share of its speed along a relief that a point of hair keeps in each
/// substep while it lies on it.
const RELIEF_GLIDE: f32 = 0.98;
/// How many times a point of hair is put back at its bone's length and out of
/// the reliefs again.
const RELIEF_PASSES: usize = 2;
/// The share of a hair point's greatest distance from its target at which
/// the pull back has twice its strength.
const STIFFENS: f32 = 0.35;
/// The share of its rest length below which a link pushes its strands
/// apart. At 0.5 a leg kicked through a skirt pushed one strand 6 mm into
/// the capsule. At 0.85 a robe held its flare 16% less than with links
/// that pushed at any length.
const FOLD_LEAST: f32 = 0.85;
/// How many times a point goes over the capsules it meets in a substep.
/// A point that a kicking leg drags against the other leg is pushed out of
/// one into the other, and a second pass takes it out of both.
const CONTACT_PASSES: usize = 2;
/// How much of a substep a frame may run over before it takes one more.
pub(crate) const SUBSTEP_SLACK: f32 = 1e-3;
/// How many more times a point under a pinned root is pushed out of its
/// capsules and put back at its bone's length. Each time turns its bone
/// further out of a capsule near the root, such as the trunk's over a
/// robe's waist.
const ROOT_PASSES: usize = 3;
/// How far a point keeps above the floor at least (metres).
pub(crate) const FLOOR_MARGIN: f32 = 0.01;
/// How far the floor may lie above the anchor (pelvis) and still hold cloth up
/// (metres). A body lying down in a knockdown or death clip can sink its pelvis
/// slightly below the floor mesh, whereas a stale ledge floor after a high drop
/// lies well above the pelvis.
pub(crate) const FLOOR_ABOVE_ANCHOR: f32 = 0.25;

/// Converts a world floor height into the anchor's space `(up, height)`,
/// rejecting floors far above the anchor (pelvis) that would pull cloth upward
/// past its tethers.
#[inline]
pub(crate) fn floor_plane(floor: Option<f32>, anchor: Frame) -> Option<(Vec3, f32)> {
    let height = floor.filter(|&h| h <= anchor.translation.z + FLOOR_ABOVE_ANCHOR)?;
    Some((
        anchor.rotation.inverse() * Vec3::Z,
        height - anchor.translation.z,
    ))
}
/// How deep in a trunk capsule, as a share of its radius, a point on the
/// far side from its target must be to count as having passed through.
const THROUGH: f32 = 0.5;

/// The trace's note of a point pushed from `was` to `at` by a capsule it
/// keeps `radius` from, having started the substep at `start`. A point is
/// noted when it came within 3 cm of the capsule, or when it passed through
/// the capsule's axis since the capsule's place at the start (`from`).
fn touch(
    (start, was, at): (Vec3, Vec3, Vec3),
    (index, radius): (usize, f32),
    (from, capsule): (Option<&Capsule>, &Capsule),
) -> Option<Touch> {
    let [a, b] = capsule.ends;
    let out = was - closest_on_segment(was, a, b);
    let gap = out.length() - radius;
    let crossed = from.is_some_and(|from| {
        let before = start - closest_on_segment(start, from.ends[0], from.ends[1]);
        let (_, on_path, on_axis) = closest_between((start, was), (a, b));
        before.dot(out) < 0.0 && on_path.distance(on_axis) < radius
    });
    (gap < 0.03 || crossed).then_some(Touch {
        capsule: index,
        gap,
        crossed,
        push: was.distance(at),
    })
}

/// `at` moved out of `capsule` to `radius` from its axis. It goes straight
/// out, or toward `target` when it sits on the axis.
#[inline]
pub(crate) fn pushed_out(at: Vec3, target: Vec3, capsule: &Capsule, radius: f32) -> Vec3 {
    let [a, b] = capsule.ends;
    let closest = closest_on_segment(at, a, b);
    let out = at - closest;
    let distance = out.length();
    if distance >= radius {
        return at;
    }
    let way = if distance > 1e-6 {
        out / distance
    } else {
        (target - closest).try_normalize().unwrap_or(Vec3::Z)
    };
    closest + way * radius
}

/// How far, level, from the node its tree hangs on a point must rest to
/// have a way out of its garment (metres). A chain that hangs straight
/// under that node has none.
const LEAST_LEVEL: f32 = 0.05;

/// `at` moved out of `capsule` to `radius` from its axis along `way`, the
/// garment's way out at the point, or `None` when `at` is outside or lies
/// on the capsule's inner half.
///
/// A robe is a tube around the legs, so a leg inside it pushes the cloth
/// outward. A robe's back hem hangs at the height of the boots, only a few
/// centimetres above the foot's axis. Pushed straight out from the foot's
/// axis, the hem goes up over the heel at push-off, the boot passes under
/// it, and the boot then rises behind the robe's back. Along the way out,
/// the hem goes back behind the heel. The solver uses this way only for
/// shins and feet. A thigh or a bar that comes down over a chain near its
/// root must push it down and away from the axis, not lift it over the
/// capsule.
#[inline]
pub(crate) fn out_along(at: Vec3, capsule: &Capsule, radius: f32, way: Vec3) -> Option<Vec3> {
    let [a, b] = capsule.ends;
    let ab = b - a;
    let t = ((at - a).dot(ab) / ab.length_squared().max(1e-8)).clamp(0.0, 1.0);
    let out = at - (a + ab * t);
    if out.length() >= radius || out.dot(way) < 0.0 {
        return None;
    }
    let mut exit = [a, b]
        .into_iter()
        .filter_map(|end| leaves(at - end, way, radius))
        .fold(0.0, f32::max);
    if let Some(axis) = ab.try_normalize() {
        let flat = |v: Vec3| v - axis * v.dot(axis);
        if let Some(s) = leaves(flat(at - a), flat(way), radius)
            && (0.0..=ab.length()).contains(&(at + way * s - a).dot(axis))
        {
            exit = exit.max(s);
        }
    }
    Some(at + way * exit)
}

/// How far along `way` a point at `from` leaves a ball of `radius` about
/// the origin, or `None` when that line misses the ball.
fn leaves(from: Vec3, way: Vec3, radius: f32) -> Option<f32> {
    let a = way.length_squared();
    if a < 1e-12 {
        return None;
    }
    let half = from.dot(way);
    let c = from.length_squared() - radius * radius;
    let disc = half * half - a * c;
    (disc >= 0.0).then(|| (-half + disc.sqrt()) / a)
}

/// `at` put back on `target`'s side of a trunk capsule when it is deep in
/// the capsule on the far side. A fast move took it through the body.
#[inline]
pub(crate) fn backstop(at: Vec3, target: Vec3, capsule: &Capsule, radius: f32) -> Vec3 {
    let [a, b] = capsule.ends;
    let closest = closest_on_segment(at, a, b);
    let out = at - closest;
    if out.length() >= radius * THROUGH {
        return at;
    }
    let Some(side) = (target - closest_on_segment(target, a, b)).try_normalize() else {
        return at;
    };
    if out.dot(side) < 0.0 {
        closest + side * radius
    } else {
        at
    }
}

/// `bone` turned by `share` of the angle between it and `down`. A bone that
/// points straight up turns about any axis across it.
fn hung(bone: Vec3, down: Vec3, share: f32) -> Vec3 {
    let Some(way) = bone.try_normalize() else {
        return bone;
    };
    if share == 0.0 || down == Vec3::ZERO {
        return bone;
    }
    let angle = way.angle_between(down);
    let axis = way
        .cross(down)
        .try_normalize()
        .unwrap_or_else(|| way.any_orthonormal_vector());
    Quat::from_axis_angle(axis, angle * share) * bone
}

/// The frame `share` of the way from `a` to `b`.
pub(crate) fn blend(a: Frame, b: Frame, share: f32) -> Frame {
    Frame::new(
        a.translation.lerp(b.translation, share),
        a.rotation.slerp(b.rotation, share),
    )
}

/// The anchor's movement in one substep, `delta`, as the points feel it. It
/// moves and turns them no more than `settings` allow.
pub(crate) fn limited(delta: Frame, settings: &Settings) -> Frame {
    let travel = delta.translation.clamp_length_max(settings.anchor_travel);
    let (axis, angle) = delta.rotation.to_axis_angle();
    let angle = if angle > std::f32::consts::PI {
        angle - std::f32::consts::TAU
    } else {
        angle
    };
    let turn = angle.clamp(-settings.anchor_turn, settings.anchor_turn);
    let rotation = if axis.is_finite() && axis.length_squared() > 0.5 {
        Quat::from_axis_angle(axis, turn)
    } else {
        Quat::IDENTITY
    };
    Frame::new(travel, rotation)
}
