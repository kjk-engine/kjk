//! Blaster feat specials (`Special`) and per-fighter shooting state (`Shooting`).

use collision::UNIT;

use crate::combat::sheet::{Blaster, Sheet, Weapon, feats};

pub const COST_PERCENT: u16 = rules::feats::specials::COST_PERCENT;
pub const CHARGE_STEP_MS: u64 = rules::feats::specials::power_blast::STEP_MS;
pub const CHARGE_STEPS: u64 = rules::feats::specials::power_blast::STEPS;
pub const CHARGE_LIMIT_MS: u64 = rules::feats::specials::power_blast::LIMIT_MS;
pub const BURST_GAP_MS: u32 = rules::feats::specials::rapid_shot::GAP_MS;
pub const SNEAK_REACH: f32 = rules::feats::sneak_attack::REACH_M / UNIT;

type Line = (fn(u8) -> Special, &'static [u16]);

/// A blaster's feat special, with its feat line's tier (1 to 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Special {
    PowerBlast(u8),
    RapidShot(u8),
    SniperShot(u8),
}

const FEAT_LINES: [Line; Special::LINES] = [
    (Special::PowerBlast, &feats::POWER_BLAST),
    (Special::RapidShot, &feats::RAPID_SHOT),
    (Special::SniperShot, &feats::SNIPER_SHOT),
];

impl Special {
    pub const LINES: usize = 3;

    #[inline]
    pub fn of(sheet: &Sheet, blaster: Blaster) -> Option<Special> {
        sheet
            .picks
            .gun(blaster)
            .into_iter()
            .chain(0..Self::LINES)
            .find_map(|line| Self::of_line(sheet, line))
    }

    fn of_line(sheet: &Sheet, line: usize) -> Option<Special> {
        let (special, rows) = FEAT_LINES[line];
        let tier = rows.iter().rposition(|row| sheet.knows(*row))?;
        Some(special(tier as u8 + 1))
    }

    #[inline]
    pub fn known(sheet: &Sheet, line: usize) -> bool {
        Self::of_line(sheet, line).is_some()
    }

    pub fn line_of(row: u16) -> Option<usize> {
        FEAT_LINES.iter().position(|(_, rows)| rows.contains(&row))
    }

    #[inline]
    pub fn line(self) -> usize {
        match self {
            Special::PowerBlast(_) => 0,
            Special::RapidShot(_) => 1,
            Special::SniperShot(_) => 2,
        }
    }

    #[inline]
    pub fn row(self) -> u16 {
        let tier = match self {
            Special::PowerBlast(tier) | Special::RapidShot(tier) | Special::SniperShot(tier) => {
                tier
            }
        };
        FEAT_LINES[self.line()].1[usize::from(tier.clamp(1, 3) - 1)]
    }

    pub fn next_line(sheet: &Sheet, blaster: Blaster) -> Option<usize> {
        let known: Vec<usize> = (0..Self::LINES)
            .filter(|line| Self::known(sheet, *line))
            .collect();
        let now = Self::of(sheet, blaster)?.line();
        let at = known.iter().position(|line| *line == now)?;
        (known.len() > 1).then(|| known[(at + 1) % known.len()])
    }

    #[inline]
    pub fn shot(self, weapon: Weapon) -> Weapon {
        self.shot_with_rules(weapon, &rules::DEFAULTS)
    }

    #[inline]
    pub fn shot_with_rules(self, mut weapon: Weapon, book: &rules::RuleBook) -> Weapon {
        match self {
            Special::PowerBlast(tier) => {
                let (bonus, penalty) =
                    combat_rules::combat_feats::power_blast_realtime_with_rules(tier, book);
                weapon.damage_bonus = weapon.damage_bonus.saturating_add(bonus);
                weapon.attack_bonus = weapon.attack_bonus.saturating_sub(penalty);
            }
            Special::SniperShot(tier) => {
                let (threat_times, attack_bonus, _) =
                    combat_rules::combat_feats::sniper_shot_realtime_with_rules(tier, book);
                weapon.crit_threat = weapon.crit_threat.max(1).saturating_mul(threat_times);
                weapon.attack_bonus = weapon.attack_bonus.saturating_add(attack_bonus);
            }
            Special::RapidShot(_) => {}
        }
        weapon
    }

