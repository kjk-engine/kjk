//! KOTOR lasting effect data types and state predicates carried on `Fighter`.

use super::fighter::Fighter;
use super::force::{self, Power, immunity};
use super::gear;
use super::items;
use super::sheet::{Ability, Sheet, flags, type_rows};

/// Damage type rows covered by Energy Resistance.
pub const RESIST_TYPES: [u8; 4] = [
    type_rows::COLD,
    type_rows::ELECTRICAL,
    type_rows::FIRE,
    type_rows::SONIC,
];

/// What a lasting script effect changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifies {
    Ability,
    Defence,
    Save,
    Attack,
    Damage,
    Resistance,
    DamageImmunity,
    Immunity,
    Speed,
    Attacks,
    Skill,
    AssuredHit,
    ForceResistance,
    ForcePoints,
    Visual,
    Vitality,
    Poison,
    Disguise,
    State,
    Blind,
    TrueSeeing,
    Fury,
    ForceSight,
    ForceBody,
    BodyFuel,
    PsychicStatic,
    Faction,
    VpRegen,
    FpRegen,
    Regenerate,
    Icon,
    Haste,
    Concealment,
    SpellImmunity,
    Invisibility,
    DamageReduction,
    DamageShield,
    BlasterDeflection,
    AssuredDeflection,
    Hold,
    Knockdown,
}

/// `INVISIBILITY_TYPE_NORMAL`: the invisibility its bearer's attacks end.
pub const INVISIBLE_NORMAL: i16 = 1;

/// The id a character's poison goes by among its effects.
pub const POISON_ID: u32 = u32::MAX - 1;

impl Modifies {
    const ALL: [Modifies; 41] = [
        Modifies::Ability,
        Modifies::Defence,
        Modifies::Save,
        Modifies::Attack,
        Modifies::Damage,
        Modifies::Resistance,
        Modifies::DamageImmunity,
        Modifies::Immunity,
        Modifies::Speed,
        Modifies::Attacks,
        Modifies::Skill,
        Modifies::AssuredHit,
        Modifies::ForceResistance,
        Modifies::ForcePoints,
        Modifies::Visual,
        Modifies::Vitality,
        Modifies::Poison,
        Modifies::Disguise,
        Modifies::State,
        Modifies::Blind,
        Modifies::TrueSeeing,
        Modifies::Fury,
        Modifies::ForceSight,
        Modifies::ForceBody,
        Modifies::BodyFuel,
        Modifies::PsychicStatic,
        Modifies::Faction,
        Modifies::VpRegen,
        Modifies::FpRegen,
        Modifies::Regenerate,
        Modifies::Icon,
        Modifies::Haste,
        Modifies::Concealment,
        Modifies::SpellImmunity,
        Modifies::Invisibility,
        Modifies::DamageReduction,
        Modifies::DamageShield,
        Modifies::BlasterDeflection,
        Modifies::AssuredDeflection,
        Modifies::Hold,
        Modifies::Knockdown,
    ];

    #[inline]
    pub fn index(self) -> u8 {
        Modifies::ALL.iter().position(|m| *m == self).unwrap_or(0) as u8
    }

    #[inline]
    pub fn of_index(index: u8) -> Option<Modifies> {
        Modifies::ALL.get(usize::from(index)).copied()
    }
}

/// A save a lasting effect changes: Fortitude, Reflex, Will, or all.
pub const ALL_SAVES: u8 = 3;

/// The `spells.2da` row a `[sim]` mod's temporary round modifier carries.
pub const MOD_ROUND_SPELL: u16 = u16::MAX - 1;

/// An effect's subtype (nwscript's `SUBTYPE_*`, and its numbers), which
/// `SupernaturalEffect` and `ExtraordinaryEffect` set on an effect. Every
/// effect is made magical. It changes nothing about what the effect does:
/// scripts read it back (`GetEffectSubType`) to tell their own effects from
/// others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Subtype {
    #[default]
    Magical = 8,
    Supernatural = 16,
    Extraordinary = 24,
}

impl Subtype {
    pub fn of_number(number: u8) -> Option<Subtype> {
        [
            Subtype::Magical,
            Subtype::Supernatural,
            Subtype::Extraordinary,
        ]
        .into_iter()
        .find(|subtype| *subtype as u8 == number)
    }
}

