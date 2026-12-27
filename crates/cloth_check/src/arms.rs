//! The weapons of the tested character: a lit lightsaber in the right hand, and
//! a hilt that hangs from the belt on the left side.
//!
//! The game works out how the hilt swings (`game::hilt_stow`). Here it hangs
//! straight down from its loop, and the clothed hip and thigh push it to the side.
//!
//! With `--swap` the character changes its weapons all the time. The lightsaber goes from
//! the hand to the right side of the belt, and the hilt on the left side goes away. Then all
//! of it comes back. The new weapons are there at once, inside of the cloth or not.

use asset_odyssey::model::ModelIr;
use glam::{Affine3A, Quat, Vec3};
use loose::drape::Prop;

use crate::clips::ARMS_DOWN;

/// The two ends of a hilt and its radius, as `game::weapons` gives them to the
/// cloth, in metres. The blade goes on from it along the same axis.
const HILT: ([Vec3; 2], f32) = (
    [Vec3::new(0.0, 0.0, -0.12), Vec3::new(0.0, 0.0, 0.12)],
    0.022,
);
const BLADE: ([Vec3; 2], f32) = ([Vec3::new(0.0, 0.0, 0.12), Vec3::new(0.0, 0.0, 1.12)], 0.02);

/// The length of the hilt on the belt.
const LONG: f32 = 0.24;

/// The time between two changes of the weapons, in seconds.
const SWAP: f64 = 0.7;

/// The hilt and its loop.
struct Belt {
    pelvis: usize,
    /// The place of the loop in the space of the pelvis, and the way from the body
    /// to it.
    loop_at: Vec3,
    side: Vec3,
}

/// The hip lies at most this far out beside the loop, in metres.
const HIP: f32 = 0.05;

/// The thigh turns the hilt by at most this angle, in radians. What lies farther around the
/// loop belongs to the belly.
const TURNS: f32 = 1.9;

/// The room between the hilt and the garment below the loose cloth, in metres. The
/// loose cloth lies in it.
const GAP: f32 = 0.012;

/// The way of a weapon on the back through a clip, as `kjk stow-check --cloth` writes it to
/// the file of `KJK_STOW_TRACKS`.
#[derive(serde::Deserialize)]
struct Track {
    weapon: String,
    clip: String,
    node: String,
    radius: f32,
    /// Frames in a second.
    rate: f32,
    /// Both ends in the space of the node, for each frame.
    ends: Vec<[[f32; 3]; 2]>,
}

/// The ways of one weapon on the back, for each clip.
pub struct Back(Vec<(usize, Track)>);

impl Back {
    /// Reads the ways of the weapon whose name has `name` in it.
    pub fn read(path: &std::path::Path, name: &str, ir: &ModelIr) -> Result<Back, String> {
        let text = std::fs::read_to_string(path).map_err(|why| why.to_string())?;
        let mut tracks = Vec::new();
        for line in text.lines() {
            let track: Track = serde_json::from_str(line).map_err(|why| why.to_string())?;
            if track.weapon.contains(name) {
                let node = (ir.node_index(&track.node)).ok_or("the body has no such bone")?;
                tracks.push((node, track));
            }
        }
        if tracks.is_empty() {
            return Err(format!("{} has no weapon {name}", path.display()));
        }
        Ok(Back(tracks))
    }

    /// The weapon at a time of a clip, in seconds. None for a clip that the file does not
    /// have.
    fn at(&self, clip: &str, time: f64) -> Option<Prop> {
        let (node, track) = self.0.iter().find(|(_, track)| track.clip == clip)?;
        let last = track.ends.len().checked_sub(1)?;
        let frame = time as f32 * track.rate;
        // A clip that goes on starts again after its last frame.
        let frame = if last > 0 && frame > last as f32 && matches!(clip, "walk" | "run") {
            frame % last as f32
        } else {
            frame.min(last as f32)
        };
        let from = frame as usize;
        let [a, b] = [from, (from + 1).min(last)].map(|k| track.ends[k]);
        let share = frame - from as f32;
        Some(Prop {
            node: *node,
            ends: [0, 1].map(|end| Vec3::from(a[end]).lerp(Vec3::from(b[end]), share)),
            radius: track.radius,
        })
    }
}

pub struct Arms {
    /// The weapon on the back takes the place of the hilt on the belt.
    pub back: Option<Back>,
    hand: Option<usize>,
    /// The left side and the right side.
    belts: [Option<Belt>; 2],
    swap: bool,
}

