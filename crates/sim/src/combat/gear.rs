//! What worn items give a character beyond its weapons and guards
//! (`Gear`, KOTOR's item properties applied on equip as effects the item
//! creates, `inventory::properties`), and the pieces a weapon's
//! properties add to its hits: a bonus against one kind of foe
//! (`Versus`), extra dice (`Roll`), an effect on a hit (`OnHit`).
//!
//! Sums follow the executables (journal 2026-10-05-item-properties): an
//! item gives the best of its bonuses of a kind and all its penalties;
//! items add to each other; the totals with the scripts' effects are
//! capped (`Caps`) when the sheet is read (`effects::sheet_now`).

use crate::combat::sheet::{Feats, Sheet, row_words};
use crate::wire::{DecodeError, Reader, Writer};

/// The side of the Force an item's alignment group names
/// (`iprp_aligngrp.2da`), as the item rules count a good-evil value: dark,
/// light, neutral between (`rules::items::alignment`).
pub mod sides {
    pub const ALL: u8 = 0;
    pub const NEUTRAL: u8 = 1;
    pub const LIGHT: u8 = 2;
    pub const DARK: u8 = 3;

    /// The group `good_evil` (0 dark to 100 light) is in.
    pub fn of(good_evil: u8) -> u8 {
        of_with_rules(good_evil, &rules::DEFAULTS)
    }

    /// [`of`] reading a live [`rules::RuleBook`].
    pub fn of_with_rules(good_evil: u8, book: &rules::RuleBook) -> u8 {
        let alignment = &book.items.alignment;
        if good_evil <= alignment.dark_most {
            DARK
        } else if good_evil >= alignment.light_least {
            LIGHT
        } else {
            NEUTRAL
        }
    }
}

/// Whom a bonus counts against: a race (`racialtypes.2da` row), a side
/// of the Force (`sides`; `sides::ALL` everyone), or (a defence's) attacks
/// of a damage type (a `DAMAGE_TYPES` row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Against {
    Race(u8),
    Side(u8),
    Type(u8),
}

impl Against {
    /// Whether `foe`, attacking with damage types `damage_types` (a
    /// weapon's `damageflags`), is of it.
    pub fn matches(self, foe: &Sheet, damage_types: u16) -> bool {
        self.matches_with_rules(foe, damage_types, &rules::DEFAULTS)
    }

    /// [`Against::matches`] reading a live [`rules::RuleBook`].
    pub fn matches_with_rules(
        self,
        foe: &Sheet,
        damage_types: u16,
        book: &rules::RuleBook,
    ) -> bool {
        match self {
            Against::Race(race) => foe.race == race,
            Against::Side(sides::ALL) => true,
            Against::Side(side) => sides::of_with_rules(foe.good_evil, book) == side,
            Against::Type(row) => row < 16 && damage_types & 1 << row != 0,
        }
    }

    pub(crate) fn encode(self, out: &mut Writer) {
        match self {
            Against::Race(race) => out.bytes(&[0, race]),
            Against::Side(side) => out.bytes(&[1, side]),
            Against::Type(row) => out.bytes(&[2, row]),
        }
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Against, DecodeError> {
        let at = input.at();
        match input.array()? {
            [0, race] => Ok(Against::Race(race)),
            [1, side] => Ok(Against::Side(side)),
            [2, row] => Ok(Against::Type(row)),
            _ => Err(input.invalid("against", at)),
        }
    }
}

/// Damage dice and a flat bonus: `dice` d `die` + `bonus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Roll {
    pub dice: u8,
    pub die: u8,
    pub bonus: i8,
}

impl Roll {
    pub const NONE: Roll = Roll {
        dice: 0,
        die: 0,
        bonus: 0,
    };

    /// Its average, doubled (whole numbers for comparing).
    pub fn twice_average(self) -> i32 {
        i32::from(self.dice) * (i32::from(self.die) + 1) + 2 * i32::from(self.bonus)
    }

    pub fn is_none(self) -> bool {
        self == Roll::NONE
    }

