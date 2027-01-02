//! The pieces of a ship that breaks up in space.
//!
//! The model of the ship is cut into pieces when the ship is out of action and can break up. When it
//! is gone, each piece drifts away from the place of the ship and turns on its own. After a while the
//! pieces become smaller and disappear. A hull is a thin skin, so each piece also has a dark inner
//! side.
//!
//! The pieces are only drawn. Ships fly through them, and the simulation does not know them. The
//! number of the ship decides about everything that looks like chance, so every player sees the same
//! pieces.

use std::collections::BTreeMap;

use asset_odyssey::model::{MeshIr, ModelIr};
use bevy::ecs::system::StaticSystemParam;
use bevy::math::DVec3;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use kjk_game::fx_model::{Model, Spawning};
use kjk_game::heat_haze::HeatHazeMaterial;
use kjk_game::hud_api::SceneSwap;
use kjk_game::model_spawn::{Batch, ModelsParam, RenderHub};
use kjk_game::scene::{
    PrimaryScene, RenderOrigin, SceneEntity, game_to_bevy, to_bevy_exact, to_mat4,
};
use kjk_game::vehicle_use::DrawnPieces;
use sim::{CellId, InternId, SimId};

use crate::boxes;
use crate::looks::{Looks, coat, plain_model};

/// The fewest and the most pieces of a ship, and for how many metres of its size it has one more.
const FEWEST: f32 = 5.0;
const MOST: f32 = 18.0;
const METRES_A_PIECE: f32 = 2.5;
/// The most pieces in the scene. The oldest ones go first.
const MOST_DRAWN: usize = 96;
/// How uneven the edges of the pieces are, as a share of the distance between two of them.
const ROUGH: f32 = 0.3;
/// How far inside of the hull its inner side is, as a share of the size of the piece, and the most in
/// metres.
const THICK: f32 = 0.02;
const MOST_THICK_M: f32 = 0.12;
/// How much light the burnt pieces still throw back.
const BURNT: f32 = 0.45;
/// How fast a piece moves away from the middle of the ship: in metres per second, and for each metre
/// between the two.
const SPEED_M_S: f32 = 1.2;
const SPEED_A_METRE: f32 = 0.22;
/// How fast a piece turns, in radians per second. A piece of one metre turns this fast, and larger
/// ones turn more slowly.
const TURN: f32 = 1.6;
/// How long a piece stays, in seconds, and how much longer the last one stays.
const STAYS_S: f32 = 22.0;
const LONGER_S: f32 = 10.0;
/// How long it needs to disappear, in seconds.
const SHRINKS_S: f32 = 3.0;
/// The cutting of a model can take so long after the ship is gone, in seconds.
const WAITS_S: f32 = 2.0;

/// A ship that has just broken up.
#[derive(Debug, Clone, Copy)]
pub struct BrokenUp {
    pub id: SimId,
    pub class: InternId,
    /// The colour that it was painted in.
    pub paint: Option<[f32; 3]>,
    /// Where it was in the area, in metres.
    pub exact: DVec3,
    pub rot: Quat,
    /// Metres per second.
    pub vel: Vec3,
}

/// The pieces that are drawn.
#[derive(Resource, Default)]
pub struct Pieces {
    /// The kinds of ships that can break up soon.
    pub soon: Vec<InternId>,
    /// The ships that broke up in this frame.
    pub new: Vec<BrokenUp>,
    /// The scene that the models belong to.
    generation: u32,
    /// The pieces of each kind of ship.
    cuts: BTreeMap<InternId, Cut>,
    /// The ships whose pieces are not ready, and how long they wait already.
    waiting: Vec<(BrokenUp, f32)>,
    flying: Vec<Flying>,
    /// What the models hang from. It has the axes of the game, and its middle is the render
    /// origin.
    space: Option<Entity>,
    frame: Option<Frame>,
    seed: u32,
}

enum Cut {
    Loading(Task<Vec<Piece>>),
    Ready(Vec<Piece>),
}

/// A piece of a model. The places in its model count from its own middle.
pub(crate) struct Piece {
    pub model: Model,
    /// Its middle, seen from the ship.
    pub at: Vec3,
    /// How far it reaches from its middle, in metres.
    pub size: f32,
}

