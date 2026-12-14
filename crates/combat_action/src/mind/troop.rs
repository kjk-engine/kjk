//! Real-time gunner pacing (`combat_action::mind::troop`).
//!
//! The `Troop` snapshot struct and shared blaster spread helper live in
//! [`sim_world::combat::troop`].

use sim_world::combat::pace::Dice;
use sim_world::combat::sheet::Blaster;
pub use sim_world::combat::troop::{Troop, spread, spread_with_rules};

/// How near its enemy a spot it moves to may be (units).
pub const AVOID: f32 = rules::ai::gunners::spots::AVOID;

/// How a creature's gun is fired under default rules.
pub fn spacing(blaster: Blaster) -> (u64, Option<(u8, u8)>) {
    spacing_with_rules(blaster, &rules::DEFAULTS)
}

/// How a creature's gun is spaced and bursted under `book`.
pub fn spacing_with_rules(blaster: Blaster, book: &rules::RuleBook) -> (u64, Option<(u8, u8)>) {
    let gunners = &book.ai.gunners;
    let [pistol, rifle, repeater, rest] = gunners.spacing_ms;
    let [least, most] = gunners.burst;
    match blaster {
        Blaster::Pistol => (pistol, None),
        Blaster::Rifle | Blaster::Bowcaster => (rifle, None),
        Blaster::Repeater => (repeater, Some((least, most))),
        Blaster::Disruptor | Blaster::Ion | Blaster::Sonic => (rest, None),
    }
}

/// The pace (ms) a creature's shots fired every `every_ms` take for their
/// damage (C2), at `ai.gunners.damage_share`.
fn paced_with_rules(every_ms: u64, book: &rules::RuleBook) -> u32 {
    (every_ms * book.ai.gunners.damage_share / 1000) as u32
}

/// Real-time gunner pacing methods on [`Troop`].
#[allow(dead_code)]
pub(crate) trait TroopActionExt {
    fn rate(&mut self, foe: u32, ally: bool, dice: &mut Dice);
    fn rate_with_rules(&mut self, foe: u32, ally: bool, dice: &mut Dice, book: &rules::RuleBook);
    fn adjust_aim(&mut self, change: i8, now: u64, dice: &mut Dice);
    fn adjust_aim_with_rules(
        &mut self,
        change: i8,
        now: u64,
        dice: &mut Dice,
        book: &rules::RuleBook,
    );
    fn fire(&mut self, weapon: (Blaster, bool), refire_ms: u32, now: u64, dice: &mut Dice) -> bool;
    fn fire_with_rules(
        &mut self,
        weapon: (Blaster, bool),
        refire_ms: u32,
        now: u64,
        dice: &mut Dice,
        book: &rules::RuleBook,
    ) -> bool;
    fn due(at: &mut u64, now: u64, range: (u64, u64), dice: &mut Dice) -> bool;
}

impl TroopActionExt for Troop {
    fn rate(&mut self, foe: u32, ally: bool, dice: &mut Dice) {
        self.rate_with_rules(foe, ally, dice, &rules::DEFAULTS)
    }

    fn rate_with_rules(&mut self, foe: u32, ally: bool, dice: &mut Dice, book: &rules::RuleBook) {
        if self.rated == foe + 1 {
            return;
        }
        self.rated = foe + 1;
        let a = &book.ai.gunners.aim;
        let best = i64::from(a.best);
        self.aim = if ally {
            let [worst, least] = a.ally_start;
            dice.roll_between(best - worst, best - least)
        } else {
            let [worst, least] = a.foe_start;
            dice.roll_between(best - worst * a.foe_times, best - least * a.foe_times)
        } as i8;
        self.aim_at = 0;
    }

    fn adjust_aim(&mut self, change: i8, now: u64, dice: &mut Dice) {
        self.adjust_aim_with_rules(change, now, dice, &rules::DEFAULTS)
    }

    fn adjust_aim_with_rules(
        &mut self,
        change: i8,
        now: u64,
        dice: &mut Dice,
        book: &rules::RuleBook,
    ) {
        let a = &book.ai.gunners.aim;
        if self.aim_at != 0 && now >= self.aim_at {
            self.aim = self.aim.saturating_add(change).clamp(a.worst, a.best);
        }
        if self.aim_at == 0 || now >= self.aim_at {
            let [low, high] = a.every_ms;
            self.aim_at = now + dice.ms(low, high);
        }
    }

    fn fire(
        &mut self,
        (blaster, pair): (Blaster, bool),
        refire_ms: u32,
        now: u64,
        dice: &mut Dice,
    ) -> bool {
        self.fire_with_rules((blaster, pair), refire_ms, now, dice, &rules::DEFAULTS)
    }

    fn fire_with_rules(
        &mut self,
        (blaster, pair): (Blaster, bool),
        refire_ms: u32,
        now: u64,
        dice: &mut Dice,
        book: &rules::RuleBook,
    ) -> bool {
        if now < self.shot_at {
            return false;
        }
        let gunners = &book.ai.gunners;
        let (gap, burst) = spacing_with_rules(blaster, book);
        let jitter = gunners.jitter_ms;
        let gap = gap.saturating_add_signed(dice.roll_between(-jitter, jitter));
        match burst {
            Some((low, high)) => {
                if self.burst == 0 {
                    self.burst = dice.roll_between(i64::from(low), i64::from(high)) as u8;
                    self.pace_ms = paced_with_rules(
                        (u64::from(self.burst) * u64::from(refire_ms) + gap)
                            / u64::from(self.burst),
                        book,
                    );
                }
                self.burst -= 1;
                self.shot_at = if self.burst == 0 {
                    now + gap
                } else {
                    now + u64::from(refire_ms)
                };
            }
            None => {
                self.pace_ms = paced_with_rules(gap, book);
                self.shot_at = now
                    + if pair {
                        gap * gunners.pair_spacing / 1000
                    } else {
                        gap
                    };
            }
        }
        true
    }

    fn due(at: &mut u64, now: u64, (low, high): (u64, u64), dice: &mut Dice) -> bool {
        if now < *at {
            return false;
        }
        *at = now + dice.ms(low, high);
        true
    }
}
