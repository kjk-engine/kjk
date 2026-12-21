//! Deterministic Jedi Academy animation table builder (`AnimTable`).
//!
//! Computes each animation's timing and first-frame sole positions (`AnimInfo::feet`)
//! using pure scalar IEEE-754 arithmetic (`+`, `-`, `*`, `/`, `sqrt`). This avoids
//! `glam` SIMD paths whose operation order and FMA usage differ between x86_64 (SSE2)
//! and aarch64 (NEON).
//!
//! The scalar evaluation order matches `glam`'s SSE2 code path so Windows and Linux
//! x86_64 builds keep their existing `AnimTable::digest` values while Apple Silicon
//! and other ARM64 builds compute the exact same bits.

use fmt_ja::animation_cfg::{AnimationConfig, Sequence as CfgSequence};
use fmt_ja::ghoul2::{Gla, unpack_bone};
use sim::motion::{AnimInfo, AnimTable};
use sim::skeleton::Sequence;

const UNIT: f32 = collision::UNIT;
const IDENTITY_QUAT: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const ZERO_VEC: [f32; 3] = [0.0, 0.0, 0.0];

/// Builds an `AnimTable` from a Jedi Academy `_humanoid` skeleton and its
/// `animation.cfg`.
///
/// The sole positions come from the `ltalus` and `rtalus` bones on each
/// sequence's starting frame, evaluated with deterministic scalar math.
pub fn table_of(gla: &Gla, cfg: &AnimationConfig) -> AnimTable {
    let feet = [
        gla.bones
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case("ltalus")),
        gla.bones
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case("rtalus")),
    ];
    let root = gla
        .bones
        .iter()
        .position(|b| b.name.eq_ignore_ascii_case("model_root"));
    AnimTable::from_lookup(|name| {
        let sequence = cfg
            .sequences
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))?;
        let timed = sim_sequence(sequence);
        let feet = match (feet, root) {
            ([Some(left), Some(right)], Some(root)) => {
                let start_frame = sequence_start_frame(sequence, gla.frame_count);
                let sole = |bone| {
                    let p = bone_point_at_start(gla, root, bone, start_frame);
                    let scaled = [p[0] / UNIT, p[1] / UNIT, p[2] / UNIT];
                    // Jedi Academy's model space faces -Y with its left at +X.
                    [-scaled[1], scaled[0]]
                };
                Some([sole(left), sole(right)])
            }
            _ => None,
        };
        Some(AnimInfo {
            first_frame: timed.first_frame,
            frames: timed.frames,
            frame_lerp: timed.frame_lerp,
            feet,
            looping: timed.looping,
        })
    })
}

/// Converts an `animation.cfg` sequence into its simulation timing.
///
/// A frame rate of 0 is read as 1. Positive rates round `1000 / fps` upward and
/// negative rates round downward. A sequence loops when its `loop_frame` is not `-1`.
pub fn sim_sequence(sequence: &CfgSequence) -> Sequence {
    let fps = match sequence.frames_per_second {
        0 => 1.0,
        fps => fps as f32,
    };
    let frame_lerp = if fps < 0.0 {
        (1000.0 / fps).floor()
    } else {
        (1000.0 / fps).ceil()
    } as i32;
    Sequence {
        first_frame: sequence.first_frame,
        frames: sequence.frame_count,
        frame_lerp,
        looping: sequence.loop_frame != -1,
    }
}

/// The GLA frame shown at time `0.0` when `sequence` is set on `model_root` with
/// no blend, matching `asset_ja::g2::Player::set` and `BoneAnim::timing(0.0)`.
/// Returns `None` when the sequence falls outside `gla_frames`, in which case
/// the skeleton stays at the identity pose.
fn sequence_start_frame(sequence: &CfgSequence, gla_frames: usize) -> Option<i32> {
    let first = usize::try_from(sequence.first_frame).ok()?;
    let count = usize::try_from(sequence.frame_count).ok()?.max(1);
    let backward = sequence.frames_per_second < 0;
    let fits = if backward {
        first.checked_add(count).is_some_and(|end| end < gla_frames)
    } else {
        first
            .checked_add(count)
            .is_some_and(|end| end <= gla_frames)
    };
    if !fits {
        return None;
    }
    let (start_frame, end_frame, step) = if backward {
        (
            sequence.first_frame + sequence.frame_count - 1,
            sequence.first_frame - 1,
            -1,
        )
    } else {
        (
            sequence.first_frame,
            sequence.first_frame + sequence.frame_count,
            1,
        )
    };
    if start_frame == end_frame {
        Some((end_frame - step).max(0))
    } else {
        Some(start_frame)
    }
}

