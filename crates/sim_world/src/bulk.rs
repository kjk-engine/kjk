//! Model bounding box (`Bulk`) for non-JA-posed bodies and placeables.

use crate::math::{DetFloat as _, fmax};
use sim_core::wire::{ByteReader, DecodeError, Writer};

/// Where a model is drawn, in its own axes (metres; `ObjectData::body`,
/// `world::body`): a non-JA creature's collision box (its model's meshes in
/// their nodes' rest places) or a placeable's drawn mesh box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bulk {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl From<[f32; 6]> for Bulk {
    /// A box written as its least corner, then its greatest.
    #[inline]
    fn from(b: [f32; 6]) -> Bulk {
        Bulk {
            min: [b[0], b[1], b[2]],
            max: [b[3], b[4], b[5]],
        }
    }
}

impl Bulk {
    /// What an absent bulk is written as.
    pub const BLANK: Bulk = Bulk {
        min: [0.0; 3],
        max: [0.0; 3],
    };

    #[inline]
    pub fn encode(&self, out: &mut Writer) {
        self.min.iter().chain(&self.max).for_each(|v| out.f32(*v));
    }

    #[inline]
    pub fn decode(input: &mut ByteReader) -> Result<Bulk, DecodeError> {
        let mut v = [0.0; 6];
        for value in &mut v {
            *value = input.f32()?;
        }
        Ok(Bulk {
            min: [v[0], v[1], v[2]],
            max: [v[3], v[4], v[5]],
        })
    }

    /// Its box turned to `yaw` (degrees; the model faces +Y at 90) and
    /// stood with its soles at `soles` (metres): the box round that, in
    /// the world's axes.
    #[inline]
    pub fn placed(&self, soles: [f32; 3], yaw: f32) -> ([f32; 3], [f32; 3]) {
        let (sin, cos) = crate::math::sin_cos_deg(yaw - 90.0);
        let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
        for (x, y) in [
            (self.min[0], self.min[1]),
            (self.max[0], self.min[1]),
            (self.min[0], self.max[1]),
            (self.max[0], self.max[1]),
        ] {
            let turned = [x * cos - y * sin, x * sin + y * cos];
            for axis in 0..2 {
                min[axis] = min[axis].fmin(soles[axis] + turned[axis]);
                max[axis] = max[axis].fmax(soles[axis] + turned[axis]);
            }
        }
        (min[2], max[2]) = (soles[2] + self.min[2], soles[2] + self.max[2]);
        (min, max)
    }

    /// How far it reaches from its middle across, either way (metres): the
    /// larger of its half-sizes along the model's axes.
    #[inline]
    pub fn reach(&self) -> f32 {
        (0..2)
            .map(|axis| self.min[axis].abs().fmax(self.max[axis].abs()))
            .fold(0.0, fmax)
    }
}
