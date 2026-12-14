//! Force state and leaf types carried on `Fighter`.

use sim_core::SimId;

use super::check;
use super::effects::state;
use super::sheet::{Sheet, feats};
use super::spells::*;

/// Force Deflection and Force Redirection: TSL's Force bolt deflection helpers.
pub mod deflection {
    use super::Sheet;

    /// What Force Redirection adds to the deflection bonus of every weapon
    /// `sheet` uses: nothing without it.
    #[inline]
    pub fn bonus(sheet: &Sheet) -> i8 {
        bonus_with_rules(sheet, &rules::DEFAULTS)
    }

    /// [`bonus`] reading a live [`rules::RuleBook`].
    #[inline]
    pub fn bonus_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> i8 {
        combat_rules::deflect::force_redirection_bonus_with_rules(&sheet.powers, book)
    }

    /// The bolt level `sheet` turns bolts at without a lightsaber, with
    /// the deflection bonus `deflect` (`bonus` included); 0 when it knows
    /// neither power. Force Deflection never reaches the level that sends a
    /// bolt back at its shooter.
    #[inline]
    pub fn bolt_level(sheet: &Sheet, deflect: i8) -> u8 {
        bolt_level_with_rules(sheet, deflect, &rules::DEFAULTS)
    }

    /// [`bolt_level`] reading a live [`rules::RuleBook`].
    #[inline]
    pub fn bolt_level_with_rules(sheet: &Sheet, deflect: i8, book: &rules::RuleBook) -> u8 {
        combat_rules::deflect::force_bolt_level_with_rules(&sheet.powers, deflect, book)
    }

    /// Like `bolt_level`, rolling any remainder with `rng`.
    #[inline]
    pub fn bolt_level_roll(sheet: &Sheet, deflect: i8, rng: &mut sim_core::rng::SimRng) -> u8 {
        bolt_level_roll_with_rules(sheet, deflect, rng, &rules::DEFAULTS)
    }

    /// [`bolt_level_roll`] reading a live [`rules::RuleBook`].
    #[inline]
    pub fn bolt_level_roll_with_rules(
        sheet: &Sheet,
        deflect: i8,
        rng: &mut sim_core::rng::SimRng,
        book: &rules::RuleBook,
    ) -> u8 {
        combat_rules::deflect::force_bolt_level_roll_with_rules(&sheet.powers, deflect, rng, book)
    }
}

/// `IMMUNITY_TYPE_*` values shared by Force crowd control and lasting effects.
pub mod immunity {
    pub const MIND_SPELLS: u8 = 1;
    pub const POISON: u8 = 2;
    pub const FEAR: u8 = 4;
    pub const TRAP: u8 = 5;
    pub const PARALYSIS: u8 = 6;
    pub const STUN: u8 = 12;
    pub const SLEEP: u8 = 13;
}

/// The JA powers KOTOR's chains map onto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Power {
    Push,
    Pull,
    Lightning,
    Drain,
    Grip,
    Speed,
    Heal,
    Protect,
    Absorb,
    MindTrick,
    Stun,
    Rage,
    Sight,
    Valor,
    Resist,
    Slow,
    Dispel,
    Scripted,
}

