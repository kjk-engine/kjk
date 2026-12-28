//! The thick arms of a tree that sway in the area's wind, slowly and a
//! little. The bark is a mesh of the room, and the thin branches and the
//! leaves are a crown (`crowns`). Both take the turn of an arm from here, so
//! nothing comes loose where a branch leaves its arm.
//!
//! Which part of a tree gives way comes from its own crown file
//! (`crown::arms`). The trunk stands still. Each point of an arm takes a
//! share of the arm's turn, none at the fork and all of it at the farthest
//! tip. A long arm swings more slowly than a short one.
//!
//! The turns depend on the animation clock and the wind alone. They are
//! written into the list of the moving parts (`moving_parts`), and
//! `game_render`'s `moving_part.wesl` turns the bark's corners by them, now
//! and in the frame before.
//!
//! The rays meet a copy of the bark that stands still. It is thinner by as
//! much as the arm can move, so that the bark never sinks into the shadow of
//! its own copy. The collision stays as it is.
//!
//! `KJK_LIMBS=off` holds every arm still.

use std::sync::{Arc, OnceLock};

use bevy::camera::primitives::Aabb;
use bevy::math::Vec3A;
use bevy::mesh::MeshVertexAttribute;
use bevy::prelude::*;
use bevy::render::render_resource::VertexFormat;
use console::AnimationTime;

use crate::area_wind::AreaWind;
use crate::crowns::Named;
use crate::moving_parts::{JUMP_S, Number, Places};
use crate::scene::PrimaryScene;

/// A corner's arm (`moving_parts::Number`) in the high 16 bits, and the share
/// of the arm's turn that it takes in the low ones.
pub const LIMB: MeshVertexAttribute =
    MeshVertexAttribute::new("SwayingLimb", 988_540_944, VertexFormat::Uint32);

/// The wind, in metres a second, that turns an arm as far as its kind says.
const FULL_WIND: f32 = 4.0;
/// How long an arm is watched for its farthest turn (`farthest`), in seconds,
/// and how much further it may still go, as a share.
const WATCHED_S: usize = 600;
const SPARE: f32 = 1.1;
/// The rays' copy lies this much deeper than the bark can sink, in metres.
const DEEPER_M: f32 = 0.01;

/// The swaying arms of an area's trees.
pub struct AreaLimbs {
    pub trees: Vec<TreeLimbs>,
}

pub struct TreeLimbs {
    /// The meshes of its bark.
    pub bark: Vec<Named>,
    /// From the space of its room, which the limbs are in, to the area's.
    pub place: Mat4,
    pub limbs: Vec<crown::Limb>,
    pub arms: Vec<crown::Arm>,
    /// How far an arm's tip turns in a full gust, in radians, with the area's
    /// wind.
    pub gives: f32,
    /// The farthest that each arm turns, in radians.
    farthest: Vec<f32>,
    numbers: Vec<Option<Arc<Number>>>,
}

impl TreeLimbs {
    pub fn new(
        bark: Vec<Named>,
        place: Mat4,
        crown: &crown::Crown,
        arm_deg: f32,
        wind: &AreaWind,
    ) -> TreeLimbs {
        let gives = arm_deg.to_radians() * (wind.wind.length() / FULL_WIND).clamp(0.0, 1.5).sqrt();
        let farthest = |arm: &crown::Arm| {
            let own = (
                place.transform_point3(arm.pivot),
                place.transform_vector3(arm.reach),
            );
            let turns =
                (0..WATCHED_S * 3).map(|k| turn(arm, own, gives, wind, k as f32 / 3.0).length());
            SPARE * turns.fold(0.0, f32::max)
        };
        TreeLimbs {
            bark,
            place,
            limbs: crown.limbs.clone(),
            arms: crown.arms.clone(),
            gives,
            farthest: crown.arms.iter().map(farthest).collect(),
            numbers: crown.arms.iter().map(|_| Number::take()).collect(),
        }
    }

