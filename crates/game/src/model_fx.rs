//! What a model's clips key beyond places and turns: its meshes' alpha and
//! self-illumination (the swoop's start lights, its thrusters' glow cards)
//! and its particle emitters (the thrusters' flames, the rocks a buoy throws
//! up, Tatooine's blowing sand, Manaan's birds), read from the model's own
//! MDL; drawn for a minigame's models (`minigame_view`) and the rooms'
//! (`own_fx`).
//!
//! An emitter's values (reone's controller numbers) are its node's own,
//! as the clips playing on its model key them over that; the view keeps
//! them where the last clip left them (`Values`). A `Fountain` gives birth
//! at its birthrate (and its random one) a second, a `Single` keeps one
//! particle (again when it dies, if it loops), an `Explosion` bursts its
//! birthrate's worth when a clip playing on its model passes a `detonate`
//! event. A particle is born within the emitter's size, heads up its local
//! z within its spread at its velocity (plus up to its random velocity),
//! falls by its mass (metres a second each second [verify]: reone keeps
//! gravity for point-to-point emitters only), spins at its particle
//! rotation (radians a second [verify]) and lives its life expectancy, its
//! size, colour and alpha going from their start through their middle (at
//! its percent mid, else half way) to their end, its frame from the start
//! frame to the end one in the texture's grid: at its frames a second round
//! the run when it has them (the turret's tumbling asteroids), else once
//! over its life (reone), from a random frame when its header says so
//! (0x20). A life expectancy of −1 is for ever: its size, colour and alpha
//! go round with its frames' run at the emitter's frames a second, else
//! stay at their start (reone; Manaan's birds flapping). An emitter whose
//! header says its particles go with it (0x40)
//! keeps them in its own space, so a swoop's flames go with it; the rest
//! stay where they were born, with the emitter's velocity when the header
//! says so (0x80), bouncing off what their way meets (`Surfaces`) by
//! their bounce coefficient when it says so (0x10). Drawn as quads facing the camera (`Billboard_to_World_Z`
//! flat on the ground, `Billboard_to_Local_Z` on the emitter's x and y,
//! `Motion_Blur` the same drawn five times as long, as reone draws it),
//! added by their texture's alpha (`Lighten`) or blended by it; an emitter
//! with a chunk draws that model for each particle instead (reone draws
//! none). A view's
//! look, not the sim's: its randomness is the view's own.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::{Blending, Encoding, TextureIr};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::math::{Mat4, Quat, Vec2, Vec3, Vec4};
use bevy::prelude::{
    Assets, Children, Commands, Entity, Handle, Image, Mesh, Mesh3d, MeshMaterial3d, Query,
    Transform, Visibility,
};
use bevy::prelude::{GlobalTransform, Projection};
use bevy::render::storage::ShaderBuffer;
use fmt_odyssey::mdl::{
    self, CONTROLLER_ALPHA as ALPHA, CONTROLLER_SCALE as SCALE,
    CONTROLLER_SELF_ILLUM as SELF_ILLUM, Node, emitter_controller as emit,
};
use vfs::resolver::Resolver;

use crate::heat_haze::HeatHazeMaterial;
use crate::lights::{AreaLight, Lighting, PARTICLE_BYTES};
use crate::material::{self, OdysseyMaterial};
#[cfg(feature = "probes")]
use crate::probe_kit::{Checks, check};
use crate::spawn::Stores;

#[cfg(feature = "probes")]
mod probes;

/// Emitter header flags (as reone reads them; KotorBlender `p2p`,
/// `p2p_sel`).
const P2P: u32 = 0x1;
const P2P_BEZIER: u32 = 0x2;
/// Moved by the area's wind (`fx_rain`'s and `fx_snow`'s emitters).
const WIND: u32 = 0x4;
const BOUNCE: u32 = 0x10;
const RANDOM: u32 = 0x20;
const INHERIT: u32 = 0x40;
const INHERIT_VELOCITY: u32 = 0x80;
/// The model classification bit the executable draws as a distortion (its
/// gob lists' test, `[model+0x6c] & 2`).
const DISTORTION_CLASS: u8 = 2;

/// The most particles one emitter keeps, whatever its stream holds: the
/// executable has no limit, this guards a frame (the densest stream, the
/// Dxun tomb's, holds about 1200).
const PARTICLES_MOST: usize = 4096;

/// How many particles an emitter can have alive at once: a stream of
/// `birthrate` (and up to `random_birthrate` more) a second, each living
/// `life` seconds, and the one being born; at most `PARTICLES_MOST`. TSL's
/// executable allocates particles as they are born and has no limit, so this
/// is the count a stream holds; a stream whose particles never die (a
/// negative life) holds as many as the guard lets it. (The executable's
/// frame-rate-dependent birth count, which drops the fraction of a step's
/// births, is not copied.)
pub(crate) fn particle_limit(birthrate: f32, random_birthrate: f32, life: f32) -> usize {
    let births = birthrate.max(0.0) + random_birthrate.max(0.0);
    if life < 0.0 && births > 0.0 {
        return PARTICLES_MOST;
    }
    ((births * life.max(0.0)).ceil() as usize + 1).min(PARTICLES_MOST)
}
/// A `Motion_Blur` particle riding with its emitter is drawn from where
/// the emitter was this long ago (seconds) when it moves faster than
/// `STREAK_SPEED_SQ` (metres a second, squared): the executable keeps a
/// tail [verify its rule for such a particle]; reone draws it five times
/// as long. Tuned on the bolts: a rifle's about 0.7 m.
const STREAK_S: f32 = 0.012;
const STREAK_SPEED_SQ: f32 = 1.0;
/// An emitter's size is in centimetres.
const SIZE_SCALE: f32 = 0.01;
/// A particle falls at its emitter's `mass` times this (metres a second
/// squared): the executable's step adds `mass × −9.81 × dt` to its fall
/// (K1 Mac build, the emitters' update functions).
const GRAVITY: f32 = 9.81;
/// A bouncing particle that meets a surface is put this far off it
/// (metres), and one left slower than `REST_SPEED_SQ` (metres a second,
/// squared) lies on it `REST_OFF` off, still, for the rest of its life (the
/// executable's emitter step).
const BOUNCE_OFF: f32 = 0.005;
const REST_OFF: f32 = 0.02;
const REST_SPEED_SQ: f32 = 0.5;

/// What a bouncing particle's way from one place to the next meets (game
/// space, metres): where, and the surface's normal there. The executable
/// traces it through the scene: the rooms first, then every model's
/// meshes but the emitter's own.
pub type Surfaces<'a> = &'a (dyn Fn(Vec3, Vec3) -> Option<(Vec3, Vec3)> + Sync);

/// A level floor at `height`: what a way crossing it down meets.
pub fn floor(height: f32) -> impl Fn(Vec3, Vec3) -> Option<(Vec3, Vec3)> {
    move |from: Vec3, to: Vec3| {
        (from.z >= height && to.z < height).then(|| {
            let t = (from.z - height) / (from.z - to.z);
            (from.lerp(to, t), Vec3::Z)
        })
    }
}

/// Keys by time: one value per row (a colour's three).
type Keys = Vec<(f32, Vec<f32>)>;

/// What particles draw: places, texture coordinates and colours, with the
/// triangles' indices for chunks (quads take theirs in fours).
#[derive(Debug, Clone, Default)]
pub struct Shape {
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colours: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

impl Shape {
    fn clear(&mut self) {
        self.positions.clear();
        self.uvs.clear();
        self.colours.clear();
        self.indices.clear();
    }
}

/// A chunk model's triangles in its own space, and its texture.
#[derive(Debug, Clone, Default)]
pub struct Chunk {
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub texture: String,
}

/// A node's alpha, self-illumination and scale keys in one clip.
#[derive(Debug, Clone, Default)]
pub struct Surface {
    pub alpha: Vec<(f32, f32)>,
    pub illum: Vec<(f32, [f32; 3])>,
    pub scale: Vec<(f32, f32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    Fountain,
    Single,
    Explosion,
    /// Bolts from the emitter to its reference node (its child), made anew
    /// every `lightningDelay`.
    Lightning,
    /// The rest: not drawn.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Facing {
    Camera,
    WorldZ,
    LocalZ,
    /// On the emitter's x and y, drawn long along y (reone's stretch).
    MotionBlur,
    /// Upright: turned about world z to the camera's side, its up world z
    /// (up, or down when the camera is upside down).
    AlignedWorldZ,
    /// Long along where it is going, its side square to that.
    AlignedDirection,
    /// One ribbon through the particles in the order they were born, each
    /// stretch turned to the camera, as wide as its ends' sizes (a laser
    /// sight's line, `v_sn_r_gen`'s `LazerSight`).
    Linked,
}

/// How a point-to-point emitter's particles reach its reference node: on a
/// curve from where each was born over its life, or pulled by `grav`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum P2p {
    Bezier,
    Gravity,
}

/// Normalized active UV bounds inside one particle sprite-sheet cell (`0..1`),
/// matching TPC's bottom-row-first UV orientation (`u` = `-x..+x`, `v` = `-y..+y`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrimRect {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
}

impl TrimRect {
    const FULL: Self = Self {
        u0: 0.0,
        v0: 0.0,
        u1: 1.0,
        v1: 1.0,
    };

    fn union(self, other: Self) -> Self {
        Self {
            u0: self.u0.min(other.u0),
            v0: self.v0.min(other.v0),
            u1: self.u1.max(other.u1),
            v1: self.v1.max(other.v1),
        }
    }
}

/// Monotonic per-mip lossless trim rectangles for a single sprite-sheet cell.
/// `mip_rects[k]` encloses active texels + 1-texel pad at mip `k` and every finer mip `<= k`.
#[derive(Debug, Clone)]
pub struct CellTrim {
    pub mip_rects: Vec<TrimRect>,
    pub empty: bool,
}

/// Cached per-cell trim table keyed by `(texture_name, grid, blend)`.
#[derive(Debug, Clone)]
pub struct TrimTable {
    pub grid: [u32; 2],
    pub cell_texels: f32,
    pub cells: Vec<CellTrim>,
}

/// Camera parameters in the spray parent's space for coarsest-mip selection.
#[derive(Debug, Clone, Copy)]
pub struct QuadView {
    pub cam_in_parent: Vec3,
    pub px_per_rad: f32,
    pub mip_bias: f32,
}

/// Computes `QuadView` in `parent_global`'s space from the active perspective camera.
pub fn quad_view(
    cam_world: Vec3,
    projection: &Projection,
    viewport_h_px: f32,
    mip_bias: f32,
    parent_global: Option<&GlobalTransform>,
) -> Option<QuadView> {
    let Projection::Perspective(p) = projection else {
        return None;
    };
    let cam_in_parent = match parent_global {
        Some(g) => g.affine().inverse().transform_point3(cam_world),
        None => cam_world,
    };
    let half_tan = (p.fov * 0.5).tan().max(1e-4);
    let px_per_rad = viewport_h_px.max(1.0) / (2.0 * half_tan);
    Some(QuadView {
        cam_in_parent,
        px_per_rad,
        mip_bias,
    })
}

impl TrimTable {
    /// Builds a lossless per-mip monotonic trim table for `texture` split by `grid` under `blend`.
    pub fn from_texture(texture: &TextureIr, grid: [u32; 2], blend: Blend) -> Option<Self> {
        if texture.cube
            || texture.encoding == Encoding::Rgba16Float
            || texture.mips.is_empty()
            || texture.width == 0
            || texture.height == 0
        {
            return None;
        }
        let gx = grid[0].max(1) as usize;
        let gy = grid[1].max(1) as usize;
        let cell_count = gx.checked_mul(gy)?;
        let cell_w0 = texture.width as usize / gx;
        let cell_h0 = texture.height as usize / gy;
        if cell_w0 < 4 || cell_h0 < 4 {
            return None;
        }
        let decoded = texture.decoded();
        let mut cells: Vec<CellTrim> = (0..cell_count)
            .map(|_| CellTrim {
                mip_rects: Vec::new(),
                empty: true,
            })
            .collect();
        let active_px = |px: &[u8]| -> bool {
            let max_rgb = px[0].max(px[1]).max(px[2]);
            match blend {
                Blend::Normal | Blend::PunchThrough => px[3] > 0,
                Blend::Lighten => px[3] > 0 && max_rgb > 0,
            }
        };
        for (level, mip_bytes) in decoded.mips.iter().enumerate() {
            let mw = (decoded.width as usize >> level).max(1);
            let mh = (decoded.height as usize >> level).max(1);
            let cw = mw / gx;
            let ch = mh / gy;
            if cw < 4 || ch < 4 || mip_bytes.len() < mw * mh * 4 {
                break;
            }
            for (cell_idx, cell) in cells.iter_mut().enumerate() {
                let col = cell_idx % gx;
                let row = cell_idx / gx;
                let x_start = col * cw;
                let y_start = row * ch;
                let mut min_x = cw;
                let mut min_y = ch;
                let mut max_x = 0usize;
                let mut max_y = 0usize;
                let mut any = false;
                for ly in 0..ch {
                    let row_off = (y_start + ly) * mw;
                    for lx in 0..cw {
                        let off = (row_off + x_start + lx) * 4;
                        if active_px(&mip_bytes[off..off + 4]) {
                            any = true;
                            min_x = min_x.min(lx);
                            min_y = min_y.min(ly);
                            max_x = max_x.max(lx);
                            max_y = max_y.max(ly);
                        }
                    }
                }
                let rect = if any {
                    cell.empty = false;
                    let px0 = min_x.saturating_sub(1);
                    let py0 = min_y.saturating_sub(1);
                    let px1 = (max_x + 2).min(cw);
                    let py1 = (max_y + 2).min(ch);
                    TrimRect {
                        u0: px0 as f32 / cw as f32,
                        v0: py0 as f32 / ch as f32,
                        u1: px1 as f32 / cw as f32,
                        v1: py1 as f32 / ch as f32,
                    }
                } else if level == 0 {
                    // Empty on mip 0 means empty unless a coarser level turns active.
                    TrimRect::FULL
                } else if let Some(&prev) = cell.mip_rects.last() {
                    prev
                } else {
                    TrimRect::FULL
                };
                let mono = match cell.mip_rects.last() {
                    Some(&prev) if !cell.empty => prev.union(rect),
                    _ => rect,
                };
                cell.mip_rects.push(mono);
            }
        }
        if cells.iter().all(|c| c.mip_rects.is_empty()) {
            return None;
        }
        Some(TrimTable {
            grid: [gx as u32, gy as u32],
            cell_texels: cell_w0.max(cell_h0) as f32,
            cells,
        })
    }

    /// Selects the lossless coarsest-mip trim rectangle for a particle quad.
    fn rect_for(
        &self,
        frame: u32,
        facing: Facing,
        corners: [Vec3; 4],
        normal: Vec3,
        size: f32,
        view: QuadView,
    ) -> Option<TrimRect> {
        let cell = self.cells.get(frame as usize)?;
        if cell.empty {
            return None;
        }
        if cell.mip_rects.is_empty() || size <= 1e-4 {
            return Some(TrimRect::FULL);
        }
        let mut d_max = 0.0_f32;
        let mut min_cos = 1.0_f32;
        for c in corners {
            let diff = view.cam_in_parent - c;
            let dist = diff.length();
            d_max = d_max.max(dist);
            if facing != Facing::Camera && dist > 1e-4 {
                min_cos = min_cos.min(normal.dot(diff / dist).abs());
            }
        }
        let cos_theta = if facing == Facing::Camera {
            1.0
        } else {
            min_cos.max(1e-4)
        };
        let texels_per_px = (self.cell_texels * d_max.max(1e-4))
            / (2.0 * size * view.px_per_rad.max(1.0) * cos_theta);
        let mip = (texels_per_px.max(1.0).log2() + view.mip_bias.max(0.0)).ceil() as usize;
        Some(cell.mip_rects.get(mip).copied().unwrap_or(TrimRect::FULL))
    }
}

fn trim_blend_key(blend: Blend) -> u8 {
    match blend {
        Blend::Normal => 0,
        Blend::Lighten => 1,
        Blend::PunchThrough => 2,
    }
}

