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

/// The room between the hilt and the garment below the loose cloth, in metres. The
/// loose cloth lies in it.
const GAP: f32 = 0.012;

pub struct Arms {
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
        time: f64,
        solid: impl Iterator<Item = Vec3>,
    ) -> Vec<Prop> {
        let mut out = Vec::new();
        let changed = self.swap && (time / SWAP) as u64 % 2 == 1;
        if let Some(node) = self.hand.filter(|_| !changed) {
            out.extend([HILT, BLADE].map(|(ends, radius)| Prop { node, ends, radius }));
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
            // How far the upper and the lower half of the hilt have to go to the side.
            let near = HILT.1 + GAP;
            let mut out_by = [0.0f32; 2];
            for p in solid {
                let d = p - top;
                let along = d.dot(way).clamp(0.0, LONG);
                let off = d - way * along;
                let far = off.dot(side);
                let beside = (off - side * far).length_squared();
                if beside < near * near && (-0.02..0.15).contains(&far) {
                    let half = usize::from(along > 0.5 * LONG);
                    out_by[half] = out_by[half].max(far + (near * near - beside).sqrt());
                }
            }
            let [upper, lower] = out_by;
            let ends = [
                top + side * upper.max(0.5 * lower),
                top + way * LONG + side * lower.max(0.5 * upper),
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
