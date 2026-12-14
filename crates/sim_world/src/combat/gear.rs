//! Worn item property data types (`Gear`, `Versus`, `Roll`, `OnHit`, `Extra`, `Caps`).

use sim_core::wire::{ByteReader, DecodeError, Writer};

use crate::combat::sheet::{Feats, Sheet};

/// The side of the Force an item's alignment group names (`iprp_aligngrp.2da`).
pub mod sides {
    pub const ALL: u8 = 0;
    pub const NEUTRAL: u8 = 1;
    pub const LIGHT: u8 = 2;
    pub const DARK: u8 = 3;

    #[inline]
    pub fn of(good_evil: u8) -> u8 {
        of_with_rules(good_evil, &rules::DEFAULTS)
    }

    #[inline]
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

/// Whom a bonus counts against: a race, a side of the Force, or a damage type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Against {
    Race(u8),
    Side(u8),
    Type(u8),
}

impl Against {
    #[inline]
    pub fn matches(self, foe: &Sheet, damage_types: u16) -> bool {
        self.matches_with_rules(foe, damage_types, &rules::DEFAULTS)
    }

    #[inline]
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

    pub fn encode(self, out: &mut Writer) {
        match self {
            Against::Race(race) => out.bytes(&[0, race]),
            Against::Side(side) => out.bytes(&[1, side]),
            Against::Type(row) => out.bytes(&[2, row]),
        }
    }

    pub fn decode(input: &mut ByteReader) -> Result<Against, DecodeError> {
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

    #[inline]
    pub fn twice_average(self) -> i32 {
        i32::from(self.dice) * (i32::from(self.die) + 1) + 2 * i32::from(self.bonus)
    }

    #[inline]
    pub fn is_none(self) -> bool {
        self == Roll::NONE
    }

    pub fn encode(self, out: &mut Writer) {
        out.bytes(&[self.dice, self.die]);
        out.i8(self.bonus);
    }

    pub fn decode(input: &mut ByteReader) -> Result<Roll, DecodeError> {
        let [dice, die] = input.array()?;
        Ok(Roll {
            dice,
            die,
            bonus: input.i8()?,
        })
    }
}

/// A weapon's bonus against one kind of foe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Versus {
    pub against: Against,
    pub attack: i8,
    pub damage: Roll,
    pub damage_type: u8,
}

impl Versus {
    pub const BLANK: Versus = Versus {
        against: Against::Race(0),
        attack: 0,
        damage: Roll::NONE,
        damage_type: 0,
    };

    pub fn encode(&self, out: &mut Writer) {
        self.against.encode(out);
        out.i8(self.attack);
        self.damage.encode(out);
        out.u8(self.damage_type);
    }

    pub fn decode(input: &mut ByteReader) -> Result<Versus, DecodeError> {
        Ok(Versus {
            against: Against::decode(input)?,
            attack: input.i8()?,
            damage: Roll::decode(input)?,
            damage_type: input.u8()?,
        })
    }
}

/// What a hit may do besides its damage (item property 32, `OnHit`).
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
    pub const KNOCKDOWN: u8 = 11;
}

impl OnHit {
    pub const BLANK: OnHit = OnHit {
        kind: 0,
        chance: 0,
        seconds: 0,
        dc: 0,
        param: 0,
    };

    pub fn encode(&self, out: &mut Writer) {
        out.bytes(&[self.kind, self.chance, self.seconds, self.dc, self.param]);
    }

    pub fn decode(input: &mut ByteReader) -> Result<OnHit, DecodeError> {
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

/// `IMMUNITY_TYPE_*`s the item rules name.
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
    pub const LIGHT: u8 = 1;
    pub const TRUE_SEEING: u8 = 2;
    pub const SILENT: u8 = 4;
    pub const SNIPER: u8 = 8;
    pub const RAPID_SHOT: u8 = 16;
    pub const WALK_ONLY: u8 = 32;
    pub const WRIST_LAUNCHER: u8 = 64;
}

/// The light an item property gives (`visualeffects.2da` row 5000).
pub const LIGHT_VISUAL: u16 = 5000;

/// What worn items give a character beyond its weapons and guards.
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
    pub force_items: u8,
}

/// How many kinds of foe worn items' defence counts against at once.
pub const VERSUS: usize = 3;

/// How often item regeneration gives its points (ms).
pub const REGENERATE_EVERY_MS: u64 = rules::items::properties::REGENERATE_MS;

#[inline]
fn add(a: i8, b: i8) -> i8 {
    a.saturating_add(b)
}

impl Gear {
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

    #[inline]
    pub fn immune_to(&self, immunity: u8) -> bool {
        immunity < 64 && self.immune & 1 << immunity != 0
    }

    #[inline]
    pub fn has(&self, trait_bit: u8) -> bool {
        self.traits & trait_bit != 0
    }

    pub fn add_defence_vs(&mut self, versus: (Against, i8)) {
        if let Some(free) = self.defence_vs.iter_mut().find(|slot| slot.is_none()) {
            *free = Some(versus);
        }
    }

    pub fn defence_against(&self, attacker: &Sheet, damage_types: u16) -> i32 {
        self.defence_against_with_rules(attacker, damage_types, &rules::DEFAULTS)
    }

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
}

/// The most effects (an item's and the scripts') may raise or lower a score,
/// skill, save, to hit and damage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    pub ability: (i32, i32),
    pub skill: (i32, i32),
    pub save: (i32, i32),
    pub attack: (i32, i32),
    pub damage: (i32, i32),
}

impl Caps {
    #[inline]
    pub fn of(sheet: &Sheet) -> Caps {
        Self::of_with_rules(sheet, &rules::DEFAULTS)
    }

    #[inline]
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

    #[inline]
    pub fn hold((bonus, penalty): (i32, i32), change: i32) -> i32 {
        change.clamp(-penalty, bonus)
    }
}

/// Damage of another type a weapon's properties add to its hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extra {
    pub damage_type: u8,
    pub roll: Roll,
}

impl Extra {
    pub const BLANK: Extra = Extra {
        damage_type: 0,
        roll: Roll::NONE,
    };

    pub fn encode(&self, out: &mut Writer) {
        out.u8(self.damage_type);
        self.roll.encode(out);
    }

    pub fn decode(input: &mut ByteReader) -> Result<Extra, DecodeError> {
        Ok(Extra {
            damage_type: input.u8()?,
            roll: Roll::decode(input)?,
        })
    }
}

/// `Weapon::traits` bits.
pub mod weapon_traits {
    pub const DOOR_CUTTING: u8 = 1;
    pub const DOOR_SABERING: u8 = 2;
    pub const KEEN: u8 = 4;
}
