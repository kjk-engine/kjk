//! What a clip's body touches, measured on its skin: how far a standing
//! foot slides and how far it is from the ground, how far the body is from
//! its seat and its wall, whether the hands reach what they hold, and
//! whether a loop closes.

use asset_odyssey::model::ModelIr;
use glam::{Quat, Vec3};
use serde::Serialize;

use crate::body::{Body, mat};
use crate::clip::{Clip, Side};
use crate::solve::Pose;

/// What moves one vertex: a node, how much of it, and where the vertex is in
/// that node's own space.
type Moved = (usize, f32, Vec3);

/// A body's skin: what moves each vertex. The arms of the new bodies' skin
/// are raised farther than those of their nodes at rest, so where the nodes
/// rest does not say where the skin hangs on them.
pub struct Skin {
    points: Vec<[Moved; 4]>,
}

impl Skin {
    pub fn new(ir: &ModelIr) -> Skin {
        let mut points = Vec::new();
        for mesh in ir.meshes.iter().filter(|m| m.alpha > 0.0) {
            let world = mat(&ir.nodes[mesh.node].world);
            for (k, p) in mesh.positions.iter().enumerate() {
                let at = Vec3::from_array(*p);
                points.push(match &mesh.skin {
                    Some(skin) => std::array::from_fn(|i| {
                        let slot = usize::from(skin.vertex_joints[k][i]);
                        let node = skin.joints[slot];
                        let hangs = match skin.inverse_binds.get(slot) {
                            Some(bind) => mat(bind),
                            None => mat(&ir.nodes[node].world).inverse() * world,
                        };
                        (node, skin.vertex_weights[k][i], hangs.transform_point3(at))
                    }),
                    None => {
                        let mut by = [(0, 0.0, Vec3::ZERO); 4];
                        by[0] = (mesh.node, 1.0, at);
                        by
                    }
                });
            }
        }
        Skin { points }
    }

    fn vertex(by: &[Moved; 4], placed: impl Fn(usize) -> (Vec3, Quat)) -> Vec3 {
        (by.iter().filter(|(_, w, _)| *w > 0.0))
            .map(|&(node, w, at)| {
                let (place, turn) = placed(node);
                (place + turn * at) * w
            })
            .sum()
    }

    /// Every vertex, where the nodes stand at `placed` (place and turn).
    pub fn at(&self, placed: &[(Vec3, Quat)]) -> Vec<Vec3> {
        (self.points.iter())
            .map(|by| Skin::vertex(by, |node| placed[node]))
            .collect()
    }

    /// The vertices that `nodes` move, in `pose`.
    fn posed<'a>(&'a self, pose: &'a Pose, nodes: &'a [usize]) -> impl Iterator<Item = Vec3> + 'a {
        (self.points.iter())
            .filter(|by| {
                by.iter()
                    .filter(|(node, ..)| nodes.contains(node))
                    .map(|(_, w, _)| w)
                    .sum::<f32>()
                    > 0.5
            })
            .map(|by| Skin::vertex(by, |node| (pose.place[node], pose.turn[node])))
    }
}

/// Every how many key times the skin is measured.
const EVERY: usize = 5;

/// How deep (m) the thick sole of a boot may go into the ground where its
/// toes bend, before the foot stands higher for it.
const DEEPEST_SOLE: f32 = 0.025;

/// The clip in which a body is measured (`fitted`) for the clip `name`: the
/// loop that a start leads to and an end comes from, so that the three meet.
pub fn measured_in(name: &str) -> Option<String> {
    let stem = (["_start", "_end"].iter()).find_map(|part| name.strip_suffix(part))?;
    Some(format!("{stem}_loop"))
}

/// `body` as thick as its skin is where `clip` has it touch a seat, a wall
/// or the ground: solved once, measured, and set right.
pub fn fitted(clip: &Clip, body: &Body, skin: &Skin) -> Body {
    let mut fitted = body.clone();
    let keys = clip.times.len().max(1) as f32;
    let hips = (0..clip.times.len()).map(|k| clip.hips(k).0.x).sum::<f32>() / keys;
    if clip.side.is_some() && hips.abs() > 0.01 {
        fitted.aside.1 = hips;
    }
    for _ in 0..2 {
        let poses = crate::solve::poses(clip, &fitted);
        let report = check(clip, "", &fitted, skin, &poses);
        let middle = |range: Option<[f32; 2]>| range.map_or(0.0, |[a, b]| (a + b) / 200.0);
        fitted.seat -= middle(report.seat);
        fitted.knee -= middle(report.knee);
        fitted.ankle += (-report.sole[0] / 100.0 - DEEPEST_SOLE).max(0.0);
        fitted.back -= report.wall.map_or(0.0, |[a, _]| a / 100.0);
        let way = clip.side.map_or(0.0, f32::signum);
        fitted.aside.0 += way * report.side.map_or(0.0, |[a, _]| a / 100.0);
    }
    fitted
}

/// The checks of one clip on one body, in centimetres.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub clip: String,
    pub body: String,
    /// The furthest a standing foot moved while it stood.
    pub slide: f32,
    /// How far the sole was from the ground: deepest in, highest over.
    pub sole: [f32; 2],
    /// The same for the seat, the wall and a kneeling knee.
    pub seat: Option<[f32; 2]>,
    pub wall: Option<[f32; 2]>,
    pub side: Option<[f32; 2]>,
    pub knee: Option<[f32; 2]>,
    /// How far a hand that touches something was from it.
    pub touch: f32,
    /// How far any hand was from where the clip has it.
    pub reach: f32,
    /// How far the last frame of a loop is from its first.
    pub seam: f32,
}