/// Evaluates `bone`'s model-space position (in metres) at time `0.0` with
/// `start_frame` played on `root` (and inherited by its descendants).
fn bone_point_at_start(gla: &Gla, root: usize, bone: usize, start_frame: Option<i32>) -> [f32; 3] {
    let bone_count = gla.bones.len();
    let mut chain = [0usize; 32];
    let mut depth = 0usize;
    let mut cur = Some(bone);
    while let Some(b) = cur {
        if b >= bone_count || depth >= chain.len() {
            break;
        }
        chain[depth] = b;
        depth += 1;
        cur = usize::try_from(gla.bones[b].parent)
            .ok()
            .filter(|&p| p < bone_count && p != b);
    }

    let mut acc_q = IDENTITY_QUAT;
    let mut acc_t = ZERO_VEC;
    let mut driven = false;
    for &b in chain[..depth].iter().rev() {
        if b == root {
            driven = true;
        }
        let (q, t) = match start_frame {
            Some(frame) if driven => sample_frame(gla, b, frame),
            _ => (IDENTITY_QUAT, ZERO_VEC),
        };
        let rot_t = quat_mul_vec3(acc_q, t);
        acc_t = [
            acc_t[0] + rot_t[0],
            acc_t[1] + rot_t[1],
            acc_t[2] + rot_t[2],
        ];
        acc_q = quat_mul(acc_q, q);
    }

    let m = &gla.bones[bone].base_pose;
    let base_pos = [m[0][3] * UNIT, m[1][3] * UNIT, m[2][3] * UNIT];
    let rot_base = quat_mul_vec3(acc_q, base_pos);
    [
        acc_t[0] + rot_base[0],
        acc_t[1] + rot_base[1],
        acc_t[2] + rot_base[2],
    ]
}

fn sample_frame(gla: &Gla, bone: usize, frame: i32) -> ([f32; 4], [f32; 3]) {
    let bones = gla.bones.len();
    let frame = usize::try_from(frame)
        .unwrap_or(0)
        .min(gla.frame_count.saturating_sub(1));
    let index = gla.frames[frame * bones + bone] as usize;
    let (q, t) = unpack_bone(&gla.pool[index]);
    (quat_normalize(q), [t[0] * UNIT, t[1] * UNIT, t[2] * UNIT])
}

/// Normalizes an `(x, y, z, w)` quaternion using `glam`'s SSE2 `dot4_into_m128`
/// summation order `(x² + z²) + (y² + w²)`.
#[inline]
fn quat_normalize(q: [f32; 4]) -> [f32; 4] {
    let [x, y, z, w] = q;
    let dot = (x * x + z * z) + (y * y + w * w);
    if !dot.is_finite() || dot <= 0.0 {
        return IDENTITY_QUAT;
    }
    let len = dot.sqrt();
    [x / len, y / len, z / len, w / len]
}

/// Multiplies two `(x, y, z, w)` quaternions using `glam`'s SSE2 `rtm::quat_mul`
/// grouping.
#[inline]
fn quat_mul(lhs: [f32; 4], rhs: [f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = lhs;
    let [bx, by, bz, bw] = rhs;
    let r0 = [
        aw * bx + ax * bw,
        aw * by - ax * bz,
        aw * bz + ax * by,
        aw * bw - ax * bx,
    ];
    let r1 = [
        ay * bz - az * by,
        ay * bw + az * bx,
        -(ay * bx) + az * bw,
        -(ay * by) - az * bz,
    ];
    [r0[0] + r1[0], r0[1] + r1[1], r0[2] + r1[2], r0[3] + r1[3]]
}

/// Rotates a 3D vector by an `(x, y, z, w)` unit quaternion using `glam`'s SSE2
/// non-FMA evaluation order.
#[inline]
fn quat_mul_vec3(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [bx, by, bz, w] = q;
    let [vx, vy, vz] = v;
    let b2 = (bx * bx + by * by) + bz * bz;
    let t1 = w * w - b2;
    let vb = (vx * bx + vy * by) + vz * bz;
    let t2 = vb * 2.0;
    let w2 = w * 2.0;
    let cx = by * vz - bz * vy;
    let cy = bz * vx - bx * vz;
    let cz = bx * vy - by * vx;
    [
        (vx * t1 + bx * t2) + cx * w2,
        (vy * t1 + by * t2) + cy * w2,
        (vz * t1 + bz * t2) + cz * w2,
    ]
}
