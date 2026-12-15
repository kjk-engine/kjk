//! Levels (I19, `docs/WORLD-STATE.md`): the classes as levels grow them
//! (`classes.2da` and the tables it names), the XP each level asks
//! (`exptable.2da`), and one level taken: what it grants and what it
//! offers to pick (feats, powers, skill ranks, an ability every
//! `levels::ABILITY_EVERY` levels), the picks checked, and the sheet it
//! makes.
//!
//! A level adds the class's hit die, the CON modifier and the Toughness
//! feats' HP (`combat::passive`) to the most HP and its force die to the
//! most FP (what the companions' templates hold: Carth, Mission, T3-M4,
//! Zaalbar, Bastila, Jolee), and moves the base attack bonus, saves and
//! class defence to the class's next row; a feat learnt gives what
//! learning it gives once (`passive::learn`).
//!
//! TSL grants powers with levels besides (`granted_powers`, its level-up's
//! `AddGrantedPowers`): a Jedi base class's lightsaber and Force Forms at
//! Jedi levels from `tsl_grants::FIRST_FORM_LEVEL`, and each prestige
//! class's own powers at its levels.
//!
//! The feat screen lists a level's feats as KOTOR's does, chains of up to
//! three (`Classes::chart`): a feat needing no other, the feat needing
//! only it, and the one needing it and that one (`feat.2da`'s
//! `prereqfeat1`, `prereqfeat2`).

use std::collections::BTreeMap;

use crate::combat::Sheet;
use crate::combat::passive;
use crate::combat::sheet::{Ability, Feats, Powers};
use crate::wire::{DecodeError, Reader, Writer};
use rules::progression::levels;
use rules::progression::tsl_grants;

/// The skills (`skills.2da` rows) a sheet ranks.
pub const SKILLS: usize = 8;

/// A class (`classes.2da` row) as levels grow it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Class {
    pub hit_die: u8,
    pub force_die: u8,
    /// Skill points a level, before intelligence (with the INT modifier as
    /// `Classes::skill_points` counts them, as the level-up screen does).
    pub skill_points: u8,
    /// `primaryabil`: what the game's choice raises at an ability's level
    /// (`levels::ABILITY_EVERY`).
    pub primary: u8,
    /// By class level from 1: base attack bonus, saves (fortitude, reflex,
    /// will), class defence.
    pub bab: Vec<u8>,
    pub saves: Vec<[i8; 3]>,
    pub defence: Vec<i8>,
    /// Feats and powers picked at each class level from 1 (`featgain`,
    /// `classpowergain`).
    pub feat_picks: Vec<u8>,
    pub power_picks: Vec<u8>,
    /// Feats granted at a class level: (level, `feat.2da` row).
    pub granted: Vec<(u8, u16)>,
    /// Feats character creation grants besides (TSL's `<class>_pc_granted`:
    /// the Exile's old soldier's feats), by `feat.2da` row.
    pub pc_granted: Vec<u16>,
    /// Feats it may pick, recommended first.
    pub feats: Vec<u16>,
    /// Powers it may pick: (the total level it may from, `spells.2da`
    /// row), recommended first.
    pub powers: Vec<(u8, u16)>,
    pub class_skills: [bool; SKILLS],
    /// Skills (rows), recommended first.
    pub skill_order: Vec<u8>,
    /// The scores the class recommends (`classes.2da`'s `str` to `cha`),
    /// strength to charisma. Quick creation takes them, and so does the
    /// Recommended button of custom creation. A mod may make them cost more
    /// than creation's points (`creation::makeable`).
    pub recommended: [u8; 6],
}

/// What a feat asks of who picks it (`feat.2da`): feats known, a total
/// level, a base attack bonus, the least score of each ability (in
/// `Ability` order; 0 for none).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Needs {
    pub feats: [Option<u16>; 2],
    pub level: u8,
    pub bab: u8,
    pub abilities: [u8; 6],
}

/// Why a feat or power may not be picked (`Classes::why_not_feat`,
/// `why_not_power`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unpickable {
    /// The class's list does not hold it.
    NotTheClass,
    /// It is known already.
    Known,
    /// It needs this feat (or power) first.
    Needs(u16),
    /// It needs this total level (every class's levels added up).
    Level(u8),
    /// It needs this base attack bonus.
    Bab(u8),
    /// It needs this ability (`Ability` order) at least this score.
    Ability(u8, u8),
}

/// Why a level asked for is not taken (`Classes::taken`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The party has too little XP for the level.
    Experience,
    /// The character may not take a level in this class (`classes.2da`
    /// row).
    Class(u8),
    /// The level's ability point is left unspent, or spent where the level
    /// gives none.
    Ability,
    /// More feats are picked than the level gives (this many).
    Feats(u8),
    /// More powers are picked than the level gives (this many).
    Powers(u8),
    /// A skill (`skills.2da` row) is raised past the most ranks it may have
    /// at the level.
    Ranks { skill: u8, most: u8 },
    /// More skill points are spent than the level gives.
    SkillPoints { spent: u16, had: u16 },
    /// A feat (`feat.2da` row) the character may not pick, and why.
    Feat(u16, Unpickable),
    /// A power (`spells.2da` row) the character may not pick, and why.
    Power(u16, Unpickable),
}

/// One companion's column of `feat.2da`: feats granted at a character level
/// (1 to 254) and feats the companion may never pick (255).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompanionFeats {
    pub granted: Vec<(u8, u16)>,
    pub forbidden: Vec<u16>,
}

/// Classes (by `classes.2da` row), what levels cost, what feats need and
/// which powers each power needs (`spells.2da` `prerequisites`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Classes {
    pub classes: Vec<Class>,
    /// The XP to be level `n + 1` at `n` (`exptable.2da`).
    pub levels: Vec<i32>,
    pub needs: BTreeMap<u16, Needs>,
    /// The powers each power needs, one or two (`23_27`: Force Wave needs
    /// Force Push and Force Whirlwind).
    pub prerequisites: BTreeMap<u16, [Option<u16>; 2]>,
    /// A level's skill points are the class's and the INT modifier whole
    /// (TSL's level-up stats); else their sum over
    /// `levels::K1_POINTS_DIVISOR` (K1's, whose tables give more points).
    pub whole_skill_points: bool,
    /// Levels grant TSL's powers (`granted_powers`).
    pub granted_powers: bool,
    /// The `feat.2da` rows KOTOR 2 lent this game's table (`vfs::lent`). A
    /// class grants one of them at the next level a character takes in it
    /// when the class's level for it has passed (`known_feats`): a
    /// character made before the loan, or from a template, catches up on
    /// the grants it missed.
    pub lent_feats: Vec<u16>,
    /// KOTOR 2's companion columns in `feat.2da`, keyed by `NPC_*` number.
    /// Empty in KOTOR 1.
    pub companions: BTreeMap<u8, CompanionFeats>,
}

/// The Jedi classes (`classes.2da` rows; TSL's `CSWClass::IsJedi`): the
/// three base classes and the six prestige classes.
fn jedi(class: u8) -> bool {
    matches!(class, 3..=5 | 11..=16)
}

/// The Forms each Jedi base class (Guardian, Consular, Sentinel) is granted
/// at Jedi levels from `tsl_grants::FIRST_FORM_LEVEL`, one a level
/// (`spells.2da` rows; TSL's executable's tables).
const BASE_FORMS: [[u16; 4]; 3] = [
    [258, 259, 260, 265],
    [258, 265, 259, 260],
    [258, 260, 265, 259],
];