    pub(crate) fn encode(self, out: &mut Writer) {
        out.bytes(&[self.dice, self.die]);
        out.i8(self.bonus);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Roll, DecodeError> {
        let [dice, die] = input.array()?;
        Ok(Roll {
            dice,
            die,
            bonus: input.i8()?,
        })
    }
}

/// A weapon's bonus against one kind of foe (item properties 6, 7, 12, 13,
/// 39, 40: enhancement, damage and to hit against an alignment group or a
/// race): to hit, and damage of a type (a `DAMAGE_TYPES` row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Versus {
    pub against: Against,
    pub attack: i8,
    pub damage: Roll,
    pub damage_type: u8,
}

impl Versus {
    pub(crate) const BLANK: Versus = Versus {
        against: Against::Race(0),
        attack: 0,
        damage: Roll::NONE,
        damage_type: 0,
    };

    pub(crate) fn encode(&self, out: &mut Writer) {
        self.against.encode(out);
        out.i8(self.attack);
        self.damage.encode(out);
        out.u8(self.damage_type);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Versus, DecodeError> {
        Ok(Versus {
            against: Against::decode(input)?,
            attack: input.i8()?,
            damage: Roll::decode(input)?,
            damage_type: input.u8()?,
        })
    }
}

/// What a hit may do besides its damage (item property 32, `OnHit`): its
/// kind (`iprp_onhit.2da` row), the chance in percent and how long it
/// lasts in seconds (`iprp_onhitdur.2da`'s rounds: 6 s each in K1, 3 s in
/// TSL), the save's DC (`iprp_onhitdc.2da`), and the kind's parameter (an
/// ability, a poison, a race or an alignment group).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnHit {
    pub kind: u8,
    pub chance: u8,
    pub seconds: u8,
    pub dc: u8,
    pub param: u8,
}

/// `iprp_onhit.2da` rows.
pub mod on_hit {
    pub const SLEEP: u8 = 0;
    pub const STUN: u8 = 1;
    pub const PARALYZE: u8 = 2;
    pub const CONFUSION: u8 = 3;
    pub const FEAR: u8 = 4;
    pub const SLOW: u8 = 5;
    pub const ABILITY_DRAIN: u8 = 6;
    pub const POISON: u8 = 7;
    pub const SLAY_RACE: u8 = 8;
    pub const SLAY_SIDE: u8 = 9;
    pub const DEATH: u8 = 10;
    /// TSL's.
    pub const KNOCKDOWN: u8 = 11;
}

impl OnHit {
    pub(crate) const BLANK: OnHit = OnHit {
        kind: 0,
        chance: 0,
        seconds: 0,
        dc: 0,
        param: 0,
    };

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.bytes(&[self.kind, self.chance, self.seconds, self.dc, self.param]);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<OnHit, DecodeError> {
        let [kind, chance, seconds, dc, param] = input.array()?;
        Ok(OnHit {
            kind,
            chance,
            seconds,
            dc,
            param,
        })
    }
}

/// `IMMUNITY_TYPE_*`s the item rules name (both games' `nwscript.nss`).
pub mod immunity {
    pub const MIND_SPELLS: u8 = 1;
    pub const POISON: u8 = 2;
    pub const FEAR: u8 = 4;
    pub const PARALYSIS: u8 = 6;
    pub const SLOW: u8 = 9;
    pub const STUN: u8 = 12;
    pub const SLEEP: u8 = 13;
    pub const CONFUSED: u8 = 16;
    pub const ABILITY_DECREASE: u8 = 19;
    pub const KNOCKDOWN: u8 = 28;
    pub const SNEAK_ATTACK: u8 = 30;
    pub const CRITICAL_HIT: u8 = 31;
    pub const DEATH: u8 = 32;
}

/// `Gear::traits` bits.
pub mod traits {
    /// Light (29): the wearer carries `visualeffects.2da` row 5000.
    pub const LIGHT: u8 = 1;
    /// True Seeing (47): sees the stealthed.
    pub const TRUE_SEEING: u8 = 2;
    /// TSL's Dampen Sound (63): the wearer is never heard.
    pub const SILENT: u8 = 4;
    /// TSL's Sniper Bonus (66): +4 to hit with Sniper Shot.
    pub const SNIPER: u8 = 8;
    /// TSL's Rapid Shot Bonus (67): Rapid Shot's penalties a point less.
    pub const RAPID_SHOT: u8 = 16;
    /// Special Walk (52): its walk, and no running.
    pub const WALK_ONLY: u8 = 32;
    /// TSL's wrist launcher worn (`inventory::ItemFacts::launcher`): grenades
    /// fired, not thrown, and rockets and darts usable (`combat::grenades`).
    pub const WRIST_LAUNCHER: u8 = 64;
}

