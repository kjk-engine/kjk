//! The falls of an area: which meshes of its rooms fall as water, where
//! each fall's foot lands, and the ground its spray wets. The renderer
//! draws them (`game_render`'s `water_falls`), and the water system
//! (`game_water`'s `fall`) wets the ground round them.
//!
//! A fall is one or more layers: meshes of a room that fall together, such
//! as the two sheets of Dxun's fall at the Jungle Landing (`dxn_waterfall`
//! and `dxn_watrfal2`), which scroll at their own speeds. A mesh is a layer
//! of a fall when its texture is named `fall` in the water map, or, for a
//! texture the map does not name, when its signals say so: it scrolls, it
//! stands steep, and its scroll runs down its own slope. A texture that
//! carries the water fields of a TXI is left to the rest of the water.
//!
//! Each fall's foot is where its lowest edge is. The finder looks straight
//! down from the foot for the water below it, a pool, and takes that
//! water's height as the place where the fall lands.
//!
//! Positions are in Bevy space (Y up), in metres.

use bevy::prelude::*;

use crate::scene::game_to_bevy;
use crate::viewer::LoadedScene;

/// How many falls the shader takes (`MAX_FALLS` in `odyssey_water_fall.wesl`).
pub const MAX_FALLS: usize = 8;
/// How many layers one fall's sheets may have.
pub const MAX_LAYERS: usize = 4;

/// The UV offset a scroll of 1 gives each second (`spawn::UV_ANIMATION_SPEED`).
const UV_PER_SCROLL: f32 = 50.0;
/// A layer stands steep enough to be a fall when the mean height of its
/// faces' normals is under this.
const STEEP_NORMAL_Y: f32 = 0.6;
/// Two layers belong to one fall when their boxes come this close (metres).
const SAME_FALL_M: f32 = 2.0;
/// How far above the foot the water below may lie and still count as the
/// pool the fall lands in, and how far below it (metres).
const POOL_ABOVE_M: f32 = 10.0;
const POOL_BELOW_M: f32 = 12.0;

/// One layer of a fall: one mesh of a room.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// Its model's place in `LoadedScene::models`, and its mesh's in the model.
    pub model: usize,
    pub mesh: usize,
    pub texture: String,
    /// How fast the texture runs down the sheet (metres a second), from its
    /// scroll and the way its texture is laid on the mesh.
    pub speed: f32,
    /// How many texture lengths (V) one metre down the sheet is.
    pub v_per_m: f32,
    /// By how much its texture's V falls for each metre down the sheet:
    /// `v_per_m`, signed by the way its scroll runs.
    pub flow_v: f32,
    /// The mean brightness of its texture, from 0 to 1 (sRGB), or `None`
    /// when the texture's blocks cannot be read.
    pub brightness: Option<f32>,
}

/// One fall.
#[derive(Clone, Debug, PartialEq)]
pub struct Fall {
    /// Its layers, the one the scroll moves fastest first.
    pub layers: Vec<Layer>,
    /// The middle of its top edge, and of its foot.
    pub top: Vec3,
    pub foot: Vec3,
    /// The horizontal way across the sheet, and half its width (metres).
    pub across: Vec3,
    pub half_width: f32,
    /// The horizontal way the sheet faces, out from the rock behind it.
    pub out: Vec3,
    /// The height of the water it lands in, if any lies below its foot.
    pub pool_y: Option<f32>,
}

impl Fall {
    /// How far the water falls, from the top to where it lands.
    pub fn height(&self) -> f32 {
        (self.top.y - self.landing().y).max(0.1)
    }

    /// Where the fall lands: its foot, at the pool's height when it has one.
    pub fn landing(&self) -> Vec3 {
        Vec3::new(self.foot.x, self.pool_y.unwrap_or(self.foot.y), self.foot.z)
    }
}

/// The falls of an area.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Falls {
    pub falls: Vec<Fall>,
}

/// A wet zone round a fall: a circle on the ground, with how wet its middle
/// is. The height of `at` is the one its wetness rises from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WetZone {
    pub at: Vec3,
    pub radius: f32,
    pub wetness: f32,
}

impl Falls {
    pub fn is_empty(&self) -> bool {
        self.falls.is_empty()
    }

    /// Whether the mesh `mesh` of model `model` is a layer of a fall, and
    /// its rank among its fall's layers (0 the fastest).
    pub fn layer_of(&self, model: usize, mesh: usize) -> Option<usize> {
        self.falls.iter().find_map(|fall| {
            fall.layers
                .iter()
                .position(|layer| layer.model == model && layer.mesh == mesh)
        })
    }

    /// The zones the falls' spray wets: round each foot, as wide as the
    /// fall, and along the sheet's height. Both stand at the landing's
    /// height, so an area whose wetness tapers with height is wettest at
    /// the water.
    pub fn wet_zones(&self) -> Vec<WetZone> {
        self.falls
            .iter()
            .flat_map(|fall| {
                let landing = fall.landing();
                let middle = (fall.top + landing) * 0.5;
                [
                    WetZone {
                        at: landing,
                        radius: fall.half_width * 2.0 + 4.0,
                        wetness: 1.0,
                    },
                    WetZone {
                        at: Vec3::new(middle.x, landing.y, middle.z),
                        radius: fall.half_width + 3.0,
                        wetness: 0.8,
                    },
                ]
            })
            .collect()
    }
}

