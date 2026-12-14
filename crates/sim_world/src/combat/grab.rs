//! Grapple hold state carried on `Fighter`.

use sim_core::SimId;

/// One side of a grapple: who holds or is held, which finisher plays, when it
/// began, how many blows have landed, and whether the victim is dead or flying.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grapple {
    pub partner: SimId,
    pub finisher: u8,
    pub grabber: bool,
    pub since: u64,
    pub blows: u8,
    pub dead: bool,
    pub flying: bool,
    pub finisher_cap: bool,
}

impl Grapple {
    pub const BLANK: Grapple = Grapple {
        partner: SimId(0),
        finisher: 0,
        grabber: false,
        since: 0,
        blows: 0,
        dead: false,
        flying: false,
        finisher_cap: false,
    };

    pub fn encode(&self, out: &mut sim_core::wire::Writer) {
        out.u32(self.partner.0);
        out.u8(self.finisher);
        out.u8(u8::from(self.grabber)
            | u8::from(self.dead) << 1
            | u8::from(self.flying) << 2
            | u8::from(self.finisher_cap) << 3);
        out.u64(self.since);
        out.u8(self.blows);
    }

    pub fn decode(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<Grapple, sim_core::wire::DecodeError> {
        let partner = SimId(input.u32()?);
        let at = input.at();
        let finisher = input.u8()?;
        if finisher > 3 {
            return Err(input.invalid("grapple finisher", at));
        }
        let at = input.at();
        let flags = input.u8()?;
        if flags > 0b1111 {
            return Err(input.invalid("grapple flags", at));
        }
        Ok(Grapple {
            partner,
            finisher,
            grabber: flags & 1 != 0,
            dead: flags & 2 != 0,
            flying: flags & 4 != 0,
            finisher_cap: flags & 8 != 0,
            since: input.u64()?,
            blows: input.u8()?,
        })
    }
}

/// Returns the grapple finisher selected by movement keys, or `None` without a key.
#[inline]
pub fn keyed_finisher(forward: i8, right: i8) -> Option<u8> {
    match (forward.signum(), right.signum()) {
        (0, 0) => None,
        (-1, 0) => Some(3),
        (_, 0) => Some(1),
        _ => Some(2),
    }
}
