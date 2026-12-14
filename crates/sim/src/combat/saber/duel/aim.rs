//! Targeted-block wire decoder and shared helpers re-exported from
//! [`sim_world::saber::duel`].

use crate::wire::{DecodeError, Reader};

pub use sim_world::saber::duel::{
    AimSide as Side, Near, Turn, aim_side, aim_sides as sides,
    aim_sides_with_rules as sides_with_rules, aim_window_ms as window_ms,
    aim_window_ms_with_rules as window_ms_with_rules, aimed, swing_side, swing_side_with_rules,
    swinging, threat, threat_range, threat_range_with_rules,
};

pub(crate) trait TurnWire: Sized {
    fn decode(input: &mut Reader) -> Result<Self, DecodeError>;
}

impl TurnWire for Turn {
    fn decode(input: &mut Reader) -> Result<Turn, DecodeError> {
        if !input.since(crate::since::snapshot::FEAT_TARGETED_BLOCKS) {
            return Ok(Turn::NONE);
        }
        let at = input.at();
        match input.u8()? {
            0 => return Ok(Turn::NONE),
            2 => return Ok(Turn::KEYED),
            1 => {}
            _ => return Err(input.invalid("camera turn", at)),
        }
        let at = input.at();
        let aimed = match input.u8()? {
            0 => false,
            1 => true,
            _ => return Err(input.invalid("camera turn aim", at)),
        };
        let aim = input.f32()?;
        let mut turn = Turn {
            aim: aimed.then_some(aim),
            part: input.u64()?,
            ..Turn::HELD
        };
        for slot in &mut turn.parts {
            *slot = [input.u32()? as i32, input.u32()? as i32];
        }
        Ok(turn)
    }
}
