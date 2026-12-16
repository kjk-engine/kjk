//! Visceral impact effects for planar lightsaber dismemberment:
//!
//! - Single-draw-call `OdysseyMaterial` (`HDR_GLOW`, additive, unlit, vertex
//!   color/alpha) ballistic bouncing spark pool (`MAX_SPARKS = 512`) plus
//!   instant cut-seam plasma flash ribbons. Hidden (`Visibility::Hidden`) when
//!   0 primitives are active (zero draw calls at rest).
//! - Intermittent post-cut sparking stumps for sliced droids/turrets (3–6
//!   electric sparks every 0.3–1.2 s for 3–5 s).
//! - Mono procedural cleave-thump clips registered into `sound::Added` (so the
//!   spatial mixer pans them cleanly once without double-panning or hit-stop
//!   clock stretching).
//! - Real-time directional camera micro-punch (`DismemberPunch`).

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use ragdoll::Material as DollMaterial;

use crate::lifecycle_view::SceneCamera;
use crate::material::OdysseyMaterial;
use crate::scene::{SceneEntity, game_to_bevy};
use crate::sim_host::{PresentedSnapshot, SceneSwap, view_ms};
use crate::sound::{Added, Cue, Cues};
use crate::surface::Surface;

/// Maximum simultaneous ballistic sparks and floor embers in the pooled mesh.
const MAX_SPARKS: usize = 1024;
/// Maximum simultaneous impact flash + horizontal anamorphic glint events.
const MAX_FLASHES: usize = 16;
/// Cap on per-frame `ragdoll::World::ray_hit` bounce traces across active sparks.
const MAX_BOUNCE_RAYS: usize = 20;
/// Gravity (m/s^2) in Game Z-up space.
const GRAVITY: f32 = 9.81;

/// Virtual clip names for mono procedural impact transients registered in `sound::Added`.
pub const CLIP_SABER_FLESH: &str = "__kjk/sever_saber_flesh";
pub const CLIP_SABER_METAL: &str = "__kjk/sever_saber_metal";
pub const CLIP_BLADE_FLESH: &str = "__kjk/sever_blade_flesh";