/// One lasting effect on a character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lasting {
    pub modifies: Modifies,
    pub amount: i16,
    pub of: u8,
    pub until: u64,
    pub spell: u16,
    pub by: u32,
    pub id: u32,
    pub at: u64,
    pub third: u32,
    pub subtype: Subtype,
}

impl Lasting {
    pub const BLANK: Lasting = Lasting {
        modifies: Modifies::Ability,
        amount: 0,
        of: 0,
        until: 0,
        spell: 0,
        by: 0,
        id: 0,
        at: 0,
        third: 0,
        subtype: Subtype::Magical,
    };
}

/// KOTOR's states (`SETSTATE` effect).
pub mod state {
    use super::super::sheet::feats;
    use super::immunity;

    pub const CONFUSED: u8 = 1;
    pub const FRIGHTENED: u8 = 2;
    pub const DROID_STUN: u8 = 3;
    pub const STUNNED: u8 = 4;
    pub const PARALYZED: u8 = 5;
    pub const SLEEP: u8 = 6;
    pub const CHOKE: u8 = 7;
    pub const HORRIFIED: u8 = 8;
    pub const WHIRLWIND: u8 = 10;
    pub const CRUSH: u8 = 15;
    pub const DROID_CONFUSED: u8 = 16;
    pub const MIND_TRICK: u8 = 18;
    pub const DROID_SCRAMBLE: u8 = 19;

    const DAZED: u8 = 18;
    pub const KNOCKDOWN: u8 = 28;
    const DROID_CONFUSION: u8 = 33;
    const MANDALORIAN_COURAGE: u16 = 200;

    #[inline]
    pub fn holds(state: u8) -> bool {
        matches!(state, 3..=8 | 10 | 14 | 15 | 17..=19)
    }

    #[inline]
    pub fn ends_round(state: u8) -> bool {
        matches!(state, 1 | 3..=10 | 14..=19)
    }

    pub fn visual(state: u8) -> Option<u16> {
        match state {
            DROID_STUN => Some(1007),
            STUNNED | MIND_TRICK | DROID_SCRAMBLE => Some(2002),
            _ => None,
        }
    }

    pub fn effect_type(state: u8) -> i32 {
        match state {
            CONFUSED => 24,
            FRIGHTENED => 25,
            DROID_STUN => 35,
            STUNNED => 29,
            PARALYZED => 27,
            SLEEP => 30,
            DROID_CONFUSED => 79,
            MIND_TRICK => 80,
            DROID_SCRAMBLE => 81,
            _ => 0,
        }
    }

    pub fn link_immunities(state: u8) -> &'static [u8] {
        use immunity::{FEAR, MIND_SPELLS, PARALYSIS, STUN};
        const ENTANGLE: u8 = 10;
        match state {
            CONFUSED | FRIGHTENED | STUNNED | SLEEP | MIND_TRICK => &[MIND_SPELLS, STUN, DAZED],
            DROID_STUN | DROID_SCRAMBLE => &[STUN, DAZED],
            PARALYZED => &[PARALYSIS, ENTANGLE],
            HORRIFIED => &[MIND_SPELLS, FEAR],
            _ => &[],
        }
    }

    pub fn refused(
        state: u8,
        cutscene: bool,
        immune: impl Fn(u8) -> bool,
        has: impl Fn(u16) -> bool,
    ) -> bool {
        if state == SLEEP && immune(immunity::SLEEP) {
            return true;
        }
        if cutscene {
            return false;
        }
        link_immunities(state).iter().any(|kind| immune(*kind))
            || match state {
                PARALYZED => immune(immunity::PARALYSIS) || has(feats::FORCE_IMMUNITY_PARALYSIS),
                MIND_TRICK => immune(immunity::MIND_SPELLS),
                STUNNED => {
                    immune(immunity::STUN)
                        || has(feats::FORCE_IMMUNITY_STUN)
                        || has(feats::FORCE_IMMUNITY_PARALYSIS)
                }
                CONFUSED => immune(16),
                FRIGHTENED => immune(immunity::FEAR) || has(MANDALORIAN_COURAGE),
                DROID_CONFUSED => immune(DROID_CONFUSION),
                HORRIFIED => has(feats::FORCE_IMMUNITY_FEAR) || has(MANDALORIAN_COURAGE),
                14 => immune(KNOCKDOWN),
                _ => false,
            }
    }

    #[inline]
    pub fn fragile(state: u8) -> bool {
        matches!(state, MIND_TRICK | DROID_SCRAMBLE)
    }

    pub const FRAGILE_REACH_SQUARED: f32 = rules::force_effects::states::FRAGILE_REACH_SQUARED;
}

