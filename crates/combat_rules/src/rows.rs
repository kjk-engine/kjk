//! Core KOTOR table rows, feat/power bitsets, game selector, ability and
//! weapon delivery types shared by `sim` and `combat_rtwp`.

use sim_core::wire::{ByteReader, DecodeError, Writer};

/// The game whose rules a combat calculation follows where K1 and TSL differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Game {
    #[default]
    K1,
    Tsl,
}

impl Game {
    /// From a module's game name (`k1`, `tsl`).
    #[inline]
    pub fn named(name: &str) -> Game {
        if name.eq_ignore_ascii_case("tsl") {
            Game::Tsl
        } else {
            Game::K1
        }
    }

    /// From the Sim ABI v7 game byte (`0` K1, `1` TSL).
    #[inline]
    pub const fn from_abi(game: u8) -> Game {
        if game == 1 { Game::Tsl } else { Game::K1 }
    }
}

/// A set of 2DA rows (`feat.2da`, `spells.2da`) as bits: row `n` is bit
/// `n % 64` of word `n / 64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rows<const WORDS: usize>(pub [u64; WORDS]);

impl<const WORDS: usize> Default for Rows<WORDS> {
    #[inline]
    fn default() -> Self {
        Rows([0; WORDS])
    }
}

impl<const WORDS: usize> Rows<WORDS> {
    #[inline]
    pub fn with(mut self, row: u16) -> Self {
        self.insert(row);
        self
    }

    /// How many rows the set can hold.
    pub const ROWS: u16 = (WORDS * 64) as u16;

    /// Adds `row`; a row past the set's end is dropped.
    #[inline]
    pub fn insert(&mut self, row: u16) {
        if let Some(word) = self.0.get_mut(usize::from(row / 64)) {
            *word |= 1 << (row % 64);
        }
    }

    /// Takes `row` out; one past the set's end is not in it.
    #[inline]
    pub fn remove(&mut self, row: u16) {
        if let Some(word) = self.0.get_mut(usize::from(row / 64)) {
            *word &= !(1 << (row % 64));
        }
    }

    #[inline]
    pub fn has(&self, row: u16) -> bool {
        self.0
            .get(usize::from(row / 64))
            .is_some_and(|word| word & (1 << (row % 64)) != 0)
    }

    /// The rows in the set, lowest first.
    #[inline]
    pub fn rows(&self) -> impl Iterator<Item = u16> + '_ {
        // Only the bits that are set are visited. A step asks for a
        // character's best row of a power several times, and most sets hold
        // a few rows of the 512.
        self.0.iter().enumerate().flat_map(|(at, word)| {
            let mut left = *word;
            std::iter::from_fn(move || {
                let bit = left.trailing_zeros();
                left &= left.checked_sub(1)?;
                Some((at * 64) as u16 + bit as u16)
            })
        })
    }

    /// Rebuilds the set by mapping each row through `map`, dropping unmapped rows.
    pub fn remap(self, mut map: impl FnMut(u16) -> Option<u16>) -> Self {
        let mut out = Self::default();
        for row in self.rows() {
            if let Some(new_row) = map(row) {
                out.insert(new_row);
            }
        }
        out
    }

    /// How many of `rows` are in the set (a feat line's tier by count).
    #[inline]
    pub fn count(&self, rows: &[u16]) -> u8 {
        rows.iter().filter(|row| self.has(**row)).count() as u8
    }

    /// Writes the set's first `words` words.
    pub fn encode_words(&self, out: &mut Writer, words: usize) {
        for word in self.0.iter().take(words) {
            out.u64(*word);
        }
    }

    /// Reads what `encode_words` wrote, the words past them empty.
    pub fn decode_words(input: &mut ByteReader, words: usize) -> Result<Self, DecodeError> {
        let mut rows = Self::default();
        for word in rows.0.iter_mut().take(words) {
            *word = input.u64()?;
        }
        Ok(rows)
    }
}

