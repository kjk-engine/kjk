//! The left hand under the front of a long gun.
//!
//! `Physique::support` fits the hand to the gun once, at some places along
//! the barrel. `second` takes the place that is nearest to the clip's.

use glam::{Affine3A, Quat, Vec3};

use crate::figure::Side;
use crate::finger::{Angles, PRESS};
use crate::grip::{Fist, Kind};
use crate::guard::Guard;
use crate::hold::FITS;
use crate::near::Field;
use crate::original::Near;
use crate::physique::Physique;
use crate::pose::Joint;
use crate::spread::each;

/// How far apart the fitted places are, and how far they go to both sides of
/// the clip's (metres).
const STEP: f32 = 0.03;
const REACH: i32 = 4;
/// How often the way between two places is halved at most.
const FINER: usize = 3;
/// Half the width of the hand, and its room off the opening round the
/// trigger and off the first hand (metres).
const HALF: f32 = 0.045;
const FIRST: f32 = 0.09;
/// How far the palm turns about the barrel, from lying under it towards the
/// left side, and how far the fingers turn towards the muzzle (degrees).
const ROLLS: [f32; 6] = [-20.0, 0.0, 20.0, 40.0, 60.0, 80.0];
const YAWS: [f32; 4] = [0.0, 20.0, 40.0, 60.0];
/// How far a wrist bends before it costs, and by how much more it costs one
/// (degrees).
const WRIST: (f32, f32) = (30.0, 20.0);
/// A gap between the palm and the gun that costs one (metres).
const PALM: f32 = 0.008;
/// A turn away from the clip's that costs one (degrees).
const CLIP: f32 = 45.0;

/// The hand at one place along the barrel, in the gun's space.
#[derive(Debug, Clone)]
struct Place {
    along: f32,
    hand: Joint,
    angles: Vec<Angles>,
}

