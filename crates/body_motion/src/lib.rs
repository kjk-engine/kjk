//! Fits a posed body to its world. An animation is made for one body: the
//! retail bodies of KOTOR, Jedi Academy's Kyle, or a mannequin. On a body
//! with other proportions its feet slide and float, its arms go into the
//! hips, and its hands miss the weapon. `Settle` corrects each pose after the
//! clips were laid over each other, so it serves every kind of clip:
//!
//! - **Feet** (`feet`): a sole that stands still in the clip stands still on
//!   the ground, on its floor.
//!   In a staged cutscene it stands where KOTOR's own body has it (`marks`).
//! - **Arms** (`arms`): a forearm or a hand that goes into the body is
//!   pushed out of it, the elbow and the wrist sharing the way.
//! - **Hands** (`grip`, `hold`, `support`, `second`): the hand comes to the
//!   weapon that hangs from it and closes round it. The left hand takes hold
//!   of the right hand's weapon where the clip has it there.
//! - **Weapons** (`clear`): a hilt or a gun that goes into the body is pushed
//!   out of it with its hand.
//! - **Fingers** (`beside`, `astray`): the fingers of a hand that holds nothing
//!   bend out of the other hand's weapon and out of the body.
//! - **Both hands** (`apart`): the left hand goes round the right one and not
//!   through it. A right hand that lies on the left upper arm stays out of it
//!   (`folded`).
//! - **Upper arms** (`roll`): roll so that the elbows bend forward.
//! - **Extra bones** (`drive`): bones that no clip moves keep the limbs in
//!   shape.
//!
//! The game, Studio and `motion_audit` run the same code. It changes what is
//! drawn. The rules of a fight never see it.
//!
//! The game and Studio reach it through `body_fit`, and their programs hand
//! it in (`install`). So an edit here does not compile the game again.

mod apart;
pub mod arms;
mod astray;
mod beside;
mod clear;
pub mod clench;
pub mod cup;
pub mod drive;
pub mod feet;
pub mod figure;
pub mod finger;
mod folded;
pub mod grip;
pub mod guard;
pub mod hold;
pub mod install;
pub mod kit;
mod lay;
mod marks;
pub mod near;
pub mod original;
pub mod physique;
pub mod pose;
mod quiet;
pub mod roll;
pub mod second;
pub mod settle;
pub mod solid;
mod spread;
pub mod support;
