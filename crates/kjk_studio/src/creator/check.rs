//! Measures how well the clothes cover the character, on the meshes that the
//! window draws and in the pose that they have now.
//!
//! The check looks at the character from 16 sides, with one ray for every 2
//! millimetres. Skin comes through the cloth where a ray meets the skin first
//! and the front of the cloth less than 15 millimetres behind it. A hole is a
//! place where a ray meets nothing that is drawn before it meets a triangle
//! that the clothes hide.

use std::collections::BTreeMap;
use std::time::Instant;

use bevy::math::{Mat4, Vec2, Vec3};
use bevy::mesh::{Mesh, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use character_gen::dressing::to_mat4;
use game_render::helper_joints::HelperJoints;
use game_render::material::OdysseyMaterial;
use kjk_game::scene::PrimaryScene;
use kjk_game::viewer::LoadedScene;

use super::Creator;
use super::live::Standing;
use crate::character::CharacterState;

/// The distance between two rays, in metres.
const STEP: f32 = 0.002;

/// Cloth that is this close behind the skin should have been in front of it,
/// in metres.
const BEHIND: f32 = 0.015;

/// Cloth covers a place of the skin when the two are this close on the
/// character at rest, in metres. A hand that touches the trousers is farther
/// away from them at rest.
const NEAR: f32 = 0.06;

/// The two angles of each view, in degrees: around the character, and up.
const VIEWS: [(f32, f32); 16] = [
    (0.0, 0.0),
    (45.0, 0.0),
    (90.0, 0.0),
    (135.0, 0.0),
    (180.0, 0.0),
    (225.0, 0.0),
    (270.0, 0.0),
    (315.0, 0.0),
    (20.0, 40.0),
    (110.0, 40.0),
    (200.0, 40.0),
    (290.0, 40.0),
    (65.0, -40.0),
    (155.0, -40.0),
    (245.0, -40.0),
    (335.0, -40.0),
];

/// Whether the clothes are measured in this frame, and what was found last.
#[derive(Debug, Clone, Default)]
pub(crate) struct Check {
    pub(crate) asked: bool,
    pub(crate) found: String,
}

/// One triangle in the pose of the moment.
#[derive(Debug, Clone, Copy)]
struct Triangle {
    corners: [Vec3; 3],
    /// Its middle on the character at rest. None for the head, which has a
    /// space of its own.
    rest: Option<Vec3>,
    /// 0 for the skin and the underwear, and then the outfits from the inside
    /// out.
    layer: u8,
    /// The clothes hide it.
    hidden: bool,
    /// The bone that moves it the most.
    bone: u16,
}

/// What one layer looks like in one view.
#[derive(Clone)]
struct Face {
    depth: Vec<f32>,
    triangle: Vec<u32>,
}

/// The nearest triangles of one view.
struct Raster {
    size: [usize; 2],
    /// For each layer, the front sides that are drawn.
    fronts: Vec<Face>,
    /// The nearest drawn triangle, whichever side it shows.
    wall: Vec<f32>,
    hidden: Face,
}

impl Face {
    fn new(size: usize) -> Self {
        Self {
            depth: vec![f32::INFINITY; size],
            triangle: vec![u32::MAX; size],
        }
    }

    fn clear(&mut self, size: usize) {
        self.depth.clear();
        self.depth.resize(size, f32::INFINITY);
        self.triangle.clear();
        self.triangle.resize(size, u32::MAX);
    }
}

/// How many rays of all views found one kind of fault.
#[derive(Debug, Default, Clone, PartialEq)]
struct Fault {
    rays: usize,
    /// The largest number of rays in one view.
    most: usize,
    bones: BTreeMap<u16, usize>,
}

/// What a check found.
#[derive(Debug, Default, Clone, PartialEq)]
struct Found {
    /// Rays that meet an outfit first.
    cloth: usize,
    /// For the lower and the upper layer of each pair.
    through: BTreeMap<(u8, u8), Fault>,
    holes: Fault,
}

impl Fault {
    fn add(&mut self, bones: BTreeMap<u16, usize>) {
        let rays = bones.values().sum();
        self.rays += rays;
        self.most = self.most.max(rays);
        for (bone, rays) in bones {
            *self.bones.entry(bone).or_default() += rays;
        }
    }

    fn text(&self, cloth: usize, bones: &[String]) -> String {
        let share = 100.0 * self.rays as f32 / (cloth + self.rays).max(1) as f32;
        let area = self.most as f32 * STEP * STEP * 1e4;
        let mut most: Vec<(&u16, &usize)> = self.bones.iter().collect();
        most.sort_by_key(|(_, rays)| std::cmp::Reverse(**rays));
        let most: Vec<&str> = (most.iter().take(2))
            .filter_map(|(bone, _)| bones.get(usize::from(**bone)).map(String::as_str))
            .collect();
        if self.rays == 0 {
            "0%".into()
        } else {
            format!(
                "{share:.3}% (at most {area:.1} cm2, {})",
                most.join(" and ")
            )
        }
    }
}

impl Raster {
    fn new(layers: usize) -> Self {
        Self {
            size: [0; 2],
            fronts: vec![Face::new(0); layers],
            wall: Vec::new(),
            hidden: Face::new(0),
        }
    }

    /// Draws all triangles as they look from one side.
    fn draw(&mut self, triangles: &[Triangle], (around, up): (f32, f32)) {
        let turn =
            Quat::from_rotation_x(up.to_radians()) * Quat::from_rotation_y(-around.to_radians());
        let turned = |p: Vec3| turn * p;
        let (mut low, mut high) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        for p in triangles.iter().flat_map(|t| t.corners) {
            let p = turned(p).truncate();
            low = low.min(p);
            high = high.max(p);
        }
        let of = |x: f32| ((x / STEP).ceil() as usize + 1).min(4000);
        self.size = [of(high.x - low.x), of(high.y - low.y)];
        let count = self.size[0] * self.size[1];
        for face in self.fronts.iter_mut().chain([&mut self.hidden]) {
            face.clear(count);
        }
        self.wall.clear();
        self.wall.resize(count, f32::INFINITY);
        for (at, triangle) in triangles.iter().enumerate() {
            let [a, b, c] = triangle.corners.map(|p| {
                let p = turned(p);
                Vec3::new((p.x - low.x) / STEP, (p.y - low.y) / STEP, -p.z)
            });
            let area = (b - a).truncate().perp_dot((c - a).truncate());
            // The front of a triangle turns to the left.
            let front = area > 0.0;
            if area.abs() < 1e-6 || triangle.hidden && !front {
                continue;
            }
            let (min, max) = (a.min(b).min(c), a.max(b).max(c));
            let end = |x: f32, size: usize| (x.floor().max(0.0) as usize).min(size - 1);
            for y in min.y.ceil().max(0.0) as usize..=end(max.y, self.size[1]) {
                for x in min.x.ceil().max(0.0) as usize..=end(max.x, self.size[0]) {
                    let p = Vec2::new(x as f32, y as f32);
                    let u = (b.truncate() - p).perp_dot(c.truncate() - p) / area;
                    let v = (c.truncate() - p).perp_dot(a.truncate() - p) / area;
                    let w = 1.0 - u - v;
                    if u < 0.0 || v < 0.0 || w < 0.0 {
                        continue;
                    }
                    let depth = u * a.z + v * b.z + w * c.z;
                    let i = y * self.size[0] + x;
                    if !triangle.hidden {
                        self.wall[i] = self.wall[i].min(depth);
                    }
                    let face = if triangle.hidden {
                        &mut self.hidden
                    } else if front {
                        &mut self.fronts[usize::from(triangle.layer)]
                    } else {
                        continue;
                    };
                    if depth < face.depth[i] {
                        face.depth[i] = depth;
                        face.triangle[i] = at as u32;
                    }
                }
            }
        }
    }

    /// Counts the faults in the view that was drawn last.
    fn count(&self, triangles: &[Triangle], found: &mut Found) {
        let mut through: BTreeMap<(u8, u8), BTreeMap<u16, usize>> = BTreeMap::new();
        let mut holes: BTreeMap<u16, usize> = BTreeMap::new();
        let close = |a: &Triangle, b: &Triangle| match (a.rest, b.rest) {
            (Some(a), Some(b)) => a.distance(b) < NEAR,
            _ => true,
        };
        // The layer that should be in front of `lower`, when it is right
        // behind it.
        let above = |i: usize, lower: &Triangle, depth: f32| {
            let first = usize::from(lower.layer) + 1;
            (first..self.fronts.len()).find(|layer| {
                let face = &self.fronts[*layer];
                let behind = face.depth[i] - depth;
                behind > 0.0
                    && behind < BEHIND
                    && close(lower, &triangles[face.triangle[i] as usize])
            })
        };
        for i in 0..self.wall.len() {
            let wall = self.wall[i];
            let seen = (self.fronts.iter()).min_by(|a, b| a.depth[i].total_cmp(&b.depth[i]));
            if let Some(face) = seen.filter(|face| face.depth[i] <= wall + 1e-6)
                && let Some(triangle) = triangles.get(face.triangle[i] as usize)
            {
                if let Some(upper) = above(i, triangle, face.depth[i]) {
                    let bones = through.entry((triangle.layer, upper as u8)).or_default();
                    *bones.entry(triangle.bone).or_default() += 1;
                } else if triangle.layer > 0 {
                    found.cloth += 1;
                }
            }
            let hidden = self.hidden.depth[i];
            if let Some(triangle) = triangles.get(self.hidden.triangle[i] as usize)
                && hidden < wall - 1e-4
                && above(i, triangle, hidden).is_none()
            {
                *holes.entry(triangle.bone).or_default() += 1;
            }
        }
        for (pair, bones) in through {
            found.through.entry(pair).or_default().add(bones);
        }
        found.holes.add(holes);
    }
}

fn measure(triangles: &[Triangle], layers: usize) -> Found {
    let mut raster = Raster::new(layers);
    let mut found = Found::default();
    for view in VIEWS {
        raster.draw(triangles, view);
        raster.count(triangles, &mut found);
    }
    found
}

/// The triangles of `all` that `kept` does not have. `kept` has the order of
/// `all`.
fn hidden_of(all: &[u32], kept: &[u32]) -> Vec<[u32; 3]> {
    let mut kept = kept.as_chunks::<3>().0.iter().peekable();
    (all.as_chunks::<3>().0.iter())
        .filter(|triangle| kept.next_if_eq(triangle).is_none())
        .copied()
        .collect()
}

/// System: measures the clothes when a command asked for it. It runs after
/// the bones and the soft parts have their places for the frame.
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_clothes(
    mut cs: ResMut<CharacterState>,
    primary: PrimaryScene,
    places: Query<&GlobalTransform>,
    meshes: Res<Assets<Mesh>>,
    (drawn, joints): (Query<&Mesh3d>, Query<&HelperJoints>),
    images: Res<Assets<Image>>,
    materials: Res<Assets<OdysseyMaterial>>,
    buffers: Res<Assets<ShaderBuffer>>,
) {
    if !cs.creator.check.asked {
        return;
    }
    let Some(scene) = primary.get() else { return };
    let started = Instant::now();
    if let Some(mut found) = cs.creator.look_through(scene, &places, &meshes) {
        for joints in &joints {
            found += &format!(
                "; the plates on helper joints are {:.3} mm from their places",
                joints.off(&places) * 1000.0
            );
        }
        let ms = started.elapsed().as_secs_f32() * 1000.0;
        cs.creator.check = Check {
            asked: false,
            found: format!(
                "{found}; {} meshes are drawn and {} are in memory, with {} pictures, {} \
                 materials and {} buffers; the check took {ms:.0} ms",
                drawn.iter().len(),
                meshes.len(),
                images.len(),
                materials.len(),
                buffers.len()
            ),
        };
    }
}

impl Creator {
    /// Measures the clothes. None while the character is not in the scene, or
    /// while it still has to change its clothes.
    fn look_through(
        &self,
        scene: &LoadedScene,
        places: &Query<&GlobalTransform>,
        meshes: &Assets<Mesh>,
    ) -> Option<String> {
        let rig = self.rig.as_ref()?;
        let parts = rig.parts.as_ref().filter(|_| !self.needs_other_clothes())?;
        let mut bones: Vec<String> = Vec::new();
        let mut triangles = Vec::new();
        // The shape of everything that is drawn, so that two characters can
        // be compared exactly.
        let mut shape = Vec::new();
        let outfits = &rig.dressed.outfits;
        let layer = |mesh: usize| {
            (outfits.iter().position(|(_, at)| at.contains(&mesh))).map_or(0, |at| at as u8 + 1)
        };
        let base = rig.body.as_ref().map(super::clothes::Shaped::file);
        for (on, body) in [(&parts.body, true), (&parts.head, false)] {
            let ir = &scene.models.get(on.index)?.ir;
            for (at, own) in ir.meshes.iter().enumerate() {
                if let Some(Some(part)) = on.parts.get(at)
                    && let Some(mesh) = meshes.get(&part.mesh)
                {
                    shape.push(shape_of(mesh));
                }
                let name = &ir.nodes[own.node].name;
                if !body && !super::shape::whole_name(name).eq_ignore_ascii_case("hd_face") {
                    continue;
                }
                let Some(drawn) = Drawn::of(on, at, ir, places, meshes) else {
                    continue;
                };
                let rest = to_mat4(&ir.nodes[own.node].world);
                let first = bones.len();
                bones.extend(drawn.bones.iter().cloned());
                let mut add = |[a, b, c]: [u32; 3], hidden: bool| {
                    let ids = [a as usize, b as usize, c as usize];
                    let middle = ids.map(|i| Vec3::from_array(own.positions[i]));
                    let middle = (middle[0] + middle[1] + middle[2]) / 3.0;
                    triangles.push(Triangle {
                        corners: ids.map(|i| drawn.points[i]),
                        rest: body.then(|| rest.transform_point3(middle)),
                        layer: if body { layer(at) } else { 0 },
                        hidden,
                        bone: (first + usize::from(drawn.strongest[ids[0]])) as u16,
                    });
                };
                for triangle in drawn.indices.as_chunks::<3>().0 {
                    add(*triangle, false);
                }
                let all = base.filter(|_| body).and_then(|base| base.meshes.get(at));
                for triangle in all
                    .map(|all| hidden_of(&all.indices, &drawn.indices))
                    .unwrap_or_else(Vec::new)
                {
                    add(triangle, true);
                }
            }
        }
        let found = measure(&triangles, outfits.len() + 1);
        let name = |layer: u8| match layer {
            0 => "the body",
            at => outfits[usize::from(at) - 1].0.file.info.name.as_str(),
        };
        let mut lines: Vec<String> = Vec::new();
        for upper in 1..=outfits.len() as u8 {
            for lower in 0..upper {
                let fault = found.through.get(&(lower, upper)).cloned();
                lines.push(format!(
                    "{} through {}: {}",
                    name(lower),
                    name(upper),
                    fault
                        .unwrap_or_else(Fault::default)
                        .text(found.cloth, &bones)
                ));
            }
        }
        lines.push(format!("holes: {}", found.holes.text(found.cloth, &bones)));
        lines.push(format!(
            "the shape has the checksum {:08x}",
            character_gen::wardrobe::checksum(&shape)
        ));
        Some(lines.join("; "))
    }
}

/// A checksum of a mesh's triangles, places and normals.
fn shape_of(mesh: &Mesh) -> u32 {
    let mut numbers: Vec<u32> = (mesh.indices().into_iter())
        .flat_map(|indices| indices.iter().map(|i| i as u32))
        .collect();
    for of in [Mesh::ATTRIBUTE_POSITION, Mesh::ATTRIBUTE_NORMAL] {
        if let Some(VertexAttributeValues::Float32x3(values)) = mesh.attribute(of) {
            numbers.extend(values.iter().flatten().map(|x| x.to_bits()));
        }
    }
    character_gen::wardrobe::checksum(&numbers)
}

/// A mesh as the window draws it, in the pose of the moment.
struct Drawn {
    points: Vec<Vec3>,
    indices: Vec<u32>,
    /// The bones of the mesh, and for each point the one that moves it the
    /// most.
    bones: Vec<String>,
    strongest: Vec<u16>,
}

impl Drawn {
    fn of(
        on: &Standing,
        at: usize,
        ir: &asset_odyssey::model::ModelIr,
        places: &Query<&GlobalTransform>,
        meshes: &Assets<Mesh>,
    ) -> Option<Self> {
        let own = &ir.meshes[at];
        let mesh = meshes.get(&on.parts.get(at)?.as_ref()?.mesh)?;
        let Some(VertexAttributeValues::Float32x3(points)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            return None;
        };
        if points.len() != own.positions.len() {
            return None;
        }
        let indices = mesh.indices()?.iter().map(|i| i as u32).collect();
        let place = |node: usize| Some(places.get(*on.nodes.get(node)?).ok()?.to_matrix());
        let Some(skin) = &own.skin else {
            let place = place(own.node)?;
            return Some(Self {
                points: (points.iter())
                    .map(|p| place.transform_point3(Vec3::from_array(*p)))
                    .collect(),
                indices,
                bones: vec![ir.nodes[own.node].name.clone()],
                strongest: vec![0; points.len()],
            });
        };
        let moves: Vec<Mat4> = (skin.joints.iter().zip(&skin.inverse_binds))
            .map(|(joint, bind)| Some(place(*joint)? * to_mat4(bind)))
            .collect::<Option<_>>()?;
        let bones = (skin.joints.iter())
            .map(|joint| ir.nodes[*joint].name.clone())
            .collect();
        let mut strongest = Vec::with_capacity(points.len());
        let points = (points
            .iter()
            .zip(&skin.vertex_joints)
            .zip(&skin.vertex_weights))
        .map(|((p, joints), weights)| {
            let p = Vec3::from_array(*p);
            let most = (0..4).max_by(|a, b| weights[*a].total_cmp(&weights[*b]));
            strongest.push(most.map_or(0, |i| joints[i]));
            let sum: f32 = weights.iter().sum();
            (joints.iter().zip(weights))
                .filter(|(_, weight)| **weight > 0.0)
                .map(|(joint, weight)| {
                    moves[usize::from(*joint)].transform_point3(p) * (*weight / sum)
                })
                .sum()
        })
        .collect();
        Some(Self {
            points,
            indices,
            bones,
            strongest,
        })
    }
}
