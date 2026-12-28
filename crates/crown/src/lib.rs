//! The crown of a tree: the thin branches that grow out of its thick arms,
//! and the twigs with their leaves.
//!
//! A crown is one file (`Crown::write`, `Crown::read`). It names no tree, no
//! level and no planet. The tool `grow-crown` makes one from a tree's
//! branches (`Limb`) and a shape for the crown (`grow`), and the game's
//! `game_crowns` draws it. A kind of tree is a settings file (`Kind`).
//!
//! Everything is in the space of the tree's room: metres, with Z up.

pub mod arms;
pub mod grow;
pub mod kind;
pub mod shapes;

use glam::{Quat, Vec3};

pub use arms::{Arm, Limb, NO_ARM};

pub use kind::Kind;

/// The first bytes of a crown's file. The last one is the format's version.
const MAGIC: [u8; 8] = *b"KJKCRWN2";

/// The number of a branch that has no parent.
pub const NO_BRANCH: u32 = u32::MAX;

/// A branch turns about its foot in the wind, and carries what grows on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Branch {
    /// The branch it grows out of, or `NO_BRANCH` when that is an arm.
    pub parent: u32,
    /// Where on its parent it grows, from 0 at the foot to 1 at the tip. For
    /// a branch on an arm, the share of the arm's turn there (`Limb::bend`).
    pub on_parent: f32,
    /// The arm that it grows out of, or `NO_ARM`.
    pub arm: u32,
    pub foot: Vec3,
    /// From its foot to its tip.
    pub reach: Vec3,
    /// How far it turns in a full gust, in radians.
    pub gives: f32,
    pub dice: f32,
}

/// A piece of wood between two points of a branch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wood {
    pub from: Vec3,
    pub to: Vec3,
    /// The way the wood runs at each end, as long as the piece.
    pub from_way: Vec3,
    pub to_way: Vec3,
    pub from_radius: f32,
    pub to_radius: f32,
    pub branch: u32,
    /// Where on the branch both ends lie, from 0 to 1.
    pub from_along: f32,
    pub to_along: f32,
    /// How far its start is from the foot of the branch, in metres.
    pub from_m: f32,
}

impl Wood {
    /// The middle of the wood at `t`, from 0 at its start to 1 at its end. The
    /// shader draws the same curve (`crown.wesl`).
    pub fn at(&self, t: f32) -> Vec3 {
        let (t2, t3) = (t * t, t * t * t);
        self.from * (2.0 * t3 - 3.0 * t2 + 1.0)
            + self.from_way * (t3 - 2.0 * t2 + t)
            + self.to * (3.0 * t2 - 2.0 * t3)
            + self.to_way * (t3 - t2)
    }
}

/// One copy of a twig.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Twig {
    pub at: Vec3,
    /// Turns the twig's own space, in which it grows along Y and its upper
    /// side is Z, into the room's.
    pub turn: Quat,
    pub scale: f32,
    pub branch: u32,
    pub along: f32,
    /// Which of the kind's twigs it is.
    pub model: u32,
    /// A random number from 0 to 1. Twigs with a high one leave first, far
    /// from the camera.
    pub dice: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Crown {
    pub branches: Vec<Branch>,
    pub wood: Vec<Wood>,
    pub twigs: Vec<Twig>,
    /// The tree's own wood, which the crown does not draw.
    pub limbs: Vec<Limb>,
    pub arms: Vec<Arm>,
}

impl Crown {
    pub fn write(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        let counts = [
            self.branches.len(),
            self.wood.len(),
            self.twigs.len(),
            self.limbs.len(),
            self.arms.len(),
        ];
        for count in counts {
            out.extend((count as u32).to_le_bytes());
        }
        let mut words = |all: &[f32]| out.extend(all.iter().flat_map(|v| v.to_le_bytes()));
        for b in &self.branches {
            words(&[f32::from_bits(b.parent), b.on_parent]);
            words(&b.foot.to_array());
            words(&b.reach.to_array());
            words(&[b.gives, b.dice, f32::from_bits(b.arm)]);
        }
        for w in &self.wood {
            for v in [w.from, w.to, w.from_way, w.to_way] {
                words(&v.to_array());
            }
            words(&[w.from_radius, w.to_radius, f32::from_bits(w.branch)]);
            words(&[w.from_along, w.to_along, w.from_m]);
        }
        for t in &self.twigs {
            words(&t.at.to_array());
            words(&t.turn.to_array());
            words(&[t.scale, f32::from_bits(t.branch), t.along]);
            words(&[f32::from_bits(t.model), t.dice]);
        }
        for l in &self.limbs {
            words(&l.at.to_array());
            words(&[
                l.radius,
                f32::from_bits(l.parent),
                f32::from_bits(l.arm),
                l.bend,
            ]);
        }
        for a in &self.arms {
            words(&a.pivot.to_array());
            words(&a.reach.to_array());
            words(&[a.long, a.dice]);
        }
        out
    }

