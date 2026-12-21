//! Snapshot wire encoding for [`Shooting`] and sneak-attack helpers.
//!
//! Shared blaster feat state (`Shooting`, `Special`, `Bar`) is re-exported
//! from [`sim_world::combat::specials`]. Real-time trigger handling lives in
//! `combat_action::fire::specials`.

pub use sim_world::combat::specials::*;

use collision::UNIT;

use crate::combat::sheet::Sheet;
use crate::math;
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

pub(crate) trait ShootingWire: Sized {
    fn encode(&self, out: &mut Writer);
    fn decode(input: &mut Reader) -> Result<Self, DecodeError>;
}

impl ShootingWire for Shooting {
    fn encode(&self, out: &mut Writer) {
        write_fixed(out, self.charging_from.as_ref(), &0, |from, out| {
            out.u64(*from)
        });
        out.u8(self.burst);
        out.u8(u8::from(self.alt_held)
            | u8::from(self.aiming) << 1
            | u8::from(self.next_off) << 2
            | (self.hands & 3) << 3
            | u8::from(self.off_burst) << 5
            | u8::from(self.steadying) << 6
            | u8::from(self.sniper_queued) << 7);
        let (attack, defence, until) = self.exposed;
        out.i8(attack);
        out.i8(defence);
        out.u64(until);
        out.u32(self.off_ms as u32);
        out.u16(self.bloom_mdeg);
        for axis in self.kick_mdeg {
            out.u16(axis as u16);
        }
        out.u64(self.fired_at);
        out.u32(self.aim);
        out.u8(self.shots[0]);
        out.u8(self.shots[1]);
    }

    fn decode(input: &mut Reader) -> Result<Shooting, DecodeError> {
        let charging_from = read_fixed(input, &0, |input| input.u64(), "charge flag")?;
        let burst = input.u8()?;
        let at = input.at();
        let flags = input.u8()?;
        let sniper_queued =
            if input.since(crate::since::snapshot::FIX_COMBAT_BALANCE_SNIPER_BLASTERS) {
                flags & 128 != 0
            } else {
                if flags > 127 {
                    return Err(input.invalid("shooting flags", at));
                }
                false
            };
        let exposed = (input.i8()?, input.i8()?, input.u64()?);
        let off_ms = input.u32()? as i32;
        let (bloom_mdeg, kick_mdeg, fired_at) =
            if input.since(crate::since::snapshot::FEAT_DYNAMIC_CROSSHAIR) {
                let bloom = input.u16()?;
                let kick = [input.u16()? as i16, input.u16()? as i16];
                (bloom, kick, input.u64()?)
            } else {
                (0, [0; 2], 0)
            };
        let (aiming, aim, steadying) = if input.since(crate::since::snapshot::FEAT_GUNPLAY_AIM) {
            (flags & 2 != 0, input.u32()?, flags & 64 != 0)
        } else {
            (false, 0, false)
        };
        let shots = if input.since(crate::since::snapshot::HYBRID_SABER_BLASTER_SHOTS) {
            [input.u8()?, input.u8()?]
        } else {
            [0, 0]
        };
        Ok(Shooting {
            charging_from,
            burst,
            alt_held: flags & 1 != 0,
            aiming,
            aim,
            steadying,
            sniper_queued,
            next_off: flags & 4 != 0,
            hands: flags >> 3 & 3,
            off_burst: flags & 32 != 0,
            exposed,
            off_ms,
            bloom_mdeg,
            kick_mdeg,
            fired_at,
            shots,
        })
    }
}

/// Whether `from` is in the rear 90° of a character standing at `origin`
/// facing `yaw` (degrees; ground plane only).
pub fn behind(origin: [f32; 3], yaw: f32, from: [f32; 3]) -> bool {
    let (sin, cos) = math::sin_cos_deg(yaw);
    combat_rules::sneak::behind_realtime(origin, sin, cos, from)
}

pub use combat_rules::sneak::Exposure;

/// The d6s of sneak attack `attacker` adds to a weapon's hit on `target`.
pub fn sneak_dice(attacker: &Sheet, target: &Sheet, exposure: Exposure) -> u8 {
    sneak_dice_with_rules(attacker, target, exposure, &rules::DEFAULTS)
}

/// [`sneak_dice`] reading a live [`rules::RuleBook`].
pub fn sneak_dice_with_rules(
    attacker: &Sheet,
    target: &Sheet,
    exposure: Exposure,
    book: &rules::RuleBook,
) -> u8 {
    let reach = book.feats.sneak_attack.reach_m / UNIT;
    combat_rules::sneak::sneak_dice_realtime(&attacker.feats, &target.feats, exposure, reach)
}
