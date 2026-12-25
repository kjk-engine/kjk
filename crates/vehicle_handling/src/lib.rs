//! The handling models that come with kjk.
//!
//! - [`Hover`] moves swoop bikes, speeder bikes and landspeeders.
//! - [`Wheeled`] moves vehicles with wheels or tracks.
//! - [`Walker`] moves vehicles that walk on legs.
//! - [`Rail`] moves vehicles along a path, such as trains.
//! - [`Atmosphere`] moves ships that fly in air.
//! - [`Space`] moves ships in a vacuum.
//!
//! Every model runs the same four steps. It reads what the pilot wants from the
//! control frame. An assist turns that into the thrust that is needed. The
//! limits of the craft cut the thrust. Then the body moves for one tick, first
//! its speed and then its place.

mod atmosphere;
mod drive;
mod ground;
mod hover;
pub mod outside;
pub mod rail;
mod slide;
mod space;
pub mod walker;
pub mod wheeled;

pub use atmosphere::Atmosphere;
pub use hover::Hover;
pub use rail::Rail;
pub use space::Space;
pub use walker::Walker;
pub use wheeled::Wheeled;

use sim_core::math::{Vec3, dot, fclamp, scale, sub};

/// The largest value of [`sim_world::craft::ControlFrame::translate`].
const FULL_TRANSLATE: f32 = 127.0;
/// The largest value of [`sim_world::craft::ControlFrame::rotate`].
const FULL_ROTATE: f32 = 32_767.0;

const RADIANS: f32 = std::f32::consts::PI / 180.0;

/// `from` moved towards `to` by at most `step`.
fn toward(from: f32, to: f32, step: f32) -> f32 {
    from + fclamp(to - from, -step, step)
}

/// The part of `v` that is at a right angle to the unit vector `n`.
fn across(v: Vec3, n: Vec3) -> Vec3 {
    sub(v, scale(n, dot(v, n)))
}

/// `v` with a length of 1. A vector that is almost zero has no direction.
fn unit(v: Vec3) -> Option<Vec3> {
    let length = dot(v, v).sqrt();
    (length > 1e-6).then(|| scale(v, 1.0 / length))
}

/// Refuses a boost that is slower than the top speed.
fn boost_is_faster(top: f32, boost: f32) -> Result<(), (&'static str, String)> {
    if boost > 0.0 && boost < top {
        return Err((
            "boost_speed_m_s",
            format!("it is {boost}, which is slower than the top speed of {top}"),
        ));
    }
    Ok(())
}