impl Place {
    /// The hand on its way from this place to `next`, `part` of it done.
    fn towards(&self, next: &Place, part: f32) -> Place {
        let (a, b) = (self, next);
        Place {
            along: a.along + (b.along - a.along) * part,
            hand: Joint {
                at: a.hand.at.lerp(b.hand.at, part),
                turn: a.hand.turn.slerp(b.hand.turn, part).normalize(),
            },
            angles: (a.angles.iter().zip(&b.angles))
                .map(|(a, b)| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * part))
                .collect(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Support {
    places: Vec<Place>,
}

impl Support {
    /// The hand and its fingers, as near to `along` as the gun can be held.
    pub fn at(&self, along: f32) -> (f32, Joint, Vec<Angles>) {
        let last = &self.places[self.places.len() - 1];
        let along = along.clamp(self.places[0].along, last.along);
        let next = self
            .places
            .iter()
            .position(|p| p.along >= along)
            .unwrap_or(self.places.len() - 1);
        let (a, b) = (&self.places[next.saturating_sub(1)], &self.places[next]);
        let part = ((along - a.along) / (b.along - a.along).max(1e-4)).clamp(0.0, 1.0);
        let Place { hand, angles, .. } = a.towards(b, part);
        (along, hand, angles)
    }

    /// The part of the barrel that it covers (metres).
    pub fn range(&self) -> [f32; 2] {
        [
            self.places[0].along,
            self.places[self.places.len() - 1].along,
        ]
    }
}

impl Physique {
    /// Fits the left hand under `gun`. `near` is where a clip that aims the
    /// gun has the hand, and `elbow` the elbow, in the gun's space.
    pub fn support(&self, gun: &Field, near: Near, elbow: Vec3) -> Option<Support> {
        let arm = &self.arms[Side::Left.index()];
        let hand = self.skeleton.rest_global[arm.hand];
        let (middle, faces) = arm.palm_middle;
        let ahead = (arm.ahead - faces * arm.ahead.dot(faces)).normalize();
        // The hand's own axes: the fingers' way, the palm's way and the
        // way from the little finger to the index finger.
        let own = glam::Mat3::from_cols(ahead, faces, ahead.cross(faces));
        // Palm up and the fingers to the right, so the index finger is in
        // front.
        let under = glam::Mat3::from_cols(Vec3::X, Vec3::Z, Vec3::X.cross(Vec3::Z));
        let lay = Quat::from_mat3(&(under * own.transpose())).normalize();

        let guard = Guard::of(gun);
        let front = guard.as_ref().map_or(0.0, Guard::front).max(FIRST - HALF) + HALF;
        let shaft = |y: f32| {
            // The gun's lowest and highest solid point over its middle line.
            let solid: Vec<f32> = (-60..60)
                .map(|i| i as f32 * 0.003)
                .filter(|&z| gun.at(Vec3::new(0.0, y, z)) < 0.0)
                .collect();
            Some((*solid.first()?, *solid.last()?))
        };
        let stations: Vec<f32> = (-REACH..=REACH)
            .map(|i| near.hook.y.max(front) + i as f32 * STEP)
            .filter(|&y| y >= front - 1e-3)
            .filter(|&y| {
                [-0.8, 0.0, 0.8]
                    .iter()
                    .all(|part| shaft(y + part * HALF).is_some())
            })
            .collect();
        if stations.is_empty() {
            return None;
        }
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
            weapon: gun,
            guard: None,
            kind: Kind::Support,
            well: &[],
            over: None,
        };
        // The hand comes the way that its palm faces until it touches, or is
        // `swell` short of that.
        let land = |turn: Quat, y: f32, swell: f32| -> Joint {
            let (low, high) = shaft(y).unwrap_or((0.0, 0.0));
            let way = turn * faces;
            // The front of a gun is lower than its receiver.
            let core = Vec3::new(0.0, y, low + (0.5 * (high - low)).min(0.025));
            let mut at = core - way * 0.12 - turn * middle;
            for _ in 0..40 {
                let near = arm
                    .palm_at
                    .iter()
                    .map(|&p| gun.at(at + turn * p))
                    .fold(f32::MAX, f32::min);
                let step = near + PRESS - swell;
                if step.abs() < 2e-4 {
                    break;
                }
                at += way * step.clamp(-0.01, 0.02);
            }
            Joint { at, turn }
        };
        // One turn for all places, so the hand slides without turning.
        let turns: Vec<Quat> = (ROLLS.iter())
            .flat_map(|roll| YAWS.map(|yaw| (roll, yaw)))
            .map(|(roll, yaw)| {
                Quat::from_rotation_y(roll.to_radians())
                    * Quat::from_rotation_z(yaw.to_radians())
                    * lay
            })
            .collect();
        let costs = each(turns.len(), |i| {
            let nodes = &mut rest();
            let turn = turns[i];
            let mut cost = 0.0;
            for &y in stations.iter().step_by(2) {
                let at = land(turn, y, 0.0);
                let fore = (at.at - elbow).normalize_or(Vec3::Y);
                let bent = (turn * arm.ahead).angle_between(fore).to_degrees();
                let away = turn.angle_between(near.hand.turn).to_degrees();
                let palm = arm.palm_at[..arm.flat]
                    .iter()
                    .map(|&p| gun.at(at.point(p)))
                    .fold(f32::MAX, f32::min);
                cost += (palm / PALM).max(0.0).powi(2) * 4.0
                    + fist(at).alike(nodes).1
                    + 4.0 * ((bent - WRIST.0) / WRIST.1).max(0.0).powi(2)
                    + 4.0 * (away / CLIP).powi(2);
            }
            cost
        });
        let (turn, _) = (turns.into_iter().zip(costs)).min_by(|a, b| a.1.total_cmp(&b.1))?;
        let mut nodes = rest();
        let mut fit = |y: f32, start: Option<&Place>| -> Place {
            let mut at = land(turn, y, 0.0);
            let mut angles = match start {
                Some(start) => start.angles.clone(),
                None => fist(at).close(&mut nodes),
            };
            // The closed fingers press the palm out.
            let mut swell = 0.0;
            for _ in 0..3 {
                for _ in 0..3 {
                    fist(at).follow(&mut nodes, &mut angles, 1.0);
                }
                swell += fist(at).in_palm(&mut nodes, &angles) - PRESS;
                at = land(turn, y, swell);
            }
            for _ in 0..2 {
                fist(at).follow(&mut nodes, &mut angles, 1.0);
                swell += fist(at).in_palm(&mut nodes, &angles) - PRESS;
                at = land(turn, y, swell);
            }
            // A finger that is still in the gun looks for another way round it.
            // Then the palm gives way.
            for i in 0..4 {
                let deep = fist(at).deepest(&mut nodes, &angles);
                if deep <= FITS {
                    break;
                }
                if i == 0 {
                    let other = fist(at).close(&mut nodes);
                    if fist(at).deepest(&mut nodes, &other) < deep {
                        angles = other;
                    }
                    continue;
                }
                swell += (deep - FITS).min(0.004);
                at = land(turn, y, swell);
                fist(at).follow(&mut nodes, &mut angles, 1.0);
            }
            Place {
                along: y,
                hand: at,
                angles,
            }
        };
        let mut places: Vec<Place> = Vec::new();
        for y in stations {
            let next = fit(y, places.last());
            places.push(next);
        }
        // The hand slides from place to place. Where a finger would go through
        // an edge of the gun on the way, there are more places.
        for _ in 0..FINER {
            let mut finer: Vec<Place> = Vec::new();
            for next in places {
                if let Some(last) = finer.last() {
                    let between = last.towards(&next, 0.5);
                    let mut nodes = rest();
                    if fist(between.hand).deepest(&mut nodes, &between.angles) > FITS {
                        let fitted = fit(between.along, Some(last));
                        finer.push(fitted);
                    }
                }
                finer.push(next);
            }
            places = finer;
        }
        Some(Support { places })
    }
}
