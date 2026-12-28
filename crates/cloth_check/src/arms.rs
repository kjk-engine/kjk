//! The weapons of the tested character: a lit lightsaber in the right hand, and
//! a hilt that hangs from the belt on the left side.
//!
//! The hilt on the belt hangs and swings as in the game (`loose_wear::hilt`). It then turns
//! outward until it lies on the loose cloth of the same frame, and it lies on the floor
//! (`loose_wear::hilt::lift`).
//!
//! With `--swap` the character changes its weapons all the time. The lightsaber goes from
//! the hand to the right side of the belt, and the hilt on the left side goes away. Then all
//! of it comes back. The new weapons are there at once, inside of the cloth or not.

use asset_odyssey::model::ModelIr;
use glam::{Mat4, Quat, Vec3};
use loose::Frame;
use loose::drape::Prop;
use loose_wear::hilt::clothes::Clothes;
use loose_wear::hilt::fit::{Fit, fit};
use loose_wear::hilt::hang::{Around, Pose, rest_pose};
use loose_wear::hilt::lift::{Lift, Under};
use loose_wear::hilt::skin::BodySkin;
use loose_wear::hilt::swing::{Moment, Swing};
use loose_wear::hilt::{HiltKind, HiltStowShape, HipRig, stand_off};
use loose_wear::skin::to_mat4;

use crate::clips::ARMS_DOWN;

/// The two ends of a hilt and its radius, as `game::weapons` gives them to the
/// cloth, in metres. The blade goes on from it along the same axis.
const HILT: ([Vec3; 2], f32) = (
    [Vec3::new(0.0, 0.0, -0.12), Vec3::new(0.0, 0.0, 0.12)],
    0.022,
);
const BLADE: ([Vec3; 2], f32) = ([Vec3::new(0.0, 0.0, 0.12), Vec3::new(0.0, 0.0, 1.12)], 0.02);

/// The hilt on the belt of the tested character.
pub fn regular() -> HiltStowShape {
    HiltStowShape::rod(HiltKind::Single, HILT.0[1].z - HILT.0[0].z, HILT.1)
}

/// Reads the hilt of `--hilt`.
pub fn hilt(text: &str) -> Result<HiltStowShape, String> {
    let parts: Vec<&str> = text.split(':').collect();
    let [kind, length, radius] = parts.as_slice() else {
        return Err("a hilt needs a kind, a length and a radius, such as double:0.5:0.02".into());
    };
    let kind = match *kind {
        "single" => HiltKind::Single,
        "short" => HiltKind::Short,
        "double" => HiltKind::Double,
        "crossguard" => HiltKind::Crossguard,
        other => return Err(format!("{other} is no kind of hilt")),
    };
    let number = |text: &str| text.parse::<f32>().map_err(|why| format!("{text}: {why}"));
    Ok(HiltStowShape::rod(kind, number(length)?, number(radius)?))
}

/// The time between two changes of the weapons, in seconds.
const SWAP: f64 = 0.7;

/// One hip of the body, as the game measures it for a hilt there.
struct Belt {
    rig: &'static HipRig,
    /// The fit of the hilt to this hip.
    fit: Fit,
    /// The clothes at the hip, and those of their points that can come under the hilt.
    clothes: Option<(Clothes, Vec<u16>)>,
}

/// The hilt on the belt from frame to frame.
#[derive(Default)]
pub struct Hanging {
    /// 0 on the right side and 1 on the left one.
    side: usize,
    swing: Option<Swing>,
    lift: Lift,
    /// Where the hip was in the last frame, and the time then in milliseconds. The game knows
    /// the pelvis as it was drawn in the last frame.
    hip: Option<((Vec3, Quat), f64)>,
    /// How the hilt hangs in this frame without the loose cloth, and how it lies on the cloth.
    /// Both are in the hip frame (`HipRig`).
    hangs: Option<Pose>,
    lies: Option<Pose>,
}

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
    /// The right side and the left side.
    belts: [Option<Belt>; 2],
    /// The hilt on the belt.
    shape: HiltStowShape,
    swap: bool,
}