fn trim_for(
    texture: Option<&TextureIr>,
    name: &str,
    grid: [u32; 2],
    blend: Blend,
) -> Option<Arc<TrimTable>> {
    use std::hash::{Hash, Hasher};
    let ir = texture?;
    type Key = (String, u32, u32, [u32; 2], u8, u64);
    static CACHE: OnceLock<Mutex<HashMap<Key, Option<Arc<TrimTable>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    // Another module may ship a different texture under the same name and
    // size, so the key also holds a hash of the texture's first level.
    let mut content = std::collections::hash_map::DefaultHasher::new();
    std::mem::discriminant(&ir.encoding).hash(&mut content);
    ir.mips.first().hash(&mut content);
    let key = (
        name.to_ascii_lowercase(),
        ir.width,
        ir.height,
        grid.map(|g| g.max(1)),
        trim_blend_key(blend),
        content.finish(),
    );
    if let Ok(guard) = cache.lock()
        && let Some(hit) = guard.get(&key)
    {
        return hit.clone();
    }
    let built = TrimTable::from_texture(ir, grid, blend).map(Arc::new);
    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 2048 {
            guard.clear();
        }
        guard.insert(key, built.clone());
    }
    built
}

/// The header's blend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blend {
    Normal,
    Lighten,
    PunchThrough,
}

/// An emitter of the model: its node, how it gives birth and is drawn, its
/// own values and those each clip keys.
#[derive(Debug, Clone)]
pub struct Emitter {
    pub node: String,
    pub update: Update,
    pub facing: Facing,
    pub blend: Blend,
    pub texture: String,
    /// The model drawn for each particle, if not a quad.
    pub chunk: Option<String>,
    pub grid: [u32; 2],
    pub looping: bool,
    /// Its particles stay where they are born, not in its space.
    pub world: bool,
    /// Born with its velocity.
    pub inherit_velocity: bool,
    /// The area's wind moves its particles (`WeatherSpray`).
    pub wind: bool,
    /// Its particles bounce off what they meet, by its bounce coefficient.
    pub bounce: bool,
    /// Each particle starts at a random frame of its run.
    pub random_frame: bool,
    /// Its particles go to its reference node (its child), and how.
    pub p2p: Option<P2p>,
    /// Its model is of the distortion class (`distorts`).
    distort: bool,
    rest: BTreeMap<u32, Vec<f32>>,
    clips: BTreeMap<String, BTreeMap<u32, Keys>>,
}

impl Emitter {
    /// Its birth rate and random birth rate at rest, and the most any of
    /// its clips keys its birth rate to (`None` where none keys it).
    pub fn birth_rates(&self) -> (f32, f32, Option<f32>) {
        let rest = |kind: u32| {
            (self.rest.get(&kind))
                .and_then(|row| row.first().copied())
                .unwrap_or(0.0)
        };
        let keyed = (self.clips.values())
            .filter_map(|clip| clip.get(&emit::BIRTHRATE))
            .flatten()
            .filter_map(|(_, row)| row.first().copied())
            .reduce(f32::max);
        (rest(emit::BIRTHRATE), rest(emit::RANDOM_BIRTHRATE), keyed)
    }

    /// The most particles it can have alive: what its stream holds at the
    /// most its rest values and clips give it (`particle_limit`); an
    /// explosion keeps at least one whole burst, its birthrate (a burst's
    /// count, 1 if none is set, as `Particles::step` has it).
    pub(crate) fn limit(&self) -> usize {
        let peak = |kind: u32, default: f32| {
            let keyed = self
                .clips
                .values()
                .filter_map(|clip| clip.get(&kind))
                .flatten()
                .filter_map(|(_, row)| row.first().copied());
            let rest = self.rest.get(&kind).and_then(|row| row.first().copied());
            keyed.chain(rest.or(Some(default))).fold(f32::MIN, f32::max)
        };
        let bursts = self.update == Update::Explosion;
        let births = peak(emit::BIRTHRATE, if bursts { 1.0 } else { 0.0 });
        let stream = particle_limit(
            births,
            peak(emit::RANDOM_BIRTHRATE, 0.0),
            peak(emit::LIFE_EXP, 1.0),
        );
        if bursts {
            stream.max((births.max(1.0).ceil() as usize).min(PARTICLES_MOST))
        } else {
            stream
        }
    }

    /// A heat haze: its model is the executable's distortion class
    /// (classification 2: Force Push's, Whirlwind's and Wave's ripples, the
    /// second ion ray's, the swoop's `lmg_distort`), whose nodes it draws
    /// into the stencil alone, its particles where their alpha passes the
    /// test, then the frame over them displaced (`heat_haze`). A punch-through
    /// emitter of any other model is drawn whole.
    pub fn distorts(&self) -> bool {
        self.distort
    }

    /// Whether its particles take the room's light under Enhanced lighting
    /// (`particle_light`). Blended particles (smoke, dust, steam, blowing
    /// sand) and punched-through ones (leaves, debris) do. Added particles
    /// (fire, sparks, energy) shine by their own light and do not. Neither
    /// do a heat haze nor lightning.
    pub fn room_lit(&self) -> bool {
        self.blend != Blend::Lighten && !self.distort && self.update != Update::Lightning
    }
}

/// What a model's clips key beyond places and turns.
#[derive(Debug, Clone, Default)]
pub struct ModelFx {
    /// By clip (lowercase), then by node index in the drawn model.
    pub surfaces: BTreeMap<String, BTreeMap<usize, Surface>>,
    pub emitters: Vec<Emitter>,
    /// What its clips key on its light nodes (colour, radius,
    /// multiplier), by clip (lowercase), by node name (lowercase).
    pub lights: BTreeMap<String, BTreeMap<String, Vec<(u32, Keys)>>>,
    /// Its light nodes' names (lowercase).
    light_nodes: Vec<String>,
    /// The clips read so far (lowercase): a model's own come before its
    /// supermodels' of the same name (`add_clips`).
    clips_read: std::collections::BTreeSet<String>,
}

/// A controller's rows: (time, values), Bézier handles left out.
pub(crate) fn rows(controller: &mdl::Controller) -> Keys {
    let columns = usize::from(controller.columns);
    let stride = if controller.bezier {
        columns * 3
    } else {
        columns
    };
    controller
        .times
        .iter()
        .enumerate()
        .filter_map(|(row, &time)| {
            let at = row * stride;
            Some((time, controller.values.get(at..at + columns)?.to_vec()))
        })
        .collect()
}

fn walk<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    out.push(node);
    for child in &node.children {
        walk(child, out);
    }
}

fn update(name: &str) -> Update {
    match name.trim().to_ascii_lowercase().as_str() {
        "fountain" => Update::Fountain,
        "single" => Update::Single,
        "explosion" => Update::Explosion,
        "lightning" => Update::Lightning,
        _ => Update::Other,
    }
}

fn facing(render: &str) -> Facing {
    match render.trim().to_ascii_lowercase().as_str() {
        "billboard_to_world_z" => Facing::WorldZ,
        "billboard_to_local_z" => Facing::LocalZ,
        "motion_blur" => Facing::MotionBlur,
        "aligned_to_world_z" => Facing::AlignedWorldZ,
        "aligned_to_particle_dir" => Facing::AlignedDirection,
        "linked" => Facing::Linked,
        _ => Facing::Camera,
    }
}

fn blend(name: &str) -> Blend {
    match name.trim().to_ascii_lowercase().as_str() {
        "lighten" => Blend::Lighten,
        "punch-through" | "punchthrough" => Blend::PunchThrough,
        _ => Blend::Normal,
    }
}

impl ModelFx {
    /// What `model`'s clips key beyond places and turns.
    pub fn read(model: &mdl::Model) -> ModelFx {
        let mut fx = ModelFx::default();
        let mut nodes = Vec::new();
        walk(&model.root, &mut nodes);
        for node in &nodes {
            let Some(header) = &node.emitter else {
                continue;
            };
            let chunk = header.chunk.trim().to_ascii_lowercase();
            fx.emitters.push(Emitter {
                node: node.name.to_ascii_lowercase(),
                update: update(&header.update),
                facing: facing(&header.render),
                blend: blend(&header.blend),
                texture: header.texture.trim().to_ascii_lowercase(),
                chunk: (!chunk.is_empty() && chunk != "null").then_some(chunk),
                grid: header.grid.map(|g| g.max(1)),
                looping: header.looped,
                world: header.flags & INHERIT == 0,
                inherit_velocity: header.flags & INHERIT_VELOCITY != 0,
                wind: header.flags & WIND != 0,
                bounce: header.flags & BOUNCE != 0,
                random_frame: header.flags & RANDOM != 0,
                p2p: (header.flags & P2P != 0).then_some(if header.flags & P2P_BEZIER != 0 {
                    P2p::Bezier
                } else {
                    P2p::Gravity
                }),
                distort: model.classification & DISTORTION_CLASS != 0,
                rest: node
                    .controllers
                    .iter()
                    .filter_map(|c| Some((c.kind, rows(c).into_iter().next()?.1)))
                    .collect(),
                clips: BTreeMap::new(),
            });
        }
        fx.light_nodes = (nodes.iter())
            .filter(|node| node.light.is_some())
            .map(|node| node.name.to_ascii_lowercase())
            .collect();
        fx.add_clips(model, model);
        fx
    }

    /// What the clips of `model` (the model itself, or a supermodel of it)
    /// key on this model's nodes, for those not read yet: a model's own
    /// clip wins over its supermodel's of the same name, as the lookup by
    /// name finds it first.
    pub fn add_clips(&mut self, model: &mdl::Model, drawn: &mdl::Model) {
        // ModelIr uses the same depth-first order. A clip can name two
        // nodes alike (the Star Forge captive's two heads); within its
        // own model the node number tells them apart. Supermodel numbers
        // belong to another file, so its tracks still bind by name.
        let mut indices = BTreeMap::new();
        for (index, node) in drawn.nodes().into_iter().enumerate() {
            indices
                .entry(node.name.to_ascii_lowercase())
                .or_insert_with(Vec::new)
                .push((node.number, index));
        }
        let fx = self;
        for clip in &model.animations {
            let name = clip.name.to_ascii_lowercase();
            if !fx.clips_read.insert(name.clone()) {
                continue;
            }
            let mut keyed = Vec::new();
            walk(&clip.root, &mut keyed);
            for node in keyed {
                let node_name = node.name.to_ascii_lowercase();
                let keys = || -> Vec<(u32, Keys)> {
                    node.controllers
                        .iter()
                        .map(|c| (c.kind, rows(c)))
                        .filter(|(_, keys)| !keys.is_empty())
                        .collect()
                };
                if fx.light_nodes.contains(&node_name) {
                    use fmt_odyssey::mdl::{
                        CONTROLLER_LIGHT_COLOR, CONTROLLER_LIGHT_MULTIPLIER,
                        CONTROLLER_LIGHT_RADIUS,
                    };
                    let keys: Vec<(u32, Keys)> = keys()
                        .into_iter()
                        .filter(|(kind, _)| {
                            matches!(
                                *kind,
                                CONTROLLER_LIGHT_COLOR
                                    | CONTROLLER_LIGHT_RADIUS
                                    | CONTROLLER_LIGHT_MULTIPLIER
                            )
                        })
                        .collect();
                    if !keys.is_empty() {
                        fx.lights
                            .entry(name.clone())
                            .or_default()
                            .insert(node_name, keys);
                    }
                    continue;
                }
                if let Some(emitter) = fx.emitters.iter_mut().find(|e| e.node == node_name) {
                    emitter
                        .clips
                        .insert(name.clone(), keys().into_iter().collect());
                    continue;
                }
                let mut surface = Surface::default();
                for controller in &node.controllers {
                    match (controller.kind, controller.columns) {
                        (ALPHA, 1) => {
                            surface.alpha = rows(controller)
                                .into_iter()
                                .map(|(t, v)| (t, v[0]))
                                .collect()
                        }
                        (SELF_ILLUM, 3) => {
                            surface.illum = rows(controller)
                                .into_iter()
                                .map(|(t, v)| (t, [v[0], v[1], v[2]]))
                                .collect()
                        }
                        (SCALE, 1) => {
                            surface.scale = rows(controller)
                                .into_iter()
                                .map(|(t, v)| (t, v[0]))
                                .collect()
                        }
                        _ => {}
                    }
                }
                if !surface.alpha.is_empty()
                    || !surface.illum.is_empty()
                    || !surface.scale.is_empty()
                {
                    let Some(candidates) = indices.get(&node_name) else {
                        continue;
                    };
                    let index = candidates
                        .iter()
                        .find(|(number, _)| std::ptr::eq(model, drawn) && *number == node.number)
                        .unwrap_or(&candidates[0])
                        .1;
                    fx.surfaces
                        .entry(name.clone())
                        .or_default()
                        .insert(index, surface);
                }
            }
        }
    }

    /// Whether any clip of this model actually animates a light property
    /// (colour, radius, or multiplier) of light node `node` (lowercase) away
    /// from its rest values `rest`. Constant position/orientation or rest-only
    /// keys on a light node do not count.
    pub fn animates_light(&self, node: &str, rest: &asset_odyssey::model::LightIr) -> bool {
        use fmt_odyssey::mdl::{
            CONTROLLER_LIGHT_COLOR, CONTROLLER_LIGHT_MULTIPLIER, CONTROLLER_LIGHT_RADIUS,
        };
        const EPS: f32 = 1e-4;
        self.lights.values().any(|by_node| {
            by_node.get(node).is_some_and(|controllers| {
                controllers.iter().any(|(kind, keys)| match *kind {
                    CONTROLLER_LIGHT_COLOR => keys.iter().any(|(_, v)| {
                        v.len() >= 3
                            && ((v[0] - rest.color[0]).abs() > EPS
                                || (v[1] - rest.color[1]).abs() > EPS
                                || (v[2] - rest.color[2]).abs() > EPS)
                    }),
                    CONTROLLER_LIGHT_RADIUS => keys
                        .iter()
                        .any(|(_, v)| v.first().is_some_and(|&r| (r - rest.radius).abs() > EPS)),
                    CONTROLLER_LIGHT_MULTIPLIER => keys.iter().any(|(_, v)| {
                        v.first()
                            .is_some_and(|&m| (m - rest.multiplier).abs() > EPS)
                    }),
                    _ => false,
                })
            })
        })
    }

    /// What clip `clip` keys controller `kind` of light node `node` to at
    /// `at` seconds into it (linear between its keys), if it keys it.
    pub fn light_key(&self, (clip, node): (&str, &str), kind: u32, at: f32) -> Option<Vec<f32>> {
        let (_, keys) = (self.lights.get(clip)?.get(node)?.iter()).find(|(k, _)| *k == kind)?;
        // Linear between keys, held at the ends (`sample`).
        let next = keys.iter().position(|(time, _)| *time > at);
        let (a, b) = match next {
            None => (keys.last()?, keys.last()?),
            Some(0) => (keys.first()?, keys.first()?),
            Some(next) => (&keys[next - 1], &keys[next]),
        };
        let t = ((at - a.0) / (b.0 - a.0).max(f32::EPSILON)).clamp(0.0, 1.0);
        Some(a.1.iter().zip(&b.1).map(|(a, b)| a + (b - a) * t).collect())
    }
}

/// Linear between keys, held at the ends.
fn sample<T: Copy>(keys: &[(f32, T)], t: f32, mix: impl Fn(T, T, f32) -> T) -> Option<T> {
    let (first, last) = (keys.first()?, keys.last()?);
    if t <= first.0 {
        return Some(first.1);
    }
    if t >= last.0 {
        return Some(last.1);
    }
    let next = keys.iter().position(|(time, _)| *time > t)?;
    let (a, b) = (keys[next - 1], keys[next]);
    Some(mix(a.1, b.1, (t - a.0) / (b.0 - a.0).max(f32::EPSILON)))
}

pub fn sample_alpha(keys: &[(f32, f32)], t: f32) -> Option<f32> {
    sample(keys, t, |a, b, f| a + (b - a) * f)
}