fn wider(range: Option<[f32; 2]>, at: f32) -> Option<[f32; 2]> {
    let at = at * 100.0;
    Some(range.map_or([at, at], |[a, b]| [a.min(at), b.max(at)]))
}

/// The least of `all`; none where a body has no skin that says so.
fn least(all: impl Iterator<Item = f32>) -> Option<f32> {
    all.reduce(f32::min)
}

pub fn check(clip: &Clip, name: &str, body: &Body, skin: &Skin, poses: &[Pose]) -> Report {
    let mut report = Report {
        clip: clip.name.clone(),
        body: name.to_string(),
        slide: 0.0,
        sole: [0.0; 2],
        seat: None,
        wall: None,
        side: None,
        knee: None,
        touch: 0.0,
        reach: 0.0,
        seam: 0.0,
    };
    let mut sole = None;
    for side in Side::BOTH {
        let i = usize::from(side == Side::R);
        let limbs = body.limbs(side);
        let foot: Vec<usize> = [Some(limbs.foot), limbs.toe]
            .into_iter()
            .flatten()
            .collect();
        let mut stood: Option<Vec3> = None;
        for (k, pose) in poses.iter().enumerate() {
            let on = clip.foot(side).on[k];
            let turned = Quat::from_rotation_z((clip.turns * clip.times[k]).to_radians());
            let ball = turned * pose.place[limbs.toe.unwrap_or(limbs.foot)];
            match on {
                0 => stood = None,
                _ => {
                    let from = *stood.get_or_insert(ball);
                    report.slide = report.slide.max(from.distance(ball) * 100.0);
                }
            }
            if on == 1
                && k % EVERY == 0
                && let Some(low) = least(skin.posed(pose, &foot).map(|p| p.z))
            {
                sole = wider(sole, low);
            }
            let short = pose.short[i] * 100.0;
            report.reach = report.reach.max(short);
            if clip.hand(side).touch[k] != 0 {
                report.touch = report.touch.max(short);
            }
        }
    }
    report.sole = sole.unwrap_or([0.0; 2]);
    let thighs = Side::BOTH.map(|side| body.limbs(side).thigh);
    let trunk: Vec<usize> = body.joints.trunk().collect();
    for (k, pose) in poses.iter().enumerate().step_by(EVERY) {
        let hips = (pose.place[thighs[0]] + pose.place[thighs[1]]) / 2.0;
        if let Some(seat) = clip.seat {
            let settled = clip.hips(k).0.z < seat + crate::clip::author::SEAT + 0.006;
            let both: Vec<usize> = thighs.iter().chain(&trunk).copied().collect();
            let under = (skin.posed(pose, &both)).filter(|p| (p.y - hips.y).abs() < 0.12);
            if let Some(low) = least(under.map(|p| p.z)).filter(|_| settled) {
                report.seat = wider(report.seat, low - seat);
            }
        }
        if let Some(wall) = clip.wall {
            let near = clip.hips(k).0.y < wall + crate::clip::author::BACK + 0.06;
            let behind = |p: &Vec3| clip.top.is_none_or(|top| p.z < top);
            let back = least(skin.posed(pose, &trunk).filter(behind).map(|p| p.y));
            if let Some(back) = back.filter(|_| near) {
                report.wall = wider(report.wall, back - wall);
            }
        }
        if let Some(side) = clip.side {
            let limbs = body.limbs(if side < 0.0 { Side::L } else { Side::R });
            let near = clip.hips(k).0.x * side.signum() > body.aside.1.abs() - 0.05;
            let arm: Vec<usize> = (trunk.iter().copied())
                .chain([limbs.bicep])
                .chain(limbs.upper_rolls.iter().map(|(node, _)| *node))
                .chain(limbs.collar)
                .collect();
            let near = near && body.aside.1 != 1.0;
            let gap = least((skin.posed(pose, &arm)).map(|p| (side - p.x) * side.signum()));
            if let Some(gap) = gap.filter(|_| near) {
                report.side = wider(report.side, gap);
            }
        }
        for kneel in clip.kneel.iter().filter(|kneel| kneel.on[k] > 0.99) {
            let limbs = body.limbs(kneel.side);
            let at = pose.place[limbs.shin];
            let leg = [limbs.shin, limbs.thigh];
            let round =
                (skin.posed(pose, &leg)).filter(|p| p.truncate().distance(at.truncate()) < 0.12);
            if let Some(low) = least(round.map(|p| p.z)) {
                report.knee = wider(report.knee, low);
            }
        }
    }
    if let (true, Some(first), Some(last)) = (clip.loops, poses.first(), poses.last()) {
        report.seam = (first.place.iter().zip(&last.place))
            .map(|(a, b)| a.distance(*b) * 100.0)
            .fold(0.0, f32::max);
        let turned = |a: &Quat, b: &Quat| a.angle_between(*b).to_degrees() / 10.0;
        let turn = (first.turn.iter().zip(&last.turn)).map(|(a, b)| turned(a, b));
        report.seam = turn.fold(report.seam, f32::max);
    }
    report
}
