//! KOTOR's feat attacks for blasters, and sneak attacks
//! (`docs/COMBAT.md`, C7). KOTOR
//! lets a character pick one feat attack a round. Here the [Feat attack]
//! button (`holds::FEAT`) fires the feat attack the character picked, or
//! the first one it knows (`Special::of`). While [Feat attack] is held with
//! a blaster, [Attack] counts as not held. [Alt attack] does nothing with a
//! blaster. Each feat attack is shaped as one of JA's alternate fires, with
//! KOTOR's numbers (the feats' descriptions in `dialog.tlk`):
//!
//! - **Power Blast**, Improved, Master (`feat.2da` 29, 18, 82; JA's Bryar
//!   charge): hold the button to charge, in
//!   `CHARGE_STEP_MS` steps up to `CHARGE_STEPS`; let go and one shot leaves
//!   with more damage at a penalty to hit (`rules::feats::specials::
//!   power_blast`). Its pace (C2) counts the charge as part of the attack's
//!   time, so a charge trades time for one heavy shot.
//! - **Rapid Shot**, Improved, **Multi Shot** (30, 92, 26; JA's E-11 fast
//!   fire): a press fires a burst
//!   (more with Multi Shot) `BURST_GAP_MS` apart from when the gun is next
//!   ready, and the gun is ready again a refire after the first shot, or as
//!   the burst ends (every shot past the first an extra attack, as KOTOR's
//!   one is); a penalty to hit and to defence for the round
//!   (`rules::feats::specials::rapid_shot`).
//! - **Sniper Shot**, Improved, Master (31, 20, 77): hold the button to
//!   steady one shot, and let go to fire it. The press pays nothing, and it
//!   may come while the gun is still cooling down after a shot (a button
//!   held on from before starts the steadying once the gun is ready). A release
//!   after the button was held for `sniper_shot::STEADY_MS` (the shorter
//!   time when the gun is aimed) fires the shot on the first step the gun
//!   is ready, which is the release itself when the gun is already ready.
//!   Only then is the cost paid. So chained Sniper Shots leave at the gun's
//!   own rate when the steadying is shorter than the gun's refire. Until the
//!   shot leaves it is still steadying, and anything that drops a
//!   steadying drops it. A release before the shot is steady fires nothing
//!   and costs nothing. The shot flies with no spread and no kick
//!   (`world::firing`), has its threat range multiplied, and leaves defence
//!   lower for the round (`rules::feats::specials::sniper_shot`). While the
//!   shot steadies, `Shooting::steadying` is set and the character walks.
//!   KOTOR's 6 s stun on a failed Fortitude save is left out. In real time
//!   it would freeze a fight on every lucky shot, and the Stun power keeps
//!   that role.
//!
//! A gun takes the line its wielder chose for that type of gun
//! (`combat::picks`). Until one is chosen, it takes the first line the
//! wielder knows. A character with none of these feats has no feat attack.
//! A change of line ends a Power Blast's charge, a Sniper Shot's steadying
//! or a steady Sniper Shot that waits for the gun, and nothing fires from
//! it. A Power Blast's cost, paid at the press, stays spent.
//!
//! A special costs `COST_PERCENT` of the fighter's stamina, paid as it
//! starts, and never Force points (`Bar`). Under the Advanced rules that is
//! the fighter's Stamina. Under Jedi Academy's rules only a character
//! without the Force has stamina (`Sheet::pool`), so a Force user's special
//! costs nothing there. Without enough, or with none of these feats,
//! [Feat attack] fires as [Attack] does.
//!
//! **Sneak attack** (60 to 69): a die a tier to a weapon's hit on a target
//! that cannot answer it (KOTOR: from behind, held, or unaware), within
//! `SNEAK_REACH`, not multiplied by a crit (`rules::feats::sneak_attack`). Here "behind" is the target's rear 90°,
//! "held" is stunned, knocked down or gripped, and "unaware" is a creature
//! that had no one to fight or has not yet taken in the foe it spotted
//! (its Awareness, `ai::reaction_ms`). A target is also unaware of an
//! attacker's opener out of stealth mode, and of the opening hit of an
//! attacker under a normal invisibility that the target does not see
//! through (`world::harm`). Uncanny Dodge (56, 57) spares a target the hits
//! from behind.

pub use sim_world::combat::specials::*;

use collision::UNIT;