impl Arms {
    /// Looks for the hand and the hip of the dressed body `ir`. `points` are the
    /// points of the skin and of the garments at rest. `swap` tells whether the weapons
    /// change all the time.
    pub fn new(ir: &ModelIr, world: &[Affine3A], points: &[Vec3], swap: bool) -> Arms {
        let node = |name: &str| ir.node_index(name);
        let belt = |thigh: &str| {
            let pelvis = node(asset_odyssey::hooks::PELVIS)?;
            let hip = Vec3::from(world[node(thigh)?].translation);
            // The loop sits on the outermost place at the hip, a little to the front.
            let side = Vec3::new((hip.x).signum(), 0.35, 0.0).normalize();
            let middle = Vec3::new(0.0, hip.y, hip.z + 0.03);
            let out = (points.iter())
                .map(|p| *p - middle)
                .filter(|d| d.z.abs() < 0.03 && d.dot(side.cross(Vec3::Z)).abs() < 0.03)
                .map(|d| d.dot(side))
                .fold(0.0, f32::max);
            let place = middle + side * (out + HILT.1 + GAP);
            let back = world[pelvis].inverse();
            Some(Belt {
                pelvis,
                loop_at: back.transform_point3(place),
                side: back.transform_vector3(side),
            })
        };
        Arms {
            back: None,
            hand: node(asset_odyssey::hooks::RIGHT_HAND),
            belts: ["lthigh_g", "rthigh_g"].map(belt),
            swap,
        }
    }

    /// The weapons in a pose at a time in seconds, each on its node. `solid` are the points
    /// of the skin and of everything on it that is not loose.
    pub fn props(
        &self,
        world: &[Affine3A],
        (clip, time): (&str, f64),
        solid: impl Iterator<Item = Vec3>,
    ) -> Vec<Prop> {
        let mut out = Vec::new();
        let changed = self.swap && (time / SWAP) as u64 % 2 == 1;
        if let Some(node) = self.hand.filter(|_| !changed) {
            out.extend([HILT, BLADE].map(|(ends, radius)| Prop { node, ends, radius }));
        }
        if let Some(back) = &self.back {
            let clip = clip.strip_suffix(ARMS_DOWN).unwrap_or(clip);
            out.extend(back.at(clip, time));
            return out;
        }
        if let Some(belt) = &self.belts[usize::from(changed)] {
            let top = world[belt.pelvis].transform_point3(belt.loop_at);
            let side = world[belt.pelvis].transform_vector3(belt.side).normalize();
            // Down, but no farther from the pelvis's own way down than 60 degrees.
            let own = world[belt.pelvis]
                .transform_vector3(Vec3::NEG_Z)
                .normalize();
            let turn = Quat::from_rotation_arc(own, Vec3::NEG_Z);
            let (axis, angle) = turn.to_axis_angle();
            let way = Quat::from_axis_angle(axis, angle.min(1.05)) * own;
            // The hip pushes the loop to the side, and the thigh turns the hilt about the loop.
            let near = HILT.1 + GAP;
            let solid: Vec<Vec3> = solid.map(|p| p - top).collect();
            let across = side.cross(way);
            let aside = (side - way * side.dot(way)).normalize();
            let shift = (solid.iter())
                .filter(|d| d.dot(way).abs() < near && (-0.02..HIP).contains(&d.dot(side)))
                .filter(|d| d.dot(across).abs() < near)
                .map(|d| d.dot(side) + near)
                .fold(0.0, f32::max);
            let turn = (solid.iter())
                .map(|d| *d - side * shift)
                .filter_map(|d| {
                    let beside = d.dot(across);
                    let far = d.dot(way).hypot(d.dot(aside));
                    let room = (near * near - beside * beside).max(0.0).sqrt();
                    let angle = d.dot(aside).atan2(d.dot(way));
                    (room > 0.0 && (near..LONG).contains(&far) && (0.0..TURNS).contains(&angle))
                        .then(|| angle + (room / far).min(1.0).asin())
                })
                .fold(0.0, f32::max);
            let ends = [
                top + side * shift,
                top + side * shift + (way * turn.cos() + aside * turn.sin()) * LONG,
            ];
            let back = world[belt.pelvis].inverse();
            out.push(Prop {
                node: belt.pelvis,
                ends: ends.map(|p| back.transform_point3(p)),
                radius: HILT.1,
            });
        }
        out
    }
}
