//! Shared damage pipeline data types (`Source`, `Blow`, `Outcome`, `Visual`,
//! `FriendlyFire`, `Relation`, `PreResolved`, `Second`, `Assessed`, `Resolved`, `Taken`).

use sim_core::SimId;
use sim_core::hooks::{SourceKind, StatusRequest};
use sim_core::wire::{ByteReader, DecodeError, Writer};

use crate::combat::ROUND_MS;
use crate::combat::fighter::Fighter;
use crate::combat::force;
use crate::combat::forms;
use crate::combat::gear::{Caps, Roll, immunity};
use crate::combat::items;
use crate::combat::passive::{self, Game};
use crate::combat::sheet::{Ability, Delivery, Sheet, Weapon, feats, flags, type_rows};
use crate::location::Location;
use crate::object::{self, Side, Standing};

/// Sentinel damage type row meaning the weapon's own damage type.
pub const OWN_TYPE: u8 = u8::MAX;

/// A die of `sides` (1 to `sides`), whole points.
pub type Die<'a> = &'a mut dyn FnMut(u8) -> i64;

#[inline]
fn dice(count: u8, sides: u8, die: Die<'_>) -> i64 {
    (0..count).map(|_| die(sides.max(1))).sum()
}

#[inline]
fn rolled(roll: Roll, die: Die<'_>) -> i64 {
    dice(roll.dice, roll.die, die) + i64::from(roll.bonus)
}

#[inline]
fn strength(sheet: &Sheet, weapon: &Weapon) -> i64 {
    if weapon.delivery.ranged() {
        0
    } else {
        i64::from(sheet.modifier(Ability::Strength))
    }
}

/// The attacker's attack bonus with `weapon` (whole points).
#[inline]
pub fn attack_bonus(sheet: &Sheet, weapon: &Weapon, game: Game) -> i32 {
    attack_bonus_with_rules(sheet, weapon, game, &rules::DEFAULTS)
}

/// [`attack_bonus`] reading a live [`rules::RuleBook`].
#[inline]
pub fn attack_bonus_with_rules(
    sheet: &Sheet,
    weapon: &Weapon,
    game: Game,
    book: &rules::RuleBook,
) -> i32 {
    let ability = if weapon.delivery.ranged() {
        sheet.modifier(Ability::Dexterity)
    } else if passive::finesse(&sheet.feats, weapon, game) {
        sheet
            .modifier(Ability::Strength)
            .max(sheet.modifier(Ability::Dexterity))
    } else {
        sheet.modifier(Ability::Strength)
    };
    let effects = Caps::hold(
        Caps::of_with_rules(sheet, book).attack,
        i32::from(sheet.attack) + i32::from(weapon.attack_bonus),
    );
    let mut bonus = i32::from(sheet.bab) + effects + ability;
    if weapon.focus.is_some_and(|feat| sheet.feats.has(feat)) {
        bonus += book.feats.weapon.focus;
    }
    bonus += passive::superior_weapon_focus_with_rules(&sheet.feats, weapon, book);
    bonus += passive::targeting_with_rules(&sheet.feats, weapon, book);
    let proficient = weapon.proficiency.is_none_or(|feat| sheet.feats.has(feat))
        || sheet.feats.has(feats::PROFICIENCY_ALL);
    if !proficient {
        bonus -= book.feats.weapon.not_proficient;
    }
    bonus
}

/// The two sides of KOTOR's attack roll with `weapon`.
#[inline]
pub fn odds(attacker: &Sheet, weapon: &Weapon, target: &Sheet, game: Game) -> (i32, i32) {
    odds_with_rules(attacker, weapon, target, game, &rules::DEFAULTS)
}