/// A mesh's triangles in Bevy space, with their UVs.
struct Placed3 {
    positions: Vec<Vec3>,
    uvs: Vec<Vec2>,
    indices: Vec<u32>,
}

fn placed_mesh(scene: &LoadedScene, model: usize, mesh: &asset_odyssey::model::MeshIr) -> Placed3 {
    let placed = &scene.models[model];
    let frame = crate::scene::placement(placed);
    let node = frame * crate::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
    let to_bevy = game_to_bevy();
    Placed3 {
        positions: mesh
            .positions
            .iter()
            .map(|p| to_bevy * node.transform_point3(Vec3::from_array(*p)))
            .collect(),
        uvs: mesh.uv1.iter().map(|uv| Vec2::from_array(*uv)).collect(),
        indices: mesh.indices.clone(),
    }
}

/// What one candidate layer's triangles say: how steep it stands, which
/// way its texture's V runs in the world, and how many V a metre is.
struct Shape {
    normal_y: f32,
    /// The world ways in which V and U grow, area weighted.
    v_way: Vec3,
    u_way: Vec3,
    v_per_m: f32,
    lo: Vec3,
    hi: Vec3,
}

fn shape_of(mesh: &Placed3) -> Option<Shape> {
    let mut area_sum = 0.0;
    let mut normal_y = 0.0;
    let mut v_way = Vec3::ZERO;
    let mut u_way = Vec3::ZERO;
    let mut v_per_m = 0.0;
    let mut lo = Vec3::splat(f32::MAX);
    let mut hi = Vec3::splat(f32::MIN);
    for p in &mesh.positions {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    for tri in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| i as usize);
        let (Some(&pa), Some(&pb), Some(&pc)) = (
            mesh.positions.get(a),
            mesh.positions.get(b),
            mesh.positions.get(c),
        ) else {
            continue;
        };
        let (Some(&ua), Some(&ub), Some(&uc)) = (mesh.uvs.get(a), mesh.uvs.get(b), mesh.uvs.get(c))
        else {
            continue;
        };
        let e1 = pb - pa;
        let e2 = pc - pa;
        let cross = e1.cross(e2);
        let area = 0.5 * cross.length();
        if area < 1e-5 {
            continue;
        }
        let n = cross / (2.0 * area);
        // The world gradient of V on the triangle.
        let d1 = ub - ua;
        let d2 = uc - ua;
        let det = d1.x * d2.y - d1.y * d2.x;
        if det.abs() < 1e-9 {
            continue;
        }
        // Position as a function of UV: dP/dv.
        let dp_dv = (e2 * d1.x - e1 * d2.x) / det;
        let len = dp_dv.length();
        if len < 1e-6 {
            continue;
        }
        let dp_du = (e1 * d2.y - e2 * d1.y) / det;
        area_sum += area;
        normal_y += n.y.abs() * area;
        v_way += dp_dv / len * area;
        u_way += dp_du.normalize_or_zero() * area;
        v_per_m += area / len;
    }
    if area_sum <= 0.0 {
        return None;
    }
    Some(Shape {
        normal_y: normal_y / area_sum,
        v_way: v_way.normalize_or_zero(),
        u_way: u_way.normalize_or_zero(),
        v_per_m: v_per_m / area_sum,
        lo,
        hi,
    })
}

/// Whether a texture carries the water fields of a TXI, which the rest of
/// the water draws.
/// The mean brightness (Rec. 709 luma of its sRGB values, from 0 to 1) of
/// a texture's first level. A block-compressed texture is read from its
/// blocks' two end colours, which hold the block's range.
fn mean_brightness(ir: &asset_odyssey::texture::TextureIr) -> Option<f32> {
    use asset_odyssey::texture::Encoding;
    let data = ir.mips.first()?;
    let luma = |r: f32, g: f32, b: f32| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let rgb565 = |c: u16| {
        let r = f32::from((c >> 11) & 31) / 31.0;
        let g = f32::from((c >> 5) & 63) / 63.0;
        let b = f32::from(c & 31) / 31.0;
        luma(r, g, b)
    };
    let (sum, count) = match ir.encoding {
        Encoding::Rgba8 => data
            .as_chunks::<4>()
            .0
            .iter()
            .fold((0.0, 0usize), |(s, n), px| {
                (
                    s + luma(
                        f32::from(px[0]) / 255.0,
                        f32::from(px[1]) / 255.0,
                        f32::from(px[2]) / 255.0,
                    ),
                    n + 1,
                )
            }),
        Encoding::Bc1 | Encoding::Bc1Holes | Encoding::Bc3 => {
            let (size, colour_at) = if ir.encoding == Encoding::Bc3 {
                (16, 8)
            } else {
                (8, 0)
            };
            data.chunks_exact(size)
                .fold((0.0, 0usize), |(s, n), block| {
                    let c0 = u16::from_le_bytes([block[colour_at], block[colour_at + 1]]);
                    let c1 = u16::from_le_bytes([block[colour_at + 2], block[colour_at + 3]]);
                    (s + 0.5 * (rgb565(c0) + rgb565(c1)), n + 1)
                })
        }
        _ => return None,
    };
    (count > 0).then(|| sum / count as f32)
}

