//! KOTOR's character sheet (`Sheet`, `Weapon`, `Guards`) and the [`PlayerSheet`] ECS component.

use bevy_ecs::prelude::*;

pub use crate::combat::gear::Versus;
use crate::combat::gear::{Extra, Gear, OnHit, Roll};
use crate::combat::items::{Carried, KINDS};
use crate::combat::passive;
pub use combat_rules::rows::{
    Ability, Blaster, DAMAGE_TYPES, Delivery, Feats, Powers, Rows, SaberShape, TWO_HANDED_MELEE,
    WeaponColumns, build, damage_types, feats, skills, type_rows,
};

/// How many words of feats and of powers the formats from before
/// `Feats` and `Powers` held 512 rows kept (256 and 320 rows).
pub const OLD_FEAT_WORDS: usize = 4;
pub const OLD_POWER_WORDS: usize = 5;

/// How many words of feats and powers a sheet holds.
#[inline]
pub fn row_words(new: bool) -> (usize, usize) {
    if new {
        (Feats::ROWS as usize / 64, Powers::ROWS as usize / 64)
    } else {
        (OLD_FEAT_WORDS, OLD_POWER_WORDS)
    }
}

/// KOTOR's unarmed wield number (`combat::rounds::UNARMED`).
const UNARMED_WIELD: u8 = 8;

/// Sheet flags.
pub mod flags {
    pub const PLOT: u16 = 1;
    pub const MIN_ONE_HP: u16 = 2;
    pub const IMMORTAL: u16 = 16;
    pub const MIGHTY: u16 = 32;
    pub const DROID: u16 = 4;
    pub const STEALTH_UNIT: u16 = 64;
    pub const TSL: u16 = 128;
    pub const ASSURED_HIT: u16 = 8;
    pub const PLAYER_CHARACTER: u16 = 256;
    /// The editor supplied an exact pool, including zero and values below level.
    pub const FIXED_FORCE_POOL: u16 = 512;
}

/// Alignment mastery eligibility and Force/prestige class bits (`Sheet::mastery`).
pub mod mastery {
    pub const ELIGIBLE: u8 = 1;
    pub const GUARDIAN: u8 = 2;
    pub const CONSULAR: u8 = 4;
    pub const SENTINEL: u8 = 8;
    pub const WARRIOR_PRESTIGE: u8 = 16;
    pub const MYSTIC_PRESTIGE: u8 = 32;
    pub const SHADOW_PRESTIGE: u8 = 64;

    pub fn of_classes(classes: &[(u8, u8)], eligible: bool) -> u8 {
        with_classes(if eligible { ELIGIBLE } else { 0 }, classes)
    }

    pub fn with_classes(existing: u8, classes: &[(u8, u8)]) -> u8 {
        let mut mask = existing & ELIGIBLE;
        for &(class, levels) in classes {
            if levels == 0 {
                continue;
            }
            mask |= match class {
                3 => GUARDIAN,
                4 => CONSULAR,
                5 => SENTINEL,
                11 | 14 => WARRIOR_PRESTIGE,
                12 | 15 => MYSTIC_PRESTIGE,
                13 | 16 => SHADOW_PRESTIGE,
                _ => 0,
            };
        }
        mask
    }

    #[inline]
    pub(super) fn count(mask: u8, pair: u8) -> u8 {
        (mask & pair).count_ones() as u8
    }
}

/// Races combat reads (`racialtypes.2da` rows).
pub mod races {
    pub const DROID: u8 = 5;
    pub const HUMAN: u8 = 6;
}

/// Standard factions (`repute.2da` rows) combat names.
pub mod factions {
    pub const HOSTILE_1: u8 = 1;
    pub const FRIENDLY_1: u8 = 2;
    pub const HOSTILE_2: u8 = 3;
    pub const FRIENDLY_2: u8 = 4;
    pub const NEUTRAL: u8 = 5;
    pub const INSANE: u8 = 6;
    pub const PLAYER: u8 = 0;
}

/// What a character's items do to each damage type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Guards {
    pub immunity: [i8; DAMAGE_TYPES],
    pub resist: [u8; DAMAGE_TYPES],
}

impl Guards {
    #[inline]
    pub fn take(&self, row: usize, roll: i64) -> i64 {
        let (Some(immunity), Some(resist)) = (self.immunity.get(row), self.resist.get(row)) else {
            return roll;
        };
        let through = roll * (100 - i64::from(*immunity).min(100)) / 100;
        (through - i64::from(*resist)).max(0)
    }

