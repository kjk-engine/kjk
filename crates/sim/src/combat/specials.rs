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

use std::f32::consts::FRAC_1_SQRT_2;

use collision::UNIT;

use crate::combat::Fighter;
use crate::combat::saber::duel::{meter, standing};
use crate::combat::sheet::{Blaster, Sheet, Weapon, feats};
use crate::combat::weapons;
use crate::math;
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

/// What a special costs, in percent of the bar: regeneration refills the
/// bar (C13) so one can be kept up a round, KOTOR's one feat attack a
/// round.
pub const COST_PERCENT: u16 = rules::feats::specials::COST_PERCENT;
/// A Power Blast's charge: steps of this long (ms), up to `CHARGE_STEPS`
/// (JA's Bryar alternate).
pub const CHARGE_STEP_MS: u64 = rules::feats::specials::power_blast::STEP_MS;
pub const CHARGE_STEPS: u64 = rules::feats::specials::power_blast::STEPS;
/// A charge held this long goes off by itself (JA's
/// `MAX_WEAPON_CHARGE_TIME`, ms).
pub const CHARGE_LIMIT_MS: u64 = rules::feats::specials::power_blast::LIMIT_MS;
/// A burst's shots are this far apart (JA's E-11 alternate refire, ms), or
/// the gun's own refire if that is shorter.
pub const BURST_GAP_MS: u32 = rules::feats::specials::rapid_shot::GAP_MS;
/// How far a sneak attack reaches, in units.
pub const SNEAK_REACH: f32 = rules::feats::sneak_attack::REACH_M / UNIT;

/// A feat special and the `feat.2da` rows of its line.
type Line = (fn(u8) -> Special, &'static [u16]);

/// A blaster's feat special, with its feat line's tier (1 to 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Special {
    PowerBlast(u8),
    RapidShot(u8),
    SniperShot(u8),
}

/// The feat lines, in the order `Picks` numbers them.
const FEAT_LINES: [Line; Special::LINES] = [
    (Special::PowerBlast, &feats::POWER_BLAST),
    (Special::RapidShot, &feats::RAPID_SHOT),
    (Special::SniperShot, &feats::SNIPER_SHOT),
];

impl Special {
    /// How many feat lines there are.
    pub const LINES: usize = 3;

    /// The special `sheet` takes with `blaster`. It is the line its wielder
    /// chose for that gun type (`Picks`), if the wielder still has that feat.
    /// Otherwise it is the first feat line the wielder has, in the order
    /// Power Blast, Rapid Shot, Sniper Shot. The type of gun never picks a
    /// line itself, so a gun has no feat attack of its own.
    pub fn of(sheet: &Sheet, blaster: Blaster) -> Option<Special> {
        sheet
            .picks
            .gun(blaster)
            .into_iter()
            .chain(0..Self::LINES)
            .find_map(|line| Self::of_line(sheet, line))
    }

    /// `sheet`'s special of `line`, at the highest of its rows held.
    fn of_line(sheet: &Sheet, line: usize) -> Option<Special> {
        let (special, rows) = FEAT_LINES[line];
        let tier = rows.iter().rposition(|row| sheet.knows(*row))?;
        Some(special(tier as u8 + 1))
    }

    /// Whether `sheet` knows `line`.
    pub fn known(sheet: &Sheet, line: usize) -> bool {
        Self::of_line(sheet, line).is_some()
    }

    /// The line `row` belongs to, if a blaster's.
    pub fn line_of(row: u16) -> Option<usize> {
        FEAT_LINES.iter().position(|(_, rows)| rows.contains(&row))
    }

    /// This special's line.
    pub fn line(self) -> usize {
        match self {
            Special::PowerBlast(_) => 0,
            Special::RapidShot(_) => 1,
            Special::SniperShot(_) => 2,
        }
    }

    /// The `feat.2da` row of this special.
    pub fn row(self) -> u16 {
        let tier = match self {
            Special::PowerBlast(tier) | Special::RapidShot(tier) | Special::SniperShot(tier) => {
                tier
            }
        };
        FEAT_LINES[self.line()].1[usize::from(tier.clamp(1, 3) - 1)]
    }

    /// The line after the one `blaster` takes now, among those `sheet`
    /// knows; none with fewer than two.
    pub fn next_line(sheet: &Sheet, blaster: Blaster) -> Option<usize> {
        let known: Vec<usize> = (0..Self::LINES)
            .filter(|line| Self::known(sheet, *line))
            .collect();
        let now = Self::of(sheet, blaster)?.line();
        let at = known.iter().position(|line| *line == now)?;
        (known.len() > 1).then(|| known[(at + 1) % known.len()])
    }

