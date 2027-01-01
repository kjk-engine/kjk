//! A body as the checks see it: which of its points are soles, palms,
//! fingers and arms, and what one posed moment of it measures.

use body_motion::finger::apart;
use glam::{Affine3A, Quat, Vec3};

use crate::checks::Check;
use crate::figure::{Figure, Part, Side};
use crate::holes::{self, Looked};
use crate::near::{Surface, nearest_on};
use crate::weapon::Weapon;

/// The joints whose turns and places are followed from frame to frame, by
/// KOTOR's node and Jedi Academy's bone.
pub const JOINTS: [(&str, &str); 16] = [
    ("pelvis_g", "pelvis"),
    ("torsoupr_g", "thoracic"),
    ("neck_g", "cervical"),
    ("lbicep_g", "lhumerus"),
    ("lforearm_g", "lradius"),
    ("lhand_g", "lhand"),
    ("rbicep_g", "rhumerus"),
    ("rforearm_g", "rradius"),
    ("rhand_g", "rhand"),
    ("lthigh_g", "lfemurYZ"),
    ("lshin_g", "ltibia"),
    ("lfoot_g", "ltalus"),
    ("rthigh_g", "rfemurYZ"),
    ("rshin_g", "rtibia"),
    ("rfoot_g", "rtalus"),
    ("rcollar_g", "rclavical"),
];

/// Wrists that are farther apart than this do not touch (metres), and how much
/// of each forearm counts with its hand.
const CROSS: f32 = 0.45;
const CROSS_CUFF: f32 = 0.20;

/// The chest in `JOINTS`, and the left and the right hand.
pub const CHEST: usize = 1;
pub const HANDS: [usize; 2] = [5, 8];

/// A ring of points round a limb: eight pairs that lie across from each
/// other, and how far apart each pair is at rest.
struct Ring {
    name: String,
    /// Whether it lies at the knee, where a real leg narrows too.
    knee: bool,
    pairs: Vec<(u32, u32)>,
    rest: f32,
}

/// The clothes, and the drawn skin near them.
#[derive(Default)]
struct Cloth {
    /// The triangles that face away from the body.
    outer: Vec<[u32; 3]>,
    /// For each side of each triangle, whether the cloth ends there.
    ends: Vec<[bool; 3]>,
    /// Each covered skin point, and the triangle that lies over it at rest.
    skin: Vec<(u32, u32)>,
    /// Points of the clothes, the skin under each, and how far they are apart
    /// at rest along the skin's normal.
    pairs: Vec<(u32, u32, f32)>,
}

/// Skin through the clothes counts when a camera sees this much of it (cm²).
const SHOWS: f32 = 1.0;
/// How far the skin of the wrist goes up the forearm (metres).
const WRIST: f32 = 0.06;
/// The tags of what the left and the right arm may not go into, which is the
/// body and the other arm down to its wrist, and of what a blade in each hand
/// may not.
const ARMS: [u8; 2] = [1, 8];
const BLADES: [u8; 2] = [2, 4];
/// Points within this distance of each other become one (metres).
const COARSE: f32 = 0.025;
/// The sides of the cells that the body's and the clothes' triangles lie in
/// (metres).
const SOLID_CELL: f32 = 0.07;
const CLOTH_CELL: f32 = 0.02;

/// The figure's triangles, with fewer of them on a fine mesh. Points that
/// share a cell of a grid become the one of them nearest to their middle.
fn solid(figure: &Figure, rest: &[Vec3]) -> Vec<[u32; 3]> {
    let all: Vec<[u32; 3]> = figure
        .layers
        .iter()
        .flat_map(|l| l.triangles.iter().copied())
        .collect();
    if all.len() < 6000 {
        return all;
    }
    let cell = |i: usize| (rest[i] / COARSE).floor().as_ivec3();
    let mut cells: std::collections::HashMap<glam::IVec3, Vec<u32>> =
        std::collections::HashMap::new();
    for i in 0..rest.len() {
        cells.entry(cell(i)).or_default().push(i as u32);
    }
    let one: std::collections::HashMap<glam::IVec3, u32> = cells
        .into_iter()
        .map(|(cell, points)| {
            let middle = round(&points, rest).0;
            let far = |i: &u32| rest[*i as usize].distance_squared(middle);
            let best = points
                .iter()
                .copied()
                .min_by(|a, b| far(a).total_cmp(&far(b)).then(a.cmp(b)));
            (cell, best.unwrap_or(0))
        })
        .collect();
    let mut seen = std::collections::BTreeSet::new();
    all.into_iter()
        .map(|t| t.map(|i| one[&cell(i as usize)]))
        .filter(|[a, b, c]| a != b && b != c && a != c)
        .filter(|t| seen.insert(*t))
        .collect()
}

