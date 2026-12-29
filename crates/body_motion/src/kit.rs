//! A body and what it holds, with its hands fitted once to each weapon.

use std::sync::Arc;

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use glam::Vec3;

use crate::cup::Cup;
use crate::figure::Side;
use crate::grip::{Grasp, Grip};
use crate::hold::Holding;
use crate::near::Field;
use crate::physique::Physique;
use crate::pose::{Joint, Pose, locals};
use crate::second::Takes;
use crate::settle::Hands;
use crate::support::Support;

/// The shape of a weapon in its own space. The hand's weapon node is its
/// origin.
#[derive(Debug, Clone)]
pub struct Weapon {
    pub field: Field,
    /// A gun has a barrel along +Y. Everything else is held as a hilt.
    pub gun: bool,
}

pub use body_fit::triangles;

/// No hand takes a weapon farther than this from its grip (metres).
const REACHED: f32 = 0.8;

impl Weapon {
    /// `triangles` are in the space of the hand's weapon node.
    pub fn new(triangles: &[[Vec3; 3]], gun: bool) -> Weapon {
        let near = |t: &&[Vec3; 3]| {
            let (low, high) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
            low.max_element() < REACHED && high.min_element() > -REACHED
        };
        let near: Vec<[Vec3; 3]> = triangles.iter().filter(near).copied().collect();
        Weapon {
            field: Field::new(&near, 0.003, (0.06, REACHED)),
            gun,
        }
    }
}

/// How the left hand takes the right hand's weapon.
#[derive(Debug, Clone)]
pub enum Taken {
    Hilt(Grasp),
    Gun(Support),
    Cup(Cup),
}

/// Both hands round what a body holds.
#[derive(Debug, Clone, Default)]
pub struct Grips {
    /// Left and right.
    weapons: [Option<Arc<Weapon>>; 2],
    pub hands: [Option<Grasp>; 2],
    pub second: Option<Taken>,
}

impl Grips {
    /// `own` is how much the pose was made for this body's own arms (0 to 1),
    /// as Jedi Academy's poses are. KOTOR's clips are made for others.
    pub fn hands(&self, own: f32) -> Hands<'_> {
        let holding = |side: Side| {
            let (weapon, grasp) = (&self.weapons[side.index()], &self.hands[side.index()]);
            Some(Holding {
                weapon: &weapon.as_ref()?.field,
                grasp: grasp.as_ref()?,
            })
        };
        Hands {
            left: holding(Side::Left),
            right: holding(Side::Right),
            second: self.second.as_ref().map(|taken| match taken {
                Taken::Hilt(own) => Takes::Hilt(own),
                Taken::Gun(support) => Takes::Gun(support),
                Taken::Cup(cup) => Takes::Cup(cup),
            }),
            own,
            eyes: false,
            hits: false,
            both: None,
            fingers: None,
        }
    }
}

/// The numbers of KOTOR's ready stances (`g<number>r1`) with a weapon in each
/// hand.
const PAIRS: [u8; 2] = [4, 6];
const DUAL: u8 = 4;
/// The number of a single pistol's ready stance.
const PISTOL: u8 = 5;
/// The highest number of a ready stance.
const STANCES: u8 = 11;

/// A body with its ready stances.
#[derive(Debug, Clone)]
pub struct Kit {
    pub physique: Physique,
    /// The body in the ready stance of each number.
    stances: Vec<Option<Vec<Joint>>>,
}

impl Kit {
    /// `None` for a body that is not one of the new ones. `ready` gives
    /// KOTOR's ready stance of a number.
    pub fn new(ir: &ModelIr, ready: &dyn Fn(u8) -> Option<Arc<AnimationIr>>) -> Option<Kit> {
        let physique = Physique::of(ir)?;
        let stances = (0..=STANCES)
            .map(|number| {
                let clip = ready(number)?;
                Some(locals(ir, &clip, &clip.bind(ir), 0.0))
            })
            .collect();
        Some(Kit { physique, stances })
    }

    pub fn stance(&self, wield: u8) -> &[Joint] {
        (self
            .stances
            .get(usize::from(wield))
            .and_then(Option::as_ref))
        .unwrap_or(&self.physique.skeleton.rest)
    }

    /// Fits the hands round `weapons` (left and right), which KOTOR holds in
    /// the ready stance `wield`. This takes up to a second.
    pub fn grips(&self, wield: u8, weapons: [Option<Arc<Weapon>>; 2]) -> Grips {
        self.second(wield, self.own(wield, weapons))
    }

    /// Fits each hand round its own weapon.
    pub(crate) fn own(&self, wield: u8, weapons: [Option<Arc<Weapon>>; 2]) -> Grips {
        let physique = &self.physique;
        let stance = self.stance(wield);
        let hands = [Side::Left, Side::Right].map(|side| {
            let weapon = weapons[side.index()].as_ref()?;
            let grip = Grip {
                weapon: &weapon.field,
                gun: weapon.gun,
                turn: stance[physique.arms[side.index()].weapon].turn,
            };
            Some(physique.grasp(side, grip))
        });
        Grips {
            weapons,
            hands,
            second: None,
        }
    }

    /// Fits the left hand to the right hand's weapon in `grips` too, where it
    /// takes hold of that.
    pub(crate) fn second(&self, wield: u8, mut grips: Grips) -> Grips {
        let physique = &self.physique;
        let stance = self.stance(wield);
        grips.second = match &grips.weapons {
            // The barrel of a pistol can be long enough to fool the search
            // for a rifle's fore-end. Its stance leaves that hand free.
            [None, Some(weapon)] if wield == PISTOL && weapon.gun => grips.hands
                [Side::Right.index()]
            .as_ref()
            .map(|grasp| Taken::Cup(physique.cup(&weapon.field, grasp))),
            [None, Some(weapon)] if !PAIRS.contains(&wield) && weapon.gun => {
                let pose = Pose::new(&physique.skeleton, stance.to_vec());
                let near = physique.near(&pose, 0.0);
                let hangs = pose.global[physique.arms[Side::Right.index()].weapon];
                let elbow = hangs
                    .inverse()
                    .point(pose.at(physique.arms[Side::Left.index()].fore));
                physique.support(&weapon.field, near, elbow).map(Taken::Gun)
            }
            [None, Some(weapon)] if !PAIRS.contains(&wield) => {
                // The left hand holds the hilt as it holds its own.
                let turn = self.stance(DUAL)[physique.arms[Side::Left.index()].weapon].turn;
                let grip = Grip {
                    weapon: &weapon.field,
                    gun: false,
                    turn,
                };
                Some(Taken::Hilt(physique.grasp(Side::Left, grip)))
            }
            _ => None,
        };
        grips
    }
}
