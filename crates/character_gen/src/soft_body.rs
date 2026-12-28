//! Real-time analytical 4-oscillator soft-body physics solver for MHR v1.2.2 characters
//! (independent left/right breast & left/right glute regions), plus compact `.kjkphys`
//! (`KJKP0001`) sparse vertex weight bank loader.
//!
//! Design properties:
//! - **4 independent 3-DOF damped harmonic oscillators** (`BreastL`, `BreastR`, `GluteL`, `GluteR`)
//!   driven by bone-attachment world accelerations (`torsoupr_g` / `pelvis_g`) transformed into
//!   KOTOR mesh-local space (`-X` left, `+Y` forward, `+Z` up).
//! - **Exact closed-form analytical integration** — unconditionally stable at any frame rate
//!   (`15 fps`..`240 fps`) with zero numerical blow-up.
//! - **Neutral-gravity subtraction** — standing upright at rest yields exact `0.000 mm` sag
//!   (never double-sagging pre-sculpted natural breasts), while torso tilt/lean shifts gravity naturally.
//! - **Root-pivot pendulum rotation + translation + asymmetric ellipsoidal clamp** — prevents
//!   inward ribcage penetration and tight-garment poke-through.
//! - **Armor/Compressed hard-disable + velocity clear** and **teleport / clip-cut velocity reset**.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Binary magic header for compact soft-body weight sidecars (`{prefix}.kjkphys`).
pub const PHYS_MAGIC: &[u8; 8] = b"KJKP0001";

/// Soft-body clothing / armor support mode controlling amplitude, stiffness, and hard-disable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoftBodyChestFit {
    /// Bare / unsupported natural motion (`1.0x` amplitude, lower natural frequency).
    #[default]
    Natural,
    /// Athletic sports bra / snug support (`~0.28x` amplitude, higher frequency & damping).
    Supported,
    /// Rigid armor / binder — **hard disabled (`0.0x` amplitude + immediate velocity clear)**.
    Compressed,
}

impl SoftBodyChestFit {
    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "supported" | "bra" => Self::Supported,
            "compressed" | "armor" | "armored" => Self::Compressed,
            _ => Self::Natural,
        }
    }
}

/// User-facing soft-body physics preferences (persisted in `.char.toml` and Studio recipes).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SoftBodySettings {
    /// Master enable toggle (`false` zeros displacement and clears all velocities).
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Master intensity multiplier (`0.0` = Off, `0.55` = Subtle, `1.0` = Natural, `1.35` = Expressive, max `1.5`).
    #[serde(default = "default_one")]
    pub intensity: f32,
    /// Per-region breast physics multiplier (`0.0..=1.5`).
    #[serde(default = "default_one")]
    pub breast_scale: f32,
    /// Per-region glute physics multiplier (`0.0..=1.5`).
    #[serde(default = "default_one")]
    pub glute_scale: f32,
}

fn default_true() -> bool {
    true
}

fn default_one() -> f32 {
    1.0
}

impl Default for SoftBodySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            intensity: 1.0,
            breast_scale: 1.0,
            glute_scale: 1.0,
        }
    }
}

impl SoftBodySettings {
    pub const PRESETS: &'static [(&'static str, &'static str, f32)] = &[
        ("off", "Off", 0.0),
        ("subtle", "Subtle", 0.55),
        ("natural", "Natural", 1.0),
        ("expressive", "Expressive", 1.35),
    ];

    pub fn preset(name: &str) -> Option<Self> {
        let lower = name.trim().to_ascii_lowercase();
        let &(_, _, val) = Self::PRESETS.iter().find(|&&(id, _, _)| id == lower)?;
        Some(Self {
            enabled: val > 0.0,
            intensity: val,
            breast_scale: 1.0,
            glute_scale: 1.0,
        })
    }

    pub fn clamped(self) -> Self {
        Self {
            enabled: self.enabled,
            intensity: self.intensity.clamp(0.0, 1.5),
            breast_scale: self.breast_scale.clamp(0.0, 1.5),
            glute_scale: self.glute_scale.clamp(0.0, 1.5),
        }
    }
}