pub struct Subject {
    pub figure: Figure,
    /// Takes the figure's space into the game's: metres, the floor at 0,
    /// the front along +Y.
    pub axes: Affine3A,
    /// Where each node's joint is in the node's own space. Jedi Academy's
    /// bones move the points of the base pose, so theirs is not at 0.
    pub joint_at: Vec<Vec3>,
    joints: Vec<Option<usize>>,
    /// The sole of each foot: the heel's points, then the ball's.
    soles: [[Vec<u32>; 2]; 2],
    feet: [Vec<u32>; 2],
    arms: [Vec<u32>; 2],
    palms: [Vec<u32>; 2],
    /// The other points of each hand that are not on a finger, on its inner
    /// side and on its back, and the skin of the forearm beside the wrist.
    others: [[Vec<u32>; 3]; 2],
    fingers: [[Vec<u32>; 5]; 2],
    /// The last bone of each finger.
    tips: [[Vec<u32>; 5]; 2],
    /// Points of each hand, its fingers and its wrist.
    hands: [Vec<u32>; 2],
    /// The way out of each palm, in the hand's space.
    palm_ways: [Vec3; 2],
    /// The way that the straight fingers point, in the hand's space.
    ahead: [Vec3; 2],
    /// The skin and the cloth with fewer triangles, for the depths. The tag
    /// of a triangle says what may not go into it: `ARMS` for each arm, and
    /// one bit for the blade of each hand.
    solid: Vec<([u32; 3], u8)>,
    pub weapon_nodes: [Option<usize>; 2],
    rings: Vec<Ring>,
    cloth: Cloth,
    /// What cameras see of the body.
    pub looked: Option<Looked>,
}

/// What a hand has round its weapon (metres, below 0 inside the weapon).
#[derive(Debug, Clone, Copy, Default)]
pub struct Hold {
    /// The palm's nearest point.
    pub palm: f32,
    /// Each finger's nearest point, the thumb first.
    pub fingers: [f32; 5],
    /// The same for the ends of the fingers.
    pub tips: [f32; 5],
    /// The nearest point of the heel of the hand, of its back, and of the
    /// wrist.
    pub rest: [f32; 3],
    /// How far the palm is turned away from the weapon (degrees).
    pub away: f32,
}

impl Hold {
    /// How near the hand is to the weapon, whatever side of it that is.
    pub fn near(&self) -> f32 {
        self.fingers.iter().copied().fold(self.palm, f32::min)
    }
}

/// One posed moment.
#[derive(Debug, Clone, Default)]
pub struct Moment {
    /// The middle of each sole's heel and ball.
    pub soles: [[Vec3; 2]; 2],
    /// The lowest point of each.
    pub sole_low: [[f32; 2]; 2],
    pub foot_low: [f32; 2],
    /// The lowest point of the whole body, and which one that is.
    pub low: f32,
    pub low_at: usize,
    pub joints: Vec<(Vec3, Quat)>,
    /// How deep each arm goes into the body.
    pub arm_in: [f32; 2],
    /// The arm's point that is deepest.
    pub arm_at: [usize; 2],
    /// The point of the body's skin that lies nearest to that one.
    pub arm_into: [usize; 2],
    /// How deep a blade goes into the body or the other arm.
    pub blade_in: f32,
    /// How deep a hilt or a gun goes into them.
    pub weapon_in: f32,
    /// How deep the hands and the wrists go into each other.
    pub crossed: f32,
    /// How far each wrist is bent (degrees).
    pub bent: [f32; 2],
    /// How each hand holds the weapon that hangs from it.
    pub holds: [Option<Hold>; 2],
    /// How the left hand holds the right hand's weapon.
    pub second: Option<Hold>,
    /// The narrowest ring against its size at rest, and which it is: away
    /// from the knees, and at each knee.
    pub rings: [(f32, usize); 3],
    /// How far skin comes out of the cloth over it.
    pub bare: f32,
    /// How much farther the clothes stand off the skin than at rest, and
    /// where.
    pub loose: f32,
    pub loose_at: usize,
    /// The skin point that comes out farthest.
    pub bare_at: usize,
}

fn round(points: &[u32], posed: &[Vec3]) -> (Vec3, f32) {
    let mut sum = Vec3::ZERO;
    let mut low = f32::MAX;
    for &i in points {
        let p = posed[i as usize];
        sum += p;
        low = low.min(p.z);
    }
    (sum / points.len().max(1) as f32, low)
}

