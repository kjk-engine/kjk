//! What the correction knows of a body before it moves: its limbs, the
//! points of its soles, arms, palms and fingers, and its inside.

use std::sync::Arc;

use asset_odyssey::model::ModelIr;
use glam::{Quat, Vec3};

use crate::apart::{Rod, rods};
use crate::drive::{Drive, Elbow};
use crate::figure::{Figure, Part, Side};
use crate::finger::Finger;
use crate::marks;
use crate::original::Original;
use crate::pose::{Joint, Pose, Skeleton};
use crate::solid::{Skull, Solid};

/// A point on the skin, held by one joint.
#[derive(Debug, Clone, Copy)]
pub struct Spot {
    pub joint: usize,
    /// In the joint's space.
    pub at: Vec3,
}

#[derive(Debug, Clone)]
pub struct Leg {
    pub thigh: usize,
    pub shin: usize,
    pub foot: usize,
    pub toe: Option<usize>,
    /// Points round the edge of the sole.
    pub sole: Vec<Spot>,
    /// The outermost points of the whole foot, for a foot that lies on its
    /// side or its back.
    pub skin: Vec<Spot>,
    /// From the hip to the ankle with a straight knee (metres).
    pub length: f32,
    /// How high the ankle is over the sole at rest (metres).
    pub ankle: f32,
    /// The way the toes point, in the foot's space.
    pub ahead: Vec3,
    /// The way the knee points, in the shin's space.
    pub knee: Vec3,
    /// The sole's up, in the foot's space and in the toe's.
    pub up: [Vec3; 2],
}

/// A point of an arm that must stay out of the body.
#[derive(Debug, Clone, Copy)]
pub struct Reach {
    pub spot: Spot,
    /// Where it is along the arm: 0 at the shoulder, 1 at the elbow, 2 at
    /// the wrist and beyond.
    pub along: f32,
    /// How much skin is round it (metres).
    pub round: f32,
}

#[derive(Debug, Clone)]
pub struct Arm {
    pub side: Side,
    /// What carries both collarbones, and the collarbone of this arm.
    pub chest: usize,
    pub collar: usize,
    /// The joints from the collar to the hand, and those that carry `reach`.
    pub limb: Arc<[usize]>,
    pub limbs: Arc<[usize]>,
    pub upper: usize,
    pub fore: usize,
    pub hand: usize,
    /// The way that the elbow points when the arm bends, in the upper arm's
    /// space.
    pub behind: Vec3,
    /// The node that a weapon hangs from.
    pub weapon: usize,
    pub reach: Vec<Reach>,
    /// The palm's skin points round the weapon's place (indices of
    /// `Physique::figure`).
    pub palm: Vec<usize>,
    /// Where they are, in the hand's space. The first `flat` are the palm's
    /// own, and the others are on the knuckles.
    pub palm_at: Vec<Vec3>,
    pub flat: usize,
    /// The rest of the hand's inner side, down to the wrist, in the hand's
    /// space. A hilt that lies slanted in the hand passes over it.
    pub heel_at: Vec<Vec3>,
    /// The same as skin points, with those of the hand's back and of the
    /// forearm beside the wrist.
    pub heel: Vec<usize>,
    /// All of its inner side, for a grip that is fitted once.
    pub heel_all: Vec<usize>,
    /// All of the skin of the hand and of the wrist, without the fingers.
    pub back_all: Vec<usize>,
    /// The skin that a bent wrist brings to a hilt: some of the inner side of
    /// the heel and of the wrist.
    pub crease: Vec<usize>,
    /// The middle of the palm and the way it faces, in the hand's space.
    pub palm_middle: (Vec3, Vec3),
    /// The way of the straight fingers, in the hand's space.
    pub ahead: Vec3,
    /// The thumb first, then from the index finger to the little finger.
    pub fingers: Vec<Finger>,
    /// The hand and the wrist as rods, for the other hand (`apart`).
    pub rods: Vec<Rod>,
    /// The turns of their joints in a fist (`clench`).
    pub fist: Vec<[Quat; 2]>,
    /// The same in a hand that lies flat (`lay`).
    pub open: Vec<[Quat; 2]>,
}

/// Some points of the skin that one joint carries.
#[derive(Debug, Clone)]
pub struct Patch {
    pub joint: usize,
    pub points: Vec<usize>,
    /// How far the farthest of them is from the joint (metres).
    pub reach: f32,
}