/// The light an item property gives (`visualeffects.2da`: VFX_ARD_LIGHT_
/// YELLOW_10, whatever the property's colour and brightness).
pub const LIGHT_VISUAL: u16 = 5000;

/// What worn items give a character beyond its weapons and guards, by
/// `Ability`, skill row and save (Fortitude, Reflex, Will); defence (all
/// an item's is dodge defence, which adds up) and defence against kinds of
/// foe (`VERSUS` at most); Force resistance; hit points and Force points regained every
/// `REGENERATE_EVERY_MS`; the `IMMUNITY_TYPE_*`s as bits; bonus feats; what
/// it adds to the armour's DEX cap; the appearance it disguises the wearer
/// as; its walk (`iprp_walk.2da`); `traits`; and damage reduction: points
/// off each physical hit (`soak`) from a weapon of less enhancement than
/// `soak_bypass`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Gear {
    pub abilities: [i8; 6],
    pub skills: [i8; 8],
    pub saves: [i8; 3],
    pub defence: i8,
    pub defence_vs: [Option<(Against, i8)>; VERSUS],
    pub force_resist: u8,
    pub regenerate: u8,
    pub regenerate_fp: u8,
    pub immune: u64,
    pub feats: Feats,
    pub dex_cap: u8,
    pub disguise: Option<u16>,
    pub walk: u8,
    pub traits: u8,
    pub soak: u8,
    pub soak_bypass: u8,
    /// The kinds of item worn that bar or allow Force powers, as bits
    /// (`ItemFacts::force_item`): each armour class from 4 to 9 its own
    /// bit, and a lightsaber `force::items::LIGHTSABER`. A power's
    /// `spells.2da` masks are checked against it (`force::items::barred`).
    pub force_items: u8,
}

/// How many kinds of foe worn items' defence counts against at once.
pub const VERSUS: usize = 3;

/// How often item regeneration gives its points (ms).
pub const REGENERATE_EVERY_MS: u64 = rules::items::properties::REGENERATE_MS;

fn add(a: i8, b: i8) -> i8 {
    a.saturating_add(b)
}

impl Gear {
    /// `self` and `more` worn together: numbers add (Force resistance and
    /// the soak the best), immunities, feats, traits and defences against a
    /// foe join; the first disguise and walk stand.
    pub fn with(mut self, more: &Gear) -> Gear {
        for (a, b) in self.abilities.iter_mut().zip(more.abilities) {
            *a = add(*a, b);
        }
        for (a, b) in self.skills.iter_mut().zip(more.skills) {
            *a = add(*a, b);
        }
        for (a, b) in self.saves.iter_mut().zip(more.saves) {
            *a = add(*a, b);
        }
        self.defence = add(self.defence, more.defence);
        for versus in more.defence_vs.iter().flatten() {
            self.add_defence_vs(*versus);
        }
        self.force_resist = self.force_resist.max(more.force_resist);
        self.regenerate = self.regenerate.saturating_add(more.regenerate);
        self.regenerate_fp = self.regenerate_fp.saturating_add(more.regenerate_fp);
        self.immune |= more.immune;
        for (a, b) in self.feats.0.iter_mut().zip(more.feats.0) {
            *a |= b;
        }
        self.dex_cap = self.dex_cap.saturating_add(more.dex_cap);
        self.disguise = self.disguise.or(more.disguise);
        if self.walk == 0 {
            self.walk = more.walk;
        }
        self.traits |= more.traits;
        self.force_items |= more.force_items;
        if more.soak > self.soak {
            (self.soak, self.soak_bypass) = (more.soak, more.soak_bypass);
        }
        self
    }

    /// Whether it makes its wearer immune to `IMMUNITY_TYPE_*` `immunity`.
    pub fn immune_to(&self, immunity: u8) -> bool {
        immunity < 64 && self.immune & 1 << immunity != 0
    }

    pub fn has(&self, trait_bit: u8) -> bool {
        self.traits & trait_bit != 0
    }