/// [`odds`] reading a live [`rules::RuleBook`].
#[inline]
pub fn odds_with_rules(
    attacker: &Sheet,
    weapon: &Weapon,
    target: &Sheet,
    game: Game,
    book: &rules::RuleBook,
) -> (i32, i32) {
    let versus = weapon
        .versus
        .filter(|versus| versus.against.matches_with_rules(target, 0, book));
    let attack = attack_bonus_with_rules(attacker, weapon, game, book)
        + versus.map_or(0, |versus| i32::from(versus.attack))
        + forms::to_hit_with_rules(attacker, target, book);
    let defence = target.defence_with_rules(book)
        + target
            .gear
            .defence_against_with_rules(attacker, weapon.damage_types, book);
    (attack, defence)
}

/// Whether a hit whose d20 was `d20` is a critical hit.
#[inline]
pub fn critical(
    d20: i64,
    weapon: &Weapon,
    target: &Sheet,
    odds: Option<(i32, i32)>,
    confirm: &mut dyn FnMut() -> i64,
) -> bool {
    let threat = 21 - i64::from(weapon.crit_threat.max(1));
    d20 >= threat
        && !target.gear.immune_to(immunity::CRITICAL_HIT)
        && odds.is_none_or(|(attack, defence)| confirm() + i64::from(attack) >= i64::from(defence))
}

/// `odds` for confirming `attacker`'s critical hit.
#[inline]
pub fn confirming(attacker: &Sheet, (attack, defence): (i32, i32)) -> (i32, i32) {
    confirming_with_rules(attacker, (attack, defence), &rules::DEFAULTS)
}

/// [`confirming`] reading a live [`rules::RuleBook`].
#[inline]
pub fn confirming_with_rules(
    attacker: &Sheet,
    (attack, defence): (i32, i32),
    book: &rules::RuleBook,
) -> (i32, i32) {
    (attack + forms::confirm_with_rules(attacker, book), defence)
}

/// A weapon hit's own roll (whole points).
#[inline]
pub fn weapon_roll(weapon: &Weapon, attacker: Option<&Sheet>, die: Die<'_>) -> i64 {
    weapon_roll_with_rules(weapon, attacker, die, &rules::DEFAULTS)
}

/// [`weapon_roll`] reading a live [`rules::RuleBook`].
#[inline]
pub fn weapon_roll_with_rules(
    weapon: &Weapon,
    attacker: Option<&Sheet>,
    die: Die<'_>,
    book: &rules::RuleBook,
) -> i64 {
    let mut roll = dice(weapon.dice, weapon.die, die)
        + dice(weapon.bonus_dice, weapon.bonus_die, die)
        + i64::from(weapon.damage_bonus);
    if let Some(sheet) = attacker {
        roll += strength(sheet, weapon);
        if weapon
            .specialization
            .is_some_and(|feat| sheet.feats.has(feat))
        {
            roll += book.feats.weapon.specialization;
        }
        roll += passive::precise_shot_with_rules(&sheet.feats, weapon, book);
        roll += passive::increase_damage_with_rules(&sheet.feats, weapon, book);
        let unarmed = passive::unarmed_dice_with_rules(&sheet.feats, weapon, book);
        roll += dice(unarmed, book.feats.unarmed_specialist.die, die);
        let echani = passive::echani_strike_dice_with_rules(&sheet.feats, weapon, book);
        roll += dice(echani, book.feats.echani_strike.die, die);
        if weapon.delivery != Delivery::Unarmed {
            let mastery_dice = sheet.mastery_damage_dice_with_rules(book);
            roll += dice(
                mastery_dice,
                book.progression.mastery.guardian_dark_die,
                die,
            );
        }
    }
    roll.max(book.combat.damage.least_roll)
}

/// The weapon `sheet` fights with in `hand` (0 right, 1 left).
#[inline]
pub fn in_hand(sheet: &Sheet, hand: u8) -> Weapon {
    in_hand_with_rules(sheet, hand, &rules::DEFAULTS)
}