struct Flying {
    root: Entity,
    exact: DVec3,
    rot: Quat,
    vel: Vec3,
    /// The axis that it turns around, times the speed in radians per second.
    spin: Vec3,
    age_s: f32,
    lasts_s: f32,
}

/// The cell in which the pieces are, and its origin as the view last knew it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame {
    cell: Option<CellId>,
    epoch: u64,
    origin_mm: [i64; 3],
}

impl Frame {
    fn of(origin: &RenderOrigin) -> Self {
        Self {
            cell: origin.frame,
            epoch: origin.epoch,
            origin_mm: origin.origin_mm,
        }
    }

    /// How far the places in the cell have moved since `self`, in metres. There is no answer when
    /// the camera is in another cell now.
    fn moved(self, now: Self) -> Option<DVec3> {
        if self.cell != now.cell {
            return None;
        }
        if self.epoch == now.epoch {
            return Some(DVec3::ZERO);
        }
        let way = |axis: usize| now.origin_mm[axis].saturating_sub(self.origin_mm[axis]);
        Some(DVec3::from_array(std::array::from_fn(|axis| {
            way(axis) as f64 / 1_000.0
        })))
    }
}

/// A number from 0 to 1 that depends on `seed` and `nth` alone.
fn chance(seed: u32, nth: u32) -> f32 {
    let mut mixed = seed ^ nth.wrapping_mul(0x9E37_79B9);
    for by in [0x85EB_CA6B_u32, 0xC2B2_AE35] {
        mixed = (mixed ^ (mixed >> 15)).wrapping_mul(by);
    }
    (mixed ^ (mixed >> 16)) as f32 / u32::MAX as f32
}

/// How many pieces a ship of this size has. `size` is half the length of its longest diagonal, in
/// metres.
fn count_of(size: f32) -> usize {
    (FEWEST + size / METRES_A_PIECE).min(MOST) as usize
}

/// A side of a mesh, seen from the ship.
struct Face {
    mesh: usize,
    corners: [u32; 3],
    middle: Vec3,
    area: f32,
}

/// The sides of all meshes of `ir` that can be cut. `place` is where the model is in the ship.
fn faces_of(ir: &ModelIr, place: Transform) -> Vec<Face> {
    let mut faces = Vec::new();
    for (nth, mesh) in ir.meshes.iter().enumerate() {
        let (Some(node), None) = (ir.nodes.get(mesh.node), &mesh.skin) else {
            continue;
        };
        let to_ship = place.to_matrix() * to_mat4(&node.world);
        let at = |corner: u32| {
            let own = mesh.positions.get(corner as usize)?;
            Some(to_ship.transform_point3(Vec3::from_array(*own)))
        };
        for corners in mesh.indices.as_chunks::<3>().0 {
            let [Some(a), Some(b), Some(c)] = corners.map(at) else {
                continue;
            };
            faces.push(Face {
                mesh: nth,
                corners: *corners,
                middle: (a + b + c) / 3.0,
                area: (b - a).cross(c - a).length() / 2.0,
            });
        }
    }
    faces
}

/// The middles of `count` pieces. Each is as far as possible from the ones before it.
fn middles(faces: &[Face], count: usize) -> Vec<Vec3> {
    let whole = faces.iter().map(|face| face.area).sum::<f32>().max(1e-6);
    let middle = faces
        .iter()
        .map(|face| face.middle * face.area)
        .sum::<Vec3>()
        / whole;
    let mut far: Vec<f32> = (faces.iter())
        .map(|face| face.middle.distance_squared(middle))
        .collect();
    let mut found: Vec<Vec3> = Vec::new();
    while found.len() < count {
        let farthest = (far.iter().enumerate()).max_by(|(_, a), (_, b)| a.total_cmp(b));
        let Some((nth, _)) = farthest.filter(|(_, far)| found.is_empty() || **far > 1e-4) else {
            break;
        };
        let next = faces[nth].middle;
        for (far, face) in far.iter_mut().zip(faces) {
            let away = face.middle.distance_squared(next);
            *far = if found.is_empty() {
                away
            } else {
                far.min(away)
            };
        }
        found.push(next);
    }
    found
}