use crate::combat::Fighter;
use crate::combat::saber::duel::{meter, standing};
use crate::combat::sheet::Sheet;
use crate::combat::weapons;
use crate::math;
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

/// The bar a feat special is paid from, as `pull` reads it: under Jedi
/// Academy's rules the older bar (`Sheet::pool`), which is stamina for a
/// character without the Force and costs a Force user nothing (`cost`);
/// under the Advanced rules the fighter's Stamina, in hundredths to match
/// the cost, and empty while the fighter is tired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bar {
    pub pool: i32,
    pub cost: i32,
    /// The Stamina maximum, under the Advanced rules only.
    stamina_cap: Option<u8>,
}

impl Bar {
    pub fn of(sheet: &Sheet, fighter: &Fighter, duel: bool) -> Bar {
        Self::of_with_rules(sheet, fighter, duel, &rules::DEFAULTS)
    }

    /// [`Bar::of`] reading a live [`rules::RuleBook`].
    pub fn of_with_rules(
        sheet: &Sheet,
        fighter: &Fighter,
        duel: bool,
        book: &rules::RuleBook,
    ) -> Bar {
        if !duel {
            return Bar {
                pool: fighter.fp,
                cost: cost_with_rules(sheet, book),
                stamina_cap: None,
            };
        }
        let cap = standing::cap_with_rules(sheet.level, book);
        let cost = standing::special_cost(i32::from(book.feats.specials.cost_percent), cap);
        let points = meter::meter(fighter);
        Bar {
            pool: if standing::may_start_special_with_rules(points, cost, book) {
                points * 100
            } else {
                0
            },
            cost: cost * 100,
            stamina_cap: Some(cap),
        }
    }

    /// Whether the special can be paid now.
    pub fn affordable(self) -> bool {
        self.pool >= self.cost
    }

    /// Leaves `fighter` with what the trigger left in `pool`: its Stamina
    /// pays for what was taken under the Advanced rules, its older bar is
    /// set to it otherwise.
    pub fn settle(self, fighter: &mut Fighter, pool: i32) {
        match self.stamina_cap {
            Some(cap) => meter::spend(fighter, (self.pool - pool) / 100, cap),
            None => fighter.fp = pool,
        }
    }
}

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
            | u8::from(self.steadying) << 6);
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
        if flags > 127 {
            return Err(input.invalid("shooting flags", at));
        }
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

/// A step's trigger on a blaster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trigger {
    pub attack: bool,
    /// [Feat attack] is held.
    pub alt: bool,
    pub now: u64,
    pub msec: u32,
    /// The gun's refire (ms), Rage's factor applied.
    pub refire_ms: u32,
    /// The gun's own refire, which the pace counts (C2: Rage's faster
    /// fire is Rage's gain).
    pub pace_ms: u32,
}

/// A shot leaving this step: the special shaping it, if any, and the
/// attack's time the pace counts (C2, ms).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shot {
    pub special: Option<Special>,
    pub cadence_ms: u32,
}

/// Takes `cost` from `pool` if it holds that much.
fn afford(pool: &mut i32, cost: i32) -> bool {
    let enough = *pool >= cost;
    if enough {
        *pool -= cost;
    }
    enough
}

/// One step of a blaster's trigger: the cadence of `weapons` with the
/// character's `special` on [Feat attack] (see the module
/// documentation). `timer_ms` is the weapon timer, `pool` the bar a special
/// takes `cost` from.
pub fn pull(
    shooting: &mut Shooting,
    timer_ms: &mut i32,
    pool: &mut i32,
    special: Option<Special>,
    cost: i32,
    trigger: Trigger,
) -> Option<Shot> {
    pull_with_rules(
        shooting,
        timer_ms,
        pool,
        special,
        cost,
        trigger,
        &rules::DEFAULTS,
    )
}

