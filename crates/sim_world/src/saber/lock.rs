//! Saber lock state (`Lock`).

use sim_core::SimId;
use sim_core::wire::{ByteReader, DecodeError, Writer};

use crate::motion::Anim;

/// One side of a saber lock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lock {
    pub enemy: SimId,
    pub anim: Anim,
    pub frame: i32,
    pub hits: u8,
    pub advance: bool,
    pub pressed: bool,
    pub checked_ms: u64,
}

impl Lock {
    pub const BLANK: Lock = Lock {
        enemy: SimId(0),
        anim: Anim::BOTH_STAND1,
        frame: 0,
        hits: 0,
        advance: false,
        pressed: false,
        checked_ms: 0,
    };

    pub fn encode(&self, out: &mut Writer) {
        out.u32(self.enemy.0);
        out.u16(self.anim.index());
        out.u32(self.frame as u32);
        out.u8(self.hits);
        out.u8(u8::from(self.advance));
        out.u8(u8::from(self.pressed));
        out.u64(self.checked_ms);
    }

    pub fn decode(input: &mut ByteReader) -> Result<Lock, DecodeError> {
        let enemy = SimId(input.u32()?);
        let at = input.at();
        let anim = Anim::from_index(input.u16()?).ok_or(input.invalid("lock animation", at))?;
        let frame = input.u32()? as i32;
        let hits = input.u8()?;
        let mut flag = |what| {
            let at = input.at();
            match input.u8()? {
                0 => Ok(false),
                1 => Ok(true),
                _ => Err(input.invalid(what, at)),
            }
        };
        let advance = flag("lock advance flag")?;
        let pressed = flag("lock press flag")?;
        Ok(Lock {
            enemy,
            anim,
            frame,
            hits,
            advance,
            pressed,
            checked_ms: input.u64()?,
        })
    }
}
