//! What an interaction does to a character: it holds one or two characters in a move of their own,
//! or it leaves one unconscious (`kjk.interact@1`, `docs/modding-sdk/interactions.md`).
//!
//! Only mods ask for either. A fighter without them has the bytes that it had before they existed.

use sim_core::interact::hold_flags;
use sim_core::wire::{ByteReader, DecodeError, Writer};
use sim_core::{InternId, SimId};

/// A character that an interaction holds. It does not walk, attack or think until the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActorLock {
    /// The mod that asked for it.
    pub of_mod: InternId,
    /// The other character of the move.
    pub partner: Option<SimId>,
    pub since_ms: u64,
    pub until_ms: u64,
    /// The animation of a mod that the character plays (`InternId::of` its name). An animation of
    /// the game plays as those of scripts do.
    pub clip: Option<InternId>,
    /// `sim_core::interact::hold_flags`.
    pub flags: u16,
    /// The character does the move. The other one is the one that it is done to.
    pub leads: bool,
}

/// The bit of the encoded flags for [`ActorLock::leads`].
const LEADS: u16 = 1 << 15;

impl ActorLock {
    /// Whether nothing hurts the character.
    pub fn is_safe(&self) -> bool {
        self.flags & hold_flags::INVULNERABLE != 0
    }

    pub fn keeps_still(&self) -> bool {
        self.flags & hold_flags::LOCK_MOVE != 0
    }

    pub fn keeps_view(&self) -> bool {
        self.flags & hold_flags::LOCK_TURN != 0
    }

    /// Whether damage by a third character ends the move.
    pub fn breaks(&self) -> bool {
        self.flags & hold_flags::BREAK_ON_DAMAGE != 0
    }

    /// Whether the move is no attack, so that nobody raises an alarm.
    pub fn is_silent(&self) -> bool {
        self.flags & hold_flags::SILENT != 0
    }

    pub fn encode(&self, out: &mut Writer) {
        out.u64(self.of_mod.0);
        out.u32(self.partner.map_or(u32::MAX, |partner| partner.0));
        out.u64(self.since_ms);
        out.u64(self.until_ms);
        out.u64(self.clip.map_or(0, |clip| clip.0));
        out.u16(self.flags | if self.leads { LEADS } else { 0 });
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let of_mod = InternId(input.u64()?);
        let partner = Some(input.u32()?).filter(|partner| *partner != u32::MAX);
        let (since_ms, until_ms) = (input.u64()?, input.u64()?);
        let clip = Some(input.u64()?).filter(|clip| *clip != 0);
        let at = input.at();
        let code = input.u16()?;
        let flags = code & !LEADS;
        if flags & !hold_flags::ALL != 0 {
            return Err(input.invalid("flags of a hold", at));
        }
        Ok(Self {
            of_mod,
            partner: partner.map(SimId),
            since_ms,
            until_ms,
            clip: clip.map(InternId),
            flags,
            leads: code & LEADS != 0,
        })
    }
}

/// An unconscious character. It lies on the ground and takes no part in the fight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Faint {
    pub since_ms: u64,
    /// `None` when only a mod, a script or damage wakes the character.
    pub until_ms: Option<u64>,
    pub wakes_on_damage: bool,
}

impl Faint {
    pub fn encode(&self, out: &mut Writer) {
        out.u64(self.since_ms);
        out.u64(self.until_ms.unwrap_or(u64::MAX));
        out.u8(u8::from(self.wakes_on_damage));
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let since_ms = input.u64()?;
        let until_ms = Some(input.u64()?).filter(|until| *until != u64::MAX);
        let at = input.at();
        let wakes_on_damage = match input.u8()? {
            0 => false,
            1 => true,
            _ => return Err(input.invalid("what wakes an unconscious character", at)),
        };
        Ok(Self {
            since_ms,
            until_ms,
            wakes_on_damage,
        })
    }
}