/// Sparse per-mesh soft-body weights loaded from `{prefix}.kjkphys`.
#[derive(Debug, Clone)]
pub struct SoftBodyMeshWeights {
    pub is_head: bool,
    pub node_name: String,
    pub vert_count: u32,
    /// Active vertex indices in the packed mesh.
    pub indices: Vec<u32>,
    /// Normalized `[breast_l, breast_r, glute_l, glute_r]` weights in `0..=255`.
    pub weights: Vec<[u8; 4]>,
}

/// Complete character soft-body weight bank (`KJKP0001`).
#[derive(Debug, Clone)]
pub struct SoftBodyWeightBank {
    pub prefix: String,
    pub meshes: Vec<SoftBodyMeshWeights>,
}

impl SoftBodyWeightBank {
    /// Parses a binary `KJKP0001` `.kjkphys` file.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let mut cur = 0usize;
        let take = |cur: &mut usize, n: usize| -> Result<&[u8], String> {
            if *cur + n > bytes.len() {
                return Err(format!(
                    "truncated .kjkphys at byte {} (need {n}, len {})",
                    *cur,
                    bytes.len()
                ));
            }
            let s = &bytes[*cur..*cur + n];
            *cur += n;
            Ok(s)
        };
        let read_u8 = |cur: &mut usize| -> Result<u8, String> { Ok(take(cur, 1)?[0]) };
        let read_u16 = |cur: &mut usize| -> Result<u16, String> {
            let b = take(cur, 2)?;
            Ok(u16::from_le_bytes([b[0], b[1]]))
        };
        let read_u32 = |cur: &mut usize| -> Result<u32, String> {
            let b = take(cur, 4)?;
            Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let read_str = |cur: &mut usize| -> Result<String, String> {
            let len = read_u16(cur)? as usize;
            let b = take(cur, len)?;
            std::str::from_utf8(b)
                .map(str::to_string)
                .map_err(|e| format!("invalid utf8 in .kjkphys: {e}"))
        };

        let magic = take(&mut cur, 8)?;
        if magic != PHYS_MAGIC {
            return Err(format!("bad .kjkphys magic: {magic:?}"));
        }
        let prefix = read_str(&mut cur)?;
        let mesh_count = read_u16(&mut cur)? as usize;
        let mut meshes = Vec::with_capacity(mesh_count);
        for _ in 0..mesh_count {
            let is_head = read_u8(&mut cur)? != 0;
            let node_name = read_str(&mut cur)?;
            let vert_count = read_u32(&mut cur)?;
            let active_count = read_u32(&mut cur)? as usize;
            let mut indices = Vec::with_capacity(active_count);
            for _ in 0..active_count {
                indices.push(read_u32(&mut cur)?);
            }
            let raw_w = take(&mut cur, active_count * 4)?;
            let mut weights = Vec::with_capacity(active_count);
            for chunk in raw_w.chunks_exact(4) {
                weights.push([chunk[0], chunk[1], chunk[2], chunk[3]]);
            }
            meshes.push(SoftBodyMeshWeights {
                is_head,
                node_name,
                vert_count,
                indices,
                weights,
            });
        }
        Ok(Self { prefix, meshes })
    }
}

/// Physical parameters driving the 4 soft-body oscillators for the current frame.
#[derive(Debug, Clone, Copy)]
pub struct SoftBodyBodyParams {
    pub is_female: bool,
    pub cupsize: f32,
    pub firmness: f32,
    pub glute_volume: f32,
    pub chest_fit: SoftBodyChestFit,
    /// When `true`, lower body is encased in rigid armor (disables glute motion + clears velocity).
    pub lower_armored: bool,
    pub settings: SoftBodySettings,
}

impl Default for SoftBodyBodyParams {
    fn default() -> Self {
        Self {
            is_female: true,
            cupsize: 0.50,
            firmness: 0.65,
            glute_volume: 0.0,
            chest_fit: SoftBodyChestFit::Natural,
            lower_armored: false,
            settings: SoftBodySettings::default(),
        }
    }
}