/// Cuts a model into about `count` pieces. `place` is where the model is in the ship.
pub(crate) fn cut(ir: &ModelIr, place: Transform, count: usize) -> Vec<Piece> {
    let faces = faces_of(ir, place);
    let middles = middles(&faces, count);
    let mut own: Vec<Vec<&Face>> = middles.iter().map(|_| Vec::new()).collect();
    for (nth, face) in faces.iter().enumerate() {
        let far = |which: usize| {
            let rough = 1.0 + ROUGH * chance(nth as u32, which as u32);
            face.middle.distance_squared(middles[which]) * rough * rough
        };
        let nearest = (0..middles.len()).min_by(|a, b| far(*a).total_cmp(&far(*b)));
        if let Some(nearest) = nearest {
            own[nearest].push(face);
        }
    }
    (own.iter())
        .filter(|faces| !faces.is_empty())
        .map(|faces| piece_of(ir, place, faces))
        .collect()
}

/// The piece with these faces.
fn piece_of(ir: &ModelIr, place: Transform, faces: &[&Face]) -> Piece {
    let whole = faces.iter().map(|face| face.area).sum::<f32>();
    let at = match whole > 1e-6 {
        true => {
            faces
                .iter()
                .map(|face| face.middle * face.area)
                .sum::<Vec3>()
                / whole
        }
        false => faces[0].middle,
    };
    let mut by_mesh: BTreeMap<usize, Vec<[u32; 3]>> = BTreeMap::new();
    for face in faces {
        by_mesh.entry(face.mesh).or_default().push(face.corners);
    }
    let mut size = 0.0_f32;
    let mut outside = Vec::new();
    for (nth, faces) in by_mesh {
        let mesh = &ir.meshes[nth];
        let to_ship = place.to_matrix() * to_mat4(&ir.nodes[mesh.node].world);
        let mut numbers: BTreeMap<u32, u32> = BTreeMap::new();
        let (mut places, mut normals, mut uv, mut corners) = (vec![], vec![], vec![], vec![]);
        for corner in faces.into_iter().flatten() {
            let number = *numbers.entry(corner).or_insert_with(|| {
                let of = |list: &Vec<[f32; 3]>| {
                    (list.get(corner as usize)).map_or(Vec3::ZERO, |one| Vec3::from_array(*one))
                };
                let own = to_ship.transform_point3(of(&mesh.positions)) - at;
                size = size.max(own.length());
                places.push(own.to_array());
                let normal = to_ship.transform_vector3(of(&mesh.normals));
                normals.push(normal.normalize_or(Vec3::Z).to_array());
                uv.push(mesh.uv1.get(corner as usize).copied().unwrap_or([0.0; 2]));
                places.len() as u32 - 1
            });
            corners.push(number);
        }
        outside.push(MeshIr {
            texture: mesh.texture.clone(),
            transparency_hint: mesh.transparency_hint,
            alpha: mesh.alpha,
            shadow: mesh.shadow,
            ambient: mesh.ambient.map(|part| part * BURNT),
            diffuse: mesh.diffuse.map(|part| part * BURNT),
            ..boxes::mesh_of((places, normals, uv), corners, String::new())
        });
    }
    let thick = (size * THICK).min(MOST_THICK_M);
    let inside: Vec<MeshIr> = outside.iter().map(|mesh| inner(mesh, thick)).collect();
    outside.extend(inside);
    Piece {
        model: plain_model(boxes::model_of("piece", outside)),
        at,
        size,
    }
}

/// The inner side of a mesh, `thick` metres behind it.
fn inner(mesh: &MeshIr, thick: f32) -> MeshIr {
    let pairs = mesh.positions.iter().zip(&mesh.normals);
    let places = pairs
        .map(|(at, normal)| (Vec3::from_array(*at) - Vec3::from_array(*normal) * thick).to_array());
    let normals = mesh.normals.iter().map(|normal| normal.map(|part| -part));
    let corners = mesh.indices.as_chunks::<3>().0.iter();
    boxes::mesh_of(
        (
            places.collect(),
            normals.collect(),
            vec![[0.0; 2]; mesh.positions.len()],
        ),
        corners.flat_map(|[a, b, c]| [*a, *c, *b]).collect(),
        boxes::paint_name(boxes::SOOT),
    )
}