fn has_water_fields(scene: &LoadedScene, texture: &str) -> bool {
    scene
        .textures
        .get(texture)
        .is_some_and(|ir| ir.facts.water_alpha.is_some() && ir.facts.envmap.is_some())
}

/// The falls of `scene`'s rooms. `role` gives what the water map says of a
/// texture: `Some(true)` a fall, `Some(false)` named as something else,
/// `None` not named, which leaves the signals to decide.
pub fn find(scene: &LoadedScene, role: impl Fn(&str) -> Option<bool>) -> Falls {
    let mut candidates: Vec<(Layer, Shape, Placed3)> = Vec::new();
    for room in &scene.rooms {
        let Some(model) = room.model else {
            continue;
        };
        let Some(placed) = scene.models.get(model) else {
            continue;
        };
        for (index, mesh) in placed.ir.meshes.iter().enumerate() {
            let Some(texture) = mesh.texture.as_deref() else {
                continue;
            };
            let named = role(texture);
            let Some(scroll) = mesh.uv_scroll else {
                continue;
            };
            let world = placed_mesh(scene, model, mesh);
            let Some(shape) = shape_of(&world) else {
                continue;
            };
            let speed_v = scroll[1] * UV_PER_SCROLL;
            if shape.normal_y >= STEEP_NORMAL_Y {
                // Flowing water: its speed, for a river's current
                // (`water_files::Liquid::current_mps`).
                info!(
                    "water falls: flowing water {texture}: scroll {scroll:?}, {:.2} m/s along V, {:.2} m/s along U (taking a metre of U as one of V)",
                    speed_v.abs() / shape.v_per_m.max(1e-4),
                    (scroll[0] * UV_PER_SCROLL).abs() / shape.v_per_m.max(1e-4),
                );
            }
            if named == Some(false) {
                continue;
            }
            if named.is_none() && has_water_fields(scene, texture) {
                continue;
            }
            // The texture flows toward lower V when its offset grows, so the
            // water runs along -v_way when the scroll is positive.
            let flow = -shape.v_way * speed_v.signum();
            let runs_down = flow.y < -0.5;
            let steep = shape.normal_y < STEEP_NORMAL_Y;
            let mostly_v = scroll[1].abs() > scroll[0].abs() * 2.0;
            if named.is_none() && !(steep && runs_down && mostly_v) {
                continue;
            }
            let layer = Layer {
                model,
                mesh: index,
                texture: texture.to_ascii_lowercase(),
                speed: speed_v.abs() / shape.v_per_m.max(1e-4),
                v_per_m: shape.v_per_m,
                flow_v: speed_v.signum() * shape.v_per_m,
                brightness: scene.textures.get(texture).and_then(mean_brightness),
            };
            candidates.push((layer, shape, world));
        }
    }
    // Layers whose boxes touch make one fall.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for i in 0..candidates.len() {
        let (lo, hi) = (candidates[i].1.lo, candidates[i].1.hi);
        let near = groups.iter().position(|group| {
            group.iter().any(|&j| {
                let (jl, jh) = (candidates[j].1.lo, candidates[j].1.hi);
                (lo - SAME_FALL_M).cmple(jh).all() && (hi + SAME_FALL_M).cmpge(jl).all()
            })
        });
        match near {
            Some(g) => groups[g].push(i),
            None => groups.push(vec![i]),
        }
    }
    let water = water_triangles(scene);
    let mut falls = Vec::new();
    for group in groups {
        let mut points = Vec::new();
        let mut normal_sum = Vec3::ZERO;
        let mut u_sum = Vec3::ZERO;
        for &i in &group {
            // Two layers may lay their texture with U running opposite
            // ways, as the Grove's two sheets on Dantooine do, so each U
            // is turned to agree with the first before they are summed.
            let u = candidates[i].1.u_way;
            let first = candidates[group[0]].1.u_way;
            u_sum += if u.dot(first) < 0.0 { -u } else { u };
            let world = &candidates[i].2;
            points.extend_from_slice(&world.positions);
            for tri in world.indices.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| world.positions.get(i as usize).copied());
                if let (Some(a), Some(b), Some(c)) = (a, b, c) {
                    normal_sum += (b - a).cross(c - a);
                }
            }
        }
        if points.is_empty() {
            continue;
        }
        let top_y = points.iter().map(|p| p.y).fold(f32::MIN, f32::max);
        let foot_y = points.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let height = top_y - foot_y;
        let band = (height * 0.08).max(0.5);
        let mean_of = |keep: &dyn Fn(&Vec3) -> bool| {
            let kept: Vec<Vec3> = points.iter().copied().filter(|p| keep(p)).collect();
            kept.iter().copied().sum::<Vec3>() / kept.len().max(1) as f32
        };
        let top = mean_of(&|p| p.y > top_y - band);
        let foot = mean_of(&|p| p.y < foot_y + band);
        // The way across is the horizontal spread of the points, the long
        // way of their covariance.
        let middle = points.iter().copied().sum::<Vec3>() / points.len() as f32;
        let (mut xx, mut xz, mut zz) = (0.0f32, 0.0f32, 0.0f32);
        for p in &points {
            let d = *p - middle;
            xx += d.x * d.x;
            xz += d.x * d.z;
            zz += d.z * d.z;
        }
        let angle = 0.5 * (2.0 * xz).atan2(xx - zz);
        // The texture's U runs across the sheet; the points' spread is the
        // fallback for a texture laid any other way.
        let u_flat = Vec3::new(u_sum.x, 0.0, u_sum.z);
        let across = if u_flat.length_squared() > 1e-4 {
            u_flat.normalize()
        } else {
            Vec3::new(angle.cos(), 0.0, angle.sin())
        };
        // The top's and the foot's middles across are halfway between their
        // outermost points, not their mean, which a band with more points on
        // one side would pull aside.
        let centred = |mean: Vec3, keep: &dyn Fn(&Vec3) -> bool| {
            let (lo, hi) = (points.iter())
                .filter(|p| keep(p))
                .map(|p| p.dot(across))
                .fold((f32::MAX, f32::MIN), |(lo, hi), d| (lo.min(d), hi.max(d)));
            if lo > hi {
                mean
            } else {
                mean + across * ((lo + hi) * 0.5 - mean.dot(across))
            }
        };
        let top = centred(top, &|p| p.y > top_y - band);
        let foot = centred(foot, &|p| p.y < foot_y + band);
        // The width is measured from the sheet's middle at each height, on
        // the line from the middle of its top to the middle of its foot, so
        // a sheet that runs aslant is not taken for a wide one.
        let middle_at = |y: f32| top + (foot - top) * ((top.y - y) / (top.y - foot.y).max(0.1));
        let spread = points
            .iter()
            .map(|p| (*p - middle_at(p.y)).dot(across))
            .fold((f32::MAX, f32::MIN), |(lo, hi), d| (lo.min(d), hi.max(d)));
        let half_width = ((spread.1 - spread.0) * 0.5).max(0.5);
        let mut out = Vec3::new(normal_sum.x, 0.0, normal_sum.z);
        out -= across * out.dot(across);
        let out = if out.length_squared() > 1e-6 {
            out.normalize()
        } else {
            across.cross(Vec3::Y)
        };
        let pool_y = pool_below(&water, foot).filter(|y| *y < top.y - 1.0);
        // A sheet that dives under the water lands where it meets it.
        let foot = match pool_y {
            Some(y) if y > foot.y => top + (foot - top) * ((top.y - y) / (top.y - foot.y).max(0.1)),
            _ => foot,
        };
        let mut layers: Vec<Layer> = group.iter().map(|&i| candidates[i].0.clone()).collect();
        layers.sort_by(|a, b| b.speed.total_cmp(&a.speed));
        layers.truncate(MAX_LAYERS);
        falls.push(Fall {
            layers,
            top,
            foot,
            across,
            half_width,
            out,
            pool_y,
        });
    }
    falls.truncate(MAX_FALLS);
    Falls { falls }
}