/// Per-region bone kinematic sample in world space, supplied each frame after animation propagation.
#[derive(Debug, Clone, Copy)]
pub struct RegionBoneSample {
    /// Attachment point position in Bevy world space (metres).
    pub attach_world: [f32; 3],
    /// Orthogonal 3x3 rotation matrix rows mapping **Bevy world vector -> KOTOR mesh-local vector**
    /// (where KOTOR mesh-local is `-X` left, `+Y` forward, `+Z` up).
    pub world_to_local_rows: [[f32; 3]; 3],
}

/// Internal state for one 3-DOF damped harmonic oscillator region.
#[derive(Debug, Clone, Default)]
struct RegionOscillator {
    disp: [f32; 3],
    vel: [f32; 3],
    prev_pos_world: Option<[f32; 3]>,
    prev_vel_world: Option<[f32; 3]>,
    neutral_gravity_local: Option<[f32; 3]>,
}

impl RegionOscillator {
    fn hard_reset(&mut self) {
        self.disp = [0.0; 3];
        self.vel = [0.0; 3];
        self.prev_pos_world = None;
        self.prev_vel_world = None;
        self.neutral_gravity_local = None;
    }

    fn clear_motion_keep_tracking(&mut self) {
        self.disp = [0.0; 3];
        self.vel = [0.0; 3];
    }
}

/// Root attachment pivots in KOTOR mesh-local metres (`-X` left, `+Y` forward, `+Z` up)
/// for pendulum rotation of `[BreastL, BreastR, GluteL, GluteR]`.
pub const REGION_PIVOTS_KOTOR: [[f32; 3]; 4] = [
    [-0.068, 0.088, 1.268], // BreastL (chest-wall attachment, matched to canonical Stage A MHR female bust)
    [0.068, 0.088, 1.268], // BreastR (chest-wall attachment, matched to canonical Stage A MHR female bust)
    [-0.068, -0.072, 0.910], // GluteL (pelvic attachment)
    [0.068, -0.072, 0.910], // GluteR (pelvic attachment)
];

/// Asymmetric ellipsoidal displacement limits `[rx, ry_pos, ry_neg, rz]` in metres.
#[derive(Debug, Clone, Copy)]
struct RegionLimits {
    rx: f32,
    ry_pos: f32,
    ry_neg: f32,
    rz: f32,
}

#[derive(Debug, Clone, Copy)]
struct RegionSpringSpec {
    active: bool,
    omega: f32,
    zeta: f32,
    accel_gain: f32,
    gravity_gain: f32,
    limits: RegionLimits,
}

/// Complete 4-region real-time soft-body physics solver (`BreastL`, `BreastR`, `GluteL`, `GluteR`).
#[derive(Debug, Clone, Default)]
pub struct SoftBodySolver {
    regions: [RegionOscillator; 4],
}

impl SoftBodySolver {
    pub fn new() -> Self {
        Self::default()
    }

    /// Immediately zeros displacements & velocities and re-seeds bone tracking on next frame
    /// (called on teleport, clip cut, appearance switch, or manual reset).
    pub fn reset(&mut self) {
        for r in &mut self.regions {
            r.hard_reset();
        }
    }

    /// Sets the gravity in mesh-local space under which nothing sags. Without it, every region
    /// takes the gravity of its first frame, so a character that appears in a crouch would
    /// hang differently from one that crouched down.
    pub fn set_neutral_gravity(&mut self, gravity_local: [f32; 3]) {
        for r in &mut self.regions {
            r.neutral_gravity_local = Some(gravity_local);
        }
    }

    /// Injects an instant KOTOR mesh-local velocity impulse (`dv_local`, m/s) into active regions
    /// (e.g., landing from a hop or quick torso turn). Inactive / Compressed / Armored regions
    /// remain strictly locked at `0.000 mm` with cleared velocity.
    pub fn apply_impulse(&mut self, dv_local: [f32; 3], params: &SoftBodyBodyParams) {
        let settings = params.settings.clamped();
        for r_idx in 0..4 {
            let spec = region_spring_spec(r_idx, params, &settings);
            let osc = &mut self.regions[r_idx];
            if !spec.active {
                osc.clear_motion_keep_tracking();
                continue;
            }
            let gain = spec.accel_gain.clamp(0.0, 1.5);
            for axis in 0..3 {
                osc.vel[axis] = (osc.vel[axis] + dv_local[axis] * gain).clamp(-2.5, 2.5);
            }
        }
    }