impl Subject {
    pub fn new(figure: Figure, axes: Affine3A, joint_at: Vec<Vec3>) -> Subject {
        let nodes: Vec<Affine3A> = figure.rest_nodes().into_iter().map(|n| axes * n).collect();
        let mut rest = Vec::new();
        figure.skin(&nodes, &mut rest);
        let mut normals = Vec::new();
        figure.normals(&nodes, &mut normals);
        let joint = |names: [&str; 2]| names.iter().find_map(|n| figure.node(n));
        let place = |node: Option<usize>| {
            node.map(|n| nodes[n].transform_point3(joint_at.get(n).copied().unwrap_or(Vec3::ZERO)))
        };
        let joints: Vec<Option<usize>> = JOINTS.iter().map(|(k, j)| joint([k, j])).collect();
        // The cloth's points carry no part of the body.
        let skin: Vec<bool> = {
            let mut skin = vec![true; figure.len()];
            for layer in figure.layers.iter().filter(|l| cloth(&l.name)) {
                skin[layer.points.clone()].fill(false);
            }
            skin
        };
        let of = |wanted: &dyn Fn(Part) -> bool| -> Vec<u32> {
            (0..figure.len())
                .filter(|&i| skin[i] && wanted(figure.parts[i]))
                .map(|i| i as u32)
                .collect()
        };
        // The fingers have most of the points of an arm.
        let thin = |points: Vec<u32>, most: usize| apart(points, most, |&i| rest[i as usize]);
        let feet = Side::BOTH.map(|s| of(&|p| p == Part::Foot(s)));
        let soles = Side::BOTH.map(|s| {
            let foot = &feet[s.index()];
            let low = foot
                .iter()
                .map(|&i| rest[i as usize].z)
                .fold(f32::MAX, f32::min);
            let sole: Vec<u32> = (foot.iter().copied())
                .filter(|&i| rest[i as usize].z < low + 0.02)
                .collect();
            let ankle = place(joint([
                &format!("{}foot_g", s.letter()),
                &format!("{}talus", s.letter()),
            ]))
            .unwrap_or(Vec3::ZERO);
            let middle = round(&sole, &rest).0;
            let ahead = (middle - ankle).with_z(0.0).normalize_or(Vec3::Y);
            let along = |i: u32| rest[i as usize].dot(ahead);
            let (from, to) = sole.iter().fold((f32::MAX, f32::MIN), |(a, b), &i| {
                (a.min(along(i)), b.max(along(i)))
            });
            let part = |a: f32, b: f32| -> Vec<u32> {
                sole.iter()
                    .copied()
                    .filter(|&i| (a..=b).contains(&((along(i) - from) / (to - from).max(1e-6))))
                    .collect()
            };
            [part(0.0, 0.28), part(0.55, 0.8)]
        });
        let elbows = Side::BOTH.map(|s| {
            let l = s.letter();
            [
                place(joint([&format!("{l}bicep_g"), &format!("{l}humerus")])),
                place(joint([&format!("{l}forearm_g"), &format!("{l}radius")])),
            ]
        });
        let arms = Side::BOTH.map(|s| {
            let [shoulder, elbow] = elbows[s.index()].map(|at| at.unwrap_or(Vec3::ZERO));
            let long = shoulder.distance(elbow);
            let points = (0..figure.len())
                .filter(|&i| skin[i])
                .filter(|&i| match figure.parts[i] {
                    Part::UpperArm(side) => side == s && rest[i].distance(elbow) < 0.4 * long,
                    part => part.arm() == Some(s),
                })
                .map(|i| i as u32)
                .collect();
            thin(points, 500)
        });
        let weapon_nodes = [figure.node("lhand"), figure.node("rhand")];
        let palms = Side::BOTH.map(|s| {
            let Some(at) = place(weapon_nodes[s.index()]).filter(|_| axes == Affine3A::IDENTITY)
            else {
                return Vec::new();
            };
            of(&|p| p == Part::Hand(s))
                .into_iter()
                .filter(|&i| {
                    let to = at - rest[i as usize];
                    to.length() < 0.055 && to.dot(normals[i as usize]) > 0.0
                })
                .collect()
        });
        let others = Side::BOTH.map(|s| {
            let palm = &palms[s.index()];
            let Some(wrist) = place(joints[HANDS[s.index()]]).filter(|_| !palm.is_empty()) else {
                return Default::default();
            };
            let faces: Vec3 = palm.iter().map(|&i| normals[i as usize]).sum();
            let (inner, back) = of(&|p| p == Part::Hand(s))
                .into_iter()
                .filter(|i| !palm.contains(i))
                .partition(|&i| normals[i as usize].dot(faces) > 0.0);
            let mut fore = of(&|p| p == Part::Forearm(s));
            fore.retain(|&i| rest[i as usize].distance(wrist) < WRIST);
            [inner, back, fore]
        });
        let fingers =
            Side::BOTH.map(|s| [0u8, 1, 2, 3, 4].map(|f| of(&|p| p == Part::Finger(s, f))));
        // The last bone of a finger is a little over 2 cm long.
        let tips = Side::BOTH.map(|s| {
            let (palm, _) = round(&palms[s.index()], &rest);
            fingers[s.index()].each_ref().map(|finger| {
                let far = |i: u32| rest[i as usize].distance(palm);
                let end = finger.iter().map(|&i| far(i)).fold(0.0, f32::max);
                (finger.iter().copied())
                    .filter(|&i| far(i) > end - 0.02)
                    .collect()
            })
        });
        let hands = Side::BOTH.map(|s| {
            let Some(wrist) = place(joints[HANDS[s.index()]]) else {
                return Vec::new();
            };
            let mut points = of(&|p| p.hand(s) || p == Part::Forearm(s));
            points.retain(|&i| {
                figure.parts[i as usize].hand(s) || rest[i as usize].distance(wrist) < CROSS_CUFF
            });
            thin(points, 400)
        });
        let palm_ways = Side::BOTH.map(|s| {
            let sum: Vec3 = (palms[s.index()].iter())
                .map(|&i| normals[i as usize])
                .sum();
            joints[HANDS[s.index()]].map_or(Vec3::ZERO, |hand| {
                (nodes[hand].inverse().transform_vector3(sum)).normalize_or_zero()
            })
        });
        // A hand without the joint of a middle finger is straight at rest.
        let ahead = Side::BOTH.map(|s| {
            let hand = HANDS[s.index()];
            let (Some(wrist), Some(elbow)) = (place(joints[hand]), place(joints[hand - 1])) else {
                return Vec3::ZERO;
            };
            let name = ["lbfngrb_g", "rbfngrb_g"][s.index()];
            let knuckle = place(joint([name, name]));
            let way = knuckle.map_or(wrist - elbow, |knuckle| knuckle - wrist);
            joints[hand].map_or(Vec3::ZERO, |hand| {
                (nodes[hand].inverse().transform_vector3(way)).normalize_or_zero()
            })
        });
        let solid = solid(&figure, &rest)
            .into_iter()
            .map(|t| {
                let all =
                    |keep: &dyn Fn(Part) -> bool| t.iter().all(|&i| keep(figure.parts[i as usize]));
                let mut tag = 0;
                for side in Side::BOTH {
                    if all(&|p| match p {
                        Part::UpperArm(s) | Part::Forearm(s) => s != side,
                        _ => p.arm().is_none(),
                    }) {
                        tag |= ARMS[side.index()];
                    }
                    // A blade in this hand may go into everything but this
                    // forearm and this hand.
                    if all(&|p| match p {
                        Part::Forearm(s) | Part::Hand(s) | Part::Finger(s, _) => s != side,
                        _ => true,
                    }) {
                        tag |= BLADES[side.index()];
                    }
                }
                (t, tag)
            })
            .collect();
        let rings = rings(&figure, &skin, &rest, &place, &joint);
        let cloth = Cloth::new(&figure, &rest, &normals);
        let covered = cloth.skin.iter().map(|&(i, _)| i).collect();
        let looked = Looked::new(&figure, &covered);
        Subject {
            axes,
            joints,
            soles,
            feet,
            arms,
            palms,
            others,
            fingers,
            tips,
            hands,
            palm_ways,
            ahead,
            solid,
            weapon_nodes,
            rings,
            looked,
            cloth,
            joint_at,
            figure,
        }
    }