/// [`in_hand`] reading a live [`rules::RuleBook`].
#[inline]
pub fn in_hand_with_rules(sheet: &Sheet, hand: u8, book: &rules::RuleBook) -> Weapon {
    let mut weapon = forms::weapon_with_rules(sheet, sheet.held(hand), book);
    let deflect = forms::deflection_with_rules(sheet, book)
        .saturating_add(force::deflection::bonus_with_rules(sheet, book))
        .saturating_add(if matches!(weapon.delivery, Delivery::Saber(_)) {
            passive::deflect_bonus_with_rules(sheet, book)
        } else {
            0
        });
    weapon.deflect = weapon.deflect.saturating_add(deflect);
    let aim = passive::hand_attack_with_rules(sheet, hand, book);
    weapon.attack_bonus = (i32::from(weapon.attack_bonus) + aim).clamp(-128, 127) as i8;
    weapon
}

/// The least and the most one hit with `weapon` deals for `sheet`, before
/// the target's guards (whole points).
#[inline]
pub fn damage_range(sheet: &Sheet, weapon: &Weapon) -> (i64, i64) {
    damage_range_with_rules(sheet, weapon, &rules::DEFAULTS)
}

/// [`damage_range`] reading a live [`rules::RuleBook`].
#[inline]
pub fn damage_range_with_rules(
    sheet: &Sheet,
    weapon: &Weapon,
    book: &rules::RuleBook,
) -> (i64, i64) {
    let total = |die: Die<'_>| {
        let extras: i64 = weapon
            .extras
            .iter()
            .flatten()
            .map(|extra| rolled(extra.roll, &mut *die).max(0))
            .sum();
        let repulsor = dice(
            passive::repulsor_strike_dice_with_rules(&sheet.feats, weapon, book),
            book.feats.repulsor_strike.die,
            die,
        );
        weapon_roll_with_rules(weapon, Some(sheet), die, book) + extras + repulsor
    };
    (total(&mut |_| 1), total(&mut |sides| i64::from(sides)))
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn weapon_damage(
    weapon: &Weapon,
    attacker: Option<&Sheet>,
    target: &Sheet,
    roll: i64,
    crit: bool,
    sneak: u8,
    game: Game,
    die: Die<'_>,
) -> (i64, Option<usize>) {
    weapon_damage_with_rules(
        weapon,
        attacker,
        target,
        roll,
        crit,
        sneak,
        game,
        die,
        &rules::DEFAULTS,
    )
}

/// [`weapon_damage`] reading a live [`rules::RuleBook`].
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn weapon_damage_with_rules(
    weapon: &Weapon,
    attacker: Option<&Sheet>,
    target: &Sheet,
    roll: i64,
    crit: bool,
    sneak: u8,
    game: Game,
    die: Die<'_>,
    book: &rules::RuleBook,
) -> (i64, Option<usize>) {
    let mult = if crit {
        i64::from(weapon.crit_mult.max(1))
    } else {
        1
    };
    let sneaks = !target.gear.immune_to(immunity::SNEAK_ATTACK)
        && !target.gear.immune_to(immunity::CRITICAL_HIT);
    let sneak = dice(
        if sneaks { sneak } else { 0 },
        book.feats.sneak_attack.die,
        die,
    );
    let massive = if crit { rolled(weapon.massive, die) } else { 0 };
    let versus = attacker.and(
        weapon
            .versus
            .filter(|versus| versus.against.matches(target, 0)),
    );
    let guards = &target.guards;
    let own_extras: i64 = weapon
        .extras
        .iter()
        .flatten()
        .filter(|extra| extra.damage_type == OWN_TYPE)
        .map(|extra| rolled(extra.roll, die).max(0) * mult)
        .sum();
    let whole = roll * mult + own_extras + sneak + massive;
    let row = guards.weakest(weapon.damage_types, whole);
    let mut hurt = row.map_or(whole, |row| guards.take(row, whole));
    let gear = &target.gear;
    if row.is_some_and(|row| row <= usize::from(type_rows::SLASHING))
        && weapon.enhancement < gear.soak_bypass
    {
        hurt = (hurt - i64::from(gear.soak)).max(0);
    }
    let own = row.map_or(0, |row| row as u8);
    let repulsor = attacker
        .map(|sheet| passive::repulsor_strike_dice(&sheet.feats, weapon))
        .filter(|dice| *dice > 0)
        .map(|dice| {
            (
                type_rows::ELECTRICAL,
                Roll {
                    dice,
                    die: book.feats.repulsor_strike.die,
                    bonus: 0,
                },
            )
        });
    let typed = weapon
        .extras
        .iter()
        .flatten()
        .filter(|extra| extra.damage_type != OWN_TYPE)
        .map(|extra| (extra.damage_type, extra.roll))
        .chain(versus.map(|versus| (versus.damage_type, versus.damage)))
        .chain(repulsor);
    let mut totals: Vec<(u8, i64)> = Vec::new();
    for (kind, extra) in typed {
        let kind = if kind == OWN_TYPE { own } else { kind };
        let extra = rolled(extra, die).max(0) * mult;
        match totals.iter_mut().find(|(had, _)| *had == kind) {
            Some((_, total)) => *total += extra,
            None => totals.push((kind, extra)),
        }
    }
    for (kind, total) in totals {
        hurt += guards.take(usize::from(kind), total);
    }
    hurt -= passive::toughness_with_rules(&target.feats, game, row, hurt, book);
    (hurt, row)
}

