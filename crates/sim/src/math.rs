//! The sim's vector helpers and JA's short angles, built from `+ - * /`,
//! `sqrt`, comparisons and rounding to whole numbers alone, so every
//! platform computes the same bits (`docs/SIM.md`). The trigonometry is
//! `collision::trig`'s, re-exported: one implementation for the sim and
//! the level it moves in. The other functions are `sim_core::math`'s.

pub use collision::trig::{angle_vectors, atan2_deg, sin_cos_deg};
pub use sim_core::math::*;