/// Jedi Weapon Master (`classes.2da` row).
pub const JEDI_WEAPON_MASTER: u8 = 11;

/// TSL's prestige classes (`classes.2da` rows): Jedi Weapon Master, Jedi
/// Master, Jedi Watchman, Sith Marauder, Sith Lord and Sith Assassin.
const PRESTIGE: [u8; 6] = [JEDI_WEAPON_MASTER, 12, 13, 14, 15, 16];

/// The second classes each first class may take (`classes.2da` rows,
/// `Classes::second_classes`): the Jedi Guardian, Consular and Sentinel on
/// a soldier, scout or scoundrel; on the Guardian the Weapon Master and the
/// Marauder, on the Consular the Jedi Master and the Sith Lord, and on the
/// Sentinel the Watchman and the Assassin, as TSL's prestige scripts give
/// each base class its light and its dark prestige class.
const SECOND_CLASSES: [(u8, &[u8]); 6] = [
    (0, &[3, 4, 5]),
    (1, &[3, 4, 5]),
    (2, &[3, 4, 5]),
    (3, &[11, 14]),
    (4, &[12, 15]),
    (5, &[13, 16]),
];

/// What each prestige class (Jedi Master, Watchman, Marauder, Sith Lord,
/// Assassin) is granted at its levels (`spells.2da` rows; TSL's
/// executable's): (class level, power).
const PRESTIGE_POWERS: [(u8, &[(u8, u16)]); 5] = [
    (12, &[(1, 167), (5, 168), (9, 169), (13, 170), (17, 171)]),
    (13, &[(1, 156), (7, 157), (13, 158)]),
    (14, &[(1, 164), (5, 165), (9, 166)]),
    (15, &[(1, 144), (5, 145), (9, 146), (13, 147), (17, 148)]),
    (16, &[(1, 156), (7, 157), (13, 158)]),
];

/// The powers TSL grants a character whose career, the level just taken
/// counted, is `career` (its level-up's `AddGrantedPowers`): for each class
/// it has, a Jedi base class's Form at total Jedi levels from
/// `tsl_grants::FIRST_FORM_LEVEL` (`BASE_FORMS`), a prestige class's powers at the level its last class
/// reached (`PRESTIGE_POWERS`).
pub fn granted_powers(career: &Career) -> Vec<u16> {
    let jedi_levels: u32 = career
        .iter()
        .filter(|(class, _)| jedi(*class))
        .map(|(_, levels)| u32::from(*levels))
        .sum();
    let last = career.last().map_or(0, |(_, levels)| *levels);
    career
        .iter()
        .filter_map(|&(class, _)| match class {
            3..=5 => jedi_levels
                .checked_sub(tsl_grants::FIRST_FORM_LEVEL)
                .and_then(|at| BASE_FORMS[usize::from(class - 3)].get(at as usize))
                .copied(),
            _ => PRESTIGE_POWERS
                .iter()
                .find(|(prestige, _)| *prestige == class)
                .and_then(|(_, powers)| powers.iter().find(|(at, _)| *at == last))
                .map(|(_, power)| *power),
        })
        .collect()
}

/// A character's classes (`classes.2da` rows) and its levels in each, in
/// the order taken.
pub type Career = Vec<(u8, u8)>;

/// The career of a character with no levels taken here: its template's
/// `classes`, the levels its sheet's `level` has past theirs in the last
/// (a companion carried on at a higher level than its template's); with no
/// template classes, `level` in `class`. The sim's level-up and the screen
/// both read it, so the screen offers the level the sim takes.
pub fn untaken(classes: &[(u8, u8)], level: u8, class: u8) -> Career {
    if classes.is_empty() {
        return vec![(class, level)];
    }
    (0..classes.len())
        .filter_map(|at| untaken_class(classes, level, at))
        .collect()
}

/// `untaken`'s class `at` of template `classes`.
pub fn untaken_class(classes: &[(u8, u8)], level: u8, at: usize) -> Option<(u8, u8)> {
    let &(class, levels) = classes.get(at)?;
    if at + 1 < classes.len() {
        return Some((class, levels));
    }
    let held = classes
        .iter()
        .fold(0u8, |sum, (_, levels)| sum.saturating_add(*levels));
    Some((class, levels.saturating_add(level.saturating_sub(held))))
}

/// What a level taken picks: its class, the ability raised (every
/// `levels::ABILITY_EVERY` levels), ranks added by skill, feats and powers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    pub class: u8,
    pub ability: Option<u8>,
    pub skills: [u8; SKILLS],
    pub feats: Vec<u16>,
    pub powers: Vec<u16>,
}

impl Choices {
    /// In a save, or in the message that asks for them.
    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u8(self.class);
        out.u8(self.ability.unwrap_or(u8::MAX));
        out.bytes(&self.skills);
        for rows in [&self.feats, &self.powers] {
            out.u32(rows.len() as u32);
            for row in rows {
                out.u16(*row);
            }
        }
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Choices, DecodeError> {
        let class = input.u8()?;
        let ability = Some(input.u8()?).filter(|ability| *ability != u8::MAX);
        let skills = input.array()?;
        let mut rows = || {
            (0..input.u32()?)
                .map(|_| input.u16())
                .collect::<Result<Vec<_>, _>>()
        };
        let (feats, powers) = (rows()?, rows()?);
        Ok(Choices {
            class,
            ability,
            skills,
            feats,
            powers,
        })
    }
}

/// A build's picks for its levels (a playtest's written plan): skills in
/// the order their ranks are bought, feats and powers in the order they
/// are picked, each before the class's own recommended order (the game's
/// picks, `Classes::auto`); the ability raised at each level that raises
/// one, in turn, past its end the class's primary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub skills: Vec<u8>,
    pub feats: Vec<u16>,
    pub powers: Vec<u16>,
    pub abilities: Vec<u8>,
    /// The points the plan's skills cannot take are kept for a later level
    /// (both games' level-up screens leave them unspent) rather than spent
    /// in the class's order.
    pub bank: bool,
}

/// What a level of a class offers a character: the class level and total
/// level it reaches, feats and powers to pick, and whether an ability
/// rises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer {
    pub class_level: u8,
    pub level: u8,
    pub feats: u8,
    pub powers: u8,
    pub ability: bool,
}

/// What a level of a class may pick: the feats and the powers it may
/// (recommended first) and how many of each.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Picks {
    pub feats: Vec<u16>,
    pub feat_count: u8,
    pub powers: Vec<u16>,
    pub power_count: u8,
    /// The feat chart (`Classes::chart`), by `feat.2da` row.
    pub chart: Vec<[Option<u16>; 3]>,
    /// The chart's feats the character has, with those the level grants.
    pub known: Vec<u16>,
    /// The power chart (`Classes::power_chart`), by `spells.2da` row.
    pub power_chart: Vec<[Option<u16>; 3]>,
    /// The powers the character has.
    pub known_powers: Vec<u16>,
    /// The level's class skills (`class_skills`), as `take` prices them.
    pub class_skills: [bool; SKILLS],
    /// The feats in `feats` that need another feat picked at this same
    /// level first, each with the feats it needs (`unlocked`).
    pub feat_needs: Vec<(u16, Vec<u16>)>,
    /// The powers in `powers` that need another power picked at this same
    /// level first, each with the powers it needs.
    pub power_needs: Vec<(u16, Vec<u16>)>,
}