    /// A defence against a kind of foe, in the first free place (one past
    /// `VERSUS` is dropped).
    pub fn add_defence_vs(&mut self, versus: (Against, i8)) {
        if let Some(free) = self.defence_vs.iter_mut().find(|slot| slot.is_none()) {
            *free = Some(versus);
        }
    }

    /// The defence it adds against `attacker` dealing `damage_types`: those
    /// against a foe or an attack of its kind (its dodge defence is in the
    /// sheet's, `effects::sheet_now`).
    pub fn defence_against(&self, attacker: &Sheet, damage_types: u16) -> i32 {
        self.defence_against_with_rules(attacker, damage_types, &rules::DEFAULTS)
    }

    /// [`Gear::defence_against`] reading a live [`rules::RuleBook`].
    pub fn defence_against_with_rules(
        &self,
        attacker: &Sheet,
        damage_types: u16,
        book: &rules::RuleBook,
    ) -> i32 {
        self.defence_vs
            .iter()
            .flatten()
            .filter(|(against, _)| against.matches_with_rules(attacker, damage_types, book))
            .map(|(_, by)| i32::from(*by))
            .sum()
    }

    /// Its bytes as the build of snapshot format `versions` wrote them
    /// (`Sheet::encode_as`).
    pub(crate) fn encode_as(&self, out: &mut Writer, versions: crate::wire::Versions) {
        for value in self.abilities.iter().chain(&self.skills).chain(&self.saves) {
            out.i8(*value);
        }
        out.i8(self.defence);
        for versus in &self.defence_vs {
            let (against, by) = versus.unwrap_or((Against::Race(0), 0));
            out.u8(u8::from(versus.is_some()));
            against.encode(out);
            out.i8(by);
        }
        out.bytes(&[self.force_resist, self.regenerate, self.regenerate_fp]);
        out.u64(self.immune);
        let (feat_words, _) =
            row_words(versions.snapshot >= crate::since::snapshot::FEAT_POWER_ROWS.1);
        self.feats.encode_words(out, feat_words);
        out.u8(self.dex_cap);
        out.u16(self.disguise.unwrap_or(u16::MAX));
        out.bytes(&[self.walk, self.traits, self.soak, self.soak_bypass]);
        if versions.snapshot >= crate::since::snapshot::FIX_UI_RULES.1 {
            out.u8(self.force_items);
        }
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Gear, DecodeError> {
        let mut gear = Gear::default();
        for value in gear
            .abilities
            .iter_mut()
            .chain(&mut gear.skills)
            .chain(&mut gear.saves)
        {
            *value = input.i8()?;
        }
        gear.defence = input.i8()?;
        for versus in &mut gear.defence_vs {
            let at = input.at();
            let flag = input.u8()?;
            let against = Against::decode(input)?;
            let by = input.i8()?;
            *versus = match flag {
                0 if (against, by) == (Against::Race(0), 0) => None,
                1 => Some((against, by)),
                _ => return Err(input.invalid("defence against", at)),
            };
        }
        [gear.force_resist, gear.regenerate, gear.regenerate_fp] = input.array()?;
        gear.immune = input.u64()?;
        let (feat_words, _) = row_words(input.since(crate::since::snapshot::FEAT_POWER_ROWS));
        gear.feats = Feats::decode_words(input, feat_words)?;
        gear.dex_cap = input.u8()?;
        gear.disguise = Some(input.u16()?).filter(|row| *row != u16::MAX);
        [gear.walk, gear.traits, gear.soak, gear.soak_bypass] = input.array()?;
        if input.since(crate::since::snapshot::FIX_UI_RULES) {
            gear.force_items = input.u8()?;
        }
        Ok(gear)
    }
}

/// The most effects (an item's and the scripts') may raise or lower a
/// score, a skill, a save, to hit and damage: K1's, so many times over in
/// TSL (`flags::TSL`; `rules::items::caps`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    pub ability: (i32, i32),
    pub skill: (i32, i32),
    pub save: (i32, i32),
    pub attack: (i32, i32),
    pub damage: (i32, i32),
}

impl Caps {
    /// A sheet's caps, as bonus and penalty.
    pub fn of(sheet: &Sheet) -> Caps {
        Self::of_with_rules(sheet, &rules::DEFAULTS)
    }