/// How a piece begins to fly: its speed and its turning. `seed` is the number of the ship and `nth`
/// that of the piece.
fn flight(ship: &BrokenUp, piece: (Vec3, f32), nth: u32) -> (Vec3, Vec3) {
    let (at, size) = piece;
    let part = |which: u32| chance(ship.id.0, nth * 8 + which) * 2.0 - 1.0;
    let aside = Vec3::new(part(0), part(1), part(2)) * 0.4;
    let out = (ship.rot * at).normalize_or(Vec3::Z) + aside;
    let speed = (SPEED_M_S + at.length() * SPEED_A_METRE) * (1.0 + 0.4 * part(3));
    let axis = Vec3::new(part(4), part(5), part(6)).normalize_or(Vec3::Z);
    let turn = TURN / size.max(1.0).sqrt() * (0.6 + 0.4 * part(7).abs());
    (ship.vel + out * speed, axis * turn)
}

/// Cuts the models of the ships that can break up, and moves the pieces of those that did.
#[allow(clippy::too_many_arguments)]
pub fn draw<H: RenderHub>(
    mut pieces: ResMut<Pieces>,
    (looks, swap, time): (Res<Looks>, Res<SceneSwap>, Res<Time>),
    mut drawn: ResMut<DrawnPieces>,
    primary: PrimaryScene,
    origin: Option<Res<RenderOrigin>>,
    mut transforms: Query<&mut Transform>,
    mut models: StaticSystemParam<H::Models>,
    mut hazes: ResMut<Assets<HeatHazeMaterial>>,
    mut commands: Commands,
) {
    if pieces.soon.is_empty()
        && pieces.new.is_empty()
        && pieces.waiting.is_empty()
        && pieces.flying.is_empty()
        && pieces.generation == swap.generation
    {
        return;
    }
    let pieces = &mut *pieces;
    let now = origin.as_deref().map(Frame::of);
    let moved = match (pieces.frame, now) {
        (Some(before), Some(now)) => before.moved(now),
        _ => Some(DVec3::ZERO),
    };
    pieces.frame = now;
    let is_gone = pieces
        .space
        .is_some_and(|space| !transforms.contains(space));
    if swap.generation != pieces.generation || is_gone {
        let last = std::mem::take(pieces);
        pieces.generation = swap.generation;
        pieces.frame = now;
        // A scene that went took its models with it.
        let roots = last.flying.iter().map(|piece| piece.root);
        for entity in roots.chain(last.space) {
            commands.entity(entity).try_despawn();
        }
    }
    let seconds = time.delta_secs();
    let Some(moved) = moved else {
        // The pieces stay behind in the other cell.
        for piece in pieces.flying.drain(..) {
            commands.entity(piece.root).try_despawn();
        }
        pieces.waiting.clear();
        pieces.new.clear();
        drawn.0 = 0;
        return;
    };

    for class in pieces.soon.drain(..) {
        if pieces.cuts.contains_key(&class) {
            continue;
        }
        let Some((model, place)) = looks.model(class) else {
            continue;
        };
        let (ir, place) = (model.placed.ir.clone(), place);
        let task = AsyncComputeTaskPool::get().spawn(async move {
            let size = (faces_of(&ir, place).iter())
                .map(|face| face.middle.length())
                .fold(0.0, f32::max);
            cut(&ir, place, count_of(size))
        });
        pieces.cuts.insert(class, Cut::Loading(task));
    }

    for piece in &mut pieces.flying {
        piece.age_s += seconds;
        piece.exact += moved + (piece.vel * seconds).as_dvec3();
        piece.rot = (Quat::from_scaled_axis(piece.spin * seconds) * piece.rot).normalize();
    }
    for (ship, _) in &mut pieces.waiting {
        ship.exact += moved + (ship.vel * seconds).as_dvec3();
    }
    pieces.flying.retain(|piece| {
        let stays = piece.age_s < piece.lasts_s;
        if !stays {
            commands.entity(piece.root).try_despawn();
        }
        stays
    });

    let new = pieces.new.drain(..).map(|ship| (ship, 0.0));
    let mut waiting: Vec<(BrokenUp, f32)> = std::mem::take(&mut pieces.waiting);
    waiting.extend(new);
    if let Some(scene) = primary.get().filter(|_| !waiting.is_empty()) {
        let root = *pieces.space.get_or_insert_with(|| {
            let axes = Transform::from_rotation(game_to_bevy());
            commands
                .spawn((axes, Visibility::default(), SceneEntity))
                .id()
        });
        for (ship, waited) in waiting {
            let Some(cut) = pieces.cuts.get_mut(&ship.class) else {
                continue;
            };
            if let Cut::Loading(task) = cut
                && let Some(done) = block_on(poll_once(task))
            {
                *cut = Cut::Ready(done);
            }
            let (Cut::Ready(own), Some(textures)) = (&*cut, looks.textures(ship.class)) else {
                if waited < WAITS_S {
                    pieces.waiting.push((ship, waited + seconds));
                }
                continue;
            };
            for (nth, piece) in (0u32..).zip(own) {
                pieces.seed = pieces.seed.wrapping_add(1);
                let models = <H::Models as ModelsParam>::models(&mut models);
                let mut spawning = Spawning {
                    spawner: models.spawner((textures, None), scene.area_light(), Batch::default()),
                    hazes: &mut hazes,
                    textures,
                    lit: scene.lit,
                    root,
                    seed: pieces.seed,
                    commands: &mut commands,
                };
                let (vel, spin) = flight(&ship, (piece.at, piece.size), nth);
                let mut model = piece.model.copy();
                if let Some(paint) = ship.paint {
                    coat(&mut model.placed.ir, paint);
                }
                pieces.flying.push(Flying {
                    root: spawning.spawn(model, false).root,
                    exact: ship.exact + (ship.rot * piece.at).as_dvec3(),
                    rot: ship.rot,
                    vel,
                    spin,
                    age_s: 0.0,
                    lasts_s: STAYS_S + LONGER_S * chance(ship.id.0, !nth),
                });
            }
        }
    }
    let too_many = pieces.flying.len().saturating_sub(MOST_DRAWN);
    for piece in pieces.flying.drain(..too_many) {
        commands.entity(piece.root).try_despawn();
    }

    drawn.0 = pieces.flying.len();
    let to_space = game_to_bevy().inverse();
    for piece in &pieces.flying {
        let left = ((piece.lasts_s - piece.age_s) / SHRINKS_S).clamp(0.001, 1.0);
        let at = to_space * to_bevy_exact(piece.exact, origin.as_deref());
        let place = Transform::from_translation(at)
            .with_rotation(piece.rot)
            .with_scale(Vec3::splat(left));
        match transforms.get_mut(piece.root) {
            Ok(mut transform) => *transform = place,
            // It was spawned in this frame.
            Err(_) => {
                commands.entity(piece.root).try_insert(place);
            }
        }
    }
}