/// The power and level of `spell` where it is one of the toggled powers
/// (speed, protect, absorb).
#[inline]
pub fn toggled(spell: u16) -> Option<(Power, u8)> {
    force::of_row(spell)
        .filter(|(power, _)| matches!(power, Power::Speed | Power::Protect | Power::Absorb))
}

/// Whether the movement effects of `spell` are Force Speed's: a speed power
/// cast by itself, or the Speed that KOTOR 2's Force Enlightenment casts
/// with its own row.
fn moves_as_speed(spell: u16) -> bool {
    spell == super::spells::FORCE_POWER_FORCE_ENLIGHTENMENT
        || toggled(spell).is_some_and(|(of, _)| of == Power::Speed)
}

fn fury_video(spell: u16) -> Option<u16> {
    match spell {
        164 | 271 => Some(7),
        165 | 272 => Some(8),
        166 | 273 => Some(9),
        _ => None,
    }
}

const FORCE_SIGHT_VIDEO: u16 = 4;

/// How many lasting effects a character holds at once.
pub const LASTING_SLOTS: usize = 24;

/// The KOTOR effects on a character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Effects {
    pub valor: (u8, u64),
    pub resist: (u8, u64),
    pub slowed: (u8, u64),
    pub sapped: (u8, u64),
    pub lasting: [Option<Lasting>; LASTING_SLOTS],
    pub worn_immune: u64,
    pub worn_traits: u8,
    pub regenerated_at: u64,
    pub fury: Option<u8>,
    pub added: (i16, i16),
}

/// What `Effects::settle` found changed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settled {
    pub ended: Option<u8>,
    pub took: Option<Lasting>,
    pub restored: Vec<(u8, u16)>,
}

impl Effects {
    #[inline]
    pub fn valor(&self, now: u64) -> u8 {
        if self.valor.1 > now { self.valor.0 } else { 0 }
    }

    #[inline]
    pub fn resisting(&self, now: u64) -> u8 {
        if self.resist.1 > now {
            self.resist.0
        } else {
            0
        }
    }

    #[inline]
    pub fn slow(&self, now: u64) -> u8 {
        if self.slowed.1 > now {
            self.slowed.0
        } else {
            0
        }
    }

    #[inline]
    pub fn running(&self, now: u64) -> impl Iterator<Item = &Lasting> {
        self.lasting.iter().flatten().filter(move |l| l.until > now)
    }