    /// Where a point is on the body at rest.
    pub fn place_name(&self, point: usize) -> String {
        self.figure.rest.get(point).map_or(String::new(), |p| {
            format!(
                "at {:.0} {:.0} {:.0} cm",
                p.x * 100.0,
                p.y * 100.0,
                p.z * 100.0
            )
        })
    }

    /// The part of the body that a point is on.
    pub fn part_name(&self, point: usize) -> String {
        let part = self.figure.parts.get(point);
        let layer = self
            .figure
            .layers
            .iter()
            .find(|l| l.points.contains(&point))
            .map_or("", |l| &l.name);
        format!(
            "{} {} {layer}",
            part.map_or(String::new(), |p| format!("{p:?}")),
            self.place_name(point)
        )
    }

    /// The part of the body that a point is on.
    pub fn arm_name(&self, point: usize) -> String {
        let part = match self.figure.parts.get(point) {
            Some(Part::UpperArm(_)) => "upper arm",
            Some(Part::Forearm(_)) => "forearm",
            Some(Part::Hand(_)) => "hand",
            Some(Part::Finger(..)) => "finger",
            Some(Part::Head) => "head",
            Some(Part::Thigh(_)) => "thigh",
            Some(Part::Shin(_)) => "shin",
            Some(Part::Foot(_)) => "foot",
            _ => "torso",
        };
        format!("{part} {}", self.place_name(point))
    }

    pub fn ring_name(&self, index: usize) -> &str {
        self.rings.get(index).map_or("", |r| &r.name)
    }

    /// The numbers of points and triangles that the checks use.
    pub fn told(&self) -> String {
        format!(
            "{} points, soles {:?}, palms {:?}, fingers {:?}, arms {:?}, {} triangles, {} rings, {} skin points near the clothes",
            self.figure.len(),
            self.soles.each_ref().map(|s| s.each_ref().map(Vec::len)),
            self.palms.each_ref().map(Vec::len),
            self.fingers.each_ref().map(|f| f.each_ref().map(Vec::len)),
            self.arms.each_ref().map(Vec::len),
            self.solid.len(),
            self.rings.len(),
            self.cloth.skin.len(),
        )
    }

