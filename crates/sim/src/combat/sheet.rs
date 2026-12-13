//! KOTOR's character sheet as combat reads it (`docs/COMBAT.md`):
//! attributes, the base attack bonus, saves, the HP and FP maxima,
//! defence, feats and powers, faction, flags, and the two
//! weapons. Plain `Copy` values, built by `session` from a creature's UTC,
//! its UTIs and the 2DAs, or a dev preset for a player until the party
//! table exists (I19).

pub use crate::combat::gear::Versus;
use crate::combat::gear::{Extra, Gear, OnHit, Roll};
use crate::combat::items::{Carried, KINDS};
use crate::combat::passive;
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};
pub use combat_rules::rows::{
    Ability, Blaster, DAMAGE_TYPES, Delivery, Feats, Powers, Rows, SaberShape, TWO_HANDED_MELEE,
    WeaponColumns, build, damage_types, feats, skills, type_rows,
};

/// How many words of feats and of powers the formats from before
/// `Feats` and `Powers` held 512 rows kept (256 and 320 rows).
pub(crate) const OLD_FEAT_WORDS: usize = 4;
pub(crate) const OLD_POWER_WORDS: usize = 5;

/// How many words of feats and powers a sheet holds: all of them in a
/// format that has 512 rows of each (`new`), else the old counts.
pub(crate) fn row_words(new: bool) -> (usize, usize) {
    if new {
        (Feats::ROWS as usize / 64, Powers::ROWS as usize / 64)
    } else {
        (OLD_FEAT_WORDS, OLD_POWER_WORDS)
    }
}

/// Sheet flags.
pub mod flags {
    /// `Plot`: takes no damage at all.
    pub const PLOT: u16 = 1;
    /// `Min1HP`: damage stops at 1 HP.
    pub const MIN_ONE_HP: u16 = 2;
    /// A test's god mode (`kjk playthrough --god`): damage stops at 1 HP
    /// whatever scripts say (`SetMinOneHP` leaves it: the Endar Spire's
    /// clears the player's Min1HP on arriving at its second deck).
    pub const IMMORTAL: u16 = 16;
    /// A test's mighty player (`kjk playthrough --mighty`): its blows
    /// count many times over (`damage::MIGHTY_TIMES`), in KOTOR II
    /// each with the greatest chance to hit, so a playtest's fights end
    /// quickly; what the scripts do is unchanged.
    pub const MIGHTY: u16 = 32;
    /// A droid (`races::DROID`): no pain animations by chance; droid powers
    /// work on it and the living's do not.
    pub const DROID: u16 = 4;
    /// Wears a stealth field generator (`inventory::ItemFacts::stealth_unit`):
    /// stealth mode may be turned on (S11).
    pub const STEALTH_UNIT: u16 = 64;
    /// Played by TSL's rules (`gear::Caps`: its effects' caps three times
    /// K1's).
    pub const TSL: u16 = 128;
    /// `EffectAssuredHit` on it now (`effects::sheet_now`): its attacks a
    /// script asked for land (`script::actions`).
    pub const ASSURED_HIT: u16 = 8;
    /// The player character (not a companion or NPC): uses the per-level
    /// Force-die maximum Force points formula (`Sheet::force_points_with_rules`).
    pub const PLAYER_CHARACTER: u16 = 256;
}

/// Alignment mastery eligibility and Force/prestige class bits
/// (`Sheet::mastery`), packed into one byte so `Sheet` stays `Copy`.
pub mod mastery {
    /// Character may receive alignment mastery bonuses (player character in
    /// both games; party companions in TSL).
    pub const ELIGIBLE: u8 = 1;
    /// Jedi Guardian (`classes.2da` row 3).
    pub const GUARDIAN: u8 = 2;
    /// Jedi Consular (`classes.2da` row 4).
    pub const CONSULAR: u8 = 4;
    /// Jedi Sentinel (`classes.2da` row 5).
    pub const SENTINEL: u8 = 8;
    /// Jedi Weapon Master (11) or Sith Marauder (14).
    pub const WARRIOR_PRESTIGE: u8 = 16;
    /// Jedi Master (12) or Sith Lord (15).
    pub const MYSTIC_PRESTIGE: u8 = 32;
    /// Jedi Watchman (13) or Sith Assassin (16).
    pub const SHADOW_PRESTIGE: u8 = 64;

