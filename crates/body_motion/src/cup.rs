//! The left hand round the right fist and a pistol.

use glam::{Affine3A, Mat3, Quat, Vec3};

use crate::arms::move_wrist;
use crate::figure::{Figure, Part, Side};
use crate::finger::{Angles, PRESS};
use crate::grip::{Fist, Grasp, Kind, close};
use crate::hold::FITS;
use crate::near::Field;
use crate::original::Near;
use crate::physique::{Arm, Physique};
use crate::pose::{Joint, Pose, smooth};
use crate::spread::each;

/// The length of forearm behind the wrist that the other palm can touch (metres).
pub const CUFF: f32 = 0.045;
/// How close the clip's fist comes to take hold and how far it goes to
/// let go (metres from the grip).
const HOLD: (f32, f32) = (0.115, 0.14);
/// How far away the hand may set out, and how near the bottom of the
/// grip it must be headed (metres).
const REACH: f32 = 0.37;
const AIM: f32 = 0.215;
/// A deliberate approach travels this far in the look-ahead time of
/// `Second` (metres). A faster crossing is a pass.
const TRAVEL: std::ops::Range<f32> = 0.06..0.20;
/// How far the fingers turn right, down or up, and about the palm's long
/// axis (degrees).
const YAW: [f32; 4] = [0.0, 15.0, 30.0, 45.0];
const PITCH: [f32; 3] = [-25.0, -10.0, 5.0];
const ROLL: [f32; 2] = [-12.0, 6.0];
/// Where to try the index knuckle along the barrel and below the middle
/// joint of the shooting hand's middle finger (metres).
const ALONG: [f32; 3] = [-0.005, 0.01, 0.022];
const BELOW: [f32; 2] = [-0.012, -0.003];
/// A palm that passes the barrel with this clearance (metres) can keep
/// its course. How far the wrist can give way (metres).
const CLEAR: f32 = 0.01;
const GIVE: f32 = 0.075;

/// The hand of one side with `cuff` metres of its forearm, for the fit and for
/// measuring the moving hand. Draw the cut ends of triangles at the cuff
/// together to close the surface there.
pub fn fist(
    (figure, posed): (&Figure, &[Vec3]),
    side: Side,
    [wrist, elbow]: [Vec3; 2],
    cuff: f32,
) -> Vec<[Vec3; 3]> {
    let way = (elbow - wrist).normalize_or_zero();
    let end = wrist + way * cuff;
    let point = |i: u32| {
        let p = posed[i as usize];
        let part = figure.parts[i as usize];
        if part.hand(side) || (part == Part::Forearm(side) && (p - end).dot(way) < 0.0) {
            p
        } else {
            end
        }
    };
    figure
        .layers
        .iter()
        .flat_map(|l| &l.triangles)
        .map(|t| t.map(point))
        .filter(|[a, b, c]| a != b && b != c && c != a)
        .collect()
}

#[derive(Debug, Clone)]
pub struct Cup {
    pub(crate) hand: Joint,
    pub(crate) angles: Vec<Angles>,
    pub(crate) field: Field,
}

impl Cup {
    /// A hand coming from the left with its fingers forward can start to
    /// close before it reaches the pistol. A hand crossing the barrel or
    /// swinging over it stays free even when its palm touches the gun.
    pub(crate) fn takes(arm: &Arm, near: Near, ahead: Vec3, held: bool) -> bool {
        let at = near.hook;
        let approaches = at.dot(ahead) < -0.003 && at.length() < REACH && at.y < 0.10;
        if held {
            return at.length() < HOLD.1 || approaches;
        }
        let faces = near.hand.turn * arm.palm_middle.1;
        let forward = near.hand.turn * arm.ahead;
        let soon = at + ahead * 2.0;
        let coming = approaches
            && TRAVEL.contains(&ahead.length())
            && at.x < 0.0
            && faces.x > 0.55
            && soon.distance(Vec3::NEG_Z * 0.05) < AIM;
        (at.length() < HOLD.0 || coming) && faces.x > 0.10 && forward.y > 0.45 && at.z < 0.065
    }