    /// Current mesh-local KOTOR displacements `[BreastL, BreastR, GluteL, GluteR]` in metres.
    pub fn displacements(&self) -> [[f32; 3]; 4] {
        [
            self.regions[0].disp,
            self.regions[1].disp,
            self.regions[2].disp,
            self.regions[3].disp,
        ]
    }

    /// Current displacement magnitudes in millimetres for telemetry / verification.
    pub fn displacements_mm(&self) -> [f32; 4] {
        let mut out = [0.0f32; 4];
        for i in 0..4 {
            let d = self.regions[i].disp;
            out[i] = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() * 1000.0;
        }
        out
    }

    /// Returns `true` if any region currently has visible non-zero displacement (`> 0.02 mm`).
    pub fn is_non_zero(&self) -> bool {
        self.regions.iter().any(|r| {
            let d = r.disp;
            d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > (2e-5f32 * 2e-5f32)
        })
    }

    /// Advances all 4 independent analytical damped-spring oscillators by `dt` seconds.
    /// `gravity_world` is the world-space gravity vector (in Bevy Y-up: `[0.0, -9.81, 0.0]`).
    pub fn step(
        &mut self,
        dt: f32,
        samples: &[RegionBoneSample; 4],
        gravity_world: [f32; 3],
        params: &SoftBodyBodyParams,
    ) {
        const TELEPORT_JUMP_M: f32 = 0.35;
        const MAX_PAUSE_DT_S: f32 = 0.60;
        const MAX_STEP_DT_S: f32 = 0.045;
        const MAX_ACCEL_MPS2: f32 = 38.0;

        let settings = params.settings.clamped();
        if !dt.is_finite() || dt <= 1e-5 {
            return;
        }
        if dt > MAX_PAUSE_DT_S {
            self.reset();
            return;
        }
        let dt_step = dt.min(MAX_STEP_DT_S);

        for r_idx in 0..4 {
            let spec = region_spring_spec(r_idx, params, &settings);
            let osc = &mut self.regions[r_idx];
            let samp = samples[r_idx];

            // Hard disable + immediate velocity clear under Compressed/armor or zero scale!
            if !spec.active {
                osc.clear_motion_keep_tracking();
                osc.prev_pos_world = Some(samp.attach_world);
                osc.prev_vel_world = None;
                continue;
            }

            // World-space gravity rotated into KOTOR mesh-local space
            let g_local = mat3_mul_vec(samp.world_to_local_rows, gravity_world);
            let neutral_g = *osc.neutral_gravity_local.get_or_insert(g_local);

            // Detect teleport / clip-cut discontinuity before computing velocity/acceleration!
            let acc_w = if let Some(prev_p) = osc.prev_pos_world {
                let dp = sub3(samp.attach_world, prev_p);
                let jump_dist = len3(dp);
                if !jump_dist.is_finite() || jump_dist > TELEPORT_JUMP_M {
                    osc.hard_reset();
                    osc.prev_pos_world = Some(samp.attach_world);
                    osc.neutral_gravity_local = Some(g_local);
                    continue;
                }
                let vel_w = scale3(dp, 1.0 / dt_step);
                let raw_acc = match osc.prev_vel_world {
                    Some(prev_v) => {
                        clamp_len3(scale3(sub3(vel_w, prev_v), 1.0 / dt_step), MAX_ACCEL_MPS2)
                    }
                    None => [0.0; 3],
                };
                osc.prev_pos_world = Some(samp.attach_world);
                osc.prev_vel_world = Some(vel_w);
                raw_acc
            } else {
                osc.prev_pos_world = Some(samp.attach_world);
                osc.prev_vel_world = None;
                [0.0; 3]
            };

            // Inertial acceleration in mesh-local space (opposite bone acceleration)
            // + neutral-subtracted gravity shift (0.000 mm when upright at rest!)
            let acc_local = mat3_mul_vec(samp.world_to_local_rows, acc_w);
            let g_delta = sub3(g_local, neutral_g);
            let inv_w2 = 1.0 / (spec.omega * spec.omega).max(1.0);
            let mut x_eq = [
                (-acc_local[0] * spec.accel_gain + g_delta[0] * spec.gravity_gain) * inv_w2,
                (-acc_local[1] * spec.accel_gain + g_delta[1] * spec.gravity_gain) * inv_w2,
                (-acc_local[2] * spec.accel_gain + g_delta[2] * spec.gravity_gain) * inv_w2,
            ];
            x_eq = clamp_ellipsoid(x_eq, spec.limits);

            // Exact closed-form analytical damped harmonic oscillator integration per axis!
            for axis in 0..3 {
                let (nx, nv) = integrate_dho_exact(
                    osc.disp[axis],
                    osc.vel[axis],
                    x_eq[axis],
                    spec.omega,
                    spec.zeta,
                    dt_step,
                );
                osc.disp[axis] = nx;
                osc.vel[axis] = nv;
            }

            // Asymmetric ellipsoidal clamp (prevents inward ribcage or tight-garment penetration!)
            let clamped = clamp_ellipsoid(osc.disp, spec.limits);
            for axis in 0..3 {
                if (clamped[axis] - osc.disp[axis]).abs() > 1e-6 {
                    // Kill outward/penetrating velocity component cleanly on clamp hit
                    if osc.vel[axis] * (osc.disp[axis] - clamped[axis]) > 0.0 {
                        osc.vel[axis] *= 0.2;
                    }
                    osc.disp[axis] = clamped[axis];
                }
            }
        }
    }