#[derive(Debug, Clone)]
pub struct Physique {
    pub skeleton: Skeleton,
    pub figure: Figure,
    /// The joint that carries the whole body.
    pub root: usize,
    pub pelvis: usize,
    pub legs: [Leg; 2],
    pub arms: [Arm; 2],
    /// The joint of the neck that hangs from the chest.
    pub neck: Option<usize>,
    /// The skin of everything but the feet and the arms below the shoulders,
    /// for what lies on the floor.
    pub trunk: Vec<Patch>,
    /// The same of the head, which is a model of its own.
    pub head: Vec<Spot>,
    pub solid: Solid,
    /// The bones that no clip moves. The first new bodies have none.
    pub drive: Option<Drive>,
    /// The hinges of its arms, where it has driven bones.
    pub elbows: Vec<Elbow>,
    /// The arms of the body that KOTOR's clips were made for.
    pub original: Option<Original>,
    /// How far the middle of that body's soles is from this body's at rest,
    /// in the foot's space, left and right.
    pub apart: [Vec3; 2],
}

/// What the drawn skin of the new bodies is called, up to the number of its
/// part.
const SKIN: &str = "mhr_body_clothed";

/// The middle of a head over its hook and its size on every side of that
/// (metres).
const HEAD: (Vec3, Vec3) = (Vec3::new(0.0, 0.022, 0.185), Vec3::new(0.088, 0.112, 0.125));

/// The skin of an arm this near to the shoulder joint moves with the trunk
/// (metres).
const SHOULDER: f32 = 0.10;

/// A point of the palm that a finger carries by more than this share moves with
/// the finger.
const WEB: f32 = 0.12;

/// How much the skin of the hand's inner side faces the way that the palm does
/// at least, and how many points of it, of the hand's back and of the wrist are
/// looked at.
const HEEL: (f32, usize) = (-0.2, 100);
/// How far the skin of the wrist goes up the forearm (metres).
const WRIST: f32 = 0.06;

/// One point of the skin stands for all in a cube of this size (metres).
const CELL: f32 = 0.03;
/// How much farther from its joint a bend takes the skin (metres).
const BENT: f32 = 0.04;

/// The meshes of the new bodies that are drawn.
pub fn drawn(mesh: &str) -> bool {
    let mesh = mesh.to_ascii_lowercase();
    mesh.starts_with(SKIN) || mesh.contains("underwear")
}

/// Whether the model is one of the new bodies. Every other body moves as its
/// clips say.
pub fn is_new(ir: &ModelIr) -> bool {
    ir.nodes.iter().any(|n| n.name.eq_ignore_ascii_case(SKIN))
}

/// At most `most` of `items`, spread evenly.
fn some<T: Copy>(items: &[T], most: usize) -> Vec<T> {
    let step = items.len().div_ceil(most.max(1)).max(1);
    items.iter().copied().step_by(step).collect()
}

/// `count` directions, spread evenly.
fn ways(count: usize) -> Vec<Vec3> {
    (0..count)
        .map(|i| {
            let z = 1.0 - (i as f32 + 0.5) / (count as f32 / 2.0);
            let turn = i as f32 * 2.399_963;
            let r = (1.0 - z * z).sqrt();
            Vec3::new(r * turn.cos(), r * turn.sin(), z)
        })
        .collect()
}

/// The points of `from` that reach farthest in `ways` directions.
fn outermost(from: &[usize], rest: &[Vec3], ways: &[Vec3]) -> Vec<usize> {
    let mut found: Vec<usize> = Vec::new();
    for way in ways {
        let far = |&&i: &&usize| rest[i].dot(*way);
        if let Some(&best) = from.iter().max_by(|a, b| far(a).total_cmp(&far(b)))
            && !found.contains(&best)
        {
            found.push(best);
        }
    }
    found
}

