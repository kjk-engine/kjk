//! Which joints of a skeleton are which part of a person, by their names.
//!
//! It knows the names of Unreal's mannequin (`upperarm_l`), Mixamo
//! (`mixamorig:LeftArm`), Unity (`LeftUpperArm`) and the usual names of motion
//! capture (`LeftArm` or `LeftShoulder`, `LeftElbow`, `LeftWrist`).

use glam::{Mat3, Quat, Vec3};

use crate::motion::Motion;

/// The joints of one side.
#[derive(Debug, Clone, Default)]
pub struct Limbs {
    pub clavicle: Option<usize>,
    pub upper: usize,
    pub fore: usize,
    pub hand: usize,
    pub thigh: usize,
    pub shin: usize,
    pub foot: usize,
    pub toe: Option<usize>,
    /// Thumb, index, middle, ring and little finger, each from its base.
    pub fingers: [[Option<usize>; 3]; 5],
}

#[derive(Debug, Clone)]
pub struct Human {
    pub hips: usize,
    /// From the hips to the chest.
    pub spine: Vec<usize>,
    pub neck: Vec<usize>,
    pub head: Option<usize>,
    /// The left and the right side.
    pub sides: [Limbs; 2],
    /// Turns the file's space so that the body looks along Y with its head
    /// up Z and its right hand along X, as KOTOR's do.
    pub upright: Quat,
}

/// The side that a name says (0 left, 1 right) and the name without it, in
/// small letters without marks.
fn split(name: &str) -> (Option<usize>, String) {
    let name = name.rsplit(':').next().unwrap_or(name).trim();
    let name = name.strip_prefix("Bip01").unwrap_or(name).trim();
    let small = name.to_ascii_lowercase();
    let plain = |s: &str| {
        s.chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
    };
    for (side, word) in [(0, "left"), (1, "right")] {
        if small.contains(word) {
            return (Some(side), plain(&small.replacen(word, "", 1)));
        }
    }
    let mut words: Vec<&str> = small.split(['_', '.', ' ', '-']).collect();
    for (side, word) in [(0, "l"), (1, "r")] {
        if words.len() > 1 && (words.last() == Some(&word) || words.first() == Some(&word)) {
            words.retain(|w| *w != word);
            return (Some(side), words.concat());
        }
    }
    (None, plain(&small))
}

/// The name of the same joint on the other side. A joint in the middle keeps
/// its name.
pub fn other_side(name: &str) -> String {
    for (one, other) in [("left", "right"), ("right", "left")] {
        if let Some(at) = name.to_ascii_lowercase().find(one) {
            let was = &name[at..at + one.len()];
            let other = if was.starts_with(char::is_uppercase) {
                other[..1].to_ascii_uppercase() + &other[1..]
            } else {
                other.to_string()
            };
            return format!("{}{other}{}", &name[..at], &name[at + one.len()..]);
        }
    }
    let marks = ['_', '.', ' ', '-', ':'];
    let mut words: Vec<&str> = name.split_inclusive(marks).collect();
    let bare = |w: &str| w.trim_end_matches(marks).to_ascii_lowercase();
    let side = (words.iter()).rposition(|w| matches!(bare(w).as_str(), "l" | "r"));
    let Some(side) = side else {
        return name.to_string();
    };
    let turned: String = (words[side].chars())
        .map(|c| match c {
            'l' => 'r',
            'L' => 'R',
            'r' => 'l',
            'R' => 'L',
            c => c,
        })
        .collect();
    words[side] = &turned;
    words.concat()
}

const FINGERS: [&[&str]; 5] = [
    &["thumb"],
    &["index"],
    &["middle"],
    &["ring"],
    &["pinky", "little"],
];