/// The `spells.2da` rows a character knows: 512 of them, room for TSL's 282
/// rows and the rows mods add.
pub type Powers = Rows<8>;
/// The `feat.2da` rows a character knows: 512 of them, room for TSL's 245
/// rows and the rows mods add.
pub type Feats = Rows<8>;

/// The highest tier of `line` a feat set holds, from 1; 0 for none. KOTOR 2
/// grants some lines' later tiers at class levels whatever the tiers before
/// them (a Scout's Targeting III at level 9), so a line's rule reads its
/// highest tier, not how many of its rows are held.
#[inline]
pub fn best_tier(feats: &Feats, line: &[u16]) -> usize {
    line.iter()
        .rposition(|row| feats.has(*row))
        .map_or(0, |at| at + 1)
}

/// How many rows of `line` a feat set holds, as `i32`.
#[inline]
pub fn count_tier(feats: &Feats, line: &[u16]) -> i32 {
    i32::from(feats.count(line))
}

/// `values`' entry for the highest tier of `line` held (`best_tier`), or `none`
/// without one.
#[inline]
pub fn by_tier<T: Copy>(feats: &Feats, line: &[u16], values: &[T], none: T) -> T {
    best_tier(feats, line)
        .checked_sub(1)
        .and_then(|at| values.get(at).copied())
        .unwrap_or(none)
}

/// `values`' entry for a 1-based `rank` (`0` returns `none`, ranks past the
/// end clamp to the last entry when `values` is non-empty).
#[inline]
pub fn by_rank<T: Copy>(rank: u8, values: &[T], none: T) -> T {
    let Some(idx) = usize::from(rank).checked_sub(1) else {
        return none;
    };
    if values.is_empty() {
        none
    } else {
        values[idx.min(values.len() - 1)]
    }
}

/// Skills (`skills.2da` rows), as `Sheet::skills` holds their ranks.
pub mod skills {
    pub const COMPUTER_USE: usize = 0;
    pub const DEMOLITIONS: usize = 1;
    pub const STEALTH: usize = 2;
    pub const AWARENESS: usize = 3;
    pub const PERSUADE: usize = 4;
    pub const REPAIR: usize = 5;
    pub const SECURITY: usize = 6;
    pub const TREAT_INJURY: usize = 7;
}