impl Physique {
    /// `None` for a body that is not one of the new ones.
    pub fn of(ir: &ModelIr) -> Option<Physique> {
        if !is_new(ir) {
            return None;
        }
        let skeleton = Skeleton::of(ir);
        let figure = Figure::new(ir.clone(), drawn);
        let rest = &figure.rest;
        let skin: Vec<usize> = (figure.layers.iter())
            .filter(|l| l.name.to_ascii_lowercase().starts_with(SKIN))
            .flat_map(|l| l.points.clone())
            .collect();
        let of = |wanted: &dyn Fn(Part) -> bool| -> Vec<usize> {
            skin.iter()
                .copied()
                .filter(|&i| wanted(figure.parts[i]))
                .collect()
        };
        let spot = |i: usize, joint: usize| Spot {
            joint,
            at: skeleton.rest_global[joint].inverse().point(rest[i]),
        };
        let place = |joint: usize| skeleton.rest_global[joint].at;
        let named = |side: Side, part: &str| skeleton.joint(&format!("{}{part}", side.letter()));

        let leg = |side: Side| -> Option<Leg> {
            let (thigh, shin, foot) = (
                named(side, "thigh_g")?,
                named(side, "shin_g")?,
                named(side, "foot_g")?,
            );
            let toe = named(side, "foott_g");
            let points = of(&|p| p == Part::Foot(side));
            let low = points.iter().map(|&i| rest[i].z).fold(f32::MAX, f32::min);
            let sole: Vec<usize> = points
                .into_iter()
                .filter(|&i| rest[i].z < low + 0.012)
                .collect();
            let middle = sole.iter().map(|&i| rest[i]).sum::<Vec3>() / sole.len().max(1) as f32;
            let ahead = (middle - place(foot)).with_z(0.0).try_normalize()?;
            let across = Vec3::new(ahead.y, -ahead.x, 0.0);
            // The edge of the sole all round, and what is lowest.
            let ways: Vec<Vec3> = (0..10)
                .map(|i| {
                    let turn = i as f32 / 10.0 * std::f32::consts::TAU;
                    ahead * turn.cos() + across * turn.sin()
                })
                .collect();
            let mut edge = outermost(&sole, rest, &ways);
            // The balls of the big and the little toe carry a foot that
            // stands on its toes.
            let along = |i: usize| (rest[i] - place(foot)).dot(ahead);
            let long = sole.iter().map(|&i| along(i)).fold(0.0, f32::max);
            let ball: Vec<usize> = (sole.iter().copied())
                .filter(|&i| (0.55..0.75).contains(&(along(i) / long.max(1e-3))))
                .collect();
            for i in outermost(&ball, rest, &[across, -across, Vec3::NEG_Z]) {
                if !edge.contains(&i) {
                    edge.push(i);
                }
            }
            let back = |joint: usize, v: Vec3| skeleton.rest_global[joint].turn.inverse() * v;
            let skin = outermost(&of(&|p| p == Part::Foot(side)), rest, &self::ways(24));
            Some(Leg {
                skin: (skin.into_iter())
                    .map(|i| {
                        let on_toe = toe.filter(|&t| (rest[i] - place(t)).dot(ahead) > 0.01);
                        spot(i, on_toe.unwrap_or(foot))
                    })
                    .collect(),
                thigh,
                shin,
                foot,
                toe,
                sole: (edge.into_iter())
                    .map(|i| {
                        // The toes bend at the ball.
                        let on_toe = toe.filter(|&t| (rest[i] - place(t)).dot(ahead) > 0.01);
                        spot(i, on_toe.unwrap_or(foot))
                    })
                    .collect(),
                length: place(thigh).distance(place(shin)) + place(shin).distance(place(foot)),
                ankle: place(foot).z - low,
                ahead: back(foot, ahead),
                knee: back(shin, ahead),
                up: [back(foot, Vec3::Z), back(toe.unwrap_or(foot), Vec3::Z)],
            })
        };
        let normals = {
            let nodes = figure.rest_nodes();
            let mut normals = Vec::new();
            figure.normals(&nodes, &mut normals);
            normals
        };
        let arm = |side: Side| -> Option<Arm> {
            let (upper, fore, hand) = (
                named(side, "bicep_g")?,
                named(side, "forearm_g")?,
                named(side, "hand_g")?,
            );
            let weapon = named(side, "hand")?;
            let (shoulder, elbow, wrist) = (place(upper), place(fore), place(hand));
            let long = [shoulder.distance(elbow), elbow.distance(wrist)];
            let mut reach = Vec::new();
            let line = |from: Vec3,
                        to: Vec3,
                        joint: usize,
                        part: Part,
                        shares: &[f32],
                        base: f32,
                        reach: &mut Vec<Reach>| {
                let way = (to - from).normalize_or_zero();
                let points = of(&|p| p == part);
                let across = way.any_orthonormal_vector();
                let up = way.cross(across);
                for &share in shares {
                    let middle = from.lerp(to, share);
                    let ring: Vec<usize> = (points.iter().copied())
                        .filter(|&i| (rest[i] - middle).dot(way).abs() < 0.015)
                        .collect();
                    let ways: Vec<Vec3> = (0..8)
                        .map(|i| {
                            let turn = i as f32 / 8.0 * std::f32::consts::TAU;
                            across * turn.cos() + up * turn.sin()
                        })
                        .collect();
                    reach.extend(outermost(&ring, rest, &ways).into_iter().map(|i| Reach {
                        spot: spot(i, joint),
                        along: base + share,
                        round: 0.0,
                    }));
                }
            };
            line(
                shoulder,
                elbow,
                upper,
                Part::UpperArm(side),
                &[0.42, 0.56, 0.7, 0.88],
                0.0,
                &mut reach,
            );
            line(
                elbow,
                wrist,
                fore,
                Part::Forearm(side),
                &[0.1, 0.35, 0.6, 0.85],
                1.0,
                &mut reach,
            );
            let ways: Vec<Vec3> = (0..14)
                .map(|i| {
                    let z = 1.0 - (i as f32 + 0.5) / 7.0;
                    let turn = i as f32 * 2.399_963;
                    let r = (1.0 - z * z).sqrt();
                    Vec3::new(r * turn.cos(), r * turn.sin(), z)
                })
                .collect();
            for i in outermost(&of(&|p| p == Part::Hand(side)), rest, &ways) {
                reach.push(Reach {
                    spot: spot(i, hand),
                    along: 2.0,
                    round: 0.0,
                });
            }
            let middle = place(weapon);
            let palm: Vec<usize> = of(&|p| p == Part::Hand(side))
                .into_iter()
                .filter(|&i| {
                    let to = middle - rest[i];
                    to.length() < 0.055 && to.dot(normals[i]) > 0.0
                })
                .collect();
            let count = palm.len().max(1) as f32;
            let palm_at = palm.iter().map(|&i| rest[i]).sum::<Vec3>() / count;
            let faces = palm
                .iter()
                .map(|&i| normals[i])
                .sum::<Vec3>()
                .normalize_or(Vec3::Y);
            let back = skeleton.rest_global[hand].inverse();
            // The straight fingers lie in line with the middle one's knuckle.
            let knuckle = named(side, "bfngrb_g")?;
            let letters = [None, Some('a'), Some('b'), Some('c'), Some('d')];
            // The four knuckles lie in a row, which they bend about.
            let own = |joint: usize| back.point(place(joint));
            let forward = own(knuckle).normalize_or(Vec3::Y);
            let line = own(named(side, "afngrb_g")?) - own(named(side, "dfngrb_g")?);
            let line = line.reject_from_normalized(forward).normalize_or(Vec3::X);
            let row = [
                forward,
                line * line.dot(forward.cross(back.turn * faces)).signum(),
            ];
            let mut fingers = Vec::new();
            for (number, letter) in letters.into_iter().enumerate() {
                let stem = letter.map_or("thumb".to_string(), |l| format!("{l}fngr"));
                let joints = [
                    named(side, &format!("{stem}b_g"))?,
                    named(side, &format!("{stem}t_g"))?,
                ];
                let last = named(side, &format!("hlp_finger{number}_g"));
                let points: Vec<(usize, Vec3)> = (of(&|p| p == Part::Finger(side, number as u8))
                    .into_iter())
                .map(|i| (i, normals[i]))
                .collect();
                // The thumb's inner side looks at what the hand holds.
                let [low, high] = joints.map(place);
                let inner = if number == 0 {
                    let way = (high - low).normalize_or_zero();
                    let to = middle - low.lerp(high, 0.7);
                    (to - way * to.dot(way)).normalize_or(faces)
                } else {
                    faces
                };
                let ahead = if number == 0 {
                    high - low
                } else {
                    place(knuckle) - place(hand)
                };
                let web: Vec<usize> = (palm.iter().copied())
                    .filter(|&i| {
                        let share: f32 = (figure.carriers(i))
                            .filter(|(node, ..)| joints.contains(node) || last == Some(*node))
                            .map(|(_, share, _)| share)
                            .sum();
                        share > WEB
                    })
                    .collect();
                fingers.push(Finger::new(
                    (&figure, &skeleton),
                    (joints, last, hand),
                    (&points, &web),
                    (
                        ahead.normalize_or(Vec3::Y),
                        inner,
                        (number > 0).then_some(row),
                    ),
                ));
                // The tip, the farthest point of the finger's skin.
                let own: Vec<usize> = points.iter().map(|p| p.0).collect();
                let out = (high - low).normalize_or(Vec3::Y);
                for i in outermost(&own, rest, &[out]) {
                    reach.push(Reach {
                        spot: spot(i, last.unwrap_or(joints[1])),
                        along: 2.0,
                        round: 0.0,
                    });
                }
                // The joints stay out of the body too.
                for joint in joints {
                    reach.push(Reach {
                        spot: Spot {
                            joint,
                            at: Vec3::ZERO,
                        },
                        along: 2.0,
                        round: 0.008,
                    });
                }
            }
            Finger::nestle(&mut fingers, &skeleton, skeleton.rest_global[hand]);
            // The skin over the knuckles hardly moves, so it lies on a grip as
            // the palm does.
            let mut palm = some(&palm, 240);
            let flat = palm.len();
            for finger in fingers.iter().skip(1) {
                let knuckle = place(finger.joints[0]);
                palm.extend(
                    finger
                        .skin
                        .iter()
                        .filter(|t| rest[t.point].distance(knuckle) < 0.016)
                        .map(|t| t.point),
                );
            }
            let (inner, outer): (Vec<usize>, Vec<usize>) = of(&|p| p == Part::Hand(side))
                .into_iter()
                .filter(|i| !palm.contains(i))
                .partition(|&i| normals[i].dot(faces) > HEEL.0);
            let heel = some(&inner, HEEL.1);
            let heel_at = heel.iter().map(|&i| back.point(rest[i])).collect();
            let wrist_skin: Vec<usize> = of(&|p| p == Part::Forearm(side))
                .into_iter()
                .filter(|&i| rest[i].distance(wrist) < WRIST)
                .collect();
            let back_all = [&outer[..], &wrist_skin[..]].concat();
            let wrist_skin = some(&wrist_skin, HEEL.1);
            let crease = (heel.iter().chain(&wrist_skin).copied())
                .filter(|&i| normals[i].dot(faces) > HEEL.0)
                .collect();
            let heel = [heel, some(&outer, HEEL.1), wrist_skin].concat();
            debug_assert!(long[0] > 0.0 && long[1] > 0.0);
            let collar = skeleton.parents[upper]?;
            let reached: Vec<usize> = reach.iter().map(|r| r.spot.joint).chain([hand]).collect();
            // An elbow bends forward, so it points straight back.
            let along = (place(fore) - place(upper)).normalize_or(Vec3::NEG_Z);
            let straight = Vec3::NEG_Y.reject_from_normalized(along);
            Some(Arm {
                side,
                behind: skeleton.rest_global[upper].turn.inverse() * straight.normalize_or(Vec3::X),
                chest: skeleton.joint("torsoupr_g")?,
                collar,
                limb: skeleton.limb(collar, &[hand]),
                limbs: skeleton.limb(collar, &reached),
                upper,
                fore,
                hand,
                weapon,
                reach,
                palm_middle: (back.point(palm_at), back.turn * faces),
                flat,
                palm_at: palm.iter().map(|&i| back.point(rest[i])).collect(),
                palm,
                heel_at,
                heel,
                heel_all: inner,
                back_all,
                crease,
                ahead: back.turn * (place(knuckle) - place(hand)).normalize_or(Vec3::Y),
                open: (fingers.iter().enumerate())
                    .map(|(number, finger)| finger.flat(number))
                    .collect(),
                rods: rods((&figure, &skeleton), side, [fore, hand], (&fingers, faces)),
                fingers,
                fist: Vec::new(),
            })
        };
        let pelvis = skeleton.joint("pelvis_g")?;
        // The trunk bends, so each joint of it has its own outermost points.
        let carrier = |i: usize| {
            let mut joint = usize::from(figure.carrier[i]);
            while crate::solid::helper(&skeleton.names[joint]) {
                joint = skeleton.parents[joint].unwrap_or(joint);
            }
            joint
        };
        let shoulders = Side::BOTH.map(|s| named(s, "bicep_g").map_or(Vec3::MAX, place));
        let mut carried: std::collections::BTreeMap<usize, Vec<usize>> =
            std::collections::BTreeMap::new();
        // The clothes over it lie on the floor too.
        for (i, at) in rest.iter().enumerate() {
            if !matches!(
                figure.parts[i],
                Part::Torso | Part::Head | Part::Thigh(_) | Part::Shin(_) | Part::UpperArm(_)
            ) {
                continue;
            }
            let far = shoulders
                .iter()
                .map(|s| s.distance(*at))
                .fold(f32::MAX, f32::min);
            if figure.parts[i].arm().is_none() || far < SHOULDER {
                carried.entry(carrier(i)).or_default().push(i);
            }
        }
        let trunk = (carried.into_iter())
            .map(|(joint, points)| {
                let mut cells = std::collections::BTreeSet::new();
                let points: Vec<usize> = (points.into_iter())
                    .filter(|&i| {
                        cells.insert((rest[i] / CELL).floor().to_array().map(|n| n as i32))
                    })
                    .collect();
                let reach = points
                    .iter()
                    .map(|&i| rest[i].distance(place(joint)))
                    .fold(0.0, f32::max);
                Patch {
                    joint,
                    points,
                    reach,
                }
            })
            .collect();
        // The head is a model of its own, which hangs from its hook.
        let head = skeleton.joint("headhook").map_or_else(Vec::new, |joint| {
            let hook = skeleton.rest_global[joint];
            let at = |way: Vec3| hook.inverse().point(hook.at + HEAD.0 + way * HEAD.1);
            ways(40)
                .into_iter()
                .map(|way| Spot { joint, at: at(way) })
                .collect()
        });
        let legs = [leg(Side::Left)?, leg(Side::Right)?];
        let arms = [arm(Side::Left)?, arm(Side::Right)?];
        let skull = skeleton.joint("headhook").map(|hook| Skull {
            hook,
            rest: skeleton.rest_global[hook],
            middle: skeleton.rest_global[hook].at + HEAD.0,
            size: HEAD.1,
        });
        let solid = Solid::new(&figure, &skeleton, skull);
        let drive = Drive::of(&skeleton);
        let original = Original::of(ir, &skeleton);
        let chest = Some(arms[0].chest);
        let mut neck = skeleton.joint("headhook");
        while let Some(joint) = neck.filter(|&n| skeleton.parents[n] != chest) {
            neck = skeleton.parents[joint];
        }
        let mut physique = Physique {
            apart: (original.as_ref())
                .map_or([Vec3::ZERO; 2], |o| marks::apart(o, &legs, &skeleton)),
            root: skeleton.parents[pelvis]?,
            pelvis,
            legs,
            arms,
            neck,
            trunk,
            head,
            solid,
            elbows: drive.as_ref().map_or_else(Vec::new, Drive::elbows),
            drive,
            original,
            figure,
            skeleton,
        };
        for side in Side::BOTH {
            let angles = crate::clench::fist(&physique, side);
            let arm = &physique.arms[side.index()];
            physique.arms[side.index()].fist = physique.finger_turns(arm, &angles);
        }
        Some(physique)
    }

    /// The height of the lowest point of the trunk, the head, the thighs and
    /// the shins.
    pub fn lowest(&self, pose: &Pose) -> f32 {
        let mut pose = pose.clone();
        if let Some(drive) = &self.drive {
            drive.drive(&mut pose);
        }
        let mut low = (self.head.iter())
            .map(|&s| Physique::spot(&pose.global, s).z)
            .fold(f32::MAX, f32::min);
        for patch in &self.trunk {
            if pose.at(patch.joint).z - patch.reach - BENT < low {
                low = (patch.points.iter())
                    .map(|&i| self.figure.skin_at(i, &pose.global).z)
                    .fold(low, f32::min);
            }
        }
        low
    }

    /// Where a spot is with the joints at `global`.
    pub fn spot(global: &[Joint], spot: Spot) -> Vec3 {
        global[spot.joint].point(spot.at)
    }
}
