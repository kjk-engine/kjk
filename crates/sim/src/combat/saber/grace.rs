//! Defender grace (`docs/COMBAT.md`, C19). A remote player
//! sees a blow wind up as late as its view lags, so a blade's hit on one who
//! could block it (a sweep of a move that is not a special) is held for
//! g = min(its view lag, `GRACE_MS`), in ticks. If
//! during the hold a command of its comes that was made while it looked at
//! the world before the hit (the command's tick less its view lag is before
//! the hit's tick) and leaves it blocking the blow by state (C6, the test the
//! sweep makes), the hit becomes a block; otherwise it lands when the hold
//! ends. Only blocks get grace, never movement: where the blow met the body
//! stays where it met it.
//!
//! Held hits are the defender's (`Fighter::grace`), so they ride in the
//! snapshot: a save or a prediction's restore during a hold keeps them. A
//! fighter holds `HELD`; a hit held when all are taken lands the oldest at
//! once. A player on the host (no view lag) holds nothing, so solo and
//! lockstep runs are as they were.

use crate::snapshot::SimId;
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

use super::{Move, Style};

pub use sim_world::saber::grace::{GRACE_MS, Grace, HELD, Held, hold, saw_before, wait};

fn encode_held(held: &Held, out: &mut Writer) {
    out.u32(held.by.0);
    out.u64(held.tick);
    out.u8(held.wait);
    out.u8(held.hand);
    out.u8(held.style as u8);
    out.u16(held.share);
    out.u32(held.cadence_ms);
    for value in held.point.iter().chain(&held.direction) {
        out.f32(*value);
    }
    out.u16(held.swung.index());
}

fn decode_held(input: &mut Reader) -> Result<Held, DecodeError> {
    let by = SimId(input.u32()?);
    let tick = input.u64()?;
    let wait = input.u8()?;
    let hand = input.u8()?;
    let at = input.at();
    let style = Style::from_index(input.u8()?).ok_or(input.invalid("held style", at))?;
    let share = input.u16()?;
    let cadence_ms = input.u32()?;
    let mut values = [0.0f32; 6];
    for value in &mut values {
        *value = input.f32()?;
    }
    let swung = decode_swung(input)?;
    Ok(Held {
        by,
        tick,
        wait,
        hand,
        style,
        share,
        cadence_ms,
        point: [values[0], values[1], values[2]],
        direction: [values[3], values[4], values[5]],
        swung,
    })
}

/// The striker's move of a held hit (`Held::swung`). A snapshot from before
/// targeted blocks has none and reads it as `Move::READY`, which has no
/// side. Such a snapshot also reads targeted blocks as off, so the move is
/// never asked for there.
fn decode_swung(input: &mut Reader) -> Result<Move, DecodeError> {
    if !input.since(crate::since::snapshot::FEAT_TARGETED_BLOCKS) {
        return Ok(Move::READY);
    }
    let at = input.at();
    Move::from_index(input.u16()?).ok_or(input.invalid("held move", at))
}

pub(crate) fn encode(grace: &Grace, out: &mut Writer) {
    for slot in grace {
        write_fixed(out, slot.as_ref(), &Held::BLANK, encode_held);
    }
}

pub(crate) fn decode(input: &mut Reader) -> Result<Grace, DecodeError> {
    let mut grace = [None; HELD];
    for slot in &mut grace {
        *slot = read_fixed(input, &Held::BLANK, decode_held, "held hit flag")?;
    }
    Ok(grace)
}