/// Checks of the pieces (`kjk sim probes`, group "pieces of ships").
#[cfg(feature = "probes")]
pub mod probes {
    use asset_odyssey::model::NodeIr;
    use sim::probe::{Checks, check};

    use super::*;

    /// A hull like that of a small ship: a box with a wing on each side. One wing hangs on a node
    /// that is moved and turned, as the parts of the models of the games do.
    fn hull() -> ModelIr {
        let parts = [
            ([6.0, 1.5, 1.2], [0.0, 0.0, 0.0]),
            ([2.0, 3.0, 0.2], [-2.0, 4.0, 0.0]),
            ([2.0, 3.0, 0.2], [-2.0, -4.0, 0.0]),
        ];
        let meshes = parts.map(|(half, at)| grid(Vec3::from_array(half), Vec3::from_array(at)));
        let mut hull = boxes::model_of("hull", meshes.to_vec());
        let node =
            Mat4::from_rotation_translation(Quat::from_rotation_x(0.8), Vec3::new(-2.0, 4.0, 0.5));
        let to_node = node.inverse();
        let wing = &mut hull.meshes[1];
        for at in &mut wing.positions {
            *at = to_node.transform_point3(Vec3::from_array(*at)).to_array();
        }
        for normal in &mut wing.normals {
            *normal = to_node
                .transform_vector3(Vec3::from_array(*normal))
                .to_array();
        }
        wing.node = hull.nodes.len();
        hull.nodes.push(NodeIr {
            // The rows of the matrix come first in a model.
            world: node.transpose().to_cols_array_2d(),
            ..hull.nodes[0].clone()
        });
        hull
    }