/// Row `level` (from 1) of a by-level table, its last past its end; 0
/// before the first.
fn at<T: Copy + Default>(table: &[T], level: u8) -> T {
    usize::from(level)
        .checked_sub(1)
        .and_then(|at| table.get(at.min(table.len().saturating_sub(1))).copied())
        .unwrap_or_else(T::default)
}

/// Row `level` (from 1) of a by-level count (feats or powers picked at a
/// level), 0 past its end: a level the table has no row for picks none.
fn count_at(table: &[u8], level: u8) -> u8 {
    usize::from(level)
        .checked_sub(1)
        .and_then(|at| table.get(at))
        .copied()
        .unwrap_or(0)
}

/// What a by-level table gains from row `level - 1` to row `level`.
fn rise<T: Copy + Default + Into<i16>>(table: &[T], level: u8) -> i16 {
    at(table, level).into() - at(table, level - 1).into()
}

impl Classes {
    /// Whether a character of `level` may take another with `xp`.
    pub fn may_level(&self, level: u8, xp: i32) -> bool {
        self.levels
            .get(usize::from(level))
            .is_some_and(|need| xp >= *need)
    }

    /// The XP the level after `level` asks, if there is one.
    pub fn next(&self, level: u8) -> Option<i32> {
        self.levels.get(usize::from(level)).copied()
    }

    /// The level a character of `level` with `xp` reaches: its own, and
    /// each after it the XP is enough for (TSL's
    /// `CSWSCreatureStats::GetPotentialLevel`).
    pub fn potential_level(&self, level: u8, xp: i32) -> u8 {
        let mut reached = level;
        while self.may_level(reached, xp) && reached < u8::MAX {
            reached += 1;
        }
        reached
    }

    /// What a level of `class` offers a character with `sheet` and
    /// `career` (a class it has; any, if it has none yet).
    pub fn offer(&self, sheet: &Sheet, career: &Career, class: u8) -> Option<Offer> {
        let of = self.classes.get(usize::from(class))?;
        let known = career.iter().find(|(c, _)| *c == class).map(|(_, l)| *l);
        if known.is_none() && !career.is_empty() {
            return None;
        }
        let class_level = known.unwrap_or(0).checked_add(1)?;
        let level = sheet.level.checked_add(1)?;
        Some(Offer {
            class_level,
            level,
            feats: count_at(&of.feat_picks, class_level),
            powers: count_at(&of.power_picks, class_level),
            ability: level % levels::ABILITY_EVERY == 0,
        })
    }

    /// The skill points a level of `class` gives a character with `sheet`
    /// raising `ability` (`rules::skill_points`).
    fn skill_points(&self, class: &Class, sheet: &Sheet, ability: Option<u8>) -> u8 {
        let raised = u8::from(ability == Some(Ability::Intelligence as u8));
        let score = sheet.abilities[Ability::Intelligence as usize].saturating_add(raised);
        let intelligence = (i32::from(score) - 10).div_euclid(2);
        rules::skill_points(
            class.skill_points,
            intelligence,
            self.whole_skill_points,
            sheet.level == 0,
            levels::K1_POINTS_DIVISOR,
            levels::LEAST_SKILL_POINTS,
            levels::FIRST_LEVEL_TIMES,
        ) as u8
    }

    /// The most ranks a skill may have at `level`: `levels::RANK_CAP_OVER`
    /// more than the level for a class skill, that over
    /// `levels::CROSS_CLASS_CAP_DIVISOR` for another.
    fn most(class_skill: bool, level: u8) -> u8 {
        let most = level.saturating_add(levels::RANK_CAP_OVER);
        if class_skill {
            most
        } else {
            most / levels::CROSS_CLASS_CAP_DIVISOR
        }
    }

    /// What a rank of a skill costs in skill points, by whether it is a
    /// class skill.
    fn rank_cost(class_skill: bool) -> u8 {
        let [own, other] = levels::SKILL_COST;
        if class_skill { own } else { other }
    }

    /// The class skills of a character with `career` taking a level of
    /// `class` and knowing `feats`. A skill is a class skill when it is one
    /// to `class` or to any class already in the career (or a Class Skill
    /// feat makes it one). Both games' level-ups price a rank and cap the
    /// ranks this way: they ask each of the character's classes in turn,
    /// so a Scoundrel who becomes a Jedi keeps Stealth as a class skill.
    pub fn career_skills(&self, career: &Career, class: &Class, feats: &[u16]) -> [bool; SKILLS] {
        let held = career
            .iter()
            .filter_map(|&(had, _)| self.classes.get(usize::from(had)));
        std::iter::once(class)
            .chain(held)
            .fold([false; SKILLS], |mut skills, of| {
                for (own, class_skill) in skills.iter_mut().zip(class_skills(of, feats)) {
                    *own |= class_skill;
                }
                skills
            })
    }

    fn companion(&self, npc: Option<u8>) -> Option<&CompanionFeats> {
        npc.and_then(|npc| self.companions.get(&npc))
    }

    fn is_forbidden(&self, npc: Option<u8>, feat: u16) -> bool {
        self.companion(npc)
            .is_some_and(|companion| companion.forbidden.contains(&feat))
    }

    /// Whether `feat` may be picked by `grown` (the sheet the level makes,
    /// its ability raised) knowing `known`.
    pub fn may_feat(&self, class: &Class, feat: u16, known: &[u16], grown: &Sheet) -> bool {
        self.may_feat_for(class, feat, known, grown, None)
    }

    /// Why `feat` may not be picked by `grown` knowing `known`, the first
    /// of its asks that fails; `None` when it may.
    pub fn why_not_feat(
        &self,
        class: &Class,
        feat: u16,
        known: &[u16],
        grown: &Sheet,
    ) -> Option<Unpickable> {
        self.why_not_feat_for(class, feat, known, grown, None)
    }

    /// Whether `power` may be picked by a character of total `level` taking
    /// a level of `class` and knowing `known`.
    pub fn may_power(&self, class: &Class, power: u16, known: &[u16], level: u8) -> bool {
        self.why_not_power(class, power, known, level).is_none()
    }

    /// Why `power` may not be picked by a character of total `level` (the
    /// level being taken counted) knowing `known`, the first of its asks
    /// that fails; `None` when it may.
    ///
    /// The level in the class's `spells.2da` column is held to the
    /// character's total level, every class's levels added up, not to its
    /// levels in the class. Both games' level-ups do this
    /// (`CSWCLevelUpStats::HasSpellPrereq`), so a soldier who becomes a Jedi
    /// at level 9 may pick a power of level 9 at their first Jedi level.
    pub fn why_not_power(
        &self,
        class: &Class,
        power: u16,
        known: &[u16],
        level: u8,
    ) -> Option<Unpickable> {
        let from = class
            .powers
            .iter()
            .filter(|(_, row)| *row == power)
            .map(|(from, _)| *from)
            .min();
        match from {
            None => return Some(Unpickable::NotTheClass),
            Some(from) if from > level => return Some(Unpickable::Level(from)),
            Some(_) => {}
        }
        if known.contains(&power) {
            return Some(Unpickable::Known);
        }
        self.prerequisites
            .get(&power)
            .into_iter()
            .flatten()
            .flatten()
            .find(|need| !known.contains(need))
            .map(|need| Unpickable::Needs(*need))
    }