/// KOTOR's chance to hit, in thousandths.
#[inline]
pub fn margin(attack_bonus: i32, defence: i32) -> i64 {
    margin_with_rules(attack_bonus, defence, &rules::DEFAULTS)
}

/// [`margin`] reading a live [`rules::RuleBook`].
#[inline]
pub fn margin_with_rules(attack_bonus: i32, defence: i32, book: &rules::RuleBook) -> i64 {
    let m = &book.combat.margin;
    (i64::from(m.base + attack_bonus - defence) * 1000 / m.step).clamp(m.least, m.most)
}

/// KOTOR's chance that `attacker`'s `weapon` hits `target`, in thousandths.
#[inline]
pub fn chance(attacker: &Sheet, weapon: &Weapon, target: &Sheet, game: Game) -> i64 {
    chance_with_rules(attacker, weapon, target, game, &rules::DEFAULTS)
}

/// [`chance`] reading a live [`rules::RuleBook`].
#[inline]
pub fn chance_with_rules(
    attacker: &Sheet,
    weapon: &Weapon,
    target: &Sheet,
    game: Game,
    book: &rules::RuleBook,
) -> i64 {
    let (attack, defence) = odds_with_rules(attacker, weapon, target, game, book);
    margin_with_rules(attack, defence, book)
}

/// The pace factor for an attack of `cadence_ms`, in thousandths.
#[inline]
pub fn pace(cadence_ms: u32) -> i64 {
    pace_with_rules(cadence_ms, &rules::DEFAULTS)
}

/// [`pace`] reading a live [`rules::RuleBook`].
#[inline]
pub fn pace_with_rules(cadence_ms: u32, book: &rules::RuleBook) -> i64 {
    book.combat.damage.pace * i64::from(cadence_ms) * 1000 / book.combat.timing.round_ms as i64
}