    /// Maps `(class_row, levels)` pairs to their alignment mastery bitmask,
    /// keeping `ELIGIBLE` when `eligible` is set.
    pub fn of_classes(classes: &[(u8, u8)], eligible: bool) -> u8 {
        with_classes(if eligible { ELIGIBLE } else { 0 }, classes)
    }

    /// Recomputes the class mastery bits from `classes` while preserving
    /// `ELIGIBLE` on `existing`.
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

    /// Counts how many bits in `pair` are set in `mask`.
    pub(super) fn count(mask: u8, pair: u8) -> u8 {
        (mask & pair).count_ones() as u8
    }
}

/// Races combat reads (`racialtypes.2da` rows).
pub mod races {
    pub const DROID: u8 = 5;
    pub const HUMAN: u8 = 6;
}

/// What a character's items do to each damage type (I22 section 1 step
/// 9): immunity in percent, a vulnerability counting against it (−50 is
/// half again), and resistance, whole points off each KOTOR attack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Guards {
    pub immunity: [i8; DAMAGE_TYPES],
    pub resist: [u8; DAMAGE_TYPES],
}

impl Guards {
    /// What is left of `roll` whole points of damage type `row`.
    pub fn take(&self, row: usize, roll: i64) -> i64 {
        let (Some(immunity), Some(resist)) = (self.immunity.get(row), self.resist.get(row)) else {
            return roll;
        };
        let through = roll * (100 - i64::from(*immunity).min(100)) / 100;
        (through - i64::from(*resist)).max(0)
    }

    /// Of the types in `flags`, the one letting most of `roll` through (a
    /// weapon of several types hurts as the worst for its target; the
    /// lowest row on a tie); `None` when it has none.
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
    /// `numdice` d `dietoroll` (no dice for a weapon whose items take its
    /// base damage away, `DamageNone`).
    pub dice: u8,
    pub die: u8,
    /// Extra dice from its `Damage` properties of its own type (`1d4` to
    /// `2d6`).
    pub bonus_dice: u8,
    pub bonus_die: u8,
    /// `critthreat` (1: a natural 20, 2: 19 and 20; Keen doubles it) and
    /// `crithitmult`.
    pub crit_threat: u8,
    pub crit_mult: u8,
    /// `damageflags`.
    pub damage_types: u16,
    /// Item properties: attack bonus (or penalty), damage bonus, and the
    /// blaster-bolt deflection modifier (a lightsaber's, read by bolt
    /// blocking, I24).
    pub attack_bonus: i8,
    pub damage_bonus: i8,
    pub deflect: i8,
    /// The feats its base item names (`baseitems.2da` `reqfeat0`,
    /// `focfeat`, `specfeat`): without the first, a penalty to hit; the
    /// focus a bonus to hit; the specialization to damage
    /// (`rules::feats::weapon`).
    pub proficiency: Option<u16>,
    pub focus: Option<u16>,
    pub specialization: Option<u16>,
    /// To hit and damage against one kind of foe (a race, a side).
    pub versus: Option<Versus>,
    /// Damage of other types its properties add to each hit.
    pub extras: [Option<Extra>; EXTRAS],
    /// Massive Criticals (49): damage a critical adds, not multiplied.
    pub massive: Roll,
    /// What its hits may do besides damage (32, `OnHit`).
    pub on_hit: [Option<OnHit>; ON_HITS],
    /// Mighty (30), the most STR a ranged weapon would add to its damage.
    /// Kept as the item has it, but TSL's damage roll adds no STR to a gun
    /// (`damage::strength`), so it changes nothing.
    pub mighty: Option<u8>,
    /// Its enhancement (Enhancement's, 5): what overcomes a soak.
    pub enhancement: u8,
    /// `gear::weapon_traits` bits.
    pub traits: u8,
    /// How far it reaches for a fight (`baseitems.2da` `maxattackrange`,
    /// metres; 0 for a melee weapon): a mind closes in on a target beyond
    /// it (I22 section 7).
    pub reach_m: u8,
    /// How it is held (`build` bits).
    pub build: u8,
}

