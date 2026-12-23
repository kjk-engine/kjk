//! What reaches the sim from outside: one command per seat per tick.
//!
//! A seat is a party slot. The local player, a remote player, an AI
//! companion and a replay all arrive the same way, as a seat's command; the
//! sim never knows which of them sent it. The commands are kept ordered by
//! seat, so the order they arrived in (network, threads) cannot change a
//! step: that is the canonical input order.

use std::collections::BTreeMap;

use crate::action::Action;
use crate::wire::{DecodeError, Reader, Writer};
pub use sim_world::input::{Command, SEATS, Seat, VehicleAxes, buttons, holds};

/// A command's held flags (`Command::holds`) as these bytes hold them.
/// They take two bytes since the flags grew past eight
/// (`bumps/held-flags-wide.toml`). Before that they took one byte, and
/// `stored` says whether that byte is there at all.
pub(crate) fn held_flags(input: &mut Reader, stored: bool) -> Result<u16, DecodeError> {
    if input.since(crate::since::snapshot::HELD_FLAGS_WIDE) {
        return input.u16();
    }
    if !stored {
        return Ok(0);
    }
    Ok(u16::from(input.u8()?))
}

/// How fast a pilot turns the vehicle (`Command::vehicle_axes`).
pub(crate) fn vehicle_axes(input: &mut Reader) -> Result<VehicleAxes, DecodeError> {
    let at = input.at();
    (u32::try_from(input.varint()?).map(VehicleAxes)).map_err(|_| input.invalid("vehicle axes", at))
}

/// The commands of one tick, in canonical order, and how far behind each
/// seat's player saw the world when it made its command (its view lag,
/// I22 C18: the authority tests its hits against the world as it was
/// then; none for a seat on the host or unknown).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TickInput {
    commands: BTreeMap<Seat, Command>,
    views: BTreeMap<Seat, u16>,
    /// Seats' actions, by seat, each seat's in the order it sent them.
    actions: Vec<(Seat, Action)>,
}

impl TickInput {
    /// Sets a seat's command, returning the one it replaces. A transport
    /// delivers at most one per seat per tick; a replaced command is the
    /// caller's bug to report.
    pub fn insert(&mut self, seat: Seat, command: Command) -> Option<Command> {
        self.commands.insert(seat, command)
    }

    /// Commands by seat, lowest first.
    pub fn iter(&self) -> impl Iterator<Item = (Seat, &Command)> {
        self.commands.iter().map(|(seat, command)| (*seat, command))
    }

    pub fn get(&self, seat: Seat) -> Option<&Command> {
        self.commands.get(&seat)
    }

    /// Takes a seat's command away, returning it.
    pub fn remove(&mut self, seat: Seat) -> Option<Command> {
        self.commands.remove(&seat)
    }

    /// Sets how many milliseconds behind the authority `seat`'s player saw
    /// the world (the time its presented view showed, against the tick its
    /// command is for); 0 clears it.
    pub fn set_view_lag(&mut self, seat: Seat, ms: u16) {
        if ms == 0 {
            self.views.remove(&seat);
        } else {
            self.views.insert(seat, ms);
        }
    }

    /// `seat`'s view lag (ms), 0 when none was given.
    pub fn view_lag(&self, seat: Seat) -> u16 {
        self.views.get(&seat).copied().unwrap_or(0)
    }

