//! The clips of ordinary life: leaning, sitting, working, talking and
//! reacting. A clip says where hips, chest, head, feet and hands are, and
//! this crate puts any of the games' human-shaped bodies into it with the
//! body's own proportions, so one clip serves a person, a Rodian and a
//! Gran. A `.glb` character on Unreal's or Mixamo's skeleton takes the same
//! clips (`glb`).

pub mod body;
pub mod check;
pub mod clip;
pub mod glb;
pub mod joints;
pub mod solve;

pub use body::Body;
pub use clip::Clip;
