//! What the game and kjk Studio know of `body_motion`, the code that sets a
//! posed body's feet on the floor and its hands round its weapons.
//!
//! `body_motion` changes often while the bodies are made. Nothing in the game
//! depends on it, only on the traits here, so that an edit there compiles
//! `body_motion` and the two programs (`crates/launcher` and
//! `crates/studio`), and not the game. Each program hands the code in with
//! `install` before it starts. Without it every body moves as its clips have
//! it.

use std::any::Any;
use std::sync::{Arc, OnceLock};

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use glam::{Affine3A, Mat3, Quat, Vec3};

/// A place and a turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Joint {
    pub at: Vec3,
    pub turn: Quat,
}

impl Joint {
    pub const IDENTITY: Joint = Joint {
        at: Vec3::ZERO,
        turn: Quat::IDENTITY,
    };

    pub fn then(self, local: Joint) -> Joint {
        Joint {
            at: self.at + self.turn * local.at,
            turn: (self.turn * local.turn).normalize(),
        }
    }

    pub fn inverse(self) -> Joint {
        let turn = self.turn.inverse();
        Joint {
            at: -(turn * self.at),
            turn,
        }
    }

    pub fn point(self, p: Vec3) -> Vec3 {
        self.at + self.turn * p
    }

    pub fn affine(self) -> Affine3A {
        Affine3A::from_rotation_translation(self.turn, self.at)
    }
}

/// Every joint's place under its parent at `at` seconds of a clip, which is
/// bound to the model.
pub fn locals(ir: &ModelIr, clip: &AnimationIr, bound: &[Option<usize>], at: f32) -> Vec<Joint> {
    (ir.nodes.iter().zip(bound))
        .map(|(node, track)| {
            let rest = (node.translation, node.rotation);
            let (place, turn) = clip.local(*track, rest, ir.animation_scale, at);
            let turn = Quat::from_array(turn);
            Joint {
                at: Vec3::from_array(place),
                turn: if turn.length_squared() > 1e-8 {
                    turn.normalize()
                } else {
                    Quat::IDENTITY
                },
            }
        })
        .collect()
}

/// The triangles of a weapon's model without the planes of its blades.
pub fn triangles(ir: &ModelIr) -> Vec<[Vec3; 3]> {
    let blades: Vec<&str> = ir.saber_textures().collect();
    let mut triangles = Vec::new();
    for mesh in &ir.meshes {
        if mesh.texture.as_deref().is_some_and(|t| blades.contains(&t)) {
            continue;
        }
        let m = &ir.nodes[mesh.node].world;
        let axis = |n: usize| Vec3::new(m[0][n], m[1][n], m[2][n]);
        let node =
            Affine3A::from_mat3_translation(Mat3::from_cols(axis(0), axis(1), axis(2)), axis(3));
        let at = |i: u32| node.transform_point3(Vec3::from_array(mesh.positions[i as usize]));
        triangles.extend((mesh.indices.as_chunks::<3>().0.iter()).map(|t| t.map(at)));
    }
    triangles
}

/// The side of a weapon node, 0 for the left hand's and 1 for the right
/// hand's.
pub fn side(weapon_node: &str) -> Option<usize> {
    match weapon_node.to_ascii_lowercase().as_str() {
        "lhand" => Some(0),
        "rhand" => Some(1),
        _ => None,
    }
}

/// The floor under a body, at the height 0 of its model's space.
#[derive(Debug, Clone, Copy)]
pub struct Floor {
    /// Seconds since the last pose.
    pub step: f32,
    /// How the ground has moved under the model since then: a point that
    /// stands on the ground was at `p` and is now at `moved.point(p)`.
    pub moved: Joint,
    /// How much the body is on the ground (0 to 1).
    pub share: f32,
    /// How much the pose was made for this body's own legs (0 to 1).
    pub own: f32,
    /// The soles of the body that such a pose comes from.
    pub soles: Option<Soles>,
}

/// The soles of another body in this one's model space, as large as this
/// body's legs, left and right (metres).
pub type Soles = [[Vec3; 8]; 2];

/// A weapon in the space of the hand's weapon node.
#[derive(Debug, Clone)]
pub struct Weapon {
    pub triangles: Vec<[Vec3; 3]>,
    /// It is held by a gun's grip.
    pub gun: bool,
}