    /// Deforms `morphed_pos` into `out_pos` using the 4 oscillator displacements + root-pivot
    /// pendulum rotation. `out_pos` must have the same length as `morphed_pos`.
    pub fn apply_to_mesh(
        &self,
        morphed_pos: &[[f32; 3]],
        out_pos: &mut [[f32; 3]],
        mesh_weights: &SoftBodyMeshWeights,
    ) {
        out_pos.copy_from_slice(morphed_pos);
        if !self.is_non_zero() || mesh_weights.indices.is_empty() {
            return;
        }
        let n = morphed_pos.len();
        let disps = self.displacements();
        let (pitch, yaw) = self.turns();

        for (k, &vi_u32) in mesh_weights.indices.iter().enumerate() {
            let vi = vi_u32 as usize;
            if vi >= n {
                continue;
            }
            let w_u8 = mesh_weights.weights[k];
            let p = morphed_pos[vi];
            let mut dx = 0.0f32;
            let mut dy = 0.0f32;
            let mut dz = 0.0f32;
            for r in 0..4 {
                let wr = f32::from(w_u8[r]) * INV_255;
                if wr <= 0.0 {
                    continue;
                }
                let piv = REGION_PIVOTS_KOTOR[r];
                let rx = p[0] - piv[0];
                let ry = p[1] - piv[1];
                let rz = p[2] - piv[2];
                // Small-angle orthogonal rotation around chest/pelvis root pivot (volume-preserving arc!)
                let rot_x = yaw[r] * ry;
                let rot_y = -yaw[r] * rx - pitch[r] * rz;
                let rot_z = pitch[r] * ry;
                dx += wr * (disps[r][0] + rot_x);
                dy += wr * (disps[r][1] + rot_y);
                dz += wr * (disps[r][2] + rot_z);
            }
            out_pos[vi] = [p[0] + dx, p[1] + dy, p[2] + dz];
        }
    }

    /// The movement of a region as one matrix in the space of the meshes, for a bone that
    /// moves its points (`crate::swing`). A point with the weight 1 goes where `apply_to_mesh`
    /// puts it.
    pub fn bone(&self, region: usize) -> glam::Affine3A {
        let (pitch, yaw) = self.turns();
        let pivot = glam::Vec3::from_array(REGION_PIVOTS_KOTOR[region]);
        let shift = glam::Vec3::from_array(self.displacements()[region]);
        let turn = glam::Quat::from_scaled_axis(glam::Vec3::new(pitch[region], 0.0, -yaw[region]));
        glam::Affine3A::from_translation(pivot + shift)
            * glam::Affine3A::from_quat(turn)
            * glam::Affine3A::from_translation(-pivot)
    }