pub fn sample_illum(keys: &[(f32, [f32; 3])], t: f32) -> Option<[f32; 3]> {
    sample(keys, t, |a, b, f| {
        [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * f)
    })
}

/// An emitter's values: its own, as the clips playing keyed them last.
#[derive(Debug, Clone, Default)]
pub struct Values(BTreeMap<u32, Vec<f32>>);

impl Values {
    pub fn of(emitter: &Emitter) -> Values {
        Values(emitter.rest.clone())
    }

    /// Clip `clip` at `at` seconds over these.
    pub fn key(&mut self, emitter: &Emitter, clip: &str, at: f32) {
        let Some(keys) = emitter.clips.get(clip) else {
            return;
        };
        for (kind, keys) in keys {
            let value = self.0.entry(*kind).or_default();
            value.clear();
            let (first, last) = (&keys[0], &keys[keys.len() - 1]);
            if at <= first.0 {
                value.extend_from_slice(&first.1);
            } else if at >= last.0 {
                value.extend_from_slice(&last.1);
            } else {
                let next = keys
                    .iter()
                    .position(|(time, _)| *time > at)
                    .unwrap_or(keys.len() - 1);
                let (a, b) = (&keys[next - 1], &keys[next]);
                let f = (at - a.0) / (b.0 - a.0).max(f32::EPSILON);
                value.extend(a.1.iter().zip(&b.1).map(|(a, b)| a + (b - a) * f));
            }
        }
    }

    fn get(&self, kind: u32) -> Option<f32> {
        self.0.get(&kind).and_then(|v| v.first().copied())
    }

    fn or(&self, kind: u32, default: f32) -> f32 {
        self.get(kind).unwrap_or(default)
    }

    /// Its birthrate now (the dumps).
    pub fn birthrate(&self) -> f32 {
        self.or(emit::BIRTHRATE, 0.0)
    }

    fn colour(&self, kind: u32) -> Option<Vec3> {
        let v = self.0.get(&kind)?;
        (v.len() >= 3).then(|| Vec3::new(v[0], v[1], v[2]))
    }

    /// From start through middle to end at `f` of a life; a missing start
    /// is 1, a missing end the start.
    fn three(&self, [start, middle, end]: [u32; 3], f: f32) -> f32 {
        let mid = self.or(emit::PERCENT_MID, 0.5).clamp(0.01, 0.99);
        let start = self.get(start).unwrap_or(1.0);
        let end = self.get(end).unwrap_or(start);
        match self.get(middle) {
            Some(middle) if f < mid => start + (middle - start) * f / mid,
            Some(middle) => middle + (end - middle) * (f - mid) / (1.0 - mid),
            None => start + (end - start) * f,
        }
    }

    /// How far through its life a particle `age` seconds old is: through
    /// its frames over and over for one that lives for ever.
    fn share(&self, age: f32) -> f32 {
        let life = self.or(emit::LIFE_EXP, 1.0);
        if life >= 0.0 {
            return (age / life.max(f32::EPSILON)).clamp(0.0, 1.0);
        }
        let start = self.or(emit::FRAME_START, 0.0);
        let frames = (self.or(emit::FRAME_END, start) - start).abs().floor() + 1.0;
        let length = frames / self.or(emit::FPS, 0.0);
        if length.is_finite() && length > 0.0 {
            (age % length) / length
        } else {
            0.0
        }
    }

    fn colour_at(&self, f: f32) -> Vec3 {
        let mid = self.or(emit::PERCENT_MID, 0.5).clamp(0.01, 0.99);
        let start = self.colour(emit::COLOR_START).unwrap_or(Vec3::ONE);
        let end = self.colour(emit::COLOR_END).unwrap_or(start);
        match self.colour(emit::COLOR_MID) {
            Some(middle) if f < mid => start.lerp(middle, f / mid),
            Some(middle) => middle.lerp(end, (f - mid) / (1.0 - mid)),
            None => start.lerp(end, f),
        }
    }
}

/// Where a point-to-point particle is `t` of its life on, from where it was
/// born to `to`: a cubic curve whose inner points stand off the ends along
/// the emitter's z by `p2p_bezier2` and `p2p_bezier3` of the way's length
/// [verify against the game's curve].
fn bezier(from: Vec3, to: Vec3, along: Vec3, (out, back): (f32, f32), t: f32) -> Vec3 {
    let reach = from.distance(to);
    let (a, b) = (from + along * reach * out, to + along * reach * back);
    let s = 1.0 - t;
    from * (s * s * s) + a * (3.0 * s * s * t) + b * (3.0 * s * t * t) + to * (t * t * t)
}

/// `particle`'s way on from `before`, if it met a surface: turned back off
/// it, slowed by `bounce`, put `BOUNCE_OFF` out; at rest there once slower
/// than `REST_SPEED_SQ` (the executable's emitter step).
fn bounce_off(particle: &mut Particle, before: Vec3, surfaces: Surfaces, bounce: f32) {
    let Some((met, normal)) = surfaces(before, particle.at) else {
        return;
    };
    let v = particle.velocity;
    particle.velocity = (v - 2.0 * v.dot(normal) * normal) * bounce;
    particle.at = met + normal * BOUNCE_OFF;
    if particle.velocity.length_squared() < REST_SPEED_SQ {
        particle.rest = true;
        particle.velocity = Vec3::ZERO;
        particle.at = met + normal * REST_OFF;
    }
}

/// A particle, in its emitter's space or the world's (metres, seconds).
#[derive(Debug, Clone, Copy)]
struct Particle {
    at: Vec3,
    velocity: Vec3,
    /// The way it was sent at its birth: the emitter's z turned by the
    /// spread, a unit vector in the particle's space. An
    /// `Aligned_to_Particle_Dir` quad lies along it for the particle's whole
    /// life, whatever gravity, drag or a reference node do to its velocity.
    heading: Vec3,
    age: f32,
    /// Turned this far (radians), at this rate, about this axis (a chunk's;
    /// a quad turns in its plane).
    turned: f32,
    spin: f32,
    axis: Vec3,
    /// Its frame run's start (a random one's).
    first: f32,
    /// Where it was born.
    from: Vec3,
    /// A `Motion_Blur` particle's tail: a point that follows it, closing
    /// the share `min(dt, blurLength) / blurLength` of the gap each step,
    /// as the executable keeps one; the streak is drawn from it.
    trail: Vec3,
    /// It came to rest on a surface: it lies there, still.
    rest: bool,
}

/// What an emitter's glowing particles light (`Spray::glow`): their
/// colour, and how much of them there is (their alphas summed).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glow {
    pub colour: Vec3,
    pub weight: f32,
}

/// An emitter's particles, the births its fountain owes (`fountain_births`), and where it was; a
/// lightning emitter's bolts (segments in its space) and how long until it
/// makes them anew.
#[derive(Debug, Clone)]
pub struct Particles {
    list: Vec<Particle>,
    owed: f32,
    born_single: bool,
    seed: u32,
    limit: usize,
    was: Option<Vec3>,
    /// How fast the emitter moved over its last step (its space's units a
    /// second): a streak riding with it is drawn along it.
    moving: Vec3,
    bolts: Vec<(Vec3, Vec3)>,
    next_bolt: f32,
    /// How much bigger its particles are drawn than their sizes, riding
    /// with their emitter (`Spray::grow`: an own muzzle flash before the
    /// eyes, `first_person::FLASH_SCALE`); 1 unless its drawer says.
    pub grown: f32,
    /// What its particles' colours are multiplied by (`Spray::tint`: a
    /// gun's flash, as its bolt's colour); white unless its drawer says.
    pub tint: Vec3,
    /// The room's light that its particles' colours are also multiplied by
    /// (`light_toward`), as it eases toward the room's. `None` while they
    /// keep the area's flat ambient.
    light: Option<Vec3>,
}

impl Particles {
    /// How many are alive (the dumps).
    pub fn live(&self) -> usize {
        self.list.len() + self.bolts.len()
    }

    /// None alive, its rolls begun at `seed`, keeping `limit` at the most.
    pub fn new(seed: u32, limit: usize) -> Particles {
        Particles {
            list: Vec::new(),
            owed: 0.0,
            born_single: false,
            seed: seed.max(1),
            limit,
            was: None,
            moving: Vec3::ZERO,
            bolts: Vec::new(),
            next_bolt: 0.0,
            grown: 1.0,
            tint: Vec3::ONE,
            light: None,
        }
    }

    /// Its particles lit by the room's light `target` (`particle_light`),
    /// `dt` seconds on. The light eases toward the target
    /// (`particle_light::eased`). With no particle alive it takes the
    /// target at once, since nothing shows the change. An emitter that does
    /// not take the room's light (`Emitter::room_lit`), or a target of
    /// `None`, leaves its particles in the area's flat ambient.
    fn light_toward(&mut self, emitter: &Emitter, target: Option<Vec3>, dt: f32) {
        let target = target.filter(|_| emitter.room_lit());
        self.light = match (self.light, target) {
            (Some(now), Some(target)) if self.live() > 0 => {
                Some(crate::particle_light::eased(now, target, dt))
            }
            (_, target) => target,
        };
    }

    /// None alive and none owed, as new (its rolls go on).
    pub fn clear(&mut self) {
        let (grown, tint) = (self.grown, self.tint);
        *self = Particles::new(self.seed, self.limit);
        (self.grown, self.tint) = (grown, tint);
    }

    /// In [-1, 1).
    fn random(&mut self) -> f32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// How many a fountain bears `dt` seconds on. A birth rate under one
    /// a second bears nothing, whatever its random birth rate; a higher
    /// one is moved, each step, by a whole number below the random birth
    /// rate, up or down (not below 0), and its births are owed by the
    /// second, the fraction kept for the next step (QUIRKS Q-0279: the
    /// executable's count follows the frame rate instead).
    fn fountain_births(&mut self, values: &Values, dt: f32) -> u32 {
        let rate = values.or(emit::BIRTHRATE, 0.0);
        if rate < 1.0 {
            return 0;
        }
        let spread = values.or(emit::RANDOM_BIRTHRATE, 0.0).trunc() as i32;
        let now = if spread > 0 {
            let by = ((self.random() * 0.5 + 0.5) * spread as f32) as i32 % spread;
            let by = if self.random() >= 0.0 { by } else { -by };
            (rate + by as f32).max(0.0)
        } else {
            rate
        };
        self.owed += now * dt;
        let count = self.owed.floor();
        self.owed -= count;
        count as u32
    }

    fn born(&mut self, emitter: &Emitter, values: &Values, space: Mat4, moving: Vec3) {
        if self.list.len() >= self.limit {
            return;
        }
        let (w, h) = (
            values.or(emit::X_SIZE, 0.0) * SIZE_SCALE / 2.0,
            values.or(emit::Y_SIZE, 0.0) * SIZE_SCALE / 2.0,
        );
        let at = Vec3::new(self.random() * w, self.random() * h, 0.0);
        // Turned off its z by up to half its spread, then anywhere round
        // it; as fast as its velocity, up or down by up to its random one
        // (the executable's birth).
        let tilt = (self.random() * 0.5 + 0.5) * values.or(emit::SPREAD, 0.0) / 2.0;
        let round = (self.random() * 0.5 + 0.5) * std::f32::consts::TAU;
        let way = Quat::from_rotation_z(round) * Quat::from_rotation_x(tilt) * Vec3::Z;
        let speed = values.or(emit::VELOCITY, 0.0) + self.random() * values.or(emit::RAND_VEL, 0.0);
        let (at, velocity, heading) = if emitter.world {
            let way = space.transform_vector3(way).normalize_or_zero();
            let inherited = if emitter.inherit_velocity {
                moving
            } else {
                Vec3::ZERO
            };
            (space.transform_point3(at), way * speed + inherited, way)
        } else {
            (at, way * speed, way)
        };
        // A spinning one starts turned anywhere; a still one square on.
        let spin = values.or(emit::PARTICLE_ROT, 0.0);
        let turned = if spin == 0.0 {
            0.0
        } else {
            self.random() * std::f32::consts::PI
        };
        let axis = Vec3::new(self.random(), self.random(), self.random()).normalize_or(Vec3::Z);
        let first = if emitter.random_frame {
            (self.random() * 0.5 + 0.5) * 4096.0
        } else {
            0.0
        };
        self.list.push(Particle {
            at,
            velocity,
            heading,
            age: 0.0,
            turned,
            spin,
            axis,
            first,
            from: at,
            trail: at,
            rest: false,
        });
    }

    /// `dt` seconds on, with `values`; `detonated` when a clip passed a
    /// `detonate` event; `space` the emitter's transform and `surfaces`
    /// what its particles' ways meet (game space); `target` a
    /// point-to-point emitter's reference node (in its space). Without
    /// `births`, its birth rate counts as 0: a model gone from view leaves
    /// its particles to live out their lives.
    pub fn step(
        &mut self,
        emitter: &Emitter,
        values: &Values,
        (dt, detonated, births): (f32, bool, bool),
        (space, surfaces): (Mat4, Option<Surfaces>),
        target: Option<Vec3>,
    ) {
        let here = space.w_axis.truncate();
        let moving = match self.was.replace(here) {
            Some(was) if dt > 0.0 => (here - was) / dt,
            _ => self.moving,
        };
        self.moving = moving;
        let life = values.or(emit::LIFE_EXP, 1.0);
        let fall = values.or(emit::MASS, 0.0) * GRAVITY;
        let down = if emitter.world {
            Vec3::NEG_Z
        } else {
            space
                .inverse()
                .transform_vector3(Vec3::NEG_Z)
                .normalize_or_zero()
        };
        // Bouncing off what they meet: those kept where they were born.
        let surfaces = surfaces.filter(|_| emitter.bounce && emitter.world);
        let bounce = values.or(emit::BOUNCE_CO, 0.0);
        // A point-to-point emitter's particles head for its reference node
        // (the beams' flame spray and rings), leaving along its z.
        let (goal, along) = match target {
            Some(target) if emitter.world => (
                Some(space.transform_point3(target)),
                space.transform_vector3(Vec3::Z).normalize_or_zero(),
            ),
            target => (target, Vec3::Z),
        };
        let pull = values.or(emit::GRAV, 0.0);
        let drag = values.or(emit::DRAG, 0.0).max(0.0);
        let damp = if drag > 0.0 { (-drag * dt).exp() } else { 1.0 };
        let blur = values.or(emit::BLUR_LENGTH, 0.0);
        let follows = match blur > 0.0 {
            true => dt.min(blur) / blur,
            false => 1.0,
        };
        let bends = (
            values.or(emit::P2P_BEZIER2, 0.0),
            values.or(emit::P2P_BEZIER3, 0.0),
        );
        let along_len_sq = along.length_squared();
        let check_ortho = emitter.facing == Facing::Linked && along_len_sq > 1e-6;
        for particle in &mut self.list {
            particle.age += dt;
            let before = particle.at;
            match (emitter.p2p, goal) {
                (Some(P2p::Bezier), Some(goal)) => {
                    let linked_ortho = if check_ortho {
                        let chord = goal - particle.from;
                        let chord_len_sq = chord.length_squared();
                        let dot = along.dot(chord);
                        chord_len_sq > 1e-6 && dot * dot < 0.0625 * along_len_sq * chord_len_sq
                    } else {
                        false
                    };
                    let reach_life = if linked_ortho { life.min(0.15) } else { life };
                    let t = if reach_life > 0.0 {
                        (particle.age / reach_life).min(1.0)
                    } else {
                        1.0
                    };
                    particle.at = if linked_ortho {
                        particle.from.lerp(goal, t)
                    } else {
                        bezier(particle.from, goal, along, bends, t)
                    };
                    particle.turned += particle.spin * dt;
                    continue;
                }
                (Some(P2p::Gravity), Some(goal)) => {
                    particle.velocity = (particle.velocity
                        + (goal - particle.at).normalize_or_zero() * pull * dt)
                        * damp;
                    particle.at += particle.velocity * dt;
                }
                _ if particle.rest => {}
                // Moved, then falling faster (the executable's order).
                _ => {
                    particle.at += particle.velocity * dt;
                    particle.velocity = (particle.velocity + down * fall * dt) * damp;
                }
            }
            particle.turned += particle.spin * dt;
            if let Some(surfaces) = surfaces
                && !particle.rest
            {
                bounce_off(particle, before, surfaces, bounce);
            }
            if emitter.facing == Facing::MotionBlur {
                particle.trail += (particle.at - particle.trail) * follows;
            }
        }
        if life >= 0.0 {
            self.list.retain(|particle| particle.age < life);
        }
        match emitter.update {
            Update::Fountain if births => {
                for _ in 0..self.fountain_births(values, dt) {
                    self.born(emitter, values, space, moving);
                }
            }
            Update::Single => {
                if values.or(emit::BIRTHRATE, 1.0).trunc() as i32 == 0 {
                    self.list.clear();
                    self.born_single = false;
                } else if births && self.list.is_empty() && (!self.born_single || emitter.looping) {
                    self.born_single = true;
                    self.born(emitter, values, space, moving);
                }
            }
            Update::Explosion if detonated => {
                let count = match births {
                    true => values.or(emit::BIRTHRATE, 1.0).max(1.0) as usize,
                    false => 1,
                };
                for _ in 0..count {
                    self.born(emitter, values, space, moving);
                }
            }
            _ => {}
        }
    }