    /// A hand brushing past the barrel stays open and follows the clip.
    /// Keep its clearance along the surface normal only. It never follows a
    /// particular point on the gun, even for one frame.
    pub(crate) fn pass(&self, physique: &Physique, pose: &mut Pose, gun: &Field, near: Near) {
        let [arm, right] = &physique.arms;
        let hangs = pose.global[right.weapon];
        let back = hangs.inverse();
        let palm = back.point(pose.global[arm.hand].point(arm.palm_middle.0));
        let distance = |p: Vec3| gun.at(p).min(self.field.at(p));
        if distance(palm) > 0.16 {
            return;
        }
        if let Some(drive) = &physique.drive {
            drive.drive(pose);
        }
        let nodes: Vec<_> = pose.global.iter().map(|j| back.then(*j).affine()).collect();
        let skin: Vec<_> = arm
            .palm
            .iter()
            .copied()
            .chain(
                arm.fingers
                    .iter()
                    .flat_map(|f| f.skin.iter().map(|t| t.point)),
            )
            .map(|i| physique.figure.place(&nodes, i))
            .collect();
        let closest = |points: &[Vec3], by: Vec3| {
            points
                .iter()
                .map(|&p| (distance(p + by), p + by))
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap_or((1.0, Vec3::ZERO))
        };
        let slope = |p: Vec3| {
            if gun.at(p) < self.field.at(p) {
                gun.slope(p)
            } else {
                self.field.slope(p)
            }
        };
        let (gap, p) = closest(&skin[..arm.flat], Vec3::ZERO);
        let old = gun
            .at(near.hook)
            .min(gun.at(near.hand.at.lerp(near.hook, 0.65)));
        let brush = smooth(0.125, 0.055, old) * smooth(0.12, 0.065, gap);
        let start = -slope(p) * (gap - CLEAR).clamp(0.0, 0.06) * brush;
        let mut by = start;
        let mut point = closest(&skin, by);
        for _ in 0..6 {
            if point.0 >= -PRESS {
                break;
            }
            by += slope(point.1) * (-point.0 - 0.5 * PRESS);
            point = closest(&skin, by);
        }
        // Fingers on both sides of a barrel can push in opposite directions.
        // Try sliding the whole hand clear on the nearest side.
        if point.0 < -2.0 * PRESS {
            let mut best = f32::MAX;
            for way in [Vec3::X * palm.x.signum(), Vec3::Z, Vec3::NEG_Z] {
                let mut shift = start;
                for _ in 0..8 {
                    let (far, _) = closest(&skin, shift);
                    if far > -PRESS {
                        let cost = shift.length() + closest(&skin[..arm.flat], shift).0.max(0.0);
                        if cost < best {
                            best = cost;
                            by = shift;
                        }
                        break;
                    }
                    shift += way * (-far).max(0.004);
                }
            }
        }
        if by != Vec3::ZERO {
            let wrist = pose.at(arm.hand) + hangs.turn * by.clamp_length_max(GIVE);
            move_wrist(arm, pose, wrist, None);
        }
    }
}

impl Physique {
    fn together(&self, gun: &Field, grasp: &Grasp) -> Field {
        let arm = &self.arms[Side::Right.index()];
        let mut pose = Pose::new(&self.skeleton, self.skeleton.rest.clone());
        pose.local[arm.weapon] = grasp.hang;
        close(arm, &mut pose, &self.finger_turns(arm, &grasp.angles), 1.0);
        pose.update();
        if let Some(drive) = &self.drive {
            drive.drive(&mut pose);
        }
        let back = pose.global[arm.weapon].inverse();
        let nodes: Vec<_> = pose.global.iter().map(|j| back.then(*j).affine()).collect();
        let mut skin = Vec::new();
        self.figure.skin(&nodes, &mut skin);
        let joints = [arm.hand, arm.fore].map(|j| back.point(pose.at(j)));
        let mesh = fist((&self.figure, &skin), Side::Right, joints, CUFF);
        gun.with_hand(&mesh)
    }

