//! How a ship travels to another place of its star system or to another star system.
//!
//! The universe moves such a ship (`sim::universe_travel`), because no cell reaches that far.
//! The ship and everybody in it have a cell of their own on the way, where the ship rests. So
//! the crew can walk around in it.

use bevy_ecs::prelude::Component;
use sim_core::InternId;
use sim_core::wire::{ByteReader, DecodeError, Writer};

/// Where the pilot of a ship wants to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Goal {
    /// Fast through the star system. The ship goes to this body or station, or without one
    /// to wherever its nose points.
    Cruise(Option<InternId>),
    /// To this body or station in another star system.
    Jump(InternId),
    /// Down to this area of a body, or into this area of a station.
    Land(InternId),
    /// Out of the area where the ship stands, into space.
    Launch,
}

/// A fast flight through a star system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cruise {
    pub system: InternId,
    /// Where the ship is, in millimetres from the middle of the system.
    pub at_mm: [i64; 3],
    /// How fast it is along the axes of the system, in millimetres per second.
    pub vel_mm_s: [i64; 3],
    pub target: Option<InternId>,
}

/// A jump to another star system. During it the controls of the ship do nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Jump {
    /// The body or the station where the ship arrives.
    pub to: InternId,
    /// The star system that it comes from. It is [`InternId::NONE`] when the jump began
    /// between the stars.
    pub from: InternId,
    /// Where the jump began, in kilometres of the galaxy.
    pub from_km: [i64; 3],
    pub since_ms: u64,
    pub until_ms: u64,
    /// How often something can pull the ship out of the jump.
    pub stages: u8,
    /// How often nothing has done so yet.
    pub passed: u8,
}

/// The way between space and an area. During it the controls of the ship do nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Descent {
    /// The area.
    pub site: InternId,
    /// Whether the ship comes from there. It flies down to it otherwise.
    pub is_up: bool,
    /// When the way is over. A ship that finds no free place there waits longer.
    pub until_ms: u64,
}

/// The journey of a ship. A ship without this component flies in its cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Component)]
pub enum Travel {
    /// The engines or the drive charge. The ship flies as always in the meantime.
    Charging {
        goal: Goal,
        since_ms: u64,
        until_ms: u64,
    },
    Cruise(Cruise),
    Jump(Jump),
    Descent(Descent),
}

/// Why a ship cannot go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Refusal {
    /// The place is unknown, or the ship is there already.
    NoSuchPlace,
    /// The ship is too close to this body or station.
    TooClose(InternId),
    /// The ship is too far from this body or station.
    TooFar(InternId),
    /// No way leads there from here.
    NoWay,
    /// The ship has no jump drive that works.
    NoDrive,
    /// Something in the ship's situation forbids it, such as a dock port that holds it.
    NotNow,
}

impl Travel {
    /// Whether the ship rests in its cell, because the universe moves it.
    pub fn is_on_way(&self) -> bool {
        !matches!(self, Self::Charging { .. })
    }

    /// Whether the pilot can turn the ship.
    pub fn turns(&self) -> bool {
        !matches!(self, Self::Jump(_) | Self::Descent(_))
    }

    /// The body, the station or the area that the ship goes to. A ship that takes off
    /// has none until it is on its way, and then it is the area that it leaves.
    pub fn target(&self) -> Option<InternId> {
        match self {
            Self::Charging {
                goal: Goal::Cruise(target),
                ..
            } => *target,
            Self::Charging {
                goal: Goal::Jump(to) | Goal::Land(to),
                ..
            } => Some(*to),
            Self::Charging {
                goal: Goal::Launch, ..
            } => None,
            Self::Cruise(cruise) => cruise.target,
            Self::Jump(jump) => Some(jump.to),
            Self::Descent(descent) => Some(descent.site),
        }
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        match self {
            Self::Charging {
                goal,
                since_ms,
                until_ms,
            } => {
                out.u8(0);
                goal.encode(out);
                out.u64(*since_ms);
                out.u64(*until_ms);
            }
            Self::Cruise(cruise) => {
                out.u8(1);
                cruise.system.encode(out);
                for part in cruise.at_mm.into_iter().chain(cruise.vel_mm_s) {
                    out.u64(part as u64);
                }
                encode_place(cruise.target, out);
            }
            Self::Jump(jump) => {
                out.u8(2);
                jump.to.encode(out);
                jump.from.encode(out);
                for part in jump.from_km {
                    out.u64(part as u64);
                }
                out.u64(jump.since_ms);
                out.u64(jump.until_ms);
                out.u8(jump.stages);
                out.u8(jump.passed);
            }
            Self::Descent(descent) => {
                out.u8(3);
                descent.site.encode(out);
                out.u8(u8::from(descent.is_up));
                out.u64(descent.until_ms);
            }
        }
    }

    pub(crate) fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        Ok(match input.u8()? {
            0 => Self::Charging {
                goal: Goal::decode(input)?,
                since_ms: input.u64()?,
                until_ms: input.u64()?,
            },
            1 => Self::Cruise(Cruise {
                system: InternId::decode(input)?,
                at_mm: decode_way(input)?,
                vel_mm_s: decode_way(input)?,
                target: decode_place(input)?,
            }),
            2 => Self::Jump(Jump {
                to: InternId::decode(input)?,
                from: InternId::decode(input)?,
                from_km: decode_way(input)?,
                since_ms: input.u64()?,
                until_ms: input.u64()?,
                stages: input.u8()?,
                passed: input.u8()?,
            }),
            3 => Self::Descent(Descent {
                site: InternId::decode(input)?,
                is_up: input.u8()? != 0,
                until_ms: input.u64()?,
            }),
            _ => return Err(input.invalid("journey of a ship", at)),
        })
    }
}

impl Goal {
    pub fn encode(self, out: &mut Writer) {
        match self {
            Self::Cruise(target) => {
                out.u8(0);
                encode_place(target, out);
            }
            Self::Jump(to) => {
                out.u8(1);
                to.encode(out);
            }
            Self::Land(site) => {
                out.u8(2);
                site.encode(out);
            }
            Self::Launch => out.u8(3),
        }
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        Ok(match input.u8()? {
            0 => Self::Cruise(decode_place(input)?),
            1 => Self::Jump(InternId::decode(input)?),
            2 => Self::Land(InternId::decode(input)?),
            3 => Self::Launch,
            _ => return Err(input.invalid("goal of a ship", at)),
        })
    }
}

fn encode_place(place: Option<InternId>, out: &mut Writer) {
    place.unwrap_or(InternId::NONE).encode(out);
}

fn decode_place(input: &mut ByteReader<'_>) -> Result<Option<InternId>, DecodeError> {
    Ok(Some(InternId::decode(input)?).filter(|place| place.is_some()))
}

fn decode_way(input: &mut ByteReader<'_>) -> Result<[i64; 3], DecodeError> {
    Ok([
        input.u64()? as i64,
        input.u64()? as i64,
        input.u64()? as i64,
    ])
}