    /// What a level of `class` lets a character with `sheet` and `career`
    /// pick, each feat and power as `take` checks it. A feat or power whose
    /// prerequisite is another pick of the same level is offered too, with
    /// that prerequisite in `feat_needs` or `power_needs` (both games'
    /// level-up screens: Force Whirlwind may be picked once Force Push is).
    pub fn picks(&self, sheet: &Sheet, career: &Career, class: u8) -> Option<Picks> {
        self.picks_for(sheet, career, class, None)
    }

    /// KOTOR's feat chart for `class` and a character knowing `known`, a
    /// row a chain, in `feat.2da` order of its first feat: each feat
    /// needing no other (`prereqfeat1` blank) the class may pick, or one it
    /// grants that is known; after it the last feat needing only it, then
    /// the first needing it and another (the game's own choice where a
    /// table has more), each the class may pick, grants or the character
    /// knows.
    pub fn chart(&self, class: &Class, known: &[u16]) -> Vec<[Option<u16>; 3]> {
        self.chart_for(class, known, None)
    }

    /// KOTOR's power chart (`pwrlvlup`, drawn as the feat chart): `chart`'s
    /// chains over `spells.2da`'s powers the class may ever pick and those
    /// the character knows. A power needing one the chart has no row for
    /// (TSL's Crush Opposition IV, after III) begins a row of its own, so
    /// each power open to it shows.
    ///
    /// Only a power the class may pick begins a row. A known power that the
    /// class's `spells.2da` column closes (-1) gets no row of its own, as in
    /// TSL's level-up screen: Force Sight, Breath Control, the lightsaber and
    /// Force forms and the unnamed meditation rows are left out there even
    /// when the character knows them.
    pub fn power_chart(&self, class: &Class, known: &[u16]) -> Vec<[Option<u16>; 3]> {
        let mut firsts: Vec<u16> = class.powers.iter().map(|(_, power)| *power).collect();
        firsts.sort_unstable();
        firsts.dedup();
        let mut powers: Vec<u16> = firsts.iter().chain(known).copied().collect();
        powers.sort_unstable();
        powers.dedup();
        let needs = |power: u16| self.prerequisites.get(&power).copied().unwrap_or([None; 2]);
        let open = |power: u16| powers.contains(&power);
        let mut rows: Vec<[Option<u16>; 3]> = Vec::new();
        for pass in [true, false] {
            for &first in &firsts {
                let placed = rows.iter().flatten().any(|cell| *cell == Some(first));
                if placed || (pass && needs(first)[0].is_some()) {
                    continue;
                }
                rows.push(chain(first, &powers, needs, open));
            }
        }
        rows
    }

    /// The game's picks for a level of `class` (KOTOR's automatic level
    /// up) by a character with `banked` points left from its levels before:
    /// the class's primary ability, skill ranks in its recommended order
    /// (each as high as it may go before the next), its recommended feats
    /// and powers that may be picked, in order.
    pub fn auto(&self, sheet: &Sheet, career: &Career, class: u8, banked: u8) -> Option<Choices> {
        self.auto_for(sheet, career, class, banked, None)
    }

    /// The picks `plan` makes for a level of `class` (`auto`'s, the plan's
    /// orders first): its ability raised, skill ranks bought with the
    /// level's points and the `banked` ones in the plan's order then the
    /// class's (unless the plan banks what is left), feats and powers in
    /// the plan's order then the class's recommended, each that may be
    /// picked.
    pub fn planned(
        &self,
        sheet: &Sheet,
        career: &Career,
        class: u8,
        plan: &Plan,
        banked: u8,
    ) -> Option<Choices> {
        self.planned_for(sheet, career, class, plan, banked, None)
    }

    /// `choices` with the feats and powers it leaves unpicked, and the
    /// ability point it leaves unspent, taken from the game's picks (for a
    /// level asked without the screen: the harness, Auto Level Up).
    pub fn complete(&self, sheet: &Sheet, career: &Career, choices: &Choices) -> Choices {
        self.complete_for(sheet, career, choices, None)
    }

    /// `sheet` with `ability` (if any) a point higher.
    fn raised(mut sheet: Sheet, ability: Option<u8>) -> Sheet {
        if let Some(score) =
            ability.and_then(|ability| sheet.abilities.get_mut(usize::from(ability)))
        {
            *score = score.saturating_add(1);
        }
        sheet
    }

    /// The sheet with a level of `class` and nothing picked: HP, FP, base
    /// attack bonus, saves, class defence, the level.
    fn grown(sheet: &Sheet, class: &Class, offer: Offer) -> Sheet {
        let now = offer.class_level;
        let mut grown = *sheet;
        grown.level = offer.level;
        let bab = i16::from(grown.bab) + rise(&class.bab, now);
        grown.bab = bab.clamp(0, 255) as u8;
        for (n, save) in grown.saves.iter_mut().enumerate() {
            let column: Vec<i8> = class.saves.iter().map(|saves| saves[n]).collect();
            *save = (i16::from(*save) + rise(&column, now)).clamp(-128, 127) as i8;
        }
        let defence = i16::from(grown.defence) + rise(&class.defence, now);
        grown.defence = defence.clamp(-128, 127) as i8;
        grown
    }

    /// `sheet`, of a character whose career was `from` (its template's
    /// classes; none for a level-0 character), grown to career `to`: the
    /// base attack bonus, saves and class defence of each class's levels in
    /// `to` past `from`'s (`grown`, level by level), and the level `to`
    /// totals. Hit and Force points, feats, powers, skills and abilities stay
    /// as they are: a story restore sets them as they were.
    pub fn grown_to(&self, sheet: &Sheet, from: &Career, to: &Career) -> Sheet {
        let mut out = *sheet;
        for &(class, levels) in to {
            let Some(of) = self.classes.get(usize::from(class)) else {
                continue;
            };
            let had = from
                .iter()
                .find(|(was, _)| *was == class)
                .map_or(0, |(_, levels)| *levels);
            for class_level in had.saturating_add(1)..=levels {
                let offer = Offer {
                    class_level,
                    level: out.level.saturating_add(1),
                    feats: 0,
                    powers: 0,
                    ability: false,
                };
                out = Self::grown(&out, of, offer);
            }
        }
        out.level = to
            .iter()
            .fold(0u8, |sum, (_, levels)| sum.saturating_add(*levels));
        out.weapon_master_level = to
            .iter()
            .find(|(class, _)| *class == JEDI_WEAPON_MASTER)
            .map_or(0, |(_, levels)| *levels);
        out.mastery = crate::combat::sheet::mastery::with_classes(out.mastery, to);
        out.force_levels = Sheet::force_levels_of(to, Some(self));
        out
    }