    /// Per-region pendulum pitch/yaw angles (radians) around root chest/pelvis pivots.
    /// Lever arms: ~0.065 m breast root-to-apex, ~0.075 m glute root-to-apex.
    fn turns(&self) -> ([f32; 4], [f32; 4]) {
        let disps = self.displacements();
        let levers = [0.065f32, 0.065, 0.075, 0.075];
        let rot_gains = [0.55f32, 0.55, 0.30, 0.30];
        let mut pitch = [0.0f32; 4];
        let mut yaw = [0.0f32; 4];
        for r in 0..4 {
            // Breasts project along +Y (forward); glutes project along -Y (backward).
            let sign_y = if r < 2 { 1.0f32 } else { -1.0f32 };
            pitch[r] = (sign_y * disps[r][2] / levers[r] * rot_gains[r]).clamp(-0.22, 0.22);
            yaw[r] = (sign_y * disps[r][0] / levers[r] * rot_gains[r]).clamp(-0.18, 0.18);
        }
        (pitch, yaw)
    }

    /// Turns the normals of a mesh along with the points that `apply_to_mesh` moves. `slopes`
    /// has the slope of the four weights at each active point (`slopes_of`).
    pub fn turn_normals(
        &self,
        morphed_pos: &[[f32; 3]],
        morphed_nrm: &[[f32; 3]],
        out_nrm: &mut [[f32; 3]],
        mesh_weights: &SoftBodyMeshWeights,
        slopes: &[[[f32; 3]; 4]],
    ) {
        out_nrm.copy_from_slice(morphed_nrm);
        if !self.is_non_zero() {
            return;
        }
        let disps = self.displacements();
        let (pitch, yaw) = self.turns();
        let active = mesh_weights.indices.iter().zip(&mesh_weights.weights);
        for ((&vi, w_u8), slope) in active.zip(slopes) {
            let vi = vi as usize;
            let (Some(p), Some(n)) = (morphed_pos.get(vi), morphed_nrm.get(vi)) else {
                continue;
            };
            // A point moves by the sum of w * u(p). The normal turns with the transposed
            // gradient of that move.
            let mut out = *n;
            for r in 0..4 {
                let wr = f32::from(w_u8[r]) * INV_255;
                let [rx, ry, rz] = sub3(*p, REGION_PIVOTS_KOTOR[r]);
                let u = [
                    disps[r][0] + yaw[r] * ry,
                    disps[r][1] - yaw[r] * rx - pitch[r] * rz,
                    disps[r][2] + pitch[r] * ry,
                ];
                let along = u[0] * n[0] + u[1] * n[1] + u[2] * n[2];
                let turned = [
                    -yaw[r] * n[1],
                    yaw[r] * n[0] + pitch[r] * n[2],
                    -pitch[r] * n[1],
                ];
                for axis in 0..3 {
                    out[axis] -= along * slope[r][axis] + wr * turned[axis];
                }
            }
            let len = len3(out);
            if len > 1e-6 {
                out_nrm[vi] = scale3(out, 1.0 / len);
            }
        }
    }
}

const INV_255: f32 = 1.0 / 255.0;

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// One mesh for `slopes_of`: its points, its triangles and its weights.
pub type SlopeMesh<'a> = (&'a [[f32; 3]], &'a [u32], &'a SoftBodyMeshWeights);

