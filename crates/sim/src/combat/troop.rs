//! Gunner AI pacing state re-exported from [`sim_world::combat::troop`] and
//! its snapshot wire codec. Real-time gunner pacing logic lives in
//! `combat_action::mind::troop`.

use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

pub use sim_world::combat::troop::{Troop, spread, spread_with_rules};

pub(crate) trait TroopWire {
    fn encode(&self, out: &mut Writer);
    fn decode(input: &mut Reader) -> Result<Troop, DecodeError>;
}

impl TroopWire for Troop {
    fn encode(&self, out: &mut Writer) {
        out.u32(self.rated);
        out.u8(self.aim as u8);
        for time in [self.aim_at, self.sight_check_at, self.shot_at] {
            out.u64(time);
        }
        write_fixed(out, self.spot.as_ref(), &[0.0; 3], |spot, out| {
            for value in spot {
                out.f32(*value);
            }
        });
        out.u8(self.burst);
        out.u32(self.pace_ms);
        out.u8(u8::from(self.sees));
    }

    fn decode(input: &mut Reader) -> Result<Troop, DecodeError> {
        Ok(Troop {
            rated: input.u32()?,
            aim: input.u8()? as i8,
            aim_at: input.u64()?,
            sight_check_at: input.u64()?,
            shot_at: input.u64()?,
            spot: read_fixed(
                input,
                &[0.0; 3],
                |input| Ok([input.f32()?, input.f32()?, input.f32()?]),
                "troop spot flag",
            )?,
            burst: input.u8()?,
            pace_ms: input.u32()?,
            sees: input.u8()? != 0,
        })
    }
}