    /// `sheet` and `career` with the levels in class `from` taken as the
    /// same number of levels in class `to` (the save editor's class change).
    /// The base attack bonus, saves and class defence of `from`'s levels
    /// are replaced by `to`'s. Each level's hit die and force die are
    /// replaced the same way. The feats `from` grants at those levels are
    /// replaced by the feats `to` grants, except a feat another class in the
    /// career also grants. Skills, abilities, powers and picked feats stay
    /// as they are. `None` when the career has no levels in `from`, already
    /// has `to`, or either is not a class.
    pub fn swapped(
        &self,
        sheet: &Sheet,
        career: &Career,
        from: u8,
        to: u8,
    ) -> Option<(Sheet, Career)> {
        let old = self.classes.get(usize::from(from))?;
        let new = self.classes.get(usize::from(to))?;
        let levels = career.iter().find(|(class, _)| *class == from)?.1;
        if career.iter().any(|(class, _)| *class == to) {
            return None;
        }
        let traded = |now: i16, old: i16, new: i16| now - old + new;
        let mut out = *sheet;
        let bab = traded(
            out.bab.into(),
            at(&old.bab, levels).into(),
            at(&new.bab, levels).into(),
        );
        out.bab = bab.clamp(0, 255) as u8;
        for (n, save) in out.saves.iter_mut().enumerate() {
            let of = |class: &Class| at(&class.saves, levels).get(n).copied().unwrap_or(0);
            let moved = traded((*save).into(), of(old).into(), of(new).into());
            *save = moved.clamp(-128, 127) as i8;
        }
        let defence = traded(
            out.defence.into(),
            at(&old.defence, levels).into(),
            at(&new.defence, levels).into(),
        );
        out.defence = defence.clamp(-128, 127) as i8;
        let dice = i32::from(levels);
        let hp = i32::from(out.max_hp) + dice * (i32::from(new.hit_die) - i32::from(old.hit_die));
        out.max_hp = hp.max(1) as u16;
        let fp =
            i32::from(out.max_fp) + dice * (i32::from(new.force_die) - i32::from(old.force_die));
        out.max_fp = fp.max(0) as u16;
        let swapped: Career = career
            .iter()
            .map(|&(class, levels)| (if class == from { to } else { class }, levels))
            .collect();
        let grants = |career: &Career, feat: u16| {
            career.iter().any(|&(class, levels)| {
                self.classes.get(usize::from(class)).is_some_and(|of| {
                    of.granted
                        .iter()
                        .any(|&(at, granted)| granted == feat && at <= levels)
                })
            })
        };
        for &(_, feat) in old.granted.iter().filter(|(at, _)| *at <= levels) {
            if out.feats.has(feat) && !grants(&swapped, feat) {
                out.feats.remove(feat);
                passive::unlearn(&mut out, feat, sheet.level);
            }
        }
        for &(_, feat) in new.granted.iter().filter(|(at, _)| *at <= levels) {
            if !out.feats.has(feat) {
                out.feats.insert(feat);
                passive::learn(&mut out, feat, sheet.level);
            }
        }
        if self.granted_powers {
            for power in granted_powers(&swapped) {
                out.powers.insert(power);
            }
        }
        out.weapon_master_level = swapped
            .iter()
            .find(|(class, _)| *class == JEDI_WEAPON_MASTER)
            .map_or(0, |(_, levels)| *levels);
        out.mastery = crate::combat::sheet::mastery::with_classes(out.mastery, &swapped);
        out.force_levels = Sheet::force_levels_of(&swapped, Some(self));
        Some((out, swapped))
    }

    /// `choices` taken by a character with `sheet`, `career` and `banked`
    /// points left from its levels before: its new sheet and career and the
    /// points it leaves unspent (the level's added to those banked, as
    /// TSL's level-up adds them), or `None` when the picks are not the
    /// level's to make (`taken` tells why).
    pub fn take(
        &self,
        sheet: &Sheet,
        career: &Career,
        choices: &Choices,
        banked: u8,
    ) -> Option<(Sheet, Career, u8)> {
        self.take_for(sheet, career, choices, banked, None)
    }

    /// Why `feat` may not be picked by `grown` knowing `known`, for companion
    /// `npc` (if any).
    pub fn why_not_feat_for(
        &self,
        class: &Class,
        feat: u16,
        known: &[u16],
        grown: &Sheet,
        npc: Option<u8>,
    ) -> Option<Unpickable> {
        let needs = self
            .needs
            .get(&feat)
            .copied()
            .unwrap_or_else(Needs::default);
        if !class.feats.contains(&feat) || self.is_forbidden(npc, feat) {
            return Some(Unpickable::NotTheClass);
        }
        if known.contains(&feat) {
            return Some(Unpickable::Known);
        }
        if let Some(need) = needs
            .feats
            .iter()
            .flatten()
            .find(|need| !known.contains(need))
        {
            return Some(Unpickable::Needs(*need));
        }
        if needs.level > grown.level {
            return Some(Unpickable::Level(needs.level));
        }
        if needs.bab > grown.bab {
            return Some(Unpickable::Bab(needs.bab));
        }
        let short = needs
            .abilities
            .iter()
            .zip(grown.abilities)
            .position(|(least, score)| score < *least);
        short.map(|ability| Unpickable::Ability(ability as u8, needs.abilities[ability]))
    }

    pub fn may_feat_for(
        &self,
        class: &Class,
        feat: u16,
        known: &[u16],
        grown: &Sheet,
        npc: Option<u8>,
    ) -> bool {
        self.why_not_feat_for(class, feat, known, grown, npc)
            .is_none()
    }

    pub fn chart_for(
        &self,
        class: &Class,
        known: &[u16],
        npc: Option<u8>,
    ) -> Vec<[Option<u16>; 3]> {
        let companion = self.companion(npc);
        let forbidden = |feat: u16| companion.is_some_and(|c| c.forbidden.contains(&feat));
        let granted = |feat: u16| {
            class.granted.iter().any(|(_, of)| *of == feat)
                || companion.is_some_and(|c| c.granted.iter().any(|(_, of)| *of == feat))
        };
        let pickable = |feat: u16| class.feats.contains(&feat) && !forbidden(feat);
        let open = |feat: u16| pickable(feat) || granted(feat) || known.contains(&feat);
        let mut feats: Vec<u16> = class
            .feats
            .iter()
            .copied()
            .filter(|&feat| !forbidden(feat))
            .chain(class.granted.iter().map(|(_, feat)| *feat))
            .chain(
                companion
                    .into_iter()
                    .flat_map(|c| c.granted.iter().map(|(_, feat)| *feat)),
            )
            .chain(known.iter().copied())
            .collect();
        feats.sort_unstable();
        feats.dedup();
        let needs = |feat: u16| {
            self.needs
                .get(&feat)
                .map_or([None, None], |needs| needs.feats)
        };
        feats
            .iter()
            .filter(|&&feat| needs(feat)[0].is_none())
            .filter_map(|&first| {
                let row = chain(first, &feats, needs, open);
                let in_class = pickable(first)
                    || (granted(first) && known.contains(&first))
                    || (known.contains(&first)
                        && row[1..]
                            .iter()
                            .flatten()
                            .any(|&later| pickable(later) || granted(later)));
                in_class.then_some(row)
            })
            .collect()
    }