/// The triangles of the rooms' water with the TXI's water fields that lie
/// flat or do not scroll: the bodies a fall may land in.
fn water_triangles(scene: &LoadedScene) -> Vec<[Vec3; 3]> {
    let mut out = Vec::new();
    for room in &scene.rooms {
        let Some(model) = room.model else {
            continue;
        };
        let Some(placed) = scene.models.get(model) else {
            continue;
        };
        for mesh in &placed.ir.meshes {
            let Some(texture) = mesh.texture.as_deref() else {
                continue;
            };
            if !has_water_fields(scene, texture) {
                continue;
            }
            // Flowing water scrolls too, so a scrolling face counts when it
            // lies flat; a steep one is a fall.
            let world = placed_mesh(scene, model, mesh);
            for tri in world.indices.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| world.positions.get(i as usize).copied());
                if let (Some(a), Some(b), Some(c)) = (a, b, c) {
                    let up = (b - a).cross(c - a).normalize_or_zero().y.abs();
                    if mesh.uv_scroll.is_none() || up >= STEEP_NORMAL_Y {
                        out.push([a, b, c]);
                    }
                }
            }
        }
    }
    out
}

/// The height of the water straight under `foot`, the highest within
/// `POOL_ABOVE_M` above it and `POOL_BELOW_M` below it. When no water lies
/// straight under it, the nearest water within a few metres counts.
fn pool_below(water: &[[Vec3; 3]], foot: Vec3) -> Option<f32> {
    let lo = foot.y - POOL_BELOW_M;
    let hi = foot.y + POOL_ABOVE_M;
    let at = Vec2::new(foot.x, foot.z);
    let mut best: Option<f32> = None;
    let mut near: Option<(f32, f32)> = None;
    for tri in water {
        let p = tri.map(|v| Vec2::new(v.x, v.z));
        let mid_y = (tri[0].y + tri[1].y + tri[2].y) / 3.0;
        if mid_y < lo || mid_y > hi {
            continue;
        }
        if let Some(y) = height_in(tri, &p, at) {
            best = Some(best.map_or(y, |b: f32| b.max(y)));
        } else {
            let centre = (p[0] + p[1] + p[2]) / 3.0;
            let d = centre.distance(at);
            if d < 8.0 && near.is_none_or(|(nd, _)| d < nd) {
                near = Some((d, mid_y));
            }
        }
    }
    best.or(near.map(|(_, y)| y))
}