    pub fn weakest(&self, flags: u16, roll: i64) -> Option<usize> {
        (0..DAMAGE_TYPES)
            .filter(|row| flags & (1 << row) != 0)
            .max_by_key(|&row| (self.take(row, roll), std::cmp::Reverse(row)))
    }
}

/// A weapon in hand, as its base item and its item properties give it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Weapon {
    pub base_item: u16,
    pub delivery: Delivery,
    pub dice: u8,
    pub die: u8,
    pub bonus_dice: u8,
    pub bonus_die: u8,
    pub crit_threat: u8,
    pub crit_mult: u8,
    pub damage_types: u16,
    pub attack_bonus: i8,
    pub damage_bonus: i8,
    pub deflect: i8,
    pub proficiency: Option<u16>,
    pub focus: Option<u16>,
    pub specialization: Option<u16>,
    pub versus: Option<Versus>,
    pub extras: [Option<Extra>; EXTRAS],
    pub massive: Roll,
    pub on_hit: [Option<OnHit>; ON_HITS],
    pub mighty: Option<u8>,
    pub enhancement: u8,
    pub traits: u8,
    pub reach_m: u8,
    pub build: u8,
}

pub const EXTRAS: usize = 3;
pub const ON_HITS: usize = 2;

impl Weapon {
    pub fn reach_of(row: u16) -> u8 {
        match row {
            12..=14 | 16 => 23,
            15 | 17 => 17,
            20 => 25,
            18 | 19 | 21..=24 | 77 => 28,
            _ => 0,
        }
    }

    pub fn build_of(row: u16) -> u8 {
        let (wield, size) = match row {
            0 | 6 | 7 | 9 | 78 | 79 | 93 => (3, 4),
            1 => (1, 1),
            2 | 3 | 8 => (2, 3),
            4 | 5 | 10 => (2, 2),
            80 => (2, 4),
            12..=17 => (4, 2),
            18..=22 | 77 => (5, 4),
            23 | 24 => (6, 4),
            _ => return 0,
        };
        build::of(Some(wield), Some(size))
    }

    #[inline]
    pub fn one_handed(&self) -> bool {
        self.build & build::ONE_HANDED != 0
    }

    pub fn plain(
        row: u16,
        dice: u8,
        die: u8,
        crit: (u8, u8),
        damage_types: u16,
        feats: [u16; 3],
    ) -> Weapon {
        Weapon {
            base_item: row,
            delivery: Delivery::of_base_item(row).unwrap_or(Delivery::Unarmed),
            dice,
            die,
            crit_threat: crit.0,
            crit_mult: crit.1,
            damage_types,
            proficiency: Some(feats[0]),
            focus: Some(feats[1]),
            specialization: Some(feats[2]),
            reach_m: Weapon::reach_of(row),
            build: Weapon::build_of(row),
            ..Weapon::UNARMED
        }
    }

    pub const UNARMED: Weapon = Weapon {
        base_item: u16::MAX,
        delivery: Delivery::Unarmed,
        dice: rules::weapons::unarmed::DICE,
        die: rules::weapons::unarmed::DIE,
        crit_threat: rules::weapons::unarmed::CRIT_THREAT,
        crit_mult: rules::weapons::unarmed::CRIT_MULT,
        bonus_dice: 0,
        bonus_die: 0,
        damage_types: damage_types::BLUDGEONING,
        attack_bonus: 0,
        damage_bonus: 0,
        deflect: 0,
        proficiency: None,
        focus: None,
        specialization: None,
        versus: None,
        extras: [None; EXTRAS],
        massive: Roll::NONE,
        on_hit: [None; ON_HITS],
        mighty: None,
        enhancement: 0,
        traits: 0,
        reach_m: 0,
        build: 0,
    };
}

/// An alignment of neither side: where a made character starts.
pub const NEUTRAL: u8 = rules::combat::sheet::NEUTRAL;

/// A side of the Force an alignment counts as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Light,
    Neutral,
    Dark,
}

#[inline]
pub fn side(good_evil: u8) -> Side {
    side_with_rules(good_evil, &rules::DEFAULTS)
}

#[inline]
pub fn side_with_rules(good_evil: u8, book: &rules::RuleBook) -> Side {
    let sheet = &book.combat.sheet;
    if good_evil >= sheet.light_least {
        Side::Light
    } else if good_evil <= sheet.dark_most {
        Side::Dark
    } else {
        Side::Neutral
    }
}

