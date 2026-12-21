//! Real-time blaster feat specials (Power Blast, Rapid Shot, Sniper Shot).
//!
//! Shared state (`Shooting`, `Special`, `Bar`) lives in
//! [`sim_world::combat::specials`] and is re-exported here. This module adds
//! the real-time trigger state machine and exposure helpers.

pub use sim_world::combat::specials::*;

use sim_world::combat::weapons;

/// One tick's trigger inputs and timings on a blaster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trigger {
    pub attack: bool,
    /// True while the feat-attack input is active.
    pub alt: bool,
    pub now: u64,
    pub msec: u32,
    /// Blaster refire interval in milliseconds after Force Rage scaling.
    pub refire_ms: u32,
    /// Unscaled blaster refire interval used for cadence damage scaling.
    pub pace_ms: u32,
    /// Whether a Sniper Shot let go before it is steady fires a plain shot:
    /// a player let go of the button. A mind that drops its hold (it is hurt,
    /// its fight ends) fires nothing, and neither does a player whose keys a
    /// conversation takes away.
    pub tap_fires: bool,
}

/// A shot leaving this tick, with its active feat special and cadence window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shot {
    pub special: Option<Special>,
    pub cadence_ms: u32,
}

/// Subtracts `cost` from `pool` when `pool` is at least `cost`.
#[inline]
fn afford(pool: &mut i32, cost: i32) -> bool {
    let enough = *pool >= cost;
    if enough {
        *pool -= cost;
    }
    enough
}

/// Reduces a Rapid Shot attack penalty by one point using the default
/// rulebook when it was applied on this tick.
#[inline]
pub fn ease(shooting: &mut Shooting, now: u64) {
    ease_with_rules(shooting, now, &rules::DEFAULTS);
}

/// [`ease`] reading a live [`rules::RuleBook`].
#[inline]
pub fn ease_with_rules(shooting: &mut Shooting, now: u64, book: &rules::RuleBook) {
    if shooting.exposed.2 == now + book.combat.timing.round_ms {
        shooting.exposed.0 = (shooting.exposed.0 + 1).min(0);
    }
}

/// Records the round-long attack and defence penalty of `special` on
/// `shooting`.
#[inline]
pub fn expose_with_rules(
    shooting: &mut Shooting,
    special: Special,
    now: u64,
    book: &rules::RuleBook,
) {
    let (attack, defence) = special.exposure_with_rules(book);
    if (attack, defence) != (0, 0) {
        shooting.exposed = (attack, defence, now + book.combat.timing.round_ms);
    }
}

/// Advances a single blaster's trigger state for one tick using the default
/// rulebook.
#[inline]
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
        tap_fires,
    } = trigger;
    let (press, let_go) = (alt && !shooting.alt_held, !alt && shooting.alt_held);
    shooting.alt_held = alt;
    // Power Blast charges with `steadying == false`, while Sniper Shot
    // steadies with `steadying == true` (or holds a queued shot in
    // `sniper_queued`). Switching feat lines cancels an in-progress charge,
    // steady, or queued Sniper Shot without firing.
    let kept = (shooting.charging_from.is_some() || shooting.sniper_queued)
        && match special {
            Some(Special::PowerBlast(_)) => !shooting.steadying && !shooting.sniper_queued,
            Some(Special::SniperShot(_)) => shooting.steadying || shooting.sniper_queued,
            _ => false,
        };
    if !kept {
        shooting.charging_from = None;
        shooting.steadying = false;
        shooting.sniper_queued = false;
    }
    if !matches!(special, Some(Special::RapidShot(_))) {
        shooting.burst = 0;
    }
    let ready = weapons::count_down(timer_ms, msec);
    match special {
        Some(special @ Special::RapidShot(_)) => {
            if shooting.burst == 0 && press && afford(pool, cost) {
                shooting.burst = special.burst_with_rules(book);
                expose_with_rules(shooting, special, now, book);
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
            let need = book.feats.specials.sniper_shot.steady_ms[usize::from(shooting.aiming)];
            // The floor is what the shot's stamina buys. A character that
            // pays none (a Force user outside the duel rules) could fire at
            // the floor's damage without end.
            let floor = match cost {
                ..=0 => 0,
                _ => book.feats.specials.sniper_shot.min_cadence_ms,
            };
            let cadence = pace_ms.max(need as u32).max(floor);

            // A steadied shot queued during cooldown fires as soon as the gun
            // is ready, even if the player has already pressed [Feat] again to
            // begin steadying the next shot.
            if shooting.sniper_queued {
                if press && shooting.charging_from.is_none() && *pool >= cost.saturating_mul(2) {
                    shooting.charging_from = Some(now);
                    shooting.steadying = true;
                } else if let_go
                    && let Some(from) = shooting.charging_from
                    && now.saturating_sub(from) < need
                {
                    shooting.charging_from = None;
                }
                if ready {
                    shooting.sniper_queued = false;
                    if shooting.charging_from.is_none() {
                        shooting.steadying = false;
                    }
                    if afford(pool, cost) {
                        *timer_ms += refire_ms as i32;
                        expose_with_rules(shooting, special, now, book);
                        return Some(Shot {
                            special: Some(special),
                            cadence_ms: cadence,
                        });
                    }
                }
                return None;
            }

            if let Some(from) = shooting.charging_from {
                if alt {
                    return None;
                }
                let steady = now.saturating_sub(from) >= need;
                shooting.charging_from = None;
                if !steady {
                    shooting.steadying = false;
                    // A player who lets go early while the gun is ready fires
                    // a plain shot, which costs no stamina.
                    if ready && tap_fires {
                        *timer_ms += refire_ms as i32;
                        return Some(Shot {
                            special: None,
                            cadence_ms: pace_ms,
                        });
                    }
                    return None;
                }
                if !ready {
                    // Steady before the gun is ready: the shot waits for it.
                    shooting.sniper_queued = true;
                    return None;
                }
                shooting.steadying = false;
                if !afford(pool, cost) {
                    return None;
                }
                *timer_ms += refire_ms as i32;
                expose_with_rules(shooting, special, now, book);
                return Some(Shot {
                    special: Some(special),
                    cadence_ms: cadence,
                });
            }
            if alt && (ready || press) && *pool >= cost {
                shooting.charging_from = Some(now);
                shooting.steadying = true;
                return None;
            }
        }
        _ => {}
    }
    // Without a special or enough resources, feat-attack falls back to normal
    // attack cadence.
    let held = attack || (alt && (special.is_none() || *pool < cost));
    weapons::trigger(timer_ms, ready, held, refire_ms).then_some(Shot {
        special: None,
        cadence_ms: pace_ms,
    })
}
