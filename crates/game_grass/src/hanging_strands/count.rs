//! A test (`KJK_FLORA_LOG`): every `EVERY` frames, what one pass sends of the
//! hanging plants, against what the camera can see of them. It is counted on
//! the processor from the pieces Bevy shows, so it costs time in the frames
//! it runs in.

use std::collections::BTreeMap;

use bevy::camera::primitives::{Frustum, Sphere};
use bevy::prelude::*;

use super::HANG_FAR_M;

const EVERY: u32 = 60;
/// The far ends (metres) of the bands of distance the kept plants are counted in.
const BANDS: [f32; 5] = [5.0, 10.0, 20.0, 35.0, HANG_FAR_M];

/// A leaf cluster, a plant hung whole, or one stem.
pub(super) struct Part {
    pub middle: Vec3,
    pub radius: f32,
    pub triangles: u32,
}

/// The parts one drawn piece holds.
#[derive(Component)]
pub(crate) struct Counted {
    pub(super) kind: String,
    /// The triangles its mesh is drawn with, the padding among them.
    pub(super) sent: u32,
    pub(super) parts: Vec<Part>,
}

#[derive(Default)]
struct Sum {
    pieces: usize,
    sent: u64,
    parts: usize,
    real: u64,
    kept: usize,
    kept_triangles: u64,
    bands: [u64; BANDS.len()],
}

pub(crate) fn log(
    mut frames: Local<u32>,
    pieces: Query<(&Counted, &ViewVisibility, &GlobalTransform)>,
    cameras: Query<(&Camera, &Frustum, &GlobalTransform), kjk_game::scene_view::SceneCamera>,
) {
    *frames += 1;
    if !frames.is_multiple_of(EVERY) {
        return;
    }
    let Some((_, frustum, eye)) = cameras.iter().find(|(camera, ..)| camera.is_active) else {
        return;
    };
    let eye = eye.translation();
    let mut sums: BTreeMap<&str, Sum> = BTreeMap::new();
    for (counted, _, place) in pieces.iter().filter(|(_, shown, _)| shown.get()) {
        let sum = sums.entry(&counted.kind).or_default();
        sum.pieces += 1;
        sum.sent += u64::from(counted.sent);
        sum.parts += counted.parts.len();
        for part in &counted.parts {
            sum.real += u64::from(part.triangles);
            let middle = place.transform_point(part.middle);
            let near = middle.distance(eye) - part.radius;
            let sphere = Sphere {
                center: middle.into(),
                radius: part.radius,
            };
            if near >= HANG_FAR_M || !frustum.intersects_sphere(&sphere, false) {
                continue;
            }
            sum.kept += 1;
            sum.kept_triangles += u64::from(part.triangles);
            let band = BANDS.iter().position(|end| near < *end).unwrap_or(0);
            sum.bands[band] += u64::from(part.triangles);
        }
    }
    for (kind, sum) in &sums {
        let bands: Vec<String> = BANDS
            .iter()
            .zip(sum.bands)
            .map(|(end, triangles)| format!("{triangles} under {end} m"))
            .collect();
        info!(
            "hanging count: {kind}: {} draws send {} triangles, {} parts have {} of their own, {} parts with {} are in view and in reach ({})",
            sum.pieces,
            sum.sent,
            sum.parts,
            sum.real,
            sum.kept,
            sum.kept_triangles,
            bands.join(", ")
        );
    }
}