    pub fn visuals(&self, now: u64) -> impl Iterator<Item = (u16, u64, u32)> + '_ {
        let light = (self.worn_traits & gear::traits::LIGHT != 0).then_some((
            gear::LIGHT_VISUAL,
            u64::MAX,
            0,
        ));
        self.running(now)
            .filter(|l| l.modifies == Modifies::Visual)
            .map(|l| (l.amount as u16, l.until, l.by))
            .chain(light)
    }

    pub fn icons(&self, now: u64) -> impl Iterator<Item = u16> + '_ {
        self.running(now)
            .filter(|l| l.modifies == Modifies::Icon)
            .map(|l| l.amount as u16)
    }

    pub fn top_state(&self, now: u64) -> Option<&Lasting> {
        self.running(now)
            .filter(|l| l.modifies == Modifies::State)
            .fold(None, |top: Option<&Lasting>, l| match top {
                Some(top) if top.of >= l.of => Some(top),
                _ => Some(l),
            })
    }

    #[inline]
    pub fn has(&self, modifies: Modifies, now: u64) -> bool {
        self.running(now).any(|l| l.modifies == modifies)
    }

    #[inline]
    pub fn blind(&self, now: u64) -> bool {
        self.has(Modifies::Blind, now)
    }

    pub fn invisible(&self, now: u64) -> (bool, bool) {
        let kinds = (self.running(now))
            .filter(|l| l.modifies == Modifies::Invisibility)
            .map(|l| l.amount);
        kinds.fold((false, false), |(_, normal), kind| {
            (true, normal || kind == INVISIBLE_NORMAL)
        })
    }

    #[inline]
    pub fn sees_invisible(&self, now: u64) -> bool {
        self.worn_traits & gear::traits::TRUE_SEEING != 0 || self.has(Modifies::TrueSeeing, now)
    }

    pub fn reduction(&self, now: u64) -> Option<usize> {
        let mut best: Option<(usize, i16)> = None;
        for (at, l) in self.lasting.iter().enumerate() {
            if let Some(l) = l.filter(|l| l.until > now && l.modifies == Modifies::DamageReduction)
                && best.is_none_or(|(_, amount)| l.amount > amount)
            {
                best = Some((at, l.amount));
            }
        }
        best.map(|(at, _)| at)
    }

    pub fn shields(&self, now: u64) -> impl Iterator<Item = &Lasting> {
        self.running(now)
            .filter(|l| l.modifies == Modifies::DamageShield)
    }

    pub fn healing_doubled(&self, now: u64) -> u32 {
        self.running(now)
            .filter(|l| l.modifies == Modifies::VpRegen)
            .count() as u32
    }

    pub fn video_row(&self, now: u64) -> Option<u16> {
        if self.has(Modifies::ForceSight, now) {
            return Some(FORCE_SIGHT_VIDEO);
        }
        self.running(now)
            .filter(|l| l.modifies == Modifies::Fury)
            .max_by_key(|l| l.at)
            .and_then(|l| fury_video(l.spell))
    }

    #[inline]
    pub fn immune_effect(&self, immunity_type: u8, now: u64) -> bool {
        self.immune_to(immunity_type, now)
            || self
                .running(now)
                .any(|l| l.modifies == Modifies::Immunity && l.of == 0)
    }

    pub fn disguise(&self, now: u64) -> Option<u16> {
        self.running(now)
            .filter(|l| l.modifies == Modifies::Disguise)
            .last()
            .map(|l| l.amount as u16)
    }

    #[inline]
    pub fn assured_deflection(&self, now: u64) -> Option<i16> {
        self.running(now)
            .filter(|l| l.modifies == Modifies::AssuredDeflection)
            .map(|l| l.amount)
            .max()
    }

    pub fn counted(&self, now: u64) -> impl Iterator<Item = &Lasting> {
        let running = move || {
            (self.lasting.iter().enumerate())
                .filter_map(move |(at, l)| Some((at, l.as_ref().filter(|l| l.until > now)?)))
        };
        let beaten = move |at: usize, l: &Lasting| {
            l.spell != u16::MAX
                && running().any(|(other, m)| {
                    other != at
                        && (m.spell, m.modifies, m.of) == (l.spell, l.modifies, l.of)
                        && m.amount.signum() == l.amount.signum()
                        && (m.amount.unsigned_abs(), at) > (l.amount.unsigned_abs(), other)
                })
        };
        running()
            .filter(move |&(at, l)| !beaten(at, l))
            .map(|(_, l)| l)
    }

    #[inline]
    pub fn sum(&self, modifies: Modifies, now: u64) -> i32 {
        self.counted(now)
            .filter(|l| l.modifies == modifies)
            .map(|l| i32::from(l.amount))
            .sum()
    }

    #[inline]
    pub fn immune_to(&self, immunity_type: u8, now: u64) -> bool {
        (immunity_type < 64 && self.worn_immune & 1 << immunity_type != 0)
            || self
                .running(now)
                .any(|l| l.modifies == Modifies::Immunity && l.of == immunity_type)
    }

    pub fn add(&mut self, effect: Lasting, now: u64) {
        let unsettled = |l: &Lasting| l.until <= now && l.modifies == Modifies::Faction;
        let slot = self
            .lasting
            .iter()
            .position(|l| l.is_none_or(|l| l.until <= now && !unsettled(&l)))
            .or_else(|| {
                (0..LASTING_SLOTS)
                    .filter(|&at| !self.lasting[at].is_some_and(|l| unsettled(&l)))
                    .min_by_key(|&at| self.lasting[at].map_or(0, |l| l.until))
            })
            .unwrap_or(0);
        self.lasting[slot] = Some(effect);
    }

    /// Takes off the copies that a script piled up in a save from before
    /// effects kept their subtype.
    ///
    /// Mods mark the effect that they renew every second with a concealment
    /// linked to it, and make it extraordinary to find it again and remove
    /// it. Without the subtype they never found it, so each second added
    /// another copy. Of the permanent effects from outside a spell with a
    /// concealment, only each creator's newest is what its script meant to
    /// leave. That one becomes extraordinary, so the script finds it.
    pub fn drop_piled_copies(&mut self) {
        let marks: Vec<(u32, (u64, u32))> = self
            .lasting
            .iter()
            .flatten()
            .filter(|l| {
                l.modifies == Modifies::Concealment && l.until == u64::MAX && l.spell == u16::MAX
            })
            .map(|l| (l.by, (l.at, l.id)))
            .collect();
        for &(by, made) in &marks {
            let newest = marks
                .iter()
                .all(|&(other, later)| other != by || later <= made);
            for slot in &mut self.lasting {
                let Some(lasting) = slot.as_mut().filter(|l| l.id == made.1) else {
                    continue;
                };
                if newest {
                    lasting.subtype = Subtype::Extraordinary;
                } else {
                    *slot = None;
                }
            }
        }
    }

    #[inline]
    pub fn speed_factor(&self, now: u64, own_speed: bool) -> f32 {
        self.speed_factor_with_rules(now, own_speed, &rules::DEFAULTS)
    }

    pub fn speed_factor_with_rules(
        &self,
        now: u64,
        own_speed: bool,
        book: &rules::RuleBook,
    ) -> f32 {
        let percent: i32 = self
            .counted(now)
            .filter(|l| l.modifies == Modifies::Speed)
            .filter(|l| own_speed || !moves_as_speed(l.spell))
            .map(|l| i32::from(l.amount))
            .sum();
        let lasting = &book.force_effects.lasting;
        (100 + percent).clamp(lasting.speed_least, lasting.speed_most) as f32 / 100.0
    }

    pub fn scripted(&self, power: Power, now: u64) -> bool {
        self.running(now)
            .any(|l| toggled(l.spell).is_some_and(|(of, _)| of == power))
    }

    /// Whether a script's movement effect of Force Speed runs at `now`, from
    /// a speed power or from Force Enlightenment.
    pub fn scripted_speed(&self, now: u64) -> bool {
        self.running(now)
            .any(|l| l.modifies == Modifies::Speed && moves_as_speed(l.spell))
    }

    pub fn poison_immune(&self, now: u64) -> bool {
        self.valor(now) >= 2 || self.resisting(now) >= 2 || self.immune_to(immunity::POISON, now)
    }

    #[inline]
    pub fn slowed_down(&self, now: u64) -> bool {
        self.slow(now) >= 2
    }

    pub fn sap(&mut self, now: u64) {
        self.sap_with_rules(now, &rules::DEFAULTS);
    }

    pub fn sap_with_rules(&mut self, now: u64, book: &rules::RuleBook) {
        let level = self.slow(now);
        if level < 2 {
            self.sapped = (0, 0);
            return;
        }
        let at = usize::from(level - 2);
        let slow = &book.force_effects.slow;
        let (most, every) = (slow.sap_most[at], slow.sap_every_ms[at]);
        let (lost, next) = &mut self.sapped;
        while *next <= now && *lost < most {
            *lost += 1;
            *next += u64::from(every);
        }
    }
}