/// Character sheet as combat reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sheet {
    pub abilities: [u8; 6],
    pub level: u8,
    pub bab: u8,
    pub saves: [i8; 3],
    pub max_hp: u16,
    pub max_fp: u16,
    pub defence: i8,
    pub dex_cap: Option<u8>,
    pub feats: Feats,
    pub powers: Powers,
    pub faction: u8,
    pub race: u8,
    pub guards: Guards,
    pub flags: u16,
    pub weapons: [Option<Weapon>; 2],
    pub items: [Option<Carried>; KINDS],
    pub skills: [u8; 8],
    pub gear: Gear,
    pub attack: i8,
    pub good_evil: u8,
    pub bonus_fp: i16,
    pub save_bonus: [i8; 3],
    pub form: u16,
    pub weapon_master_level: u8,
    pub mastery: u8,
    pub force_levels: [u8; 4],
    pub picks: crate::combat::picks::Picks,
    pub bar: crate::combat::bar::Bar,
}

/// A player's own sheet (creatures read theirs from `Object::facts`).
#[derive(Component, Clone, Copy)]
pub struct PlayerSheet(pub Sheet);

impl Sheet {
    #[inline]
    pub fn knows(&self, row: u16) -> bool {
        self.feats.has(row) || self.gear.feats.has(row)
    }

    #[inline]
    pub fn modifier(&self, ability: Ability) -> i32 {
        (i32::from(self.abilities[ability as usize]) - 10).div_euclid(2)
    }

    #[inline]
    pub fn pool(&self) -> u16 {
        self.pool_with_rules(&rules::DEFAULTS)
    }

    #[inline]
    pub fn pool_with_rules(&self, book: &rules::RuleBook) -> u16 {
        if self.flags & flags::FIXED_FORCE_POOL != 0 {
            return self.max_fp;
        }
        let sheet = &book.combat.sheet;
        if self.max_fp > 0 || self.force_levels.iter().any(|&count| count > 0) {
            self.force_points_with_rules(book)
        } else {
            (sheet.stamina_base + sheet.stamina_per_con * self.modifier(Ability::Constitution))
                .max(sheet.stamina_least) as u16
        }
    }

    pub fn mastery_side_with_rules(&self, book: &rules::RuleBook) -> Option<bool> {
        let m = &book.progression.mastery;
        if self.mastery & mastery::ELIGIBLE == 0 || self.mastery & !mastery::ELIGIBLE == 0 {
            return None;
        }
        if self.good_evil >= m.light_min {
            Some(true)
        } else if self.good_evil <= m.dark_max {
            Some(false)
        } else {
            None
        }
    }

    pub fn mastery_abilities_with_rules(&self, book: &rules::RuleBook) -> [u8; 6] {
        let mut bonus = [0u8; 6];
        let Some(light) = self.mastery_side_with_rules(book) else {
            return bonus;
        };
        let step = book.progression.mastery.ability_bonus;
        let tsl = self.flags & flags::TSL != 0;
        if light {
            bonus[Ability::Strength as usize] = step.saturating_mul(mastery::count(
                self.mastery,
                mastery::GUARDIAN | mastery::WARRIOR_PRESTIGE,
            ));
            bonus[Ability::Constitution as usize] = step.saturating_mul(mastery::count(
                self.mastery,
                mastery::SENTINEL | mastery::SHADOW_PRESTIGE,
            ));
            let mystic = step.saturating_mul(mastery::count(
                self.mastery,
                mastery::CONSULAR | mastery::MYSTIC_PRESTIGE,
            ));
            let target = if tsl {
                Ability::Wisdom
            } else {
                Ability::Charisma
            };
            bonus[target as usize] = mystic;
        } else if tsl {
            bonus[Ability::Dexterity as usize] = step.saturating_mul(mastery::count(
                self.mastery,
                mastery::SENTINEL | mastery::SHADOW_PRESTIGE,
            ));
        }
        bonus
    }

    pub fn mastery_poison_immune_with_rules(&self, book: &rules::RuleBook) -> bool {
        self.mastery_side_with_rules(book) == Some(false)
            && self.flags & flags::TSL == 0
            && self.mastery & (mastery::SENTINEL | mastery::SHADOW_PRESTIGE) != 0
    }