    /// A weather emitter's particles `dt` seconds on (EXE-NOTES
    /// `WEATHER_HOLD`, `WEATHER_WIND`): pushed by the wind when the area's
    /// wind moves them, then each folded into the square round the camera
    /// (`crate::weather_data::wrapped`). Only those kept where they were born.
    fn hold(&mut self, emitter: &Emitter, weather: WeatherSpray, dt: f32) {
        if !emitter.world {
            return;
        }
        let push = if emitter.wind {
            weather.wind.extend(0.0) * dt
        } else {
            Vec3::ZERO
        };
        for particle in &mut self.list {
            particle.at = crate::weather_data::wrapped(particle.at + push, weather.centre);
        }
    }

    /// A lightning emitter `dt` seconds on: every `lightningDelay` its bolt
    /// made anew (reone's reading), from a random point of the emitter's
    /// size to `target` (its reference node, in its space) in
    /// `lightningSubDiv` + 1 segments, each strayed across by up to half the
    /// `lightningRadius`; none without a target or births.
    pub fn lightning(&mut self, values: &Values, dt: f32, target: Option<Vec3>, births: bool) {
        let Some(target) = target.filter(|_| births) else {
            self.bolts.clear();
            return;
        };
        self.next_bolt -= dt;
        if self.next_bolt > 0.0 && !self.bolts.is_empty() {
            return;
        }
        self.next_bolt = values.or(emit::LIGHTNING_DELAY, 0.0).max(1.0 / 60.0);
        let (w, h) = (
            values.or(emit::X_SIZE, 0.0) * SIZE_SCALE / 2.0,
            values.or(emit::Y_SIZE, 0.0) * SIZE_SCALE / 2.0,
        );
        let from = Vec3::new(self.random() * w, self.random() * h, 0.0);
        let parts = values.or(emit::LIGHTNING_SUBDIV, 0.0).clamp(0.0, 64.0) as usize + 1;
        let length = (target.z - from.z).abs() / parts as f32;
        // A beam's (no radius of its own) strays by its width [verify].
        let half = match values.or(emit::LIGHTNING_RADIUS, 0.0) {
            0.0 => bolt_width(values) / 2.0,
            radius => radius / 2.0,
        };
        self.bolts.clear();
        let mut at = from;
        for _ in 1..parts {
            let way = (target - at).normalize_or_zero();
            let stray = Vec3::new(self.random() * half, self.random() * half, 0.0);
            let next = at + way * length + stray;
            self.bolts.push((at, next));
            at = next;
        }
        self.bolts.push((at, target));
    }

    /// A lightning emitter's bolts as quads (game space) into `out`: each
    /// segment `lightningScale` wide, long along it, turned to the camera
    /// (`right`, `up`).
    fn bolt_quads(&self, values: &Values, space: Mat4, (right, up): (Vec3, Vec3), out: &mut Shape) {
        let colour = values.colour_at(0.0);
        let alpha = values.or(emit::ALPHA_START, 1.0).clamp(0.0, 1.0);
        let rgba = [colour.x, colour.y, colour.z, alpha];
        let half = bolt_width(values) / 2.0;
        let toward = right.cross(up).normalize_or(Vec3::Z);
        for (from, to) in &self.bolts {
            let (a, b) = (space.transform_point3(*from), space.transform_point3(*to));
            let along = (b - a).normalize_or_zero();
            let across = along.cross(toward).normalize_or(right) * half;
            for (corner, uv) in [
                (a - across, [0.0, 1.0]),
                (a + across, [1.0, 1.0]),
                (b + across, [1.0, 0.0]),
                (b - across, [0.0, 0.0]),
            ] {
                out.positions.push(corner.to_array());
                out.uvs.push(uv);
                out.colours.push(rgba);
            }
        }
    }

    /// A linked emitter's ribbon as quads (game space) into `out`: from each
    /// particle to the next born, its width each end's size, turned to the
    /// camera (`right`, `up`); the texture's u across, v along the ribbon.
    fn linked_quads(
        &self,
        emitter: &Emitter,
        values: &Values,
        space: Mat4,
        (right, up): (Vec3, Vec3),
        out: &mut Shape,
    ) {
        let toward = right.cross(up).normalize_or(Vec3::Z);
        let mut points: Vec<(Vec3, f32, [f32; 4])> = self
            .shown(emitter, values, space)
            .map(|(_, centre, f, rgba)| {
                let size = values.three([emit::SIZE_START, emit::SIZE_MID, emit::SIZE_END], f);
                (centre, size * self.grown(emitter) / 2.0, rgba)
            })
            .collect();
        // For point-to-point linked ribbons (e.g. Sniper Shot's LazerSight),
        // `self.shown` already puts `points` in world/game space (even when
        // `!emitter.world`), and `self.list` is oldest-first (`points.last()` is
        // the newest particle at the muzzle). Anchor the muzzle end at the
        // emitter's world origin so discrete spawn ticks neither open a gap at
        // the barrel nor draw a stray vertex toward `(0, 0, 0)`.
        if emitter.p2p.is_some()
            && let Some(&(last, w, rgba)) = points.last()
        {
            let origin = space.w_axis.truncate();
            if origin.distance_squared(last) > 1e-6 {
                points.push((origin, w, rgba));
            }
        }
        let last = points.len().saturating_sub(1).max(1) as f32;
        for (k, pair) in points.windows(2).enumerate() {
            let [(a, wa, ca), (b, wb, cb)] = [pair[0], pair[1]];
            let across = (b - a).cross(toward).normalize_or(right);
            let (va, vb) = (k as f32 / last, (k + 1) as f32 / last);
            for (corner, uv, rgba) in [
                (a - across * wa, [0.0, va], ca),
                (a + across * wa, [1.0, va], ca),
                (b + across * wb, [1.0, vb], cb),
                (b - across * wb, [0.0, vb], cb),
            ] {
                out.positions.push(corner.to_array());
                out.uvs.push(uv);
                out.colours.push(rgba);
            }
        }
    }

    /// How much bigger `emitter`'s particles are drawn than their sizes:
    /// `grown` riding with it, as born left in the world.
    fn grown(&self, emitter: &Emitter) -> f32 {
        if emitter.world { 1.0 } else { self.grown }
    }

    /// The box (game space) its quads stay within, `space` its emitter's
    /// transform: none for a bolt, a ribbon or none alive (drawn whatever
    /// the view).
    fn bounds(&self, emitter: &Emitter, values: &Values, space: Mat4) -> Option<(Vec3, Vec3)> {
        if emitter.update == Update::Lightning || emitter.facing == Facing::Linked {
            return None;
        }
        let size = [emit::SIZE_START, emit::SIZE_MID, emit::SIZE_END]
            .map(|kind| values.or(kind, 0.0))
            .into_iter()
            .fold(0.0, f32::max);
        // A quad's corner, however it turns; a streak's tail besides.
        let reach = size * self.grown(emitter) / 2.0 * std::f32::consts::SQRT_2
            + self.moving.length() * STREAK_S;
        let place = |at: Vec3| match emitter.world {
            true => at,
            false => space.transform_point3(at),
        };
        let mut points = self.list.iter().flat_map(|particle| {
            let trail = (emitter.facing == Facing::MotionBlur).then_some(particle.trail);
            std::iter::once(particle.at).chain(trail).map(place)
        });
        let first = points.next()?;
        let (low, high) = points.fold((first, first), |(low, high), at| {
            (low.min(at), high.max(at))
        });
        Some((low - reach, high + reach))
    }

    /// What its glowing particles light about them: only an added
    /// emitter's (`Lighten`: sparks, flares, lightning, not smoke), each
    /// particle's colour weighted by its alpha, a bolt's at its emitter's
    /// starting colour; none with nothing alive.
    fn glow(&self, emitter: &Emitter, values: &Values) -> Option<Glow> {
        if emitter.blend != Blend::Lighten {
            return None;
        }
        let bolt_colour = values.colour_at(0.0) * self.tint;
        let lit = (self.list.iter())
            .map(|particle| {
                let f = values.share(particle.age);
                let alpha = values.three([emit::ALPHA_START, emit::ALPHA_MID, emit::ALPHA_END], f);
                (values.colour_at(f) * self.tint, alpha.clamp(0.0, 1.0))
            })
            .chain(self.bolts.iter().map(|_| (bolt_colour, 1.0)));
        let (mut colour, mut weight) = (Vec3::ZERO, 0.0);
        for (rgb, alpha) in lit {
            colour += rgb * alpha;
            weight += alpha;
        }
        (weight > f32::EPSILON).then(|| Glow {
            colour: colour / weight,
            weight,
        })
    }

    /// Each particle's place (game space), share of its life and colour.
    fn shown<'a>(
        &'a self,
        emitter: &'a Emitter,
        values: &'a Values,
        space: Mat4,
    ) -> impl Iterator<Item = (&'a Particle, Vec3, f32, [f32; 4])> + 'a {
        self.list.iter().map(move |particle| {
            let f = values.share(particle.age);
            let alpha = values.three([emit::ALPHA_START, emit::ALPHA_MID, emit::ALPHA_END], f);
            let colour = values.colour_at(f) * self.tint * self.light.unwrap_or(Vec3::ONE);
            let centre = if emitter.world {
                particle.at
            } else {
                space.transform_point3(particle.at)
            };
            let rgba = [colour.x, colour.y, colour.z, alpha.clamp(0.0, 1.0)];
            (particle, centre, f, rgba)
        })
    }

    /// The quads to draw (game space) into `out`: `space` the emitter's
    /// transform, `right` and `up` the camera's (game space).
    #[allow(clippy::too_many_arguments)]
    pub fn quads(
        &self,
        emitter: &Emitter,
        values: &Values,
        space: Mat4,
        (right, up): (Vec3, Vec3),
        trim: Option<&TrimTable>,
        view: Option<QuadView>,
        out: &mut Shape,
    ) {
        if emitter.update == Update::Lightning {
            self.bolt_quads(values, space, (right, up), out);
            return;
        }
        if emitter.facing == Facing::Linked {
            self.linked_quads(emitter, values, space, (right, up), out);
            return;
        }
        let (frames_from, frames_to) = (
            values.or(emit::FRAME_START, 0.0),
            values.or(emit::FRAME_END, values.or(emit::FRAME_START, 0.0)),
        );
        let fps = values.or(emit::FPS, 0.0);
        let span = (frames_to - frames_from).abs().floor() + 1.0;
        let [gx, gy] = emitter.grid.map(|g| g.max(1));
        let (axis_x, axis_y) = match emitter.facing {
            Facing::Camera | Facing::AlignedWorldZ | Facing::MotionBlur | Facing::Linked => {
                (right, up)
            }
            Facing::WorldZ => (Vec3::X, Vec3::Y),
            Facing::LocalZ | Facing::AlignedDirection => (
                space.transform_vector3(Vec3::X).normalize_or(Vec3::X),
                space.transform_vector3(Vec3::Y).normalize_or(Vec3::Y),
            ),
        };
        let upright = if axis_y.z < 0.0 { Vec3::NEG_Z } else { Vec3::Z };
        let trim_facing = matches!(
            emitter.facing,
            Facing::Camera | Facing::WorldZ | Facing::LocalZ | Facing::AlignedWorldZ
        );
        let can_trim = trim_facing && crate::render_options::particle_trim_enabled();
        let has_size_y = [emit::SIZE_START_Y, emit::SIZE_MID_Y, emit::SIZE_END_Y]
            .into_iter()
            .any(|k| values.or(k, 0.0) > 0.0);
        for (particle, centre, f, rgba) in self.shown(emitter, values, space) {
            let grown = self.grown(emitter) / 2.0;
            let size = values.three([emit::SIZE_START, emit::SIZE_MID, emit::SIZE_END], f) * grown;
            let size_y = if has_size_y {
                values.three([emit::SIZE_START_Y, emit::SIZE_MID_Y, emit::SIZE_END_Y], f) * grown
            } else {
                size
            };
            if can_trim && (size.max(size_y) <= 1e-4 || rgba[3] <= 0.0) {
                continue;
            }
            // At its frames a second, round its run (the asteroids
            // tumbling); else once over its life (reone).
            // Frames on from its first, the run's way (a run may go down).
            let step = if fps > 0.0 {
                (particle.age * fps + particle.first).floor() % span
            } else {
                ((span - 1.0) * f + particle.first).round() % span
            };
            let way = if frames_to < frames_from { -1.0 } else { 1.0 };
            let frame = (frames_from + way * step).max(0.0) as u32 % (gx * gy);
            let (column, row) = ((frame % gx) as f32, (frame / gx) as f32);
            let (u0, v0) = (column / gx as f32, row / gy as f32);
            let (u1, v1) = (u0 + 1.0 / gx as f32, v0 + 1.0 / gy as f32);
            let (sin, cos) = particle.turned.sin_cos();
            let spun = (axis_x * cos + axis_y * sin) * size;
            let (x, y) = match emitter.facing {
                Facing::AlignedWorldZ => (spun, upright * size_y),
                Facing::AlignedDirection => {
                    // K1's executable gives each particle the emitter's
                    // turn at its birth and lays the quad on that turn's x
                    // and z for good: Manaan's surf, pulled back to its
                    // reference node, stays flat on the sea instead of
                    // standing up through the walkways when it stops.
                    let heading = if emitter.world {
                        particle.heading
                    } else {
                        space.transform_vector3(particle.heading)
                    };
                    let along = heading.normalize_or(axis_y);
                    (square_to(along, axis_x, axis_y) * size, along * size_y)
                }
                _ => (spun, (axis_y * cos - axis_x * sin) * size_y),
            };
            if emitter.facing == Facing::MotionBlur {
                // A streak faces the camera, long from its tail to it.
                // One riding with its emitter streaks along the
                // emitter's own way (a bolt's `zap`).
                let tail = match emitter.world {
                    true => particle.trail,
                    false if self.moving.length_squared() > STREAK_SPEED_SQ => {
                        centre - self.moving * STREAK_S
                    }
                    false => space.transform_point3(particle.trail),
                };
                let gap = centre - tail;
                let seen = right * gap.dot(right) + up * gap.dot(up);
                let (x, y, tail, centre) = match seen.length() > f32::EPSILON {
                    true => {
                        let along = seen.normalize();
                        let across = right * along.dot(up) - up * along.dot(right);
                        (across * size, along * size_y, tail, centre)
                    }
                    false => (x, y, centre, centre),
                };
                for (corner, uv) in [
                    (tail - x - y, [u0, v0]),
                    (tail + x - y, [u1, v0]),
                    (centre + x + y, [u1, v1]),
                    (centre - x + y, [u0, v1]),
                ] {
                    out.positions.push(corner.to_array());
                    out.uvs.push(uv);
                    out.colours.push(rgba);
                }
                continue;
            }
            let rect = if can_trim && let (Some(table), Some(quad_view)) = (trim, view) {
                let untrimmed = [
                    centre - x - y,
                    centre + x - y,
                    centre + x + y,
                    centre - x + y,
                ];
                let normal = x.cross(y).normalize_or_zero();
                match table.rect_for(frame, emitter.facing, untrimmed, normal, size, quad_view) {
                    Some(rect) => rect,
                    None => continue,
                }
            } else {
                TrimRect::FULL
            };
            let du = u1 - u0;
            let dv = v1 - v0;
            let tu0 = u0 + rect.u0 * du;
            let tu1 = u0 + rect.u1 * du;
            let tv0 = v0 + rect.v0 * dv;
            let tv1 = v0 + rect.v1 * dv;
            let kx0 = 2.0 * rect.u0 - 1.0;
            let kx1 = 2.0 * rect.u1 - 1.0;
            let ky0 = 2.0 * rect.v0 - 1.0;
            let ky1 = 2.0 * rect.v1 - 1.0;
            // The texture's rows go up bottom first (as the models' UVs read
            // them), so the cell's low v is its picture's foot (reone).
            for (corner, uv) in [
                (centre + x * kx0 + y * ky0, [tu0, tv0]),
                (centre + x * kx1 + y * ky0, [tu1, tv0]),
                (centre + x * kx1 + y * ky1, [tu1, tv1]),
                (centre + x * kx0 + y * ky1, [tu0, tv1]),
            ] {
                out.positions.push(corner.to_array());
                out.uvs.push(uv);
                out.colours.push(rgba);
            }
        }
    }

    /// Each particle as `chunk`'s triangles (game space) into `out`, turned
    /// about its own axis, at the model's own size [verify].
    pub fn chunks(
        &self,
        emitter: &Emitter,
        values: &Values,
        space: Mat4,
        chunk: &Chunk,
        out: &mut Shape,
    ) {
        for (particle, centre, _, rgba) in self.shown(emitter, values, space) {
            let turn = Quat::from_axis_angle(particle.axis, particle.turned);
            let base = out.positions.len() as u32;
            for (p, uv) in chunk.positions.iter().zip(&chunk.uvs) {
                out.positions
                    .push((centre + turn * Vec3::from_array(*p)).to_array());
                out.uvs.push(*uv);
                out.colours.push(rgba);
            }
            out.indices.extend(chunk.indices.iter().map(|i| base + i));
        }
    }
}