    /// [`Caps::of`] reading a live [`rules::RuleBook`].
    pub fn of_with_rules(sheet: &Sheet, book: &rules::RuleBook) -> Caps {
        let caps = &book.items.caps;
        let times = if sheet.flags & crate::combat::sheet::flags::TSL != 0 {
            caps.tsl_times
        } else {
            1
        };
        let cap = |[bonus, penalty]: [i32; 2]| (bonus * times, penalty * times);
        Caps {
            ability: cap(caps.ability),
            skill: cap(caps.skill),
            save: cap(caps.save),
            attack: cap(caps.attack),
            damage: cap(caps.damage),
        }
    }

    /// `change` held within `cap`.
    pub fn hold((bonus, penalty): (i32, i32), change: i32) -> i32 {
        change.clamp(-penalty, bonus)
    }
}

/// Damage of another type a weapon's properties add to its hits (item
/// property 11 of a type the weapon does not deal), as a `DAMAGE_TYPES`
/// row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extra {
    pub damage_type: u8,
    pub roll: Roll,
}

impl Extra {
    pub(crate) const BLANK: Extra = Extra {
        damage_type: 0,
        roll: Roll::NONE,
    };

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u8(self.damage_type);
        self.roll.encode(out);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Extra, DecodeError> {
        Ok(Extra {
            damage_type: input.u8()?,
            roll: Roll::decode(input)?,
        })
    }
}

/// `Weapon::traits` bits.
pub mod weapon_traits {
    /// TSL's Door Cutting (64): a hit on a door or a placeable takes all
    /// its hit points.
    pub const DOOR_CUTTING: u8 = 1;
    /// TSL's Door Sabering (65): set, and read by nothing in either game.
    pub const DOOR_SABERING: u8 = 2;
    /// Keen (28). The weapon's threat range is already doubled in
    /// `Weapon::crit_threat`. The bit only tells a `[sim]` mod's combat
    /// sheet (`world::sim_v7`) that the weapon is Keen.
    pub const KEEN: u8 = 4;
}

/// What a weapon's on-hit property does to the creature it hits, as the
/// world applies it once the hit has landed (`on_hits`): held (stun,
/// sleep, paralysis; fear's hold ends on damage) or confused or slowed
/// for some ms, an ability drained a point for `DRAIN_MS`, a `poison.2da` row's
/// poison, knocked down (TSL's), or death.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Struck {
    Hold {
        ms: u64,
        fear: bool,
        save: crate::combat::force::HoldSave,
    },
    Confuse(u64),
    Slow(u64),
    Drain(u8),
    Poison(u8),
    Knockdown,
    Death,
}

/// How long an on-hit drain lasts (ms).
pub const DRAIN_MS: u64 = rules::items::properties::DRAIN_MS;

/// What `weapon`'s on-hit properties do on a hit on `target` (its sheet as
/// it is now, its fighter for the immunities its effects and items give),
/// rolled from `rng` (the authority's stream), in the properties' order:
/// a property's chance first (a timed kind's own, sleep to slow; a drain's,
/// a poison's, a knockdown's and death's whole; a slay's the chance a timed
/// kind before it left this hit, else none: QUIRKS.md Q-0158), then its
/// save against its DC (a natural 20 saves, a natural 1 fails), then its
/// effect unless an immunity keeps it off. Sleep, stun, confusion and fear
/// ask Will (mind-affecting), paralysis, a slay and a knockdown Fortitude,
/// slow Will, a drain Reflex (mind-affecting, as the games code it);
/// poison and death no save. A slay against a side does nothing (an empty
/// handler in both games). A hit worth `share` thousandths of a round (a
/// stun baton's swing or a chained punch's, `damage::pace`) has that share
/// of each chance, so a round's hits roll as often as one KOTOR attack's;
/// at a whole round or more the roll is the games' own.
pub fn on_hits(
    weapon: &crate::combat::Weapon,
    target: &Sheet,
    fighter: &crate::combat::Fighter,
    (now, share): (u64, u32),
    rng: &mut crate::rng::SimRng,
) -> Vec<Struck> {
    on_hits_with_rules(weapon, target, fighter, (now, share), rng, &rules::DEFAULTS)
}