/// The JA power and level a `spells.2da` row gives.
pub fn of_row(row: u16) -> Option<(Power, u8)> {
    Some(match row {
        FORCE_POWER_DRAIN_FORCE => (Power::Drain, 1),
        FORCE_POWER_IMPROVED_DRAIN_FORCE => (Power::Drain, 2),
        FORCE_POWER_MASTER_DRAIN_FORCE => (Power::Drain, 3),
        FORCE_POWER_MASTER_HEAL => (Power::Heal, 3),
        FORCE_POWER_FORCE_CRUSH => (Power::Grip, 3),
        FORCE_POWER_MIND_TRICK => (Power::MindTrick, 1),
        FORCE_POWER_CONFUSION => (Power::MindTrick, 2),
        FORCE_POWER_DROID_TRICK => (Power::MindTrick, 1),
        FORCE_POWER_DROID_CONFUSION => (Power::MindTrick, 2),
        FORCE_POWER_FORCE_SCREAM
        | FORCE_POWER_IMPROVED_FORCE_SCREAM
        | FORCE_POWER_MASTER_FORCE_SCREAM => (Power::Stun, 1),
        FORCE_POWER_FURY => (Power::Rage, 1),
        FORCE_POWER_IMPROVED_FURY => (Power::Rage, 2),
        FORCE_POWER_MASTER_FURY => (Power::Rage, 3),
        WOOKIEE_RAGE_I => (Power::Rage, 1),
        WOOKIEE_RAGE_II => (Power::Rage, 2),
        WOOKIEE_RAGE_III => (Power::Rage, 3),
        FORCE_POWER_FORCE_SIGHT => (Power::Sight, 1),
        FORCE_POWER_FORCE_PUSH => (Power::Push, 1),
        FORCE_POWER_FORCE_WHIRLWIND => (Power::Push, 2),
        FORCE_POWER_FORCE_WAVE => (Power::Push, 3),
        FORCE_POWER_SHOCK => (Power::Lightning, 1),
        FORCE_POWER_LIGHTNING => (Power::Lightning, 2),
        FORCE_POWER_FORCE_STORM => (Power::Lightning, 3),
        FORCE_POWER_DRAIN_LIFE => (Power::Drain, 2),
        FORCE_POWER_DEATH_FIELD => (Power::Drain, 3),
        FORCE_POWER_WOUND => (Power::Grip, 1),
        FORCE_POWER_CHOKE => (Power::Grip, 2),
        FORCE_POWER_KILL => (Power::Grip, 3),
        FORCE_POWER_SPEED_BURST => (Power::Speed, 1),
        FORCE_POWER_KNIGHT_SPEED => (Power::Speed, 2),
        FORCE_POWER_SPEED_MASTERY => (Power::Speed, 3),
        FORCE_POWER_CURE => (Power::Heal, 1),
        FORCE_POWER_HEAL => (Power::Heal, 2),
        FORCE_POWER_FORCE_AURA => (Power::Protect, 1),
        FORCE_POWER_FORCE_SHIELD => (Power::Protect, 2),
        FORCE_POWER_FORCE_ARMOR => (Power::Protect, 3),
        FORCE_POWER_RESIST_FORCE => (Power::Absorb, 1),
        FORCE_POWER_FORCE_IMMUNITY => (Power::Absorb, 2),
        FORCE_POWER_AFFECT_MIND => (Power::MindTrick, 1),
        FORCE_POWER_DOMINATE => (Power::MindTrick, 2),
        FORCE_POWER_STUN
        | FORCE_POWER_STASIS
        | FORCE_POWER_MASS_STASIS
        | FORCE_POWER_FEAR
        | FORCE_POWER_HORROR
        | FORCE_POWER_INSANITY
        | FORCE_POWER_DROID_STUN
        | FORCE_POWER_DROID_DISABLE
        | FORCE_POWER_DROID_DESTROY => (Power::Stun, 1),
        FORCE_POWER_FORCE_VALOR => (Power::Valor, 1),
        FORCE_POWER_KNIGHT_VALOR => (Power::Valor, 2),
        FORCE_POWER_MASTER_VALOR => (Power::Valor, 3),
        FORCE_POWER_RESIST_ENERGY_1 => (Power::Resist, 1),
        FORCE_POWER_RESIST_ENERGY_2 => (Power::Resist, 2),
        FORCE_POWER_SLOW => (Power::Slow, 1),
        FORCE_POWER_AFFLICTION => (Power::Slow, 2),
        FORCE_POWER_PLAGUE => (Power::Slow, 3),
        FORCE_POWER_SUPRESS_FORCE => (Power::Dispel, 1),
        FORCE_POWER_FORCE_BREACH => (Power::Dispel, 2),
        _ => return None,
    })
}

/// What holds a stunned character still (`ForceState::hold`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hold {
    #[default]
    Stun,
    Paralyze,
    Fear,
    Sleep,
    DroidStun,
    Whirlwind,
    Choke,
    Ears,
}

impl Hold {
    pub fn immunity(self) -> Option<u8> {
        match self {
            Hold::Stun => Some(immunity::STUN),
            Hold::Paralyze => Some(immunity::PARALYSIS),
            Hold::Fear => Some(immunity::FEAR),
            Hold::Sleep => Some(immunity::SLEEP),
            Hold::DroidStun | Hold::Whirlwind | Hold::Choke | Hold::Ears => None,
        }
    }

    pub fn feat(self) -> Option<u16> {
        match self {
            Hold::Stun => Some(feats::FORCE_IMMUNITY_STUN),
            Hold::Paralyze => Some(feats::FORCE_IMMUNITY_PARALYSIS),
            Hold::Fear => Some(feats::FORCE_IMMUNITY_FEAR),
            Hold::Sleep | Hold::DroidStun | Hold::Whirlwind | Hold::Choke | Hold::Ears => None,
        }
    }

