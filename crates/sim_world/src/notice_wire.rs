//! The bytes of a [`Notice`] for the network. A server that runs without the game has no words
//! for what became of a player's action, so it sends the notice, and the player's own game puts
//! it into words.

use sim_core::InternId;
use sim_core::wire::{ByteReader as Reader, DecodeError, Writer};

use crate::input::Seat;
use crate::notice::{CheatOutcome, LevelRefusal, Notice, Unpickable};
use crate::travel::Refusal;

impl Notice {
    /// The notice as bytes of its own. There are none for a notice that has a message of its own
    /// (a screen, a sound, an explosion, a mod's notice), and for one that only the player who
    /// hosts is told.
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        let mut writer = Writer::default();
        let out = &mut writer;
        match self {
            Self::Show(_)
            | Self::Sound(_)
            | Self::Explosion(_)
            | Self::Mod(_)
            | Self::AutoSave
            | Self::MusicVolume(_) => return None,
            Self::Gone { item, by } => {
                out.u8(0);
                out.string(item);
                put_seat(*by, out);
            }
            Self::NotOpen => out.u8(1),
            Self::OutOfReach => out.u8(2),
            Self::Empty => out.u8(3),
            Self::NoTrade => out.u8(4),
            Self::NotForSale => out.u8(5),
            Self::CannotAfford => out.u8(6),
            Self::CannotEquip => out.u8(7),
            Self::NotYours { by } => {
                out.u8(8);
                put_seat(*by, out);
            }
            Self::Said(words) => {
                out.u8(9);
                out.string(words);
            }
            Self::Experience(xp) => {
                out.u8(10);
                out.u32(*xp as u32);
            }
            Self::LevelRefused(why) => {
                out.u8(11);
                put_level_refusal(*why, out);
            }
            Self::Line(line) => {
                out.u8(12);
                out.u32(*line);
            }
            Self::Count { line, count } => {
                out.u8(13);
                out.u32(*line);
                out.u32(*count as u32);
            }
            Self::Check {
                skill,
                roll,
                total,
                dc,
                success,
            } => {
                out.u8(14);
                out.u32(*skill);
                // No die has a side with 0.
                out.u8(roll.unwrap_or(0));
                out.u16(*total as u16);
                out.u8(*dc);
                out.u8(u8::from(*success));
            }
            Self::Save {
                save,
                roll,
                total,
                dc,
                success,
            } => {
                out.u8(15);
                out.u32(*save);
                out.u8(*roll);
                out.u16(*total as u16);
                out.u16(*dc as u16);
                out.u8(u8::from(*success));
            }
            Self::TrapSeen { name } => {
                out.u8(16);
                out.u32(*name);
            }
            Self::Blast {
                sum,
                demolitions,
                strength,
                dc,
                success,
            } => {
                out.u8(17);
                out.u16(*sum as u16);
                out.u16(*demolitions as u16);
                out.u8(*strength);
                out.u8(*dc);
                out.u8(u8::from(*success));
            }
            Self::InCombat => out.u8(18),
            Self::CannotForce => out.u8(19),
            Self::CannotRevive => out.u8(20),
            Self::CannotUse => out.u8(21),
            Self::CannotTravel(why) => {
                out.u8(22);
                put_travel_refusal(*why, out);
            }
            Self::NotAMember => out.u8(23),
            Self::PortShut => out.u8(24),
            Self::NoWorkshop => out.u8(25),
            Self::CannotWait => out.u8(26),
            Self::WantsToWait { by, seconds } => {
                out.u8(27);
                out.u8(by.0);
                out.u32(*seconds);
            }
            Self::CannotUpgrade => out.u8(28),
            Self::Cheat(outcome) => {
                out.u8(29);
                let nth = CHEAT_OUTCOMES.iter().position(|each| each == outcome);
                out.u8(nth.map_or(u8::MAX, |nth| nth as u8));
            }
            Self::PortLocked => out.u8(30),
            Self::StaysAboard => out.u8(31),
        }
        Some(writer.0)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut reader = Reader::new("notice", bytes);
        let input = &mut reader;
        let at = input.at();
        let notice = match input.u8()? {
            0 => Self::Gone {
                item: input.string()?,
                by: seat(input)?,
            },
            1 => Self::NotOpen,
            2 => Self::OutOfReach,
            3 => Self::Empty,
            4 => Self::NoTrade,
            5 => Self::NotForSale,
            6 => Self::CannotAfford,
            7 => Self::CannotEquip,
            8 => Self::NotYours { by: seat(input)? },
            9 => Self::Said(input.string()?),
            10 => Self::Experience(input.u32()? as i32),
            11 => Self::LevelRefused(level_refusal(input)?),
            12 => Self::Line(input.u32()?),
            13 => Self::Count {
                line: input.u32()?,
                count: input.u32()? as i32,
            },
            14 => Self::Check {
                skill: input.u32()?,
                roll: Some(input.u8()?).filter(|roll| *roll != 0),
                total: input.u16()? as i16,
                dc: input.u8()?,
                success: input.u8()? != 0,
            },
            15 => Self::Save {
                save: input.u32()?,
                roll: input.u8()?,
                total: input.u16()? as i16,
                dc: input.u16()? as i16,
                success: input.u8()? != 0,
            },
            16 => Self::TrapSeen { name: input.u32()? },
            17 => Self::Blast {
                sum: input.u16()? as i16,
                demolitions: input.u16()? as i16,
                strength: input.u8()?,
                dc: input.u8()?,
                success: input.u8()? != 0,
            },
            18 => Self::InCombat,
            19 => Self::CannotForce,
            20 => Self::CannotRevive,
            21 => Self::CannotUse,
            22 => Self::CannotTravel(travel_refusal(input)?),
            23 => Self::NotAMember,
            24 => Self::PortShut,
            25 => Self::NoWorkshop,
            26 => Self::CannotWait,
            27 => Self::WantsToWait {
                by: Seat(input.u8()?),
                seconds: input.u32()?,
            },
            28 => Self::CannotUpgrade,
            29 => {
                let at = input.at();
                let outcome = CHEAT_OUTCOMES.get(usize::from(input.u8()?));
                Self::Cheat(*outcome.ok_or_else(|| input.invalid("outcome of a cheat", at))?)
            }
            30 => Self::PortLocked,
            31 => Self::StaysAboard,
            _ => return Err(input.invalid("notice", at)),
        };
        reader.finish()?;
        Ok(notice)
    }
}