/// Returns the timed toggle slot for `spell` when it matches Speed, Protect,
/// or Absorb.
#[inline]
pub fn toggle_slot(
    force: &mut crate::combat::force::ForceState,
    spell: u16,
) -> Option<(&mut u64, &mut u8, u8)> {
    let (power, level) = toggled(spell)?;
    match power {
        Power::Speed => Some((&mut force.speed_until, &mut force.speed_level, level)),
        Power::Protect => Some((&mut force.protect_until, &mut force.protect_level, level)),
        Power::Absorb => Some((&mut force.absorb_until, &mut force.absorb_level, level)),
        _ => None,
    }
}

/// Clears active poison and drained abilities on `fighter`.
#[inline]
pub fn remove_poison(fighter: &mut Fighter) {
    fighter.pack.poison = None;
    fighter.pack.drained = ([0; 6], 0);
}

/// Removes lasting effect `id` (or all lasting effects when `None`) from
/// `fighter` at `now`.
pub fn remove(fighter: &mut Fighter, id: Option<u32>, now: u64) {
    let link = fighter.pack.poison.and_then(|poison| poison.link);
    if id.is_none_or(|id| id == POISON_ID) {
        remove_poison(fighter);
    }
    if id.is_some() && id == link {
        fighter.pack.poison = None;
    }
    if (fighter.pack.shield).is_some_and(|shield| id.is_none_or(|id| id == shield.id)) {
        fighter.pack.shield = None;
    }
    let id = match id {
        Some(POISON_ID) => match link {
            Some(link) => Some(link),
            None => return,
        },
        id => id,
    };
    let mut removed_hold = false;
    let mut removed_knockdown = false;
    for slot in &mut fighter.effects.lasting {
        let Some(lasting) = slot.filter(|l| id.is_none_or(|id| l.id == id)) else {
            continue;
        };
        if lasting.modifies == Modifies::Hold {
            removed_hold = true;
        }
        if lasting.modifies == Modifies::Knockdown {
            removed_knockdown = true;
        }
        match slot.as_mut() {
            Some(faction) if faction.modifies == Modifies::Faction => {
                faction.until = faction.until.min(now);
            }
            _ => *slot = None,
        }
        if let Some((until, running_level, level)) = toggle_slot(&mut fighter.force, lasting.spell)
            && (id.is_none() || *running_level == level)
        {
            *until = (*until).min(now);
        }
    }
    if removed_hold && !fighter.effects.has(Modifies::Hold, now) {
        fighter.force.stunned_until = fighter.force.stunned_until.min(now);
    }
    if removed_knockdown && !fighter.effects.has(Modifies::Knockdown, now) {
        fighter.saber.stand_up();
    }
}

