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
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use ragdoll::Material as DollMaterial;

use crate::lifecycle_view::SceneCamera;
use crate::material::{OdysseyMaterial, Surface};
use crate::scene::{SceneEntity, game_to_bevy};
use crate::sim_host::{PresentedSnapshot, SceneSwap, view_ms};
use crate::sound::{Added, Cue, Cues};

/// Maximum simultaneous ballistic sparks in the pooled dynamic mesh.
const MAX_SPARKS: usize = 512;
/// Maximum simultaneous cut-seam plasma flash ribbons.
const MAX_FLASHES: usize = 16;
/// Cap on per-frame `ragdoll::World::ray_hit` bounce traces across active sparks.
const MAX_BOUNCE_RAYS: usize = 32;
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

#[derive(Clone, Copy)]
struct Spark {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    life: f32,
    floor_z: f32,
    electric: bool,
    width: f32,
}

#[derive(Clone, Copy)]
struct Flash {
    a: Vec3,
    b: Vec3,
    age: f32,
    life: f32,
    electric: bool,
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

/// Pooled ballistic sparks, cut-seam plasma flashes, and intermittent droid
/// stump sparkers, rendered in one batched additive HDR draw call.
#[derive(Resource, Default)]
pub struct SeverFx {
    sparks: Vec<Spark>,
    flashes: Vec<Flash>,
    pub droid_sparkers: Vec<DroidSparker>,
    /// Scene-wide cache of two-sided `OdysseyMaterial::sliced_body()` twins so
    /// multiple dismembered corpses of the same archetype share one material.
    pub sliced_mats: std::collections::HashMap<AssetId<OdysseyMaterial>, Handle<OdysseyMaterial>>,
    /// Single shared empty mesh handle reused when clearing rigid `+`-side bone meshes.
    pub empty_mesh: Option<Handle<Mesh>>,
    mesh_entity: Option<Entity>,
    mesh_handle: Option<Handle<Mesh>>,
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
        self.droid_sparkers.clear();
        self.sliced_mats.clear();
        self.empty_mesh = None;
        self.mesh_visible = false;
        self.ray_cursor = 0;
        self.last_real_s = None;
        self.last_thump_ms = f64::NEG_INFINITY;
    }

    /// Spawns a directional ballistic spark fountain + cut-seam plasma flash
    /// along `chord` (`[a, b]` in Game Z-up metres) moving with `swing_vel`.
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
        let count = if is_metal { 76 } else { 54 };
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

        // Instant blinding plasma flash ribbon stretched along the cut chord.
        if self.flashes.len() >= MAX_FLASHES {
            self.flashes.remove(0);
        }
        self.flashes.push(Flash {
            a: chord[0],
            b: chord[1],
            age: 0.0,
            life: if is_metal { 0.105 } else { 0.088 },
            electric: is_metal,
        });

        let mut rng = seed ^ 0x9E37_79B9_7F4A_7C15;
        let mut next_f = || -> f32 {
            rng = crate::view_rng::mix64(rng.wrapping_add(1));
            (rng >> 40) as f32 / ((1u32 << 24) as f32)
        };