/// Feat rows (`feat.2da`) combat and the skills read.
pub mod feats {
    pub const TWO_WEAPON_FIGHTING: [u16; 3] = [3, 9, 85];
    /// TSL's Superior Two-Weapon Fighting I to III (the Weapon Master's
    /// and the Marauder's).
    pub const SUPERIOR_TWO_WEAPON: [u16; 3] = [159, 160, 161];
    pub const CRITICAL_STRIKE: [u16; 3] = [8, 19, 81];
    pub const FLURRY: [u16; 2] = [11, 91];
    /// Master Flurry (`WHIRLWIND_ATTACK`), Flurry's third line.
    pub const MASTER_FLURRY: u16 = 53;
    pub const FLURRY_RANKS: [u16; 3] = [11, 91, 53];
    /// Force Camouflage (KOTOR 1 row 97, cut in KOTOR 2).
    pub const FORCE_CAMOUFLAGE: u16 = 97;
    pub const POWER_ATTACK: [u16; 3] = [28, 17, 83];
    pub const POWER_BLAST: [u16; 3] = [29, 18, 82];
    pub const RAPID_SHOT: [u16; 3] = [30, 92, 26];
    pub const SNIPER_SHOT: [u16; 3] = [31, 20, 77];
    /// TSL's HK droids' Shield Breaker.
    pub const SHIELD_BREAKER: u16 = 220;
    /// TSL's G0-T0's Mine Immunity and Mira's Point Guard
    /// (`world::traps::immune`).
    pub const MINE_IMMUNITY: u16 = 238;
    pub const POINT_GUARD: u16 = 239;
    pub const JEDI_DEFENSE: [u16; 3] = [55, 1, 24];
    pub const DUELING: [u16; 3] = [113, 114, 115];
    pub const FORCE_JUMP: [u16; 3] = [101, 102, 103];
    pub const UNCANNY_DODGE: [u16; 2] = [56, 57];
    pub const SNEAK_ATTACK: [u16; 10] = [60, 61, 62, 63, 64, 65, 66, 67, 68, 69];
    /// Toughness and Master Toughness: +1 HP a level each, retroactive.
    pub const TOUGHNESS: [u16; 2] = [84, 124];
    pub const IMPROVED_TOUGHNESS: u16 = 123;
    /// Wookiee Toughness I to III (TSL's second and third).
    pub const WOOKIEE_TOUGHNESS: [u16; 3] = [95, 224, 225];
    pub const CONDITIONING: [u16; 3] = [13, 21, 22];
    pub const FORCE_SENSITIVE: u16 = 116;
    /// Caution, Empathy and Gear Head (each tier replaces the last) and
    /// Perceptive (`XXXX_` in K1's table), what each tier adds
    /// (`rules::feats::skills::LINE_PER_TIER`), with the skills they raise.
    pub const SKILL_LINES: [(&[u16], i32, &[usize]); 4] = {
        use super::skills::*;
        let [caution, empathy, gear_head, perceptive] = rules::feats::skills::LINE_PER_TIER;
        [
            (&[7, 117, 118], caution, &[DEMOLITIONS, STEALTH]),
            (
                &[10, 121, 122],
                empathy,
                &[PERSUADE, AWARENESS, TREAT_INJURY],
            ),
            (
                &[12, 119, 120],
                gear_head,
                &[REPAIR, SECURITY, COMPUTER_USE],
            ),
            (&[27], perceptive, &[STEALTH, AWARENESS]),
        ]
    };
    /// Skill Focus (`XXXX_` in K1's table): `rules::feats::skills::SKILL_FOCUS`
    /// to its skill.
    pub const SKILL_FOCUS: [(u16, usize); 8] = {
        use super::skills::*;
        [
            (58, COMPUTER_USE),
            (70, DEMOLITIONS),
            (71, STEALTH),
            (72, AWARENESS),
            (73, PERSUADE),
            (74, REPAIR),
            (75, SECURITY),
            (76, TREAT_INJURY),
        ]
    };
    /// The armour and weapon proficiencies Proficiency All stands for.
    pub const PROFICIENCIES: [u16; 10] = [4, 5, 6, 39, 40, 41, 42, 43, 44, 45];
    pub const WEAPON_FOCUS_BLASTER: u16 = 32;
    pub const WEAPON_FOCUS_BLASTER_RIFLE: u16 = 33;
    pub const WEAPON_FOCUS_HEAVY_WEAPONS: u16 = 35;
    pub const WEAPON_FOCUS_LIGHTSABER: u16 = 36;
    pub const WEAPON_FOCUS_MELEE: u16 = 37;
    pub const PROFICIENCY_BLASTER: u16 = 39;
    pub const PROFICIENCY_BLASTER_RIFLE: u16 = 40;
    pub const PROFICIENCY_HEAVY_WEAPONS: u16 = 42;
    pub const PROFICIENCY_LIGHTSABER: u16 = 43;
    pub const PROFICIENCY_MELEE: u16 = 44;
    pub const WEAPON_SPEC_BLASTER: u16 = 46;
    pub const WEAPON_SPEC_BLASTER_RIFLE: u16 = 47;
    pub const WEAPON_SPEC_HEAVY_WEAPONS: u16 = 49;
    pub const WEAPON_SPEC_LIGHTSABER: u16 = 50;
    pub const WEAPON_SPEC_MELEE: u16 = 51;
    pub const PROFICIENCY_ALL: u16 = 93;
    /// Force Focus, Advanced, Mastery, and what each adds to the powers' DC.
    pub const FORCE_FOCUS: [u16; 3] = [88, 89, 90];
    pub const FORCE_FOCUS_DC: [i32; 3] = rules::feats::force_focus::DC;
    pub const FORCE_IMMUNITY_FEAR: u16 = 98;
    pub const FORCE_IMMUNITY_STUN: u16 = 99;
    pub const FORCE_IMMUNITY_PARALYSIS: u16 = 100;
    /// How many rows KOTOR 1's own `feat.2da` has. KOTOR 2's feats lent to
    /// KOTOR 1 (`vfs::lent`) come after them, by their KOTOR 2 numbers.
    pub const K1_FEAT_ROWS: u16 = EVASION;
    // KOTOR 2's feats, which KOTOR 1 gets lent (`vfs::lent`). A Scout and
    // a Jedi are granted some tiers at class levels without the tiers
    // before them, so each line's rule reads the highest tier held
    // (`best_tier`).
    pub const EVASION: u16 = 125;
    /// Targeting I to VIII.
    pub const TARGETING: [u16; 8] = [126, 127, 128, 129, 130, 131, 132, 133];
    /// Close Combat and Improved Close Combat.
    pub const CLOSE_COMBAT: [u16; 2] = [139, 140];
    /// Regenerate Force Points (`force::REGENERATE_FEAT`) and Regenerate
    /// Vitality Points.
    pub const REGENERATE_FORCE_POINTS: u16 = 143;
    /// Sith Marauder Ignore Pain I to III (`rules::feats::damage_reduction`).
    pub const IGNORE_PAIN: [u16; 3] = [150, 151, 152];
    /// Sith Marauder Increase Combat Damage I to III.
    pub const INCREASE_COMBAT_DAMAGE: [u16; 3] = [153, 154, 155];
    /// Weapon Master and Sith Marauder Superior Weapon Focus: Lightsaber I to III.
    pub const SUPERIOR_WEAPON_FOCUS_LIGHTSABER: [u16; 3] = [156, 157, 158];
    /// Jedi Weapon Master Deflect.
    pub const DEFLECT: u16 = 168;
    /// Jedi Weapon Master Inner Strength I to III (`rules::feats::damage_reduction`).
    pub const INNER_STRENGTH: [u16; 3] = [169, 170, 171];
    /// Jedi Weapon Master Increase Melee Damage I to III.
    pub const INCREASE_MELEE_DAMAGE: [u16; 3] = [172, 173, 174];
    pub const REGENERATE_VITALITY_POINTS: u16 = 196;
    pub const DROID_INTERFACE: u16 = 182;
    /// Dual Strike, Improved and Master.
    pub const DUAL_STRIKE: [u16; 3] = [190, 191, 192];
    pub const FINESSE_LIGHTSABERS: u16 = 193;
    pub const FINESSE_MELEE_WEAPONS: u16 = 194;
    pub const STEALTH_RUN: u16 = 197;
    pub const PERSONAL_CLOAKING_SHIELD: u16 = 201;
    pub const MENTOR: u16 = 202;
    pub const IMPLANT_SWITCHING: u16 = 203;
    /// KOTOR 2 player background feat (`rules::feats::war_veteran`).
    pub const WAR_VETERAN: u16 = 206;
    /// Echani Strike I to III (Handmaiden).
    pub const ECHANI_STRIKE: [u16; 3] = [209, 210, 211];
    /// Unarmed Specialist I to VIII.
    pub const UNARMED_SPECIALIST: [u16; 8] = [212, 213, 214, 215, 216, 217, 218, 219];
    /// Repulsor, Electrical and Gravitonic Strike (Bao-Dur).
    pub const REPULSOR_STRIKE: [u16; 3] = [221, 222, 223];
    /// Assassin Protocols I to III (HK-47).
    pub const ASSASSIN_PROTOCOLS: [u16; 3] = [228, 229, 230];
    /// Wookiee Rage I to III (Rage, Fury, Frenzy).
    pub const WOOKIEE_RAGE: [u16; 3] = [231, 232, 233];
    pub const DROID_TRICK: u16 = 234;
    pub const SCRAMBLE_DROID: u16 = 235;
    /// Precise Shot I to V (KOTOR 2's rows in use; its unused `XXX` rows
    /// of the same names are left alone).
    pub const PRECISE_SHOT: [u16; 5] = [240, 241, 242, 243, 244];
}