    /// A box whose six sides have 8 by 8 squares.
    fn grid(half: Vec3, at: Vec3) -> MeshIr {
        const SQUARES: u32 = 8;
        let (mut places, mut normals, mut corners) = (vec![], vec![], vec![]);
        for (axis, sign) in (0..3).flat_map(|axis| [(axis, 1.0), (axis, -1.0)]) {
            let out = Vec3::AXES[axis] * sign;
            let (along, up) = (
                Vec3::AXES[(axis + 1) % 3] * sign,
                Vec3::AXES[(axis + 2) % 3],
            );
            let first = places.len() as u32;
            for (x, y) in (0..=SQUARES).flat_map(|x| (0..=SQUARES).map(move |y| (x, y))) {
                let share = |nth: u32| nth as f32 / SQUARES as f32 * 2.0 - 1.0;
                places.push(((out + along * share(x) + up * share(y)) * half + at).to_array());
                normals.push(out.to_array());
            }
            for (x, y) in (0..SQUARES).flat_map(|x| (0..SQUARES).map(move |y| (x, y))) {
                let nth = |x: u32, y: u32| first + x * (SQUARES + 1) + y;
                let [a, b, c, d] = [nth(x, y), nth(x + 1, y), nth(x + 1, y + 1), nth(x, y + 1)];
                corners.extend([a, b, c, a, c, d]);
            }
        }
        let uv = vec![[0.0; 2]; places.len()];
        boxes::mesh_of((places, normals, uv), corners, "hull".into())
    }

    fn area(mesh: &MeshIr) -> f32 {
        let at = |corner: u32| Vec3::from_array(mesh.positions[corner as usize]);
        let faces = mesh.indices.as_chunks::<3>().0.iter();
        faces
            .map(|[a, b, c]| (at(*b) - at(*a)).cross(at(*c) - at(*a)).length() / 2.0)
            .sum()
    }

    /// The pieces together are the whole hull, none is empty, and each has an inner side.
    fn whole() -> Result<String, String> {
        let ir = hull();
        let place = Transform::from_xyz(1.0, 0.0, 0.5).with_rotation(Quat::from_rotation_z(0.7));
        let pieces = cut(&ir, place, count_of(8.0));
        let all: f32 = ir.meshes.iter().map(area).sum();
        let soot = boxes::paint_name(boxes::SOOT);
        let (mut outer, mut inner, mut sizes) = (0.0, 0, Vec::new());
        for piece in &pieces {
            for mesh in &piece.model.placed.ir.meshes {
                match mesh.texture.as_deref() == Some(soot.as_str()) {
                    true => inner += mesh.indices.len(),
                    false => outer += area(mesh),
                }
            }
            sizes.push(piece.size);
        }
        let corners: usize = ir.meshes.iter().map(|mesh| mesh.indices.len()).sum();
        let largest = sizes.iter().copied().fold(0.0, f32::max);
        // The places count from the middle of the piece, and the piece is where it was in the ship.
        let reach = |piece: &Piece| {
            let own = piece.model.placed.ir.meshes.iter();
            let places = own.flat_map(|mesh| &mesh.positions);
            let far = places.map(|at| {
                let on_ship = place.rotation.inverse()
                    * (Vec3::from_array(*at) + piece.at - place.translation);
                (on_ship.abs() - Vec3::new(6.0, 7.0, 1.2)).max_element()
            });
            far.fold(f32::MIN, f32::max)
        };
        let out = pieces.iter().map(reach).fold(f32::MIN, f32::max);
        check(
            pieces.len() == count_of(8.0)
                && (outer - all).abs() < all * 0.001
                && inner == corners
                && largest < 6.0
                && out < 0.01,
            format!(
                "{} pieces have {outer:.1} of the {all:.1} square metres of the hull. The largest one reaches {largest:.1} m from its middle, and the farthest corner is {out:.3} m outside of the hull",
                pieces.len()
            ),
        )
    }

