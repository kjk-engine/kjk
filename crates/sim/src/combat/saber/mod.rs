//! Lightsabers and melee weapons (shared data types live in [`sim_world::saber`]).

pub mod blades;
pub mod clash;
pub mod defence;
pub mod duel;
pub mod grace;
pub mod kick;
pub mod lock;
pub mod look;
pub mod moves;
pub mod power;
pub mod styles;
pub mod sweep;
pub mod throw;

pub use duel::SaberRules;
pub use lock::Lock;
pub use moves::{Block, Hold, Move, MoveData, Quad};
pub use sim_world::saber::{
    Blade, Blocked, Change, Getup, Gun, Hand, Held, Kit, SaberState, Style, StyleSpec, Throw,
    TransitionPace,
};
pub use throw::Thrown;

use crate::combat::saber::duel::DuelWire as _;
use crate::combat::saber::duel::aim::TurnWire as _;
use crate::snapshot::SimId;
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

pub(crate) trait SaberStateWire: Sized {
    fn encode(&self, out: &mut Writer);
    fn decode(input: &mut Reader) -> Result<Self, DecodeError>;
}

impl SaberStateWire for SaberState {
    fn encode(&self, out: &mut Writer) {
        out.u8(u8::from(self.on));
        out.u8(u8::from(self.second_off));
        out.u8(self.style.map_or(0, |style| style as u8));
        out.u8(self.queued.map_or(0, |style| style as u8));
        out.u8(self.current_move as u8);
        out.u8(self.blocking as u8);
        out.u8(self.blocked as u8);
        out.u8(self.chain);
        out.u8(self.change as u8);
        out.u8(self.hand as u8);
        out.u64(self.hand_until);
        out.u8(self.getup as u8);
        out.u8(u8::from(self.quicker));
        out.u64(self.lock_until);
        write_fixed(out, self.lock.as_ref(), &Lock::BLANK, Lock::encode);
        out.u8(u8::from(self.cycle_held));
        out.u64(self.bolt_block_until);
        write_fixed(out, self.thrown.as_ref(), &Thrown::BLANK, Thrown::encode);
        write_fixed(
            out,
            self.kicked.as_ref(),
            &(SimId(0), 0),
            |(victim, until), out| {
                out.u32(victim.0);
                out.u64(*until);
            },
        );
        out.u64(self.out_until);
        self.duel.encode(out);
        self.turn.encode(out);
    }

    fn decode(input: &mut Reader) -> Result<SaberState, DecodeError> {
        fn pick<T: Copy>(
            input: &mut Reader,
            what: &'static str,
            all: &[T],
        ) -> Result<T, DecodeError> {
            let at = input.at();
            let index = input.u8()?;
            all.get(usize::from(index))
                .copied()
                .ok_or(input.invalid(what, at))
        }
        fn style(input: &mut Reader, what: &'static str) -> Result<Option<Style>, DecodeError> {
            let at = input.at();
            match input.u8()? {
                0 => Ok(None),
                index => Style::from_index(index)
                    .map(Some)
                    .ok_or(input.invalid(what, at)),
            }
        }
        let flag = |input: &mut Reader, what| pick(input, what, &[false, true]);
        Ok(SaberState {
            on: flag(input, "saber on flag")?,
            second_off: flag(input, "second blade flag")?,
            style: style(input, "saber style")?,
            queued: style(input, "queued saber style")?,
            current_move: pick(input, "saber move", Move::ALL)?,
            blocking: pick(
                input,
                "saber blocking",
                &[Block::No, Block::Tight, Block::Wide],
            )?,
            blocked: pick(input, "saber blocked", &Blocked::ALL)?,
            chain: input.u8()?,
            change: pick(
                input,
                "weapon change",
                &[Change::None, Change::Dropping, Change::Raising],
            )?,
            hand: pick(
                input,
                "hand state",
                &[Hand::None, Hand::Knockdown, Hand::Risen],
            )?,
            hand_until: input.u64()?,
            getup: pick(
                input,
                "get-up",
                &[Getup::Down, Getup::Plain, Getup::Force, Getup::Quick],
            )?,
            quicker: flag(input, "quick get-up flag")?,
            lock_until: input.u64()?,
            lock: read_fixed(input, &Lock::BLANK, |r| Lock::decode(r), "lock flag")?,
            cycle_held: flag(input, "style button flag")?,
            bolt_block_until: input.u64()?,
            thrown: read_fixed(input, &Thrown::BLANK, |r| Thrown::decode(r), "thrown flag")?,
            kicked: read_fixed(
                input,
                &(SimId(0), 0),
                |input| Ok((SimId(input.u32()?), input.u64()?)),
                "kicked flag",
            )?,
            out_until: input.u64()?,
            duel: match input.since(crate::since::snapshot::SABER_MODES) {
                true => duel::Duel::decode(input)?,
                false => duel::Duel::FRESH,
            },
            turn: duel::aim::Turn::decode(input)?,
        })
    }
}