    pub fn mastery_damage_dice_with_rules(&self, book: &rules::RuleBook) -> u8 {
        if self.mastery_side_with_rules(book) != Some(false) {
            return 0;
        }
        let classes = mastery::count(self.mastery, mastery::GUARDIAN | mastery::WARRIOR_PRESTIGE);
        book.progression
            .mastery
            .guardian_dark_dice
            .saturating_mul(classes)
    }

    pub fn mastery_fp_with_rules(&self, book: &rules::RuleBook) -> i32 {
        if self.mastery_side_with_rules(book) != Some(false) {
            return 0;
        }
        if self.mastery & (mastery::CONSULAR | mastery::MYSTIC_PRESTIGE) != 0 {
            book.progression.mastery.consular_dark_fp
        } else {
            0
        }
    }

    #[inline]
    pub const fn force_die_slot(die: u8) -> Option<usize> {
        match die {
            4 => Some(0),
            6 => Some(1),
            8 => Some(2),
            10 => Some(3),
            _ => None,
        }
    }

    #[inline]
    pub const fn standard_force_die(class: u8) -> u8 {
        match class {
            3 => 4,
            4 => 8,
            5 => 6,
            11 | 14 => 6,
            12 | 15 => 10,
            13 | 16 => 8,
            _ => 0,
        }
    }

    pub fn force_levels_with(classes: &[(u8, u8)], mut die_of: impl FnMut(u8) -> u8) -> [u8; 4] {
        let mut counts = [0u8; 4];
        for &(class, levels) in classes {
            if levels == 0 {
                continue;
            }
            if let Some(slot) = Self::force_die_slot(die_of(class)) {
                counts[slot] = counts[slot].saturating_add(levels);
            }
        }
        counts
    }

    #[inline]
    pub fn force_points(&self) -> u16 {
        self.force_points_with_rules(&rules::DEFAULTS)
    }

    pub fn force_points_with_rules(&self, book: &rules::RuleBook) -> u16 {
        if self.flags & flags::FIXED_FORCE_POOL != 0 {
            return self.max_fp;
        }
        if self.flags & flags::DROID != 0 {
            return 0;
        }
        let has_force_levels = self.force_levels.iter().any(|&count| count > 0);
        if self.max_fp == 0 && !has_force_levels {
            return 0;
        }
        let mut per_level = self.modifier(Ability::Wisdom);
        if self.flags & flags::TSL == 0 {
            per_level += self.modifier(Ability::Charisma);
        }
        if self.flags & flags::PLAYER_CHARACTER != 0 && has_force_levels {
            let least = book.progression.force_points.least_per_level;
            let dice = [4i32, 6, 8, 10];
            let mut total: i32 = self
                .force_levels
                .iter()
                .zip(dice)
                .map(|(&count, die)| i32::from(count) * (die + per_level).max(least))
                .sum();
            if self.knows(feats::FORCE_SENSITIVE) {
                total += i32::from(book.feats.force_sensitive.points);
            }
            total += i32::from(self.bonus_fp) + self.mastery_fp_with_rules(book);
            return total.clamp(0, i32::from(u16::MAX)) as u16;
        }
        let level = i32::from(self.level);
        (i32::from(self.max_fp)
            + per_level * level
            + i32::from(self.bonus_fp)
            + self.mastery_fp_with_rules(book))
        .max(level)
        .clamp(0, i32::from(u16::MAX)) as u16
    }

    #[inline]
    pub fn main_weapon(&self) -> Weapon {
        self.weapons[0].unwrap_or(Weapon::UNARMED)
    }

    #[inline]
    pub fn held(&self, hand: u8) -> Weapon {
        self.weapons[usize::from(hand.min(1))].unwrap_or(self.main_weapon())
    }

    #[inline]
    pub fn gunner(&self, hand: u8) -> bool {
        self.held(hand).delivery.ranged()
    }

    #[inline]
    pub fn pistol_pair(&self) -> bool {
        self.weapons
            .iter()
            .all(|weapon| weapon.is_some_and(|w| matches!(w.delivery, Delivery::Blaster(_))))
    }