    pub fn state(self) -> u8 {
        match self {
            Hold::Stun | Hold::Ears => state::STUNNED,
            Hold::Paralyze => state::PARALYZED,
            Hold::Fear => state::HORRIFIED,
            Hold::Sleep => state::SLEEP,
            Hold::DroidStun => state::DROID_STUN,
            Hold::Whirlwind => state::WHIRLWIND,
            Hold::Choke => state::CHOKE,
        }
    }

    pub const ALL: [Hold; 8] = [
        Hold::Stun,
        Hold::Paralyze,
        Hold::Fear,
        Hold::Sleep,
        Hold::DroidStun,
        Hold::Whirlwind,
        Hold::Choke,
        Hold::Ears,
    ];

    #[inline]
    pub fn code(self) -> u8 {
        match self {
            Hold::Stun => 0,
            Hold::Fear => 1,
            Hold::Paralyze => 2,
            Hold::Sleep => 3,
            Hold::DroidStun => 4,
            Hold::Whirlwind => 5,
            Hold::Choke => 6,
            Hold::Ears => 7,
        }
    }

    #[inline]
    pub fn of_code(code: u8) -> Option<Hold> {
        [
            Hold::Stun,
            Hold::Fear,
            Hold::Paralyze,
            Hold::Sleep,
            Hold::DroidStun,
            Hold::Whirlwind,
            Hold::Choke,
            Hold::Ears,
        ]
        .get(usize::from(code))
        .copied()
    }
}

/// A power channelled while its button is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channel {
    pub power: Power,
    pub level: u8,
    pub row: u16,
    pub until: u64,
    pub next_tick: u64,
    pub from: u64,
    pub target: Option<SimId>,
}

impl Channel {
    pub const BLANK: Channel = Channel {
        power: Power::Push,
        level: 1,
        row: 0,
        until: 0,
        next_tick: 0,
        from: 0,
        target: None,
    };
}

/// What a stream of slices takes or gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Hurt(Option<u8>),
    Heal,
    Pool,
}

/// What one roll of a lightning or drain power's impact script dealt, dealt out
/// in equal slices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stream {
    pub by: SimId,
    pub flow: Flow,
    pub left: i32,
    pub slices: u8,
    pub next: u64,
}

/// How many streams a character can take at once.
pub const STREAMS: usize = 4;

impl Stream {
    fn take(&mut self, now: u64, every_ms: u64) -> Option<i32> {
        if self.slices == 0 || self.next > now {
            return None;
        }
        let slice = self.left / i32::from(self.slices);
        self.left -= slice;
        self.slices -= 1;
        self.next += every_ms;
        Some(slice)
    }
}

/// A hand held out (JA's `forceHandExtend`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    Push,
    Pull,
    Choke,
    Cast,
}

/// A Classic-mode Force power cast waiting for its conjure time to reach the
/// cast point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingCast {
    pub spell_row: u16,
    pub flags: u16,
    pub target: SimId,
    pub at_bits: [u32; 3],
    pub due_ms: u64,
}

impl PendingCast {
    pub const BLANK: PendingCast = PendingCast {
        spell_row: 0,
        flags: 0,
        target: SimId(0),
        at_bits: [0; 3],
        due_ms: 0,
    };

    #[inline]
    pub fn at(&self) -> [f32; 3] {
        [
            f32::from_bits(self.at_bits[0]),
            f32::from_bits(self.at_bits[1]),
            f32::from_bits(self.at_bits[2]),
        ]
    }
}

/// The saving throw that first allowed a hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldSave {
    pub index: u8,
    pub dc: i32,
}

/// One roll to break free (`ForceState::roll_free`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Struggled {
    pub save: HoldSave,
    pub roll: i32,
    pub total: i32,
    pub saved: bool,
}

/// What kind of hold `ForceState::hold` applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldKind {
    Combat(Option<HoldSave>),
    Story,
    Own,
}

