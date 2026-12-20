//! Area collision and navigation-face additions supplied by a profile's
//! [`level_data::AreaFile`] and solid Jedi Academy prop collision triangles.
//!
//! All geometry uses portable trigonometry (`collision::trig::sin_cos_deg`) so
//! simulation collision and navigation meshes stay deterministic across
//! platforms. This crate depends on `level_data` only, never on an editor
//! crate (finding 85).

use std::sync::Arc;

use collision::clip_file::{ClipFile, Hull};
use collision::trig;
use level_data::area::{AreaFile, BoxRole, CollisionBox};

type Triangle = [[f32; 3]; 3];

/// How far below a blocker's bottom and above its top a face still counts
/// as inside it, in metres.
const BLOCKER_SLACK: f32 = 0.05;

/// Studio area additions for one module passed into [`crate::plan_with_additions`].
#[derive(Clone, Debug, Default)]
pub struct AreaAdditions {
    /// Merged `areas/<module>.toml` entry for this module, if any.
    pub area: Option<Arc<AreaFile>>,
    /// World-space collision triangles of solid Jedi Academy props in this
    /// module, built from the player's Jedi Academy install.
    pub ja_prop_triangles: Vec<Triangle>,
}

impl AreaAdditions {
    /// Whether this carries no collision or navigation additions.
    pub fn is_empty(&self) -> bool {
        self.area.is_none() && self.ja_prop_triangles.is_empty()
    }

