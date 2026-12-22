//! The regions of a face. A character can have the nose of one face and the
//! eyes of another. Each point of the head belongs to the five regions in
//! soft shares that add up to 1, so there is no edge between two regions.

use super::bank::{Bank, Side};
use super::shape::Bound;

pub(crate) const REGIONS: [&str; 5] = ["eyes", "nose", "mouth", "jaw", "skull"];

/// The guards look at the eyes, so they take a face's weight there.
pub(crate) const EYES: usize = 0;

/// How much of a place belongs to each region.
pub(crate) type Share = [f32; REGIONS.len()];

/// The shares of the points, bones and face rows of a head.
#[derive(Debug, Default)]
pub(crate) struct Regions {
    /// By the bank's mesh and vertex. A mesh of the body has no points here.
    pub(crate) points: Vec<Vec<Share>>,
    /// By the number of the bone in `Bank::nodes`.
    pub(crate) nodes: Vec<Share>,
    /// By the row of the face file's matrices, which have six rows a bone.
    pub(crate) bones: Vec<Share>,
}

/// Where the face's parts are on a head, in the head model's metres: X to the
/// character's right, Y forward and Z up.
struct Marks {
    /// The middle of the eye on the character's right.
    eye: [f32; 3],
    /// The right corner of the mouth.
    corner: [f32; 3],
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Marks {
    fn find(head: &Bound) -> Option<Self> {
        let place = |name: &str| {
            let node = (head.base.nodes.iter()).find(|n| n.name.eq_ignore_ascii_case(name))?;
            Some([node.world[0][3].abs(), node.world[1][3], node.world[2][3]])
        };
        let marks = Self {
            eye: place("eyera")?,
            corner: place("f_rmc_g")?,
        };
        // A head whose eyes are not above its mouth is not one of ours.
        (marks.eye[2] - marks.corner[2] > 0.03 && marks.eye[0] > 0.01).then_some(marks)
    }

    fn share(&self, p: [f32; 3]) -> Share {
        let (eye, corner) = (self.eye, self.corner);
        // The way from the mouth up to the eyes is the measure of the face.
        let tall = eye[2] - corner[2];
        // 1 inside a rounded box around `middle`, and 0 outside of it.
        // `reach` holds the box's size to the side, in depth, up and down.
        let near = |middle: [f32; 3], reach: [f32; 4]| {
            let up = p[2] - middle[2];
            let d = [
                (p[0].abs() - middle[0]) / reach[0],
                (p[1] - middle[1]) / reach[1],
                up / if up > 0.0 { reach[2] } else { reach[3] },
            ];
            1.0 - smooth(0.75, 1.25, d.iter().map(|d| d * d).sum::<f32>().sqrt())
        };
        let mut share = [
            near(eye, [eye[0] * 1.05, 0.05, tall * 0.55, tall * 0.36]),
            near(
                [0.0, corner[1] + 0.01, corner[2] + tall * 0.55],
                [0.024, 0.05, tall * 0.5, tall * 0.32],
            ),
            near(
                [0.0, corner[1], corner[2]],
                [corner[0] * 1.55, 0.06, tall * 0.32, tall * 0.32],
            ),
            0.0,
            0.0,
        ];
        let sum: f32 = share.iter().sum();
        if sum > 1.0 {
            share.iter_mut().for_each(|x| *x /= sum);
        }
        // The rest is the jaw with the cheeks below, and the skull with the
        // forehead and the ears above and behind.
        let rest = (1.0 - sum).max(0.0);
        let low = smooth(eye[2] - tall * 0.2, eye[2] - tall * 0.75, p[2]);
        let front = smooth(corner[1] - 0.115, corner[1] - 0.075, p[1]);
        share[3] = rest * low * front;
        share[4] = rest * (1.0 - low * front);
        share
    }
}

impl Regions {
    /// Works out the shares for a head. A head without eye and mouth bones has
    /// none, and then its faces are only mixed as a whole.
    pub(crate) fn new(bank: &Bank, head: &Bound) -> Self {
        let marks = match Marks::find(head) {
            Some(marks) if !bank.shapes.is_empty() => marks,
            _ => return Self::default(),
        };
        let one = |region: &str| REGIONS.map(|r| f32::from(u8::from(r == region)));
        let points = (bank.meshes.iter().enumerate())
            .map(|(at, mesh)| {
                // The eyes and the teeth are hard and move as one piece.
                let name = mesh.node_name.to_ascii_lowercase();
                let whole = ["hd_eye", "hd_lash", "hd_teeth"]
                    .iter()
                    .position(|start| name.starts_with(start))
                    .map(|k| one(["eyes", "eyes", "mouth"][k]));
                if !mesh.is_head {
                    return Vec::new();
                }
                (0..mesh.vert_count as usize)
                    .map(|vertex| {
                        whole
                            .or_else(|| Some(marks.share(head.point(at, vertex)?)))
                            .unwrap_or([0.0; REGIONS.len()])
                    })
                    .collect()
            })
            .collect();
        let bone = |name: &str| {
            let node = (head.base.nodes.iter()).find(|n| n.name.eq_ignore_ascii_case(name));
            node.map_or(one("skull"), |node| {
                marks.share([node.world[0][3], node.world[1][3], node.world[2][3]])
            })
        };
        let nodes = (bank.nodes.iter())
            .map(|(side, name)| match side {
                Side::Head => bone(name),
                Side::Body => [0.0; REGIONS.len()],
            })
            .collect();
        let face = head.base.face.as_ref();
        let bones = face.map_or_else(Vec::new, |face| {
            face.file.bones.iter().map(|name| bone(name)).collect()
        });
        Self {
            points,
            nodes,
            bones,
        }
    }

    /// Whether faces can be mixed by region.
    pub(crate) fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub(crate) fn bytes(&self) -> usize {
        self.points
            .iter()
            .map(|points| points.len() * size_of::<Share>())
            .sum()
    }
}