/// How the pose of a body's arms was made.
#[derive(Debug, Clone, Copy)]
pub struct Manner {
    /// How much it was made for this body's own arms (0 to 1).
    pub own: f32,
    /// The body is seen through its own eyes.
    pub eyes: bool,
    /// The weapons are where they hit. They stay where the pose had them
    /// before `Fitting::stand` moved the body.
    pub hits: bool,
    /// How much the body that such a pose comes from has its left hand on the
    /// right hand's hilt (0 to 1). `None` where that is not known.
    pub second: Option<f32>,
    /// How far the fingers of that body bend. `None` where that is not known.
    pub fingers: Option<Fingers>,
}

/// How far the fingers of a body bend at the knuckle and at the middle joint
/// (radians, none for a straight finger), of the left and the right hand:
/// first the index finger, then the other three together.
pub type Fingers = [[[f32; 2]; 2]; 2];

/// Both hands closed round what they hold, as `Body::grips` made it.
pub type Grips = Arc<dyn Any + Send + Sync>;

/// The code that fits bodies.
pub trait Bodies: Sync {
    /// Whether the model is one of the bodies that it fits.
    fn knows(&self, ir: &ModelIr) -> bool;

    /// Prepares a body. `ready` gives KOTOR's ready stance of a number. This
    /// takes up to a second.
    fn body(
        &self,
        ir: &ModelIr,
        ready: &dyn Fn(u8) -> Option<Arc<AnimationIr>>,
    ) -> Option<Arc<dyn Body>>;

    /// The bones of a body that no clip moves.
    fn bones(&self, ir: &ModelIr) -> Option<Arc<dyn Bones>>;
}

/// A body that is ready to be fitted. Its joints are its model's nodes, in
/// the model's order.
pub trait Body: Send + Sync {
    /// Its joints at rest, each under its parent.
    fn rest(&self) -> &[Joint];

    /// How the ground runs under it while it walks or runs in one place
    /// through `poses`, `step` seconds apart (metres each second).
    fn runs_under(&self, poses: &[Vec<Joint>], step: f32) -> Vec3;

    /// Closes the hands round `weapons` (left and right), which KOTOR holds
    /// in the ready stance `wield`. This takes up to a second, and most of it
    /// is the search for the left hand's place on the right hand's weapon.
    /// `soon` gets each hand round its own weapon before that search begins.
    fn grips(&self, wield: u8, weapons: [Option<Weapon>; 2], soon: &dyn Fn(Grips)) -> Grips;

    /// One character with this body, before its first pose.
    fn starts(self: Arc<Self>) -> Box<dyn Fitting>;
}

/// One character's feet and hands from pose to pose. Every joint in `local`
/// is under its parent.
pub trait Fitting: Send + Sync {
    /// Plants the feet. Before `hands` in each pose.
    fn stand(&mut self, local: &mut Vec<Joint>, floor: Floor);

    /// The feet are not on a floor that `stand` knows. In the place of `stand`.
    fn lift(&mut self, local: &mut Vec<Joint>);

    /// A staged cutscene puts the body on its marks. The feet go where KOTOR's
    /// own body has them in the same pose. In the place of `stand`.
    fn marks(&mut self, local: &mut Vec<Joint>);

    /// Closes the hands round what they hold and takes the arms out of the
    /// body, `step` seconds after the last pose.
    fn hands(&mut self, local: &mut Vec<Joint>, step: f32, grips: Option<&Grips>, how: Manner);

    /// Whether the left hand holds the right hand's weapon.
    fn second(&self) -> bool;

    /// How much each foot is planted (0 to 1), left and right.
    fn planted(&self) -> [f32; 2];
}

/// How far the upper arm and the forearm of each arm are twisted in the last
/// pose (radians). A new body starts with the default.
#[derive(Debug, Clone, Copy, Default)]
pub struct Wound(pub [[f32; 2]; 2]);

/// The bones of a body that no clip moves.
pub trait Bones: Send + Sync {
    /// The body's joints at rest, each under its parent.
    fn rest(&self) -> &[Joint];

    /// Places them by the other bones. `wound` goes from pose to pose.
    fn drive(&self, local: &mut Vec<Joint>, wound: &mut Wound);
}

static BODIES: OnceLock<&'static dyn Bodies> = OnceLock::new();

/// Hands in the code that fits bodies. A program calls it once, before it
/// starts. A second call changes nothing.
pub fn install(bodies: &'static dyn Bodies) {
    let _ = BODIES.set(bodies);
}

/// The code that fits bodies, where the program has handed it in.
pub fn bodies() -> Option<&'static dyn Bodies> {
    BODIES.get().copied()
}