/// Abilities, in `ABILITY_*` order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ability {
    Strength = 0,
    Dexterity = 1,
    Constitution = 2,
    Intelligence = 3,
    Wisdom = 4,
    Charisma = 5,
}

impl Ability {
    /// In `ABILITY_*` order: an ability by its number.
    pub const ALL: [Ability; 6] = [
        Ability::Strength,
        Ability::Dexterity,
        Ability::Constitution,
        Ability::Intelligence,
        Ability::Wisdom,
        Ability::Charisma,
    ];
}

/// How a weapon delivers its hits: the JA weapon or move set it takes
/// (I22 section 7), from its base item (`baseitems.2da` row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Fists (no weapon).
    Unarmed,
    /// The stun baton's short trace.
    Baton,
    /// Swords, vibroblades and staves: the saber move tables (C9).
    Melee,
    /// A lightsaber: single, double-bladed (staff) or short.
    Saber(SaberShape),
    /// A JA blaster: which one, by its cadence and bolt.
    Blaster(Blaster),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaberShape {
    Single,
    Staff,
    Short,
}

/// The JA weapon a KOTOR ranged base item fires as (I22 section 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blaster {
    /// Pistols (Bryar): alternate fire charged.
    Pistol,
    /// Rifles and carbines (E-11).
    Rifle,
    /// Repeating blasters.
    Repeater,
    Bowcaster,
    /// Disruptors: hitscan.
    Disruptor,
    /// Ion weapons (DEMP2): not deflectable.
    Ion,
    /// Sonic weapons: the flechette's spread.
    Sonic,
}