    /// Reads a crown's file, and says what is wrong with one that is not.
    pub fn read(bytes: &[u8]) -> Result<Crown, String> {
        let mut words = Words { left: bytes };
        if words.take::<8>()? != MAGIC {
            return Err("this is no crown file of this version".to_string());
        }
        let mut counts = [0; 5];
        for count in &mut counts {
            *count = words.number()? as usize;
        }
        let need =
            counts[0] * 44 + counts[1] * 72 + counts[2] * 48 + counts[3] * 28 + counts[4] * 32;
        if words.left.len() != need {
            return Err(format!(
                "it should hold {need} more bytes and holds {}",
                words.left.len()
            ));
        }
        let mut crown = Crown::default();
        for own in 0..counts[0] as u32 {
            let branch = Branch {
                parent: words.number()?,
                on_parent: words.real()?,
                foot: words.vec3()?,
                reach: words.vec3()?,
                gives: words.real()?,
                dice: words.real()?,
                arm: words.number()?,
            };
            // The movement follows a branch's parents, so they come first.
            if branch.parent != NO_BRANCH && branch.parent >= own {
                return Err(format!("the branch {own} stands before its parent"));
            }
            crown.branches.push(branch);
        }
        for _ in 0..counts[1] {
            crown.wood.push(Wood {
                from: words.vec3()?,
                to: words.vec3()?,
                from_way: words.vec3()?,
                to_way: words.vec3()?,
                from_radius: words.real()?,
                to_radius: words.real()?,
                branch: words.number()?,
                from_along: words.real()?,
                to_along: words.real()?,
                from_m: words.real()?,
            });
        }
        for _ in 0..counts[2] {
            crown.twigs.push(Twig {
                at: words.vec3()?,
                turn: Quat::from_array([
                    words.real()?,
                    words.real()?,
                    words.real()?,
                    words.real()?,
                ]),
                scale: words.real()?,
                branch: words.number()?,
                along: words.real()?,
                model: words.number()?,
                dice: words.real()?,
            });
        }
        for _ in 0..counts[3] {
            crown.limbs.push(Limb {
                at: words.vec3()?,
                radius: words.real()?,
                parent: words.number()?,
                arm: words.number()?,
                bend: words.real()?,
            });
        }
        for _ in 0..counts[4] {
            crown.arms.push(Arm {
                pivot: words.vec3()?,
                reach: words.vec3()?,
                long: words.real()?,
                dice: words.real()?,
            });
        }
        let arms = crown.arms.len() as u32;
        let mut held =
            (crown.branches.iter().map(|b| b.arm)).chain(crown.limbs.iter().map(|l| l.arm));
        if held.any(|arm| arm != NO_ARM && arm >= arms) {
            return Err("a part names an arm that the file does not have".to_string());
        }
        let branches = crown.branches.len() as u32;
        let named =
            (crown.wood.iter().map(|w| w.branch)).chain(crown.twigs.iter().map(|t| t.branch));
        if named.into_iter().any(|branch| branch >= branches) {
            return Err("a part names a branch that the file does not have".to_string());
        }
        Ok(crown)
    }
}

struct Words<'a> {
    left: &'a [u8],
}

impl Words<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let (first, left) = self
            .left
            .split_first_chunk::<N>()
            .ok_or("the file ends too early")?;
        self.left = left;
        Ok(*first)
    }

    fn number(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take()?))
    }

    fn real(&mut self) -> Result<f32, String> {
        let value = f32::from_le_bytes(self.take()?);
        value
            .is_finite()
            .then_some(value)
            .ok_or_else(|| "it holds something that is not a number".to_string())
    }

    fn vec3(&mut self) -> Result<Vec3, String> {
        Ok(Vec3::new(self.real()?, self.real()?, self.real()?))
    }
}

/// Random numbers that are the same on every machine (splitmix64).
#[derive(Clone)]
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x5851_f42d_4c95_7f2d)
    }

    /// From 0 to 1.
    pub fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn between(&mut self, [low, high]: [f32; 2]) -> f32 {
        low + (high - low) * self.roll()
    }

    /// A way with no preference.
    pub fn way(&mut self) -> Vec3 {
        let z = self.between([-1.0, 1.0]);
        let turn = self.roll() * std::f32::consts::TAU;
        let across = (1.0 - z * z).max(0.0).sqrt();
        Vec3::new(across * turn.cos(), across * turn.sin(), z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crown_reads_as_it_was_written() {
        let branch = Branch {
            parent: NO_BRANCH,
            on_parent: 0.5,
            arm: 0,
            foot: Vec3::X,
            reach: Vec3::Y,
            gives: 0.1,
            dice: 0.3,
        };
        let crown = Crown {
            branches: vec![branch],
            wood: vec![Wood {
                from: Vec3::X,
                to: Vec3::Y,
                from_way: Vec3::Z,
                to_way: Vec3::Z,
                from_radius: 0.02,
                to_radius: 0.01,
                branch: 0,
                from_along: 0.0,
                to_along: 1.0,
                from_m: 0.0,
            }],
            twigs: vec![Twig {
                at: Vec3::Y,
                turn: Quat::IDENTITY,
                scale: 1.0,
                branch: 0,
                along: 1.0,
                model: 2,
                dice: 0.7,
            }],
            limbs: vec![Limb {
                at: Vec3::Z,
                radius: 0.4,
                parent: NO_BRANCH,
                arm: 0,
                bend: 0.2,
            }],
            arms: vec![Arm {
                pivot: Vec3::Z,
                reach: Vec3::X,
                long: 1.2,
                dice: 0.6,
            }],
        };
        let bytes = crown.write();
        assert_eq!(Crown::read(&bytes), Ok(crown));
        assert!(Crown::read(&bytes[..bytes.len() - 1]).is_err());
    }
}