/// Guaranteed minimum damage (centi-HP) a weapon hit delivers to `target`
/// at `cadence_ms` and `share` (thousandths), assuming every die rolls 1,
/// no critical hit, and no sneak attack bonus (zero RNG consumption).
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn min_weapon_centi(
    weapon: &Weapon,
    attacker: Option<&Sheet>,
    target: &Sheet,
    cadence_ms: u32,
    share: u16,
    location: Location,
    game: Game,
    book: &rules::RuleBook,
) -> i64 {
    let mighty = attacker.is_some_and(|sheet| sheet.flags & flags::MIGHTY != 0);
    let odds = attacker.map(|sheet| odds_with_rules(sheet, weapon, target, game, book));
    let p = match odds {
        Some((attack, defence)) => margin_with_rules(attack, defence, book),
        None => 1000,
    };
    let p = if mighty && game == Game::Tsl {
        p.max(book.combat.margin.most)
    } else {
        p
    };
    let mut one = |_: u8| 1i64;
    let roll = weapon_roll_with_rules(weapon, attacker, &mut one, book);
    let roll = if mighty {
        roll.saturating_mul(book.combat.damage.mighty_times)
    } else {
        roll
    };
    let (hurt, _) = weapon_damage_with_rules(
        weapon, attacker, target, roll, false, 0, game, &mut one, book,
    );
    if hurt <= 0 {
        return 0;
    }
    let centi = (hurt * 100 * p / 1000).saturating_mul(pace_with_rules(cadence_ms, book)) / 1000;
    let sized = centi.saturating_mul(i64::from(share)) / 1000;
    let located = sized.saturating_mul(location.per_mille_with_rules(book)) / 1000;
    located.max(book.combat.damage.least)
}

/// I22's pace constant P (C2).
pub const PACE: i64 = rules::combat::damage::PACE;
/// The cadence a whole roll is paced at (ms): KOTOR's round over P.
pub const WHOLE_CADENCE_MS: u32 = (ROUND_MS / PACE as u64) as u32;

/// [`WHOLE_CADENCE_MS`] reading a live [`rules::RuleBook`].
#[inline]
pub fn whole_cadence_ms(book: &rules::RuleBook) -> u32 {
    (book.combat.timing.round_ms / book.combat.damage.pace as u64) as u32
}

/// How many times over a mighty character's blows count (`flags::MIGHTY`).
pub const MIGHTY_TIMES: i64 = rules::combat::damage::MIGHTY_TIMES;

/// Sentinel damage recorded on a `Source::Death` event.
pub const DEATH_BLOW: i32 = i32::MAX;

/// How a hit ended (KOTOR's attack results, as `GetLastAttackResult` reads them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Hit = 1,
    Critical = 2,
    Automatic = 3,
    Parried = 4,
    Deflected = 5,
    Refused = 6,
    Visual = 7,
    Miss = 8,
    Dodged = 9,
}

impl Outcome {
    #[inline]
    pub fn lands(self) -> bool {
        matches!(self, Outcome::Hit | Outcome::Critical | Outcome::Automatic)
    }

    #[inline]
    pub fn from_index(index: u8) -> Option<Outcome> {
        Some(match index {
            1 => Outcome::Hit,
            2 => Outcome::Critical,
            3 => Outcome::Automatic,
            4 => Outcome::Parried,
            5 => Outcome::Deflected,
            6 => Outcome::Refused,
            7 => Outcome::Visual,
            8 => Outcome::Miss,
            9 => Outcome::Dodged,
            _ => return None,
        })
    }
}

/// A script's visual effect (`EffectVisualEffect`, `EffectBeam`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Visual {
    pub row: u16,
    pub ms: u32,
    pub beam: bool,
    pub part: u8,
}

impl Visual {
    pub const BLANK: Visual = Visual {
        row: 0,
        ms: 0,
        beam: false,
        part: 0,
    };

    pub fn encode(&self, out: &mut Writer) {
        out.u16(self.row);
        out.u32(self.ms);
        out.u8(u8::from(self.beam));
        out.u8(self.part);
    }

    pub fn decode(input: &mut ByteReader) -> Result<Visual, DecodeError> {
        Ok(Visual {
            row: input.u16()?,
            ms: input.u32()?,
            beam: input.u8()? != 0,
            part: input.u8()?,
        })
    }
}

/// Who can hurt whom in the party (C17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FriendlyFire {
    #[default]
    Off,
    Area,
    Full,
}

impl FriendlyFire {
    #[inline]
    pub fn spares(self, relation: Relation) -> bool {
        relation == Relation::Protected
            || self == FriendlyFire::Off && matches!(relation, Relation::Itself | Relation::Party)
    }
}