    /// How the corners `positions` of a mesh of its bark move, for a mesh
    /// whose space `room_from_mesh` takes into the room's.
    pub fn part(&self, positions: &[[f32; 3]], room_from_mesh: Mat4) -> LimbPart {
        let back = room_from_mesh.inverse();
        let mut part = LimbPart {
            corners: Vec::new(),
            inner: Vec::new(),
            most_m: 0.0,
        };
        for &position in positions {
            let at = room_from_mesh.transform_point3(Vec3::from_array(position));
            let on = crown::arms::held(&self.limbs, at);
            let arm = self
                .arms
                .get(on.arm as usize)
                .zip(self.numbers.get(on.arm as usize));
            let Some((arm, Some(number))) = arm else {
                part.corners.push(0);
                part.inner.push(position);
                continue;
            };
            part.corners
                .push(number.index() << 16 | (on.bend.clamp(0.0, 1.0) * 65535.0).round() as u32);
            let moves = self.farthest[on.arm as usize] * on.bend * at.distance(arm.pivot);
            part.most_m = part.most_m.max(moves);
            let out = at - on.middle;
            let far = out.length().max(1e-4);
            let deep = if on.bend > 0.0 {
                moves + DEEPER_M * on.bend.min(0.1) * 10.0
            } else {
                0.0
            };
            let inner = on.middle + out * ((far - deep).max(0.02 * far) / far);
            part.inner.push(back.transform_point3(inner).to_array());
        }
        part
    }
}

/// How a mesh of a tree's bark moves.
pub struct LimbPart {
    corners: Vec<u32>,
    /// Its corners as the rays meet them.
    pub inner: Vec<[f32; 3]>,
    most_m: f32,
}

impl LimbPart {
    /// False when the mesh has another number of corners.
    pub fn insert(&self, mesh: &mut Mesh) -> bool {
        if mesh.count_vertices() != self.corners.len() {
            return false;
        }
        mesh.insert_attribute(LIMB, self.corners.clone());
        true
    }

    /// The box round `positions` wherever the wind takes them.
    pub fn bounds(&self, positions: &[[f32; 3]]) -> Option<Aabb> {
        let around = Aabb::enclosing(positions.iter().map(|&p| Vec3::from_array(p)))?;
        Some(Aabb {
            center: around.center,
            half_extents: around.half_extents + Vec3A::splat(self.most_m),
        })
    }
}

/// On a drawn mesh of a tree's bark. Its lighter versions move with it.
#[derive(Component)]
pub struct LimbMesh {
    pub area: Arc<AreaLimbs>,
    pub tree: usize,
    pub room_from_mesh: Mat4,
}

/// One arm's turn in the area's space: about `pivot`, by the length of `now`
/// (radians) round its direction, and the same in the frame before.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LimbTurn {
    pub pivot: Vec3,
    pub now: Vec3,
    pub was: Vec3,
}

/// The turns of all arms of the area, tree by tree (`AreaLimbs`).
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct LimbTurns(pub Vec<LimbTurn>);

/// Whether arms sway in this run.
pub fn enabled() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| std::env::var("KJK_LIMBS").as_deref() != Ok("off"))
}

/// An arm that starts at `pivot` and reaches along `reach`, both in the
/// area's space, `seconds` into the clock.
fn turn(
    arm: &crown::Arm,
    (pivot, reach): (Vec3, Vec3),
    gives: f32,
    wind: &AreaWind,
    seconds: f32,
) -> Vec3 {
    let along = reach.normalize_or(Vec3::Z);
    let way = wind.wind.normalize_or_zero();
    // A pendulum's beat: four times as long, half as fast.
    let beat = 2.3 / arm.long.max(0.3).sqrt() * (0.85 + 0.3 * arm.dice);
    // Heavy wood follows the wind late, and never sees a short gust whole.
    let late = 0.9 / beat;
    let middle = (pivot + reach * 0.5).truncate();
    let gust = [0.5, 1.0, 1.5]
        .map(|k| wind.gust(middle, seconds - k * late))
        .iter()
        .sum::<f32>()
        / 3.0;
    let blow = wind.gust_calm + (1.0 - wind.gust_calm) * gust;
    let over = along.cross(way.extend(0.0));
    let side = along.cross(Vec3::new(-way.y, way.x, 0.9).normalize());
    let t = seconds * beat + arm.dice * 40.0;
    let swing = t.sin() + 0.35 * (1.63 * t + arm.dice * 11.0).sin();
    let roll = (0.79 * t + arm.dice * 23.0).sin();
    (over * (0.35 + 0.45 * swing) + side * (0.45 * roll)) * (gives * blow)
}