    #[inline]
    pub fn exposure_with_rules(self, book: &rules::RuleBook) -> (i8, i8) {
        match self {
            Special::PowerBlast(_) => (0, 0),
            Special::RapidShot(tier) => {
                combat_rules::combat_feats::rapid_shot_exposure_realtime_with_rules(tier, book)
            }
            Special::SniperShot(tier) => {
                let (_, _, defence_penalty) =
                    combat_rules::combat_feats::sniper_shot_realtime_with_rules(tier, book);
                (0, defence_penalty)
            }
        }
    }

    #[inline]
    pub fn burst_with_rules(self, book: &rules::RuleBook) -> u8 {
        let rapid_shot = &book.feats.specials.rapid_shot;
        match self {
            Special::RapidShot(3) => rapid_shot.multi_shots,
            _ => rapid_shot.shots,
        }
    }
}

#[inline]
pub fn cost(sheet: &Sheet) -> i32 {
    cost_with_rules(sheet, &rules::DEFAULTS)
}

#[inline]
pub fn cost_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i32 {
    if sheet.max_fp > 0 {
        return 0;
    }
    i32::from(sheet.pool_with_rules(book)) * i32::from(book.feats.specials.cost_percent)
}

/// A fighter's blaster special under way, and the penalties of the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shooting {
    pub charging_from: Option<u64>,
    pub burst: u8,
    pub alt_held: bool,
    pub aiming: bool,
    pub aim: u32,
    pub steadying: bool,
    pub sniper_queued: bool,
    pub exposed: (i8, i8, u64),
    pub off_ms: i32,
    pub next_off: bool,
    pub off_burst: bool,
    pub hands: u8,
    pub bloom_mdeg: u16,
    pub kick_mdeg: [i16; 2],
    pub fired_at: u64,
    pub shots: [u8; 2],
}

impl Shooting {
    pub const AIM_FULL: u32 = rules::weapons::aim::IN_MS * rules::weapons::aim::OUT_MS;

    #[inline]
    pub fn aim_full(book: &rules::RuleBook) -> u32 {
        book.weapons.aim.in_ms * book.weapons.aim.out_ms
    }

    #[inline]
    pub fn aim_step(&mut self, held: bool, msec: u32) {
        self.aim_step_with_rules(held, msec, &rules::DEFAULTS);
    }

    #[inline]
    pub fn aim_step_with_rules(&mut self, held: bool, msec: u32, book: &rules::RuleBook) {
        let full = Self::aim_full(book);
        let aim = &book.weapons.aim;
        self.aim = if held {
            self.aim
                .saturating_add(aim.out_ms.saturating_mul(msec))
                .min(full)
        } else {
            self.aim.saturating_sub(aim.in_ms.saturating_mul(msec))
        };
        if self.aim == full {
            self.aiming = true;
        } else if self.aim == 0 {
            self.aiming = false;
        }
    }

    #[inline]
    pub fn aim_share(&self) -> f32 {
        self.aim_share_with_rules(&rules::DEFAULTS)
    }

    #[inline]
    pub fn aim_share_with_rules(&self, book: &rules::RuleBook) -> f32 {
        self.aim as f32 / Self::aim_full(book) as f32
    }

    #[inline]
    pub fn raised(&self) -> f32 {
        self.raised_with_rules(&rules::DEFAULTS)
    }

    #[inline]
    pub fn raised_with_rules(&self, book: &rules::RuleBook) -> f32 {
        let s = self.aim_share_with_rules(book).clamp(0.0, 1.0);
        s * s * s * (s * (s * 6.0 - 15.0) + 10.0)
    }

    #[inline]
    pub fn slowed(&self) -> bool {
        self.aim > 0 || self.steadying || self.sniper_queued
    }

    /// Whether a feat attack under way holds the gun up: a Power Blast that
    /// charges, or a Sniper Shot that steadies or waits steady for the gun.
    #[inline]
    pub fn holds_up(&self) -> bool {
        self.charging_from.is_some() || self.sniper_queued
    }

