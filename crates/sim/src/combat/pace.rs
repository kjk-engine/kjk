//! Blade-wielder AI pacing types re-exported from [`sim_world::combat::pace`]
//! and their snapshot wire codec. Real-time pacing logic lives in
//! `combat_action::mind::pace`.

use crate::wire::{DecodeError, Reader, Writer};

pub use sim_world::combat::pace::{
    ActiveEscape, Approach, Arms, BACKING_MS, Breaker, Charge, Danger, Dice, Ending, Escape,
    FENCER, Fallback, Keys, LEAD_MS, LIEUTENANT, Pace, RANK, Reach, Reaction, SPECIAL_KEEP, Sight,
    Skip, Special, SpecialWhy, THINK_MS, TIP, TURN_RATE, Tier, Told, WALK_WITHIN, Way, elite,
    found_tier, guard_delay_ms, guard_delay_ms_with_rules, guard_is_down, guard_is_down_with_rules,
    hit_lock_ms, hit_lock_ms_with_rules, is_boss_tag, is_skilled_tag, lifted_tier, side_switch_ms,
    side_switch_ms_with_rules, tier, tip_with_rules, veteran, veteran_with_rules,
};

pub(crate) trait PaceWire {
    fn encode_as(&self, out: &mut Writer, with_choices: bool);
    fn decode(input: &mut Reader) -> Result<Pace, DecodeError>;
}

impl PaceWire for Pace {
    /// Its bytes, with escape, drift and special start fields only when
    /// `with_choices`, as a build from before them wrote it.
    fn encode_as(&self, out: &mut Writer, with_choices: bool) {
        let keys = self.keys;
        out.u8(keys.forward as u8);
        out.u8(keys.right as u8);
        out.u8(u8::from(keys.walk) | u8::from(keys.attack) << 1 | u8::from(self.hunting) << 2);
        out.u8(self.aggression as u8);
        out.u32(self.weighed);
        for time in [
            self.rise_due,
            self.circle_left_until,
            self.circle_right_until,
            self.circle_pause_until,
            self.walk_until,
            self.guard_until,
            self.guard_review_until,
            self.seen_pain,
        ]
        .into_iter()
        .chain(self.holds)
        .chain(self.again)
        {
            out.u64(time);
        }
        out.u8(self.seen_move);
        out.u64(self.receding_since);
        out.u64(self.receding_last);
        out.u64(self.last_look);
        out.u64(self.sidestep_until);
        out.u8(self.sidestep_side as u8);
        out.u64(self.decided_until);
        out.u8(self.decided_way as u8);
        out.u64(self.block_since);
        out.u64(self.lock_won_at);
        out.u8(u8::from(self.locked)
            | u8::from(self.backing_off) << 1
            | u8::from(self.rested) << 2);
        out.u8(keys.up as u8);
        out.u8(u8::from(keys.alt) | u8::from(keys.kick) << 1);
        out.u8(self.kick_tries);
        out.u64(self.kick_last);
        out.u64(self.kick_wait);
        out.u8(self.charge as u8 | u8::from(self.charge_lunge) << 3);
        out.u64(self.charge_until);
        out.u32(self.charge_foe);
        out.u64(self.again_at);
        out.u8(self.forced.map_or(0, |tier| tier as u8 + 1));
        out.u8(self.tier as u8);
        out.u8(self.chain_limit);
        out.u64(self.rest_until);
        out.u8(u8::from(self.swung));
        out.u8(self.special);
        out.u64(self.special_since);
        out.u8(self.last_special);
        out.u64(self.special_after);
        out.u64(self.power_at);
        out.u8(u8::from(self.push_then_charge));
        out.u64(self.off_floor_since);
        out.u64(self.floor_since);
        out.u8(self.jump_tries);
        out.u64(self.jump_at);
        out.u64(self.look_at);
        out.u8(u8::from(self.swapped)
            | u8::from(self.run_up) << 1
            | u8::from(self.hide_at.is_some()) << 2);
        for axis in self.hide_at.unwrap_or([0.0; 3]) {
            out.f32(axis);
        }
        if with_choices {
            let (kind, side, since) = match self.escape {
                None => (0u8, false, 0u64),
                Some(active) => (
                    match active.kind {
                        Escape::Roll => 1,
                        Escape::Cartwheel => 2,
                    },
                    active.side > 0,
                    active.since,
                ),
            };
            out.u8(kind | u8::from(side) << 2);
            out.u64(since);
            out.u64(self.escape_after);
            for speed in self.drift {
                out.f32(speed);
            }
            out.u64(self.special_began);
        }
    }