    pub fn picks_for(
        &self,
        sheet: &Sheet,
        career: &Career,
        class: u8,
        npc: Option<u8>,
    ) -> Option<Picks> {
        let offer = self.offer(sheet, career, class)?;
        let of = &self.classes[usize::from(class)];
        let grown = Self::grown(sheet, of, offer);
        let feats = known_feats(
            sheet,
            of,
            offer.class_level,
            offer.level,
            &self.lent_feats,
            self.companion(npc),
        );
        let powers = known_powers(sheet);
        let chart = self.chart_for(of, &feats, npc);
        let power_chart = self.power_chart(of, &powers);
        let known = chart
            .iter()
            .flatten()
            .flatten()
            .copied()
            .filter(|feat| feats.contains(feat))
            .collect();
        let feat_prerequisites = |feat: u16| self.needs.get(&feat).map_or([None; 2], |n| n.feats);
        let (open_feats, feat_needs) =
            unlocked(&of.feats, &feats, feat_prerequisites, |feat, known| {
                self.may_feat_for(of, feat, known, &grown, npc)
            });
        let class_powers: Vec<u16> = of.powers.iter().map(|&(_, power)| power).collect();
        let power_prerequisites =
            |power: u16| self.prerequisites.get(&power).copied().unwrap_or([None; 2]);
        let (open_powers, power_needs) = unlocked(
            &class_powers,
            &powers,
            power_prerequisites,
            |power, known| self.may_power(of, power, known, offer.level),
        );
        Some(Picks {
            feats: open_feats,
            feat_count: offer.feats,
            powers: open_powers,
            power_count: offer.powers,
            chart,
            known,
            power_chart,
            class_skills: self.career_skills(career, of, &feats),
            known_powers: powers,
            feat_needs,
            power_needs,
        })
    }

    pub fn auto_for(
        &self,
        sheet: &Sheet,
        career: &Career,
        class: u8,
        banked: u8,
        npc: Option<u8>,
    ) -> Option<Choices> {
        self.planned_for(sheet, career, class, &Plan::default(), banked, npc)
    }

    pub fn planned_for(
        &self,
        sheet: &Sheet,
        career: &Career,
        class: u8,
        plan: &Plan,
        banked: u8,
        npc: Option<u8>,
    ) -> Option<Choices> {
        let offer = self.offer(sheet, career, class)?;
        let of = &self.classes[usize::from(class)];
        let raises = usize::from(offer.level / levels::ABILITY_EVERY);
        let ability = offer.ability.then(|| {
            raises
                .checked_sub(1)
                .and_then(|at| plan.abilities.get(at))
                .copied()
                .unwrap_or(of.primary)
        });
        let mut skills = [0u8; SKILLS];
        let mut points = banked.saturating_add(self.skill_points(of, sheet, ability));
        let class_order = if plan.bank {
            &[][..]
        } else {
            &of.skill_order[..]
        };
        let mut feats = known_feats(
            sheet,
            of,
            offer.class_level,
            offer.level,
            &self.lent_feats,
            self.companion(npc),
        );
        let class_skills = self.career_skills(career, of, &feats);
        for &skill in plan.skills.iter().chain(class_order) {
            let skill = usize::from(skill);
            let cost = Self::rank_cost(class_skills[skill]);
            let most = Self::most(class_skills[skill], offer.level);
            while points >= cost && sheet.skills[skill] + skills[skill] < most {
                skills[skill] += 1;
                points -= cost;
            }
        }
        let grown = Self::raised(Self::grown(sheet, of, offer), ability);
        let mut picked = Vec::new();
        for &feat in plan.feats.iter().chain(&of.feats) {
            if picked.len() < usize::from(offer.feats)
                && self.may_feat_for(of, feat, &feats, &grown, npc)
            {
                picked.push(feat);
                feats.push(feat);
            }
        }
        let mut powers = known_powers(sheet);
        let mut taught = Vec::new();
        let recommended = of.powers.iter().map(|(_, power)| power);
        for &power in plan.powers.iter().chain(recommended) {
            if taught.len() < usize::from(offer.powers)
                && self.may_power(of, power, &powers, offer.level)
            {
                taught.push(power);
                powers.push(power);
            }
        }
        Some(Choices {
            class,
            ability,
            skills,
            feats: picked,
            powers: taught,
        })
    }

    pub fn complete_for(
        &self,
        sheet: &Sheet,
        career: &Career,
        choices: &Choices,
        npc: Option<u8>,
    ) -> Choices {
        let Some(auto) = self.auto_for(sheet, career, choices.class, 0, npc) else {
            return choices.clone();
        };
        let mut done = choices.clone();
        for (picked, offered) in [
            (&mut done.feats, auto.feats),
            (&mut done.powers, auto.powers),
        ] {
            if picked.is_empty() {
                *picked = offered;
            }
        }
        done.ability = done.ability.or(auto.ability);
        done
    }

    pub fn take_for(
        &self,
        sheet: &Sheet,
        career: &Career,
        choices: &Choices,
        banked: u8,
        npc: Option<u8>,
    ) -> Option<(Sheet, Career, u8)> {
        self.taken_for(sheet, career, choices, banked, npc).ok()
    }

    pub fn taken_for(
        &self,
        sheet: &Sheet,
        career: &Career,
        choices: &Choices,
        banked: u8,
        npc: Option<u8>,
    ) -> Result<(Sheet, Career, u8), Refusal> {
        let offer = self
            .offer(sheet, career, choices.class)
            .ok_or(Refusal::Class(choices.class))?;
        let of = &self.classes[usize::from(choices.class)];
        if choices.ability.is_some() != offer.ability
            || choices.ability.is_some_and(|ability| ability > 5)
        {
            return Err(Refusal::Ability);
        }
        if choices.feats.len() > usize::from(offer.feats) {
            return Err(Refusal::Feats(offer.feats));
        }
        if choices.powers.len() > usize::from(offer.powers) {
            return Err(Refusal::Powers(offer.powers));
        }
        let mut feats = known_feats(
            sheet,
            of,
            offer.class_level,
            offer.level,
            &self.lent_feats,
            self.companion(npc),
        );
        let class_skills = self.career_skills(career, of, &feats);
        let mut spent = 0u32;
        for (skill, &ranks) in choices.skills.iter().enumerate() {
            let cost = u32::from(Self::rank_cost(class_skills[skill]));
            spent += u32::from(ranks) * cost;
            // Only ranks added are held to the cap: a skill already past it
            // (a playtest's `skill` goal, standing in for a build) refuses
            // no level.
            let most = Self::most(class_skills[skill], offer.level);
            if ranks > 0 && sheet.skills[skill].saturating_add(ranks) > most {
                let skill = skill as u8;
                return Err(Refusal::Ranks { skill, most });
            }
        }
        let points = u32::from(banked) + u32::from(self.skill_points(of, sheet, choices.ability));
        let left = points.checked_sub(spent).ok_or(Refusal::SkillPoints {
            spent: spent.min(u32::from(u16::MAX)) as u16,
            had: points.min(u32::from(u16::MAX)) as u16,
        })?;
        let mut grown = Self::raised(Self::grown(sheet, of, offer), choices.ability);
        learn_picks(&choices.feats, &mut feats, |feat, known| {
            self.why_not_feat_for(of, feat, known, &grown, npc)
        })
        .map_err(|(feat, why)| Refusal::Feat(feat, why))?;
        let mut powers = known_powers(sheet);
        learn_picks(&choices.powers, &mut powers, |power, known| {
            self.why_not_power(of, power, known, offer.level)
        })
        .map_err(|(power, why)| Refusal::Power(power, why))?;
        for &feat in &feats {
            if !grown.feats.has(feat) {
                grown.feats.insert(feat);
                passive::learn(&mut grown, feat, sheet.level);
            }
        }
        let hp = i32::from(of.hit_die)
            + grown.modifier(Ability::Constitution)
            + passive::hp_per_level(&grown.feats);
        grown.max_hp = grown.max_hp.saturating_add(hp.max(levels::LEAST_HP) as u16);
        grown.max_fp = grown.max_fp.saturating_add(u16::from(of.force_die));
        for power in &choices.powers {
            grown.powers.insert(*power);
        }
        for (rank, added) in grown.skills.iter_mut().zip(choices.skills) {
            *rank = rank.saturating_add(added);
        }
        let mut career = career.clone();
        match career.iter_mut().find(|(c, _)| *c == choices.class) {
            Some((_, levels)) => *levels = offer.class_level,
            None => career.push((choices.class, 1)),
        }
        if choices.class == JEDI_WEAPON_MASTER {
            grown.weapon_master_level = offer.class_level;
        }
        grown.mastery = crate::combat::sheet::mastery::with_classes(grown.mastery, &career);
        grown.force_levels = Sheet::force_levels_of(&career, Some(self));
        if self.granted_powers {
            for power in granted_powers(&career) {
                grown.powers.insert(power);
            }
        }
        Ok((grown, career, left.min(u32::from(u8::MAX)) as u8))
    }