/// For each mesh and each of its active points, how fast each of the four weights grows along
/// the surface, per metre. Points of all given meshes that lie at the same place count as one,
/// so a seam between two pieces of the same skin gets one normal.
pub fn slopes_of(meshes: &[SlopeMesh]) -> Vec<Vec<[[f32; 3]; 4]>> {
    let key = |p: &[f32; 3]| p.map(|x| (x * 10_000.0).round() as i32);
    let mut sums: HashMap<[i32; 3], ([[f32; 3]; 4], f32)> = HashMap::new();
    for (points, triangles, weights) in meshes {
        let mut full = vec![[0.0f32; 4]; points.len()];
        for (&vi, w) in weights.indices.iter().zip(&weights.weights) {
            if let Some(slot) = full.get_mut(vi as usize) {
                *slot = w.map(|x| f32::from(x) * INV_255);
            }
        }
        for t in triangles.as_chunks::<3>().0 {
            let t = t.map(|i| i as usize);
            if t.iter().any(|&i| i >= points.len()) || t.iter().all(|&i| full[i] == [0.0; 4]) {
                continue;
            }
            let [a, b, c] = t.map(|i| points[i]);
            let normal = cross3(sub3(b, a), sub3(c, a));
            let double_area = len3(normal);
            if double_area < 1e-12 {
                continue;
            }
            // The slope of a value over a triangle, times twice its area.
            let unit = scale3(normal, 1.0 / double_area);
            let edges = [sub3(c, b), sub3(a, c), sub3(b, a)].map(|e| cross3(unit, e));
            for p in [a, b, c] {
                let (slope, area) = sums.entry(key(&p)).or_default();
                *area += double_area;
                for (corner, edge) in t.iter().zip(&edges) {
                    for r in 0..4 {
                        for axis in 0..3 {
                            slope[r][axis] += full[*corner][r] * edge[axis];
                        }
                    }
                }
            }
        }
    }
    (meshes.iter())
        .map(|(points, _, weights)| {
            (weights.indices.iter())
                .map(|&vi| {
                    let found = points.get(vi as usize).and_then(|p| sums.get(&key(p)));
                    found.map_or([[0.0; 3]; 4], |(slope, area)| {
                        slope.map(|s| scale3(s, 1.0 / area.max(1e-12)))
                    })
                })
                .collect()
        })
        .collect()
}

fn region_spring_spec(
    region_idx: usize,
    params: &SoftBodyBodyParams,
    settings: &SoftBodySettings,
) -> RegionSpringSpec {
    let disabled = RegionSpringSpec {
        active: false,
        omega: 25.0,
        zeta: 0.6,
        accel_gain: 0.0,
        gravity_gain: 0.0,
        limits: RegionLimits {
            rx: 0.0,
            ry_pos: 0.0,
            ry_neg: 0.0,
            rz: 0.0,
        },
    };
    if !settings.enabled || settings.intensity <= 1e-4 {
        return disabled;
    }

    let is_breast = region_idx < 2;
    if is_breast {
        if !params.is_female {
            return disabled;
        }
        let fit_scale = match params.chest_fit {
            SoftBodyChestFit::Natural => 1.0,
            SoftBodyChestFit::Supported => 0.28,
            SoftBodyChestFit::Compressed => return disabled,
        };
        let user_scale = settings.intensity * settings.breast_scale * fit_scale;
        if user_scale <= 1e-4 {
            return disabled;
        }
        let cup = params.cupsize.clamp(0.0, 1.0);
        let firm = params.firmness.clamp(0.0, 1.0);
        // Larger cup = slightly heavier/slower natural bounce; higher firmness = stiffer/faster settle.
        let base_hz = match params.chest_fit {
            SoftBodyChestFit::Natural => 4.2 - 1.05 * cup + 0.95 * firm,
            SoftBodyChestFit::Supported => 6.6 - 0.65 * cup + 0.70 * firm,
            SoftBodyChestFit::Compressed => 8.0,
        };
        let zeta = match params.chest_fit {
            SoftBodyChestFit::Natural => (0.36 + 0.16 * firm - 0.05 * cup).clamp(0.28, 0.65),
            SoftBodyChestFit::Supported => (0.60 + 0.10 * firm).clamp(0.55, 0.80),
            SoftBodyChestFit::Compressed => 0.90,
        };
        let cup_amp = 0.62 + 0.76 * cup;
        let lim_scale =
            (fit_scale * cup_amp * settings.intensity.min(1.35) * settings.breast_scale.min(1.35))
                .clamp(0.0, 1.8);
        RegionSpringSpec {
            active: true,
            omega: std::f32::consts::TAU * base_hz.clamp(2.4, 9.0),
            zeta,
            accel_gain: 1.05 * user_scale * cup_amp,
            gravity_gain: 0.65 * user_scale * cup_amp,
            limits: RegionLimits {
                rx: 0.0095 * lim_scale,
                ry_pos: 0.0110 * lim_scale,
                // Tight inward ribcage wall guard (`<= 3.8 mm` Natural, `<= 1.1 mm` Supported)!
                ry_neg: 0.0038 * lim_scale,
                rz: 0.0145 * lim_scale,
            },
        }
    } else {
        // Glutes (`GluteL`, `GluteR`) — firmer muscular response, hard-disabled when armored!
        if params.lower_armored || params.chest_fit == SoftBodyChestFit::Compressed {
            return disabled;
        }
        let user_scale = settings.intensity * settings.glute_scale;
        if user_scale <= 1e-4 {
            return disabled;
        }
        let gvol = (1.0 + 0.30 * params.glute_volume.clamp(-1.0, 1.0)).clamp(0.70, 1.35);
        let base_hz = 5.2 - 0.45 * (gvol - 1.0);
        let lim_scale = (user_scale * gvol).clamp(0.0, 1.5);
        RegionSpringSpec {
            active: true,
            omega: std::f32::consts::TAU * base_hz.clamp(3.8, 7.0),
            zeta: 0.56,
            accel_gain: 0.58 * user_scale * gvol,
            gravity_gain: 0.22 * user_scale * gvol,
            limits: RegionLimits {
                rx: 0.0055 * lim_scale,
                // Tight inward pelvis guard (+Y is forward into pelvis on rear glutes)
                ry_pos: 0.0028 * lim_scale,
                ry_neg: 0.0060 * lim_scale,
                rz: 0.0078 * lim_scale,
            },
        }
    }
}