/// The side of a quad long along `along` (a unit vector): `x` turned square
/// to it, else `y`.
fn square_to(along: Vec3, x: Vec3, y: Vec3) -> Vec3 {
    let square = |v: Vec3| (v - along * along.dot(v)).normalize_or_zero();
    let side = square(x);
    if side == Vec3::ZERO { square(y) } else { side }
}

/// How wide a lightning emitter's bolts are drawn (metres): its
/// `lightningScale`, else (the beams', which set none) its particles'
/// starting size [verify].
fn bolt_width(values: &Values) -> f32 {
    match values.or(emit::LIGHTNING_SCALE, 0.0) {
        0.0 => values.or(emit::SIZE_START, 0.0),
        scale => scale,
    }
}

/// The events `clip` passes between `from` and `to` seconds of it, by
/// name: a `to` before `from` is a loop's wrap, the clip's end (its last
/// frame too) to the end and then its start to `to`.
pub fn passed(clip: &AnimationIr, from: f32, to: f32) -> impl Iterator<Item = &str> {
    clip.events
        .iter()
        .filter(move |(at, _)| {
            if to < from {
                (*at >= from && *at <= clip.length) || *at < to
            } else {
                *at >= from && *at < to
            }
        })
        .map(|(_, name)| name.as_str())
}

/// The events `clip` passes as the time it has played goes from `from` to
/// `to` seconds. The two times count from the clip's start and run on past
/// its end, so a loop's second round starts at its length. Time that did
/// not move on, or went back, passes nothing. A `looped` clip wraps only
/// when its time runs past its end, and a step longer than the whole clip
/// passes each event once.
pub fn passed_since(clip: &AnimationIr, (from, to): (f32, f32), looped: bool) -> Vec<&str> {
    let length = clip.length;
    if to <= from {
        return Vec::new();
    }
    if !looped || length <= 0.0 {
        return passed(clip, from, to).collect();
    }
    if to - from >= length {
        return clip.events.iter().map(|(_, name)| name.as_str()).collect();
    }
    passed(clip, from % length, to % length).collect()
}

/// Whether `clip` passes a `detonate` event between `from` and `to`
/// seconds of it (`passed`).
pub fn detonates(clip: &AnimationIr, from: f32, to: f32) -> bool {
    passed(clip, from, to).any(|name| name.eq_ignore_ascii_case("detonate"))
}

/// Whether `clip` passed a `detonate` event in the `dt` seconds up to its
/// moment `at`, `elapsed` seconds after it began: a looping clip whose
/// moment has just come round (`elapsed` past `at`) passes its end first.
/// A clip whose time did not move on (`dt` of 0, as while the game is
/// paused) passes nothing, even when it stands on an event.
pub fn detonates_over(clip: &AnimationIr, (at, elapsed): (f32, f32), dt: f32) -> bool {
    if dt <= 0.0 {
        return false;
    }
    let from = if elapsed > at && at < dt {
        at - dt + clip.length
    } else {
        at - dt.min(at)
    };
    detonates(clip, from, at + f32::EPSILON)
}

/// A mesh whose alpha or self-illumination a clip keys, with a material of
/// its own: its node, and its alpha and self-illumination now (the rest
/// pose's until a clip keys them; then where the last clip left them).
/// `looks` are a mesh's whose alpha is keyed (`material::Looks`): it is
/// drawn with its opaque surface while its alpha is 1 and blended while it
/// is below 1.
pub struct Lit {
    node: usize,
    material: Handle<OdysseyMaterial>,
    alpha: f32,
    illum: [f32; 3],
    looks: Option<material::Looks>,
}

impl Lit {
    pub fn material(&self) -> bevy::asset::AssetId<OdysseyMaterial> {
        self.material.id()
    }

    /// Back to its mesh's own alpha and self-illumination (`ir` its model).
    pub fn reset(&mut self, ir: &ModelIr) {
        if let Some(mesh) = ir.meshes.iter().find(|mesh| mesh.node == self.node) {
            (self.alpha, self.illum) = (mesh.alpha, mesh.self_illum);
        }
    }

    /// What `clip` keys on its node `at` seconds in, over what it shows.
    pub fn key(&mut self, fx: &ModelFx, clip: &str, at: f32) {
        let keyed = fx
            .surfaces
            .get(clip)
            .and_then(|surfaces| surfaces.get(&self.node));
        if let Some(keys) = keyed {
            self.alpha = sample_alpha(&keys.alpha, at).unwrap_or(self.alpha);
            self.illum = sample_illum(&keys.illum, at).unwrap_or(self.illum);
        }
    }

    /// Its material made to show its alpha and self-illumination: through
    /// its slot (`crate::material::Animated`), else (no slot left, or no slots
    /// where no material plugin runs) the material itself.
    pub fn show(
        &self,
        materials: &mut Assets<OdysseyMaterial>,
        animated: Option<&mut crate::material::Animated>,
    ) {
        self.surface(materials);
        let illum = Vec3::from_array(self.illum);
        if animated.is_some_and(|animated| {
            animated.light(self.material.id(), (self.alpha, illum), materials)
        }) {
            return;
        }
        let glow = illum.extend(1.0);
        if materials
            .get(&self.material)
            .is_some_and(|m| m.params.tint.w != self.alpha || m.params.self_illum != glow)
            && let Some(mut material) = materials.get_mut(&self.material)
        {
            material.params.tint.w = self.alpha;
            material.params.self_illum = glow;
        }
    }

    /// Its material blended while its keyed alpha is below 1, and drawn
    /// with its opaque surface again once the alpha is back at 1. KOTOR's
    /// executable blends a mesh only while its alpha is below 1. Blended,
    /// a mesh writes no depth, so a body whose clip keys its alpha at 1
    /// showed its far arm through its chest: the Star Forge's captive Jedi
    /// (`plc_endcorps`, its `torso` keyed 1 in its `default` clip; issue
    /// 408). The same holds for a mesh blended at rest by its own alpha
    /// and keyed up to 1: the captives' drained bodies. The surface changes
    /// only when the alpha crosses 1, so the material is not rebuilt every
    /// frame.
    fn surface(&self, materials: &mut Assets<OdysseyMaterial>) {
        let Some(looks) = &self.looks else {
            return;
        };
        let whole = self.alpha >= 1.0;
        if materials
            .get(&self.material)
            .is_some_and(|m| m.wants_look(looks, whole))
            && let Some(mut material) = materials.get_mut(&self.material)
        {
            material.show_look(looks, whole);
        }
    }
}

/// The nodes of `ir` whose mesh's texture its TXI makes additive
/// (`blending additive`), alpha or not.
pub fn glows(ir: &ModelIr, textures: &BTreeMap<String, TextureIr>) -> Vec<usize> {
    ir.meshes
        .iter()
        .filter(|mesh| {
            mesh.texture
                .as_ref()
                .and_then(|name| textures.get(name))
                .is_some_and(|texture| texture.facts.blending == Blending::Additive)
        })
        .map(|mesh| mesh.node)
        .collect()
}

/// The meshes of a model's nodes (`ir`, spawned as `nodes`) a clip keys
/// alpha or self-illumination on, each given a copy of its material: one
/// keyed alpha drawn blended while its alpha is below 1 (`Lit::surface`),
/// or added by its alpha when it is additive or
/// its node one of `glows` (reone draws a texture its TXI makes additive
/// additive with alpha or without; xoreos only without: the swoop's
/// thruster cards, `lmg_jet01` and `02`, are DXT5 with alpha); `None`
/// until the model's meshes are spawned. A copy goes on scrolling and
/// flipping as its material did (`moving`).
pub(crate) fn own_materials(
    (fx, ir, nodes): (&ModelFx, &ModelIr, &[Entity]),
    glows: &[usize],
    children: &Query<&Children>,
    (mesh_materials, materials, mut moving): (
        &mut Query<&mut MeshMaterial3d<OdysseyMaterial>>,
        &mut Assets<OdysseyMaterial>,
        Option<&mut crate::spawn::AnimatedMaterials>,
    ),
) -> Option<Vec<Lit>> {
    let mut keyed: BTreeMap<usize, bool> = BTreeMap::new();
    for surfaces in fx.surfaces.values() {
        // A node a clip only scales keeps the materials it has.
        let drawn = surfaces
            .iter()
            .filter(|(_, surface)| !surface.alpha.is_empty() || !surface.illum.is_empty());
        for (&index, surface) in drawn {
            *keyed.entry(index).or_insert(false) |= !surface.alpha.is_empty();
        }
    }
    let mut lit = Vec::new();
    for (&node, &fades) in &keyed {
        let Some(mesh) = ir.meshes.iter().find(|mesh| mesh.node == node) else {
            continue;
        };
        let meshes: Vec<Entity> = children
            .get(nodes[node])
            .map(|kids| {
                kids.iter()
                    .copied()
                    .filter(|kid| mesh_materials.contains(*kid))
                    .collect()
            })
            .unwrap_or(Vec::new());
        if meshes.is_empty() {
            // Not spawned yet (its texture missing: never drawn).
            continue;
        }
        for entity in meshes {
            let Ok(mut handle) = mesh_materials.get_mut(entity) else {
                continue;
            };
            let mut copy = materials.get(&handle.0).cloned()?;
            let mut looks = None;
            if fades && (glows.contains(&node) || copy.surface == crate::surface::Surface::Additive)
            {
                copy = copy.faded_additive();
            } else if fades && let Some(keyed) = copy.keyed_looks() {
                // Blended only while the alpha is below 1 (`Lit::surface`).
                copy.show_look(&keyed, mesh.alpha >= 1.0);
                looks = Some(keyed);
            }
            let material = materials.add(copy);
            if let Some(moving) = moving.as_deref_mut() {
                moving.copied(&handle.0, &material);
            }
            handle.0 = material.clone();
            lit.push(Lit {
                node,
                material,
                alpha: mesh.alpha,
                illum: mesh.self_illum,
                looks,
            });
        }
    }
    (!keyed.is_empty() || lit.is_empty()).then_some(lit)
}

/// What a weather emitter's particles keep to (`weather`): the camera's
/// point (game space, x and y) they are folded round, and the area's wind
/// (m/s, game space) on those the wind moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherSpray {
    pub centre: Vec2,
    pub wind: Vec2,
}

/// An emitter drawn: which of its model's, its node, its values as the
/// clips last keyed them, its particles and the mesh they are drawn in;
/// a weather emitter's, what they keep to.
pub struct Spray {
    pub emitter: usize,
    pub node: Option<usize>,
    /// A lightning or point-to-point emitter's reference node (its child),
    /// where its bolts or particles go, and where that is in its space, as
    /// its drawer last put it.
    pub reference: Option<usize>,
    pub target: Option<Vec3>,
    values: Values,
    particles: Particles,
    mesh: Handle<Mesh>,
    /// A quads emitter's list its mesh is placed by (`Pulled`); none for a
    /// chunk's or a heat haze's, whose mesh is made anew.
    pulled: Option<Pulled>,
    /// Its mesh holds nothing (`build`): an emitter with nothing to draw
    /// leaves it as it is, rather than sending an empty mesh anew each
    /// frame.
    empty: bool,
    shape: Shape,
    spare: Vec<u8>,
    pub entity: Entity,
    /// The entity its mesh hangs from. Its particles are drawn in that
    /// entity's space.
    pub(crate) parent: Entity,
    /// Its material; none for a heat haze's, which is of another kind.
    material: Option<Handle<OdysseyMaterial>>,
    /// Where its emitter was (Bevy space) when the room's light was last
    /// looked up there (`light_by`), and that light.
    looked: Option<(Vec3, Option<Vec3>)>,
    /// Whether its material says that its particles take the room's light
    /// (`OdysseyMaterial::room_lit`).
    room_lit: bool,
    pub weather: Option<WeatherSpray>,
    /// Per-mip lossless sprite trim bounds when emitter texture has empty margins.
    trim: Option<Arc<TrimTable>>,
}

/// What reads the room's light at a point (Bevy space) for a spray's
/// particles (`Spray::light_by`). It is `None` where no probe is near.
pub(crate) type RoomLightAt<'a> = &'a dyn Fn(Vec3) -> Option<Vec3>;

/// A quads emitter's particles as the GPU reads them: its list
/// (`OdysseyMaterial::particles`), which the spray's material reads, and
/// how many quads both its list and its mesh hold. Its mesh is that many
/// quads of nothing, made once; its list is written in place each frame,
/// unused quads all at the origin (none drawn), and both grow together
/// when its quads outgrow them.
struct Pulled {
    buffer: Handle<ShaderBuffer>,
    quads: usize,
}

/// The quads a pulled spray's list and mesh first hold (`Pulled`).
const FIRST_QUADS: usize = 16;

/// A spray's particles laid out (`Spray::build`): a mesh made anew, or its
/// list's bytes.
pub enum Laid {
    Mesh(Box<Mesh>),
    Pulled(Vec<u8>),
}

pub type SprayAssets<'a> = (
    &'a mut Assets<Mesh>,
    &'a mut Assets<ShaderBuffer>,
    &'a mut Assets<OdysseyMaterial>,
);

/// The stores of `SprayAssets` as a system takes them.
#[derive(bevy::ecs::system::SystemParam)]
pub struct SprayStores<'w> {
    meshes: bevy::prelude::ResMut<'w, Assets<Mesh>>,
    buffers: bevy::prelude::ResMut<'w, Assets<ShaderBuffer>>,
    materials: bevy::prelude::ResMut<'w, Assets<OdysseyMaterial>>,
}

impl SprayStores<'_> {
    /// Its stores, to write a spray's particles to.
    pub fn assets(&mut self) -> SprayAssets<'_> {
        (&mut self.meshes, &mut self.buffers, &mut self.materials)
    }
}