/// The `baseitems.2da` columns that say how a weapon delivers its hits
/// (`Delivery::of_columns`), each `None` where the row's cell is empty.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WeaponColumns {
    /// `weaponwield`: 1 a stun baton, 2 a one-handed blade, 3 a two-handed
    /// or double-bladed one, 4 a pistol, 5 a rifle, 6 a heavy weapon.
    pub wield: Option<i64>,
    /// `weapontype`: the kind of damage it deals.
    pub kind: Option<i64>,
    /// `damageflags`: its damage types (`damage_types`).
    pub damage: Option<i64>,
    /// `weaponsize`.
    pub size: Option<i64>,
    /// `rangedweapon` set: it fires.
    pub ranged: bool,
    /// `ammunitiontype`: its `ammunitiontypes.2da` row, the bolt it fires.
    pub ammunition: Option<i64>,
}

impl WeaponColumns {
    /// The columns of one `baseitems.2da` row, each cell read by `int` (a
    /// column's name to its number, `None` for an empty cell).
    pub fn read(mut int: impl FnMut(&str) -> Option<i64>) -> WeaponColumns {
        WeaponColumns {
            wield: int("weaponwield"),
            kind: int("weapontype"),
            damage: int("damageflags"),
            size: int("weaponsize"),
            ranged: int("rangedweapon").is_some_and(|ranged| ranged != 0),
            ammunition: int("ammunitiontype"),
        }
    }
}

/// The `baseitems.2da` rows of the melee weapons held in both hands
/// (`weaponwield` 3 in K1 and TSL): the quarterstaff, the double-bladed
/// sword and vibro double blade, the gaffi stick, the Wookiee warblade,
/// and TSL's force pike.
pub const TWO_HANDED_MELEE: [u16; 6] = [0, 6, 7, 78, 79, 93];