/// Works out the turn of every arm, and writes it for the bark.
pub fn sway(
    primary: PrimaryScene,
    meshes: Query<&LimbMesh>,
    (time, held): (Res<Time>, Res<AnimationTime>),
    mut last: Local<Option<f32>>,
    mut turns: ResMut<LimbTurns>,
    mut places: ResMut<Places>,
) {
    let area = primary
        .get()
        .and_then(|scene| Some((scene, scene.builds.shared::<AreaLimbs>()?)));
    let Some((scene, area)) = area else {
        turns.set_if_neq(LimbTurns::default());
        *last = None;
        return;
    };
    let now = crate::scene::animation_seconds(&time, &held);
    let was = last
        .replace(now)
        .filter(|was| f64::from((now - was).abs()) < JUMP_S)
        .unwrap_or(now);
    let wind = AreaWind::of(scene);
    let mut next = Vec::new();
    let mut first = Vec::new();
    for tree in &area.trees {
        first.push(next.len());
        for arm in &tree.arms {
            let own = (
                tree.place.transform_point3(arm.pivot),
                tree.place.transform_vector3(arm.reach),
            );
            let at = |seconds| turn(arm, own, tree.gives, &wind, seconds);
            next.push(LimbTurn {
                pivot: own.0,
                now: at(now),
                was: at(was),
            });
        }
    }
    for mesh in &meshes {
        let (Some(tree), Some(&first)) = (mesh.area.trees.get(mesh.tree), first.get(mesh.tree))
        else {
            continue;
        };
        let back = (tree.place * mesh.room_from_mesh).inverse();
        for (number, turn) in tree.numbers.iter().zip(&next[first..]) {
            let Some(number) = number else { continue };
            // A turn's axis goes over like a direction, without the scale.
            let axis = |v: Vec3| back.transform_vector3(v).normalize_or_zero() * v.length();
            places.put_limb(
                number,
                back.transform_point3(turn.pivot),
                axis(turn.now),
                axis(turn.was),
            );
        }
    }
    turns.set_if_neq(LimbTurns(next));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rays' copy of an arm is thinner by the farthest turn that a sample
    /// of ten minutes shows. Later turns must stay within it.
    #[test]
    fn an_arm_never_turns_further_than_the_rays_copy_allows() {
        let wind = AreaWind {
            wind: Vec2::new(3.0, 3.0),
            ..default()
        };
        for k in 0..12 {
            let reach = Vec3::new((k as f32).cos(), (k as f32).sin(), 0.4) * 3.0;
            let arm = crown::Arm {
                pivot: Vec3::ZERO,
                reach,
                long: 1.0 + k as f32,
                dice: k as f32 / 12.0,
            };
            let crown = crown::Crown {
                arms: vec![arm],
                ..default()
            };
            let tree = TreeLimbs::new(Vec::new(), Mat4::IDENTITY, &crown, 5.0, &wind);
            for step in 0..20_000 {
                let turned = turn(
                    &arm,
                    (Vec3::ZERO, reach),
                    tree.gives,
                    &wind,
                    step as f32 * 0.35,
                )
                .length();
                assert!(
                    turned <= tree.farthest[0],
                    "{turned} at {step} over {}",
                    tree.farthest[0]
                );
            }
        }
    }
}