fn height_in(tri: &[Vec3; 3], p: &[Vec2; 3], at: Vec2) -> Option<f32> {
    let v0 = p[1] - p[0];
    let v1 = p[2] - p[0];
    let v2 = at - p[0];
    let den = v0.x * v1.y - v1.x * v0.y;
    if den.abs() < 1e-9 {
        return None;
    }
    let b = (v2.x * v1.y - v1.x * v2.y) / den;
    let c = (v0.x * v2.y - v2.x * v0.y) / den;
    let a = 1.0 - b - c;
    (a >= 0.0 && b >= 0.0 && c >= 0.0).then(|| a * tri[0].y + b * tri[1].y + c * tri[2].y)
}

/// The shape of a fall's own body (`body_mesh`), drawn in place of each of
/// its original flat layers under Enhanced lighting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyShape {
    /// How thick the outer layer's body is, front to back (metres): at the
    /// lip and at the foot.
    pub depth_m: [f32; 2],
    /// How much wider than the original the body is at the foot, as a
    /// share of its width at the lip.
    pub spread: f32,
    /// How fast the water leaves the lip outward (metres a second), and
    /// the furthest out from the cliff its arc carries it (metres).
    pub arc_speed: f32,
    pub arc_most_m: f32,
    /// How far behind the lip the body reaches over the water above it, to
    /// join it (metres), and how far under the water below it the body
    /// sinks (metres).
    pub tongue_m: f32,
    pub sink_m: f32,
    /// The core's width and thickness against the outer layer's.
    pub core_width: f32,
    pub core_depth: f32,
}