impl Delivery {
    /// The delivery of a `baseitems.2da` row (the rows K1 and TSL share for
    /// weapons); `None` for a row that is not a weapon combat knows.
    pub fn of_base_item(row: u16) -> Option<Delivery> {
        use Blaster::*;
        Some(match row {
            1 => Delivery::Baton,
            // 81..=83: a creature's claws, bite and gore (`Creature_Item_*`):
            // a beast fights in melee, as KOTOR's creature weapons strike.
            0 | 2..=7 | 78..=83 => Delivery::Melee,
            8 => Delivery::Saber(SaberShape::Single),
            9 => Delivery::Saber(SaberShape::Staff),
            10 => Delivery::Saber(SaberShape::Short),
            12..=14 => Delivery::Blaster(Pistol),
            15 | 18 => Delivery::Blaster(Ion),
            16 | 21 => Delivery::Blaster(Disruptor),
            17 | 22 => Delivery::Blaster(Sonic),
            19 => Delivery::Blaster(Bowcaster),
            20 | 77 => Delivery::Blaster(Rifle),
            23 | 24 => Delivery::Blaster(Repeater),
            _ => return None,
        })
    }

    /// The delivery of `baseitems.2da` row `row` with `columns`: by the
    /// rows the games share (`of_base_item`), else by its columns
    /// (`of_columns`).
    pub fn of_row(row: u16, columns: &WeaponColumns) -> Option<Delivery> {
        Delivery::of_base_item(row).or_else(|| Delivery::of_columns(columns))
    }

    /// The delivery of a `baseitems.2da` row read from its columns, for a
    /// row `of_base_item` does not know: a row a mod adds (K2CP's mining
    /// lasers), or one the table leaves out (TSL's force pike). The
    /// executables know a weapon by these columns, not by its row's number,
    /// so a mod's new row fights as its columns say. On the rows the games
    /// share, this reading gives what `of_base_item` gives. `None` for a
    /// row that is no weapon.
    pub fn of_columns(row: &WeaponColumns) -> Option<Delivery> {
        use Blaster::*;
        if row.ranged {
            // `weaponwield` 6 is a heavy weapon; otherwise the bolt
            // (`ammunitiontypes.2da`) says the kind, and an ordinary blaster
            // bolt fires as a pistol or, held in both hands (`weaponwield`
            // 5), a rifle.
            return Some(Delivery::Blaster(match (row.wield, row.ammunition) {
                (Some(6), _) => Repeater,
                (_, Some(2)) => Ion,
                (_, Some(3)) => Disruptor,
                (_, Some(4)) => Sonic,
                (_, Some(5)) => Bowcaster,
                (Some(5), _) => Rifle,
                _ => Pistol,
            }));
        }
        let energy = row.damage.is_some_and(|flags| {
            u16::try_from(flags).is_ok_and(|flags| flags & damage_types::ENERGY != 0)
        });
        Some(match row.wield {
            Some(1) => Delivery::Baton,
            // A blade of energy damage is a lightsaber: `weaponwield` 3 a
            // double-bladed one, `weaponsize` 2 or less a short one.
            Some(3) if energy => Delivery::Saber(SaberShape::Staff),
            Some(2) if energy && row.size.is_some_and(|size| size <= 2) => {
                Delivery::Saber(SaberShape::Short)
            }
            Some(2) if energy => Delivery::Saber(SaberShape::Single),
            Some(2 | 3) => Delivery::Melee,
            // A creature's weapon has a damage type but no wield: it strikes
            // in melee, as KOTOR's creature weapons do.
            None if row.kind.is_some() => Delivery::Melee,
            _ => return None,
        })
    }

    #[inline]
    pub fn ranged(self) -> bool {
        matches!(self, Delivery::Blaster(_))
    }

    #[inline]
    pub fn is_saber(self) -> bool {
        matches!(self, Delivery::Saber(_))
    }