/// Recorded JA sear/burn layer played alongside `saber/saber_cut` (never `saberbounce`).
pub const SEAR_SOUNDS: [&str; 3] = [
    "sound/weapons/saber/saberhitwall1.wav",
    "sound/weapons/saber/saberhitwall2.wav",
    "sound/weapons/saber/saberhitwall3.wav",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum SparkTier {
    HotFragment,
    MainShower,
    LongTracer,
    GroundEmber,
}

#[derive(Clone, Copy)]
struct Spark {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    life: f32,
    floor_z: f32,
    electric: bool,
    width: f32,
    tier: SparkTier,
    exposure_s: f32,
    restitution: f32,
    tangential: f32,
    settled: bool,
    flicker_phase: f32,
}

#[derive(Clone, Copy)]
struct Flash {
    center: Vec3,
    age: f32,
    flash_life: f32,
    glint_life: f32,
    scale: f32,
    electric: bool,
}

#[derive(Clone, Copy)]
struct PendingBurst {
    chord: [Vec3; 2],
    plane_normal: Vec3,
    dir: Vec3,
    side: Vec3,
    floor_z: f32,
    is_metal: bool,
    remaining: usize,
    age: f32,
    duration: f32,
    rng: u64,
}

/// A sliced droid stump that throws intermittent electric sparks for 3–5 s.
pub struct DroidSparker {
    pub node: Entity,
    pub local: Vec3,
    pub floor_z: f32,
    pub next_ms: f64,
    pub until_ms: f64,
    pub seed: u64,
}

/// Real-time directional camera micro-punch on player-delivered dismemberments.
#[derive(Resource, Default)]
pub struct DismemberPunch {
    started_s: Option<f64>,
    duration_s: f64,
    /// Swing direction in Bevy world space (unit vector).
    dir_bevy: Vec3,
    /// Peak angular kick in radians (~0.014 rad ≈ 0.8°).
    strength: f32,
}

impl DismemberPunch {
    pub fn trigger(&mut self, swing_game: Vec3, heavy: bool, real_s: f64) {
        let dir = (game_to_bevy() * swing_game).normalize_or_zero();
        if dir == Vec3::ZERO {
            return;
        }
        self.started_s = Some(real_s);
        self.duration_s = if heavy { 0.145 } else { 0.115 };
        self.dir_bevy = dir;
        self.strength = if heavy { 0.016 } else { 0.011 };
    }

    /// Returns `(yaw_kick, pitch_kick)` in radians for the current real-time second.
    pub fn angles(&mut self, camera_right: Vec3, camera_up: Vec3, real_s: f64) -> (f32, f32) {
        let Some(started) = self.started_s else {
            return (0.0, 0.0);
        };
        let elapsed = real_s - started;
        if elapsed < 0.0 || elapsed >= self.duration_s {
            self.started_s = None;
            return (0.0, 0.0);
        }
        let t = (elapsed / self.duration_s) as f32;
        // Fast attack over first 18%, smooth damped bounce-back over remainder.
        let env = if t < 0.18 {
            t / 0.18
        } else {
            let decay = ((t - 0.18) / 0.82).clamp(0.0, 1.0);
            (1.0 - decay) * (1.0 - decay) * (decay * std::f32::consts::PI * 1.5).cos()
        };
        let yaw = self.dir_bevy.dot(camera_right) * self.strength * env;
        let pitch = self.dir_bevy.dot(camera_up) * self.strength * env;
        (yaw, pitch)
    }

    pub fn clear(&mut self) {
        self.started_s = None;
    }
}

/// Reusable scratch vertex/index buffers for zero-allocation per-frame FX batching.
#[derive(Default)]
struct FxBatch {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl FxBatch {
    fn clear_for(&mut self, quads: usize) {
        self.positions.clear();
        self.normals.clear();
        self.uvs.clear();
        self.colors.clear();
        self.indices.clear();
        self.positions.reserve(quads * 4);
        self.normals.reserve(quads * 4);
        self.uvs.reserve(quads * 4);
        self.colors.reserve(quads * 4);
        self.indices.reserve(quads * 6);
    }

    // Top half of atlas (v in [0.01, 0.49]): tapered spark capsule (u=0 tail -> u=1 head).
    #[allow(clippy::too_many_arguments)]
    fn push_capsule(
        &mut self,
        cam_pos: Vec3,
        cam_right: Vec3,
        tail_bevy: Vec3,
        head_bevy: Vec3,
        half_w: f32,
        col_head: [f32; 4],
        col_tail: [f32; 4],
    ) {
        let dir = head_bevy - tail_bevy;
        if dir.length_squared() < 1.0e-8 {
            return;
        }
        let mid = (tail_bevy + head_bevy) * 0.5;
        let view_dir = (cam_pos - mid).normalize_or_zero();
        let side = dir.cross(view_dir).try_normalize().unwrap_or(cam_right) * half_w;
        let base = self.positions.len() as u32;
        self.positions.extend([
            (tail_bevy - side).to_array(),
            (tail_bevy + side).to_array(),
            (head_bevy + side).to_array(),
            (head_bevy - side).to_array(),
        ]);
        self.normals.extend([view_dir.to_array(); 4]);
        self.uvs
            .extend([[0.0, 0.01], [0.0, 0.49], [1.0, 0.49], [1.0, 0.01]]);
        self.colors.extend([col_tail, col_tail, col_head, col_head]);
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    // Bottom half of atlas (v in [0.51, 0.99]): analytic radial Gaussian spot (strictly 0 on border).
    fn push_gaussian_quad(
        &mut self,
        cam_pos: Vec3,
        center_bevy: Vec3,
        axis_x: Vec3,
        axis_y: Vec3,
        col: [f32; 4],
    ) {
        let view_dir = (cam_pos - center_bevy).normalize_or_zero();
        let base = self.positions.len() as u32;
        self.positions.extend([
            (center_bevy - axis_x - axis_y).to_array(),
            (center_bevy + axis_x - axis_y).to_array(),
            (center_bevy + axis_x + axis_y).to_array(),
            (center_bevy - axis_x + axis_y).to_array(),
        ]);
        self.normals.extend([view_dir.to_array(); 4]);
        self.uvs
            .extend([[0.0, 0.51], [1.0, 0.51], [1.0, 0.99], [0.0, 0.99]]);
        self.colors.extend([col; 4]);
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// Pooled ballistic sparks, cut-seam plasma flashes, and intermittent droid
/// stump sparkers, rendered in one batched additive HDR draw call.
#[derive(Resource, Default)]
pub struct SeverFx {
    sparks: Vec<Spark>,
    flashes: Vec<Flash>,
    pending_bursts: Vec<PendingBurst>,
    batch: FxBatch,
    pub droid_sparkers: Vec<DroidSparker>,
    /// Scene-wide cache of two-sided `OdysseyMaterial::sliced_body()` twins so
    /// multiple dismembered corpses of the same archetype share one material.
    pub sliced_mats: std::collections::HashMap<AssetId<OdysseyMaterial>, Handle<OdysseyMaterial>>,
    /// Single shared empty mesh handle reused when clearing rigid `+`-side bone meshes.
    pub empty_mesh: Option<Handle<Mesh>>,
    /// Shared 256×256 dual-channel 3D smooth noise LUT bound to `WOUND_CAP` / `wound_collar`.
    pub wound_noise_tex: Option<Handle<Image>>,
    mesh_entity: Option<Entity>,
    mesh_handle: Option<Handle<Mesh>>,
    atlas_handle: Option<Handle<Image>>,
    mesh_visible: bool,
    ray_cursor: usize,
    last_real_s: Option<f64>,
    pub last_thump_ms: f64,
    clips_registered: bool,
}

#[derive(Component)]
pub struct SeverFxMesh;

impl SeverFx {
    pub fn clear(&mut self) {
        self.sparks.clear();
        self.flashes.clear();
        self.pending_bursts.clear();
        self.droid_sparkers.clear();
        self.sliced_mats.clear();
        self.empty_mesh = None;
        self.mesh_visible = false;
        self.ray_cursor = 0;
        self.last_real_s = None;
        self.last_thump_ms = f64::NEG_INFINITY;
    }

    fn push_spark(&mut self, spark: Spark, slot_hint: usize) {
        if self.sparks.len() >= MAX_SPARKS {
            let replace = slot_hint % MAX_SPARKS;
            self.sparks[replace] = spark;
        } else {
            self.sparks.push(spark);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_tiered_spark(
        &mut self,
        chord: [Vec3; 2],
        plane_normal: Vec3,
        dir: Vec3,
        side: Vec3,
        floor_z: f32,
        is_metal: bool,
        tier: SparkTier,
        rng: &mut u64,
        idx: usize,
    ) {
        let mut next_f = || -> f32 {
            *rng = crate::view_rng::mix64(rng.wrapping_add(1));
            (*rng >> 40) as f32 / ((1u32 << 24) as f32)
        };

        let along = next_f();
        let pos = chord[0].lerp(chord[1], along)
            + plane_normal * ((next_f() - 0.5) * 0.04)
            + Vec3::Z * ((next_f() - 0.5) * 0.03);

        // Directional coherence: 65% tight 25-45 deg cone along swing, 25% broader fan, 10% scatter.
        let cone_roll = next_f();
        let (spread_side, spread_norm, up_bias) = if tier == SparkTier::GroundEmber {
            (1.15, 0.90, -0.15 + next_f() * 0.55)
        } else if cone_roll < 0.65 {
            (0.55, 0.42, 0.08 + next_f() * 0.28)
        } else if cone_roll < 0.90 {
            (1.25, 0.85, 0.05 + next_f() * 0.45)
        } else {
            (2.40, 1.85, -0.25 + next_f() * 0.90)
        };
        let spray = (dir
            + side * ((next_f() - 0.5) * 2.0 * spread_side)
            + plane_normal * ((next_f() - 0.5) * 2.0 * spread_norm)
            + Vec3::Z * up_bias)
            .normalize_or_zero();

        let (speed, life, width, exposure_s, restitution, tangential) = match tier {
            SparkTier::HotFragment => (
                4.0 + next_f() * 6.0,
                0.095 + next_f() * 0.145,
                0.018 + next_f() * 0.011,
                0.011 + next_f() * 0.006,
                0.35,
                0.68,
            ),
            SparkTier::MainShower => (
                5.0 + next_f() * 10.0,
                0.13 + next_f() * 0.27,
                0.0095 + next_f() * 0.0060,
                0.011 + next_f() * 0.006,
                0.38,
                0.70,
            ),
            SparkTier::LongTracer => (
                10.0 + next_f() * 12.0,
                0.19 + next_f() * 0.28,
                0.0055 + next_f() * 0.0032,
                0.016 + next_f() * 0.008,
                0.42,
                0.75,
            ),
            SparkTier::GroundEmber => (
                1.2 + next_f() * 4.8,
                0.70 + next_f() * 1.60,
                0.0085 + next_f() * 0.0065,
                0.008 + next_f() * 0.005,
                0.25 + next_f() * 0.15,
                0.55 + next_f() * 0.20,
            ),
        };
        let electric = is_metal && tier != SparkTier::GroundEmber && idx.is_multiple_of(3);
        let flicker_phase = next_f() * std::f32::consts::TAU;
        self.push_spark(
            Spark {
                pos,
                vel: spray * speed,
                age: 0.0,
                life,
                floor_z,
                electric,
                width,
                tier,
                exposure_s,
                restitution,
                tangential,
                settled: false,
                flicker_phase,
            },
            idx + (*rng as usize),
        );
    }

    /// Spawns a 4-tier directional spark shower (75% immediate + 25% staggered
    /// over 60-100 ms), bouncing floor embers, an analytic radial contact flash,
    /// and a screen-horizontal anamorphic lens glint.
    pub fn emit_cut(
        &mut self,
        chord: [Vec3; 2],
        plane_normal: Vec3,
        swing_vel: Vec3,
        material: DollMaterial,
        floor_z: f32,
        seed: u64,
    ) {
        let is_metal = material == DollMaterial::Metal;
        let chord_len = chord[0].distance(chord[1]);
        let size_scale = (chord_len / 0.28).clamp(0.45, 1.25) * if is_metal { 1.18 } else { 1.0 };

        let swing_dir = swing_vel.normalize_or_zero();
        let dir = if swing_dir.length_squared() > 0.1 {
            swing_dir
        } else {
            plane_normal.cross(Vec3::Z).normalize_or_zero()
        };
        let side = dir
            .cross(plane_normal)
            .try_normalize()
            .unwrap_or_else(|| dir.cross(Vec3::Z).normalize_or_zero());

        // Analytic radial contact flash (35-48 ms) + screen-horizontal optical streak (80-105 ms).
        if self.flashes.len() >= MAX_FLASHES {
            self.flashes.remove(0);
        }
        self.flashes.push(Flash {
            center: (chord[0] + chord[1]) * 0.5,
            age: 0.0,
            flash_life: if is_metal { 0.048 } else { 0.040 },
            glint_life: if is_metal { 0.105 } else { 0.088 },
            scale: size_scale.clamp(0.65, 1.25),
            electric: is_metal,
        });

        let mut rng = seed ^ 0x9E37_79B9_7F4A_7C15;
        let hot_total = (18.0 * size_scale).round() as usize;
        let main_total = (68.0 * size_scale).round() as usize;
        let tracer_total = (22.0 * size_scale).round() as usize;
        let ground_total = (34.0 * size_scale).round() as usize;

        // Emit 75% immediately on the impact frame.
        let hot_now = (hot_total * 3) / 4;
        let main_now = (main_total * 3) / 4;
        let tracer_now = (tracer_total * 3) / 4;
        let ground_now = (ground_total * 3) / 4;

        let mut seq = 0usize;
        for (tier, count) in [
            (SparkTier::HotFragment, hot_now),
            (SparkTier::MainShower, main_now),
            (SparkTier::LongTracer, tracer_now),
            (SparkTier::GroundEmber, ground_now),
        ] {
            for _ in 0..count {
                self.spawn_tiered_spark(
                    chord,
                    plane_normal,
                    dir,
                    side,
                    floor_z,
                    is_metal,
                    tier,
                    &mut rng,
                    seq,
                );
                seq += 1;
            }
        }

        // Stagger remaining ~25% over 75 ms so the shower streams organically.
        let delayed = (hot_total - hot_now)
            + (main_total - main_now)
            + (tracer_total - tracer_now)
            + (ground_total - ground_now);
        if delayed > 0 {
            self.pending_bursts.push(PendingBurst {
                chord,
                plane_normal,
                dir,
                side,
                floor_z,
                is_metal,
                remaining: delayed,
                age: 0.0,
                duration: 0.075,
                rng,
            });
        }
    }

    /// Emits a small post-cut electrical burst from a severed droid stump.
    fn emit_droid_sputter(&mut self, at: Vec3, floor_z: f32, seed: u64) {
        let mut rng = seed ^ 0xD1B5_4A32_D192_ED03;
        let count = 3 + (rng % 4) as usize;
        let mut next_f = || -> f32 {
            rng = crate::view_rng::mix64(rng.wrapping_add(1));
            (rng >> 40) as f32 / ((1u32 << 24) as f32)
        };
        for i in 0..count {
            let angle = next_f() * std::f32::consts::TAU;
            let elev = 0.25 + next_f() * 0.85;
            let dir = Vec3::new(angle.cos(), angle.sin(), elev).normalize();
            let speed = 1.6 + next_f() * 3.4;
            let spark = Spark {
                pos: at,
                vel: dir * speed,
                age: 0.0,
                life: 0.22 + next_f() * 0.34,
                floor_z,
                electric: i % 2 == 0,
                width: 0.006 + next_f() * 0.004,
                tier: SparkTier::MainShower,
                exposure_s: 0.011,
                restitution: 0.36,
                tangential: 0.72,
                settled: false,
                flicker_phase: next_f() * std::f32::consts::TAU,
            };
            if self.sparks.len() < MAX_SPARKS {
                self.sparks.push(spark);
            }
        }
    }
}

/// Precomputed 256×256 RGBA8 tileable dual-channel 3D smooth noise LUT for
/// `WOUND_CAP` (1-tap hardware bilinear 3D noise):
/// - `R = field_a(x, y)`, `G = field_a((x + 37) % 256, (y + 239) % 256)`
/// - `B = field_b(x, y)`, `A = field_b((x + 37) % 256, (y + 239) % 256)`
pub fn build_wound_noise_image() -> Image {
    const N: usize = 256;
    let mut field_a = vec![0u8; N * N];
    let mut field_b = vec![0u8; N * N];
    for y in 0..N {
        for x in 0..N {
            let k = (x as u64) | ((y as u64) << 16);
            let ha = crate::view_rng::mix64(k ^ 0x9E37_79B9_7F4A_7C15);
            let hb = crate::view_rng::mix64(k ^ 0xD1B5_4A32_D192_ED03);
            field_a[y * N + x] = (ha >> 56) as u8;
            field_b[y * N + x] = (hb >> 56) as u8;
        }
    }
    let mut data = vec![0u8; N * N * 4];
    for y in 0..N {
        let y2 = (y + 239) & 255;
        for x in 0..N {
            let x2 = (x + 37) & 255;
            let i0 = y * N + x;
            let i1 = y2 * N + x2;
            let o = i0 * 4;
            data[o] = field_a[i0];
            data[o + 1] = field_a[i1];
            data[o + 2] = field_b[i0];
            data[o + 3] = field_b[i1];
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: N as u32,
            height: N as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..Default::default()
    });
    image
}

/// Procedural 128x256 RGBA8 soft analytic mask atlas (strictly 0 on all borders):
/// - Top half (`v in [0.0, 0.5]`): velocity-aligned spark capsule (rounded bright head,
///   tapered tail, Gaussian lateral profile).
/// - Bottom half (`v in [0.5, 1.0]`): smooth radial Gaussian (`exp(-r^2 * 7.5)`) for
///   contact flash, horizontal anamorphic lens glint, and resting floor ember dots.
fn build_fx_atlas_image() -> Image {
    const W: u32 = 128;
    const H: u32 = 256;
    const HALF_H: u32 = 128;
    let mut data = vec![0u8; (W * H * 4) as usize];

    let smoothstep = |e0: f32, e1: f32, x: f32| -> f32 {
        let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };

    // Top half (y in 0..128): tapered velocity-aligned spark capsule.
    // u = 0 is tail, u = 1 is leading head; v_local in [-1, 1] is lateral width.
    for y in 0..HALF_H {
        let v_local = ((y as f32 + 0.5) / HALF_H as f32) * 2.0 - 1.0;
        let lat_edge = 1.0 - smoothstep(0.70, 0.96, v_local.abs());
        for x in 0..W {
            let u = (x as f32 + 0.5) / W as f32;
            // Taper radius gently from head (u ~ 0.85, r = 0.42) down to tail (u = 0, r = 0.14).
            let half_thick = 0.14 + 0.30 * smoothstep(0.0, 0.84, u);
            let head_cap = 1.0 - smoothstep(0.84, 0.98, u);
            let tail_fade = smoothstep(0.02, 0.45, u);
            let radial = (v_local / half_thick.max(0.05)).abs();
            // Rounded circular head falloff near u in [0.76..0.98].
            let head_dx = ((u - 0.82) / 0.16).max(0.0);
            let r2 = radial * radial + head_dx * head_dx * 2.4;
            let core = (-r2 * 2.8).exp();
            // Extra hot core pin at leading head.
            let hot_head = (-(head_dx * head_dx * 3.5 + radial * radial * 4.5)).exp() * 0.45;
            let a = ((core + hot_head) * tail_fade * head_cap * lat_edge).clamp(0.0, 1.0);
            let idx = ((y * W + x) * 4) as usize;
            data[idx] = 255;
            data[idx + 1] = 255;
            data[idx + 2] = 255;
            data[idx + 3] = (a * 255.0).round() as u8;
        }
    }

    // Bottom half (y in 128..256): analytic radial Gaussian spot (strictly 0 before quad edge).
    for y in 0..HALF_H {
        let dy = ((y as f32 + 0.5) / HALF_H as f32) * 2.0 - 1.0;
        for x in 0..W {
            let dx = ((x as f32 + 0.5) / W as f32) * 2.0 - 1.0;
            let r2 = dx * dx + dy * dy;
            let r = r2.sqrt();
            let edge = 1.0 - smoothstep(0.72, 0.96, r);
            let g = (-r2 * 7.2).exp() * edge;
            let idx = (((y + HALF_H) * W + x) * 4) as usize;
            data[idx] = 255;
            data[idx + 1] = 255;
            data[idx + 2] = 255;
            data[idx + 3] = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }

    let mut image = Image::new(
        Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..Default::default()
    });
    image
}

/// Synthesizes crisp mono procedural cleave-thump clips once and registers them
/// into `sound::Added`. Identical left/right samples let the mixer pan cleanly
/// in 3D space without double-panning.
pub fn ensure_audio_clips(mut fx: ResMut<SeverFx>, mut added: Option<ResMut<Added>>) {
    if fx.clips_registered {
        return;
    }
    let Some(added) = added.as_deref_mut() else {
        return;
    };
    fx.clips_registered = true;
    added.0.push((
        CLIP_SABER_FLESH.into(),
        synth_cleave_clip(CleaveKind::SaberFlesh),
    ));
    added.0.push((
        CLIP_SABER_METAL.into(),
        synth_cleave_clip(CleaveKind::SaberMetal),
    ));
    added.0.push((
        CLIP_BLADE_FLESH.into(),
        synth_cleave_clip(CleaveKind::BladeFlesh),
    ));
}

enum CleaveKind {
    SaberFlesh,
    SaberMetal,
    BladeFlesh,
}

fn synth_cleave_clip(kind: CleaveKind) -> audio::Clip {
    const RATE: u32 = 44_100;
    let duration_s = match kind {
        CleaveKind::SaberFlesh => 0.22,
        CleaveKind::SaberMetal => 0.28,
        CleaveKind::BladeFlesh => 0.14,
    };
    let samples = (RATE as f32 * duration_s) as usize;
    let mut frames = Vec::with_capacity(samples);
    let mut phase = 0.0f32;
    let mut ring_phase = 0.0f32;
    let mut rng = 0x517C_C1B7_2722_0A95u64;
    let mut lp = 0.0f32;

    for i in 0..samples {
        let t = i as f32 / RATE as f32;
        rng = crate::view_rng::mix64(rng.wrapping_add(1));
        let white = ((rng >> 40) as f32 / ((1u32 << 23) as f32)) - 1.0;

        let sample = match kind {
            CleaveKind::SaberFlesh => {
                // Punchy sub-bass pitch drop (98 Hz -> 36 Hz over 85 ms) + crisp plasma crack.
                let freq = 36.0 + 62.0 * (-t * 28.0).exp();
                phase += std::f32::consts::TAU * freq / RATE as f32;
                let attack = (t / 0.003).min(1.0);
                let sub = phase.sin() * (-t * 19.0).exp() * 0.78 * attack;
                lp += 0.22 * (white - lp);
                let crack = (white - lp) * (-t * 42.0).exp() * 0.42 * attack;
                let sizzle =
                    (white - lp) * (-t * 9.5).exp() * 0.14 * ((t - 0.015).max(0.0) / 0.02).min(1.0);
                (sub + crack + sizzle).tanh() * 0.92
            }
            CleaveKind::SaberMetal => {
                // Heavy low metallic shear thump + inharmonic clang + electric arc burst.
                let freq = 42.0 + 78.0 * (-t * 24.0).exp();
                phase += std::f32::consts::TAU * freq / RATE as f32;
                ring_phase +=
                    std::f32::consts::TAU * (520.0 + 210.0 * (-t * 16.0).exp()) / RATE as f32;
                let attack = (t / 0.002).min(1.0);
                let sub = phase.sin() * (-t * 16.0).exp() * 0.70 * attack;
                let clang = (ring_phase.sin() + (ring_phase * 1.47).sin() * 0.5)
                    * (-t * 22.0).exp()
                    * 0.28
                    * attack;
                lp += 0.35 * (white - lp);
                let arc = (white - lp) * (-t * 18.0).exp() * 0.45 * attack;
                (sub + clang + arc).tanh() * 0.92
            }
            CleaveKind::BladeFlesh => {
                // Crisp heavy melee cleave thud + wet slice transient (no plasma).
                let freq = 46.0 + 54.0 * (-t * 36.0).exp();
                phase += std::f32::consts::TAU * freq / RATE as f32;
                let attack = (t / 0.0025).min(1.0);
                let thud = phase.sin() * (-t * 26.0).exp() * 0.72 * attack;
                lp += 0.18 * (white - lp);
                let slice = lp * (-t * 35.0).exp() * 0.55 * attack;
                (thud + slice).tanh() * 0.88
            }
        };
        // Mono (identical L=R) so the spatial mixer pans cleanly once.
        frames.push([sample, sample]);
    }
    audio::Clip::from_stereo(RATE, frames)
}

/// Despawns the persistent sever-FX mesh entity and resets FX + registered-clip
/// state when returning to the main menu.
pub(crate) fn uninstall(world: &mut World) {
    let entities: Vec<Entity> = world
        .query_filtered::<Entity, With<SeverFxMesh>>()
        .iter(world)
        .collect();
    for entity in entities {
        if let Ok(entity) = world.get_entity_mut(entity) {
            entity.despawn();
        }
    }
    if let Some(mut fx) = world.get_resource_mut::<SeverFx>() {
        *fx = SeverFx::default();
    }
    if let Some(mut punch) = world.get_resource_mut::<DismemberPunch>() {
        *punch = DismemberPunch::default();
    }
}

/// Steps active ballistic sparks, droid stump sparkers, and cut-seam flashes,
/// rebuilding the single batched additive HDR `OdysseyMaterial` mesh.
#[allow(clippy::too_many_arguments)]
pub fn step_and_draw(
    swap: Option<Res<SceneSwap>>,
    mut seen_swap: Local<Option<u32>>,
    mut fx: ResMut<SeverFx>,
    presented: Option<Res<PresentedSnapshot>>,
    view: Option<Res<crate::play_view::View>>,
    time: Res<Time<Real>>,
    held: Option<Res<console::AnimationTime>>,
    camera: Query<&GlobalTransform, SceneCamera>,
    globals: Query<&GlobalTransform>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    mut vis: Query<&mut Visibility, With<SeverFxMesh>>,
    mut cues: Option<ResMut<Cues>>,
    mut commands: Commands,
) {
    let now_s = held
        .as_deref()
        .and_then(|h| h.0)
        .map(f64::from)
        .unwrap_or_else(|| time.elapsed_secs_f64());

    let gen_id = swap.map(|s| s.generation);
    if *seen_swap != gen_id {
        *seen_swap = gen_id;
        fx.clear();
        if let Some(e) = fx.mesh_entity.take() {
            commands.entity(e).despawn();
        }
        fx.mesh_handle = None;
    }

    // Fast zero-work exit when no sparks, flashes, bursts, or droid sparkers are active.
    if fx.sparks.is_empty()
        && fx.flashes.is_empty()
        && fx.pending_bursts.is_empty()
        && fx.droid_sparkers.is_empty()
    {
        if fx.mesh_visible {
            if let Some(e) = fx.mesh_entity
                && let Ok(mut v) = vis.get_mut(e)
            {
                *v = Visibility::Hidden;
            }
            fx.mesh_visible = false;
        }
        fx.last_real_s = Some(now_s);
        return;
    }

    // Trigger intermittent droid stump sparkers using view time.
    if let Some(presented) = presented.as_deref() {
        let now_ms = view_ms(&presented.0);
        let to_game = game_to_bevy().inverse();
        let mut to_emit: Vec<(Vec3, f32, u64)> = Vec::new();
        fx.droid_sparkers.retain_mut(|sp| {
            if now_ms > sp.until_ms {
                return false;
            }
            let Ok(gt) = globals.get(sp.node) else {
                return false;
            };
            if now_ms >= sp.next_ms {
                let at_game = to_game * gt.transform_point(sp.local);
                to_emit.push((at_game, sp.floor_z, sp.seed));
                sp.seed = crate::view_rng::mix64(sp.seed.wrapping_add(1));
                let frac = (sp.seed >> 40) as f32 / ((1u32 << 24) as f32);
                sp.next_ms = now_ms + (300.0 + f64::from(frac) * 900.0);
            }
            true
        });
        for (at, fz, seed) in to_emit {
            fx.emit_droid_sputter(at, fz, seed);
            if let Some(cues) = cues.as_deref_mut() {
                let idx = (seed as usize) % SEAR_SOUNDS.len();
                let mut cue = Cue::at(
                    SEAR_SOUNDS[idx].to_string(),
                    at / asset_ja::UNIT,
                    now_ms as f32,
                );
                cue.gain = 0.22;
                cue.rate = 1.48 + (((seed >> 12) & 0xff) as f64 / 255.0) * 0.28;
                cues.0.push(cue);
            }
        }
    }

    // Step sparks & flashes in real time during live play (so hit-stop freezes
    // enemies while sparks burst crisply), and on held `AnimationTime` during
    // deterministic `record` captures.
    let dt = fx
        .last_real_s
        .map_or(1.0 / 60.0, |was| (now_s - was).clamp(0.0, 0.05) as f32);
    fx.last_real_s = Some(now_s);

    // Emit staggered delayed sparks over 60-100 ms so the burst streams organically.
    let mut bursts = std::mem::take(&mut fx.pending_bursts);
    bursts.retain_mut(|b| {
        b.age += dt;
        let rem_t = (b.duration - b.age).max(0.0);
        let emit_now = if rem_t <= 1.0e-4 {
            b.remaining
        } else {
            ((b.remaining as f32) * (dt / (rem_t + dt))).ceil() as usize
        }
        .min(b.remaining);
        for k in 0..emit_now {
            b.rng = crate::view_rng::mix64(b.rng.wrapping_add(1));
            let r = (b.rng >> 40) as f32 / ((1u32 << 24) as f32);
            let tier = if r < 0.14 {
                SparkTier::HotFragment
            } else if r < 0.62 {
                SparkTier::MainShower
            } else if r < 0.78 {
                SparkTier::LongTracer
            } else {
                SparkTier::GroundEmber
            };
            fx.spawn_tiered_spark(
                b.chord,
                b.plane_normal,
                b.dir,
                b.side,
                b.floor_z,
                b.is_metal,
                tier,
                &mut b.rng,
                k,
            );
        }
        b.remaining -= emit_now;
        b.remaining > 0
    });
    fx.pending_bursts = bursts;

    fx.flashes.retain_mut(|fl| {
        fl.age += dt;
        fl.age < fl.glint_life.max(fl.flash_life)
    });

    let ragdoll_world = view.as_deref().map(|v| v.cast.ragdolls.world());
    let spark_len = fx.sparks.len();
    let cursor = if spark_len > 0 {
        fx.ray_cursor % spark_len
    } else {
        0
    };
    let mut ray_attempts = 0usize;
    let mut idx = 0usize;
    fx.sparks.retain_mut(|sp| {
        let my_idx = idx;
        idx += 1;
        sp.age += dt;
        if sp.age >= sp.life {
            return false;
        }
        if sp.settled {
            return true;
        }
        let prev = sp.pos;
        sp.vel.z -= GRAVITY * dt;
        let drag = match sp.tier {
            SparkTier::LongTracer => 0.35,
            SparkTier::GroundEmber => 0.85,
            _ => 0.60,
        };
        sp.vel *= (1.0 - drag * dt).max(0.2);
        let next = prev + sp.vel * dt;
        // Only trace world geometry rays for floor-bound embers and descending
        // main-shower sparks near the ground; fast tracers/fragments use O(1) floor plane.
        let wants_ray = matches!(sp.tier, SparkTier::GroundEmber | SparkTier::MainShower)
            && (next.z < sp.floor_z + 0.35
                || (sp.tier == SparkTier::GroundEmber && sp.vel.z < -1.0));
        let in_budget = ray_attempts < MAX_BOUNCE_RAYS
            && wants_ray
            && (spark_len <= MAX_BOUNCE_RAYS
                || my_idx.wrapping_sub(cursor) % spark_len < MAX_BOUNCE_RAYS);
        if in_budget && let Some(world) = ragdoll_world {
            ray_attempts += 1;
            if let Some((hit, n)) = world.ray_hit(prev, next) {
                let vn = sp.vel.dot(n);
                if vn < 0.0 {
                    let vt = sp.vel - n * vn;
                    sp.vel = vt * sp.tangential - n * (vn * sp.restitution);
                }
                sp.pos = hit + n * 0.005;
                if sp.tier == SparkTier::GroundEmber && n.z > 0.65 && sp.vel.length_squared() < 0.30
                {
                    sp.vel = Vec3::ZERO;
                    sp.settled = true;
                }
                return true;
            }
        }
        if next.z < sp.floor_z {
            sp.pos = Vec3::new(next.x, next.y, sp.floor_z + 0.005);
            if sp.vel.z < 0.0 {
                sp.vel.x *= sp.tangential;
                sp.vel.y *= sp.tangential;
                sp.vel.z = -sp.vel.z * sp.restitution;
            }
            if sp.tier == SparkTier::GroundEmber && sp.vel.length_squared() < 0.30 {
                sp.vel = Vec3::ZERO;
                sp.settled = true;
            }
        } else {
            sp.pos = next;
        }
        true
    });
    fx.ray_cursor = cursor.wrapping_add(MAX_BOUNCE_RAYS);

    if fx.sparks.is_empty() && fx.flashes.is_empty() {
        if fx.mesh_visible {
            if let Some(e) = fx.mesh_entity
                && let Ok(mut v) = vis.get_mut(e)
            {
                *v = Visibility::Hidden;
            }
            fx.mesh_visible = false;
        }
        return;
    }

    let (cam_pos_bevy, cam_right_bevy, cam_up_bevy) = camera
        .single()
        .map_or((Vec3::new(0.0, 2.0, 5.0), Vec3::X, Vec3::Y), |gt| {
            (gt.translation(), gt.right().as_vec3(), gt.up().as_vec3())
        });
    let to_bevy = game_to_bevy();

    let quad_count = fx.sparks.len() + fx.flashes.len() * 3;
    let SeverFx {
        sparks,
        flashes,
        batch,
        ..
    } = &mut *fx;
    batch.clear_for(quad_count);

    // 4-tier ballistic sparks & settled glowing floor ember dots.
    for sp in sparks.iter() {
        let frac = (sp.age / sp.life).clamp(0.0, 1.0);
        let head = to_bevy * sp.pos;
        let fade = (1.0 - frac).powf(1.55);

        if sp.settled {
            // Stationary glowing orange floor ember dot with gentle organic shimmer.
            let shimmer = 0.82 + 0.18 * (sp.age * 7.5 + sp.flicker_phase).sin();
            let cool = (1.0 - frac).powf(1.15) * shimmer;
            let rad = sp.width * (2.05 - 0.45 * frac);
            let col = [
                1.38 * cool,
                (0.54 - 0.34 * frac).max(0.08) * cool,
                0.06 * cool,
                (1.0 - frac * frac).clamp(0.0, 1.0),
            ];
            batch.push_gaussian_quad(
                cam_pos_bevy,
                head,
                cam_right_bevy * rad,
                cam_up_bevy * rad,
                col,
            );
            continue;
        }

        let vel_b = to_bevy * sp.vel;
        let speed = vel_b.length();
        // Streak length from projected velocity * simulated shutter exposure.
        let (min_len, max_len) = match sp.tier {
            SparkTier::LongTracer => (0.075, 0.48),
            SparkTier::HotFragment => (0.042, 0.22),
            SparkTier::GroundEmber => (0.018, 0.085),
            SparkTier::MainShower => (0.032, 0.26),
        };
        let trail_len = (speed * sp.exposure_s).clamp(min_len, max_len);
        let vel_dir = vel_b.try_normalize().unwrap_or(Vec3::Y);
        let tail = head - vel_dir * trail_len;

        let (col_h, col_t) = if sp.electric {
            ([1.35, 1.48, 1.65, fade], [0.42, 0.82, 1.25, fade * 0.32])
        } else {
            match sp.tier {
                SparkTier::HotFragment => {
                    // White-hot incandescent droplets cooling through golden orange.
                    let g = (1.42 - 0.72 * frac).max(0.42);
                    let b = (1.08 - 0.88 * frac).max(0.10);
                    ([1.68, g, b, fade], [1.28, g * 0.58, b * 0.24, fade * 0.42])
                }
                SparkTier::MainShower => {
                    // Dense bright cream-gold shower.
                    let g = (1.20 - 0.66 * frac).max(0.24);
                    let b = (0.85 - 0.74 * frac).max(0.05);
                    ([1.42, g, b, fade], [1.10, g * 0.46, 0.04, fade * 0.30])
                }
                SparkTier::LongTracer => {
                    // Thin fast golden-amber arcs.
                    let g = (0.94 - 0.58 * frac).max(0.16);
                    let b = (0.34 - 0.30 * frac).max(0.02);
                    ([1.28, g, b, fade], [0.98, g * 0.38, 0.02, fade * 0.22])
                }
                SparkTier::GroundEmber => {
                    // Warm orange-red droplets dropping toward the floor.
                    let g = (0.68 - 0.46 * frac).max(0.10);
                    ([1.24, g, 0.08, fade], [0.96, g * 0.38, 0.02, fade * 0.34])
                }
            }
        };
        let w = sp.width * (1.0 - 0.35 * frac);
        batch.push_capsule(cam_pos_bevy, cam_right_bevy, tail, head, w, col_h, col_t);
    }

    // Analytic radial white-hot contact flash + separate screen-horizontal anamorphic lens glint.
    for fl in flashes.iter() {
        let c = to_bevy * fl.center;
        let dist = (cam_pos_bevy - c).length().max(0.6);

        // 1. Tight radial white-hot contact core (25-50 ms, strictly zero before quad edge).
        if fl.age < fl.flash_life {
            let f_t = (fl.age / fl.flash_life).clamp(0.0, 1.0);
            let f_env = (1.0 - f_t) * (1.0 - f_t);
            let core_r = (0.14 + 0.10 * f_t) * fl.scale;
            let halo_r = (0.34 + 0.14 * f_t) * fl.scale;
            let core_col = if fl.electric {
                [1.35, 1.45, 1.55, f_env]
            } else {
                [1.45, 1.32, 1.05, f_env]
            };
            let halo_col = if fl.electric {
                [0.65, 0.85, 1.15, f_env * 0.55]
            } else {
                [1.10, 0.62, 0.22, f_env * 0.52]
            };
            batch.push_gaussian_quad(
                cam_pos_bevy,
                c,
                cam_right_bevy * core_r,
                cam_up_bevy * core_r,
                core_col,
            );
            batch.push_gaussian_quad(
                cam_pos_bevy,
                c,
                cam_right_bevy * halo_r,
                cam_up_bevy * halo_r,
                halo_col,
            );
        }

        // 2. Screen-horizontal anamorphic optical streak (60-110 ms, always horizontal).
        if fl.age < fl.glint_life {
            let g_t = (fl.age / fl.glint_life).clamp(0.0, 1.0);
            let g_env = (1.0 - g_t).powf(1.85);
            // Spans ~60-80% of screen width regardless of cut orientation, soft thin central band.
            let streak_half_w = (dist * 0.58) * fl.scale * (0.85 + 0.35 * g_t);
            let streak_half_h = (dist * 0.024) * fl.scale * (1.0 - 0.35 * g_t);
            let glint_col = if fl.electric {
                [0.85, 1.02, 1.32, g_env * 0.82]
            } else {
                [1.35, 1.08, 0.62, g_env * 0.82]
            };
            batch.push_gaussian_quad(
                cam_pos_bevy,
                c,
                cam_right_bevy * streak_half_w,
                cam_up_bevy * streak_half_h,
                glint_col,
            );
        }
    }

    // Lazily create the single batched additive HDR_GLOW OdysseyMaterial mesh entity
    // backed by the analytic soft-capsule / radial-Gaussian mask atlas.
    let handle = match &fx.mesh_handle {
        Some(h) => h.clone(),
        None => {
            let atlas_h = fx
                .atlas_handle
                .get_or_insert_with(|| images.add(build_fx_atlas_image()))
                .clone();
            let mut mesh = Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            );
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, fx.batch.positions.clone());
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, fx.batch.normals.clone());
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, fx.batch.uvs.clone());
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, fx.batch.colors.clone());
            mesh.insert_indices(Indices::U32(fx.batch.indices.clone()));
            let mesh_h = meshes.add(mesh);
            // Additive, unlit, depth-tested 3D HDR glow (> 1.5 triggers HDR_GLOW linear bloom!).
            let mat = OdysseyMaterial::new(
                Vec4::ONE,
                Some(atlas_h),
                None,
                None,
                Surface::Lighten,
                &crate::lights::Lighting {
                    self_illum: [0.0; 3],
                    ambient: [1.0; 3],
                    diffuse: [1.0; 3],
                    alpha: 1.0,
                    is_static: false,
                    is_room: false,
                    room_flat: false,
                    fogged: false,
                },
                &crate::lights::AreaLight::ambient([1.0; 3]),
            )
            .glowing(2.5)
            .no_soft_fade();
            let mat_h = materials.add(mat);
            let e = commands
                .spawn((
                    SeverFxMesh,
                    SceneEntity,
                    Mesh3d(mesh_h.clone()),
                    MeshMaterial3d(mat_h),
                    Transform::IDENTITY,
                    NoFrustumCulling,
                ))
                .id();
            fx.mesh_entity = Some(e);
            fx.mesh_handle = Some(mesh_h.clone());
            fx.mesh_visible = true;
            return;
        }
    };

    // Update live Mesh attribute buffers in-place (zero per-frame heap allocations).
    if let Some(mut mesh) = meshes.get_mut(&handle) {
        if let Some(VertexAttributeValues::Float32x3(dst)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
        {
            dst.clear();
            dst.extend_from_slice(&fx.batch.positions);
        }
        if let Some(VertexAttributeValues::Float32x3(dst)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL)
        {
            dst.clear();
            dst.extend_from_slice(&fx.batch.normals);
        }
        if let Some(VertexAttributeValues::Float32x2(dst)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_UV_0)
        {
            dst.clear();
            dst.extend_from_slice(&fx.batch.uvs);
        }
        if let Some(VertexAttributeValues::Float32x4(dst)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_COLOR)
        {
            dst.clear();
            dst.extend_from_slice(&fx.batch.colors);
        }
        if let Some(Indices::U32(dst)) = mesh.indices_mut() {
            dst.clear();
            dst.extend_from_slice(&fx.batch.indices);
        }
    }
    if !fx.mesh_visible
        && let Some(e) = fx.mesh_entity
        && let Ok(mut v) = vis.get_mut(e)
    {
        *v = Visibility::Inherited;
        fx.mesh_visible = true;
    }
}