/// Active level of a timed Force power at `now`, or 0 when expired.
#[inline]
pub fn running(until: u64, level: u8, now: u64) -> usize {
    if until > now {
        usize::from(level.clamp(1, 3))
    } else {
        0
    }
}

/// `sheet` with every effect, item, and worn bonus active on `fighter` at
/// `now` applied and clamped to `gear::Caps`.
#[inline]
pub fn sheet_now(sheet: Sheet, fighter: &Fighter, now: u64) -> Sheet {
    sheet_now_with_rules(sheet, fighter, now, &rules::DEFAULTS)
}

/// [`sheet_now`] reading a live [`rules::RuleBook`].
#[inline]
pub fn sheet_now_with_rules(
    mut sheet: Sheet,
    fighter: &Fighter,
    now: u64,
    book: &rules::RuleBook,
) -> Sheet {
    let worn = Worn::of(&sheet);
    items::apply_affected(&mut sheet, &fighter.pack, now);
    wear(&mut sheet);
    let force = &fighter.force;
    let effects = &fighter.effects;
    let mut defence = 0i8;
    let mut saves = 0i8;
    if let protect @ 1.. = running(force.protect_until, force.protect_level, now)
        && !effects.scripted(Power::Protect, now)
    {
        let bonus = book.force_effects.protect.bonus[protect - 1];
        defence += bonus;
        saves += bonus;
    }
    if let speed @ 1.. = running(force.speed_until, force.speed_level, now)
        && !effects.scripted(Power::Speed, now)
    {
        defence += book.force_effects.speed.defence[speed - 1];
    }
    let valor = effects.valor(now);
    if valor > 0 {
        let bonus = book.force_effects.valor.bonus[usize::from(valor.min(3)) - 1];
        saves += bonus as i8;
        for ability in [Ability::Strength, Ability::Dexterity, Ability::Constitution] {
            let score = &mut sheet.abilities[ability as usize];
            *score = score.saturating_add(bonus);
        }
    }
    let sapped = effects.sapped.0;
    for ability in [Ability::Strength, Ability::Dexterity, Ability::Constitution] {
        let score = &mut sheet.abilities[ability as usize];
        *score = score.saturating_sub(sapped).max(1);
    }
    if effects.slow(now) == 1 {
        let penalty = book.force_effects.slow.penalty;
        defence -= penalty;
        sheet.saves[1] = sheet.saves[1].saturating_sub(penalty);
        sheet.attack = sheet.attack.saturating_sub(penalty);
    }
    if effects.resisting(now) > 0 {
        let resist = book.force_effects.energy_resistance.resistance;
        for row in RESIST_TYPES.map(usize::from) {
            sheet.guards.resist[row] = sheet.guards.resist[row].max(resist);
        }
    }
    let small = |amount: i16| amount.clamp(-128, 127) as i8;
    let mut assured_hit = 0i32;
    for l in effects.counted(now) {
        let of = usize::from(l.of);
        match l.modifies {
            Modifies::Ability => {
                if let Some(score) = sheet.abilities.get_mut(of) {
                    *score = i16::from(*score).saturating_add(l.amount).clamp(1, 255) as u8;
                }
            }
            Modifies::Defence => defence = defence.saturating_add(small(l.amount)),
            Modifies::Save if l.of == ALL_SAVES => saves = saves.saturating_add(small(l.amount)),
            Modifies::Save => {
                if let Some(save) = sheet.saves.get_mut(of) {
                    *save = save.saturating_add(small(l.amount));
                }
            }
            Modifies::Attack => sheet.attack = sheet.attack.saturating_add(small(l.amount)),
            Modifies::Damage => {
                for weapon in sheet.weapons.iter_mut().flatten() {
                    weapon.damage_bonus = weapon.damage_bonus.saturating_add(small(l.amount));
                }
            }
            Modifies::Resistance => {
                if let Some(resist) = sheet.guards.resist.get_mut(of) {
                    *resist = (*resist).max(l.amount.clamp(0, 255) as u8);
                }
            }
            Modifies::DamageImmunity => {
                if let Some(immunity) = sheet.guards.immunity.get_mut(of) {
                    *immunity = immunity.saturating_add(small(l.amount));
                }
            }
            Modifies::Skill => {
                if let Some(rank) = sheet.skills.get_mut(of) {
                    *rank = i16::from(*rank).saturating_add(l.amount).clamp(0, 255) as u8;
                }
            }
            Modifies::Disguise => sheet.gear.disguise = Some(l.amount as u16),
            Modifies::AssuredHit => assured_hit += i32::from(l.amount),
            Modifies::Immunity
            | Modifies::Speed
            | Modifies::Attacks
            | Modifies::ForceResistance
            | Modifies::ForcePoints
            | Modifies::Visual
            | Modifies::Vitality
            | Modifies::Poison
            | Modifies::State
            | Modifies::Blind
            | Modifies::TrueSeeing
            | Modifies::Fury
            | Modifies::ForceSight
            | Modifies::ForceBody
            | Modifies::BodyFuel
            | Modifies::PsychicStatic
            | Modifies::Faction
            | Modifies::VpRegen
            | Modifies::FpRegen
            | Modifies::Regenerate
            | Modifies::Icon
            | Modifies::Haste
            | Modifies::Concealment
            | Modifies::SpellImmunity
            | Modifies::Invisibility
            | Modifies::DamageReduction
            | Modifies::DamageShield
            | Modifies::BlasterDeflection
            | Modifies::AssuredDeflection
            | Modifies::Hold
            | Modifies::Knockdown => {}
        }
    }
    sheet.defence = sheet.defence.saturating_add(defence);
    for save in &mut sheet.saves {
        *save = save.saturating_add(saves);
    }
    if assured_hit > 0 {
        sheet.flags |= flags::ASSURED_HIT;
    }
    let mastery_abs = sheet.mastery_abilities_with_rules(book);
    for (score, add) in sheet.abilities.iter_mut().zip(mastery_abs) {
        *score = score.saturating_add(add);
    }
    if sheet.mastery_poison_immune_with_rules(book) {
        sheet.gear.immune |= 1 << immunity::POISON;
    }
    capped(&worn, &mut sheet);
    if let Some(kills) = effects.fury.filter(|_| effects.has(Modifies::Fury, now)) {
        for weapon in sheet.weapons.iter_mut().flatten() {
            weapon.damage_bonus = weapon.damage_bonus.saturating_add(kills as i8);
        }
    }
    sheet
}