/// How the attacker stands to the target (`module::relation`).
///
/// It answers two questions. [`wants_to_attack`](Self::wants_to_attack) says whether a character
/// attacks on sight. [`crate::factions::may_hurt`] says whether an attack does damage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    Itself,
    Party,
    Hostile,
    Outsider {
        aimed: bool,
    },
    /// Nobody attacks on sight, but an attack does damage. A wanted character in the territory of
    /// the faction that looks for it is an example.
    Open,
    /// No attack does damage, and nobody attacks on sight. One of the two is in a safe zone, or
    /// the story protects it.
    Protected,
}

impl Relation {
    /// Whether the first one attacks the second one on sight.
    #[inline]
    pub fn wants_to_attack(self) -> bool {
        self == Relation::Hostile
    }
}

/// The second blade's own attack carried on a two-blade blow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Second {
    pub weapon: Weapon,
    pub share: u16,
}

/// What dealt a hit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Source {
    Weapon {
        weapon: Weapon,
        cadence_ms: u32,
        share: u16,
        area: bool,
        second: Option<Second>,
        sure: bool,
    },
    Power {
        points: i32,
        extra: u8,
        area: bool,
        pushes: bool,
        damage_type: Option<u8>,
    },
    Script {
        damage: u16,
        damage_type: Option<u8>,
        cast: bool,
        shot: Option<Delivery>,
        staged: bool,
    },
    Blast {
        row: u16,
    },
    Death,
    PreResolved(PreResolved),
}

/// A blow a `[sim]` mod resolved itself (`Source::PreResolved`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreResolved {
    pub damage: i32,
    pub damage_type: Option<u8>,
    pub delivery: Option<Delivery>,
    pub outcome: Outcome,
    pub weapon_like: bool,
    pub triggers_shields: bool,
    pub stages_death: bool,
    pub scales_difficulty: bool,
    pub mitigated: bool,
    pub shield_drain: u16,
    pub first_attack: bool,
    pub off_hand: bool,
    /// Nobody raises an alarm because of the blow.
    pub silent: bool,
    /// The blow is meant for exactly this target, so it hurts a neutral character too.
    pub aimed: bool,
}

impl Source {
    /// Whether nobody raises an alarm because of the blow.
    pub fn is_silent(&self) -> bool {
        matches!(self, Source::PreResolved(blow) if blow.silent)
    }

    /// How the attacker stands to the target for this blow. A mod can mean exactly this target.
    pub fn relation(&self, relation: Relation) -> Relation {
        match (self, relation) {
            (Source::PreResolved(blow), Relation::Outsider { aimed }) => Relation::Outsider {
                aimed: aimed || blow.aimed,
            },
            _ => relation,
        }
    }

    #[inline]
    pub fn is_weapon_like(&self) -> bool {
        match self {
            Source::Weapon { .. } => true,
            Source::PreResolved(blow) => blow.weapon_like,
            _ => false,
        }
    }

    #[inline]
    pub fn weapon(&self) -> Option<Weapon> {
        match self {
            Source::Weapon { weapon, .. } => Some(*weapon),
            _ => None,
        }
    }

    #[inline]
    pub fn triggers_shields(&self) -> bool {
        match self {
            Source::Weapon { .. } => true,
            Source::PreResolved(blow) => blow.triggers_shields,
            _ => false,
        }
    }

    #[inline]
    pub fn is_attack(&self) -> bool {
        match self {
            Source::Weapon { .. } | Source::Blast { .. } => true,
            Source::PreResolved(blow) => blow.weapon_like,
            _ => false,
        }
    }

    #[inline]
    pub fn is_blast(&self) -> bool {
        matches!(self, Source::Blast { .. })
    }

    #[inline]
    pub fn is_scripted(&self) -> bool {
        matches!(self, Source::Script { .. } | Source::Death)
    }

