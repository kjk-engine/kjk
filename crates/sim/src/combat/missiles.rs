//! Bolt wire encoding (data types live in [`sim_world::combat::missiles`]).

pub use sim_world::combat::missiles::*;

use crate::combat::grenades::Lob;
use crate::snapshot::SimId;
use crate::wire::{DecodeError, Reader, Writer};

pub(crate) trait MissileWire: Sized {
    fn encode(&self, out: &mut Writer);
    fn decode(input: &mut Reader) -> Result<Self, DecodeError>;
}

impl MissileWire for Missile {
    fn encode(&self, out: &mut Writer) {
        out.u32(self.owner.0);
        crate::combat::sheet::encode_weapon(&self.weapon, out);
        out.u32(self.cadence_ms);
        out.u16(self.share);
        for value in self.base.iter().chain(&self.velocity) {
            out.f32(*value);
        }
        out.u64(self.from_ms);
        out.f32(self.half_size);
        out.u8(u8::from(self.blockable));
        out.u64(self.until_ms);
        crate::wire::write_fixed(out, self.lob.as_ref(), &Lob::BLANK, Lob::encode);
        crate::wire::write_fixed(out, self.held.as_ref(), &Held::BLANK, Held::encode);
        out.u8(u8::from(self.scripted));
        out.u8(u8::from(self.power));
    }

    fn decode(input: &mut Reader) -> Result<Missile, DecodeError> {
        let owner = SimId(input.u32()?);
        let weapon = crate::combat::sheet::decode_weapon(input)?;
        let cadence_ms = input.u32()?;
        let share = input.u16()?;
        let mut values = [0.0f32; 6];
        for value in &mut values {
            *value = input.f32()?;
        }
        let from_ms = input.u64()?;
        let half_size = input.f32()?;
        let at = input.at();
        let blockable = match input.u8()? {
            0 => false,
            1 => true,
            _ => return Err(input.invalid("blockable flag", at)),
        };
        Ok(Missile {
            owner,
            weapon,
            cadence_ms,
            share,
            base: [values[0], values[1], values[2]],
            from_ms,
            velocity: [values[3], values[4], values[5]],
            half_size,
            blockable,
            until_ms: input.u64()?,
            lob: crate::wire::read_fixed(input, &Lob::BLANK, |r| Lob::decode(r), "lob flag")?,
            held: crate::wire::read_fixed(
                input,
                &Held::BLANK,
                |r| Held::decode(r),
                "held bolt flag",
            )?,
            scripted: input.u8()? != 0,
            power: input.since(crate::since::snapshot::FIX_COMBAT_FEEL) && input.u8()? != 0,
        })
    }
}