/// What a character's Force is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ForceState {
    pub regen_at: u64,
    pub fp_carry: i32,
    pub held: u16,
    pub speed_until: u64,
    pub protect_until: u64,
    pub absorb_until: u64,
    pub trick_until: u64,
    pub speed_level: u8,
    pub protect_level: u8,
    pub absorb_level: u8,
    pub trick_level: u8,
    pub channel: Option<Channel>,
    pub hand: Option<(Gesture, u64)>,
    pub push_pull_ready: u64,
    pub grip_ready: u64,
    pub lightning_ready: u64,
    pub drain_ready: u64,
    pub gripped_by: Option<SimId>,
    pub stunned_until: u64,
    pub immune_until: u64,
    pub hold: Hold,
    pub confused_until: u64,
    pub tricked: u64,
    pub jumping: bool,
    pub jump_paid_at: u64,
    pub rage_until: u64,
    pub rage_level: u8,
    pub rage_paid_at: u64,
    pub recover_until: u64,
    pub sight_until: u64,
    pub state: u8,
    pub state_until: u64,
    pub ears_until: u64,
    pub cast_loop: Option<(u16, u64, u64)>,
    pub save: Option<HoldSave>,
    pub save_due: u64,
    pub rolls: u8,
    pub recent: u8,
    pub recent_until: u64,
    pub cast_pause_until: u64,
    pub streams: [Option<Stream>; STREAMS],
    pub pending_cast: Option<PendingCast>,
}

impl ForceState {
    pub fn hold(&mut self, now: u64, ms: u64, kind: HoldKind) -> bool {
        self.hold_with_rules(now, ms, kind, &rules::DEFAULTS)
    }

    pub fn hold_with_rules(
        &mut self,
        now: u64,
        ms: u64,
        kind: HoldKind,
        book: &rules::RuleBook,
    ) -> bool {
        let crowd = &book.force.crowd;
        if self.immune_until > now {
            return false;
        }
        let recent = if self.recent_until > now {
            self.recent
        } else {
            0
        };
        let (length, save) = match kind {
            HoldKind::Story | HoldKind::Own => (ms.min(crowd.hold_ms), None),
            HoldKind::Combat(save) => {
                if recent >= crowd.most_recent {
                    return false;
                }
                let full = ms.min(crowd.longest_ms);
                let percent = match recent {
                    0 => 100,
                    1 => crowd.second_percent,
                    _ => crowd.third_percent,
                };
                ((full * percent / 100).max(full.min(crowd.round_ms)), save)
            }
        };
        self.stunned_until = now + length;
        self.immune_until = self.stunned_until + crowd.immune_ms;
        self.save = save;
        self.save_due = now + crowd.round_ms;
        self.rolls = 0;
        if kind != HoldKind::Story {
            self.recent = recent.saturating_add(1);
            self.recent_until = self.stunned_until + crowd.recent_ms;
        }
        true
    }

    pub fn due(&self, now: u64) -> Option<(HoldSave, i32)> {
        self.due_with_rules(now, &rules::DEFAULTS)
    }

    pub fn due_with_rules(&self, now: u64, book: &rules::RuleBook) -> Option<(HoldSave, i32)> {
        let save = self.save?;
        (self.stunned_until > now && now >= self.save_due).then_some((
            save,
            i32::from(self.rolls) * book.force.crowd.struggle_bonus,
        ))
    }

    pub fn struggle(&mut self, now: u64, saved: bool) {
        self.struggle_with_rules(now, saved, &rules::DEFAULTS);
    }

    pub fn struggle_with_rules(&mut self, now: u64, saved: bool, book: &rules::RuleBook) {
        if saved {
            self.release_with_rules(now, book);
        } else {
            self.rolls = self.rolls.saturating_add(1);
            self.save_due += book.force.crowd.round_ms;
        }
    }

    pub fn roll_free(
        &mut self,
        now: u64,
        d20: impl FnOnce() -> i32,
        save: impl FnOnce(usize) -> i32,
    ) -> Option<Struggled> {
        self.roll_free_with_rules(now, d20, save, &rules::DEFAULTS)
    }

    pub fn roll_free_with_rules(
        &mut self,
        now: u64,
        d20: impl FnOnce() -> i32,
        save: impl FnOnce(usize) -> i32,
        book: &rules::RuleBook,
    ) -> Option<Struggled> {
        let (hold, bonus) = self.due_with_rules(now, book)?;
        let roll = d20();
        let total = save(usize::from(hold.index)) + bonus;
        let saved = check(roll, total, hold.dc);
        self.struggle_with_rules(now, saved, book);
        Some(Struggled {
            save: hold,
            roll,
            total,
            saved,
        })
    }

    pub fn weary(&self, now: u64) -> bool {
        self.weary_with_rules(now, &rules::DEFAULTS)
    }