pub(crate) fn list_bytes(
    mut bytes: Vec<u8>,
    positions: &[[f32; 3]],
    uvs: &[[f32; 2]],
    colours: &[[f32; 4]],
    room: usize,
) -> Vec<u8> {
    bytes.clear();
    bytes.reserve(room * 4 * PARTICLE_BYTES);
    for ((position, uv), colour) in positions.iter().zip(uvs).zip(colours) {
        for value in position.iter().chain(uv).chain(colour) {
            bytes.extend_from_slice(&value.to_ne_bytes());
        }
    }
    bytes.resize(room * 4 * PARTICLE_BYTES, 0);
    bytes
}

/// `quads` quads of nothing, as a pulled spray's mesh (`Pulled`).
pub(crate) fn blank_quads(quads: usize) -> Mesh {
    let vertices = quads * 4;
    crate::scene::coloured_quads(
        vec![[0.0; 3]; vertices],
        vec![[0.0; 2]; vertices],
        vec![[0.0; 4]; vertices],
    )
}

/// `bytes` as a pulled spray's list: moved to the GPU, not kept.
pub(crate) fn particle_list(bytes: Vec<u8>) -> ShaderBuffer {
    ShaderBuffer::new(bytes, bevy::asset::RenderAssetUsages::RENDER_WORLD)
}

/// A spray under `parent` for each emitter of a model (`fx`, `ir`, its
/// emitters' `chunks`) that is drawn, their seeds drawn on from `seed`: a
/// heat haze's with its own material, a chunk's with its model's texture
/// blended, the rest with the emitter's texture added or blended.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sprays(
    (fx, ir, chunks): (&ModelFx, &ModelIr, &BTreeMap<String, Chunk>),
    (textures, texture_irs, area): (
        &BTreeMap<&str, Handle<Image>>,
        &BTreeMap<String, TextureIr>,
        &AreaLight,
    ),
    stores: &mut Stores,
    hazes: &mut Assets<HeatHazeMaterial>,
    commands: &mut Commands,
    parent: Entity,
    seed: &mut u32,
) -> Vec<Spray> {
    fx.emitters
        .iter()
        .enumerate()
        .filter(|(_, e)| e.update != Update::Other)
        .map(|(k, e)| {
            let chunk = e.chunk.as_ref().and_then(|name| chunks.get(name));
            // Room for a few quads, grown as its particles need: most
            // emitters have far fewer than they may, and the whole list
            // is written each frame.
            let quads = (!e.distorts() && chunk.is_none()).then_some(FIRST_QUADS);
            let mesh = stores.meshes.add(match quads {
                Some(quads) => blank_quads(quads),
                None => crate::scene::coloured_quads(Vec::new(), Vec::new(), Vec::new()),
            });
            let mut pulled = None;
            let mut own_material = None;
            let spray = commands
                .spawn((
                    Mesh3d(mesh.clone()),
                    Transform::IDENTITY,
                    Visibility::Hidden,
                    NoFrustumCulling,
                    crate::legacy_blend::DynamicLegacyBounds::Unbounded,
                ))
                .id();
            if e.distorts() {
                let art = textures.get(e.texture.as_str()).cloned();
                commands
                    .entity(spray)
                    .insert(MeshMaterial3d(hazes.add(HeatHazeMaterial::new(art))));
            } else {
                let (texture, surface) = match chunk {
                    Some(chunk) => (chunk.texture.as_str(), crate::surface::Surface::BlendVertex),
                    // Added by the texture's alpha: KOTOR's flares and
                    // sparks are white, their shape in their alpha; one
                    // without alpha adds whole.
                    None if e.blend == Blend::Lighten => {
                        (e.texture.as_str(), crate::surface::Surface::Lighten)
                    }
                    None => (e.texture.as_str(), crate::surface::Surface::BlendVertex),
                };
                let lighting = Lighting {
                    self_illum: [0.0; 3],
                    ambient: [1.0; 3],
                    diffuse: [1.0; 3],
                    alpha: 1.0,
                    is_static: false,
                    is_room: false,
                    room_flat: false,
                    fogged: surface == crate::surface::Surface::BlendVertex,
                };
                let made = OdysseyMaterial::new(
                    Vec4::ONE,
                    textures.get(texture).cloned(),
                    None,
                    None,
                    surface,
                    &lighting,
                    area,
                );
                // Punch-through: whole where its alpha is above nothing
                // (the second ion ray's rings), as the executable draws it.
                let mut made = match (chunk, e.blend) {
                    (None, Blend::PunchThrough) => made.punch_through(),
                    _ => made,
                };
                if e.blend == Blend::Lighten
                    || e.facing == Facing::Linked
                    || e.update == Update::Lightning
                {
                    made = made.no_soft_fade();
                }
                let buffer = quads.map(|quads| {
                    stores
                        .buffers
                        .add(particle_list(vec![0; quads * 4 * PARTICLE_BYTES]))
                });
                if let Some(buffer) = &buffer {
                    made.particles = buffer.clone();
                }
                let material = stores.materials.add(made);
                pulled = buffer
                    .zip(quads)
                    .map(|(buffer, quads)| Pulled { buffer, quads });
                commands
                    .entity(spray)
                    .insert(MeshMaterial3d(material.clone()));
                own_material = Some(material);
            }
            commands.entity(parent).add_child(spray);
            *seed = seed.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
            let node = emitter_node(ir, &e.node);
            let reference = node
                .filter(|_| e.update == Update::Lightning || e.p2p.is_some())
                .and_then(|node| ir.nodes.iter().position(|child| child.parent == Some(node)));
            let trim = if !e.distorts() && chunk.is_none() {
                trim_for(
                    texture_irs.get(e.texture.as_str()),
                    &e.texture,
                    e.grid,
                    e.blend,
                )
            } else {
                None
            };
            Spray {
                emitter: k,
                node,
                reference,
                target: None,
                values: Values::of(e),
                particles: Particles::new(*seed, e.limit()),
                mesh,
                pulled,
                empty: true,
                shape: Shape::default(),
                spare: Vec::new(),
                entity: spray,
                parent,
                material: own_material,
                looked: None,
                room_lit: false,
                weather: None,
                trim,
            }
        })
        .collect()
}

/// The node of `ir`'s emitter `name` (lowercase): the emitter's own, not
/// another node of its name (`fx_rain`'s emitter shares the model's name
/// with the root above it).
pub(crate) fn emitter_node(ir: &ModelIr, name: &str) -> Option<usize> {
    ir.emitters
        .iter()
        .find(|emitter| emitter.name == name)
        .map(|emitter| emitter.node)
        .or_else(|| ir.node_index(name))
}

/// Each lightning or point-to-point spray's target aimed at its reference
/// node: where that node is in its emitter's space (`spaces`, each spray's
/// node's transform), the nodes posed as `local` has them and the model
/// placed by `root`.
pub fn aim(
    sprays: &mut [Spray],
    spaces: &[Mat4],
    (ir, nodes, root): (&ModelIr, &[Entity], Mat4),
    local: impl Fn(Entity) -> Option<Mat4>,
) {
    for (spray, space) in sprays.iter_mut().zip(spaces) {
        spray.target = spray.reference.map(|reference| {
            let at = root * node_matrix((ir, nodes), reference, &local);
            space.inverse().transform_point3(at.w_axis.truncate())
        });
    }
}

impl Spray {
    /// Its particles riding with it drawn `by` times their sizes
    /// (`Particles::grown`): a gun's flash as small as it is shown
    /// (`blaster_view`).
    pub fn grow(&mut self, by: f32) {
        self.particles.grown = by;
    }

    /// Its particles' colours multiplied `by` this (`Particles::tint`).
    pub fn tint(&mut self, by: Vec3) {
        self.particles.tint = by;
    }

    /// Seeds initial emitter velocity (game space, m/s) for a newly spawned
    /// `Motion_Blur` streak before its second frame establishes `was`.
    pub fn seed_moving(&mut self, velocity: Vec3) {
        if self.particles.was.is_none() {
            self.particles.moving = velocity;
        }
    }

    /// Its particles lit by the room's light at its emitter, `dt` seconds
    /// on (`particle_light`). `room` is where its emitter is now (Bevy
    /// space) and what reads the room's light at a point. It is `None`
    /// where particles keep the area's flat ambient (Classic lighting, no
    /// probes). The light is read again only when the emitter has moved
    /// more than `light_probes::MOVED` since it was last read.
    pub(crate) fn light_by(&mut self, fx: &ModelFx, room: Option<(Vec3, RoomLightAt)>, dt: f32) {
        let emitter = &fx.emitters[self.emitter];
        let target = match room.filter(|_| emitter.room_lit()) {
            Some((at, light)) => match self.looked {
                Some((was, target)) if was.distance(at) <= crate::light_probes::MOVED => target,
                _ => {
                    let target = light(at);
                    self.looked = Some((at, target));
                    target
                }
            },
            None => {
                self.looked = None;
                None
            }
        };
        self.particles.light_toward(emitter, target, dt);
    }

    /// Its emitter's birthrate now (the dumps).
    pub fn birthrate(&self) -> f32 {
        self.values.birthrate()
    }

    /// How many particles it has.
    pub fn particles(&self) -> usize {
        self.particles.live()
    }

    /// What `clip` keys on its emitter `at` seconds in, over its values.
    pub fn key(&mut self, fx: &ModelFx, clip: &str, at: f32) {
        self.values.key(&fx.emitters[self.emitter], clip, at);
    }

    /// Its emitter's own values again and no particles, as new (its rolls
    /// go on).
    pub fn reset(&mut self, fx: &ModelFx) {
        self.values = Values::of(&fx.emitters[self.emitter]);
        self.particles.clear();
    }

    /// Its particles `dt` seconds on (`detonated` when a clip passed a
    /// `detonate` event), `space` its node's transform, meeting
    /// `surfaces`; none born unless `births`.
    pub fn step(
        &mut self,
        fx: &ModelFx,
        (dt, detonated): (f32, bool),
        (space, surfaces): (Mat4, Option<Surfaces>),
        births: bool,
    ) {
        let emitter = &fx.emitters[self.emitter];
        let values = &self.values;
        if emitter.update == Update::Lightning {
            self.particles.lightning(values, dt, self.target, births);
        } else {
            self.particles.step(
                emitter,
                values,
                (dt, detonated, births),
                (space, surfaces),
                self.target,
            );
            if let Some(weather) = self.weather {
                self.particles.hold(emitter, weather, dt);
            }
        }
    }

    /// Whether the spray's last built mesh holds no visible geometry.
    pub fn is_empty(&self) -> bool {
        self.empty
    }

    /// What its glowing particles light about them (`Particles::glow`).
    pub fn glow(&self, fx: &ModelFx) -> Option<Glow> {
        self.particles
            .glow(&fx.emitters[self.emitter], &self.values)
    }

    /// The box (its parent's space) its mesh stays within, `space` its
    /// emitter's transform; none where that is not known (a chunk's, a
    /// bolt's, a ribbon's, or none alive).
    pub fn bounds(&self, fx: &ModelFx, space: Mat4) -> Option<(Vec3, Vec3)> {
        let emitter = &fx.emitters[self.emitter];
        if emitter.chunk.is_some() {
            return None;
        }
        self.particles.bounds(emitter, &self.values, space)
    }

    /// Its mesh made of its particles as they are (none unless `shown`),
    /// facing the camera's `right` and `up`, all in its parent's space;
    /// none when it stays as it is (empty before and now). It reads and
    /// writes nothing else, so sprays build theirs side by side (`own_fx`,
    /// `fx_model::step_sprays`), and `put` then puts it in place.
    pub fn build(
        &mut self,
        (fx, chunks): (&ModelFx, &BTreeMap<String, Chunk>),
        space: Mat4,
        facing: (Vec3, Vec3),
        view: Option<QuadView>,
        shown: bool,
    ) -> Option<Laid> {
        let emitter = &fx.emitters[self.emitter];
        let mut shape = std::mem::take(&mut self.shape);
        shape.clear();
        if shown {
            match emitter.chunk.as_ref().and_then(|name| chunks.get(name)) {
                Some(chunk) => {
                    self.particles
                        .chunks(emitter, &self.values, space, chunk, &mut shape)
                }
                None => self.particles.quads(
                    emitter,
                    &self.values,
                    space,
                    facing,
                    self.trim.as_deref(),
                    view,
                    &mut shape,
                ),
            }
        }
        let empty = shape.positions.is_empty();
        if empty && self.empty {
            self.shape = shape;
            return None;
        }
        self.empty = empty;
        if let Some(pulled) = &self.pulled {
            // Its quads, then nothing to its list's end (grown to the next
            // power of two when they outgrow it).
            let quads = shape.positions.len() / 4;
            let room = match quads > pulled.quads {
                true => quads.next_power_of_two(),
                false => pulled.quads,
            };
            let bytes = list_bytes(
                std::mem::take(&mut self.spare),
                &shape.positions,
                &shape.uvs,
                &shape.colours,
                room,
            );
            self.shape = shape;
            return Some(Laid::Pulled(bytes));
        }
        Some(Laid::Mesh(Box::new(if shape.indices.is_empty() {
            crate::scene::coloured_quads(shape.positions, shape.uvs, shape.colours)
        } else {
            crate::scene::coloured_triangles(
                shape.positions,
                shape.uvs,
                shape.colours,
                shape.indices,
            )
        })))
    }

    /// `laid` (`build`'s) made its mesh, or written to its list; a list
    /// grown gets a mesh as long and its material reads the new one. Its
    /// material is told whether its particles took the room's light
    /// (`OdysseyMaterial::room_lit`) when that changed.
    pub fn put(&mut self, laid: Laid, (meshes, buffers, materials): SprayAssets) {
        let room_lit = self.particles.light.is_some();
        if room_lit != self.room_lit
            && let Some(material) = &self.material
            && let Some(mut material) = materials.get_mut(material)
        {
            material.room_lit(room_lit);
            self.room_lit = room_lit;
        }
        match (laid, self.pulled.as_mut()) {
            (Laid::Pulled(bytes), Some(pulled)) => {
                let quads = bytes.len() / (4 * PARTICLE_BYTES);
                if quads == pulled.quads {
                    if let Some(mut buffer) = buffers.get_mut(&pulled.buffer)
                        && let Some(spare) = crate::shader_data::replace_bytes(&mut buffer, bytes)
                    {
                        self.spare = spare;
                    }
                    return;
                }
                pulled.quads = quads;
                pulled.buffer = buffers.add(particle_list(bytes));
                let _ = meshes.insert(&self.mesh, blank_quads(quads));
                if let Some(material) = &self.material
                    && let Some(mut material) = materials.get_mut(material)
                {
                    material.particles = pulled.buffer.clone();
                }
            }
            (Laid::Mesh(mesh), _) => {
                if let Some(mut slot) = meshes.get_mut(&self.mesh) {
                    *slot = *mesh;
                }
            }
            (Laid::Pulled(_), None) => {}
        }
    }
}

/// A chunk model's textured triangles, in its own space.
fn chunk(resolver: &Resolver, name: &str) -> Option<Chunk> {
    let ir = crate::viewer::model(resolver, name).ok()??;
    let mut chunk = Chunk::default();
    for mesh in &ir.meshes {
        let Some(texture) = &mesh.texture else {
            continue;
        };
        let world = Mat4::from_cols_array_2d(&ir.nodes[mesh.node].world).transpose();
        let base = chunk.positions.len() as u32;
        chunk.positions.extend(
            mesh.positions
                .iter()
                .map(|p| world.transform_point3(Vec3::from_array(*p)).to_array()),
        );
        chunk.uvs.extend(
            (0..mesh.positions.len()).map(|k| mesh.uv1.get(k).copied().unwrap_or([0.0; 2])),
        );
        chunk.indices.extend(mesh.indices.iter().map(|i| base + i));
        if chunk.texture.is_empty() {
            chunk.texture = texture.clone();
        }
    }
    (!chunk.indices.is_empty()).then_some(chunk)
}

impl ModelFx {
    /// Its emitters' chunk models, by name.
    pub fn chunks(&self, resolver: &Resolver) -> BTreeMap<String, Chunk> {
        self.emitters
            .iter()
            .filter_map(|emitter| emitter.chunk.clone())
            .filter_map(|name| Some((name.clone(), chunk(resolver, &name)?)))
            .collect()
    }
}

