//! Which nodes of a skeleton are which joints of a person, by their names.
//! It knows the games' own names, which kjk's newer bodies keep, the names
//! of Unreal's mannequin and those of Mixamo.

use glam::{Quat, Vec3};

use crate::body::{Node, hand_axes};
use crate::clip::Side;

/// What one family of skeletons calls its joints. `{}` stands for the side.
struct Names {
    /// The left side and the right side.
    sides: [&'static str; 2],
    root: &'static str,
    /// Moves with the hips and is no joint of the spine.
    pelvis: Option<&'static str>,
    /// From the hips to the chest, which is the last.
    spine: &'static [&'static str],
    neck: &'static [&'static str],
    head: &'static str,
    thigh: &'static str,
    shin: &'static str,
    foot: &'static str,
    toe: &'static str,
    collar: &'static str,
    upper: &'static str,
    fore: &'static str,
    hand: &'static str,
    /// The joints of each finger from its knuckle, the index finger first.
    fingers: [&'static [&'static str]; 4],
    thumb: &'static [&'static str],
    /// What the forearm itself takes of a hand's turn about the arm, and what
    /// the nodes along the upper arm and along the forearm take, so that the
    /// wrist does not wring.
    roll: f32,
    upper_rolls: &'static [(&'static str, f32)],
    fore_rolls: &'static [(&'static str, f32)],
    /// Its head joint sits where the clips' author has it.
    head_known: bool,
}

const FAMILIES: [Names; 3] = [
    Names {
        sides: ["l", "r"],
        root: "rootdummy",
        pelvis: Some("pelvis_g"),
        spine: &["torso_g", "torsoupr_g"],
        neck: &["neck_g"],
        head: "head_g",
        thigh: "{}thigh_g",
        shin: "{}shin_g",
        foot: "{}foot_g",
        toe: "{}foott_g",
        collar: "{}collar_g",
        upper: "{}bicep_g",
        fore: "{}forearm_g",
        hand: "{}hand_g",
        fingers: [
            &["{}afngrb_g", "{}afngrt_g"],
            &["{}bfngrb_g", "{}bfngrt_g"],
            &["{}cfngrb_g", "{}cfngrt_g"],
            &["{}dfngrb_g", "{}dfngrt_g"],
        ],
        thumb: &["{}thumbb_g", "{}thumbt_g"],
        roll: 0.55,
        upper_rolls: &[("{}bicepl_g", 0.2)],
        fore_rolls: &[],
        head_known: true,
    },
    Names {
        sides: ["l", "r"],
        root: "pelvis",
        pelvis: None,
        spine: &["spine_01", "spine_02", "spine_03", "spine_04", "spine_05"],
        neck: &["neck_01", "neck_02"],
        head: "head",
        thigh: "thigh_{}",
        shin: "calf_{}",
        foot: "foot_{}",
        toe: "ball_{}",
        collar: "clavicle_{}",
        upper: "upperarm_{}",
        fore: "lowerarm_{}",
        hand: "hand_{}",
        fingers: [
            &["index_01_{}", "index_02_{}", "index_03_{}"],
            &["middle_01_{}", "middle_02_{}", "middle_03_{}"],
            &["ring_01_{}", "ring_02_{}", "ring_03_{}"],
            &["pinky_01_{}", "pinky_02_{}", "pinky_03_{}"],
        ],
        thumb: &["thumb_01_{}", "thumb_02_{}", "thumb_03_{}"],
        roll: 0.1,
        upper_rolls: &[("upperarm_twist_02_{}", 0.15)],
        // The first of these is the one near the wrist.
        fore_rolls: &[
            ("lowerarm_twist_02_{}", 0.4),
            ("lowerarm_twist_01_{}", 0.75),
        ],
        head_known: false,
    },
    Names {
        sides: ["left", "right"],
        root: "hips",
        pelvis: None,
        spine: &["spine", "spine1", "spine2"],
        neck: &["neck"],
        head: "head",
        thigh: "{}upleg",
        shin: "{}leg",
        foot: "{}foot",
        toe: "{}toebase",
        collar: "{}shoulder",
        upper: "{}arm",
        fore: "{}forearm",
        hand: "{}hand",
        fingers: [
            &["{}handindex1", "{}handindex2", "{}handindex3"],
            &["{}handmiddle1", "{}handmiddle2", "{}handmiddle3"],
            &["{}handring1", "{}handring2", "{}handring3"],
            &["{}handpinky1", "{}handpinky2", "{}handpinky3"],
        ],
        thumb: &["{}handthumb1", "{}handthumb2", "{}handthumb3"],
        roll: 0.55,
        upper_rolls: &[],
        fore_rolls: &[],
        head_known: false,
    },
];

/// One side's joints (node indices).
#[derive(Debug, Clone)]
pub struct Limbs {
    pub thigh: usize,
    pub shin: usize,
    pub foot: usize,
    pub toe: Option<usize>,
    pub collar: Option<usize>,
    pub bicep: usize,
    pub forearm: usize,
    pub hand: usize,
    /// Each finger's joints from its knuckle, the index finger first.
    pub fingers: [Vec<usize>; 4],
    pub thumb: Vec<usize>,
    /// The nodes along the upper arm and along the forearm that take part of
    /// a hand's turn about the arm.
    pub upper_rolls: Vec<(usize, f32)>,
    pub fore_rolls: Vec<(usize, f32)>,
    /// The hand's fingers and palm at rest (`hand_axes`).
    pub hand_rest: Quat,
}