fn wear(sheet: &mut Sheet) {
    let gear = &mut sheet.gear;
    let moved = |value: u8, by: i8| (i16::from(value) + i16::from(by)).clamp(0, 255) as u8;
    for (score, by) in sheet.abilities.iter_mut().zip(gear.abilities) {
        *score = moved(*score, by).max(1);
    }
    for (rank, by) in sheet.skills.iter_mut().zip(gear.skills) {
        *rank = moved(*rank, by);
    }
    for (save, by) in sheet.saves.iter_mut().zip(gear.saves) {
        *save = save.saturating_add(by);
    }
    sheet.defence = sheet.defence.saturating_add(gear.defence);
    for (word, more) in sheet.feats.0.iter_mut().zip(gear.feats.0) {
        *word |= more;
    }
    if let Some(cap) = sheet.dex_cap.as_mut() {
        *cap = cap.saturating_add(gear.dex_cap);
    }
    (gear.abilities, gear.skills, gear.saves) = Default::default();
    (gear.defence, gear.dex_cap) = (0, 0);
}

/// What a sheet has of worn things, which the most that effects can add is
/// counted from.
struct Worn {
    abilities: [u8; 6],
    skills: [u8; 8],
    saves: [i8; 3],
    level: u8,
    max_hp: u16,
    constitution: i32,
    caps: gear::Caps,
}