    /// The palm comes in from the left. The index knuckle belongs just
    /// outside the right middle finger, below the trigger guard.
    pub(crate) fn cup(&self, gun: &Field, grasp: &Grasp) -> Cup {
        let field = self.together(gun, grasp);
        let [arm, right] = &self.arms;
        let hand = self.skeleton.rest_global[arm.hand];
        let (middle, faces) = arm.palm_middle;
        let ahead = (arm.ahead - faces * arm.ahead.dot(faces)).normalize();
        let own = Mat3::from_cols(ahead, faces, ahead.cross(faces));
        let side = Mat3::from_cols(Vec3::Y, Vec3::X, Vec3::NEG_Z);
        let lay = Quat::from_mat3(&(side * own.transpose())).normalize();
        let index = hand
            .inverse()
            .point(self.skeleton.rest_global[arm.fingers[1].joints[0]].at);
        let line = |n: usize| {
            let f = &right.fingers[n];
            f.line(f.place(
                &self.skeleton,
                grasp.hang.inverse(),
                f.turns(grasp.angles[n]),
            ))
        };
        let front = line(2)[1];
        let thumb = line(0)[3];
        let rest = || -> Vec<Affine3A> {
            (self.skeleton.rest_global.iter())
                .map(|j| j.affine())
                .collect()
        };
        let fist = |at: Joint| Fist {
            physique: self,
            arm,
            hand,
            back: at.then(hand.inverse()),
            weapon: &field,
            guard: grasp.guard.as_ref(),
            kind: Kind::Cup,
            well: &[],
            over: None,
        };
        let land = |turn: Quat, aim: Vec3| {
            let mut at = aim - turn * index;
            at.x = -0.11 - (turn * middle).x;
            for _ in 0..24 {
                let far = arm
                    .palm_at
                    .iter()
                    .map(|&p| field.at(at + turn * p))
                    .fold(f32::MAX, f32::min);
                if far.abs() < 0.0002 {
                    break;
                }
                at.x += far.clamp(-0.005, 0.02);
            }
            Joint { at, turn }
        };
        // Rank the places with the fingers bent alike. Close each finger
        // separately on the best few, including the thumb over the index.
        let mut tries = Vec::new();
        for yaw in YAW {
            for pitch in PITCH {
                for roll in ROLL {
                    let turn = Quat::from_rotation_z(-yaw.to_radians())
                        * Quat::from_rotation_x(pitch.to_radians())
                        * Quat::from_rotation_y(roll.to_radians())
                        * lay;
                    for y in ALONG {
                        for z in BELOW {
                            tries.push((turn, y, z));
                        }
                    }
                }
            }
        }
        let mut places = each(tries.len(), |i| {
            let nodes = &mut rest();
            let (turn, y, z) = tries[i];
            let at = land(turn, front + Vec3::new(0.0, y, z));
            let palm = arm.palm_at[..arm.flat]
                .iter()
                .map(|&p| field.at(at.point(p)))
                .fold(f32::MAX, f32::min);
            let (bends, cost) = fist(at).alike(nodes);
            let open = (1.25 - bends[0] - bends[1]).max(0.0);
            let shape = (palm / 0.006).powi(2)
                + (open / 0.25).powi(2)
                + (y / 0.025).powi(2)
                + (z / 0.015).powi(2);
            (cost + shape, at, shape)
        });
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
        let tried = each(places.len().min(10), |i| {
            let nodes = &mut rest();
            let (_, mut at, shape) = places[i];
            let mut angles = fist(at).close(nodes);
            for _ in 0..5 {
                let here = fist(at);
                let more =
                    (here.in_palm(nodes, &angles) - PRESS).max(here.deepest(nodes, &angles) - FITS);
                if more.abs() < 0.0002 {
                    break;
                }
                at.at.x -= more.clamp(-0.002, 0.004);
                fist(at).follow(nodes, &mut angles, 1.0);
            }
            let here = fist(at);
            let f = &arm.fingers[0];
            let tip = f.line(f.place(&self.skeleton, at, f.turns(angles[0])))[3];
            let deep = here
                .deepest(nodes, &angles)
                .max(here.in_palm(nodes, &angles));
            let palm = arm.palm[..arm.flat]
                .iter()
                .map(|&i| field.at(here.back.point(self.figure.place(nodes, i))))
                .fold(f32::MAX, f32::min);
            let cost = shape
                + (palm.max(0.0) / 0.002).powi(2)
                + here.total(nodes, &angles)
                + ((deep - FITS).max(0.0) / 0.00025).powi(2)
                + ((tip.y - thumb.y - 0.035) / 0.02).powi(2)
                + ((tip.z - thumb.z - 0.045) / 0.018).powi(2);
            (cost, at, angles)
        });
        let (_, at, angles) = (tried.into_iter())
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or((0.0, Joint::IDENTITY, Vec::new()));
        Cup {
            hand: at,
            angles,
            field,
        }
    }
}