    #[inline]
    pub fn index(self) -> u8 {
        match self {
            Delivery::Unarmed => 0,
            Delivery::Baton => 1,
            Delivery::Melee => 2,
            Delivery::Saber(SaberShape::Single) => 3,
            Delivery::Saber(SaberShape::Staff) => 4,
            Delivery::Saber(SaberShape::Short) => 5,
            Delivery::Blaster(Blaster::Pistol) => 6,
            Delivery::Blaster(Blaster::Rifle) => 7,
            Delivery::Blaster(Blaster::Repeater) => 8,
            Delivery::Blaster(Blaster::Bowcaster) => 9,
            Delivery::Blaster(Blaster::Disruptor) => 10,
            Delivery::Blaster(Blaster::Ion) => 11,
            Delivery::Blaster(Blaster::Sonic) => 12,
        }
    }

    #[inline]
    pub fn from_index(index: u8) -> Option<Delivery> {
        use Blaster::*;
        Some(match index {
            0 => Delivery::Unarmed,
            1 => Delivery::Baton,
            2 => Delivery::Melee,
            3 => Delivery::Saber(SaberShape::Single),
            4 => Delivery::Saber(SaberShape::Staff),
            5 => Delivery::Saber(SaberShape::Short),
            6 => Delivery::Blaster(Pistol),
            7 => Delivery::Blaster(Rifle),
            8 => Delivery::Blaster(Repeater),
            9 => Delivery::Blaster(Bowcaster),
            10 => Delivery::Blaster(Disruptor),
            11 => Delivery::Blaster(Ion),
            12 => Delivery::Blaster(Sonic),
            _ => return None,
        })
    }
}

/// Damage types, as `baseitems.2da`'s `damageflags` bits.
pub mod damage_types {
    pub const BLUDGEONING: u16 = 1;
    pub const PIERCING: u16 = 2;
    pub const SLASHING: u16 = 4;
    pub const SONIC: u16 = 1024;
    pub const ION: u16 = 2048;
    pub const ENERGY: u16 = 4096;
}

/// KOTOR's damage types: `iprp_damagetype.2da`'s rows, whose `damageflags`
/// bit is `1 << row` (bludgeoning 0, piercing 1, slashing 2, universal 3,
/// acid 4, cold 5, light side 6, electrical 7, fire 8, dark side 9, sonic
/// 10, ion 11, energy 12).
pub const DAMAGE_TYPES: usize = 13;

/// Damage type rows by name (`DAMAGE_TYPES`).
pub mod type_rows {
    pub const BLUDGEONING: u8 = 0;
    pub const PIERCING: u8 = 1;
    pub const SLASHING: u8 = 2;
    pub const COLD: u8 = 5;
    pub const ELECTRICAL: u8 = 7;
    pub const FIRE: u8 = 8;
    pub const SONIC: u8 = 10;
    pub const ION: u8 = 11;
    pub const ENERGY: u8 = 12;
}

/// How a weapon is held, from its base item (`baseitems.2da`), as bits:
/// what Dueling and two-weapon fighting ask.
pub mod build {
    /// `weaponwield` 1, 2 or 4: a baton, a one-handed blade, a pistol.
    pub const ONE_HANDED: u8 = 1;
    /// `weaponsize` 2 or less: balanced in the off hand.
    pub const SMALL: u8 = 2;
    /// `weaponwield` 3: fought with as two weapons, the weapon being its
    /// own balanced off-hand weapon. Both games' attack rolls treat every
    /// such weapon this way. These are the double-bladed sword, vibroblade
    /// and lightsaber, the quarterstaff, the gaffi stick, the Wookiee
    /// warblade and TSL's force pike.
    pub const DOUBLE: u8 = 4;

    /// The bits of a `baseitems.2da` row's `weaponwield` and `weaponsize`.
    #[inline]
    pub fn of(wield: Option<i64>, size: Option<i64>) -> u8 {
        let mut bits = 0;
        if matches!(wield, Some(1 | 2 | 4)) {
            bits |= ONE_HANDED;
        }
        if wield == Some(3) {
            bits |= DOUBLE;
        }
        if size.is_some_and(|size| (1..=2).contains(&size)) {
            bits |= SMALL;
        }
        bits
    }
}