impl Worn {
    fn of(sheet: &Sheet) -> Worn {
        Worn {
            abilities: sheet.abilities,
            skills: sheet.skills,
            saves: sheet.saves,
            level: sheet.level,
            max_hp: sheet.max_hp,
            constitution: sheet.modifier(Ability::Constitution),
            caps: gear::Caps::of(sheet),
        }
    }
}

fn capped(worn: &Worn, now: &mut Sheet) {
    let caps = worn.caps;
    let hold = |cap, was: i32, is: i32| was + gear::Caps::hold(cap, is - was);
    for (is, was) in now.abilities.iter_mut().zip(worn.abilities) {
        *is = hold(caps.ability, i32::from(was), i32::from(*is)).clamp(1, 255) as u8;
    }
    for (is, was) in now.skills.iter_mut().zip(worn.skills) {
        *is = hold(caps.skill, i32::from(was), i32::from(*is)).clamp(0, 255) as u8;
    }
    for (is, was) in now.saves.iter_mut().zip(worn.saves) {
        *is = hold(caps.save, i32::from(was), i32::from(*is)).clamp(-128, 127) as i8;
    }
    now.max_hp = max_hp_after(worn.max_hp, worn.level, worn.constitution, now);
    now.attack = gear::Caps::hold(caps.attack, i32::from(now.attack)).clamp(-128, 127) as i8;
    for weapon in now.weapons.iter_mut().flatten() {
        let bonus = gear::Caps::hold(caps.damage, i32::from(weapon.damage_bonus));
        weapon.damage_bonus = bonus.clamp(-128, 127) as i8;
    }
}

/// Adjusts `now.max_hp` from `was.max_hp` by the change in Constitution
/// modifier times character level, keeping at least 1 HP.
#[inline]
pub fn constitution_moved(was: &Sheet, now: &mut Sheet) {
    let modifier = was.modifier(Ability::Constitution);
    now.max_hp = max_hp_after(was.max_hp, was.level, modifier, now);
}

/// The hit points of `now`, which had `max_hp` at `level` with the Constitution
/// modifier `was`.
#[inline]
fn max_hp_after(max_hp: u16, level: u8, was: i32, now: &Sheet) -> u16 {
    let gained = (now.modifier(Ability::Constitution) - was) * i32::from(level.max(1));
    (i32::from(max_hp) + gained).clamp(1, i32::from(u16::MAX)) as u16
}