    pub fn auto_levels_for(
        &self,
        sheet: &Sheet,
        career: &Career,
        class: u8,
        banked: u8,
        levels: u8,
        npc: Option<u8>,
    ) -> Result<(Sheet, Career, u8), (u8, Option<Refusal>)> {
        let had = career
            .iter()
            .find(|(of, _)| *of == class)
            .map_or(0, |(_, levels)| *levels);
        let (mut sheet, mut career, mut banked) = (*sheet, career.clone(), banked);
        for _ in had..levels {
            let choices = self
                .auto_for(&sheet, &career, class, banked, npc)
                .ok_or((sheet.level, None))?;
            (sheet, career, banked) = self
                .taken_for(&sheet, &career, &choices, banked, npc)
                .map_err(|why| (sheet.level, Some(why)))?;
        }
        Ok((sheet, career, banked))
    }

    /// Grants companion `npc` any feat from its `feat.2da` column whose
    /// character level is at or below `sheet.level` and that it lacks.
    pub fn catch_up_companion(&self, sheet: &mut Sheet, npc: u8) {
        let missing = self.companion_missing(npc, sheet.level, |feat| sheet.feats.has(feat));
        for feat in missing {
            sheet.feats.insert(feat);
            passive::learn(sheet, feat, sheet.level);
        }
    }

    /// The feats `catch_up_companion` grants companion `npc` at character
    /// `level`, in its column's order, when `has` says which feats it has.
    pub fn companion_missing(&self, npc: u8, level: u8, has: impl Fn(u16) -> bool) -> Vec<u16> {
        let mut missing = Vec::new();
        for &(at, feat) in self.companion(Some(npc)).map_or(&[][..], |c| &c.granted) {
            if at <= level && !has(feat) && !missing.contains(&feat) {
                missing.push(feat);
            }
        }
        missing
    }

    /// Levels of `class` taken one at a time with the game's own picks for
    /// each (`auto`), by a character with `sheet`, `career` and `banked`
    /// points, until its levels in `class` reach `levels`. The sheet, the
    /// career and the points left unspent, or why a level stopped it: the
    /// total level it stood at and the refusal (`None` when the class
    /// offers no level past it). The save editor and the Debug Mode
    /// terminal's rebuild both level a character so.
    pub fn auto_levels(
        &self,
        sheet: &Sheet,
        career: &Career,
        class: u8,
        banked: u8,
        levels: u8,
    ) -> Result<(Sheet, Career, u8), (u8, Option<Refusal>)> {
        self.auto_levels_for(sheet, career, class, banked, levels, None)
    }

    /// The classes (`classes.2da` rows) a character whose first class is
    /// `first` may take as a second class, as the games' scripts add one
    /// (`AddMultiClass`): in K1, Dantooine's Jedi classes on a soldier,
    /// scout or scoundrel; in TSL the same for a companion trained as a
    /// Jedi, and on a Jedi base class the two prestige classes of its
    /// line, light and dark (`SECOND_CLASSES`). A row this game's table
    /// lacks is left out.
    pub fn second_classes(&self, first: u8) -> Vec<u8> {
        SECOND_CLASSES
            .iter()
            .filter(|(of, _)| *of == first)
            .flat_map(|(_, seconds)| seconds.iter().copied())
            .filter(|second| usize::from(*second) < self.classes.len())
            .collect()
    }

    /// Whether `class` may be a character's first class: every class but
    /// TSL's prestige classes, which are only ever taken on top of a Jedi
    /// base class.
    pub fn may_start(&self, class: u8) -> bool {
        !PRESTIGE.contains(&class) && usize::from(class) < self.classes.len()
    }

    /// The highest level a character may reach (`exptable.2da`'s rows).
    pub fn cap(&self) -> u8 {
        u8::try_from(self.levels.len()).unwrap_or(u8::MAX)
    }

    /// `take`, or why the picks are not the level's to make: a class it has
    /// not, the ability point unspent or spent where the level gives none,
    /// more picks than offered, ranks past the most, skill points
    /// overspent, a feat or power it may not have.
    pub fn taken(
        &self,
        sheet: &Sheet,
        career: &Career,
        choices: &Choices,
        banked: u8,
    ) -> Result<(Sheet, Career, u8), Refusal> {
        self.taken_for(sheet, career, choices, banked, None)
    }

    pub(crate) fn digest_into(&self, out: &mut Writer) {
        out.u32(self.classes.len() as u32);
        for class in &self.classes {
            out.bytes(&[
                class.hit_die,
                class.force_die,
                class.skill_points,
                class.primary,
            ]);
            out.section(&class.bab);
            out.u32(class.saves.len() as u32);
            for saves in &class.saves {
                for save in saves {
                    out.i8(*save);
                }
            }
            out.u32(class.defence.len() as u32);
            for defence in &class.defence {
                out.i8(*defence);
            }
            out.section(&class.feat_picks);
            out.section(&class.power_picks);
            out.u32(class.granted.len() as u32);
            for (level, feat) in &class.granted {
                out.u8(*level);
                out.u16(*feat);
            }
            out.u32(class.feats.len() as u32);
            for feat in &class.feats {
                out.u16(*feat);
            }
            out.u32(class.powers.len() as u32);
            for (from, power) in &class.powers {
                out.u8(*from);
                out.u16(*power);
            }
            out.bytes(&class.class_skills.map(u8::from));
            out.section(&class.skill_order);
            // `recommended` is left out: only a creation reads it, and the
            // character it makes is in the snapshot.
            // Only TSL's tables grant them, so K1's classes keep their digest.
            if !class.pc_granted.is_empty() {
                out.string("pc granted");
                out.u32(class.pc_granted.len() as u32);
                for feat in &class.pc_granted {
                    out.u16(*feat);
                }
            }
        }
        out.u32(self.levels.len() as u32);
        for xp in &self.levels {
            out.u32(*xp as u32);
        }
        out.u32(self.needs.len() as u32);
        for (feat, needs) in &self.needs {
            out.u16(*feat);
            for need in needs.feats {
                out.u16(need.unwrap_or(u16::MAX));
            }
            out.bytes(&[needs.level, needs.bab]);
            out.bytes(&needs.abilities);
        }
        out.u32(self.prerequisites.len() as u32);
        for (power, needs) in &self.prerequisites {
            out.u16(*power);
            for need in needs {
                out.u16(need.unwrap_or(u16::MAX));
            }
        }
        // Only TSL's rules list them, so K1's classes keep their digest.
        if self.whole_skill_points {
            out.string("whole skill points");
        }
        if self.granted_powers {
            out.string("granted powers");
        }
        // Only a table KOTOR 2 lent feats to has them.
        if !self.lent_feats.is_empty() {
            out.string("lent feats");
            out.u32(self.lent_feats.len() as u32);
            for feat in &self.lent_feats {
                out.u16(*feat);
            }
        }
        // Only TSL's feat.2da has companion columns, so K1's classes keep their digest.
        if !self.companions.is_empty() {
            out.string("companions");
            out.u32(self.companions.len() as u32);
            for (npc, companion) in &self.companions {
                out.u8(*npc);
                out.u32(companion.granted.len() as u32);
                for (level, feat) in &companion.granted {
                    out.u8(*level);
                    out.u16(*feat);
                }
                out.u32(companion.forbidden.len() as u32);
                for feat in &companion.forbidden {
                    out.u16(*feat);
                }
            }
        }
    }
}