/// How many other damage types and on-hit effects a weapon holds.
pub const EXTRAS: usize = 3;
pub const ON_HITS: usize = 2;

impl Weapon {
    /// K1's `maxattackrange` for a ranged base item row (metres), for
    /// weapons built without the table (a test's); a game's weapons read
    /// the column.
    pub fn reach_of(row: u16) -> u8 {
        match row {
            12..=14 | 16 => 23,
            15 | 17 => 17,
            20 => 25,
            18 | 19 | 21..=24 | 77 => 28,
            _ => 0,
        }
    }

    /// K1's `build` for a weapon base item row, for weapons built without
    /// the table (a test's); a game's weapons read its columns.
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

    /// Whether it is held in one hand, as its base item's `weaponwield`
    /// says (`build::ONE_HANDED`). Every pistol is: the blaster pistol, the
    /// heavy and hold-out blasters, and the ion, disruptor and sonic
    /// pistols. Their rifles share their bolts but are held in both hands.
    pub fn one_handed(&self) -> bool {
        self.build & build::ONE_HANDED != 0
    }

    /// A plain weapon of base item `row` with `baseitems.2da`'s numbers and
    /// feats (proficiency, focus, specialization).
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

    /// Fists: KOTOR's unarmed strike, bludgeoning (`rules::weapons::unarmed`).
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

/// The side alignment `good_evil` counts as (`GetAlignmentGoodEvil`, the
/// character sheet's pose), as NWN's good and evil (reone's thresholds
/// too: `rules::combat::sheet::LIGHT_LEAST`, `DARK_MOST`).
pub fn side(good_evil: u8) -> Side {
    side_with_rules(good_evil, &rules::DEFAULTS)
}

/// [`side`] reading a live [`rules::RuleBook`].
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

/// The sheet (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sheet {
    /// Scores, in `Ability` order.
    pub abilities: [u8; 6],
    /// Total character level.
    pub level: u8,
    /// Base attack bonus: the classes' `attackbonustable` at their levels.
    pub bab: u8,
    /// Fortitude, Reflex and Will before abilities.
    pub saves: [i8; 3],
    pub max_hp: u16,
    pub max_fp: u16,
    /// Defence beyond 10 + DEX: armour, natural and class bonuses.
    pub defence: i8,
    /// The most DEX may add to defence (the armour's `dexbonus`), if the
    /// armour caps it.
    pub dex_cap: Option<u8>,
    /// `feat.2da` rows known (`Feats`).
    pub feats: Feats,
    /// `spells.2da` rows known (`Powers`).
    pub powers: Powers,
    /// The standard faction (`repute.2da` row).
    pub faction: u8,
    /// `racialtypes.2da` row (`races`).
    pub race: u8,
    /// What its items do to each damage type.
    pub guards: Guards,
    /// `flags`.
    pub flags: u16,
    /// Right hand, left hand.
    pub weapons: [Option<Weapon>; 2],
    /// What it carries to use in a fight, four kinds at most
    /// (`combat::items`: grenades, medpacs, shields, stims).
    pub items: [Option<Carried>; KINDS],
    /// Skill ranks, by `skills` row (I22 section 5).
    pub skills: [u8; 8],
    /// What worn items give beyond weapons and guards (`inventory::rewear`):
    /// scores, skills, saves, defence, feats, immunities…, folded in by
    /// `effects::sheet_now`; the sheet's own fields stay its own.
    pub gear: Gear,
    /// To hit from what runs on it (Slow's −2, a battle stim's bonus,
    /// `rules::items::stims::BATTLE_BONUS`: `combat::effects::sheet_now`); 0
    /// on a sheet as read.
    pub attack: i8,
    /// Good and evil, 0 (dark) to 100 (light): the template's `GoodEvil`,
    /// as scripts move it (`AdjustAlignment`, `SetGoodEvilValue`).
    pub good_evil: u8,
    /// TSL's bonus Force points (`BonusForcePoints`, the story's rewards:
    /// `AddBonusForcePoints`), added to a Force user's most FP (`pool`).
    pub bonus_fp: i16,
    /// TSL's base save bonuses, Fortitude, Reflex and Will (the template's
    /// `fortbonus`, `refbonus`, `willbonus`, as `Modify…SavingThrowBase`
    /// moves them), added to each save (`save`).
    pub save_bonus: [i8; 3],
    /// TSL's Form in use (`CurrentForm`, `combat::forms`): a `spells.2da`
    /// row, 0 for none.
    pub form: u16,
    /// Class levels held in Jedi Weapon Master (`classes::2da` row
    /// `levels::JEDI_WEAPON_MASTER`), used by `passive::deflect_bonus`.
    /// Encoded beside the sheet in snapshots and saved party entries.
    pub weapon_master_level: u8,
    /// Alignment mastery eligibility and Force/prestige class bits
    /// (`mastery`), encoded beside the sheet after the bump.
    pub mastery: u8,
    /// Counts of class levels with a Force die of 4, 6, 8 and 10 (from
    /// `classes.2da` `forcedie`), encoded beside the sheet under Phase G's
    /// bump.
    pub force_levels: [u8; 4],
    /// The feat attacks its weapons carry (`combat::picks`), encoded beside
    /// the sheet.
    pub picks: crate::combat::picks::Picks,
    /// The action bar and the powers hidden from the power wheel
    /// (`combat::bar`), encoded beside the sheet after the picks.
    pub bar: crate::combat::bar::Bar,
}