    fn hold(
        &self,
        side: Side,
        weapon: &Weapon,
        (nodes, node): (&[Affine3A], &Affine3A),
        posed: &[Vec3],
    ) -> Hold {
        let back = node.inverse();
        let nearest = |points: &[u32]| {
            points
                .iter()
                .map(|&i| weapon.distance(&back, posed[i as usize]))
                .fold(1.0f32, f32::min)
        };
        let palm = &self.palms[side.index()];
        let away = match self.joints[HANDS[side.index()]] {
            Some(hand) if !palm.is_empty() => {
                let middle = round(palm, posed).0;
                let to = Vec3::from_array([Vec3::X, Vec3::Y, Vec3::Z].map(|axis| {
                    weapon.distance(&back, middle - axis * 0.004)
                        - weapon.distance(&back, middle + axis * 0.004)
                }));
                let out = nodes[hand].transform_vector3(self.palm_ways[side.index()]);
                out.angle_between(to).to_degrees()
            }
            _ => 0.0,
        };
        Hold {
            palm: nearest(palm),
            fingers: self.fingers[side.index()].each_ref().map(|f| nearest(f)),
            tips: self.tips[side.index()].each_ref().map(|f| nearest(f)),
            rest: self.others[side.index()].each_ref().map(|f| nearest(f)),
            away: if away.is_finite() { away } else { 0.0 },
        }
    }

    /// The surface of a hand with `cuff` metres of its forearm.
    fn fist(&self, moment: &Moment, side: Side, posed: &[Vec3], cuff: f32) -> Vec<[Vec3; 3]> {
        let wrist = HANDS[side.index()];
        let joints = [wrist, wrist - 1].map(|j| moment.joints[j].0);
        body_motion::cup::fist((&self.figure, posed), side, joints, cuff)
    }

    /// How deep the hands and the wrists go into each other (metres).
    fn crossed(&self, moment: &Moment, posed: &[Vec3]) -> f32 {
        let [left, right] = HANDS.map(|j| moment.joints[j].0);
        if left.distance(right) > CROSS || self.hands.iter().any(Vec::is_empty) {
            return 0.0;
        }
        let into = |side: Side| {
            let mesh = self.fist(moment, side, posed, CROSS_CUFF);
            let tags = vec![1; mesh.len()];
            let other = Surface::tagged(mesh, tags, 0.01);
            (self.hands[1 - side.index()].iter())
                .map(|&i| other.depth(posed[i as usize], 0.1, 1))
                .fold(0.0, f32::max)
        };
        Side::BOTH.map(into).into_iter().fold(0.0, f32::max)
    }

    /// Adds the shooting hand to the pistol that the second hand is measured
    /// against. When to measure still follows the original.
    pub(crate) fn pistol(&self, moment: &mut Moment, posed: &[Vec3]) {
        let mesh = self.fist(moment, Side::Right, posed, body_motion::cup::CUFF);
        let Some(hold) = &mut moment.second else {
            return;
        };
        let tags = vec![1; mesh.len()];
        let right = Surface::tagged(mesh, tags, 0.01);
        let nearest = |points: &[u32], mut best: f32| {
            for &i in points {
                let p = posed[i as usize];
                let inside = right.inside(p, 1);
                if inside || best > 0.0 {
                    let far = right.distance(p, if inside { 0.10 } else { best });
                    best = best.min(if inside { -far } else { far });
                }
            }
            best
        };
        hold.palm = nearest(&self.palms[0], hold.palm);
        for (finger, points) in hold.fingers.iter_mut().zip(&self.fingers[0]) {
            *finger = nearest(points, *finger);
        }
    }

    /// Measures the body with its nodes at `nodes` (in the figure's own
    /// space). `weapons` hang from the left and the right hand; `blades` are
    /// lines in the game's space that replace the weapons' own.
    /// Where the followed joints are, and how they are turned, with the nodes
    /// in the game's space.
    fn joints(&self, nodes: &[Affine3A]) -> Vec<(Vec3, Quat)> {
        let one = |joint: &Option<usize>| {
            joint.map_or((Vec3::ZERO, Quat::IDENTITY), |n| {
                let node = &nodes[n];
                let at = self.joint_at.get(n).copied().unwrap_or(Vec3::ZERO);
                (
                    node.transform_point3(at),
                    Quat::from_mat3a(&node.matrix3).normalize(),
                )
            })
        };
        self.joints.iter().map(one).collect()
    }

    /// The same at rest.
    pub fn joints_at_rest(&self) -> Vec<(Vec3, Quat)> {
        let nodes: Vec<Affine3A> = self
            .figure
            .rest_nodes()
            .into_iter()
            .map(|n| self.axes * n)
            .collect();
        self.joints(&nodes)
    }

