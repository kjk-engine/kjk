//! Blade skeleton geometry and wire codecs for [`Posed`]. Shared geometry
//! helpers live in `sim_world::saber::blades` and are re-exported here.

use crate::motion::Anim;
use crate::skeleton::{Blend, Frames, Playback, Played, Under};
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

pub use sim_world::saber::blades::{
    MELEE_LENGTH, MELEE_STAFF_LENGTH, Posed, SABERS, SHORT_SABER_SHARE, SINGLE, STAFF, Shown, Slot,
    Stance, Sweep, TRAIL_MS, Trail, bolt_boxes, bolt_boxes_with_rules, fresh, fresh_with_rules,
    normalize_180, place, placement, placement_with_rules, push_per_speed,
    push_per_speed_with_rules, slots, slots_with_rules, toward,
};
pub use sim_world::skeleton::sequence;

pub(crate) trait PosedWire {
    fn encode(&self, out: &mut Writer);
    fn decode(input: &mut Reader) -> Result<Posed, DecodeError>;
}

impl PosedWire for Posed {
    fn encode(&self, out: &mut Writer) {
        for part in [&self.legs, &self.torso] {
            write_fixed(out, part.as_ref(), &BLANK, encode_shown);
        }
    }

    fn decode(input: &mut Reader) -> Result<Posed, DecodeError> {
        Ok(Posed {
            legs: read_fixed(input, &BLANK, decode_shown, "posed legs flag")?,
            torso: read_fixed(input, &BLANK, decode_shown, "posed torso flag")?,
        })
    }
}

const BLANK_PLAYBACK: Playback = Playback {
    start_frame: 0,
    end_frame: 0,
    speed: 0.0,
    start_ms: 0,
    looping: false,
    blend: None,
};

const BLANK: Shown = Shown {
    anim: Anim::BOTH_STAND1,
    flip: false,
    playback: BLANK_PLAYBACK,
    plays: Played::OWN,
};

const BLANK_BLEND: Blend = Blend {
    start_ms: 0,
    length_ms: 0,
    frame: 0.0,
    next: 0,
    under: None,
};

const BLANK_UNDER: Under = Under {
    frame: 0.0,
    next: 0,
    start: Frames {
        current: 0,
        next: 0,
        lerp: 0.0,
    },
    amount: 0.0,
};

fn encode_shown(shown: &Shown, out: &mut Writer) {
    out.u16(shown.anim.index());
    out.u8(u8::from(shown.flip));
    let p = &shown.playback;
    out.u32(p.start_frame as u32);
    out.u32(p.end_frame as u32);
    out.f32(p.speed);
    out.u64(p.start_ms as u64);
    out.u8(u8::from(p.looping));
    write_fixed(out, p.blend.as_ref(), &BLANK_BLEND, |blend, out| {
        out.u64(blend.start_ms as u64);
        out.u32(blend.length_ms);
        out.f32(blend.frame);
        out.u32(blend.next as u32);
        write_fixed(out, blend.under.as_ref(), &BLANK_UNDER, |under, out| {
            out.f32(under.frame);
            out.u32(under.next as u32);
            out.u32(under.start.current as u32);
            out.u32(under.start.next as u32);
            out.f32(under.start.lerp);
            out.f32(under.amount);
        });
    });
    out.u16(shown.plays.0);
}

fn decode_flag(input: &mut Reader, what: &'static str) -> Result<bool, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(input.invalid(what, at)),
    }
}

fn decode_shown(input: &mut Reader) -> Result<Shown, DecodeError> {
    let at = input.at();
    let anim = Anim::from_index(input.u16()?).ok_or(input.invalid("posed animation", at))?;
    let flip = decode_flag(input, "posed flip")?;
    let start_frame = input.u32()? as i32;
    let end_frame = input.u32()? as i32;
    let speed = input.f32()?;
    let start_ms = input.u64()? as i64;
    let looping = decode_flag(input, "posed loop")?;
    let blend = read_fixed(
        input,
        &BLANK_BLEND,
        |input| {
            Ok(Blend {
                start_ms: input.u64()? as i64,
                length_ms: input.u32()?,
                frame: input.f32()?,
                next: input.u32()? as i32,
                under: read_fixed(
                    input,
                    &BLANK_UNDER,
                    |input| {
                        Ok(Under {
                            frame: input.f32()?,
                            next: input.u32()? as i32,
                            start: Frames {
                                current: input.u32()? as i32,
                                next: input.u32()? as i32,
                                lerp: input.f32()?,
                            },
                            amount: input.f32()?,
                        })
                    },
                    "posed blend's blend flag",
                )?,
            })
        },
        "posed blend flag",
    )?;
    let plays = if input.since(crate::since::snapshot::FIX_BUG_REPORTS_2026_11_17) {
        Played(input.u16()?)
    } else if input.since(crate::since::snapshot::STANCE_PARRIES) {
        Played::of_sets_without_gaits(input.u16()?)
    } else if input.since(crate::since::snapshot::SIM_STANCE_SETS) {
        Played::of_short_sets(input.u16()?)
    } else {
        Played::OWN
    };
    Ok(Shown {
        anim,
        flip,
        playback: Playback {
            start_frame,
            end_frame,
            speed,
            start_ms,
            looping,
            blend,
        },
        plays,
    })
}