impl Sheet {
    /// Whether the character has feat `row`: one it learned, or one a worn
    /// item gives it (a Bonus Feat property, as Davik's Visor gives Improved
    /// Power Blast). A sheet `effects::sheet_now` made has both in `feats`;
    /// a worn sheet keeps the items' in its gear.
    pub fn knows(&self, row: u16) -> bool {
        self.feats.has(row) || self.gear.feats.has(row)
    }

    /// An ability's modifier: (score − 10) / 2, rounded down.
    pub fn modifier(&self, ability: Ability) -> i32 {
        (i32::from(self.abilities[ability as usize]) - 10).div_euclid(2)
    }

    /// The second bar's size in whole points (I22 C7): a Force user's FP;
    /// everyone else's stamina (`rules::combat::sheet`: a base and so much
    /// a point of the CON modifier, at least the least). It pays for saber
    /// and feat specials (`combat::specials`), and refills as the Force does
    /// (C13).
    pub fn pool(&self) -> u16 {
        self.pool_with_rules(&rules::DEFAULTS)
    }

    /// [`Sheet::pool`] reading a live [`rules::RuleBook`].
    pub fn pool_with_rules(&self, book: &rules::RuleBook) -> u16 {
        let sheet = &book.combat.sheet;
        if self.max_fp > 0 || self.force_levels.iter().any(|&count| count > 0) {
            self.force_points_with_rules(book)
        } else {
            (sheet.stamina_base + sheet.stamina_per_con * self.modifier(Ability::Constitution))
                .max(sheet.stamina_least) as u16
        }
    }

    /// Whether `self` is eligible for and currently has full Light Side
    /// (`Some(true)`) or full Dark Side (`Some(false)`) alignment mastery.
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

    /// Ability score bonuses (`[STR, DEX, CON, INT, WIS, CHA]`) granted by
    /// `self`'s active alignment mastery.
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

    /// Whether Dark Side Sentinel mastery grants poison immunity (KOTOR 1).
    pub fn mastery_poison_immune_with_rules(&self, book: &rules::RuleBook) -> bool {
        self.mastery_side_with_rules(book) == Some(false)
            && self.flags & flags::TSL == 0
            && self.mastery & (mastery::SENTINEL | mastery::SHADOW_PRESTIGE) != 0
    }

    /// Extra `1d8` physical weapon damage dice granted by Dark Side
    /// Guardian/Weapon Master/Marauder mastery.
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

    /// Maximum Force points added by Dark Side Consular/Master/Sith Lord
    /// mastery (counted once in both games).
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

    /// Maps a `classes.2da` Force die (`4, 6, 8, 10`) to its slot in
    /// [`Sheet::force_levels`].
    pub const fn force_die_slot(die: u8) -> Option<usize> {
        match die {
            4 => Some(0),
            6 => Some(1),
            8 => Some(2),
            10 => Some(3),
            _ => None,
        }
    }

    /// Standard KOTOR/TSL `classes.2da` Force die for `class` when the table
    /// itself is not loaded (e.g. old-save migration).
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