    pub fn weary_with_rules(&self, now: u64, book: &rules::RuleBook) -> bool {
        self.immune_until <= now
            && self.recent_until > now
            && self.recent >= book.force.crowd.most_recent
    }

    pub fn release(&mut self, now: u64) {
        self.release_with_rules(now, &rules::DEFAULTS);
    }

    pub fn release_with_rules(&mut self, now: u64, book: &rules::RuleBook) {
        let crowd = &book.force.crowd;
        if self.stunned_until <= now {
            return;
        }
        if self.recent_until == self.stunned_until + crowd.recent_ms {
            self.recent_until = now + crowd.recent_ms;
        }
        self.stunned_until = now;
        self.immune_until = now + crowd.immune_ms;
        self.save = None;
    }

    pub fn cover_ears(&mut self, now: u64) -> bool {
        self.cover_ears_with_rules(now, &rules::DEFAULTS)
    }

    pub fn cover_ears_with_rules(&mut self, now: u64, book: &rules::RuleBook) -> bool {
        if self.deaf_with_rules(now, book) || self.stunned_until > now {
            return false;
        }
        self.stunned_until = now + book.force.crowd.ears_ms;
        self.hold = Hold::Ears;
        self.save = None;
        self.rolls = 0;
        self.ears_until = self.stunned_until;
        true
    }

    pub fn deaf(&self, now: u64) -> bool {
        self.deaf_with_rules(now, &rules::DEFAULTS)
    }

    pub fn deaf_with_rules(&self, now: u64, book: &rules::RuleBook) -> bool {
        self.ears_until > 0 && now < self.ears_until + book.force.crowd.ears_immune_ms
    }

    pub fn covering_ears(&self, now: u64) -> Option<u64> {
        self.covering_ears_with_rules(now, &rules::DEFAULTS)
    }

    pub fn covering_ears_with_rules(&self, now: u64, book: &rules::RuleBook) -> Option<u64> {
        (self.hold == Hold::Ears && self.stunned_until > now)
            .then(|| self.stunned_until.saturating_sub(book.force.crowd.ears_ms))
    }

    pub fn held_since(&self) -> u64 {
        self.held_since_with_rules(&rules::DEFAULTS)
    }

    pub fn held_since_with_rules(&self, book: &rules::RuleBook) -> u64 {
        if self.hold == Hold::Ears {
            return self.stunned_until.saturating_sub(book.force.crowd.ears_ms);
        }
        let rounds = u64::from(self.rolls) + 1;
        self.save_due
            .saturating_sub(rounds * book.force.crowd.round_ms)
    }

    #[inline]
    pub fn pausing(&self, now: u64) -> bool {
        self.cast_pause_until > now
            || self.speed_until > now
            || self.protect_until > now
            || self.absorb_until > now
            || self.trick_until > now
            || self.rage_until > now
            || self.sight_until > now
            || self.jumping
            || self
                .channel
                .is_some_and(|channel| channel.power != Power::Drain)
    }

    #[inline]
    pub fn hand_out(&self, now: u64) -> bool {
        self.hand.is_some_and(|(_, until)| until > now) || self.channel.is_some()
    }

    #[inline]
    pub fn stunned(&self, now: u64) -> bool {
        self.stunned_until > now || (self.state_until > now && state::holds(self.state))
    }

    #[inline]
    pub fn absorbing(&self, now: u64) -> u8 {
        if self.absorb_until > now {
            self.absorb_level
        } else {
            0
        }
    }

    pub fn stop(&mut self) {
        self.speed_until = 0;
        self.protect_until = 0;
        self.absorb_until = 0;
        self.trick_until = 0;
        self.channel = None;
        self.hand = None;
        self.cast_loop = None;
        self.tricked = 0;
        self.jumping = false;
        self.rage_until = 0;
        self.sight_until = 0;
        self.pending_cast = None;
    }

    pub fn stop_realtime(&mut self, now: u64) -> bool {
        self.stop();
        self.speed_level = 0;
        self.protect_level = 0;
        self.absorb_level = 0;
        self.trick_level = 0;
        self.rage_level = 0;
        self.rage_paid_at = 0;
        self.recover_until = 0;
        self.streams = [None; STREAMS];
        self.held = 0;
        self.jump_paid_at = 0;
        self.cast_pause_until = 0;
        let was_gripped = self.gripped_by.take().is_some();
        if was_gripped {
            self.hold = Hold::default();
            self.stunned_until = self.stunned_until.min(now);
            self.save = None;
        }
        was_gripped
    }