impl Arms {
    /// Looks for the hand and the hips of the dressed body `ir`, and hangs a hilt of `shape` on
    /// the belt. `swap` tells whether the weapons change all the time.
    pub fn new(ir: &ModelIr, shape: HiltStowShape, swap: bool) -> Arms {
        let rig = HipRig::cached(ir);
        let body = BodySkin::new(ir);
        let mut points = body.bound();
        points.extend(body.bound_inside(stand_off::CELL));
        let parents: Vec<_> = ir.nodes.iter().map(|node| node.parent).collect();
        let belts = [0, 1].map(|side| {
            let rig = rig?;
            let pelvis = to_mat4(&ir.nodes[rig.pelvis].world);
            let clothes = stand_off::clothes(rig, side, &parents, &points, pelvis);
            let fit = fit(rig, &shape, side);
            Some(Belt {
                rig,
                fit,
                clothes: clothes.map(|clothes| {
                    let near = stand_off::near(&clothes, &shape, fit.top);
                    (clothes, near)
                }),
            })
        });
        Arms {
            back: None,
            hand: ir.node_index(asset_odyssey::hooks::RIGHT_HAND),
            belts,
            shape,
            swap,
        }
    }

    /// Whether the weapons are changed at `time`.
    fn changed(&self, time: f64) -> bool {
        self.swap && (time / SWAP) as u64 % 2 == 1
    }

    /// The weapons in the hand and on the back at a time in seconds, each on its node.
    pub fn held(&self, clip: &str, time: f64) -> Vec<Prop> {
        let mut out = Vec::new();
        if let Some(node) = self.hand.filter(|_| !self.changed(time)) {
            out.extend([HILT, BLADE].map(|(ends, radius)| Prop { node, ends, radius }));
        }
        if let Some(back) = &self.back {
            let clip = clip.strip_suffix(ARMS_DOWN).unwrap_or(clip);
            out.extend(back.at(clip, time));
        }
        out
    }

    /// Hangs the hilt on the belt at `time` in seconds, as `Wielded::hang_hilts` does in the
    /// game. `world` and `locals` are the places of the nodes in the world and under their
    /// parents.
    pub fn hang(&self, hanging: &mut Hanging, (world, locals): (&[Frame], &[Frame]), time: f64) {
        let side = usize::from(!self.changed(time));
        let Some(belt) = (self.belts[side].as_ref()).filter(|_| self.back.is_none()) else {
            *hanging = Hanging::default();
            return;
        };
        if hanging.side != side {
            *hanging = Hanging {
                side,
                ..Hanging::default()
            };
        }
        let (rig, shape, ms) = (belt.rig, &self.shape, time * 1000.0);
        let pelvis = world[rig.pelvis];
        let now = (pelvis.translation, pelvis.rotation * rig.turn);
        let (hip, hip_ms) = hanging.hip.replace((now, ms)).unwrap_or((now, ms));
        let gravity = (hip.1.inverse() * Vec3::NEG_Z).normalize_or(Vec3::NEG_Z);
        let thigh = locals[rig.thighs[side]];
        let shin = thigh.then(locals[rig.shins[side]]);
        let legs: [&dyn Fn(Vec3) -> Vec3; 2] = [&|p| thigh.point(p), &|p| shin.point(p)];
        let around = Around::of(rig, shape, (side, belt.fit), legs, gravity);
        let at = Moment {
            shape,
            rig,
            side,
            around: &around,
            rest: rest_pose(shape, rig, side, &around),
            pelvis: hip,
            pelvis_ms: hip_ms,
            gravity,
            ms,
        };
        let pose = match &mut hanging.swing {
            Some(swing) if !swing.stale(&at) => swing.step(&at),
            _ => hanging.swing.insert(Swing::new(&at, false)).pose(),
        };
        let points = belt.clothes.as_ref().and_then(|(clothes, near)| {
            let local = |_, node: usize| {
                let Frame {
                    translation,
                    rotation,
                } = locals[node];
                Some(Mat4::from_rotation_translation(rotation, translation))
            };
            Some((clothes.out, clothes.posed(near, &local)?))
        });
        hanging.hangs = Some(match points {
            Some((out, points)) => stand_off::clear(shape, pose, out, points),
            None => pose,
        });
    }

    /// Lays the hilt on the belt on the cloth and on the floor, `seconds` after the last frame.
    pub fn lay(&self, hanging: &mut Hanging, under: Under, seconds: Option<f32>) {
        let belt = self.belts[hanging.side].as_ref();
        if let Some((belt, hangs)) = belt.zip(hanging.hangs) {
            let hilt = (&self.shape, belt.rig, hanging.side);
            hanging.lies = Some(hanging.lift.follow(hilt, hangs, under, seconds));
        }
    }

    /// The hilt on the belt where it lies now.
    pub fn belt(&self, hanging: &Hanging) -> Option<Prop> {
        let rig = self.belts[hanging.side].as_ref()?.rig;
        let (top, bottom) = hanging.lies.or(hanging.hangs)?.ends(&self.shape);
        Some(Prop {
            node: rig.pelvis,
            ends: [top, bottom].map(|p| rig.turn * p),
            radius: self.shape.radius,
        })
    }
}