    /// Counts Force-die class levels (`[d4, d6, d8, d10]`) from `classes`
    /// using `table` (`classes.2da`) when populated, or standard class rows
    /// otherwise.
    pub fn force_levels_of(
        classes: &[(u8, u8)],
        table: Option<&crate::levels::Classes>,
    ) -> [u8; 4] {
        let mut counts = [0u8; 4];
        for &(class, levels) in classes {
            if levels == 0 {
                continue;
            }
            let die = table
                .filter(|t| !t.classes.is_empty())
                .and_then(|t| t.classes.get(usize::from(class)))
                .map_or_else(|| Self::standard_force_die(class), |c| c.force_die);
            if let Some(slot) = Self::force_die_slot(die) {
                counts[slot] = counts[slot].saturating_add(levels);
            }
        }
        counts
    }

    /// Its most FP (`GetMaxForcePoints`), worked out as both executables
    /// do each time it is asked: droids have 0; a player character with Force
    /// class levels sums each Force level's `max(least_per_level, die + mod)`
    /// (with no floor at total level) plus Force Sensitive, `bonus_fp`, and
    /// Dark Side Consular mastery (once); every other creature adds its
    /// template's `max_fp` plus total level times modifier (Wisdom + Charisma
    /// in K1, Wisdom alone in TSL) plus `bonus_fp` and mastery, floored at
    /// total level.
    pub fn force_points(&self) -> u16 {
        self.force_points_with_rules(&rules::DEFAULTS)
    }