    /// View lags by seat, lowest first.
    pub(crate) fn views(&self) -> impl Iterator<Item = (Seat, u16)> + '_ {
        self.views.iter().map(|(&seat, &ms)| (seat, ms))
    }

    /// Adds `seat`'s action after any it already has this tick.
    pub fn act(&mut self, seat: Seat, action: Action) {
        let at = self.actions.partition_point(|(other, _)| *other <= seat);
        self.actions.insert(at, (seat, action));
    }

    /// The actions in canonical order: by seat, then as each seat sent
    /// them.
    pub fn actions(&self) -> &[(Seat, Action)] {
        &self.actions
    }

    pub fn len(&self) -> usize {
        self.commands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    /// The count takes two bytes: every seat a `Seat` can name (256) has
    /// room, so encoding cannot fail.
    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u16(self.commands.len() as u16);
        for (seat, command) in &self.commands {
            out.u8(seat.0);
            // Every field by name: a new one does not compile until it is
            // written here and read in `decode`.
            let Command {
                angles,
                forward,
                right,
                up,
                buttons,
                weapon,
                force,
                reply,
                aim,
                holds,
                extra,
                vehicle_axes,
            } = *command;
            for angle in angles {
                out.u16(angle as u16);
            }
            out.i8(forward);
            out.i8(right);
            out.i8(up);
            out.u16(buttons);
            out.u8(weapon);
            out.u16(force);
            out.u8(reply);
            for step in aim {
                out.i8(step);
            }
            out.u16(holds);
            out.varint(extra);
            out.varint(u64::from(vehicle_axes.0));
        }
        out.u16(self.views.len() as u16);
        for (seat, lag) in &self.views {
            out.u8(seat.0);
            out.u16(*lag);
        }
        out.u32(u32::try_from(self.actions.len()).expect("fewer than 2^32 actions"));
        for (seat, action) in &self.actions {
            out.u8(seat.0);
            action.encode(out);
        }
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        Self::decode_with_retired(input, false)
    }

    pub(crate) fn decode_with_retired(
        input: &mut Reader,
        drop_retired: bool,
    ) -> Result<Self, DecodeError> {
        let at = input.at();
        let count = input.u16()?;
        if usize::from(count) > SEATS {
            return Err(input.invalid("seat count", at));
        }
        let mut commands = BTreeMap::new();
        let mut last: Option<u8> = None;
        for _ in 0..count {
            let at = input.at();
            let seat = input.u8()?;
            // Encoded in seat order, each seat once: anything else was not
            // written by `encode`.
            if last.is_some_and(|last| seat <= last) {
                return Err(input.invalid("seat order", at));
            }
            last = Some(seat);
            let mut angles = [0i16; 3];
            for angle in &mut angles {
                *angle = input.u16()? as i16;
            }
            let command = Command {
                angles,
                forward: input.i8()?,
                right: input.i8()?,
                up: input.i8()?,
                buttons: input.u16()?,
                weapon: input.u8()?,
                force: input.u16()?,
                reply: input.u8()?,
                aim: [input.i8()?, input.i8()?, input.i8()?],
                holds: held_flags(input, true)?,
                extra: if input.since(crate::since::snapshot::FEAT_MODDING_PHASE_2B) {
                    input.varint()?
                } else {
                    0
                },
                vehicle_axes: if input.since(crate::since::snapshot::M5_SPACE_VEHICLES_SHIPS) {
                    vehicle_axes(input)?
                } else {
                    VehicleAxes::default()
                },
            };
            commands.insert(Seat(seat), command);
        }
        let at = input.at();
        let count = input.u16()?;
        if usize::from(count) > SEATS {
            return Err(input.invalid("view count", at));
        }
        let mut views = BTreeMap::new();
        let mut last: Option<u8> = None;
        for _ in 0..count {
            let at = input.at();
            let seat = input.u8()?;
            let lag = input.u16()?;
            if last.is_some_and(|last| seat <= last) || lag == 0 {
                return Err(input.invalid("view", at));
            }
            last = Some(seat);
            views.insert(Seat(seat), lag);
        }
        let mut actions: Vec<(Seat, Action)> = Vec::new();
        let mut last_action_seat: Option<Seat> = None;
        for _ in 0..input.u32()? {
            let at = input.at();
            let seat = Seat(input.u8()?);
            if last_action_seat.is_some_and(|last| last > seat) {
                return Err(input.invalid("action order", at));
            }
            last_action_seat = Some(seat);
            if let Some(action) = Action::decode_in_replay(input, drop_retired)? {
                actions.push((seat, action));
            }
        }
        Ok(TickInput {
            commands,
            views,
            actions,
        })
    }
}
