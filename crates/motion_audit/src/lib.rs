//! Measures every humanoid clip on a skinned body, without the game and
//! without a graphics card.
//!
//! A clip is played on the body that is tested and on the body it was made
//! for (the original). Both are skinned point by point, sixty times a
//! second. Every check compares the two, because a fault that the original
//! has too is not a fault of the new body.

pub use body_motion::{figure, near};

pub mod checks;
pub mod clips;
pub mod corners;
pub mod facts;
pub mod holes;
pub mod looked;
pub mod picture;
pub mod report;
pub mod run;
pub mod source;
pub mod subject;
pub mod tool;
pub mod turns;
pub mod weapon;