    /// [`Sheet::force_points`] reading a live [`rules::RuleBook`].
    pub fn force_points_with_rules(&self, book: &rules::RuleBook) -> u16 {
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

    /// The weapon in the right hand, else fists.
    pub fn main_weapon(&self) -> Weapon {
        self.weapons[0].unwrap_or(Weapon::UNARMED)
    }

    /// The weapon in `hand` (0 right, 1 left: `Fighter::hand`, the one it
    /// has out), else its main one: what it strikes or fires with.
    pub fn held(&self, hand: u8) -> Weapon {
        self.weapons[usize::from(hand.min(1))].unwrap_or(self.main_weapon())
    }

    /// Whether the weapon in `hand` fires (a gun): a gunner that drew a
    /// blade (k_ai_master's pack blade within 3 m) strikes as a blade does.
    pub fn gunner(&self, hand: u8) -> bool {
        self.held(hand).delivery.ranged()
    }

    /// A pistol in each hand (KOTOR's two pistols, wield number 6): both
    /// guns fire, taking turns (`combat::pair`). The hands pair only
    /// one-handed guns (`inventory::pairs`).
    pub fn pistol_pair(&self) -> bool {
        self.weapons
            .iter()
            .all(|weapon| weapon.is_some_and(|w| matches!(w.delivery, Delivery::Blaster(_))))
    }

    /// A hybrid saber-and-blaster loadout: a one-handed non-double blade or
    /// lightsaber in the right hand paired with a one-handed blaster pistol in
    /// the left hand.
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

    /// True when both hands are wielded simultaneously rather than switched
    /// between (dual pistols or hybrid blade + off-hand blaster).
    pub fn co_wielded(&self) -> bool {
        self.pistol_pair() || self.hybrid_offhand_blaster().is_some()
    }

    /// Per-hand active ranged blaster slots (`[right, left]`).
    pub fn ranged_hands(&self) -> [Option<Blaster>; 2] {
        self.weapons.map(|weapon| match weapon?.delivery {
            Delivery::Blaster(blaster) => Some(blaster),
            _ => None,
        })
    }

    /// KOTOR's wield number of what it holds (as reone numbers it,
    /// the digit of its combat clips `c3a2`, `g3r1`, `b7a1`): 1 a stun
    /// baton, 3 a staff or double blade (`TWO_HANDED_MELEE`, a double
    /// lightsaber), 2 another blade, 8 bare hands; by `baseitems.2da`'s
    /// `weaponwield` for a gun, 5 a pistol, 7 a rifle, 9 a heavy weapon;
    /// with a weapon in each hand by the left one's, 4 a blade, 6 a pistol,
    /// else 0. A hybrid blade-and-pistol pair keeps the right blade's wield (2)
    /// so KOTOR bodies do not play dual-pistol animations over a lightsaber.
    pub fn wield_number(&self) -> u8 {
        if self.hybrid_offhand_blaster().is_some() {
            return 2;
        }
        // A weapon in each hand: by the left's kind, a blade (4), a pistol
        // (6), anything else 0, as K1's executable reads it.
        match self.weapons[1].map(|off| off.delivery) {
            Some(Delivery::Melee | Delivery::Saber(_)) => 4,
            Some(Delivery::Blaster(_)) => 6,
            Some(_) => 0,
            None => self.right_class(),
        }
    }

    /// The wield number of the right hand's weapon alone (`wield_number`
    /// with nothing in the left): a gun's shot clip goes by it.
    pub fn right_class(&self) -> u8 {
        let main = self.main_weapon();
        // Held in one hand or two hands by its `weaponwield` (`build::of`).
        let one_handed = main.build & build::ONE_HANDED != 0;
        let two_handed = main.build & build::DOUBLE != 0
            || (main.build == 0 && TWO_HANDED_MELEE.contains(&main.base_item));
        match (main.delivery, main.base_item) {
            (Delivery::Unarmed, _) => crate::combat::rounds::UNARMED,
            (Delivery::Baton, _) => 1,
            (Delivery::Saber(SaberShape::Staff), _) => 3,
            (Delivery::Melee, _) if two_handed => 3,
            (Delivery::Blaster(Blaster::Repeater), _) => 9,
            (Delivery::Blaster(_), _) if one_handed => 5,
            (Delivery::Blaster(_), _) => 7,
            _ => 2,
        }
    }

    /// KOTOR's defence: `rules::combat::sheet::DEFENCE_BASE` + the DEX
    /// modifier (up to the armour's cap) + the rest + Dueling's.
    pub fn defence(&self) -> i32 {
        self.defence_with_rules(&rules::DEFAULTS)
    }

    /// [`Sheet::defence`] reading a live [`rules::RuleBook`].
    pub fn defence_with_rules(&self, book: &rules::RuleBook) -> i32 {
        book.combat.sheet.defence_base
            + self.dex_defence()
            + i32::from(self.defence)
            + passive::dueling(self)
    }

    /// What its DEX gives its Defense: the modifier, capped by its armour.
    pub fn dex_defence(&self) -> i32 {
        let dex = self.modifier(Ability::Dexterity);
        self.dex_cap.map_or(dex, |cap| dex.min(i32::from(cap)))
    }

    /// A save's total before the d20 (`index` 0 Fortitude, 1 Reflex, 2
    /// Will): its class value, TSL's base bonus (`save_bonus`), its
    /// ability's modifier (CON, DEX, WIS) and Conditioning's.
    pub fn save(&self, index: usize) -> i32 {
        let index = index.min(2);
        let ability = [Ability::Constitution, Ability::Dexterity, Ability::Wisdom][index];
        i32::from(self.saves[index])
            + i32::from(self.save_bonus[index])
            + self.modifier(ability)
            + passive::save_bonus(&self.feats)
    }

    /// A skill's ranks with what feats add (`skills` row). The key
    /// ability's modifier, and the rule that a skill only the trained may
    /// use is 0 without ranks, are the caller's (`stealth::total`).
    pub fn skill(&self, skill: usize) -> i32 {
        self.skill_with_rules(skill, &rules::DEFAULTS)
    }

    /// [`Sheet::skill`] reading a live [`rules::RuleBook`].
    pub fn skill_with_rules(&self, skill: usize, book: &rules::RuleBook) -> i32 {
        let ranks = self.skills.get(skill).copied().unwrap_or(0);
        i32::from(ranks) + passive::skill_bonus_with_rules(&self.feats, skill, book)
    }

    /// What a creature whose sheet could not be read fights as: level 1,
    /// every score 10, 4 HP, fists, the neutral faction.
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

    /// A level-1 soldier as I22's worked fights assume (STR 16, DEX 14,
    /// CON 14; 12 HP; a blaster pistol and a vibroblade), with lightsaber
    /// proficiency and Jedi Defense for the dev saber.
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
            // Three fragmentation grenades, a thermal detonator, two
            // medpacs and an energy shield.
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

    /// A level-6 Jedi Guardian for trying the Force (WIS 16; 54 HP, 60
    /// FP; a lightsaber and a blaster pistol; Force Jump and Advanced Force
    /// Jump, as K1's Guardians have by level 6) who knows every chain the
    /// sim maps at its top (I22's table: push to Wave, lightning to Storm,
    /// Drain Life and Death Field, grip to Kill, speed, Cure and Heal,
    /// protect to Armor, absorb, mind trick, and Stun and Fear; KOTOR's
    /// effect powers at their top: Master Valor, Improved Energy
    /// Resistance, Plague, Force Breach; and TSL's Master Fury and Force
    /// Sight, castable where the module's table has them).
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
            // Two fragmentation grenades and a medpac.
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

    pub(crate) fn encode(&self, out: &mut Writer) {
        self.encode_as(out, crate::wire::Versions::THIS_BUILD);
    }

    /// `encode` as the build of snapshot format `versions` wrote it: a
    /// field that format did not have yet is left out (a probe's old
    /// bytes).
    pub(crate) fn encode_as(&self, out: &mut Writer, versions: crate::wire::Versions) {
        out.bytes(&self.abilities);
        out.u8(self.level);
        out.u8(self.bab);
        for save in self.saves {
            out.i8(save);
        }
        out.u16(self.max_hp);
        out.u16(self.max_fp);
        out.i8(self.defence);
        out.u8(self.dex_cap.unwrap_or(u8::MAX));
        let (feat_words, power_words) =
            row_words(versions.snapshot >= crate::since::snapshot::FEAT_POWER_ROWS.1);
        self.feats.encode_words(out, feat_words);
        self.powers.encode_words(out, power_words);
        out.u8(self.faction);
        out.u8(self.race);
        for immunity in self.guards.immunity {
            out.i8(immunity);
        }
        out.bytes(&self.guards.resist);
        out.u8(self.flags as u8);
        for weapon in &self.weapons {
            write_fixed(out, weapon.as_ref(), &Weapon::UNARMED, encode_weapon);
        }
        let kinds = if versions.snapshot
            >= crate::since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05.1
        {
            KINDS
        } else {
            KINDS - 1
        };
        for carried in &self.items[..kinds] {
            write_fixed(out, carried.as_ref(), &Carried::BLANK, Carried::encode);
        }
        out.bytes(&self.skills);
        self.gear.encode_as(out, versions);
        out.i8(self.attack);
        out.u8(self.good_evil);
        out.u16(self.bonus_fp as u16);
        for bonus in self.save_bonus {
            out.i8(bonus);
        }
        out.u16(self.form);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Sheet, DecodeError> {
        let abilities = input.array()?;
        let level = input.u8()?;
        let bab = input.u8()?;
        let saves = [input.i8()?, input.i8()?, input.i8()?];
        let max_hp = input.u16()?;
        let max_fp = input.u16()?;
        let defence = input.i8()?;
        let dex_cap = Some(input.u8()?).filter(|cap| *cap != u8::MAX);
        let (feat_words, power_words) =
            row_words(input.since(crate::since::snapshot::FEAT_POWER_ROWS));
        let feats = Feats::decode_words(input, feat_words)?;
        let powers = Powers::decode_words(input, power_words)?;
        let faction = input.u8()?;
        let race = input.u8()?;
        let mut guards = Guards::default();
        for immunity in &mut guards.immunity {
            *immunity = input.i8()?;
        }
        guards.resist = input.array()?;
        let flags = u16::from(input.u8()?);
        let mut weapons = [None; 2];
        for weapon in &mut weapons {
            *weapon = read_fixed(input, &Weapon::UNARMED, decode_weapon, "weapon flag")?;
        }
        let mut items = [None; KINDS];
        let kinds = if input.since(crate::since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05) {
            KINDS
        } else {
            KINDS - 1
        };
        for carried in &mut items[..kinds] {
            *carried = read_fixed(input, &Carried::BLANK, Carried::decode, "item flag")?;
        }
        let skills = input.array()?;
        let gear = Gear::decode(input)?;
        let attack = input.i8()?;
        let good_evil = input.u8()?;
        let bonus_fp = input.u16()? as i16;
        let save_bonus = [input.i8()?, input.i8()?, input.i8()?];
        let form = input.u16()?;
        Ok(Sheet {
            abilities,
            level,
            bab,
            saves,
            max_hp,
            max_fp,
            defence,
            dex_cap,
            feats,
            powers,
            faction,
            race,
            guards,
            flags,
            weapons,
            items,
            skills,
            gear,
            attack,
            good_evil,
            bonus_fp,
            save_bonus,
            form,
            weapon_master_level: 0,
            mastery: 0,
            force_levels: [0; 4],
            picks: Default::default(),
            bar: Default::default(),
        })
    }
}

/// A feat row, or none (`u16::MAX`), in two bytes.
fn feat_of(value: u16) -> Option<u16> {
    (value != u16::MAX).then_some(value)
}

pub(crate) fn encode_weapon(weapon: &Weapon, out: &mut Writer) {
    out.u16(weapon.base_item);
    out.u8(weapon.delivery.index());
    out.bytes(&[
        weapon.dice,
        weapon.die,
        weapon.crit_threat,
        weapon.crit_mult,
        weapon.bonus_dice,
        weapon.bonus_die,
    ]);
    out.u16(weapon.damage_types);
    out.i8(weapon.attack_bonus);
    out.i8(weapon.damage_bonus);
    out.i8(weapon.deflect);
    for feat in [weapon.proficiency, weapon.focus, weapon.specialization] {
        out.u16(feat.unwrap_or(u16::MAX));
    }
    write_fixed(out, weapon.versus.as_ref(), &Versus::BLANK, Versus::encode);
    for extra in &weapon.extras {
        write_fixed(out, extra.as_ref(), &Extra::BLANK, Extra::encode);
    }
    weapon.massive.encode(out);
    for on_hit in &weapon.on_hit {
        write_fixed(out, on_hit.as_ref(), &OnHit::BLANK, OnHit::encode);
    }
    out.u8(weapon.mighty.unwrap_or(u8::MAX));
    out.bytes(&[weapon.enhancement, weapon.traits]);
    out.u8(weapon.reach_m);
    out.u8(weapon.build);
}

pub(crate) fn decode_weapon(input: &mut Reader) -> Result<Weapon, DecodeError> {
    let base_item = input.u16()?;
    let at = input.at();
    let delivery = Delivery::from_index(input.u8()?).ok_or(input.invalid("weapon delivery", at))?;
    let [dice, die, crit_threat, crit_mult, bonus_dice, bonus_die] = input.array()?;
    Ok(Weapon {
        base_item,
        delivery,
        dice,
        die,
        crit_threat,
        crit_mult,
        bonus_dice,
        bonus_die,
        damage_types: input.u16()?,
        attack_bonus: input.i8()?,
        damage_bonus: input.i8()?,
        deflect: input.i8()?,
        proficiency: feat_of(input.u16()?),
        focus: feat_of(input.u16()?),
        specialization: feat_of(input.u16()?),
        versus: read_fixed(input, &Versus::BLANK, Versus::decode, "versus flag")?,
        extras: {
            let mut extras = [None; EXTRAS];
            for extra in &mut extras {
                *extra = read_fixed(input, &Extra::BLANK, Extra::decode, "extra flag")?;
            }
            extras
        },
        massive: Roll::decode(input)?,
        on_hit: {
            let mut on_hit = [None; ON_HITS];
            for one in &mut on_hit {
                *one = read_fixed(input, &OnHit::BLANK, OnHit::decode, "on-hit flag")?;
            }
            on_hit
        },
        mighty: Some(input.u8()?).filter(|most| *most != u8::MAX),
        enhancement: input.u8()?,
        traits: input.u8()?,
        reach_m: input.u8()?,
        build: input.u8()?,
    })
}

/// Standard factions (`repute.2da` rows) combat names.
pub mod factions {
    pub const HOSTILE_1: u8 = 1;
    pub const FRIENDLY_1: u8 = 2;
    pub const HOSTILE_2: u8 = 3;
    pub const FRIENDLY_2: u8 = 4;
    pub const NEUTRAL: u8 = 5;
    pub const INSANE: u8 = 6;
    /// The player's own faction row.
    pub const PLAYER: u8 = 0;
}