/// What `fx`'s emitters and their `chunks` draw with.
pub fn texture_names<'a>(
    (fx, chunks): (&'a ModelFx, &'a BTreeMap<String, Chunk>),
) -> impl Iterator<Item = &'a String> {
    fx.emitters
        .iter()
        .map(|e| &e.texture)
        .chain(chunks.values().map(|chunk| &chunk.texture))
}

/// Adds to `textures` what `fx`'s emitters and their `chunks` draw with,
/// where the install has it.
pub fn add_textures(
    resolver: &Resolver,
    (fx, chunks): (&ModelFx, &BTreeMap<String, Chunk>),
    textures: &mut BTreeMap<String, TextureIr>,
) {
    for name in texture_names((fx, chunks)) {
        if !name.is_empty()
            && !textures.contains_key(name)
            && let Some(texture) = crate::viewer::texture(resolver, name)
        {
            textures.insert(name.clone(), texture);
        }
    }
}

/// Node `index`'s transform in its model's space (`ir`, spawned as
/// `nodes`), from the posed transforms (`local`: an entity's).
pub fn node_matrix(
    (ir, nodes): (&ModelIr, &[Entity]),
    index: usize,
    local: impl Fn(Entity) -> Option<Mat4>,
) -> Mat4 {
    let mut matrix = Mat4::IDENTITY;
    let mut at = Some(index);
    while let Some(i) = at {
        matrix = local(nodes[i]).unwrap_or(Mat4::IDENTITY) * matrix;
        at = ir.nodes[i].parent;
    }
    matrix
}

/// The count a stream holds: a downpour's, a small stream's, one with a
/// random birth rate, one with no births (the one being born), one whose
/// particles never die (the guard's count, none if none are born), and the
/// guard on a count past it.
#[cfg(feature = "probes")]
pub fn limit_probes() -> Checks {
    [
        ("limit_rain", 150.0, 0.0, 7.0, 1051),
        ("limit_small", 36.0, 0.0, 2.0, 73),
        ("limit_random_birthrate", 10.0, 5.0, 2.0, 31),
        ("limit_none_born", 0.0, 0.0, 3.0, 1),
        ("limit_endless_life", 4.0, 0.0, -1.0, PARTICLES_MOST),
        ("limit_endless_none_born", 0.0, 0.0, -1.0, 1),
    ]
    .into_iter()
    .map(|(name, rate, random, life, expected)| {
        let got = particle_limit(rate, random, life);
        (name, check(got == expected, format!("{got} of {expected}")))
    })
    .chain([(
        "limit_most",
        check(
            particle_limit(1e6, 0.0, 1e3) == PARTICLES_MOST,
            "capped".into(),
        ),
    )])
    .chain(emitter_limit_probes())
    .chain(facing_probes())
    .chain(detonation_probes())
    .chain(bounce_probes())
    .chain(birth_probes())
    .chain(linked_p2p_probes())
    .chain(crate::particle_surfaces::probes())
    .chain(probes::probes())
    .collect()
}

/// A particle at `at` heading `velocity`, stepped `dt` seconds over a floor
/// at 0 by a bouncing world emitter of `bounce` (no fall).
#[cfg(feature = "probes")]
fn bounced(at: Vec3, velocity: Vec3, bounce: f32, dt: f32) -> Particle {
    let mut particle = Particle {
        at,
        velocity,
        heading: velocity.normalize_or_zero(),
        age: 0.0,
        turned: 0.0,
        spin: 0.0,
        axis: Vec3::Z,
        first: 0.0,
        from: at,
        trail: at,
        rest: false,
    };
    let before = particle.at;
    particle.at += particle.velocity * dt;
    bounce_off(&mut particle, before, &floor(0.0), bounce);
    particle
}

/// The executable's bounce: turned back off the surface's normal, slowed by
/// the bounce coefficient, `BOUNCE_OFF` out; at rest `REST_OFF` out once
/// slower than `REST_SPEED_SQ`; none for a way that meets nothing.
#[cfg(feature = "probes")]
fn bounce_probes() -> Checks {
    let near = |a: Vec3, b: Vec3| (a - b).length() < 1e-4;
    let fast = bounced(
        Vec3::new(0.0, 0.0, 0.05),
        Vec3::new(1.0, 0.0, -4.0),
        0.3,
        0.1,
    );
    let slow = bounced(
        Vec3::new(0.0, 0.0, 0.05),
        Vec3::new(0.0, 0.0, -1.0),
        0.3,
        0.1,
    );
    let clear = bounced(
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(0.0, 0.0, -1.0),
        0.3,
        0.1,
    );
    vec![
        (
            "bounce_turned_back",
            check(
                !fast.rest
                    && near(fast.velocity, Vec3::new(0.3, 0.0, 1.2))
                    && (fast.at.z - BOUNCE_OFF).abs() < 1e-4,
                format!("{} at {}", fast.velocity, fast.at),
            ),
        ),
        (
            "bounce_comes_to_rest",
            check(
                slow.rest && slow.velocity == Vec3::ZERO && (slow.at.z - REST_OFF).abs() < 1e-4,
                format!("{} at {}", slow.velocity, slow.at),
            ),
        ),
        (
            "bounce_none_in_the_clear",
            check(
                !clear.rest && near(clear.velocity, Vec3::NEG_Z),
                format!("{}", clear.velocity),
            ),
        ),
    ]
}

/// The executable's birth: turned off the emitter's z by up to half its
/// spread (a full turn's reach every way, below too), as fast as its
/// velocity up or down by up to its random one.
#[cfg(feature = "probes")]
fn birth_probes() -> Checks {
    let born = |spread: f32| {
        let rest = [
            (emit::LIFE_EXP, 5.0),
            (emit::VELOCITY, 3.0),
            (emit::RAND_VEL, 2.0),
            (emit::SPREAD, spread),
            (emit::BIRTHRATE, 200.0),
        ];
        let emitter = Emitter {
            world: true,
            ..limit_emitter(Update::Explosion, &rest, &[])
        };
        let mut particles = Particles::new(7, 256);
        let values = Values::of(&emitter);
        particles.step(
            &emitter,
            &values,
            (0.0, true, true),
            (Mat4::IDENTITY, None),
            None,
        );
        particles
            .list
            .iter()
            .map(|p| p.velocity)
            .collect::<Vec<_>>()
    };
    let narrow = born(0.5);
    let tilted = |v: &Vec3| v.normalize().angle_between(Vec3::Z);
    let widest = narrow.iter().map(tilted).fold(0.0, f32::max);
    let full = born(std::f32::consts::TAU);
    let below = full.iter().filter(|v| v.z < 0.0).count();
    let speeds = full.iter().map(|v| v.length());
    let (slowest, fastest) = speeds.fold((f32::MAX, 0.0_f32), |(lo, hi), s| (lo.min(s), hi.max(s)));
    vec![
        (
            "born_within_half_the_spread",
            check(widest <= 0.25 + 1e-4, format!("widest {widest}")),
        ),
        (
            "born_every_way_at_a_full_turn",
            check(below > 0, format!("{below} of {} below", full.len())),
        ),
        (
            "born_speed_up_and_down",
            check(
                slowest < 3.0 && fastest > 3.0 && slowest >= 1.0 && fastest <= 5.0,
                format!("{slowest}..{fastest}"),
            ),
        ),
    ]
}

/// The colour of the first particle of a burst of a `blend` emitter, whose
/// colour a script made `tint`, after each frame of `lights`. Each frame
/// the room's light is one of `lights` (`Particles::light_toward`), `dt`
/// seconds on (`particle_light`'s probes).
#[cfg(feature = "probes")]
pub(crate) fn lit_colours(
    blend: Blend,
    tint: Vec3,
    lights: &[Option<Vec3>],
    dt: f32,
) -> Vec<[f32; 3]> {
    let rest = [
        (emit::BIRTHRATE, 4.0),
        (emit::LIFE_EXP, 5.0),
        (emit::SIZE_START, 10.0),
    ];
    let emitter = Emitter {
        blend,
        ..limit_emitter(Update::Explosion, &rest, &[])
    };
    let values = Values::of(&emitter);
    let mut particles = Particles::new(5, 16);
    particles.step(
        &emitter,
        &values,
        (0.0, true, true),
        (Mat4::IDENTITY, None),
        None,
    );
    particles.tint = tint;
    lights
        .iter()
        .filter_map(|&light| {
            particles.light_toward(&emitter, light, dt);
            let mut shape = Shape::default();
            particles.quads(
                &emitter,
                &values,
                Mat4::IDENTITY,
                (Vec3::X, Vec3::Z),
                None,
                None,
                &mut shape,
            );
            let [r, g, b, _] = *shape.colours.first()?;
            Some([r, g, b])
        })
        .collect()
}

/// An emitter of `update` with `rest` values and a clip keying `keyed`.
#[cfg(feature = "probes")]
fn limit_emitter(update: Update, rest: &[(u32, f32)], keyed: &[(u32, f32)]) -> Emitter {
    let values = |values: &[(u32, f32)]| values.iter().map(|&(kind, v)| (kind, vec![v])).collect();
    Emitter {
        node: String::new(),
        update,
        facing: Facing::Camera,
        blend: Blend::Normal,
        texture: String::new(),
        chunk: None,
        grid: [1, 1],
        looping: false,
        world: false,
        inherit_velocity: false,
        wind: false,
        bounce: false,
        random_frame: false,
        p2p: None,
        distort: false,
        rest: values(rest),
        clips: BTreeMap::from([(
            "on".to_string(),
            keyed
                .iter()
                .map(|&(kind, v)| (kind, vec![(0.0, vec![v])]))
                .collect(),
        )]),
    }
}

/// What `Emitter::limit` gives: a fountain keyed on by a clip from a rest of
/// none, a fountain with no birthrate at all, and an explosion's whole burst
/// (past a short life's stream, the birthrate's default 1, the guard on it).
#[cfg(feature = "probes")]
fn emitter_limit_probes() -> Checks {
    let (birth, life) = (emit::BIRTHRATE, emit::LIFE_EXP);
    [
        (
            "limit_clip_keyed",
            Update::Fountain,
            vec![(birth, 0.0), (life, 2.0)],
            vec![(birth, 10.0)],
            21,
        ),
        (
            "limit_fountain_no_birthrate",
            Update::Fountain,
            vec![(life, 5.0)],
            vec![],
            1,
        ),
        (
            "limit_burst_whole",
            Update::Explosion,
            vec![(birth, 300.0), (life, 0.1)],
            vec![],
            300,
        ),
        (
            "limit_burst_default_one",
            Update::Explosion,
            vec![(life, 5.0)],
            vec![],
            6,
        ),
        (
            "limit_burst_most",
            Update::Explosion,
            vec![(birth, 10_000.0), (life, 0.1)],
            vec![],
            PARTICLES_MOST,
        ),
    ]
    .into_iter()
    .map(|(name, update, rest, keyed, expected)| {
        let got = limit_emitter(update, &rest, &keyed).limit();
        (name, check(got == expected, format!("{got} of {expected}")))
    })
    .collect()
}

/// One particle of a `facing` emitter (heading up its own z, placed by
/// `space`, falling by `mass` for `seconds`) drawn to a camera of `right`
/// and `up`: its quad's side and height as unit vectors, and how far v
/// climbs from its foot to its head.
#[cfg(feature = "probes")]
fn facing_axes(
    facing: Facing,
    (right, up): (Vec3, Vec3),
    space: Mat4,
    (mass, seconds): (f32, f32),
) -> (Vec3, Vec3, f32) {
    let rest = [
        (emit::LIFE_EXP, 5.0),
        (emit::SIZE_START, 2.0),
        (emit::VELOCITY, 3.0),
        (emit::MASS, mass),
    ];
    let emitter = Emitter {
        facing,
        ..limit_emitter(Update::Single, &rest, &[])
    };
    let values = Values::of(&emitter);
    let mut particles = Particles::new(1, 8);
    let step = 0.1;
    for _ in 0..(seconds / step).round().max(1.0) as usize {
        particles.step(&emitter, &values, (step, false, true), (space, None), None);
    }
    let mut shape = Shape::default();
    particles.quads(
        &emitter,
        &values,
        space,
        (right, up),
        None,
        None,
        &mut shape,
    );
    let corner = |k: usize| Vec3::from_array(shape.positions[k]);
    (
        (corner(1) - corner(0)).normalize_or_zero(),
        (corner(3) - corner(0)).normalize_or_zero(),
        shape.uvs[3][1] - shape.uvs[0][1],
    )
}

/// The orientations drawn about an axis: world z's quad stands on it,
/// turned to the camera's side (its up down for an upside-down camera), and
/// the particle direction's is long along where its particle headed when
/// it was born, its side the emitter's x turned square to that. It stays so
/// when its mass bends its way (K1's executable keeps the birth turn: the
/// surf on Manaan stood up through the walkways, issue 326). A picture
/// stands upright: its texture's rows go up bottom first, so v climbs to
/// its head (Taris' hologram dancers stood on their heads, issue 76).
#[cfg(feature = "probes")]
fn facing_probes() -> Checks {
    let near = |a: Vec3, b: Vec3| (a - b).length() < 1e-4;
    let still = (0.0, 0.1);
    let (side, height, rise) = facing_axes(
        Facing::AlignedWorldZ,
        (Vec3::X, Vec3::Y),
        Mat4::IDENTITY,
        still,
    );
    let (_, _, facing_rise) =
        facing_axes(Facing::Camera, (Vec3::X, Vec3::Y), Mat4::IDENTITY, still);
    let hanging = Vec3::new(0.0, 0.6, -0.8);
    let (_, upside_down, _) = facing_axes(
        Facing::AlignedWorldZ,
        (Vec3::X, hanging),
        Mat4::IDENTITY,
        still,
    );
    // The emitter's z turned onto world x, its x onto -z.
    let turned = Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let along_of = |fall| facing_axes(Facing::AlignedDirection, (Vec3::Y, Vec3::Z), turned, fall);
    let (across, along, _) = along_of(still);
    // Two seconds of a heavy fall turn its velocity almost straight down.
    let (fallen_across, fallen_along, _) = along_of((5.0, 2.0));
    vec![
        (
            "facing_world_z",
            check(
                near(side, Vec3::X) && near(height, Vec3::Z),
                format!("{side} {height}"),
            ),
        ),
        (
            "facing_world_z_upside_down",
            check(near(upside_down, Vec3::NEG_Z), format!("{upside_down}")),
        ),
        (
            "facing_particle_dir",
            check(
                near(along, Vec3::X) && near(across, Vec3::NEG_Z),
                format!("{along} {across}"),
            ),
        ),
        (
            "facing_particle_dir_kept",
            check(
                near(fallen_along, Vec3::X) && near(fallen_across, Vec3::NEG_Z),
                format!("{fallen_along} {fallen_across}"),
            ),
        ),
        (
            "facing_picture_upright",
            check(
                rise > 0.0 && facing_rise > 0.0,
                format!("{rise} {facing_rise}"),
            ),
        ),
    ]
}

/// A one-second clip with a `detonate` event at its last frame.
#[cfg(feature = "probes")]
fn detonating_clip() -> AnimationIr {
    AnimationIr {
        name: "loop".into(),
        length: 1.0,
        transition: 0.0,
        root: None,
        tracks: Vec::new(),
        settings: Vec::new(),
        events: vec![(1.0, "detonate".into())],
    }
}

/// A `detonate` at a loop's last frame: passed once as the clip wraps, not
/// the frame before or after it, nor as a looping clip first begins.
#[cfg(feature = "probes")]
fn detonation_probes() -> Checks {
    let clip = detonating_clip();
    let passed = |frames: &[(f32, f32)]| {
        frames
            .iter()
            .filter(|&&(at, elapsed)| detonates_over(&clip, (at, elapsed), 0.1))
            .count()
    };
    vec![
        (
            "detonate_on_wrap",
            check(detonates(&clip, 0.95, 0.05), "from 0.95 to 0.05".into()),
        ),
        (
            "detonate_once_over_a_loop",
            check(
                passed(&[(0.9, 0.9), (0.05, 1.05), (0.15, 1.15)]) == 1,
                "frames up to 0.9, over the wrap and past it".into(),
            ),
        ),
        (
            "detonate_not_as_a_loop_begins",
            check(passed(&[(0.05, 0.05)]) == 0, "its first frame".into()),
        ),
    ]
}