    /// `weapon` as this special's shot carries it: Power Blast's damage and
    /// its penalty to hit; Sniper Shot's threat range and bonus to hit. (Rapid Shot's penalty
    /// is the round's, `Shooting::exposed`.)
    pub fn shot(self, weapon: Weapon) -> Weapon {
        self.shot_with_rules(weapon, &rules::DEFAULTS)
    }

    /// [`Special::shot`] reading a live [`rules::RuleBook`].
    pub fn shot_with_rules(self, mut weapon: Weapon, book: &rules::RuleBook) -> Weapon {
        let power_blast = &book.feats.specials.power_blast;
        let sniper_shot = &book.feats.specials.sniper_shot;
        match self {
            Special::PowerBlast(tier) => {
                let bonus = power_blast.damage[usize::from(tier.clamp(1, 3) - 1)];
                weapon.damage_bonus = weapon.damage_bonus.saturating_add(bonus);
                weapon.attack_bonus = weapon
                    .attack_bonus
                    .saturating_sub(power_blast.attack_penalty);
            }
            Special::SniperShot(tier) => {
                let tier = usize::from(tier.clamp(1, 3) - 1);
                weapon.crit_threat = weapon
                    .crit_threat
                    .max(1)
                    .saturating_mul(sniper_shot.threat_times[tier]);
                weapon.attack_bonus = weapon
                    .attack_bonus
                    .saturating_add(sniper_shot.attack_bonus[tier]);
            }
            Special::RapidShot(_) => {}
        }
        weapon
    }

    /// KOTOR's penalties for the round after it: to hit, to defence.
    fn exposure_with_rules(self, book: &rules::RuleBook) -> (i8, i8) {
        match self {
            Special::PowerBlast(_) => (0, 0),
            Special::RapidShot(tier) => {
                let penalty =
                    book.feats.specials.rapid_shot.penalty[usize::from(tier.clamp(1, 3) - 1)];
                (penalty, penalty)
            }
            Special::SniperShot(_) => (0, book.feats.specials.sniper_shot.defence_penalty),
        }
    }

    /// A Rapid Shot's shots: Multi Shot's (its third tier), else Rapid
    /// Shot's.
    pub(super) fn burst_with_rules(self, book: &rules::RuleBook) -> u8 {
        let rapid_shot = &book.feats.specials.rapid_shot;
        match self {
            Special::RapidShot(3) => rapid_shot.multi_shots,
            _ => rapid_shot.shots,
        }
    }
}

/// What a special costs `sheet` under Jedi Academy's rules, in hundredths
/// of a point of its stamina. A Force user has no stamina under those
/// rules, and a feat attack never uses Force points, so it pays nothing.
pub fn cost(sheet: &Sheet) -> i32 {
    cost_with_rules(sheet, &rules::DEFAULTS)
}

/// [`cost`] reading a live [`rules::RuleBook`].
pub fn cost_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i32 {
    if sheet.max_fp > 0 {
        return 0;
    }
    i32::from(sheet.pool_with_rules(book)) * i32::from(book.feats.specials.cost_percent)
}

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

/// A fighter's blaster special under way, and the penalties of the last.
/// Carried in snapshots (one width whatever it holds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shooting {
    /// When [Feat attack] began a Power Blast's charge or a Sniper Shot's
    /// steadying (sim ms).
    pub charging_from: Option<u64>,
    /// Shots left of a Rapid Shot's burst.
    pub burst: u8,
    /// [Feat attack] was held on the last step (a burst goes on a press).
    pub alt_held: bool,
    /// The gun is in the aimed state. It turns true when `aim` reaches
    /// `Shooting::AIM_FULL` and false when `aim` falls back to 0.
    pub aiming: bool,
    /// How far the gun is raised to aim, from 0 to `Shooting::AIM_FULL`.
    pub aim: u32,
    /// Steadying a Sniper Shot.
    pub steadying: bool,
    /// KOTOR's penalties after a special: to hit and to defence (whole
    /// points), until then (sim ms).
    pub exposed: (i8, i8, u64),
    /// A pistol in each hand (`combat::pair`): the left gun's own weapon
    /// timer (the right's is `Fighter::weapon_wait_ms`), and whether the left
    /// fires next.
    pub off_ms: i32,
    pub next_off: bool,
    /// The left gun's one attack of a Rapid Shot's round is still to fire
    /// (`pair::pull_special`).
    pub off_burst: bool,
    /// The hands the last shot left (bit 0 the right, bit 1 the left):
    /// the gun each view flashes and kicks.
    pub hands: u8,
    /// The spread the last shots added (`combat::bloom`), thousandths of a
    /// degree, as it stood at `fired_at`.
    pub bloom_mdeg: u16,
    /// The aim's kick (pitch, yaw), thousandths of a degree, as it stood at
    /// `fired_at`; up is a smaller pitch.
    pub kick_mdeg: [i16; 2],
    /// When the last shot left (sim ms).
    pub fired_at: u64,
    /// Wrapping shot counter for each hand (0 = right, 1 = left), incremented
    /// on every shot by players and AI so views detect muzzle flashes and
    /// sounds cleanly across hybrid stances and snapshot gaps.
    pub shots: [u8; 2],
}