    /// The pieces fly apart, and every player sees the same.
    fn apart() -> Result<String, String> {
        let ship = BrokenUp {
            id: SimId(41),
            class: InternId::NONE,
            paint: None,
            exact: DVec3::ZERO,
            rot: Quat::from_rotation_z(0.4),
            vel: Vec3::new(30.0, 0.0, 0.0),
        };
        let pieces = cut(&hull(), Transform::IDENTITY, 8);
        let fly = |ship: &BrokenUp| -> Vec<(Vec3, Vec3)> {
            let own = (0u32..).zip(&pieces);
            own.map(|(nth, piece)| flight(ship, (piece.at, piece.size), nth))
                .collect()
        };
        let own = fly(&ship);
        let is_same = own == fly(&ship);
        let other = fly(&BrokenUp {
            id: SimId(42),
            ..ship
        });
        let leaves = |(piece, (vel, spin)): (&Piece, &(Vec3, Vec3))| {
            let out = (ship.rot * piece.at).normalize_or_zero();
            (*vel - ship.vel).dot(out) > 0.0 && spin.length() > 0.05
        };
        let all_leave = pieces.iter().zip(&own).all(leaves);
        let speeds = own.iter().map(|(vel, _)| (*vel - ship.vel).length());
        let (slow, fast) = speeds.fold((f32::MAX, 0.0_f32), |(slow, fast), speed| {
            (slow.min(speed), fast.max(speed))
        });
        check(
            is_same && own != other && all_leave && slow > 0.3 && fast < 8.0,
            format!(
                "{} pieces leave the ship with {slow:.1} to {fast:.1} m/s. The same for every player: {is_same}, all away from the middle: {all_leave}",
                own.len()
            ),
        )
    }

    /// The pieces stay where they are when the origin of their cell moves.
    fn origin_moves() -> Result<String, String> {
        let mut origin = RenderOrigin {
            frame: Some(CellId(3)),
            origin_mm: [72_000, 0, 0],
            enabled: true,
            ..RenderOrigin::default()
        };
        let before = Frame::of(&origin);
        origin.rebase_by_mm([144_000, 0, 0]);
        let same_cell = before.moved(Frame::of(&origin));
        let before = Frame::of(&origin);
        origin.follow_frame(sim::RigidXform::by_mm([-5_000_000, 0, 2_000_000]));
        let followed = before.moved(Frame::of(&origin));
        let before = Frame::of(&origin);
        origin.enter_frame(Some(CellId(4)), [0; 3]);
        let left = before.moved(Frame::of(&origin));
        check(
            same_cell == Some(DVec3::ZERO)
                && followed == Some(DVec3::new(-5_000.0, 0.0, 2_000.0))
                && left.is_none(),
            format!(
                "a move of the render origin moves them by {same_cell:?}, one of the origin of the cell by {followed:?}, and in another cell they are {left:?}"
            ),
        )
    }

    /// The stage `wreck:` (`kjk_game::stage::WRECK`) shows each ship of kjk break up.
    fn stage() -> Result<String, String> {
        use kjk_game::space_arena::{breaks_up, wreck};
        vehicle_fixtures::pods::on_a_stage(|catalog, ship| (breaks_up(catalog, ship), wreck(ship)))
    }

    /// The probe group `pieces of ships`.
    pub fn probes() -> Checks {
        vec![
            ("the pieces are the whole hull", whole()),
            ("the pieces fly apart", apart()),
            ("the pieces stay when the origin moves", origin_moves()),
            ("ships break up on their stage", stage()),
        ]
    }
}