    #[inline]
    pub fn hybrid_offhand_blaster(&self) -> Option<(Weapon, Blaster)> {
        let right = self.weapons[0]?;
        let left = self.weapons[1]?;
        if right.build & build::ONE_HANDED == 0 || right.build & build::DOUBLE != 0 {
            return None;
        }
        if !matches!(right.delivery, Delivery::Saber(_) | Delivery::Melee) {
            return None;
        }
        if left.build & build::ONE_HANDED == 0 {
            return None;
        }
        match left.delivery {
            Delivery::Blaster(blaster) => Some((left, blaster)),
            _ => None,
        }
    }

    #[inline]
    pub fn co_wielded(&self) -> bool {
        self.pistol_pair() || self.hybrid_offhand_blaster().is_some()
    }

    #[inline]
    pub fn ranged_hands(&self) -> [Option<Blaster>; 2] {
        self.weapons.map(|weapon| match weapon?.delivery {
            Delivery::Blaster(blaster) => Some(blaster),
            _ => None,
        })
    }

    pub fn wield_number(&self) -> u8 {
        if self.hybrid_offhand_blaster().is_some() {
            return 2;
        }
        match self.weapons[1].map(|off| off.delivery) {
            Some(Delivery::Melee | Delivery::Saber(_)) => 4,
            Some(Delivery::Blaster(_)) => 6,
            Some(_) => 0,
            None => self.right_class(),
        }
    }

    pub fn right_class(&self) -> u8 {
        let main = self.main_weapon();
        let one_handed = main.build & build::ONE_HANDED != 0;
        let two_handed = main.build & build::DOUBLE != 0
            || (main.build == 0 && TWO_HANDED_MELEE.contains(&main.base_item));
        match (main.delivery, main.base_item) {
            (Delivery::Unarmed, _) => UNARMED_WIELD,
            (Delivery::Baton, _) => 1,
            (Delivery::Saber(SaberShape::Staff), _) => 3,
            (Delivery::Melee, _) if two_handed => 3,
            (Delivery::Blaster(Blaster::Repeater), _) => 9,
            (Delivery::Blaster(_), _) if one_handed => 5,
            (Delivery::Blaster(_), _) => 7,
            _ => 2,
        }
    }

    #[inline]
    pub fn defence(&self) -> i32 {
        self.defence_with_rules(&rules::DEFAULTS)
    }

    #[inline]
    pub fn defence_with_rules(&self, book: &rules::RuleBook) -> i32 {
        book.combat.sheet.defence_base
            + self.dex_defence()
            + i32::from(self.defence)
            + passive::dueling(self)
    }

    #[inline]
    pub fn dex_defence(&self) -> i32 {
        let dex = self.modifier(Ability::Dexterity);
        self.dex_cap.map_or(dex, |cap| dex.min(i32::from(cap)))
    }

    #[inline]
    pub fn save(&self, index: usize) -> i32 {
        let index = index.min(2);
        let ability = [Ability::Constitution, Ability::Dexterity, Ability::Wisdom][index];
        i32::from(self.saves[index])
            + i32::from(self.save_bonus[index])
            + self.modifier(ability)
            + passive::save_bonus(&self.feats)
    }

    #[inline]
    pub fn skill(&self, skill: usize) -> i32 {
        self.skill_with_rules(skill, &rules::DEFAULTS)
    }

    #[inline]
    pub fn skill_with_rules(&self, skill: usize, book: &rules::RuleBook) -> i32 {
        let ranks = self.skills.get(skill).copied().unwrap_or(0);
        i32::from(ranks) + passive::skill_bonus_with_rules(&self.feats, skill, book)
    }

    pub fn commoner() -> Sheet {
        Sheet {
            abilities: [10; 6],
            level: 1,
            bab: 0,
            saves: [0; 3],
            max_hp: 4,
            max_fp: 0,
            defence: 0,
            dex_cap: None,
            feats: Rows::default(),
            powers: Rows::default(),
            faction: factions::NEUTRAL,
            race: races::HUMAN,
            guards: Guards::default(),
            flags: 0,
            weapons: [None; 2],
            items: [None; KINDS],
            skills: [0; 8],
            gear: Gear::default(),
            attack: 0,
            good_evil: NEUTRAL,
            bonus_fp: 0,
            save_bonus: [0; 3],
            form: 0,
            weapon_master_level: 0,
            mastery: 0,
            force_levels: [0; 4],
            picks: Default::default(),
            bar: Default::default(),
        }
    }