/// The outcomes of a cheat by their numbers in the bytes.
const CHEAT_OUTCOMES: &[CheatOutcome] = &[
    CheatOutcome::Done,
    CheatOutcome::Off,
    CheatOutcome::HostOnly,
    CheatOutcome::NotYours,
    CheatOutcome::Unknown,
    CheatOutcome::Protected,
    CheatOutcome::ArenaOnly,
    CheatOutcome::NoRoom,
    CheatOutcome::WrongPlace,
    CheatOutcome::WrongVehicle,
];

fn put_seat(seat: Option<Seat>, out: &mut Writer) {
    out.u8(u8::from(seat.is_some()));
    out.u8(seat.map_or(0, |seat| seat.0));
}

fn seat(input: &mut Reader<'_>) -> Result<Option<Seat>, DecodeError> {
    let has_one = input.u8()? != 0;
    let seat = Seat(input.u8()?);
    Ok(has_one.then_some(seat))
}

fn put_travel_refusal(why: Refusal, out: &mut Writer) {
    let (kind, place) = match why {
        Refusal::NoSuchPlace => (0, InternId::NONE),
        Refusal::TooClose(place) => (1, place),
        Refusal::TooFar(place) => (2, place),
        Refusal::NoWay => (3, InternId::NONE),
        Refusal::NoDrive => (4, InternId::NONE),
        Refusal::NotNow => (5, InternId::NONE),
        Refusal::NoRoom => (6, InternId::NONE),
        Refusal::NoArea => (7, InternId::NONE),
    };
    out.u8(kind);
    place.encode(out);
}

