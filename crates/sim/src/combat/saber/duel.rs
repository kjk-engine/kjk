//! The duel rules a session plays its blades by (`docs/SABER-RULES.md`):
//! JA's own (the default), or the duel mode players know from the Movie
//! Duels mod, re-made here from a description of how it plays.
//!
//! - **JA** (`SaberRules::Ja`): the blades block by state, as JA's do.
//! - **Advanced** (`SaberRules::DuelAdvanced`): a block button, perfect
//!   blocks and one bar of block points, which a player reads as Stamina.
//!   The Force pool is left to the powers.
//!
//! Movie Duels' plain mode (MD, blocks paid from the Force pool) is not
//! offered: a snapshot, replay or setting that names it plays MDA.
//!
//! The rules are the session's (the host's), kept in the world and in its
//! snapshots (`Snapshot::saber_rules`), so every seat and every replay plays
//! the same ones; a save loaded into play takes the host's setting
//! (`game.saber_rules`) again, as the rules are the player's choice, not
//! the story's. Every number they play by is the rulebook's chapter
//! `duel` (`data/rules/duel.toml`).
//!
//! - `standing`: what a character's own sheet decides (the maximum block
//!   points, the refill's speed, the perfect window, what a blocked swing
//!   costs);
//! - `meter`: the bar, what moves cost, what gives back, the refill and
//!   wear;
//! - `exchange`: what a blow meeting a blade decides (the block states,
//!   the costs, the bounce the attacker's own points pick);
//! - `shots`: bolts against the blade.
//!
//! The world applies them (`combat_action::sabers`, the weapon step, the Force's
//! upkeep, the minds), each path read only under a duel mode.

pub mod aim;
pub mod exchange;
pub mod meter;
pub mod shots;
pub mod standing;
#[cfg(feature = "probes")]
pub mod tap;

use super::Move;
use crate::wire::{DecodeError, Reader};

pub use sim_world::saber::duel::{
    Duel, Hold, LAST_HEALTH, can_hold, can_hold_with_rules, in_front, in_front_with_rules,
    play_speed, play_speed_with_rules, runs_blocking, runs_blocking_with_rules, swing_speed,
    swing_speed_with_rules, unblockable, window, window_with_rules,
};
use sim_world::saber::duel::{FLAGS, NO_SWING, TIMES};
pub use sim_world::saber::{DuelPace as Pace, SaberRules};

/// How many flags it packed before the one bar.
const OLD_FLAGS: usize = FLAGS + 3;
/// Where each flag the one bar keeps stood in that older layout.
const OLD_BITS: [u16; FLAGS] = [1, 2, 3, 5, 6, 7, 8, 10];
/// Which time the older layout held that the one bar does not.
const OLD_DECAY_AFTER: usize = 3;
/// Where the retired Force refill timers stood.
const OLD_FORCE_AFTER: usize = 5;
/// The perfect parries a fighter may play.
const PERFECTS: usize = crate::skeleton::stance::PERFECTS;

pub(crate) trait DuelWire: Sized {
    fn decode(input: &mut Reader) -> Result<Self, DecodeError>;
}

impl DuelWire for Duel {
    fn decode(input: &mut Reader) -> Result<Duel, DecodeError> {
        let points = input.u8()?;
        let one_bar = input.since(crate::since::snapshot::FEAT_ADVANCED_COMBAT);
        if !one_bar {
            input.u8()?;
        }
        let at = input.at();
        let bits = input.u16()?;
        let packed = if one_bar { FLAGS } else { OLD_FLAGS };
        if bits >> packed != 0 {
            return Err(input.invalid("duel flags", at));
        }
        let flag = |nth: usize| {
            let bit = if one_bar { nth as u16 } else { OLD_BITS[nth] };
            bits >> bit & 1 != 0
        };
        let parries = input.since(crate::since::snapshot::STANCE_PARRIES);
        let no_force = input.since(crate::since::snapshot::FORCE_REBALANCE_FIXES);
        let mut times = [0u64; TIMES];
        let kept = if parries { TIMES } else { TIMES - 2 };
        for (nth, time) in times.iter_mut().enumerate().take(kept) {
            *time = input.u64()?;
            if !one_bar && nth == OLD_DECAY_AFTER {
                input.u64()?;
            }
            if !no_force && nth == OLD_FORCE_AFTER {
                input.u64()?;
                input.u64()?;
            }
        }
        if !parries {
            input.u64()?;
            input.u8()?;
        }
        let [
            perfect_until,
            perfect_at,
            riposte_until,
            refill_at,
            guard_until,
            aimed_at,
            meditate_at,
            wear_at,
            _retired_kick_guard,
            parry_at,
            parry_until,
        ] = times;
        let at = input.at();
        let pace = *Pace::ALL
            .get(usize::from(input.u8()?))
            .ok_or(input.invalid("duel pace", at))?;
        let wear = input.u16()?;
        let parry = {
            let at = input.at();
            match parries.then(|| input.u8()).transpose()? {
                None => 0,
                Some(parry) if usize::from(parry) <= PERFECTS => parry,
                Some(_) => return Err(input.invalid("duel parry", at)),
            }
        };
        let (mut windup_until, mut charging, mut swing_began) = (0, false, 0);
        let first = input.early(crate::wire::Early::FirstPacing);
        if input.since(crate::since::snapshot::FEAT_ADVANCED_PACING) || first {
            windup_until = input.u64()?;
            let at = input.at();
            charging = match input.u8()? {
                0 => false,
                1 => true,
                _ => return Err(input.invalid("duel charge", at)),
            };
            if !first {
                swing_began = input.u64()?;
            }
        }
        let mut late_swing = None;
        if input.since(crate::since::snapshot::FEAT_TARGETED_BLOCKS) {
            let at = input.at();
            late_swing = match input.u16()? {
                NO_SWING => None,
                index => Some(Move::from_index(index).ok_or(input.invalid("duel late swing", at))?),
            };
        }
        Ok(Duel {
            points,
            block_held: flag(0),
            warn: flag(1),
            broken: flag(2),
            aimed: flag(3),
            fake: flag(4),
            stance: flag(6),
            scened: flag(7),
            perfect_until,
            perfect_at,
            riposte_until,
            refill_at,
            guard_until,
            aimed_at,
            meditate_at,
            wear_at,
            pace,
            wear,
            parry,
            parry_at,
            parry_until,
            windup_until,
            charging,
            swing_began,
            late_swing,
        })
    }
}
