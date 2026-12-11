//! External humanoid motion-capture retargeting (`.bvh`, `.glb`, `.gltf`)
//! onto KOTOR's humanoid skeletons (`AnimationIr`).
//!
//! Built for the Living World & Reactive Animation Overhaul: takes standard
//! Mixamo, Bandai Namco CC0, CMU MoCap, or Blender humanoid clips and bakes
//! them into native `asset_odyssey::anim::AnimationIr` clips that `kjk` plays
//! directly on any KOTOR male or female humanoid model.

pub mod bvh;
pub mod gltf;
pub mod retarget;

use std::path::Path;

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::{Matrix, ModelIr};
use glam::{Mat3, Quat, Vec3};

pub use retarget::{RetargetOptions, RetargetReport, retarget};

/// Rigid transform (rotation + translation) in metres or source units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub rotation: Quat,
    pub position: Vec3,
}

impl Frame {
    pub const IDENTITY: Frame = Frame {
        rotation: Quat::IDENTITY,
        position: Vec3::ZERO,
    };

    pub fn then(self, local: Frame) -> Frame {
        Frame {
            rotation: (self.rotation * local.rotation).normalize(),
            position: self.position + self.rotation * local.position,
        }
    }

    pub fn inverse(self) -> Frame {
        let rotation = self.rotation.inverse();
        Frame {
            rotation,
            position: -(rotation * self.position),
        }
    }

    pub fn of_matrix(m: &Matrix) -> Frame {
        let column = |c: usize| Vec3::new(m[0][c], m[1][c], m[2][c]).normalize_or_zero();
        Frame {
            rotation: Quat::from_mat3(&Mat3::from_cols(column(0), column(1), column(2)))
                .normalize(),
            position: Vec3::new(m[0][3], m[1][3], m[2][3]),
        }
    }
}

/// One bone in an external skeleton (BVH or glTF).
#[derive(Debug, Clone)]
pub struct SourceBone {
    pub name: String,
    pub parent: Option<usize>,
    /// Local rest transform relative to parent.
    pub rest_local: Frame,
    /// Optional end-site offset (in this bone's local space) for leaf bones
    /// such as `Head`, `Hand`, or `Foot`.
    pub end_offset: Option<Vec3>,
}

/// One parsed external animation clip in its native coordinate space.
#[derive(Debug, Clone)]
pub struct SourceClip {
    pub name: String,
    pub bones: Vec<SourceBone>,
    /// Sample timestamps (seconds, starting at 0.0).
    pub times: Vec<f32>,
    /// Per-frame local transforms: `frames[frame_idx][bone_idx]`.
    pub frames: Vec<Vec<Frame>>,
}

impl SourceClip {
    /// Topological bone order (parents always before children).
    pub fn order(&self) -> Vec<usize> {
        let n = self.bones.len();
        let mut order = Vec::with_capacity(n);
        let mut placed = vec![false; n];
        while order.len() < n {
            let before = order.len();
            for (idx, bone) in self.bones.iter().enumerate() {
                let ready = bone.parent.is_none_or(|p| p >= n || placed[p]);
                if !placed[idx] && ready {
                    placed[idx] = true;
                    order.push(idx);
                }
            }
            if order.len() == before {
                order.extend((0..n).filter(|&idx| !placed[idx]));
                break;
            }
        }
        order
    }

    /// Model-space rest frames for all bones.
    pub fn rest_globals(&self) -> Vec<Frame> {
        let locals: Vec<Frame> = self.bones.iter().map(|b| b.rest_local).collect();
        self.globals_of(&locals)
    }

    /// Model-space frames for a single set of local bone transforms.
    pub fn globals_of(&self, locals: &[Frame]) -> Vec<Frame> {
        let mut globals = vec![Frame::IDENTITY; self.bones.len()];
        for idx in self.order() {
            let local = locals.get(idx).copied().unwrap_or(Frame::IDENTITY);
            globals[idx] = match self.bones[idx].parent {
                Some(parent) if parent < globals.len() => globals[parent].then(local),
                _ => local,
            };
        }
        globals
    }

    /// Clip duration in seconds.
    pub fn length(&self) -> f32 {
        self.times.last().copied().unwrap_or(0.0)
    }
}

/// Loads a `.bvh`, `.glb`, or `.gltf` file into a [`SourceClip`].
pub fn load_source(path: &Path, wanted_clip: Option<&str>) -> Result<SourceClip, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ext_clip");
    match ext.as_str() {
        "bvh" => {
            let text =
                std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            bvh::parse(&text, stem).map_err(|e| format!("{}: {e}", path.display()))
        }
        "glb" => {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            gltf::parse_glb_named(&bytes, stem, wanted_clip)
                .map_err(|e| format!("{}: {e}", path.display()))
        }
        "gltf" => {
            let text =
                std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let base_dir = path.parent();
            gltf::parse_gltf_named(&text, base_dir, stem, wanted_clip)
                .map_err(|e| format!("{}: {e}", path.display()))
        }
        other => Err(format!(
            "{}: unsupported external clip format '.{other}' (expected .bvh, .glb, or .gltf)",
            path.display()
        )),
    }
}

/// Loads an external clip file and retargets it onto `kotor`.
pub fn load_and_retarget(
    path: &Path,
    kotor: &ModelIr,
    options: &RetargetOptions,
) -> Result<(AnimationIr, RetargetReport), String> {
    let source = load_source(path, options.clip_name.as_deref())?;
    retarget(kotor, &source, options)
}