/// Exact analytical closed-form step for 1D damped harmonic oscillator:
/// `x'' + 2 * zeta * omega * x' + omega^2 * (x - x_eq) = 0`.
fn integrate_dho_exact(x: f32, v: f32, x_eq: f32, omega: f32, zeta: f32, dt: f32) -> (f32, f32) {
    let u0 = x - x_eq;
    if zeta < 0.999 {
        let wd = omega * (1.0 - zeta * zeta).sqrt();
        let decay = (-zeta * omega * dt).exp();
        let (s, c) = (wd * dt).sin_cos();
        let a = u0;
        let b = (v + zeta * omega * u0) / wd;
        let u1 = decay * (a * c + b * s);
        let v1 = decay * ((wd * b - zeta * omega * a) * c - (wd * a + zeta * omega * b) * s);
        (x_eq + u1, v1)
    } else {
        // Critically / over-damped exact decay
        let decay = (-omega * dt).exp();
        let b = v + omega * u0;
        let u1 = decay * (u0 + b * dt);
        let v1 = decay * (v - omega * b * dt);
        (x_eq + u1, v1)
    }
}

fn clamp_ellipsoid(v: [f32; 3], lim: RegionLimits) -> [f32; 3] {
    let rx = lim.rx.max(1e-6);
    let ry = if v[1] >= 0.0 {
        lim.ry_pos.max(1e-6)
    } else {
        lim.ry_neg.max(1e-6)
    };
    let rz = lim.rz.max(1e-6);
    let q = (v[0] / rx).powi(2) + (v[1] / ry).powi(2) + (v[2] / rz).powi(2);
    if q <= 1.0 {
        v
    } else {
        let inv = q.sqrt().recip();
        [v[0] * inv, v[1] * inv, v[2] * inv]
    }
}

fn mat3_mul_vec(rows: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [
        rows[0][0] * v[0] + rows[0][1] * v[1] + rows[0][2] * v[2],
        rows[1][0] * v[0] + rows[1][1] * v[1] + rows[1][2] * v[2],
        rows[2][0] * v[0] + rows[2][1] * v[1] + rows[2][2] * v[2],
    ]
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale3(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn len3(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

fn clamp_len3(a: [f32; 3], max_len: f32) -> [f32; 3] {
    let l = len3(a);
    if l > max_len && l > 1e-6 {
        scale3(a, max_len / l)
    } else {
        a
    }
}