    fn decode(input: &mut Reader) -> Result<Pace, DecodeError> {
        let forward = input.u8()? as i8;
        let right = input.u8()? as i8;
        let at = input.at();
        let flags = input.u8()?;
        if flags > 7 {
            return Err(input.invalid("pace keys", at));
        }
        let aggression = input.u8()? as i8;
        let weighed = input.u32()?;
        let mut times = [0u64; 8];
        for time in &mut times {
            *time = input.u64()?;
        }
        let mut holds = [0u64; 6];
        for time in &mut holds {
            *time = input.u64()?;
        }
        let mut again = [0u64; 4];
        for time in &mut again {
            *time = input.u64()?;
        }
        let [
            rise_due,
            circle_left_until,
            circle_right_until,
            circle_pause_until,
            walk_until,
            guard_until,
            guard_review_until,
            seen_pain,
        ] = times;
        let seen_move = input.u8()?;
        let mut pace = Pace {
            keys: Keys {
                forward,
                right,
                walk: flags & 1 != 0,
                attack: flags & 2 != 0,
                ..Keys::default()
            },
            hunting: flags & 4 != 0,
            aggression,
            weighed,
            rise_due,
            circle_left_until,
            circle_right_until,
            circle_pause_until,
            walk_until,
            holds,
            again,
            guard_until,
            guard_review_until,
            seen_move,
            seen_pain,
            ..Pace::default()
        };
        // The pre-release `v0.18.1-6b2ea2a` wrote the pacing up to the
        // time to attack again, without the wait between kicks.
        let first = input.early(crate::wire::Early::FirstPacing);
        if input.since(crate::since::snapshot::FEAT_ADVANCED_PACING) || first {
            pace.receding_since = input.u64()?;
            pace.receding_last = input.u64()?;
            pace.last_look = input.u64()?;
            pace.sidestep_until = input.u64()?;
            pace.sidestep_side = input.u8()? as i8;
            pace.decided_until = input.u64()?;
            pace.decided_way = input.u8()? as i8;
            pace.block_since = input.u64()?;
            pace.lock_won_at = input.u64()?;
            let at = input.at();
            let flags = input.u8()?;
            if flags > 7 {
                return Err(input.invalid("pace flags", at));
            }
            pace.locked = flags & 1 != 0;
            pace.backing_off = flags & 2 != 0;
            pace.rested = flags & 4 != 0;
            let at = input.at();
            pace.keys.up = input.u8()? as i8;
            if !(-1..=1).contains(&pace.keys.up) {
                return Err(input.invalid("pace up key", at));
            }
            let at = input.at();
            let flags = input.u8()?;
            if flags > 3 {
                return Err(input.invalid("pace keys", at));
            }
            pace.keys.alt = flags & 1 != 0;
            pace.keys.kick = flags & 2 != 0;
            pace.kick_tries = input.u8()?;
            pace.kick_last = input.u64()?;
            if !first {
                pace.kick_wait = input.u64()?;
            }
            let at = input.at();
            let flags = input.u8()?;
            pace.charge = *Charge::ALL
                .get(usize::from(flags & 7))
                .filter(|_| flags >> 4 == 0)
                .ok_or(input.invalid("pace charge", at))?;
            pace.charge_lunge = flags & 8 != 0;
            pace.charge_until = input.u64()?;
            pace.charge_foe = input.u32()?;
            pace.again_at = input.u64()?;
            if first {
                return Ok(pace);
            }
            let at = input.at();
            let forced = usize::from(input.u8()?);
            pace.forced = match forced.checked_sub(1) {
                None => None,
                Some(tier) => Some(
                    *Tier::ALL
                        .get(tier)
                        .ok_or(input.invalid("pace forced tier", at))?,
                ),
            };
            let at = input.at();
            pace.tier = *Tier::ALL
                .get(usize::from(input.u8()?))
                .ok_or(input.invalid("pace tier", at))?;
            pace.chain_limit = input.u8()?;
            pace.rest_until = input.u64()?;
            let at = input.at();
            let flags = input.u8()?;
            if flags > 1 {
                return Err(input.invalid("pace swing flag", at));
            }
            pace.swung = flags == 1;
            let at = input.at();
            pace.special = input.u8()?;
            if pace.special as usize > Special::ALL.len() {
                return Err(input.invalid("pace special", at));
            }
            pace.special_since = input.u64()?;
            let at = input.at();
            pace.last_special = input.u8()?;
            if pace.last_special as usize > Special::ALL.len() {
                return Err(input.invalid("pace last special", at));
            }
            pace.special_after = input.u64()?;
            pace.power_at = input.u64()?;
            let at = input.at();
            let flags = input.u8()?;
            if flags > 1 {
                return Err(input.invalid("pace push flag", at));
            }
            pace.push_then_charge = flags == 1;
            pace.off_floor_since = input.u64()?;
            pace.floor_since = input.u64()?;
            pace.jump_tries = input.u8()?;
            pace.jump_at = input.u64()?;
            pace.look_at = input.u64()?;
            let at = input.at();
            let flags = input.u8()?;
            if flags > 7 {
                return Err(input.invalid("pace reach flags", at));
            }
            pace.swapped = flags & 1 != 0;
            pace.run_up = flags & 2 != 0;
            let hide = [input.f32()?, input.f32()?, input.f32()?];
            pace.hide_at = (flags & 4 != 0).then_some(hide);
        }
        if input.since(crate::since::snapshot::AI_CHOICES) {
            let at = input.at();
            let flags = input.u8()?;
            if flags > 7 {
                return Err(input.invalid("pace escape", at));
            }
            let side = if flags & 4 != 0 { 1 } else { -1 };
            let since = input.u64()?;
            pace.escape = match flags & 3 {
                0 => None,
                1 => Some(ActiveEscape {
                    kind: Escape::Roll,
                    side,
                    since,
                }),
                2 => Some(ActiveEscape {
                    kind: Escape::Cartwheel,
                    side,
                    since,
                }),
                _ => return Err(input.invalid("pace escape", at)),
            };
            pace.escape_after = input.u64()?;
            pace.drift = [input.f32()?, input.f32()?];
            pace.special_began = input.u64()?;
        }
        Ok(pace)
    }
}