/// [`pull`] reading a live [`rules::RuleBook`].
pub fn pull_with_rules(
    shooting: &mut Shooting,
    timer_ms: &mut i32,
    pool: &mut i32,
    special: Option<Special>,
    cost: i32,
    trigger: Trigger,
    book: &rules::RuleBook,
) -> Option<Shot> {
    let Trigger {
        attack,
        alt,
        now,
        msec,
        refire_ms,
        pace_ms,
    } = trigger;
    let (press, let_go) = (alt && !shooting.alt_held, !alt && shooting.alt_held);
    shooting.alt_held = alt;
    // A Power Blast charges without `steadying`, and a Sniper Shot steadies
    // with it. When the feat line changes, the charge or the steadying under
    // way ends, and nothing fires from it. A Power Blast's cost was paid at
    // the press and stays spent. A Sniper Shot pays nothing until it leaves.
    let kept = shooting.charging_from.is_some()
        && match special {
            Some(Special::PowerBlast(_)) => !shooting.steadying,
            Some(Special::SniperShot(_)) => shooting.steadying,
            _ => false,
        };
    if !kept {
        shooting.charging_from = None;
        shooting.steadying = false;
    }
    if !matches!(special, Some(Special::RapidShot(_))) {
        shooting.burst = 0;
    }
    let ready = weapons::count_down(timer_ms, msec);
    match special {
        Some(special @ Special::RapidShot(_)) => {
            // A press starts a burst, its first shot as soon as the gun is
            // ready.
            if shooting.burst == 0 && press && afford(pool, cost) {
                shooting.burst = special.burst_with_rules(book);
                shooting.expose_with_rules(special, now, book);
            }
            if shooting.burst > 0 {
                if !ready {
                    return None;
                }
                shooting.burst -= 1;
                let rapid = &book.feats.specials.rapid_shot;
                let floor = rapid.min_cadence_ms;
                let effective_refire = refire_ms.max(floor);
                let gap = rapid.gap_ms.min(refire_ms);
                let wait = if shooting.burst > 0 {
                    gap
                } else {
                    // From the first shot the gun waits one of its own
                    // refires (or the cadence floor) in all.
                    let shots = u32::from(special.burst_with_rules(book));
                    effective_refire.saturating_sub((shots - 1) * gap)
                };
                *timer_ms += wait as i32;
                return Some(Shot {
                    special: Some(special),
                    cadence_ms: pace_ms.max(floor),
                });
            }
        }
        Some(special @ Special::PowerBlast(_)) => {
            let pb = &book.feats.specials.power_blast;
            if let Some(from) = shooting.charging_from {
                let held = now.saturating_sub(from);
                if alt && held < pb.limit_ms {
                    return None;
                }
                shooting.charging_from = None;
                // Only whole steps held count: a tap counts none.
                let steps = (held / pb.step_ms).min(pb.steps);
                *timer_ms += refire_ms as i32;
                return Some(Shot {
                    special: Some(special),
                    cadence_ms: pace_ms + (steps * pb.step_ms) as u32,
                });
            }
            if alt && ready && afford(pool, cost) {
                shooting.charging_from = Some(now);
                return None;
            }
        }
        Some(special @ Special::SniperShot(_)) => {
            if let Some(from) = shooting.charging_from {
                if alt {
                    return None;
                }
                // Let go: a shot let go before it is steady is dropped, and
                // nothing happens. A steady shot waits for the gun to be
                // ready, and then leaves if the bar can still pay for it.
                // The shot is judged only on the step it is let go, so a
                // waiting shot stays steady when the gun leaves the aimed
                // state.
                let need = book.feats.specials.sniper_shot.steady_ms[usize::from(shooting.aiming)];
                let steady = !let_go || now.saturating_sub(from) >= need;
                if steady && !ready {
                    return None;
                }
                shooting.charging_from = None;
                shooting.steadying = false;
                if !steady || !afford(pool, cost) {
                    return None;
                }
                *timer_ms += refire_ms as i32;
                shooting.expose_with_rules(special, now, book);
                return Some(Shot {
                    special: Some(special),
                    cadence_ms: pace_ms.max(book.feats.specials.sniper_shot.min_cadence_ms),
                });
            }
            // The press pays nothing, and it may come while the gun is still
            // cooling down after a shot. [Feat attack] held on from before
            // (through a stun or while the gun was raised again) starts the
            // steadying only once the gun is ready. The cost is paid as the
            // shot leaves.
            if alt && (ready || press) && *pool >= cost {
                shooting.charging_from = Some(now);
                shooting.steadying = true;
                return None;
            }
        }
        _ => {}
    }
    // Without a special, or the bar for one, [Feat attack] fires as
    // [Attack] does.
    let held = attack || (alt && (special.is_none() || *pool < cost));
    weapons::trigger(timer_ms, ready, held, refire_ms).then_some(Shot {
        special: None,
        cadence_ms: pace_ms,
    })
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