    #[inline]
    pub fn raging(&self, now: u64) -> u8 {
        if self.rage_until > now {
            self.rage_level
        } else {
            0
        }
    }

    #[inline]
    pub fn refire(&self, now: u64) -> f32 {
        self.refire_with_rules(now, &rules::DEFAULTS)
    }

    #[inline]
    pub fn refire_with_rules(&self, now: u64, book: &rules::RuleBook) -> f32 {
        if self.rage_until > now {
            book.force.rage.refire
        } else if self.recover_until > now {
            book.force.rage.recover_refire
        } else {
            1.0
        }
    }

    pub fn stream(
        &mut self,
        by: SimId,
        flow: Flow,
        total: i32,
        slices: u8,
        (now, every_ms): (u64, u64),
    ) -> i32 {
        let same = |stream: &Option<Stream>| {
            stream.is_some_and(|stream| stream.by == by && stream.flow == flow)
        };
        let slot = match self.streams.iter().position(same) {
            Some(at) => Some(at),
            None => self.streams.iter().position(Option::is_none),
        };
        let Some(slot) = slot.filter(|_| slices > 1) else {
            return total;
        };
        let total = total + self.streams[slot].map_or(0, |old| old.left);
        let mut stream = Stream {
            by,
            flow,
            left: total,
            slices,
            next: now,
        };
        let first = stream.take(now, every_ms).unwrap_or(total);
        self.streams[slot] = Some(stream);
        first
    }

    pub fn due_slices(&mut self, now: u64, every_ms: u64) -> Vec<(SimId, Flow, i32)> {
        let mut due = Vec::new();
        let mut running = [None; STREAMS];
        let mut count = 0;
        for mut stream in self.streams.into_iter().flatten() {
            while let Some(slice) = stream.take(now, every_ms) {
                due.push((stream.by, stream.flow, slice));
            }
            if stream.slices > 0 {
                running[count] = Some(stream);
                count += 1;
            }
        }
        self.streams = running;
        due
    }
}

/// KOTOR's Force power DC for `caster` (`GetSpellSaveDC`):
/// base + level + WIS + CHA + Force Focus.
#[inline]
pub fn save_dc(caster: &crate::combat::Sheet) -> i32 {
    save_dc_with_rules(caster, &rules::DEFAULTS)
}

/// [`save_dc`] reading a live [`rules::RuleBook`].
#[inline]
pub fn save_dc_with_rules(caster: &crate::combat::Sheet, book: &rules::RuleBook) -> i32 {
    save_dc_for_with_rules(caster, None, book)
}

/// [`save_dc_with_rules`] for a specific `spells.2da` `row`.
#[inline]
pub fn save_dc_for_with_rules(
    caster: &crate::combat::Sheet,
    row: Option<u16>,
    book: &rules::RuleBook,
) -> i32 {
    use crate::combat::sheet::{Ability, feats, flags};
    let tsl = caster.flags & flags::TSL != 0;
    let focus_table = if tsl {
        book.feats.force_focus.dc_tsl
    } else {
        book.feats.force_focus.dc
    };
    let focus = feats::FORCE_FOCUS
        .iter()
        .zip(focus_table)
        .filter(|(feat, _)| caster.knows(**feat))
        .map(|(_, bonus)| bonus)
        .max()
        .unwrap_or(0);
    let base = if tsl && row.is_some_and(|r| book.force.rolls.scream_rows_tsl.contains(&r)) {
        book.force.rolls.scream_dc_base_tsl
    } else {
        book.force.rolls.dc_base
    };
    base + i32::from(caster.level)
        + caster.modifier(Ability::Wisdom)
        + caster.modifier(Ability::Charisma)
        + focus
}

/// Force resistance (`ResistForce`; 0 for none).
#[inline]
pub fn resistance(level: u8, tier: u8, granted: i32) -> i32 {
    resistance_with_rules(level, tier, granted, &rules::DEFAULTS)
}

/// [`resistance`] reading a live [`rules::RuleBook`].
#[inline]
pub fn resistance_with_rules(level: u8, tier: u8, granted: i32, book: &rules::RuleBook) -> i32 {
    let rolls = &book.force.rolls;
    let from_absorb = match tier.min(2) {
        0 => 0,
        tier => {
            rolls.resistance_base + rolls.resistance_per_tier * i32::from(tier) + i32::from(level)
        }
    };
    from_absorb.max(granted).clamp(0, rolls.resistance_most)
}