/// Regression probes for Sniper Shot (`v_sn_r_gen`-style `P2p::Bezier + Facing::Linked`)
/// ribbons: orthogonal Bezier tangent does not bow sideways, local emitter does not
/// inject a stray `(0, 0, 0)` origin vertex, and ribbon extends briskly by `0.20s`.
#[cfg(feature = "probes")]
fn linked_p2p_probes() -> Checks {
    let rest = [
        (emit::LIFE_EXP, 1.0),
        (emit::BIRTHRATE, 30.0),
        (emit::SIZE_START, 0.05),
        (emit::SIZE_MID, 0.05),
        (emit::SIZE_END, 0.05),
        (emit::P2P_BEZIER2, 5.0),
        (emit::P2P_BEZIER3, 0.0),
    ];
    let emitter = Emitter {
        update: Update::Fountain,
        facing: Facing::Linked,
        world: false,
        p2p: Some(P2p::Bezier),
        ..limit_emitter(Update::Fountain, &rest, &[])
    };
    let values = Values::of(&emitter);
    let space = Mat4::from_translation(Vec3::new(10.0, 20.0, 3.0));
    let target = Vec3::new(0.0, 8.0, 0.0);
    let world_start = space.w_axis.truncate();
    let world_end = space.transform_point3(target);
    let mut particles = Particles::new(42, emitter.limit());
    for _ in 0..12 {
        particles.step(
            &emitter,
            &values,
            (1.0 / 60.0, false, true),
            (space, None),
            Some(target),
        );
    }
    let mut shape = Shape::default();
    particles.quads(
        &emitter,
        &values,
        space,
        (Vec3::X, Vec3::Z),
        None,
        None,
        &mut shape,
    );

    let seg = world_end - world_start;
    let seg_len_sq = seg.length_squared();
    let mut max_dev = 0.0f32;
    let mut max_reach = 0.0f32;
    for &[x, y, z] in &shape.positions {
        let p = Vec3::new(x, y, z);
        let t = ((p - world_start).dot(seg) / seg_len_sq).clamp(0.0, 1.0);
        let proj = world_start + seg * t;
        max_dev = max_dev.max(p.distance(proj));
        max_reach = max_reach.max(t * seg.length());
    }
    let straight_ok = !shape.positions.is_empty() && max_dev < 0.15;
    let reach_ok = max_reach >= seg.length() - 0.10;
    vec![
        (
            "linked_p2p_ortho_bezier_straight_and_anchored",
            check(
                straight_ok,
                format!("verts={} max_dev={max_dev:.4}", shape.positions.len()),
            ),
        ),
        (
            "linked_p2p_reaches_target_briskly",
            check(
                reach_ok,
                format!("max_reach={max_reach:.3} / {:.3}", seg.length()),
            ),
        ),
    ]
}

/// Phase 2 particle trim probes (`lopsided_cell_trim_no_y_flip`,
/// `coarsest_mip_covers_tilted_and_aniso`, `blend_mode_activity_rules`).
#[cfg(feature = "probes")]
pub fn particle_trim_probes() -> Checks {
    vec![
        (
            "lopsided_cell_trim_no_y_flip",
            lopsided_cell_trim_no_y_flip(),
        ),
        (
            "coarsest_mip_covers_tilted_and_aniso",
            coarsest_mip_covers_tilted_and_aniso(),
        ),
        ("blend_mode_activity_rules", blend_mode_activity_rules()),
        (
            "emitter_drag_brakes_p2p_waves",
            emitter_drag_brakes_p2p_waves(),
        ),
        (
            "emitter_size_y_makes_rectangular_quads",
            emitter_size_y_makes_rectangular_quads(),
        ),
    ]
}

#[cfg(feature = "probes")]
fn make_rgba_ir(width: u32, height: u32, mips: Vec<Vec<u8>>) -> TextureIr {
    TextureIr {
        width,
        height,
        encoding: Encoding::Rgba8,
        mips,
        cube: false,
        frames: 1,
        facts: asset_odyssey::texture::TextureFacts {
            alpha: true,
            ..Default::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

#[cfg(feature = "probes")]
fn lopsided_cell_trim_no_y_flip() -> Result<String, String> {
    // 16x16 mip 0 single cell; active texel block in top-right (x=12..14, y=12..14 in bottom-row-first TPC order).
    let mut mip0 = vec![0u8; 16 * 16 * 4];
    for y in 12..14 {
        for x in 12..14 {
            let off = (y * 16 + x) * 4;
            mip0[off..off + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    let ir = make_rgba_ir(16, 16, asset_odyssey::texture::made_mips(mip0, 16, 16));
    let trim = TrimTable::from_texture(&ir, [1, 1], Blend::Normal)
        .ok_or_else(|| "expected TrimTable".to_string())?;
    let r0 = trim.cells[0].mip_rects[0];
    let rest = [
        (emit::LIFE_EXP, 1.0),
        (emit::BIRTHRATE, 1.0),
        (emit::SIZE_START, 2.0),
        (emit::SIZE_MID, 2.0),
        (emit::SIZE_END, 2.0),
    ];
    let emitter = Emitter {
        update: Update::Single,
        facing: Facing::Camera,
        ..limit_emitter(Update::Single, &rest, &[])
    };
    let values = Values::of(&emitter);
    let mut particles = Particles::new(1, 4);
    particles.step(
        &emitter,
        &values,
        (0.1, false, true),
        (Mat4::IDENTITY, None),
        None,
    );
    let mut shape = Shape::default();
    let view = QuadView {
        cam_in_parent: Vec3::new(0.0, 0.0, 1.0),
        px_per_rad: 1000.0,
        mip_bias: 0.0,
    };
    particles.quads(
        &emitter,
        &values,
        Mat4::IDENTITY,
        (Vec3::X, Vec3::Y),
        Some(&trim),
        Some(view),
        &mut shape,
    );
    let min_x = shape
        .positions
        .iter()
        .map(|p| p[0])
        .fold(f32::INFINITY, f32::min);
    let min_y = shape
        .positions
        .iter()
        .map(|p| p[1])
        .fold(f32::INFINITY, f32::min);
    let min_u = shape.uvs.iter().map(|u| u[0]).fold(f32::INFINITY, f32::min);
    let min_v = shape.uvs.iter().map(|u| u[1]).fold(f32::INFINITY, f32::min);
    // 1-texel pad around 12..14 => 11..15 out of 16 => [0.6875, 0.9375].
    let ok = shape.positions.len() == 4
        && (r0.u0 - 11.0 / 16.0).abs() < 1e-4
        && (r0.v0 - 11.0 / 16.0).abs() < 1e-4
        && min_x > 0.3
        && min_y > 0.3
        && (min_u - r0.u0).abs() < 1e-4
        && (min_v - r0.v0).abs() < 1e-4;
    sim::probe::check(
        ok,
        format!("rect={r0:?} min_pos=({min_x:.3},{min_y:.3}) min_uv=({min_u:.3},{min_v:.3})"),
    )
}

#[cfg(feature = "probes")]
fn coarsest_mip_covers_tilted_and_aniso() -> Result<String, String> {
    // 32x32 single cell: active pixel at (x=16, y=16), with mip1/mip2 box-averaged (covering 4..6).
    let mut mip0 = vec![0u8; 32 * 32 * 4];
    let off = (16 * 32 + 16) * 4;
    mip0[off..off + 4].copy_from_slice(&[255, 255, 255, 255]);
    let ir = make_rgba_ir(32, 32, asset_odyssey::texture::made_mips(mip0, 32, 32));
    let trim = TrimTable::from_texture(&ir, [1, 1], Blend::Normal)
        .ok_or_else(|| "expected TrimTable".to_string())?;
    let rects = &trim.cells[0].mip_rects;
    let monotonic = rects.windows(2).all(|w| {
        w[1].u0 <= w[0].u0 + 1e-6
            && w[1].v0 <= w[0].v0 + 1e-6
            && w[1].u1 >= w[0].u1 - 1e-6
            && w[1].v1 >= w[0].v1 - 1e-6
    });
    // Steeply tilted WorldZ quad vs upright camera quad at same distance: tilted quad picks coarser mip or full fallback.
    let corners = [
        Vec3::new(-1.0, -1.0, 0.0),
        Vec3::new(1.0, -1.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(-1.0, 1.0, 0.0),
    ];
    let view_tilted = QuadView {
        cam_in_parent: Vec3::new(0.0, 15.0, 1.0),
        px_per_rad: 500.0,
        mip_bias: 0.0,
    };
    let view_front = QuadView {
        cam_in_parent: Vec3::new(0.0, 0.0, 15.0),
        px_per_rad: 500.0,
        mip_bias: 0.0,
    };
    let rect_tilted = trim
        .rect_for(0, Facing::WorldZ, corners, Vec3::Z, 1.0, view_tilted)
        .ok_or_else(|| "missing tilted rect".to_string())?;
    let rect_front = trim
        .rect_for(0, Facing::Camera, corners, Vec3::Z, 1.0, view_front)
        .ok_or_else(|| "missing front rect".to_string())?;
    let area = |r: TrimRect| (r.u1 - r.u0) * (r.v1 - r.v0);
    let ok = monotonic
        && rects.len() >= 3
        && area(rect_front) < 0.25
        && area(rect_tilted) >= area(rect_front);
    sim::probe::check(
        ok,
        format!(
            "monotonic={monotonic} mips={} front_area={:.3} tilted_area={:.3}",
            rects.len(),
            area(rect_front),
            area(rect_tilted)
        ),
    )
}

#[cfg(feature = "probes")]
fn blend_mode_activity_rules() -> Result<String, String> {
    // Texel (2,2): opaque black (0,0,0,255) -> active under Normal, NOT active under Lighten!
    // Texel (13,13): transparent white (255,255,255,0) -> NOT active under either!
    // Texel (6,6): opaque white (255,255,255,255) -> active under both.
    let mut mip0 = vec![0u8; 16 * 16 * 4];
    for (x, y, px) in [
        (2usize, 2usize, [0u8, 0, 0, 255]),
        (13, 13, [255, 255, 255, 0]),
        (6, 6, [255, 255, 255, 255]),
    ] {
        let off = (y * 16 + x) * 4;
        mip0[off..off + 4].copy_from_slice(&px);
    }
    let ir = make_rgba_ir(16, 16, vec![mip0]);
    let normal = TrimTable::from_texture(&ir, [1, 1], Blend::Normal)
        .ok_or_else(|| "expected Normal trim".to_string())?;
    let lighten = TrimTable::from_texture(&ir, [1, 1], Blend::Lighten)
        .ok_or_else(|| "expected Lighten trim".to_string())?;
    let rn = normal.cells[0].mip_rects[0];
    let rl = lighten.cells[0].mip_rects[0];
    // Normal covers (1..8) because (2,2) counts; Lighten covers only (5..8) because (2,2) is rgb=0 and (13,13) has a=0.
    let ok = (rn.u0 - 1.0 / 16.0).abs() < 1e-4
        && (rn.u1 - 8.0 / 16.0).abs() < 1e-4
        && (rl.u0 - 5.0 / 16.0).abs() < 1e-4
        && (rl.u1 - 8.0 / 16.0).abs() < 1e-4;
    sim::probe::check(ok, format!("normal={rn:?} lighten={rl:?}"))
}

/// `emit::DRAG` exponentially damps particle velocity each frame in both free
/// emitters and `P2p::Gravity` (`231tel`'s `FX_Waves` surf emitters, which set
/// `VELOCITY = 10`, `GRAV = 1.5`, `LIFE_EXP = 8`, `DRAG = 0.6` and a target
/// 40 m out to sea). With `DRAG = 0.6` the waves brake near the shore instead
/// of flying tens of metres inland over the beach.
#[cfg(feature = "probes")]
fn emitter_drag_brakes_p2p_waves() -> Result<String, String> {
    let run = |drag: f32| -> f32 {
        let rest = [
            (emit::LIFE_EXP, 8.0),
            (emit::BIRTHRATE, 10.0),
            (emit::VELOCITY, 10.0),
            (emit::GRAV, 1.5),
            (emit::DRAG, drag),
            (emit::SIZE_START, 1.0),
            (emit::SIZE_MID, 1.0),
            (emit::SIZE_END, 1.0),
        ];
        let emitter = Emitter {
            update: Update::Single,
            facing: Facing::AlignedDirection,
            p2p: Some(P2p::Gravity),
            ..limit_emitter(Update::Single, &rest, &[])
        };
        let values = Values::of(&emitter);
        let mut particles = Particles::new(1, 8);
        let target = Some(Vec3::new(0.0, 0.0, -40.0));
        let mut max_z = 0.0_f32;
        for _ in 0..80 {
            particles.step(
                &emitter,
                &values,
                (0.05, false, true),
                (Mat4::IDENTITY, None),
                target,
            );
            for p in &particles.list {
                max_z = max_z.max(p.at.z);
            }
        }
        max_z
    };
    let no_drag = run(0.0);
    let with_drag = run(0.6);
    sim::probe::check(
        no_drag > 25.0 && with_drag < 15.0,
        format!("max inland reach: drag=0 -> {no_drag:.2} m, drag=0.6 -> {with_drag:.2} m"),
    )
}

/// Non-zero `emit::SIZE_START_Y`/`SIZE_MID_Y`/`SIZE_END_Y` scale a particle
/// quad's Y axis independently of X (used by `FX_Waves` and rectangular glow
/// sprites), while `0.0` falls back to square (`SIZE_*`).
#[cfg(feature = "probes")]
fn emitter_size_y_makes_rectangular_quads() -> Result<String, String> {
    let measure = |size_y: f32| -> (f32, f32) {
        let rest = [
            (emit::LIFE_EXP, 1.0),
            (emit::BIRTHRATE, 1.0),
            (emit::SIZE_START, 4.0),
            (emit::SIZE_MID, 4.0),
            (emit::SIZE_END, 4.0),
            (emit::SIZE_START_Y, size_y),
            (emit::SIZE_MID_Y, size_y),
            (emit::SIZE_END_Y, size_y),
        ];
        let emitter = Emitter {
            update: Update::Single,
            facing: Facing::Camera,
            ..limit_emitter(Update::Single, &rest, &[])
        };
        let values = Values::of(&emitter);
        let mut particles = Particles::new(1, 4);
        particles.step(
            &emitter,
            &values,
            (0.1, false, true),
            (Mat4::IDENTITY, None),
            None,
        );
        let mut shape = Shape::default();
        let view = QuadView {
            cam_in_parent: Vec3::new(0.0, 0.0, 1.0),
            px_per_rad: 500.0,
            mip_bias: 0.0,
        };
        particles.quads(
            &emitter,
            &values,
            Mat4::IDENTITY,
            (Vec3::X, Vec3::Y),
            None,
            Some(view),
            &mut shape,
        );
        let min_x = shape
            .positions
            .iter()
            .map(|p| p[0])
            .fold(f32::INFINITY, f32::min);
        let max_x = shape
            .positions
            .iter()
            .map(|p| p[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let min_y = shape
            .positions
            .iter()
            .map(|p| p[1])
            .fold(f32::INFINITY, f32::min);
        let max_y = shape
            .positions
            .iter()
            .map(|p| p[1])
            .fold(f32::NEG_INFINITY, f32::max);
        (max_x - min_x, max_y - min_y)
    };
    let square = measure(0.0);
    let rect = measure(1.0);
    let ok = (square.0 - 4.0).abs() < 1e-3
        && (square.1 - 4.0).abs() < 1e-3
        && (rect.0 - 4.0).abs() < 1e-3
        && (rect.1 - 1.0).abs() < 1e-3;
    sim::probe::check(ok, format!("square={square:?}, rect={rect:?}"))
}