    /// Whether a Sniper Shot is steady and ready to fire at `now_ms`: either
    /// already queued awaiting gun cooldown, or held past `steady_ms`.
    #[inline]
    pub fn sniper_ready(&self, now_ms: u64) -> bool {
        self.sniper_ready_with_rules(now_ms, &rules::DEFAULTS)
    }

    /// [`Shooting::sniper_ready`] reading a live [`rules::RuleBook`].
    #[inline]
    pub fn sniper_ready_with_rules(&self, now_ms: u64, book: &rules::RuleBook) -> bool {
        self.sniper_queued
            || (self.steadying
                && self.charging_from.is_some_and(|from| {
                    let need = book.feats.specials.sniper_shot.steady_ms[usize::from(self.aiming)];
                    now_ms.saturating_sub(from) >= need
                }))
    }

    #[inline]
    pub fn exposed(&self, now: u64) -> (i8, i8) {
        let (attack, defence, until) = self.exposed;
        if until > now {
            (attack, defence)
        } else {
            (0, 0)
        }
    }

    #[inline]
    pub fn interrupt(&mut self) {
        self.charging_from = None;
        self.burst = 0;
        self.off_ms = 0;
        self.lower();
        self.steadying = false;
        self.sniper_queued = false;
        self.next_off = false;
        self.off_burst = false;
        self.clear_bloom();
    }

    #[inline]
    pub fn lower(&mut self) {
        self.aim = 0;
        self.aiming = false;
        self.drop_steadying();
    }

    #[inline]
    pub fn drop_steadying(&mut self) {
        if self.steadying || self.sniper_queued {
            self.steadying = false;
            self.sniper_queued = false;
            self.charging_from = None;
        }
    }

    #[inline]
    pub fn clear_bloom(&mut self) {
        self.bloom_mdeg = 0;
        self.kick_mdeg = [0; 2];
        self.fired_at = 0;
    }

    #[inline]
    pub fn lower_defence(&mut self, by: i8, now: u64) {
        self.lower_defence_with_rules(by, now, &rules::DEFAULTS);
    }

    #[inline]
    pub fn lower_defence_with_rules(&mut self, by: i8, now: u64, book: &rules::RuleBook) {
        let (attack, _) = self.exposed(now);
        self.exposed = (attack, -by, now + book.combat.timing.round_ms);
    }

    #[inline]
    pub fn record_shot(&mut self, hand: u8) {
        let idx = usize::from(hand.min(1));
        self.shots[idx] = self.shots[idx].wrapping_add(1);
    }
}

/// Resource pool used to fund a blaster feat special: Stamina under Advanced
/// duel rules, or the legacy Force/stamina bar under JA rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bar {
    pub pool: i32,
    pub cost: i32,
    stamina_cap: Option<u8>,
}

impl Bar {
    /// Builds a [`Bar`] using the default rulebook.
    #[inline]
    pub fn of(sheet: &Sheet, fighter: &crate::combat::Fighter, duel: bool) -> Bar {
        Self::of_with_rules(sheet, fighter, duel, &rules::DEFAULTS)
    }

    /// [`Bar::of`] reading a live [`rules::RuleBook`].
    #[inline]
    pub fn of_with_rules(
        sheet: &Sheet,
        fighter: &crate::combat::Fighter,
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
        let cap = crate::saber::duel::cap_with_rules(sheet.level, book);
        let cost =
            crate::saber::duel::special_cost(i32::from(book.feats.specials.cost_percent), cap);
        let points = crate::saber::duel::meter(fighter);
        let tired = points <= book.duel.meters.tired;
        Bar {
            pool: if !tired && points >= cost {
                points * 100
            } else {
                0
            },
            cost: cost * 100,
            stamina_cap: Some(cap),
        }
    }

    /// Whether the special can be funded now.
    #[inline]
    pub fn affordable(self) -> bool {
        self.pool >= self.cost
    }

    /// Writes the remaining `pool` back onto `fighter`.
    #[inline]
    pub fn settle(self, fighter: &mut crate::combat::Fighter, pool: i32) {
        match self.stamina_cap {
            Some(cap) => crate::saber::duel::spend(fighter, (self.pool - pool) / 100, cap),
            None => fighter.fp = pool,
        }
    }
}