impl Shooting {
    /// The top of `aim`. Holding [Aim] raises `aim` by `aim::OUT_MS` a
    /// millisecond and letting go lowers it by `aim::IN_MS` a millisecond,
    /// so the gun is up after `aim::IN_MS` and down after `aim::OUT_MS`.
    pub const AIM_FULL: u32 = rules::weapons::aim::IN_MS * rules::weapons::aim::OUT_MS;

    /// [`Self::AIM_FULL`] reading a live [`rules::RuleBook`].
    pub fn aim_full(book: &rules::RuleBook) -> u32 {
        book.weapons.aim.in_ms * book.weapons.aim.out_ms
    }

    /// Raises the gun for `msec` while [Aim] is `held`, else lowers it.
    pub fn aim_step(&mut self, held: bool, msec: u32) {
        self.aim_step_with_rules(held, msec, &rules::DEFAULTS);
    }

    /// [`Shooting::aim_step`] reading a live [`rules::RuleBook`].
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

    /// How far the gun is raised, from 0.0 (lowered) to 1.0 (fully raised).
    pub fn aim_share(&self) -> f32 {
        self.aim_share_with_rules(&rules::DEFAULTS)
    }

    /// [`Shooting::aim_share`] reading a live [`rules::RuleBook`].
    pub fn aim_share_with_rules(&self, book: &rules::RuleBook) -> f32 {
        self.aim as f32 / Self::aim_full(book) as f32
    }

    /// How far the gun is raised, eased in and out: `aim_share` on a
    /// smootherstep. The view holds the player's own gun this far on its
    /// way to the eye (`game::aim_pose::lift`), and a shot's muzzle has
    /// moved this far onto the crosshair line
    /// (`world::firing::shot_muzzle`).
    pub fn raised(&self) -> f32 {
        self.raised_with_rules(&rules::DEFAULTS)
    }

    /// [`Shooting::raised`] reading a live [`rules::RuleBook`].
    pub fn raised_with_rules(&self, book: &rules::RuleBook) -> f32 {
        let s = self.aim_share_with_rules(book).clamp(0.0, 1.0);
        s * s * s * (s * (s * 6.0 - 15.0) + 10.0)
    }

    /// The character moves at walking speed: the gun is raised at all, or
    /// a Sniper Shot is steadying.
    pub fn slowed(&self) -> bool {
        self.aim > 0 || self.steadying
    }

    /// The penalties to hit and to defence at `now`.
    pub fn exposed(&self, now: u64) -> (i8, i8) {
        let (attack, defence, until) = self.exposed;
        if until > now {
            (attack, defence)
        } else {
            (0, 0)
        }
    }

    /// Drops a charge, a burst, the aim or a steadying under way (the gun
    /// was taken out of hand).
    pub fn interrupt(&mut self) {
        self.charging_from = None;
        self.burst = 0;
        self.off_ms = 0;
        self.lower();
        self.steadying = false;
        self.next_off = false;
        self.off_burst = false;
        self.clear_bloom();
    }

    /// The gun is lowered at once, out of the aimed state. A Sniper Shot
    /// that is steadying is dropped too, so it fires nothing and costs
    /// nothing. A Power Blast's charge is kept.
    pub fn lower(&mut self) {
        self.aim = 0;
        self.aiming = false;
        self.drop_steadying();
    }