    /// Deterministic BLAKE3 digest of non-empty collision/nav additions, or
    /// `None` when empty so stock module cache/store keys stay untouched.
    pub fn digest(&self) -> Option<[u8; 32]> {
        if self.is_empty() {
            return None;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-area-additions-v1\0");
        if let Some(area) = &self.area {
            hasher.update(&[1]);
            // `AreaFile` fields are deterministic structs/vecs; Debug format
            // captures all collision boxes, solid props, panels, and nav links.
            let text = format!("{area:?}");
            hasher.update(&(text.len() as u64).to_le_bytes());
            hasher.update(text.as_bytes());
        } else {
            hasher.update(&[0]);
        }
        hasher.update(&(self.ja_prop_triangles.len() as u64).to_le_bytes());
        for tri in &self.ja_prop_triangles {
            for v in tri {
                for c in v {
                    hasher.update(&c.to_bits().to_le_bytes());
                }
            }
        }
        Some(*hasher.finalize().as_bytes())
    }
}

/// The eight corners of `shape` in world space: bottom four (`z - hz`), then
/// top four (`z + hz`), ordered by bit 0 = +X, bit 1 = +Y, bit 2 = +Z.
pub fn box_corners(shape: &CollisionBox) -> [[f32; 3]; 8] {
    let (sin, cos) = trig::sin_cos_deg(shape.yaw);
    let half = shape.size.map(|side| side * 0.5);
    std::array::from_fn(|index| {
        let local = [
            if index & 1 != 0 { half[0] } else { -half[0] },
            if index & 2 != 0 { half[1] } else { -half[1] },
            if index & 4 != 0 { half[2] } else { -half[2] },
        ];
        [
            shape.centre[0] + local[0] * cos - local[1] * sin,
            shape.centre[1] + local[0] * sin + local[1] * cos,
            shape.centre[2] + local[2],
        ]
    })
}

/// Convex brush hull of `shape` for `collision::LevelBuilder::convex`.
pub fn box_hull(shape: &CollisionBox) -> Hull {
    let (sin, cos) = trig::sin_cos_deg(shape.yaw);
    let x = [cos, sin, 0.0];
    let y = [-sin, cos, 0.0];
    let faces = vec![
        x,
        x.map(|c| -c),
        y,
        y.map(|c| -c),
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    let mut edges = Vec::with_capacity(12);
    for a in 0..8usize {
        for bit in [1, 2, 4] {
            if a & bit == 0 {
                edges.push((a, a | bit));
            }
        }
    }
    Hull {
        points: box_corners(shape).to_vec(),
        faces,
        edges,
    }
}

/// The two triangles of `shape`'s top face, wound upward (+Z).
pub fn box_top(shape: &CollisionBox) -> [Triangle; 2] {
    let c = box_corners(shape);
    [[c[4], c[5], c[7]], [c[4], c[7], c[6]]]
}

/// Whether `point` lies inside `shape`.
pub fn box_holds(shape: &CollisionBox, point: [f32; 3]) -> bool {
    let (sin, cos) = trig::sin_cos_deg(shape.yaw);
    let d = [0, 1, 2].map(|axis| point[axis] - shape.centre[axis]);
    let local = [d[0] * cos + d[1] * sin, -d[0] * sin + d[1] * cos, d[2]];
    (0..3).all(|axis| local[axis].abs() <= shape.size[axis] * 0.5)
}

/// Applies `additions` (solid boxes, solid KOTOR props, solid panels, and
/// solid Jedi Academy prop triangles) onto `clip`. Returns `clip` untouched
/// when `additions` adds no collision geometry.
pub fn apply_clip(clip: Option<ClipFile>, additions: Option<&AreaAdditions>) -> Option<ClipFile> {
    let Some(additions) = additions.filter(|a| !a.is_empty()) else {
        return clip;
    };
    let mut hulls = Vec::new();
    if let Some(area) = &additions.area {
        for shape in area.boxes.iter().filter(|b| b.role.is_solid()) {
            hulls.push(box_hull(shape));
        }
        for prop in &area.props {
            if let Some(shape) = prop.solid_box_with(trig::sin_cos_deg) {
                hulls.push(box_hull(&shape));
            }
        }
        for panel in &area.panels {
            if let Some(shape) = panel.solid_box() {
                hulls.push(box_hull(&shape));
            }
        }
    }
    if hulls.is_empty() && additions.ja_prop_triangles.is_empty() {
        return clip;
    }
    let mut clip = clip.unwrap_or_else(ClipFile::default);
    clip.added.hulls.extend(hulls);
    clip.added
        .triangles
        .extend(additions.ja_prop_triangles.iter().copied());
    Some(clip)
}

/// Applies `additions`'s walkable, floor, and nav-block boxes to an area's
/// walkable faces before building its navigation mesh. Leaves `floor`
/// untouched when no such box exists.
pub fn edit_nav_faces(floor: Vec<Triangle>, additions: Option<&AreaAdditions>) -> Vec<Triangle> {
    let Some(area) = additions.and_then(|a| a.area.as_deref()) else {
        return floor;
    };
    let boxes = &area.boxes;
    if boxes.is_empty() {
        return floor;
    }
    let mut faces = floor;
    for shape in boxes {
        if shape.role.has_floor() {
            faces.extend(box_top(shape));
        }
    }
    let blockers: Vec<&CollisionBox> = boxes
        .iter()
        .filter(|shape| shape.role == BoxRole::Block)
        .collect();
    if blockers.is_empty() {
        return faces;
    }
    let outlines: Vec<Triangle> = blockers
        .iter()
        .flat_map(|shape| {
            let c = box_corners(shape);
            [[c[0], c[1], c[7]], [c[0], c[7], c[6]]]
        })
        .collect();
    let grown: Vec<CollisionBox> = blockers
        .iter()
        .map(|shape| CollisionBox {
            size: [
                shape.size[0],
                shape.size[1],
                shape.size[2] + 2.0 * BLOCKER_SLACK,
            ],
            ..(*shape).clone()
        })
        .collect();
    collision_odyssey::footprints::cut(&faces, &outlines)
        .into_iter()
        .filter(|face| {
            let middle: [f32; 3] =
                std::array::from_fn(|axis| (face[0][axis] + face[1][axis] + face[2][axis]) / 3.0);
            !grown.iter().any(|shape| box_holds(shape, middle))
        })
        .collect()
}

/// Bakes any navigation links from `additions` into `nav`, validating each
/// link against `world`. Leaves `nav` untouched when no links are present so
/// zero-link areas keep bit-identical bytes and digests.
pub fn apply_nav_links(
    nav: &mut collision::nav::NavMesh,
    world: &dyn collision::CollisionWorld,
    additions: Option<&AreaAdditions>,
) {
    let Some(area) = additions.and_then(|a| a.area.as_deref()) else {
        return;
    };
    if area.links.is_empty() {
        return;
    }
    let wanted: Vec<(collision::nav::LinkKind, [f32; 3], [f32; 3])> = area
        .links
        .iter()
        .map(|link| {
            let kind = match link.kind {
                level_data::area::LinkKind::Jump => collision::nav::LinkKind::Jump,
                level_data::area::LinkKind::Drop => collision::nav::LinkKind::Drop,
            };
            (kind, link.from, link.to)
        })
        .collect();
    nav.add_links(&wanted, world);
}