    pub fn dev_soldier() -> Sheet {
        let feats = [
            feats::PROFICIENCY_BLASTER,
            feats::PROFICIENCY_BLASTER_RIFLE,
            feats::PROFICIENCY_MELEE,
            feats::PROFICIENCY_LIGHTSABER,
            feats::JEDI_DEFENSE[0],
        ];
        Sheet {
            abilities: [16, 14, 14, 10, 12, 10],
            level: 1,
            bab: 1,
            saves: [2, 0, 0],
            max_hp: 12,
            max_fp: 0,
            defence: 0,
            dex_cap: None,
            feats: feats
                .iter()
                .fold(Rows::default(), |rows, feat| rows.with(*feat)),
            powers: Rows::default(),
            faction: factions::PLAYER,
            race: races::HUMAN,
            guards: Guards::default(),
            flags: 0,
            weapons: [
                Some(Weapon::plain(
                    12,
                    1,
                    6,
                    (1, 2),
                    damage_types::ENERGY,
                    [
                        feats::PROFICIENCY_BLASTER,
                        feats::WEAPON_FOCUS_BLASTER,
                        feats::WEAPON_SPEC_BLASTER,
                    ],
                )),
                Some(Weapon::plain(
                    5,
                    1,
                    10,
                    (2, 2),
                    damage_types::SLASHING,
                    [
                        feats::PROFICIENCY_MELEE,
                        feats::WEAPON_FOCUS_MELEE,
                        feats::WEAPON_SPEC_MELEE,
                    ],
                )),
            ],
            items: [
                Some(Carried { row: 87, count: 3 }),
                Some(Carried { row: 89, count: 1 }),
                Some(Carried { row: 64, count: 2 }),
                Some(Carried { row: 99, count: 1 }),
                None,
            ],
            skills: [0; 8],
            gear: Gear::default(),
            attack: 0,
            good_evil: NEUTRAL,
            bonus_fp: 0,
            save_bonus: [0; 3],
            form: 0,
            weapon_master_level: 0,
            mastery: 0,
            force_levels: [0; 4],
            picks: Default::default(),
            bar: Default::default(),
        }
    }

    pub fn dev_jedi() -> Sheet {
        let powers = [
            23, 27, 26, 43, 35, 25, 15, 11, 50, 9, 32, 8, 34, 37, 10, 28, 18, 24, 17, 41, 20, 6,
            14, 46, 16, 166, 176, 36, 40, 38, 19,
        ];
        let feats = [
            feats::PROFICIENCY_BLASTER,
            feats::PROFICIENCY_LIGHTSABER,
            feats::WEAPON_FOCUS_LIGHTSABER,
            feats::JEDI_DEFENSE[0],
            feats::FORCE_JUMP[0],
            feats::FORCE_JUMP[1],
        ];
        Sheet {
            abilities: [14, 14, 12, 10, 16, 12],
            level: 6,
            bab: 6,
            saves: [5, 5, 5],
            max_hp: 54,
            max_fp: 60,
            defence: 2,
            dex_cap: None,
            feats: feats
                .iter()
                .fold(Rows::default(), |rows, feat| rows.with(*feat)),
            powers: powers
                .iter()
                .fold(Rows::default(), |rows, power| rows.with(*power)),
            faction: factions::PLAYER,
            race: races::HUMAN,
            guards: Guards::default(),
            flags: 0,
            weapons: [
                Some(Weapon::plain(
                    8,
                    2,
                    8,
                    (2, 2),
                    damage_types::ENERGY,
                    [
                        feats::PROFICIENCY_LIGHTSABER,
                        feats::WEAPON_FOCUS_LIGHTSABER,
                        feats::WEAPON_SPEC_LIGHTSABER,
                    ],
                )),
                Some(Weapon::plain(
                    12,
                    1,
                    6,
                    (1, 2),
                    damage_types::ENERGY,
                    [
                        feats::PROFICIENCY_BLASTER,
                        feats::WEAPON_FOCUS_BLASTER,
                        feats::WEAPON_SPEC_BLASTER,
                    ],
                )),
            ],
            items: [
                Some(Carried { row: 87, count: 2 }),
                Some(Carried { row: 64, count: 1 }),
                None,
                None,
                None,
            ],
            skills: [0; 8],
            gear: Gear::default(),
            attack: 0,
            good_evil: NEUTRAL,
            bonus_fp: 0,
            save_bonus: [0; 3],
            form: 0,
            weapon_master_level: 0,
            mastery: 0,
            force_levels: [0; 4],
            picks: Default::default(),
            bar: Default::default(),
        }
    }
}
