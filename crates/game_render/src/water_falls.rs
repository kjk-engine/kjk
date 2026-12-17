//! The falls of an area, found while it loads, and what the water system
//! draws for them: the sheets' numbers for the main shader
//! (`odyssey_water_fall.wesl`), the mist and spray at each fall's foot
//! (`kjk_game::gpu_particles`), and the denser air there (the fog grid's
//! pockets).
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
use bevy::render::render_resource::ShaderType;
use bevy::render::storage::ShaderBuffer;

use kjk_game::scene::game_to_bevy;
use kjk_game::viewer::LoadedScene;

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

/// A wet zone round a fall: a circle on the ground, with how wet its middle is.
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
    /// fall, and along the sheet's height.
    pub fn wet_zones(&self) -> Vec<WetZone> {
        self.falls
            .iter()
            .flat_map(|fall| {
                let landing = fall.landing();
                [
                    WetZone {
                        at: landing,
                        radius: fall.half_width * 2.0 + 4.0,
                        wetness: 1.0,
                    },
                    WetZone {
                        at: (fall.top + landing) * 0.5,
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
    let frame = kjk_game::scene::placement(placed);
    let node = frame * kjk_game::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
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
            if named == Some(false) {
                continue;
            }
            let Some(scroll) = mesh.uv_scroll else {
                continue;
            };
            if named.is_none() && has_water_fields(scene, texture) {
                continue;
            }
            let world = placed_mesh(scene, model, mesh);
            let Some(shape) = shape_of(&world) else {
                continue;
            };
            let speed_v = scroll[1] * UV_PER_SCROLL;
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
            u_sum += candidates[i].1.u_way;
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
        let spread = points
            .iter()
            .map(|p| (*p - middle).dot(across))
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

/// The triangles of the rooms' water with the TXI's water fields: the
/// bodies a fall may land in.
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
            if !has_water_fields(scene, texture) || mesh.uv_scroll.is_some() {
                continue;
            }
            let world = placed_mesh(scene, model, mesh);
            for tri in world.indices.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| world.positions.get(i as usize).copied());
                if let (Some(a), Some(b), Some(c)) = (a, b, c) {
                    out.push([a, b, c]);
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

/// How the falls look, from the `[fall]` table of the game-wide water map
/// (`water/materials.toml`) under the area's water file's
/// (`water/<area>.toml`). A missing number keeps its default.
#[derive(Clone, Debug, PartialEq)]
pub struct FallLook {
    /// How strongly the streaks bend the sheet's normal, and how wide one
    /// streak is (metres).
    pub streaks: f32,
    pub streak_width_m: f32,
    /// How much of gravity's pull speeds the water up as it falls (1 is
    /// free fall).
    pub gravity: f32,
    /// The share of the sheet's width at each side that tears apart.
    pub torn_edges: f32,
    /// How far the core bends what is behind it, as a share of the screen.
    pub refraction: f32,
    /// The colour of the clear water in the sheet's core (linear), and how
    /// much of the scene behind the core hides.
    pub core_colour: Vec3,
    pub core_opacity: f32,
    /// How bright the white water is against the original texture's.
    pub foam_gain: f32,
    /// How glossy the water is, from 0 (matte) to 1.
    pub gloss: f32,
    /// The boiling foam round each foot: its reach (metres), its strength,
    /// and the size of its cells (metres).
    pub foot_foam_m: f32,
    pub foot_foam: f32,
    pub boil_m: f32,
    /// The rings that spread from each foot: their speed (metres a
    /// second), their wavelength and reach (metres), and their strength.
    pub ring_speed: f32,
    pub ring_wavelength_m: f32,
    pub ring_reach_m: f32,
    pub rings: f32,
    /// The mist at each foot: how many puffs per metre of the foot's width,
    /// their size at birth and death (metres), their opacity, how fast they
    /// rise (metres a second), how long they live and their colour.
    pub mist_per_m: f32,
    pub mist_size_m: [f32; 2],
    pub mist_opacity: f32,
    pub mist_rise: f32,
    pub mist_life_s: f32,
    pub mist_colour: Vec3,
    /// The share of the mist's and spray's colour they show whatever the
    /// light, as KOTOR's own mist is drawn unlit.
    pub mist_own_light: f32,
    /// The mist drawn where each replaced original emitter stood
    /// (`replace_emitters`): how many puffs each draws (0 draws none), how
    /// much larger than the original's its puffs are, and their opacity.
    /// The puffs live as long as the original's and rise at `mist_rise`.
    pub in_place_puffs: f32,
    pub in_place_size: f32,
    pub in_place_opacity: f32,
    /// The largest such a puff grows (metres), so puffs near the gorge's
    /// walls do not reach over them.
    pub in_place_most_m: f32,
    /// The largest such a puff grows as a share of its fall's width, so a
    /// narrow fall's puffs stay smaller. The smaller of the two caps holds.
    pub in_place_most_share: f32,
    /// How far across from the fall's middle that mist may be born, as a
    /// share of the fall's half width, before `in_place_inset_m`.
    pub in_place_reach: f32,
    /// How much higher (metres) the mist at an emitter by a fall's top
    /// stands than the original, and how much more opaque it is.
    pub in_place_top_lift_m: f32,
    pub in_place_top_gain: f32,
    /// How much nearer to the fall's middle (metres) the mist at the
    /// original emitters' places is held than 90% of its half width.
    pub in_place_inset_m: f32,
    /// Faint wisps that drift in the air in front of each foot: how many per
    /// metre of the foot's width (0 draws none), how far out from the
    /// landing line they stand (metres, nearest and furthest), their size at
    /// birth and death (metres), their opacity and how long they live.
    pub haze_per_m: f32,
    pub haze_out_m: [f32; 2],
    pub haze_size_m: [f32; 2],
    pub haze_opacity: f32,
    pub haze_life_s: f32,
    /// The spray at each foot: drops per metre of the foot's width, how
    /// fast they are thrown (metres a second), how big a drop is (metres),
    /// how opaque and how long it lives.
    pub spray_per_m: f32,
    pub spray_speed: f32,
    pub spray_size_m: f32,
    pub spray_opacity: f32,
    pub spray_life_s: f32,
    /// The share of that spray a fall throws when it lands on rock, with no
    /// pool below it. Such spray is also finer and stays nearer the impact:
    /// its drops are half as big, thrown at 60% of the speed, and spread
    /// 1.5 times as wide.
    pub spray_on_rock: f32,
    /// The denser air round each foot: its reach and height (metres), and
    /// the density it adds at its middle, per metre.
    pub air_radius_m: f32,
    pub air_height_m: f32,
    pub air_density: f32,
    /// The textures of the original emitters that the falls' mist takes
    /// the place of, and how near a fall's foot or top (metres) such an
    /// emitter must stand to be left out. Under Classic lighting every
    /// emitter stays.
    pub replace_emitters: Vec<String>,
    pub replace_reach_m: f32,
}

impl Default for FallLook {
    fn default() -> FallLook {
        FallLook {
            streaks: 0.8,
            streak_width_m: 0.25,
            gravity: 0.6,
            torn_edges: 0.18,
            refraction: 0.02,
            core_colour: Vec3::new(0.035, 0.075, 0.07),
            core_opacity: 0.6,
            foam_gain: 1.0,
            gloss: 0.6,
            foot_foam_m: 4.0,
            foot_foam: 1.0,
            boil_m: 0.6,
            ring_speed: 1.8,
            ring_wavelength_m: 0.7,
            ring_reach_m: 9.0,
            rings: 0.5,
            mist_per_m: 18.0,
            mist_size_m: [1.4, 4.0],
            mist_opacity: 0.2,
            mist_rise: 0.45,
            mist_life_s: 7.0,
            mist_colour: Vec3::new(0.55, 0.63, 0.65),
            mist_own_light: 0.7,
            in_place_puffs: 0.0,
            in_place_size: 1.0,
            in_place_opacity: 0.3,
            in_place_most_m: 100.0,
            in_place_most_share: 100.0,
            in_place_reach: 0.9,
            in_place_top_lift_m: 0.0,
            in_place_top_gain: 1.0,
            in_place_inset_m: 0.0,
            haze_per_m: 0.0,
            haze_out_m: [3.0, 8.0],
            haze_size_m: [3.0, 6.0],
            haze_opacity: 0.06,
            haze_life_s: 12.0,
            spray_per_m: 160.0,
            spray_speed: 4.0,
            spray_size_m: 0.02,
            spray_opacity: 0.45,
            spray_life_s: 1.3,
            spray_on_rock: 1.0,
            air_radius_m: 9.0,
            air_height_m: 5.0,
            air_density: 0.03,
            replace_emitters: Vec::new(),
            replace_reach_m: 8.0,
        }
    }
}

impl FallLook {
    /// The look with `table`'s numbers over it.
    fn over(mut self, table: &toml_edit::Table) -> FallLook {
        let n = |key: &str, into: &mut f32| {
            if let Some(v) = kjk_game::look_file::number(table, key) {
                *into = v;
            }
        };
        let v3 = |key: &str, into: &mut Vec3| {
            if let Some(v) = kjk_game::look_file::vec3(table, key) {
                *into = Vec3::from_array(v);
            }
        };
        n("streaks", &mut self.streaks);
        n("streak_width_m", &mut self.streak_width_m);
        n("gravity", &mut self.gravity);
        n("torn_edges", &mut self.torn_edges);
        n("refraction", &mut self.refraction);
        v3("core_colour", &mut self.core_colour);
        n("core_opacity", &mut self.core_opacity);
        n("foam_gain", &mut self.foam_gain);
        n("gloss", &mut self.gloss);
        n("foot_foam_m", &mut self.foot_foam_m);
        n("foot_foam", &mut self.foot_foam);
        n("boil_m", &mut self.boil_m);
        n("ring_speed", &mut self.ring_speed);
        n("ring_wavelength_m", &mut self.ring_wavelength_m);
        n("ring_reach_m", &mut self.ring_reach_m);
        n("rings", &mut self.rings);
        n("mist_per_m", &mut self.mist_per_m);
        n("mist_size_m", &mut self.mist_size_m[0]);
        n("mist_size_end_m", &mut self.mist_size_m[1]);
        n("mist_opacity", &mut self.mist_opacity);
        n("mist_rise", &mut self.mist_rise);
        n("mist_life_s", &mut self.mist_life_s);
        v3("mist_colour", &mut self.mist_colour);
        n("mist_own_light", &mut self.mist_own_light);
        n("in_place_puffs", &mut self.in_place_puffs);
        n("in_place_size", &mut self.in_place_size);
        n("in_place_opacity", &mut self.in_place_opacity);
        n("in_place_most_m", &mut self.in_place_most_m);
        n("in_place_most_share", &mut self.in_place_most_share);
        n("in_place_reach", &mut self.in_place_reach);
        n("in_place_top_lift_m", &mut self.in_place_top_lift_m);
        n("in_place_top_gain", &mut self.in_place_top_gain);
        n("in_place_inset_m", &mut self.in_place_inset_m);
        n("haze_per_m", &mut self.haze_per_m);
        n("haze_near_m", &mut self.haze_out_m[0]);
        n("haze_far_m", &mut self.haze_out_m[1]);
        n("haze_size_m", &mut self.haze_size_m[0]);
        n("haze_size_end_m", &mut self.haze_size_m[1]);
        n("haze_opacity", &mut self.haze_opacity);
        n("haze_life_s", &mut self.haze_life_s);
        n("spray_per_m", &mut self.spray_per_m);
        n("spray_speed", &mut self.spray_speed);
        n("spray_size_m", &mut self.spray_size_m);
        n("spray_opacity", &mut self.spray_opacity);
        n("spray_life_s", &mut self.spray_life_s);
        n("spray_on_rock", &mut self.spray_on_rock);
        n("air_radius_m", &mut self.air_radius_m);
        n("air_height_m", &mut self.air_height_m);
        n("air_density", &mut self.air_density);
        n("replace_reach_m", &mut self.replace_reach_m);
        if let Some(list) = table.get("replace_emitters").and_then(|v| v.as_array()) {
            self.replace_emitters = list
                .iter()
                .filter_map(|v| v.as_str())
                .map(str::to_ascii_lowercase)
                .collect();
        }
        self
    }
}

/// What the water map and the area's water file say of the falls: the
/// textures each names, by role, and the `[fall]` tables.
#[derive(Clone, Debug, Default)]
pub struct WaterMap {
    /// Texture (lower case) to whether its role is `fall`.
    roles: std::collections::BTreeMap<String, bool>,
    pub look: FallLook,
}

impl WaterMap {
    /// The map of the latest mod that has a `water/materials.toml`, with
    /// the area's `water/<area>.toml` of the latest mod that has one over
    /// it. None when no mod has a water map, which leaves the water system
    /// off.
    pub fn read<'a>(
        mods: impl DoubleEndedIterator<Item = &'a std::path::Path> + Clone,
        area: &str,
    ) -> Option<WaterMap> {
        let parse = |path: std::path::PathBuf| -> Option<toml_edit::DocumentMut> {
            let text = std::fs::read_to_string(&path).ok()?;
            match text.parse::<toml_edit::DocumentMut>() {
                Ok(doc) => Some(doc),
                Err(why) => {
                    warn!("water falls: {} does not parse: {why}", path.display());
                    None
                }
            }
        };
        let game_wide = mods
            .clone()
            .rev()
            .map(|root| root.join("water").join("materials.toml"))
            .find(|path| path.is_file())?;
        let mut map = WaterMap::default();
        let mut docs = vec![parse(game_wide)];
        if let Some(own) = mods
            .rev()
            .map(|root| root.join("water").join(format!("{area}.toml")))
            .find(|path| path.is_file())
        {
            docs.push(parse(own));
        }
        for doc in docs.into_iter().flatten() {
            if let Some(textures) = doc.get("texture").and_then(|t| t.as_table()) {
                for (name, entry) in textures.iter() {
                    let role = entry
                        .as_table()
                        .and_then(|t| t.get("role"))
                        .and_then(|r| r.as_str());
                    if let Some(role) = role {
                        map.roles.insert(name.to_ascii_lowercase(), role == "fall");
                    }
                }
            }
            if let Some(fall) = doc.get("fall").and_then(|t| t.as_table()) {
                map.look = map.look.clone().over(fall);
            }
        }
        Some(map)
    }

    pub fn role(&self, texture: &str) -> Option<bool> {
        self.roles.get(&texture.to_ascii_lowercase()).copied()
    }
}

/// An area's falls and their look, made while it loads.
pub struct AreaFalls {
    pub falls: Falls,
    pub look: FallLook,
    /// The original emitters the falls' mist replaces.
    pub replaced: Vec<Replaced>,
}

/// An original emitter the falls' mist replaces, and what the falls draw
/// in its place: the model's place in `LoadedScene::models`, the emitter's
/// node name, where it stands (Bevy space, metres), the ways of its area's
/// sides (its node's x and y), their lengths (metres), its particles' size at birth and death
/// (metres), how long they live (seconds) and how fast they leave it
/// (metres a second).
#[derive(Clone, Debug, PartialEq)]
pub struct Replaced {
    pub model: usize,
    pub node: String,
    pub at: Vec3,
    pub sides: [Vec3; 2],
    pub area_m: [f32; 2],
    pub size_m: [f32; 2],
    pub life_s: f32,
    pub speed: f32,
}

/// The original emitters left out under Enhanced lighting, because a
/// water system draws its own in their place (`AreaFalls::replaced`).
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct ReplacedEmitters(pub std::collections::BTreeSet<(usize, String)>);

impl ReplacedEmitters {
    pub fn hides(&self, model: usize, node: &str) -> bool {
        !self.0.is_empty() && self.0.contains(&(model, node.to_string()))
    }
}

/// The emitters of `scene`'s rooms whose texture is one of `look`'s
/// `replace_emitters` and that stand within its reach of a fall's foot or
/// top.
fn replaced(scene: &LoadedScene, falls: &Falls, look: &FallLook) -> Vec<Replaced> {
    if look.replace_emitters.is_empty() {
        return Vec::new();
    }
    let to_bevy = game_to_bevy();
    let reach = look.replace_reach_m;
    let mut out = Vec::new();
    for own in &scene.own_fx {
        let Some(placed) = scene.models.get(own.model) else {
            continue;
        };
        let frame = kjk_game::scene::placement(placed);
        for emitter in &own.fx.emitters {
            if !look
                .replace_emitters
                .iter()
                .any(|t| emitter.texture.eq_ignore_ascii_case(t))
            {
                continue;
            }
            let Some(node) = kjk_game::model_fx::emitter_node(&placed.ir, &emitter.node) else {
                continue;
            };
            let Some(node_ir) = placed.ir.nodes.get(node) else {
                continue;
            };
            let node_frame = frame * kjk_game::scene::to_mat4(&node_ir.world);
            let at = to_bevy * node_frame.transform_point3(Vec3::ZERO);
            let axis =
                |local: Vec3| (to_bevy * node_frame.transform_vector3(local)).normalize_or_zero();
            let near = falls.falls.iter().any(|fall| {
                at.distance(fall.landing()) < reach + fall.half_width
                    || at.distance(fall.top) < reach + fall.half_width
            });
            if near {
                use fmt_odyssey::mdl::emitter_controller as emit;
                let rest = |kind: u32, default: f32| emitter.at_rest(kind).unwrap_or(default);
                out.push(Replaced {
                    model: own.model,
                    node: emitter.node.clone(),
                    at,
                    sides: [axis(Vec3::X), axis(Vec3::Y)],
                    area_m: [
                        rest(emit::X_SIZE, 0.0) * 0.01,
                        rest(emit::Y_SIZE, 0.0) * 0.01,
                    ],
                    size_m: [rest(emit::SIZE_START, 1.0), rest(emit::SIZE_END, 1.0)],
                    life_s: rest(emit::LIFE_EXP, 1.0),
                    speed: rest(emit::VELOCITY, 0.0),
                });
            }
        }
    }
    out
}

/// The falls' builder, run while an area loads (`area_builds`). It finds
/// nothing in an area whose mods have no water map.
pub const AREA_BUILDER: kjk_game::area_builds::AreaBuilder = kjk_game::area_builds::AreaBuilder {
    name: "water falls",
    after: &[],
    build: |scene, _| Some(std::sync::Arc::new(prebuild(scene)?)),
};

fn prebuild(scene: &LoadedScene) -> Option<AreaFalls> {
    if scene.rooms.is_empty() {
        return None;
    }
    let area = scene.area_data.area().to_string();
    let map = WaterMap::read(
        scene.area_data.mod_dirs().collect::<Vec<_>>().into_iter(),
        &area,
    )?;
    let started = std::time::Instant::now();
    let falls = find(scene, |texture| map.role(texture));
    info!(
        "water falls: {} falls in {area} in {:.0} ms",
        falls.falls.len(),
        started.elapsed().as_secs_f64() * 1000.0
    );
    for fall in &falls.falls {
        info!(
            "water falls: top {:.1} {:.1} {:.1}, foot {:.1} {:.1} {:.1}, pool {:?}, {:.1} m wide, layers {:?}",
            fall.top.x,
            fall.top.y,
            fall.top.z,
            fall.foot.x,
            fall.foot.y,
            fall.foot.z,
            fall.pool_y,
            fall.half_width * 2.0,
            fall.layers
                .iter()
                .map(|l| format!("{} {:.1} m/s", l.texture, l.speed))
                .collect::<Vec<_>>()
        );
    }
    let replaced = replaced(scene, &falls, &map.look);
    if !replaced.is_empty() {
        info!(
            "water falls: the falls' mist replaces {} of the original emitters: {:?}",
            replaced.len(),
            replaced
                .iter()
                .map(|r| format!(
                    "{} at {:.1} {:.1} {:.1}, sides {:.2?} {:.2?}, area {:.1}x{:.1} m, size {:.1}-{:.1} m, life {:.1} s, speed {:.2} m/s",
                    r.node, r.at.x, r.at.y, r.at.z, r.sides[0], r.sides[1], r.area_m[0], r.area_m[1], r.size_m[0], r.size_m[1], r.life_s, r.speed
                ))
                .collect::<Vec<_>>()
        );
    }
    (!falls.is_empty()).then_some(AreaFalls {
        falls,
        look: map.look,
        replaced,
    })
}

/// The area's falls and their look for the main shader
/// (`odyssey_water_fall.wesl`'s `FallList`).
pub const FALL_LIST: Handle<ShaderBuffer> =
    bevy::asset::uuid_handle!("b4a7e1d2-6c39-4f85-9a0e-2d71c8f3e594");

#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct GpuFall {
    /// xyz the middle of the top edge, w the fall's height.
    top: Vec4,
    /// xyz the middle of the foot, w the height it lands at.
    foot: Vec4,
    /// xyz the way across, w half the width.
    across: Vec4,
    /// xyz the way it faces, w 1.
    out: Vec4,
    /// Each layer's speed down the sheet (metres a second).
    speeds: Vec4,
}

#[derive(Clone, Debug, Default, ShaderType)]
struct GpuFallList {
    /// x the falls' count.
    counts: UVec4,
    /// x streaks, y streak width, z gravity, w torn edges.
    sheet: Vec4,
    /// x refraction, y core opacity, z foam gain, w gloss.
    body: Vec4,
    /// rgb the core's colour.
    core: Vec4,
    /// x the foam's reach, y its strength, z the boil's size.
    feet: Vec4,
    /// x the rings' speed, y wavelength, z reach, w strength.
    rings: Vec4,
    falls: [GpuFall; MAX_FALLS],
}

fn gpu_list(area: Option<&AreaFalls>) -> GpuFallList {
    let mut list = GpuFallList::default();
    let Some(area) = area else {
        return list;
    };
    let look = &area.look;
    list.counts.x = area.falls.falls.len().min(MAX_FALLS) as u32;
    list.sheet = Vec4::new(
        look.streaks,
        look.streak_width_m,
        look.gravity,
        look.torn_edges,
    );
    list.body = Vec4::new(
        look.refraction,
        look.core_opacity,
        look.foam_gain,
        look.gloss,
    );
    list.core = look.core_colour.extend(1.0);
    list.feet = Vec4::new(look.foot_foam_m, look.foot_foam, look.boil_m, 0.0);
    list.rings = Vec4::new(
        look.ring_speed,
        look.ring_wavelength_m,
        look.ring_reach_m,
        look.rings,
    );
    for (gpu, fall) in list.falls.iter_mut().zip(&area.falls.falls) {
        let mut speeds = [0.0; 4];
        for (s, layer) in speeds.iter_mut().zip(&fall.layers) {
            *s = layer.speed;
        }
        *gpu = GpuFall {
            top: fall.top.extend(fall.height()),
            foot: fall.foot.extend(fall.landing().y),
            across: fall.across.extend(fall.half_width),
            out: fall.out.extend(1.0),
            speeds: Vec4::from_array(speeds),
        };
    }
    list
}

/// The mist and spray at each fall's foot.
fn emitters(area: &AreaFalls) -> Vec<kjk_game::gpu_particles::Emitter> {
    use kjk_game::gpu_particles::{Emitter, Kind};
    let look = &area.look;
    let mut out = Vec::new();
    for fall in &area.falls.falls {
        let landing = fall.landing();
        let half = fall.across * (fall.half_width * 0.85);
        let width = fall.half_width * 2.0;
        // The foot lies a little in front of the rock, where the sheet's
        // water lands.
        let at = landing + fall.out * 0.6;
        out.push(Emitter {
            kind: Kind::Mist,
            from: at - half + Vec3::Y * 0.3,
            to: at + half + Vec3::Y * 0.3,
            radius: 1.2,
            count: (look.mist_per_m * width).round() as u32,
            life_s: look.mist_life_s,
            velocity: fall.out * 0.5 + Vec3::Y * look.mist_rise,
            spread: Vec3::new(0.35, 0.15, 0.35),
            gravity: 0.0,
            drag: 0.25,
            wind: 0.6,
            size_m: look.mist_size_m,
            opacity: look.mist_opacity,
            fade: [0.15, 0.45],
            colour: look.mist_colour,
            forward: 0.6,
            own_light: look.mist_own_light,
        });
        if look.haze_per_m > 0.0 {
            let [near, far] = look.haze_out_m;
            let middle = at + fall.out * ((near + far) * 0.5) + Vec3::Y * 1.5;
            out.push(Emitter {
                kind: Kind::Mist,
                from: middle - half,
                to: middle + half,
                radius: ((far - near) * 0.5).max(0.5),
                count: (look.haze_per_m * width).round() as u32,
                life_s: look.haze_life_s,
                velocity: fall.out * 0.15 + Vec3::Y * 0.08,
                spread: Vec3::new(0.2, 0.05, 0.2),
                gravity: 0.0,
                drag: 0.4,
                wind: 0.9,
                size_m: look.haze_size_m,
                opacity: look.haze_opacity,
                fade: [0.3, 0.5],
                colour: look.mist_colour,
                forward: 0.4,
                own_light: look.mist_own_light,
            });
        }
        let on_rock = fall.pool_y.is_none();
        let (share, size, speed, spread) = if on_rock {
            (look.spray_on_rock.max(0.0), 0.5, 0.6, 1.5)
        } else {
            (1.0, 1.0, 1.0, 1.0)
        };
        let spray_speed = look.spray_speed * speed;
        out.push(Emitter {
            kind: Kind::Spray,
            from: at - half,
            to: at + half,
            radius: 0.5,
            count: (look.spray_per_m * width * share).round() as u32,
            life_s: look.spray_life_s,
            velocity: fall.out * (spray_speed * 0.6) + Vec3::Y * (spray_speed * 0.7),
            spread: Vec3::splat(spray_speed * 0.45 * spread),
            gravity: 9.8,
            drag: 0.9,
            wind: 0.3,
            size_m: [look.spray_size_m * size, look.spray_size_m * size * 0.7],
            opacity: look.spray_opacity,
            fade: [0.05, 0.6],
            colour: look.mist_colour * 1.2,
            forward: 0.8,
            own_light: look.mist_own_light,
        });
    }
    if look.in_place_puffs >= 1.0 {
        for original in &area.replaced {
            let Some(fall) = (area.falls.falls.iter()).min_by(|a, b| {
                let da = a
                    .landing()
                    .distance(original.at)
                    .min(a.top.distance(original.at));
                let db = b
                    .landing()
                    .distance(original.at)
                    .min(b.top.distance(original.at));
                da.total_cmp(&db)
            }) else {
                continue;
            };
            let [long, short] = if original.area_m[0] >= original.area_m[1] {
                [
                    (original.sides[0], original.area_m[0]),
                    (original.sides[1], original.area_m[1]),
                ]
            } else {
                [
                    (original.sides[1], original.area_m[1]),
                    (original.sides[0], original.area_m[0]),
                ]
            };
            let half = long.0 * (long.1 * 0.5);
            let most = (look.in_place_most_m)
                .min(look.in_place_most_share * fall.half_width * 2.0)
                .max(0.1);
            let size = (original.size_m).map(|m| (m.max(0.1) * look.in_place_size).min(most));
            // The mist stays inside the gorge: no puff is born further across
            // than 90% of the fall's half width from its middle, at its foot
            // or its top, whichever the emitter stands nearer.
            let by_top =
                (original.at.y - fall.top.y).abs() < (original.at.y - fall.landing().y).abs();
            let middle = if by_top { fall.top } else { fall.landing() };
            let (lift, gain) = if by_top {
                (Vec3::Y * look.in_place_top_lift_m, look.in_place_top_gain)
            } else {
                (Vec3::ZERO, 1.0)
            };
            let inside = |p: Vec3| {
                let a = (p - middle).dot(fall.across);
                let reach =
                    (fall.half_width * look.in_place_reach - look.in_place_inset_m).max(0.0);
                p - fall.across * (a - a.clamp(-reach, reach))
            };
            out.push(Emitter {
                kind: Kind::Mist,
                from: inside(original.at - half) + lift,
                to: inside(original.at + half) + lift,
                radius: (short.1 * 0.5).max(size[0] * 0.3),
                count: look.in_place_puffs.round() as u32,
                life_s: original.life_s.max(1.0),
                velocity: fall.out * (original.speed * 0.5) + Vec3::Y * look.mist_rise,
                spread: Vec3::new(0.3, 0.12, 0.3),
                gravity: 0.0,
                drag: 0.25,
                wind: 0.7,
                size_m: size,
                opacity: look.in_place_opacity * gain,
                fade: [0.2, 0.5],
                colour: look.mist_colour,
                forward: 0.5,
                own_light: look.mist_own_light,
            });
        }
    }
    out
}

fn pockets(area: &AreaFalls) -> Vec<crate::weather_air::Pocket> {
    let look = &area.look;
    area.falls
        .falls
        .iter()
        .map(|fall| crate::weather_air::Pocket {
            at: fall.landing() + fall.out * 1.5 - Vec3::Y * 0.5,
            radius: look.air_radius_m.max(fall.half_width * 1.5),
            height: look.air_height_m,
            density: look.air_density,
        })
        .collect()
}

/// Puts the falls of the area drawn now on the graphics card, and their
/// emitters and pockets in place, under Enhanced lighting.
fn follow_scene(
    scene: Option<Res<kjk_game::scene::SceneContent>>,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut emitters_now: ResMut<kjk_game::gpu_particles::Emitters>,
    mut added: ResMut<crate::weather_air::AddedPockets>,
    mut replaced_now: ResMut<ReplacedEmitters>,
) {
    let enhanced = lighting.is_some_and(|l| l.enhanced());
    let area = scene
        .as_deref()
        .and_then(|scene| scene.0.builds.get::<AreaFalls>())
        .filter(|_| enhanced);
    if let Some(mut buffer) = buffers.get_mut(&FALL_LIST) {
        kjk_game::shader_data::set(&mut buffer, &gpu_list(area));
    }
    if let (Some(area), Some(scene)) = (area, scene.as_deref()) {
        info!(
            "water falls: {} falls drawn, area ambient {:?}",
            area.falls.falls.len(),
            scene.0.ambient
        );
    }
    emitters_now.set("water falls", area.map_or_else(Vec::new, emitters));
    let replaced = ReplacedEmitters(area.map_or_else(std::collections::BTreeSet::new, |area| {
        (area.replaced.iter())
            .map(|r| (r.model, r.node.clone()))
            .collect()
    }));
    if *replaced_now != replaced {
        *replaced_now = replaced;
    }
    match area {
        Some(area) => {
            added.0.insert("water falls", pockets(area));
        }
        None => {
            added.0.remove("water falls");
        }
    }
}

/// Whether the scene or the lighting mode changed this frame.
fn scene_or_lighting_changed(
    scene: Option<Res<kjk_game::scene::SceneContent>>,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
) -> bool {
    scene.is_some_and(|s| s.is_changed()) || lighting.is_some_and(|l| l.is_changed())
}

pub struct WaterFallsPlugin;

impl Plugin for WaterFallsPlugin {
    fn build(&self, app: &mut App) {
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &FALL_LIST,
                kjk_game::shader_data::buffer_of(&gpu_list(None)),
            );
        app.init_resource::<kjk_game::gpu_particles::Emitters>()
            .init_resource::<crate::weather_air::AddedPockets>()
            .init_resource::<ReplacedEmitters>()
            .add_systems(
                Update,
                follow_scene
                    .after(crate::spawn::spawn_scene)
                    .run_if(scene_or_lighting_changed),
            );
    }
}