fn travel_refusal(input: &mut Reader<'_>) -> Result<Refusal, DecodeError> {
    let at = input.at();
    let kind = input.u8()?;
    let place = InternId::decode(input)?;
    Ok(match kind {
        0 => Refusal::NoSuchPlace,
        1 => Refusal::TooClose(place),
        2 => Refusal::TooFar(place),
        3 => Refusal::NoWay,
        4 => Refusal::NoDrive,
        5 => Refusal::NotNow,
        6 => Refusal::NoRoom,
        7 => Refusal::NoArea,
        _ => return Err(input.invalid("reason why a ship stays", at)),
    })
}

fn put_level_refusal(why: LevelRefusal, out: &mut Writer) {
    match why {
        LevelRefusal::Experience => out.u8(0),
        LevelRefusal::Class(class) => {
            out.u8(1);
            out.u8(class);
        }
        LevelRefusal::Ability => out.u8(2),
        LevelRefusal::Feats(most) => {
            out.u8(3);
            out.u8(most);
        }
        LevelRefusal::Powers(most) => {
            out.u8(4);
            out.u8(most);
        }
        LevelRefusal::Ranks { skill, most } => {
            out.u8(5);
            out.u8(skill);
            out.u8(most);
        }
        LevelRefusal::SkillPoints { spent, had } => {
            out.u8(6);
            out.u16(spent);
            out.u16(had);
        }
        LevelRefusal::Feat(feat, why) => {
            out.u8(7);
            out.u16(feat);
            put_unpickable(why, out);
        }
        LevelRefusal::Power(power, why) => {
            out.u8(8);
            out.u16(power);
            put_unpickable(why, out);
        }
    }
}

fn level_refusal(input: &mut Reader<'_>) -> Result<LevelRefusal, DecodeError> {
    let at = input.at();
    Ok(match input.u8()? {
        0 => LevelRefusal::Experience,
        1 => LevelRefusal::Class(input.u8()?),
        2 => LevelRefusal::Ability,
        3 => LevelRefusal::Feats(input.u8()?),
        4 => LevelRefusal::Powers(input.u8()?),
        5 => LevelRefusal::Ranks {
            skill: input.u8()?,
            most: input.u8()?,
        },
        6 => LevelRefusal::SkillPoints {
            spent: input.u16()?,
            had: input.u16()?,
        },
        7 => LevelRefusal::Feat(input.u16()?, unpickable(input)?),
        8 => LevelRefusal::Power(input.u16()?, unpickable(input)?),
        _ => return Err(input.invalid("reason why a level is refused", at)),
    })
}

fn put_unpickable(why: Unpickable, out: &mut Writer) {
    let (kind, number, least) = match why {
        Unpickable::NotTheClass => (0, 0, 0),
        Unpickable::Known => (1, 0, 0),
        Unpickable::Needs(other) => (2, other, 0),
        Unpickable::Level(level) => (3, 0, level),
        Unpickable::Bab(bab) => (4, 0, bab),
        Unpickable::Ability(ability, least) => (5, u16::from(ability), least),
    };
    out.u8(kind);
    out.u16(number);
    out.u8(least);
}

fn unpickable(input: &mut Reader<'_>) -> Result<Unpickable, DecodeError> {
    let at = input.at();
    let (kind, number, least) = (input.u8()?, input.u16()?, input.u8()?);
    Ok(match kind {
        0 => Unpickable::NotTheClass,
        1 => Unpickable::Known,
        2 => Unpickable::Needs(number),
        3 => Unpickable::Level(least),
        4 => Unpickable::Bab(least),
        5 => {
            let ability = u8::try_from(number);
            let ability = ability.map_err(|_| input.invalid("number of an ability", at))?;
            Unpickable::Ability(ability, least)
        }
        _ => return Err(input.invalid("reason why a feat cannot be picked", at)),
    })
}
