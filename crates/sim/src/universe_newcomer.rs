//! Characters for players who are new in a universe that runs already.
//!
//! A game makes the characters of all its seats when it begins. A universe of a server begins
//! without any ([`Universe::of_server`]), and its players come one after the other. The host
//! says where the character of a new player begins and what it is. The player can then choose
//! another one (`Action::MakeCharacter`).

use sim_core::{CellId, SimId};

use crate::combat::sheet::{Sheet, SheetSimExt as _};
use crate::input::Seat;
use crate::persona::Persona;
use crate::universe::Universe;
use crate::wire::{DecodeError, Reader, Writer};

/// The character that a new player gets.
#[derive(Debug, Clone, PartialEq)]
pub struct NewCharacter {
    pub cell: CellId,
    /// Where its feet are in the cell, in metres.
    pub at: [f32; 3],
    /// The way that it looks, in degrees.
    pub yaw: f32,
    pub sheet: Sheet,
    /// Its face and its name. A world without the files of a game has no faces.
    pub persona: Option<Persona>,
}

impl NewCharacter {
    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u32(self.cell.0);
        for part in self.at {
            out.f32(part);
        }
        out.f32(self.yaw);
        self.sheet.encode(out);
        out.u8(u8::from(self.persona.is_some()));
        if let Some(persona) = &self.persona {
            persona.encode(out);
        }
    }

    pub(crate) fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            cell: CellId(input.u32()?),
            at: [input.f32()?, input.f32()?, input.f32()?],
            yaw: input.f32()?,
            sheet: Sheet::decode(input)?,
            persona: match input.u8()? {
                0 => None,
                _ => Some(Persona::decode(input)?),
            },
        })
    }
}

impl Universe {
    /// Gives the player in `seat` a character between two ticks. It is refused when the
    /// universe has no such seat, when the seat has a character already, or when the cell
    /// does not run.
    pub fn add_character(&mut self, seat: Seat, new: &NewCharacter) -> Result<SimId, String> {
        let is_place = new.at.iter().all(|part| part.is_finite()) && new.yaw.is_finite();
        if !is_place {
            return Err("the place of the new character is no number".to_string());
        }
        if seat.0 >= self.campaign().seats_held {
            return Err(format!("the universe has no seat {}", seat.0));
        }
        if self.seat_cell(seat).is_some() {
            return Err(format!("the seat {} has a character already", seat.0));
        }
        let cell = new.cell.0;
        let world = self.cell_mut(new.cell);
        let world = world.ok_or_else(|| format!("the cell {cell} does not run"))?;
        let world = world.sim_mut();
        let id = world.add_player(seat, new.at, new.yaw, &new.sheet);
        let id = id.ok_or_else(|| format!("the cell {cell} has no numbers left"))?;
        if let Some(persona) = &new.persona {
            world.set_persona(persona.guest(seat));
        }
        self.update_entity_index();
        self.refill_leases();
        Ok(id)
    }
}