/// [`on_hits`] reading a live [`rules::RuleBook`].
pub fn on_hits_with_rules(
    weapon: &crate::combat::Weapon,
    target: &Sheet,
    fighter: &crate::combat::Fighter,
    (now, share): (u64, u32),
    rng: &mut crate::rng::SimRng,
    book: &rules::RuleBook,
) -> Vec<Struck> {
    use crate::combat::sheet::feats;
    const FORT: usize = 0;
    const REFLEX: usize = 1;
    const WILL: usize = 2;
    let immune = |kind: u8| fighter.effects.immune_to(kind, now);
    let feat = |feat: u16| target.feats.has(feat);
    let mind = immune(immunity::MIND_SPELLS);
    // The chance the last timed kind left (a slay's).
    let mut timed = 0u8;
    let mut struck = Vec::new();
    for on_hit in weapon.on_hit.iter().flatten() {
        let ms = u64::from(on_hit.seconds) * 1000;
        // A hold rolls the save that first allowed it each round (C11).
        let hold = |fear: bool, index: usize| Struck::Hold {
            ms,
            fear,
            save: crate::combat::force::HoldSave {
                index: index as u8,
                dc: i32::from(on_hit.dc),
            },
        };
        if on_hit.kind <= on_hit::SLOW {
            timed = on_hit.chance;
        }
        let (chance, save, blocked, effect) = match on_hit.kind {
            on_hit::SLEEP => (
                timed,
                Some(WILL),
                mind || immune(immunity::SLEEP),
                hold(false, WILL),
            ),
            on_hit::STUN => (
                timed,
                Some(WILL),
                mind || immune(immunity::STUN) || feat(feats::FORCE_IMMUNITY_STUN),
                hold(false, WILL),
            ),
            on_hit::PARALYZE => (
                timed,
                Some(FORT),
                immune(immunity::PARALYSIS) || feat(feats::FORCE_IMMUNITY_PARALYSIS),
                hold(false, FORT),
            ),
            on_hit::CONFUSION => (
                timed,
                Some(WILL),
                mind || immune(immunity::CONFUSED),
                Struck::Confuse(ms),
            ),
            on_hit::FEAR => (
                timed,
                Some(WILL),
                mind || immune(immunity::FEAR) || feat(feats::FORCE_IMMUNITY_FEAR),
                hold(true, WILL),
            ),
            on_hit::SLOW => (timed, Some(WILL), immune(immunity::SLOW), Struck::Slow(ms)),
            on_hit::ABILITY_DRAIN => (
                100,
                Some(REFLEX),
                mind || immune(immunity::ABILITY_DECREASE),
                Struck::Drain(on_hit.param),
            ),
            on_hit::POISON => (
                100,
                None,
                immune(immunity::POISON),
                Struck::Poison(on_hit.param),
            ),
            on_hit::SLAY_RACE => (
                timed,
                Some(FORT),
                immune(immunity::DEATH) || target.race != on_hit.param,
                Struck::Death,
            ),
            on_hit::DEATH => (100, None, immune(immunity::DEATH), Struck::Death),
            on_hit::KNOCKDOWN => (
                100,
                Some(FORT),
                immune(immunity::KNOCKDOWN),
                Struck::Knockdown,
            ),
            _ => continue,
        };
        let missed = match share {
            1000.. => rng.below(100) >= u32::from(chance),
            _ => rng.below(100 * 1000) >= u32::from(chance) * share,
        };
        if missed {
            continue;
        }
        let saved = save.is_some_and(|save| {
            let d20 = rng.below(book.interaction.checks.die) as i32 + 1;
            crate::combat::check(d20, target.save(save), i32::from(on_hit.dc))
        });
        if !saved && !blocked {
            struck.push(effect);
        }
    }
    struck
}

/// A hit's share of a KOTOR combat round (`damage::ROUND_MS`), in thousandths
/// (up to 1000 for a full round).
pub fn round_share(cadence_ms: u32, part: u16) -> u32 {
    round_share_with_rules(cadence_ms, part, &rules::DEFAULTS)
}

/// [`round_share`] reading a live [`rules::RuleBook`].
pub fn round_share_with_rules(cadence_ms: u32, part: u16, book: &rules::RuleBook) -> u32 {
    let round_ms = book.combat.timing.round_ms;
    ((u64::from(cadence_ms) * u64::from(part) + round_ms / 2) / round_ms).min(1000) as u32
}