        for i in 0..count {
            let along = next_f();
            let pos = chord[0].lerp(chord[1], along)
                + plane_normal * ((next_f() - 0.5) * 0.04)
                + Vec3::Z * ((next_f() - 0.5) * 0.03);
            let spread_in = (next_f() - 0.5) * 1.15;
            let spread_out = (next_f() - 0.5) * 0.65;
            let spray = (dir
                + side * spread_in
                + plane_normal * spread_out
                + Vec3::Z * (0.15 + next_f() * 0.35))
                .normalize_or_zero();
            let speed = 3.8 + next_f() * 7.8;
            let electric = is_metal && (i % 3 == 0);
            let spark = Spark {
                pos,
                vel: spray * speed,
                age: 0.0,
                life: 0.32 + next_f() * 0.56,
                floor_z,
                electric,
                width: 0.009 + next_f() * 0.008,
            };
            if self.sparks.len() >= MAX_SPARKS {
                let replace = (i + (next_f() * MAX_SPARKS as f32) as usize) % MAX_SPARKS;
                self.sparks[replace] = spark;
            } else {
                self.sparks.push(spark);
            }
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
                width: 0.007 + next_f() * 0.005,
            };
            if self.sparks.len() < MAX_SPARKS {
                self.sparks.push(spark);
            }
        }
    }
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

    // Fast zero-work exit when no sparks, flashes, or droid sparkers are active.
    if fx.sparks.is_empty() && fx.flashes.is_empty() && fx.droid_sparkers.is_empty() {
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

    fx.flashes.retain_mut(|fl| {
        fl.age += dt;
        fl.age < fl.life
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
        let prev = sp.pos;
        sp.vel.z -= GRAVITY * dt;
        sp.vel *= (1.0 - 0.65 * dt).max(0.2);
        let next = prev + sp.vel * dt;
        // Strictly cap ray attempts per frame (not just hits!) and only trace
        // sparks descending near surfaces so 512 airborne sparks stay <0.05 ms/frame.
        let near_surface = next.z < sp.floor_z + 0.40 || sp.vel.z < -2.0;
        let in_budget = ray_attempts < MAX_BOUNCE_RAYS
            && near_surface
            && (spark_len <= MAX_BOUNCE_RAYS
                || my_idx.wrapping_sub(cursor) % spark_len < MAX_BOUNCE_RAYS);
        if in_budget && let Some(world) = ragdoll_world {
            ray_attempts += 1;
            if let Some((hit, n)) = world.ray_hit(prev, next) {
                let vn = sp.vel.dot(n);
                if vn < 0.0 {
                    let vt = sp.vel - n * vn;
                    sp.vel = vt * 0.78 - n * (vn * 0.42);
                }
                sp.pos = hit + n * 0.008;
                return true;
            }
        }
        if next.z < sp.floor_z {
            sp.pos = Vec3::new(next.x, next.y, sp.floor_z + 0.008);
            if sp.vel.z < 0.0 {
                sp.vel.x *= 0.78;
                sp.vel.y *= 0.78;
                sp.vel.z = -sp.vel.z * 0.42;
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

    let cam_pos_bevy = camera
        .single()
        .map_or(Vec3::new(0.0, 2.0, 5.0), GlobalTransform::translation);
    let to_bevy = game_to_bevy();

    let quad_count = fx.sparks.len() + fx.flashes.len();
    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(quad_count * 4);
    let mut normals: Vec<[f32; 3]> = Vec::with_capacity(quad_count * 4);
    let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(quad_count * 4);
    let mut colors: Vec<[f32; 4]> = Vec::with_capacity(quad_count * 4);
    let mut indices: Vec<u32> = Vec::with_capacity(quad_count * 6);

    let mut push_ribbon =
        |a_bevy: Vec3, b_bevy: Vec3, half_w: f32, col_head: [f32; 4], col_tail: [f32; 4]| {
            let dir = b_bevy - a_bevy;
            let len = dir.length();
            if len < 1.0e-4 {
                return;
            }
            let mid = (a_bevy + b_bevy) * 0.5;
            let view_dir = (cam_pos_bevy - mid).normalize_or_zero();
            let right = dir.cross(view_dir).try_normalize().unwrap_or(Vec3::X) * half_w;
            let base = positions.len() as u32;
            positions.extend([
                (a_bevy - right).to_array(),
                (a_bevy + right).to_array(),
                (b_bevy + right).to_array(),
                (b_bevy - right).to_array(),
            ]);
            normals.extend([view_dir.to_array(); 4]);
            uvs.extend([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
            colors.extend([col_tail, col_tail, col_head, col_head]);
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        };

    // Velocity-stretched ballistic HDR sparks.
    for sp in &fx.sparks {
        let frac = (sp.age / sp.life).clamp(0.0, 1.0);
        let head = to_bevy * sp.pos;
        let vel_b = to_bevy * sp.vel;
        let speed = vel_b.length();
        let trail_len = (speed * 0.032).clamp(0.035, 0.30);
        let tail = head - vel_b.normalize_or_zero() * trail_len;
        let fade = (1.0 - frac) * (1.0 - frac);
        let (col_h, col_t) = if sp.electric {
            ([0.85, 0.96, 1.0, fade], [0.25, 0.65, 1.0, fade * 0.15])
        } else {
            let g = (0.94 - 0.62 * frac).max(0.12);
            let b = (0.68 - 0.65 * frac).max(0.02);
            ([1.0, g, b, fade], [1.0, g * 0.45, 0.02, fade * 0.12])
        };
        push_ribbon(tail, head, sp.width * (1.0 - 0.4 * frac), col_h, col_t);
    }

    // Instant blinding plasma flash ribbon stretched along the cut seam.
    for fl in &fx.flashes {
        let frac = (fl.age / fl.life).clamp(0.0, 1.0);
        let a = to_bevy * fl.a;
        let b = to_bevy * fl.b;
        let dir = (b - a).normalize_or_zero();
        let ext = 0.08 + 0.20 * frac;
        let fade = (1.0 - frac) * (1.0 - frac);
        let col = if fl.electric {
            [0.85, 0.95, 1.0, fade]
        } else {
            [1.0, 0.78 - 0.35 * frac, 0.38 - 0.30 * frac, fade]
        };
        let half_w = 0.038 * (1.0 - 0.55 * frac) + 0.012;
        push_ribbon(a - dir * ext, b + dir * ext, half_w, col, col);
    }

    // Lazily create the single batched additive HDR_GLOW OdysseyMaterial mesh entity.
    let handle = match &fx.mesh_handle {
        Some(h) => h.clone(),
        None => {
            let mut mesh = Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            );
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions.clone());
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals.clone());
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs.clone());
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors.clone());
            mesh.insert_indices(Indices::U32(indices.clone()));
            let mesh_h = meshes.add(mesh);
            // Additive, unlit, depth-tested 3D HDR glow (> 1.5 triggers HDR_GLOW linear bloom!).
            let mat = OdysseyMaterial::new(
                Vec4::ONE,
                None,
                None,
                None,
                Surface::Lighten,
                &crate::material::Lighting {
                    self_illum: [0.0; 3],
                    ambient: [1.0; 3],
                    diffuse: [1.0; 3],
                    alpha: 1.0,
                    is_static: false,
                    is_room: false,
                    room_flat: false,
                    fogged: false,
                },
                &crate::material::AreaLight::ambient([1.0; 3]),
            )
            .glowing(2.4)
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

    if let Some(mut mesh) = meshes.get_mut(&handle) {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            VertexAttributeValues::Float32x3(positions),
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_NORMAL,
            VertexAttributeValues::Float32x3(normals),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, VertexAttributeValues::Float32x2(uvs));
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_COLOR,
            VertexAttributeValues::Float32x4(colors),
        );
        mesh.insert_indices(Indices::U32(indices));
    }
    if !fx.mesh_visible
        && let Some(e) = fx.mesh_entity
        && let Ok(mut v) = vis.get_mut(e)
    {
        *v = Visibility::Inherited;
        fx.mesh_visible = true;
    }
}