    pub fn moment(
        &self,
        nodes: &[Affine3A],
        weapons: [Option<&Weapon>; 2],
        blades: &[(Side, [Vec3; 2])],
        posed: &mut Vec<Vec3>,
    ) -> Moment {
        let nodes: Vec<Affine3A> = nodes.iter().map(|n| self.axes * *n).collect();
        self.figure.skin(&nodes, posed);
        let posed: &[Vec3] = posed;
        let (low, low_at) = (posed.iter().enumerate()).fold((f32::MAX, 0), |(low, at), (i, p)| {
            if p.z < low { (p.z, i) } else { (low, at) }
        });
        let mut moment = Moment {
            low,
            low_at,
            rings: [(1.0, 0); 3],
            ..Moment::default()
        };
        for side in Side::BOTH {
            let s = side.index();
            for patch in 0..2 {
                let (middle, low) = round(&self.soles[s][patch], posed);
                moment.soles[s][patch] = middle;
                moment.sole_low[s][patch] = low;
            }
            moment.foot_low[s] = round(&self.feet[s], posed).1;
        }
        moment.joints = self.joints(&nodes);
        moment.bent = [0, 1].map(|s| {
            let Some(hand) = self.joints[HANDS[s]] else {
                return 0.0;
            };
            let fore = moment.joints[HANDS[s]].0 - moment.joints[HANDS[s] - 1].0;
            let ahead = nodes[hand].transform_vector3(self.ahead[s]);
            let bent = ahead.angle_between(fore).to_degrees();
            if bent.is_finite() { bent } else { 0.0 }
        });
        moment.crossed = self.crossed(&moment, posed);
        let at = |t: &[u32; 3]| t.map(|i| posed[i as usize]);
        let solid = Surface::tagged(
            self.solid.iter().map(|(t, _)| at(t)).collect(),
            self.solid.iter().map(|(_, tag)| *tag).collect(),
            SOLID_CELL,
        );
        for side in Side::BOTH {
            let s = side.index();
            for &i in &self.arms[s] {
                let depth = solid.depth(posed[i as usize], 0.2, ARMS[s]);
                if depth > moment.arm_in[s] {
                    (moment.arm_in[s], moment.arm_at[s]) = (depth, i as usize);
                }
            }
            if moment.arm_in[s] > 0.0
                && let Some((_, _, t)) = solid.nearest(posed[moment.arm_at[s]], 0.2, ARMS[s])
            {
                moment.arm_into[s] = self.solid[t].0[0] as usize;
            }
        }
        let mut lines: Vec<(Side, [Vec3; 2])> = blades.to_vec();
        for side in Side::BOTH {
            let s = side.index();
            let (Some(weapon), Some(node)) = (weapons[s], self.weapon_nodes[s]) else {
                continue;
            };
            let node = &nodes[node];
            moment.holds[s] = Some(self.hold(side, weapon, (&nodes, node), posed));
            for &p in &weapon.points {
                let deep = solid.depth(node.transform_point3(p), 0.2, BLADES[s]);
                moment.weapon_in = moment.weapon_in.max(deep);
            }
            if side == Side::Right && weapons[Side::Left.index()].is_none() {
                moment.second = Some(self.hold(Side::Left, weapon, (&nodes, node), posed));
            }
            if blades.is_empty() {
                lines.extend(
                    weapon
                        .blades
                        .iter()
                        .map(|b| (side, b.map(|p| node.transform_point3(p)))),
                );
            }
        }
        for side in Side::BOTH {
            if !lines.iter().any(|l| l.0 == side) {
                continue;
            }
            for (_, [from, to]) in lines.iter().filter(|l| l.0 == side) {
                for step in 1..=40 {
                    let p = from.lerp(*to, step as f32 / 40.0);
                    moment.blade_in =
                        moment
                            .blade_in
                            .max(solid.depth(p, 0.2, BLADES[side.index()]));
                }
            }
        }
        for (index, ring) in self.rings.iter().enumerate() {
            let wide: f32 = ring
                .pairs
                .iter()
                .map(|&(a, b)| posed[a as usize].distance(posed[b as usize]))
                .sum::<f32>()
                / ring.pairs.len() as f32;
            let which = if ring.knee {
                1 + usize::from(ring.name.starts_with('r'))
            } else {
                0
            };
            if wide / ring.rest < moment.rings[which].0 {
                moment.rings[which] = (wide / ring.rest, index);
            }
        }
        (moment.loose, moment.loose_at) = self.cloth.loose(&self.figure, &nodes, posed);
        (moment.bare, moment.bare_at) = self.cloth.bare(&self.figure, &nodes, posed);
        // It counts only where it shows. A strap that a raised shoulder
        // pinches against the neck lies in a fold.
        if moment.bare > Check::Bare.limit()
            && let Some(looked) = &self.looked
            && holes::uncovered(looked, &nodes, posed).area < SHOWS
        {
            moment.bare = Check::Bare.limit();
        }
        moment
    }
}

/// Whether a mesh is cloth over the skin.
pub fn cloth(name: &str) -> bool {
    name.to_ascii_lowercase().contains("underwear")
}

/// How far from the middle of the knee a ring counts as the knee's (metres).
const KNEE: f32 = 0.09;

