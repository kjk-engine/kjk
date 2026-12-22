//! Wire encoding for [`Picks`] (data types and logic live in [`sim_world::combat::picks`]).

pub use sim_world::combat::picks::*;

use crate::combat::items::{self, Shelf, Use};
use crate::combat::specials::Special;
use crate::wire::{DecodeError, Reader, Writer};

const NO_ITEM: u16 = u16::MAX;

pub(crate) trait PicksWire: Sized {
    fn encode(&self, out: &mut Writer);
    fn encode_as(&self, out: &mut Writer, with_player: bool, with_launcher: bool);
    fn decode(
        input: &mut Reader,
        with_items: bool,
        with_hands: bool,
        with_player: bool,
        with_launcher: bool,
    ) -> Result<Self, DecodeError>;
}

impl PicksWire for Picks {
    fn encode(&self, out: &mut Writer) {
        self.encode_as(out, true, true);
    }

    fn encode_as(&self, out: &mut Writer, with_player: bool, with_launcher: bool) {
        out.bytes(&self.guns);
        for line in self.blades {
            out.u8(line as u8);
        }
        let item_count = if with_launcher {
            Shelf::ALL.len()
        } else {
            Shelf::ALL.len() - 1
        };
        for row in &self.items[..item_count] {
            out.u16(row.unwrap_or(NO_ITEM));
        }
        out.u8(self.hands as u8);
        if with_player {
            out.u16(self.player);
        }
    }

    fn decode(
        input: &mut Reader,
        with_items: bool,
        with_hands: bool,
        with_player: bool,
        with_launcher: bool,
    ) -> Result<Picks, DecodeError> {
        let guns: [u8; GUNS] = input.array()?;
        let at = input.at();
        if guns.iter().any(|line| usize::from(*line) > Special::LINES) {
            return Err(input.invalid("gun feat choice", at));
        }
        let mut blade = || {
            let at = input.at();
            let code = input.u8()?;
            Melee::from_code(code).ok_or_else(|| input.invalid("melee feat choice", at))
        };
        let blades = [blade()?, blade()?];
        let mut items = [None; Shelf::ALL.len()];
        if with_items {
            let item_count = if with_launcher {
                Shelf::ALL.len()
            } else {
                Shelf::ALL.len() - 1
            };
            for item in &mut items[..item_count] {
                *item = Some(input.u16()?).filter(|row| *row != NO_ITEM);
            }
            if !with_launcher
                && let Some(row) = items[Shelf::Grenade as usize]
                && items::use_of(row) == Some(Use::Launcher)
            {
                items[Shelf::Launcher as usize] = Some(row);
                items[Shelf::Grenade as usize] = None;
            }
        }
        let hands = match with_hands {
            true => {
                let at = input.at();
                let code = input.u8()?;
                Melee::from_code(code).ok_or_else(|| input.invalid("melee feat choice", at))?
            }
            false => Melee::None,
        };
        let player = if with_player { input.u16()? } else { 0 };
        Ok(Picks {
            guns,
            blades,
            hands,
            items,
            player,
            // The snapshot keeps it after the sheet's other parts
            // (`snapshot::encode_sheet_as`).
            mine: None,
        })
    }
}