#[derive(Debug, Clone)]
pub struct Joints {
    pub root: usize,
    pub pelvis: Option<usize>,
    /// From the hips to the chest, which is the last.
    pub spine: Vec<usize>,
    /// The body's own neck and head; none where the head is a model of its
    /// own, whose neck and head the clip then turns from rest.
    pub neck: Vec<usize>,
    pub head: Option<usize>,
    pub limbs: [Limbs; 2],
    pub roll: f32,
    pub head_known: bool,
}

/// How the hand at `wrist` is turned at rest, from its knuckles (the index
/// finger's first) and its thumb.
fn hand_rest(
    side: Side,
    (elbow, wrist): (Vec3, Vec3),
    knuckles: &[Vec3],
    thumb: Option<Vec3>,
) -> Quat {
    let along = match knuckles.is_empty() {
        true => wrist - elbow,
        false => knuckles.iter().sum::<Vec3>() / knuckles.len() as f32 - wrist,
    };
    // From the little finger to the index one, else to the thumb.
    let across = match knuckles {
        [first, .., last] => *first - *last,
        _ => thumb.map_or(Vec3::Y, |thumb| thumb - wrist),
    };
    hand_axes(along, along.cross(across) * -side.sign())
}

impl Names {
    fn joints(&self, nodes: &[Node]) -> Option<Joints> {
        let find = |name: &str| {
            nodes.iter().position(|node| {
                let own = node.name.rsplit(':').next().unwrap_or(&node.name);
                own.eq_ignore_ascii_case(name)
            })
        };
        let all = |names: &[&str]| names.iter().filter_map(|n| find(n)).collect::<Vec<_>>();
        let place = |node: usize| nodes[node].place;
        let limbs = |side: Side| {
            let called = self.sides[usize::from(side == Side::R)];
            let at = |name: &str| find(&name.replace("{}", called));
            let chain = |names: &[&str]| names.iter().map_while(|n| at(n)).collect::<Vec<_>>();
            let rolls = |names: &[(&str, f32)]| {
                (names.iter())
                    .filter_map(|(name, part)| Some((at(name)?, *part)))
                    .collect::<Vec<_>>()
            };
            let (forearm, hand) = (at(self.fore)?, at(self.hand)?);
            let (fingers, thumb) = (self.fingers.map(chain), chain(self.thumb));
            let knuckles: Vec<Vec3> = (fingers.iter())
                .filter_map(|finger| finger.first().copied().map(place))
                .collect();
            Some(Limbs {
                hand_rest: hand_rest(
                    side,
                    (place(forearm), place(hand)),
                    &knuckles,
                    thumb.first().copied().map(place),
                ),
                thigh: at(self.thigh)?,
                shin: at(self.shin)?,
                foot: at(self.foot)?,
                toe: at(self.toe),
                collar: at(self.collar),
                bicep: at(self.upper)?,
                forearm,
                hand,
                fingers,
                thumb,
                upper_rolls: rolls(self.upper_rolls),
                fore_rolls: rolls(self.fore_rolls),
            })
        };
        let joints = Joints {
            root: find(self.root)?,
            pelvis: self.pelvis.and_then(find),
            spine: all(self.spine),
            neck: all(self.neck),
            head: find(self.head),
            limbs: [limbs(Side::L)?, limbs(Side::R)?],
            roll: self.roll,
            head_known: self.head_known,
        };
        (!joints.spine.is_empty()).then_some(joints)
    }
}

impl Joints {
    /// The joints of `nodes`, when they are a person's.
    pub fn of(nodes: &[Node]) -> Option<Joints> {
        FAMILIES.iter().find_map(|names| names.joints(nodes))
    }

    pub fn chest(&self) -> usize {
        self.spine[self.spine.len() - 1]
    }

    /// The hips and the spine.
    pub fn trunk(&self) -> impl Iterator<Item = usize> + '_ {
        (std::iter::once(self.root))
            .chain(self.pelvis)
            .chain(self.spine.iter().copied())
    }

    /// Every joint that a clip turns, in the order of the nodes.
    pub fn driven(&self) -> Vec<usize> {
        let mut all = vec![self.root];
        all.extend(self.spine.iter().chain(&self.neck).chain(&self.head));
        for side in &self.limbs {
            all.extend([side.thigh, side.shin, side.foot]);
            all.extend([side.bicep, side.forearm, side.hand]);
            all.extend(side.toe.iter().chain(&side.collar));
            all.extend(side.fingers.iter().flatten().chain(&side.thumb));
            all.extend((side.upper_rolls.iter().chain(&side.fore_rolls)).map(|(node, _)| node));
        }
        all.sort_unstable();
        all
    }

    /// The nodes above those that a clip turns. It has them stand at rest:
    /// the game's own standing clip, which plays under it, turns the pelvis,
    /// and so everything below it.
    pub fn above(&self, nodes: &[Node]) -> Vec<usize> {
        let driven = self.driven();
        let mut above = Vec::new();
        for &node in &driven {
            let parents = std::iter::successors(nodes[node].parent, |up| nodes[*up].parent);
            above.extend(parents.filter(|up| nodes[*up].parent.is_some()));
        }
        above.sort_unstable();
        above.dedup();
        above.retain(|node| !driven.contains(node));
        above
    }
}