/// The rows of `offered` a level may pick, in `offered`'s order, and those
/// of them that need another row picked at the same level first, each with
/// the rows it needs. A row is open when `may` allows it knowing `known`
/// and the rows already found open. Those found open are taken as picked
/// for the rows after them, round after round, until no more open.
fn unlocked(
    offered: &[u16],
    known: &[u16],
    prerequisites: impl Fn(u16) -> [Option<u16>; 2],
    may: impl Fn(u16, &[u16]) -> bool,
) -> (Vec<u16>, Vec<(u16, Vec<u16>)>) {
    let mut assumed = known.to_vec();
    loop {
        let more: Vec<u16> = offered
            .iter()
            .copied()
            .filter(|row| !assumed.contains(row) && may(*row, &assumed))
            .collect();
        if more.is_empty() {
            break;
        }
        assumed.extend(more);
    }
    let mut open: Vec<u16> = Vec::new();
    for &row in offered {
        if assumed.contains(&row) && !known.contains(&row) && !open.contains(&row) {
            open.push(row);
        }
    }
    let needs = open
        .iter()
        .filter_map(|&row| {
            let missing: Vec<u16> = prerequisites(row)
                .into_iter()
                .flatten()
                .filter(|need| !known.contains(need))
                .collect();
            (!missing.is_empty()).then_some((row, missing))
        })
        .collect();
    (open, needs)
}

/// Each of `picked` learnt in turn onto `known` when `why_not` has nothing
/// against it, whatever order the picks came in: a pick whose prerequisite
/// is another pick waits until that one is learnt. A pick never allowed is
/// the error, with why.
fn learn_picks(
    picked: &[u16],
    known: &mut Vec<u16>,
    why_not: impl Fn(u16, &[u16]) -> Option<Unpickable>,
) -> Result<(), (u16, Unpickable)> {
    let mut waiting = picked.to_vec();
    while let Some(&first) = waiting.first() {
        match waiting
            .iter()
            .position(|&row| why_not(row, known).is_none())
        {
            Some(at) => known.push(waiting.remove(at)),
            None => {
                let why = why_not(first, known).unwrap_or(Unpickable::Known);
                return Err((first, why));
            }
        }
    }
    Ok(())
}

/// A chart's row that begins with `first`. Every power in the row is
/// `open`. The third power is the first of `rows` that needs `first` and
/// another power. The third power may list `first` as either of its two
/// needs. Plague lists Affliction before Slow, and Master Energy Resistance
/// lists Improved Energy Resistance first.
///
/// The second power is the last of `rows` that needs only `first` and that
/// the third power needs too. When there is no such power, the second is
/// the last of `rows` that needs only `first`. This keeps a mod's row that
/// needs only Force Wound (row 282, after Force Choke's row 9) from taking
/// Force Choke's place before Force Kill, which needs both. The mod's row
/// then begins a row of its own.
fn chain(
    first: u16,
    rows: &[u16],
    needs: impl Fn(u16) -> [Option<u16>; 2],
    open: impl Fn(u16) -> bool,
) -> [Option<u16>; 3] {
    let (needs, open) = (&needs, &open);
    let open_rows = rows.iter().copied().filter(move |&row| open(row));
    let third = open_rows.clone().find(|&row| {
        let need = needs(row);
        need[1].is_some() && need.contains(&Some(first))
    });
    let seconds = open_rows.filter(|&row| needs(row) == [Some(first), None]);
    let leads_on = |row: u16| third.is_some_and(|third| needs(third).contains(&Some(row)));
    let second = seconds
        .clone()
        .rfind(|&row| leads_on(row))
        .or_else(|| seconds.last());
    [Some(first), second, third]
}

/// TSL's "Class Skill" feats by the skill (`skills.2da` row) each makes a
/// class skill of whatever the class, as TSL's executable holds them
/// (`feat.2da`'s `CLASS_SKILL_*` rows; Persuade has none). K1's own table
/// has no such rows. KOTOR 2 lends them to it (`vfs::lent`).
pub const CLASS_SKILL_FEATS: [Option<u16>; SKILLS] = [
    Some(184),
    Some(185),
    Some(188),
    Some(183),
    None,
    Some(186),
    Some(187),
    Some(189),
];

/// Whether `skill` is a class skill to `class` for a character knowing
/// `feats`: the class's own, or one its Class Skill feat makes one
/// (TSL's skills screen asks the feat first).
pub fn class_skill(class: &Class, feats: &[u16], skill: usize) -> bool {
    class.class_skills[skill] || CLASS_SKILL_FEATS[skill].is_some_and(|feat| feats.contains(&feat))
}

/// Each skill's `class_skill` for `class` and `feats`.
pub fn class_skills(class: &Class, feats: &[u16]) -> [bool; SKILLS] {
    std::array::from_fn(|skill| class_skill(class, feats, skill))
}

/// The feats a sheet knows, with those the class grants at `class_level`,
/// of the `lent` rows (`Classes::lent_feats`), those it grants at a level
/// below it that the sheet lacks, and any feat the companion column grants
/// at or below character `level`.
fn known_feats(
    sheet: &Sheet,
    class: &Class,
    class_level: u8,
    level: u8,
    lent: &[u16],
    companion: Option<&CompanionFeats>,
) -> Vec<u16> {
    let mut feats: Vec<u16> = (0..Feats::ROWS)
        .filter(|feat| sheet.feats.has(*feat))
        .collect();
    for &(at, feat) in &class.granted {
        let due = at == class_level || (at < class_level && lent.contains(&feat));
        if due && !feats.contains(&feat) {
            feats.push(feat);
        }
    }
    if let Some(companion) = companion {
        for &(at, feat) in &companion.granted {
            if at <= level && !feats.contains(&feat) {
                feats.push(feat);
            }
        }
    }
    feats
}

fn known_powers(sheet: &Sheet) -> Vec<u16> {
    (0..Powers::ROWS)
        .filter(|power| sheet.powers.has(*power))
        .collect()
}