    /// A Sniper Shot that is steadying, or steady and waiting for the gun to
    /// be ready, is dropped. It fires nothing and costs nothing.
    pub fn drop_steadying(&mut self) {
        if self.steadying {
            self.steadying = false;
            self.charging_from = None;
        }
    }

    /// The bloom and kick gone (`combat::bloom`): a gun out of hand, or put
    /// away, comes back true.
    pub fn clear_bloom(&mut self) {
        self.bloom_mdeg = 0;
        self.kick_mdeg = [0; 2];
        self.fired_at = 0;
    }

    /// The penalty to hit of the round after a special set at `now` a
    /// point less, to none at most (TSL's Rapid Shot Bonus items): once a
    /// round, as the penalty is set once a burst.
    pub fn ease(&mut self, now: u64) {
        self.ease_with_rules(now, &rules::DEFAULTS);
    }

    /// [`Shooting::ease`] reading a live [`rules::RuleBook`].
    pub fn ease_with_rules(&mut self, now: u64, book: &rules::RuleBook) {
        if self.exposed.2 == now + book.combat.timing.round_ms {
            self.exposed.0 = (self.exposed.0 + 1).min(0);
        }
    }

    /// KOTOR's Flurry: the Defense `by` points lower for the round after an
    /// attack at `now`, the penalty to hit a special left still standing.
    pub fn lower_defence(&mut self, by: i8, now: u64) {
        self.lower_defence_with_rules(by, now, &rules::DEFAULTS);
    }

    /// [`Shooting::lower_defence`] reading a live [`rules::RuleBook`].
    pub fn lower_defence_with_rules(&mut self, by: i8, now: u64, book: &rules::RuleBook) {
        let (attack, _) = self.exposed(now);
        self.exposed = (attack, -by, now + book.combat.timing.round_ms);
    }

    fn expose_with_rules(&mut self, special: Special, now: u64, book: &rules::RuleBook) {
        let (attack, defence) = special.exposure_with_rules(book);
        if (attack, defence) != (0, 0) {
            self.exposed = (attack, defence, now + book.combat.timing.round_ms);
        }
    }

    /// Records a shot fired from `hand` (0 = right, 1 = left).
    #[inline]
    pub fn record_shot(&mut self, hand: u8) {
        let idx = usize::from(hand.min(1));
        self.shots[idx] = self.shots[idx].wrapping_add(1);
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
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

    pub(crate) fn decode(input: &mut Reader) -> Result<Shooting, DecodeError> {
        let charging_from = read_fixed(input, &0, |input| input.u64(), "charge flag")?;
        let burst = input.u8()?;
        let at = input.at();
        let flags = input.u8()?;
        if flags > 127 {
            return Err(input.invalid("shooting flags", at));
        }
        let exposed = (input.i8()?, input.i8()?, input.u64()?);
        let off_ms = input.u32()? as i32;
        // Saves before bloom read none: no shot in a save is mid-burst.
        let (bloom_mdeg, kick_mdeg, fired_at) =
            if input.since(crate::since::snapshot::FEAT_DYNAMIC_CROSSHAIR) {
                let bloom = input.u16()?;
                let kick = [input.u16()? as i16, input.u16()? as i16];
                (bloom, kick, input.u64()?)
            } else {
                (0, [0; 2], 0)
            };
        // Saves before hold to aim read the gun lowered and no Sniper Shot
        // steadying. They drop the old Sniper Shot's aim flag, which the
        // next step sets again from the buttons held.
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
    let (dx, dy) = (from[0] - origin[0], from[1] - origin[1]);
    let length = (dx * dx + dy * dy).sqrt();
    length > 0.0 && dx * cos + dy * sin < -length * FRAC_1_SQRT_2
}

/// How a sneak attack finds its target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Exposure {
    /// The attacker is in the target's rear 90° (`behind`).
    pub behind: bool,
    /// Stunned, knocked down or gripped.
    pub held: bool,
    /// A creature that had no one to fight, or not yet aware of its foe.
    pub unaware: bool,
    /// From attacker to target (units).
    pub distance: f32,
}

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
    let tier = attacker.feats.count(&feats::SNEAK_ATTACK);
    let dodges = target.feats.count(&feats::UNCANNY_DODGE) > 0;
    let open = exposure.held || exposure.unaware || (exposure.behind && !dodges);
    let reach = book.feats.sneak_attack.reach_m / UNIT;
    if tier > 0 && open && exposure.distance <= reach {
        tier
    } else {
        0
    }
}