    #[inline]
    pub fn is_death(&self) -> bool {
        matches!(self, Source::Death)
    }

    #[inline]
    pub fn stages_death(&self) -> bool {
        match self {
            Source::Script { staged, .. } => *staged,
            Source::Death => true,
            Source::PreResolved(blow) => blow.stages_death,
            _ => false,
        }
    }

    #[inline]
    pub fn scales_difficulty(&self) -> bool {
        match self {
            Source::PreResolved(blow) => blow.scales_difficulty,
            _ => !self.stages_death(),
        }
    }

    #[inline]
    pub fn mod_mitigated(&self) -> Option<u16> {
        match self {
            Source::PreResolved(blow) if blow.mitigated => Some(blow.shield_drain),
            _ => None,
        }
    }

    #[inline]
    pub fn delivery(&self) -> Option<Delivery> {
        match self {
            Source::Weapon { weapon, .. } => Some(weapon.delivery),
            Source::Script { shot, .. } => *shot,
            Source::PreResolved(blow) => blow.delivery,
            _ => None,
        }
    }

    #[inline]
    pub fn kind(&self) -> SourceKind {
        match self {
            Source::Weapon { .. } => SourceKind::Weapon,
            Source::Power { .. } => SourceKind::Power,
            Source::Script { .. } => SourceKind::Script,
            Source::Blast { .. } => SourceKind::Blast,
            Source::Death => SourceKind::Death,
            Source::PreResolved(blow) if blow.weapon_like => SourceKind::Weapon,
            Source::PreResolved(_) => SourceKind::Script,
        }
    }
}

/// One hit to resolve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blow {
    pub attacker: Option<SimId>,
    pub relation: Relation,
    pub source: Source,
    pub location: Location,
    pub direction: Option<[f32; 3]>,
    pub sneak: u8,
    pub aim: i32,
}

/// What a hit is worth, before it lands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Assessed {
    pub outcome: Outcome,
    pub damage: i32,
    pub push: Option<([f32; 3], i32)>,
    pub saved: bool,
    pub damage_type: Option<u8>,
    pub status: Option<StatusRequest>,
}

/// What a hit did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Resolved {
    pub outcome: Outcome,
    pub damage: i32,
    pub push: Option<([f32; 3], i32)>,
    pub died: bool,
    pub downed: bool,
    pub attacked: bool,
}

/// The share of normal damage each side takes, in percent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taken {
    party: u16,
    enemies: u16,
}

impl Default for Taken {
    fn default() -> Taken {
        Taken {
            party: 100,
            enemies: 100,
        }
    }
}

impl Taken {
    pub fn new(party: u16, enemies: u16) -> Taken {
        Taken::new_with_rules(party, enemies, &rules::DEFAULTS)
    }

    pub fn new_with_rules(party: u16, enemies: u16, book: &rules::RuleBook) -> Taken {
        let within = |percent: u16| {
            let least = book.combat.damage.taken_least as u16;
            let most = book.combat.damage.taken_most as u16;
            percent.clamp(least, most)
        };
        Taken {
            party: within(party),
            enemies: within(enemies),
        }
    }

    #[inline]
    pub fn party(self) -> u16 {
        self.party
    }

    #[inline]
    pub fn enemies(self) -> u16 {
        self.enemies
    }

    #[inline]
    pub fn scaled(self, damage: i32, party: bool) -> i32 {
        self.scaled_with_rules(damage, party, &rules::DEFAULTS)
    }

    #[inline]
    pub fn scaled_with_rules(self, damage: i32, party: bool, book: &rules::RuleBook) -> i32 {
        let percent = if party { self.party } else { self.enemies };
        if damage <= 0 || percent == 100 {
            return damage;
        }
        let scaled = i64::from(damage) * i64::from(percent) / 100;
        i32::try_from(scaled.max(book.combat.damage.least)).unwrap_or(i32::MAX)
    }
}