fn rings(
    figure: &Figure,
    skin: &[bool],
    rest: &[Vec3],
    place: &dyn Fn(Option<usize>) -> Option<Vec3>,
    joint: &dyn Fn([&str; 2]) -> Option<usize>,
) -> Vec<Ring> {
    let mut rings = Vec::new();
    let limbs = [
        (
            "arm",
            [
                ["bicep_g", "humerus"],
                ["forearm_g", "radius"],
                ["hand_g", "hand"],
            ],
        ),
        (
            "leg",
            [
                ["thigh_g", "femurYZ"],
                ["shin_g", "tibia"],
                ["foot_g", "talus"],
            ],
        ),
    ];
    for side in Side::BOTH {
        for (limb, names) in &limbs {
            let at = names.map(|[k, j]| {
                let l = side.letter();
                place(joint([&format!("{l}{k}"), &format!("{l}{j}")]))
            });
            let [Some(top), Some(bend), Some(end)] = at else {
                continue;
            };
            let mine: Vec<usize> = (0..rest.len())
                .filter(|&i| skin[i])
                .filter(|&i| match figure.parts[i] {
                    Part::UpperArm(s) | Part::Forearm(s) | Part::Hand(s) => {
                        s == side && *limb == "arm"
                    }
                    Part::Thigh(s) | Part::Shin(s) | Part::Foot(s) => s == side && *limb == "leg",
                    _ => false,
                })
                .collect();
            let whole = top.distance(bend) + bend.distance(end);
            let first = top.distance(bend);
            let mut far = 0.25 * first;
            while far < whole - 0.01 {
                let (center, axis) = if far < first {
                    (top.lerp(bend, far / first), (bend - top).normalize())
                } else {
                    let share = (far - first) / (whole - first);
                    (bend.lerp(end, share), (end - bend).normalize())
                };
                let across = axis.any_orthonormal_vector();
                let up = axis.cross(across);
                let mut sectors: [Option<(f32, u32)>; 16] = [None; 16];
                for &i in &mine {
                    let off = rest[i] - center;
                    if off.dot(axis).abs() > 0.012 {
                        continue;
                    }
                    let (x, y) = (off.dot(across), off.dot(up));
                    let wide = x.hypot(y);
                    let turn = y.atan2(x) / std::f32::consts::TAU + 0.5;
                    let sector = ((turn * 16.0) as usize).min(15);
                    if wide < 0.16 && sectors[sector].is_none_or(|s| s.0 < wide) {
                        sectors[sector] = Some((wide, i as u32));
                    }
                }
                let pairs: Vec<(u32, u32)> = (0..8)
                    .filter_map(|s| Some((sectors[s]?.1, sectors[s + 8]?.1)))
                    .collect();
                if pairs.len() >= 5 {
                    let sum: f32 = pairs
                        .iter()
                        .map(|&(a, b)| rest[a as usize].distance(rest[b as usize]))
                        .sum();
                    let below = if far < first {
                        names[0][0]
                    } else {
                        names[1][0]
                    };
                    let from = if far < first { far } else { far - first };
                    rings.push(Ring {
                        name: format!(
                            "{}{} {:.0} cm down",
                            side.letter(),
                            below.trim_end_matches("_g"),
                            from * 100.0
                        ),
                        knee: *limb == "leg" && (far - first).abs() < KNEE,
                        rest: sum / pairs.len() as f32,
                        pairs,
                    });
                }
                far += 0.02;
            }
        }
    }
    rings
}

/// The point of the line from `a` to `b` that is nearest to `p`.
fn on(a: Vec3, b: Vec3, p: Vec3) -> Vec3 {
    let along = b - a;
    a + along * ((p - a).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0)
}