/// One closed body of water for layer `rank` of fall `fall` (of `layers`
/// layers), in the place of its original flat mesh `part`, whose vertices
/// `to_bevy` places in Bevy space. The body is returned in `part`'s own
/// space, with `part`'s texture and lightmap.
///
/// The body follows the original sheet's own curve: at each height its back
/// lies where the original crosses that level, and it is as wide as the
/// original there. Over that, the water leaves the lip on a ballistic arc
/// that carries it further out, at most `arc_most_m`. The body's
/// cross-section is a lens: spreading as it falls, and as thick as
/// `depth_m` says in the middle, thinning to an edge at the sides. A short
/// tongue reaches back over the water above the lip, and the foot sinks
/// under the water below. Its texture runs down the body as it ran down the
/// original (`Layer::flow_v`), and its lightmap is read from the original
/// at the nearest place on it.
pub fn body_mesh(
    fall: &Fall,
    rank: usize,
    shape: &BodyShape,
    part: &asset_odyssey::model::MeshIr,
    to_bevy: Mat4,
) -> asset_odyssey::model::MeshIr {
    const SIDES: usize = 48;
    const STEP_M: f32 = 0.25;
    const TONGUE_ROWS: usize = 7;
    const APRON_ROWS: usize = 7;
    let layers = fall.layers.len().max(1);
    let core = rank + 1 >= layers && layers > 1;
    let (width_k, depth_k) = if core {
        (shape.core_width, shape.core_depth)
    } else {
        (1.0, 1.0)
    };
    let flow_v = fall.layers.get(rank).map_or(0.1, |l| l.flow_v);
    let world: Vec<Vec3> = (part.positions.iter())
        .map(|p| to_bevy.transform_point3(Vec3::from_array(*p)))
        .collect();
    // The original texture's span across.
    let (u_lo, u_hi) = (part.uv1.iter()).fold((f32::MAX, f32::MIN), |(lo, hi), uv| {
        (lo.min(uv[0]), hi.max(uv[0]))
    });
    let (u_lo, u_hi) = if u_lo < u_hi {
        (u_lo, u_hi)
    } else {
        (0.0, 1.0)
    };
    let top_y = world.iter().map(|p| p.y).fold(f32::MIN, f32::max);

    let height = fall.height();
    let top = fall.top;
    // The inner core plunges straight below the waterline to anchor the fall;
    // the outer curtain drops to the waterline and flares forward into a
    // churning white-water surge collar.
    let drop = if core { height + shape.sink_m } else { height };
    // The original sheet's middle and half width at each height: where its
    // triangles cross the level, in the frame of the fall's top (across,
    // out), so the body follows the original's own curve and stays out of
    // the rock round it.
    let tris: Vec<[Vec3; 3]> = (part.indices.as_chunks::<3>().0.iter())
        .filter(|t| t.iter().all(|&i| (i as usize) < world.len()))
        .map(|t| t.map(|i| world[i as usize]))
        .collect();
    let section = |y: f32| -> Option<(f32, f32, f32)> {
        let mut lo = f32::MAX;
        let mut hi = f32::MIN;
        let mut out_sum = 0.0;
        let mut n = 0;
        for t in &tris {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                if (a.y - y) * (b.y - y) > 0.0 || (a.y - b.y).abs() < 1e-5 {
                    continue;
                }
                let p = a + (b - a) * ((y - a.y) / (b.y - a.y));
                let d = p - top;
                lo = lo.min(d.dot(fall.across));
                hi = hi.max(d.dot(fall.across));
                out_sum += d.dot(fall.out);
                n += 1;
            }
        }
        (n > 0).then(|| {
            (
                (lo + hi) * 0.5,
                ((hi - lo) * 0.5).max(0.3),
                out_sum / n as f32,
            )
        })
    };
    let g = 9.81;
    let t0 = (2.0 * 0.22f32 / g).sqrt();
    let arc = |below: f32| {
        let t = ((2.0 * (below.max(0.0) + 0.22) / g).sqrt() - t0).max(0.0);
        let most = shape.arc_most_m.max(0.01);
        most * (1.0 - (-shape.arc_speed * t / most).exp())
    };
    // Rows down the body: the tongue behind the lip, then about every
    // STEP_M of the drop, closer near the lip.
    let n = (drop / STEP_M).ceil().max(2.0) as usize;
    let lowest = world.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    let mut sections: Vec<(f32, (f32, f32, f32))> = Vec::new();
    let mut last = section(top_y - 0.05).unwrap_or((0.0, fall.half_width, 0.0));
    for i in 0..=n {
        let s = i as f32 / n as f32;
        let below = drop * s * (0.4 + 0.6 * s);
        let y = (top.y - below).clamp(lowest + 0.05, top_y - 0.05);
        if let Some(found) = section(y) {
            last = found;
        }
        sections.push((below, last));
    }
    // Smoothed cleanly along the spine so the body follows the original's
    // macro curve with no 2004 polygon crease or horizontal normal kink,
    // without pulling back into the cliff rock behind it.
    let mut smooth: Vec<(f32, f32, f32)> = sections.iter().map(|&(_, b)| b).collect();
    let orig_o: Vec<f32> = smooth.iter().map(|b| b.2).collect();
    for _ in 0..8 {
        let prev = smooth.clone();
        for i in 1..smooth.len().saturating_sub(1) {
            let a = prev[i - 1].0 * 0.25 + prev[i].0 * 0.5 + prev[i + 1].0 * 0.25;
            let w = prev[i - 1].1 * 0.25 + prev[i].1 * 0.5 + prev[i + 1].1 * 0.25;
            let o = (prev[i - 1].2 * 0.25 + prev[i].2 * 0.5 + prev[i + 1].2 * 0.25).max(orig_o[i]);
            smooth[i] = (a, w, o);
        }
    }
    let mut rows: Vec<(Vec3, f32, f32, f32, f32)> = Vec::new(); // centre, half width, half depth, below, apron_t
    let (a0, w0, o0) = smooth[0];
    let d0 = shape.depth_m[0] * depth_k * 0.5;
    // Over the lip the water stands above the rock's edge, as water over a
    // weir does. Keep the inner core tucked neatly beneath the outer lip so
    // it never peeks above the crest.
    let rise = d0 * if core { 0.72 } else { 1.05 };
    let tongue = shape.tongue_m * if core { 0.72 } else { 1.0 };
    for j in 0..TONGUE_ROWS {
        let back = tongue * (1.0 - j as f32 / TONGUE_ROWS as f32);
        let t_lip = j as f32 / TONGUE_ROWS as f32;
        // Slope the upstream tongue gently downward behind the weir crest so
        // the rounded crest is always the highest silhouette from below and
        // the back edge never peeks above the lip against the sky.
        let back_drop = 0.22 * (1.0 - t_lip).powi(2);
        let centre =
            top + fall.across * a0 + fall.out * (o0 + d0 - back) + Vec3::Y * (rise - back_drop);
        rows.push((
            centre,
            w0 * width_k * (0.90 + 0.10 * t_lip),
            d0 * (0.65 + 0.35 * t_lip),
            0.0,
            0.0,
        ));
    }
    for (&(below, _), &(a, w, o)) in sections.iter().zip(&smooth) {
        let share = (below / height.max(0.1)).min(1.0);
        let d = (shape.depth_m[0] + (shape.depth_m[1] - shape.depth_m[0]) * share.powf(0.7))
            * depth_k
            * 0.5;
        let w = w * width_k * (1.0 + shape.spread * share);
        let lift = rise * (1.0 - (below / 1.1).clamp(0.0, 1.0)).powi(2);
        // Gentle outward ski-jump bend over the last 1.2 m of the outer
        // curtain so it curves smoothly into the impact surge collar.
        let pre_flare = if core {
            0.0
        } else {
            let u = ((below - (height - 1.2)) / 1.2).clamp(0.0, 1.0);
            0.32 * u * u * (3.0 - 2.0 * u)
        };
        let centre = top + fall.across * a + fall.out * (o + d + arc(below) + pre_flare)
            - Vec3::Y * (below - lift);
        rows.push((centre, w, d, below, 0.0));
    }
    // Round the weir lip bend smoothly across the join between the upstream
    // tongue and the upper falling rows so the crest curves like glassy water
    // accelerating over a weir with no flat shelf or sharp fold, while never
    // pulling falling rows backward into the cliff rock behind them.
    let bend_end = (TONGUE_ROWS + 5).min(rows.len().saturating_sub(1));
    let orig_out: Vec<f32> = rows.iter().map(|r| r.0.dot(fall.out)).collect();
    for _ in 0..4 {
        let prev = rows.clone();
        for r in 1..bend_end {
            let mut c = prev[r - 1].0 * 0.25 + prev[r].0 * 0.5 + prev[r + 1].0 * 0.25;
            if r >= TONGUE_ROWS {
                let pull = orig_out[r] - c.dot(fall.out);
                if pull > 0.0 {
                    c += fall.out * pull;
                }
            }
            rows[r].0 = c;
            rows[r].2 = prev[r - 1].2 * 0.25 + prev[r].2 * 0.5 + prev[r + 1].2 * 0.25;
        }
    }
    let last_row = *rows.last().expect("at least one body row");
    if !core {
        for j in 1..=APRON_ROWS {
            let t = j as f32 / APRON_ROWS as f32;
            rows.push((last_row.0, last_row.1, last_row.2, height, t));
        }
    }
    let mut out = part.clone();
    out.positions.clear();
    out.normals.clear();
    out.uv1.clear();
    out.uv2.clear();
    out.indices.clear();
    out.dangly = None;
    out.skin = None;
    let to_local = to_bevy.inverse();
    let lip_row = TONGUE_ROWS;
    let apron_reach =
        if fall.pool_y.is_some() { 2.25 } else { 1.20 } * (fall.half_width / 4.5).clamp(0.75, 1.25);
    let mut world_points: Vec<Vec3> = Vec::with_capacity(rows.len() * (SIDES + 1));
    let mut u_coords: Vec<f32> = Vec::with_capacity(rows.len() * (SIDES + 1));
    for (r, &(centre, w, d, below, apron_t)) in rows.iter().enumerate() {
        let share = (below / height.max(0.1)).clamp(0.0, 1.0);
        let tongue_t = if r < TONGUE_ROWS {
            r as f32 / TONGUE_ROWS as f32
        } else {
            1.0
        };
        for k in 0..=SIDES {
            let theta = k as f32 / SIDES as f32 * std::f32::consts::TAU;
            let (sin, cos) = theta.sin_cos();
            let u = 0.5 - 0.5 * cos;
            // A lens with organic vertical plunging columns across the front
            // face so the body reads as thick sculpted water, not a flat card.
            let bulge = sin.signum() * sin.abs().powf(0.8);
            let front = sin.max(0.0);
            let back = (-sin).max(0.0);
            let rib = 1.0
                + front
                    * (0.24
                        * (u * 3.0 * std::f32::consts::TAU + 0.7 + rank as f32 * 1.9).sin()
                        * (0.25 + 0.75 * share)
                        + 0.14
                            * (u * 5.0 * std::f32::consts::TAU - 0.4 + rank as f32 * 2.7).cos()
                            * share);
            // Natural uneven weir crest contour across the full width (using
            // linear `cos` so undulations stay even across both left and right
            // halves) and gently dipping into the rocky banks at both ends.
            let lip_t = (1.0 - (below / 2.2).clamp(0.0, 1.0)).powi(2) * (0.35 + 0.65 * tongue_t);
            let bank_taper = (1.0 - cos.powi(4)).clamp(0.0, 1.0);
            let weir_wave = 0.16 * (cos * 3.8 + 0.6).sin()
                + 0.11 * (cos * 8.2 - 1.1).cos()
                + 0.06 * (cos * 14.5 + 0.5).sin();
            let lip_y =
                lip_t * (weir_wave * (0.30 + 0.70 * bank_taper) - 0.28 * (1.0 - bank_taper));
            let lip_out = lip_t
                * front
                * bank_taper
                * (0.10 * (cos * 4.5 - 0.6).cos() + 0.06 * (cos * 10.5 + 1.2).sin());
            let mut p = centre
                + fall.across * (w * cos)
                + fall.out * (d * bulge * rib + lip_out)
                + Vec3::Y * lip_y;
            if apron_t > 0.0 {
                // Organic lobed reach across the foot so the surge collar is
                // never a straight horizontal bar.
                let lobe = 1.0
                    + 0.24 * (u * 3.0 * std::f32::consts::TAU + 0.6).sin()
                    + 0.14 * (u * 5.0 * std::f32::consts::TAU - 1.1).cos();
                let out_push = apron_reach
                    * apron_t.powf(0.85)
                    * (0.28 + 0.72 * front.powf(0.7))
                    * (1.0 - back)
                    * lobe;
                let side_push = 0.16 * apron_reach * apron_t * cos * (1.0 - back);
                let crest_swell = 0.32
                    * (apron_t * std::f32::consts::PI).sin()
                    * (1.0 - 0.6 * apron_t)
                    * (0.35 + 0.65 * front);
                let edge_dip = -0.16 * apron_t * apron_t * (1.0 - back);
                let back_sink = -shape.sink_m * apron_t * back;
                p += fall.out * out_push
                    + fall.across * side_push
                    + Vec3::Y * (crest_swell + edge_dip + back_sink);
            }
            world_points.push(p);
            u_coords.push(u_lo + (u_hi - u_lo) * u);
        }
    }
    let ring = SIDES + 1;
    // Measure exact signed arc length along the front centreline from the lip
    // backward across the upstream tongue (negative) and forward down the fall
    // and out across the surge collar (positive).
    let front_k = SIDES / 4;
    let mut lengths = vec![0.0f32; rows.len()];
    let mut along = 0.0f32;
    for r in (0..lip_row).rev() {
        along -= world_points[r * ring + front_k].distance(world_points[(r + 1) * ring + front_k]);
        lengths[r] = along;
    }
    along = 0.0;
    for r in lip_row + 1..rows.len() {
        along += world_points[r * ring + front_k].distance(world_points[(r - 1) * ring + front_k]);
        lengths[r] = along;
    }
    for r in 0..rows.len() {
        for k in 0..=SIDES {
            out.uv1.push([u_coords[r * ring + k], -flow_v * lengths[r]]);
        }
    }
    let normal_at = |r: usize, k: usize| {
        let at = |r: usize, k: usize| world_points[r * ring + k];
        let r0 = r.saturating_sub(1);
        let r1 = (r + 1).min(rows.len() - 1);
        let k0 = if k == 0 { SIDES - 1 } else { k - 1 };
        let k1 = if k == SIDES { 1 } else { k + 1 };
        let down = at(r1, k) - at(r0, k);
        let around = at(r, k1) - at(r, k0);
        let n = around.cross(down).normalize_or_zero();
        // Outward from the body's centre line, shifted downward on the
        // horizontal surge collar so its top surface points upward.
        let ref_centre = if rows[r].4 > 0.0 {
            rows[r].0 - Vec3::Y * 0.85
        } else {
            rows[r].0
        };
        let from_centre = at(r, k) - ref_centre;
        if n.dot(from_centre) < 0.0 { -n } else { n }
    };
    let normal_to_local = to_local.inverse().transpose();
    let mut world_normals: Vec<Vec3> = Vec::with_capacity(world_points.len());
    for r in 0..rows.len() {
        for k in 0..=SIDES {
            let p = world_points[r * ring + k];
            let wn = normal_at(r, k);
            world_normals.push(wn);
            out.positions.push(to_local.transform_point3(p).to_array());
            let n = normal_to_local.transform_vector3(wn).normalize_or_zero();
            out.normals.push(n.to_array());
        }
    }
    // The lightmap at the nearest place on the original.
    if part.uv2.len() == part.positions.len() {
        let tris: Vec<[usize; 3]> = (part.indices.as_chunks::<3>().0.iter())
            .map(|t| t.map(|i| i as usize))
            .filter(|t| t.iter().all(|&i| i < world.len()))
            .collect();
        for p in &world_points {
            let mut best = (f32::MAX, [0.0f32; 2]);
            for t in &tris {
                let (q, bary) = closest_on_triangle(*p, world[t[0]], world[t[1]], world[t[2]]);
                let d = q.distance_squared(*p);
                if d < best.0 {
                    let uv = |i: usize| Vec2::from_array(part.uv2[t[i]]);
                    best = (
                        d,
                        (uv(0) * bary.x + uv(1) * bary.y + uv(2) * bary.z).to_array(),
                    );
                }
            }
            out.uv2.push(best.1);
        }
    }
    // Emit triangles with verified outward CCW winding so backface culling
    // draws only the outer water surface from every angle.
    let flip = to_bevy.determinant() < 0.0;
    for r in 0..rows.len() - 1 {
        for k in 0..SIDES {
            let a = (r * ring + k) as u32;
            let b = (r * ring + k + 1) as u32;
            let c = ((r + 1) * ring + k) as u32;
            let d = ((r + 1) * ring + k + 1) as u32;
            let pa = world_points[a as usize];
            let pb = world_points[b as usize];
            let pc = world_points[c as usize];
            let wn = (world_normals[a as usize] + world_normals[d as usize]).normalize_or_zero();
            let ccw_out = ((pb - pa).cross(pc - pa).dot(wn) >= 0.0) ^ flip;
            if ccw_out {
                out.indices.extend_from_slice(&[a, b, c, b, d, c]);
            } else {
                out.indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
    }
    out
}

/// The point of triangle `a`, `b`, `c` nearest `p`, and its barycentric
/// weights.
fn closest_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, Vec3) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, Vec3::X);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, Vec3::Y);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, Vec3::new(1.0 - v, v, 0.0));
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, Vec3::Z);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, Vec3::new(1.0 - w, 0.0, w));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, Vec3::new(0.0, 1.0 - w, w));
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, Vec3::new(1.0 - v - w, v, w))
}