/// The weapon in `hand` of `sheet` with `fighter`'s active battle stim damage
/// bonus added.
#[inline]
pub fn fighter_in_hand_with_rules(
    sheet: &Sheet,
    fighter: &Fighter,
    hand: u8,
    book: &rules::RuleBook,
) -> Weapon {
    let mut weapon = in_hand_with_rules(sheet, hand, book);
    weapon.damage_bonus = weapon
        .damage_bonus
        .saturating_add(items::stim_damage(&fighter.pack));
    weapon
}

/// The weapon in `fighter.hand` of `sheet`, with battle stim damage added.
#[inline]
pub fn held(sheet: &Sheet, fighter: &Fighter) -> Weapon {
    held_with_rules(sheet, fighter, &rules::DEFAULTS)
}

/// [`held`] reading a live [`rules::RuleBook`].
#[inline]
pub fn held_with_rules(sheet: &Sheet, fighter: &Fighter, book: &rules::RuleBook) -> Weapon {
    fighter_in_hand_with_rules(sheet, fighter, fighter.hand, book)
}

/// How `attacker` (`attacker_target` if any) stands toward `target` for a
/// single attack or grab.
#[inline]
pub fn strike_relation(
    standing: Option<Standing<'_>>,
    attacker: Side,
    attacker_target: Option<SimId>,
    target: Side,
) -> Relation {
    // The safe zones and the story go before everything, also before an attack that a script
    // orders and before friendly fire.
    if standing.is_some_and(|standing| standing.protects(attacker.id, target.id)) {
        return Relation::Protected;
    }
    let aimed = !attacker.party && attacker_target == Some(SimId(target.id));
    match object::relation(standing, attacker, target) {
        Relation::Outsider { .. } => Relation::Outsider { aimed },
        Relation::Party if aimed => Relation::Outsider { aimed },
        relation => relation,
    }
}

/// Whether the attacker may harm the target, and at what share in thousandths.
#[inline]
pub fn share(relation: Relation, source: &Source, target: &Sheet, mode: FriendlyFire) -> i64 {
    share_with_rules(relation, source, target, mode, &rules::DEFAULTS)
}

/// [`share`] reading a live [`rules::RuleBook`].
#[inline]
pub fn share_with_rules(
    relation: Relation,
    source: &Source,
    target: &Sheet,
    mode: FriendlyFire,
    book: &rules::RuleBook,
) -> i64 {
    let ff = &book.combat.friendly_fire;
    if matches!(source, Source::Death) {
        return 1000;
    }
    if target.flags & flags::PLOT != 0 {
        return 0;
    }
    // What a script of the story does in a scene still happens.
    if relation == Relation::Protected && !matches!(source, Source::Script { staged: true, .. }) {
        return 0;
    }
    if let Source::Script { cast, .. } = source {
        let friends = matches!(relation, Relation::Party | Relation::Itself);
        if !(*cast && friends) {
            return 1000;
        }
        return match mode {
            FriendlyFire::Off => 0,
            _ if relation == Relation::Itself => ff.own,
            FriendlyFire::Area => ff.ally_area,
            FriendlyFire::Full => 1000,
        };
    }
    let area = matches!(
        source,
        Source::Weapon { area: true, .. } | Source::Power { area: true, .. } | Source::Blast { .. }
    );
    match (relation, mode) {
        (Relation::Hostile | Relation::Open, _) => 1000,
        (Relation::Protected, _) => 0,
        (Relation::Outsider { aimed: false }, _) => 0,
        (Relation::Outsider { aimed: true }, _) if area => 0,
        (Relation::Outsider { aimed: true }, _) => 1000,
        (Relation::Party | Relation::Itself, FriendlyFire::Off) => 0,
        (Relation::Party, FriendlyFire::Area) if !area => 0,
        (Relation::Party, FriendlyFire::Area) => ff.ally_area,
        (Relation::Party, FriendlyFire::Full) => 1000,
        (Relation::Itself, _) => ff.own,
    }
}