impl Cloth {
    fn new(figure: &Figure, rest: &[Vec3], normals: &[Vec3]) -> Cloth {
        let of = |wanted: bool| -> Vec<[u32; 3]> {
            (figure.layers.iter())
                .filter(|l| cloth(&l.name) == wanted)
                .flat_map(|l| l.triangles.iter().copied())
                .collect()
        };
        let sheets = of(true);
        if sheets.is_empty() {
            return Cloth::default();
        }
        let at = |t: &[u32; 3]| t.map(|i| rest[i as usize]);
        // Points that lie on each other are one, or every seam of the
        // texture would be an end of the cloth.
        let key = |i: u32| (rest[i as usize] * 20000.0).round().as_ivec3().to_array();
        let side = |t: &[u32; 3], s: usize| {
            let (a, b) = (key(t[s]), key(t[(s + 1) % 3]));
            if a < b { (a, b) } else { (b, a) }
        };
        // The hem is folded in. Its inside faces the skin, and its rim faces
        // along it.
        let skin = of(false);
        let body = Surface::new(skin.iter().map(at).collect());
        let outer: Vec<[u32; 3]> = sheets
            .into_iter()
            .filter(|t| {
                let [a, b, c] = at(t);
                let out = (b - a).cross(c - a).normalize_or_zero();
                let mine = t.iter().map(|&i| normals[i as usize]).sum::<Vec3>();
                let from = (a + b + c) / 3.0;
                let away = body.nearest(from, 0.02, 1).map_or(mine, |(_, _, i)| {
                    let [a, b, c] = at(&skin[i]);
                    (b - a).cross(c - a)
                });
                out.dot(away.normalize_or_zero()) > 0.6
            })
            .collect();
        let mut uses = std::collections::HashMap::new();
        for t in &outer {
            for s in 0..3 {
                *uses.entry(side(t, s)).or_insert(0) += 1;
            }
        }
        let ends: Vec<[bool; 3]> = outer
            .iter()
            .map(|t| [0, 1, 2].map(|s| uses[&side(t, s)] == 1))
            .collect();
        let surface = Surface::tagged(
            outer.iter().map(at).collect(),
            vec![1; outer.len()],
            CLOTH_CELL,
        );
        let skin = (figure.layers.iter())
            .filter(|l| !cloth(&l.name))
            .flat_map(|l| l.points.clone())
            // Only what the cloth covers. Bare skin beside it may fold over
            // its hem, as a thigh does in front of a waistband.
            .filter_map(|i| {
                let (_, near, index) = surface.nearest(rest[i], 0.03, 1)?;
                let [a, b, c] = at(&outer[index]);
                let out = (b - a).cross(c - a).normalize_or_zero();
                let beside = (0..3).any(|s| {
                    let (from, to) = ([a, b, c][s], [b, c, a][s]);
                    ends[index][s] && near.distance(on(from, to, near)) < 5e-4
                });
                ((rest[i] - near).dot(out) < 0.0 && !beside).then_some((i as u32, index as u32))
            })
            .collect();
        let bare: Vec<usize> = (figure.layers.iter())
            .filter(|l| !cloth(&l.name))
            .flat_map(|l| l.points.clone())
            .collect();
        let mut seen = std::collections::HashSet::new();
        let pairs = (figure.layers.iter())
            .filter(|l| cloth(&l.name))
            .flat_map(|l| l.points.clone())
            .filter(|&i| seen.insert((rest[i] / 0.012).floor().as_ivec3().to_array()))
            .filter_map(|i| {
                let near = (bare.iter().copied()).min_by(|&a, &b| {
                    rest[a]
                        .distance_squared(rest[i])
                        .total_cmp(&rest[b].distance_squared(rest[i]))
                })?;
                // Cloth that spans a hollow at rest does not lie on the skin.
                let far = rest[near].distance(rest[i]);
                (far < 0.005).then(|| {
                    (
                        i as u32,
                        near as u32,
                        (rest[i] - rest[near]).dot(normals[near]),
                    )
                })
            })
            .collect();
        Cloth {
            outer,
            ends,
            skin,
            pairs,
        }
    }

    /// How much farther the clothes stand off the skin than at rest (metres).
    fn loose(&self, figure: &Figure, nodes: &[Affine3A], posed: &[Vec3]) -> (f32, usize) {
        let mut most = (0.0f32, 0);
        for &(cloth, skin, was) in &self.pairs {
            let way = posed[cloth as usize] - posed[skin as usize];
            if way.length_squared() < most.0 * most.0 {
                continue;
            }
            let far = way.dot(figure.normal(nodes, skin as usize)) - was;
            if far > most.0 {
                most = (far, cloth as usize);
            }
        }
        most
    }

    /// How far the skin stands out of the clothes (metres).
    fn bare(&self, figure: &Figure, nodes: &[Affine3A], posed: &[Vec3]) -> (f32, usize) {
        if self.skin.is_empty() {
            return (0.0, 0);
        }
        let at = |t: &[u32; 3]| t.map(|i| posed[i as usize]);
        let tags = vec![1; self.outer.len()];
        let surface = Surface::tagged(self.outer.iter().map(at).collect(), tags, CLOTH_CELL);
        let mut most = (0.0f32, 0);
        for &(i, over) in &self.skin {
            let p = posed[i as usize];
            let Some((far, near, index)) = surface.nearest(p, 0.015, 1) else {
                continue;
            };
            if far <= most.0 {
                continue;
            }
            let t = at(&self.outer[index]);
            let out = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
            // Under the cloth, or beside its end.
            if (p - near).dot(out) < 0.7 * far {
                continue;
            }
            let beside = (0..3).any(|s| {
                self.ends[index][s] && near.distance(on(t[s], t[(s + 1) % 3], near)) < 5e-4
            });
            // Skin that a fold presses onto the cloth faces it.
            if beside || figure.normal(nodes, i as usize).dot(out) <= 0.2 {
                continue;
            }
            // The cloth that lies over it may still cover it, where a raised
            // thigh folds another part of the clothes against it.
            let own = at(&self.outer[over as usize]);
            let out = (own[1] - own[0]).cross(own[2] - own[0]).normalize_or_zero();
            if (p - nearest_on(p, own)).dot(out) > 0.0 {
                most = (far, i as usize);
            }
        }
        most
    }
}