impl Human {
    pub fn of(motion: &Motion) -> Result<Human, String> {
        let names: Vec<(Option<usize>, String)> =
            motion.bones.iter().map(|b| split(&b.name)).collect();
        let find = |side: Option<usize>, words: &[&str]| {
            words
                .iter()
                .find_map(|w| names.iter().position(|(s, n)| *s == side && n == w))
        };
        let need = |side: Option<usize>, words: &[&str]| {
            find(side, words).ok_or_else(|| {
                let side = side.map_or("", |s| ["left ", "right "][s]);
                format!("the skeleton has no {side}{}", words[0])
            })
        };
        let hips = need(None, &["hips", "pelvis", "hip"])?;
        // Some name the upper arm "shoulder" and the clavicle "collar".
        let collars = find(Some(0), &["collar"]).is_some();
        let mut sides: [Limbs; 2] = Default::default();
        for (s, limbs) in sides.iter_mut().enumerate() {
            let side = Some(s);
            let arm: [&[&str]; 4] = if collars {
                [&["collar"], &["shoulder"], &["elbow"], &["wrist"]]
            } else {
                [
                    &["clavicle", "shoulder", "collar"],
                    &["upperarm", "arm"],
                    &["forearm", "lowerarm", "elbow"],
                    &["hand", "wrist"],
                ]
            };
            limbs.clavicle = find(side, arm[0]);
            limbs.upper = need(side, arm[1])?;
            limbs.fore = need(side, arm[2])?;
            limbs.hand = need(side, arm[3])?;
            limbs.thigh = need(side, &["thigh", "upleg", "upperleg", "hip"])?;
            limbs.shin = need(side, &["calf", "leg", "lowerleg", "shin", "knee"])?;
            limbs.foot = need(side, &["foot", "ankle"])?;
            limbs.toe = find(side, &["ball", "toebase", "toes", "toe"]);
            for (finger, words) in FINGERS.iter().enumerate() {
                for (k, joint) in limbs.fingers[finger].iter_mut().enumerate() {
                    *joint = words.iter().find_map(|w| {
                        let n = k + 1;
                        find(
                            side,
                            &[
                                &format!("{w}0{n}"),
                                &format!("hand{w}{n}"),
                                &format!("{w}{n}"),
                            ],
                        )
                    });
                }
            }
        }
        let above = |joint: usize| {
            std::iter::successors(motion.bones[joint].parent, |&p| motion.bones[p].parent)
                .collect::<Vec<_>>()
        };
        let chest = sides[0].clavicle.unwrap_or(sides[0].upper);
        let mut spine: Vec<usize> = above(chest)
            .into_iter()
            .take_while(|&j| j != hips)
            .collect();
        spine.reverse();
        // Some hang the arms from the neck.
        spine.retain(|&j| !names[j].1.contains("neck"));
        if above(chest).iter().all(|&j| j != hips) {
            return Err("the arms do not hang from the hips".into());
        }
        if spine.is_empty() {
            return Err("the skeleton has no spine".into());
        }
        let head = find(None, &["head"]);
        let mut neck: Vec<usize> = (head.map_or(Vec::new(), above).into_iter())
            .take_while(|j| !spine.contains(j) && *j != hips)
            .collect();
        neck.reverse();
        let at = |j: usize| motion.bones[j].rest.at;
        let middle = |f: fn(&Limbs) -> usize| 0.5 * (at(f(&sides[0])) + at(f(&sides[1])));
        let (low, high) = (middle(|l| l.thigh), middle(|l| l.upper));
        let up = axis(high - low).ok_or("the skeleton does not stand upright at rest")?;
        let right = axis(at(sides[1].upper) - at(sides[0].upper))
            .ok_or("the skeleton stands askew at rest")?;
        for limbs in &sides {
            let leg = (at(limbs.foot) - at(limbs.thigh)).normalize_or_zero();
            let bent =
                (at(limbs.shin) - at(limbs.thigh)).angle_between(at(limbs.foot) - at(limbs.shin));
            if leg.dot(-up) < 0.8 || !motion.rested && bent > 0.35 {
                return Err(
                    "the file does not say how its skeleton rests. Name a file that has it at rest"
                        .into(),
                );
            }
        }
        // The columns are where the file has our axes.
        let upright = Quat::from_mat3(&Mat3::from_cols(right, up.cross(right), up))
            .inverse()
            .normalize();
        Ok(Human {
            hips,
            spine,
            neck,
            head,
            sides,
            upright,
        })
    }
}

impl Human {
    /// The joints that this person has, each with the next one above it.
    pub fn links(&self, motion: &Motion) -> Vec<(usize, usize)> {
        let mut joints = vec![self.hips];
        joints.extend(&self.spine);
        joints.extend(&self.neck);
        joints.extend(self.head);
        for l in &self.sides {
            joints.extend([l.upper, l.fore, l.hand, l.thigh, l.shin, l.foot]);
            joints.extend(l.clavicle);
            joints.extend(l.toe);
            joints.extend(l.fingers.iter().flatten().flatten());
        }
        let above = |joint: usize| {
            std::iter::successors(motion.bones[joint].parent, |&p| motion.bones[p].parent)
                .find(|p| joints.contains(p))
        };
        joints
            .iter()
            .filter_map(|&j| Some((above(j)?, j)))
            .collect()
    }
}

/// The axis that `v` runs along, if it runs along one.
fn axis(v: Vec3) -> Option<Vec3> {
    let v = v.normalize_or_zero();
    [Vec3::X, Vec3::Y, Vec3::Z]
        .into_iter()
        .flat_map(|a| [a, -a])
        .find(|a| a.dot(v) > 0.87)
}