/// Attacker feat on-hit effects rolled on a weapon hit that landed (`Echani
/// Strike` knockdown, `Repulsor/Electrical/Gravitonic Strike` Slow).
pub fn feat_on_hits(
    attacker: &Sheet,
    weapon: &crate::combat::Weapon,
    target: &Sheet,
    fighter: &crate::combat::Fighter,
    (now, share): (u64, u32),
    rng: &mut crate::rng::SimRng,
) -> Vec<Struck> {
    feat_on_hits_with_rules(
        attacker,
        weapon,
        target,
        fighter,
        (now, share),
        rng,
        &rules::DEFAULTS,
    )
}

/// [`feat_on_hits`] reading a live [`rules::RuleBook`].
pub fn feat_on_hits_with_rules(
    attacker: &Sheet,
    weapon: &crate::combat::Weapon,
    target: &Sheet,
    fighter: &crate::combat::Fighter,
    (now, share): (u64, u32),
    rng: &mut crate::rng::SimRng,
    book: &rules::RuleBook,
) -> Vec<Struck> {
    use crate::combat::passive;
    const FORT: usize = 0;
    let level = i32::from(attacker.level);
    let mut struck = Vec::new();
    let entries = [
        (
            passive::echani_strike_knockdown_with_rules(&attacker.feats, weapon, book),
            book.feats.echani_strike.dc_base + level,
            immunity::KNOCKDOWN,
            Struck::Knockdown,
        ),
        (
            passive::repulsor_strike_slow_with_rules(&attacker.feats, weapon, book),
            book.feats.repulsor_strike.dc_base + level,
            immunity::SLOW,
            Struck::Slow(book.feats.repulsor_strike.rounds * book.combat.timing.round_ms),
        ),
    ];
    for (chance, dc, immune, effect) in entries {
        if chance == 0 {
            continue;
        }
        let missed = match share {
            1000.. => rng.below(100) >= u32::from(chance),
            _ => rng.below(100 * 1000) >= u32::from(chance) * share,
        };
        if missed {
            continue;
        }
        let d20 = rng.below(book.interaction.checks.die) as i32 + 1;
        let saved = crate::combat::check(d20, target.save(FORT), dc);
        if !saved && !fighter.effects.immune_to(immune, now) {
            struck.push(effect);
        }
    }
    struck
}

/// Remaining vitality removed by Assassin Protocols on a critical hit that
/// leaves the target alive, in hundredths of an HP.
pub fn assassin_protocol_loss(
    attacker: &Sheet,
    target: &Sheet,
    remaining_hp: i32,
    share: u32,
    rng: &mut crate::rng::SimRng,
) -> i32 {
    assassin_protocol_loss_with_rules(attacker, target, remaining_hp, share, rng, &rules::DEFAULTS)
}

/// [`assassin_protocol_loss`] reading a live [`rules::RuleBook`].
pub fn assassin_protocol_loss_with_rules(
    attacker: &Sheet,
    target: &Sheet,
    remaining_hp: i32,
    share: u32,
    rng: &mut crate::rng::SimRng,
    book: &rules::RuleBook,
) -> i32 {
    use crate::combat::passive;
    use crate::combat::sheet::flags;
    let assassin_protocols = &book.feats.assassin_protocols;
    const FORT: usize = 0;
    if remaining_hp <= 0 || target.flags & flags::PLOT != 0 {
        return 0;
    }
    let Some(divisor) = passive::assassin_protocol_divisor_with_rules(&attacker.feats, book) else {
        return 0;
    };
    let chance = u32::from(assassin_protocols.chance);
    let missed = match share {
        1000.. => rng.below(100) >= chance,
        _ => rng.below(100 * 1000) >= chance * share,
    };
    if missed {
        return 0;
    }
    let dc = assassin_protocols.dc_base + i32::from(attacker.level);
    let d20 = rng.below(book.interaction.checks.die) as i32 + 1;
    if crate::combat::check(d20, target.save(FORT), dc) {
        return 0;
    }
    let loss = remaining_hp / divisor;
    if target.flags & (flags::MIN_ONE_HP | flags::IMMORTAL) != 0 {
        loss.min(remaining_hp.saturating_sub(100).max(0))
    } else {
        loss
    }
}
