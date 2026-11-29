//! The one pipeline every hit goes through (`docs/COMBAT.md`), in JA's
//! order where JA has one. JA decides whether a hit landed (the caller: a bolt
//! met a body, a blade swept through one) and whether it was blocked; this
//! decides how much, from KOTOR's numbers. Two steps:
//!
//! `assess` (no state changes):
//! 1. the size: a weapon's dice, bonus dice and item bonus (+STR melee,
//!    its specialization's bonus) × the margin `p`, KOTOR's chance to hit
//!    (`margin`, `rules::combat::margin`; C1), × the pace
//!    `PACE` × cadence / `ROUND_MS` (C2; a blade's cadence is the time since its
//!    holder's last attack began, `sweep::Swing::begin`), × `crithitmult` on
//!    a d20 in the threat range (C4), plus sneak attack d6s never
//!    multiplied, then the target's
//!    guards by damage type (immunity, vulnerability, resistance; the
//!    weapon's least guarded type; a bonus against the target's race as
//!    its own type: step 9) and its feats' damage reduction (Improved and
//!    Wookiee Toughness, `passive::toughness`), applied before the margin
//!    and pace; a
//!    power's JA points (a point is 1% of the target's maximum:
//!    KOTOR's impact stand-in until scripts run); a script's whole points;
//! 2. JA's hit-location multiplier, then the shot's share (a shard's fifth);
//! 3. the knockback, from that damage (`rules::combat::knockback`);
//!    sabers and scripts none; none from a hit step 4
//!    refuses (JA pushes with it all the same, QUIRKS.md Q-0031, fixed);
//! 4. may it harm (C17): a script always; a plot target never; one side
//!    (the party, or allies by faction) by the friendly-fire mode; a
//!    hostile yes; a neutral outsider never from the party's attacks, nor
//!    from anyone's area (KOTOR's blasts and area powers take the caster's
//!    enemies: Tatooine's banthas live through the Sand People's
//!    grenades [verify]), but a stray bolt from anyone else does hurt it;
//! 5. at least `rules::combat::damage::LEAST` when it harms (JA's minimum of 1).
//!
//! `apply`: the Min1HP floor, the hit points, death, the event.
//!
//! Integer arithmetic from the roll on (hundredths of an HP, C3; factors in
//! thousandths, saturating); the dice and the crit come from the `authority`
//! stream, so prediction never draws them.

use crate::combat::fighter::{Event, Fighter, Life, Location, Outcome};
use crate::combat::forms;
use crate::combat::gear::{Caps, Roll, immunity};
use crate::combat::grenades;
use crate::combat::passive::{self, Game};
use crate::combat::sheet::{Ability, Delivery, Sheet, Weapon, feats, flags, races, type_rows};
use crate::inventory::properties::OWN_TYPE;
use crate::rng::SimRng;
use crate::snapshot::SimId;

/// I22's pace constant P (C2).
pub const PACE: i64 = rules::combat::damage::PACE;
/// KOTOR's round: the time the pace is measured against.
pub use crate::combat::ROUND_MS;
/// The cadence a whole roll is paced at (ms): KOTOR's round over P.
pub const WHOLE_CADENCE_MS: u32 = (ROUND_MS / PACE as u64) as u32;
/// How many times over a mighty character's blows count (`flags::MIGHTY`).
pub const MIGHTY_TIMES: i64 = rules::combat::damage::MIGHTY_TIMES;

/// Who can hurt whom in the party (C17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FriendlyFire {
    /// The party never hurts itself (JA's and KOTOR's default).
    #[default]
    Off,
    /// Area attacks hurt allies at half; aimed ones do not.
    Area,
    /// Everything hurts allies.
    Full,
}

impl FriendlyFire {
    /// Whether this mode keeps `relation`'s attacker's blades, fists and
    /// powers off its target altogether: one side (or the same character)
    /// with friendly fire off. What a blow that lands takes is `share`'s.
    pub fn spares(self, relation: Relation) -> bool {
        self == FriendlyFire::Off && matches!(relation, Relation::Itself | Relation::Party)
    }
}

/// How the attacker stands to the target (`module::relation`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    /// The same character (a grenade at one's feet).
    Itself,
    /// On one side: both in the party (players and their companions), or
    /// allies by faction (friendly, `Repute::friendly`). KOTOR never lets a
    /// side hurt its own; JA's NPC teams obey friendly fire as players do.
    Party,
    /// Hostile by faction.
    Hostile,
    /// Neither: a neutral outsider, `aimed` at when its attacker is outside
    /// the party and it is that one's target. KOTOR's attack lands on its
    /// target alone; JA's swings and bolts meet whoever stands in the way
    /// (a Sand Person's gaffi stick cut down the bantha by the player).
    Outsider { aimed: bool },
}

/// What dealt a hit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Source {
    /// A weapon's attack: the weapon, the attack's cadence (its refire or
    /// move time, ms), the share of the attack this hit carries in
    /// thousandths (a flechette shard a fifth) and whether it hit an area
    /// (splash, cones). A blow of two blades out (the dual and staff
    /// styles) carries the `second` blade's own attack too (`Second`). A
    /// `sure` blow (a grapple finisher's, `world::grapples`) is sized as a
    /// hit at a chance of 100%, not by KOTOR's chance to hit.
    Weapon {
        weapon: Weapon,
        cadence_ms: u32,
        share: u16,
        area: bool,
        second: Option<Second>,
        sure: bool,
    },
    /// A power's JA points (a point is 1% of the target's maximum) and up
    /// to `extra` more by the roll (lightning's 1 or 2), whether it hit an
    /// area, whether it pushes, and its damage type if it has one
    /// (lightning's electrical: what an energy shield asks; JA's points are
    /// not KOTOR attacks, so resistances leave them be).
    Power {
        points: i32,
        extra: u8,
        area: bool,
        pushes: bool,
        damage_type: Option<u8>,
    },
    /// A script's `EffectDamage`: whole points of a damage type row (none:
    /// untyped), never filtered.
    Script {
        damage: u16,
        damage_type: Option<u8>,
        /// An impact script's (a cast's: a power, a grenade): between
        /// friends it keeps the friendly-fire rules of an area attack.
        cast: bool,
        /// A scripted shot's (`CutsceneAttack` fired): the gun it came
        /// from, the hit's weapon; a scene's melee blow's (`Strike`): the
        /// attacker's melee weapon in hand.
        shot: Option<Delivery>,
        /// A blow the story stages (`death::in_place`): a script's own
        /// `EffectDamage` (not a cast's), a scene's melee blow, a scripted
        /// shot. The sim's own script-shaped damage (a poison's doses, Force
        /// stun's sting, a saber lock's loss) is free play's, not staged.
        staged: bool,
    },
    /// A grenade's blast (`combat::grenades`, by its `spells.2da` row):
    /// KOTOR's whole points of its type, halved by a Reflex save; an area.
    Blast { row: u16 },
    /// A script's `EffectDeath`: its target dies, a companion too, downed
    /// or not: the story's death (I30 P13); never filtered. The player's
    /// own character goes down instead (`Member::Player`).
    Death,
}

/// One hit to resolve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blow {
    pub attacker: Option<SimId>,
    pub relation: Relation,
    pub source: Source,
    pub location: Location,
    /// Unit direction the hit pushes (game space), if it pushes.
    pub direction: Option<[f32; 3]>,
    /// Sneak attack d6s a weapon's hit adds (`combat::specials`).
    pub sneak: u8,
    /// What the attacker's feats add to hit for where the fight stands:
    /// Dual Strike's against a target its side also attacks, Close
    /// Combat's at short range (`combat::passive`).
    pub aim: i32,
}

/// What a hit is worth, before it lands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Assessed {
    pub outcome: Outcome,
    /// Hundredths of an HP it takes (0 when refused).
    pub damage: i32,
    /// Units per second to add to the target's velocity, and the
    /// knockback timer (ms) to hold it with.
    pub push: Option<([f32; 3], i32)>,
    /// A blast's Reflex save was made.
    pub saved: bool,
    /// The damage type it dealt (a `sheet::DAMAGE_TYPES` row), if typed:
    /// what an energy shield asks.
    pub damage_type: Option<u8>,
}

/// What a hit did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Resolved {
    pub outcome: Outcome,
    /// Hundredths of an HP taken.
    pub damage: i32,
    pub push: Option<([f32; 3], i32)>,
    pub died: bool,
    /// A party member went down (I30 P11).
    pub downed: bool,
    /// The target was attacked: the blow harmed it, or came from a foe
    /// (`apply`). Only an attack puts the target in combat. A blow that may
    /// not harm a neutral creature does not, as KOTOR never lets the party
    /// attack one.
    pub attacked: bool,
}

/// The share of the normal damage each side takes, in percent: the options'
/// Damage taken by party and Damage taken by enemies, the session's
/// (`SimWorld::set_damage_taken`). Each value lies between
/// `damage::TAKEN_LEAST` and `damage::TAKEN_MOST`.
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
    /// The party's and the enemies' percentages, each brought within the
    /// rulebook's range.
    pub fn new(party: u16, enemies: u16) -> Taken {
        let within = |percent: u16| {
            let least = rules::combat::damage::TAKEN_LEAST as u16;
            let most = rules::combat::damage::TAKEN_MOST as u16;
            percent.clamp(least, most)
        };
        Taken {
            party: within(party),
            enemies: within(enemies),
        }
    }

    pub fn party(self) -> u16 {
        self.party
    }

    pub fn enemies(self) -> u16 {
        self.enemies
    }

    /// `damage` (hundredths of an HP) as a target in the `party` or outside
    /// it takes it. A hit that harms keeps at least the least damage
    /// (`damage::LEAST`).
    pub fn scaled(self, damage: i32, party: bool) -> i32 {
        let percent = if party { self.party } else { self.enemies };
        if damage <= 0 || percent == 100 {
            return damage;
        }
        let scaled = i64::from(damage) * i64::from(percent) / 100;
        i32::try_from(scaled.max(rules::combat::damage::LEAST)).unwrap_or(i32::MAX)
    }
}

/// The attacker's attack bonus with `weapon` (whole points): BAB, what runs
/// on it (`Sheet::attack`) and the item's bonus (with the hands' feats as
/// the weapon was taken in hand, `passive::hand_attack`) within the caps
/// (`gear::Caps`), DEX (ranged) or STR (melee; DEX where Finesse allows and
/// it is higher, `passive::finesse`), the weapon's focus's bonus and
/// Targeting's (`passive::targeting`), less
/// `rules::feats::weapon::NOT_PROFICIENT` without its proficiency (a
/// template's weapon: a player cannot equip one).
pub fn attack_bonus(sheet: &Sheet, weapon: &Weapon, game: Game) -> i32 {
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
        Caps::of(sheet).attack,
        i32::from(sheet.attack) + i32::from(weapon.attack_bonus),
    );
    let mut bonus = i32::from(sheet.bab) + effects + ability;
    if weapon.focus.is_some_and(|feat| sheet.feats.has(feat)) {
        bonus += rules::feats::weapon::FOCUS;
    }
    bonus += passive::superior_weapon_focus(&sheet.feats, weapon);
    bonus += passive::targeting(&sheet.feats, weapon);
    let proficient = weapon.proficiency.is_none_or(|feat| sheet.feats.has(feat))
        || sheet.feats.has(feats::PROFICIENCY_ALL);
    if !proficient {
        bonus -= rules::feats::weapon::NOT_PROFICIENT;
    }
    bonus
}

/// What STR adds to `weapon`'s damage for `sheet`: its modifier in melee,
/// nothing with a gun. TSL's damage roll adds no STR to a ranged attack, not
/// even a penalty. Only its character sheet's damage range takes off a
/// penalty, or adds a Mighty weapon's bonus, and the damage dealt ignores both.
fn strength(sheet: &Sheet, weapon: &Weapon) -> i64 {
    if weapon.delivery.ranged() {
        0
    } else {
        i64::from(sheet.modifier(Ability::Strength))
    }
}

/// A die of `sides` (1 to `sides`), whole points: what the damage rolls
/// draw from (the `authority` stream in a hit, a mind's hash in a round).
pub type Die<'a> = &'a mut dyn FnMut(u8) -> i64;

/// `count` dice of `sides` rolled.
fn dice(count: u8, sides: u8, die: Die<'_>) -> i64 {
    (0..count).map(|_| die(sides.max(1))).sum()
}

/// `roll` rolled: its dice and its flat bonus.
fn rolled(roll: Roll, die: Die<'_>) -> i64 {
    dice(roll.dice, roll.die, die) + i64::from(roll.bonus)
}

/// `die` on the `authority` stream.
fn stream_die(rng: &mut SimRng) -> impl FnMut(u8) -> i64 + '_ {
    |sides| i64::from(rng.below(u32::from(sides))) + 1
}

/// The two sides of KOTOR's attack roll with `weapon`: the attacker's bonus
/// (`attack_bonus`, its weapon's against the target's kind and its TSL Form's,
/// `forms::to_hit`) and the target's defence against it (its own, its gear's
/// against the attacker and the weapon's damage types).
pub fn odds(attacker: &Sheet, weapon: &Weapon, target: &Sheet, game: Game) -> (i32, i32) {
    let versus = weapon
        .versus
        .filter(|versus| versus.against.matches(target, 0));
    let attack = attack_bonus(attacker, weapon, game)
        + versus.map_or(0, |versus| i32::from(versus.attack))
        + forms::to_hit(attacker, target);
    let defence = target.defence() + target.gear.defence_against(attacker, weapon.damage_types);
    (attack, defence)
}

/// Whether a hit whose d20 was `d20` is a critical (reone's attack roll):
/// the d20 in `weapon`'s threat range (1: a natural 20), the target not
/// immune to criticals, and a second d20 (`confirm`, drawn only then)
/// plus the attack bonus reaching the defence (`odds`, with what the
/// attacker's TSL Form adds to a confirmation, `confirming`; none known: no
/// confirmation asked).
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

/// `odds` for confirming `attacker`'s critical: Juyo's +4 (`forms::confirm`).
pub fn confirming(attacker: &Sheet, (attack, defence): (i32, i32)) -> (i32, i32) {
    (attack + forms::confirm(attacker), defence)
}

/// A weapon hit's own roll (whole points): its dice, its bonus dice and
/// its item bonus, with its attacker's STR (`strength`), its
/// specialization's bonus, Precise Shot's with a ranged weapon
/// (`passive::precise_shot`) and Unarmed Specialist's dice with fists
/// (`passive::unarmed_dice`); at least `rules::combat::damage::LEAST_ROLL`.
pub fn weapon_roll(weapon: &Weapon, attacker: Option<&Sheet>, die: Die<'_>) -> i64 {
    let mut roll = dice(weapon.dice, weapon.die, die)
        + dice(weapon.bonus_dice, weapon.bonus_die, die)
        + i64::from(weapon.damage_bonus);
    if let Some(sheet) = attacker {
        roll += strength(sheet, weapon);
        if weapon
            .specialization
            .is_some_and(|feat| sheet.feats.has(feat))
        {
            roll += rules::feats::weapon::SPECIALIZATION;
        }
        roll += passive::precise_shot(&sheet.feats, weapon);
        roll += passive::increase_damage(&sheet.feats, weapon);
        let unarmed = passive::unarmed_dice(&sheet.feats, weapon);
        roll += dice(unarmed, rules::feats::unarmed_specialist::DIE, die);
        let echani = passive::echani_strike_dice(&sheet.feats, weapon);
        roll += dice(echani, rules::feats::echani_strike::DIE, die);
    }
    roll.max(rules::combat::damage::LEAST_ROLL)
}

/// The weapon `sheet` fights with in `hand` (0 right, 1 left; an empty
/// hand fights with the right's weapon, else with fists). It is the item
/// as TSL's Form in use changes it (`forms::weapon`). Its deflection gains
/// what the Form and Force Redirection add. Its attack bonus gains what the
/// hands' feats do to its aim (`passive::hand_attack`).
pub fn in_hand(sheet: &Sheet, hand: u8) -> Weapon {
    let mut weapon = forms::weapon(sheet, sheet.held(hand));
    let deflect = forms::deflection(sheet)
        .saturating_add(crate::combat::force::deflection::bonus(sheet))
        .saturating_add(if matches!(weapon.delivery, Delivery::Saber(_)) {
            passive::deflect_bonus(sheet)
        } else {
            0
        });
    weapon.deflect = weapon.deflect.saturating_add(deflect);
    let aim = passive::hand_attack(sheet, hand);
    weapon.attack_bonus = (i32::from(weapon.attack_bonus) + aim).clamp(-128, 127) as i8;
    weapon
}

/// The least and the most one hit with `weapon` deals for `sheet`, before
/// the target's guards (whole points). It is the hit's own roll
/// (`weapon_roll`) and the damage of other types the weapon's properties
/// add, once with every die at 1 and once with every die at its highest.
/// KOTOR 2's equip screen shows this range under the weapon.
pub fn damage_range(sheet: &Sheet, weapon: &Weapon) -> (i64, i64) {
    let total = |die: Die<'_>| {
        let extras: i64 = weapon
            .extras
            .iter()
            .flatten()
            .map(|extra| rolled(extra.roll, &mut *die).max(0))
            .sum();
        let repulsor = dice(
            passive::repulsor_strike_dice(&sheet.feats, weapon),
            rules::feats::repulsor_strike::DIE,
            die,
        );
        weapon_roll(weapon, Some(sheet), die) + extras + repulsor
    };
    (total(&mut |_| 1), total(&mut |sides| i64::from(sides)))
}

/// What a weapon hit of `roll` (`weapon_roll`) does to `target` (whole
/// points) and the damage type row it dealt as: × the weapon's critical
/// multiplier on a critical; sneak attack d6s (none on a target immune to
/// sneak attacks or criticals) and Massive Criticals' dice never
/// multiplied; then the types (step 9, after the crit as in KOTOR): the
/// weapon's damage as the type its target guards least, less its soak
/// (physical damage from a weapon of too little enhancement); other types'
/// bonuses and one against the target's kind as their own types (×
/// the critical's multiplier); less the target's feats' toughness.
#[allow(clippy::too_many_arguments)]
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
    let mult = if crit {
        i64::from(weapon.crit_mult.max(1))
    } else {
        1
    };
    let sneaks = !target.gear.immune_to(immunity::SNEAK_ATTACK)
        && !target.gear.immune_to(immunity::CRITICAL_HIT);
    let sneak = dice(
        if sneaks { sneak } else { 0 },
        rules::feats::sneak_attack::DIE,
        die,
    );
    let massive = if crit { rolled(weapon.massive, die) } else { 0 };
    let versus = attacker.and(
        weapon
            .versus
            .filter(|versus| versus.against.matches(target, 0)),
    );
    let guards = &target.guards;
    // The extras of the weapon's own type (dice of a second size) join its
    // roll, so the target's guards take that type's damage once.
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
    // The other types' damage, each type's rolls added up before the
    // target's guards take it, as the executables total each type.
    let repulsor = attacker
        .map(|sheet| crate::combat::passive::repulsor_strike_dice(&sheet.feats, weapon))
        .filter(|dice| *dice > 0)
        .map(|dice| {
            (
                type_rows::ELECTRICAL,
                Roll {
                    dice,
                    die: rules::feats::repulsor_strike::DIE,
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
    hurt -= passive::toughness(&target.feats, game, row, hurt);
    (hurt, row)
}

/// KOTOR's chance to hit, in thousandths (C1, `rules::combat::margin`).
pub fn margin(attack_bonus: i32, defence: i32) -> i64 {
    use rules::combat::margin;
    (i64::from(margin::BASE + attack_bonus - defence) * 1000 / margin::STEP)
        .clamp(margin::LEAST, margin::MOST)
}

/// KOTOR's chance that `attacker`'s `weapon` hits `target`, in thousandths
/// (`odds` through `margin`).
pub fn chance(attacker: &Sheet, weapon: &Weapon, target: &Sheet, game: Game) -> i64 {
    let (attack, defence) = odds(attacker, weapon, target, game);
    margin(attack, defence)
}

/// The second blade's attack a blow of two blades out carries: KOTOR's
/// second attack a round, the off hand's weapon or the double-bladed one's
/// other end, at its own roll and chance to hit, `share` thousandths of it
/// (`saber_moves.styles.second_attack`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Second {
    pub weapon: Weapon,
    pub share: u16,
}

/// One weapon attack as it landed (`weapon_attack`).
#[derive(Debug, Clone, Copy)]
struct Attack {
    /// Its damage in hundredths, before the pace and the share.
    centi: i64,
    crit: bool,
    /// Its damage type row.
    row: Option<usize>,
    /// The target's guards took all of it.
    guarded: bool,
}

/// `weapon`'s attack on `target` under the margin model (C1): the hit
/// landed (its blade or bolt met the body), its size the chance KOTOR's
/// roll would have hit, `aim` added to the attacker's side of it
/// (`Blow::aim`), or whole when it is `sure`; a mighty attacker's roll
/// `MIGHTY_TIMES` over.
#[allow(clippy::too_many_arguments)]
fn weapon_attack(
    weapon: &Weapon,
    attacker: Option<&Sheet>,
    target: &Sheet,
    mighty: bool,
    (sneak, aim, sure): (u8, i32, bool),
    game: Game,
    rng: &mut SimRng,
) -> Attack {
    let odds = attacker.map(|sheet| {
        let (attack, defence) = odds(sheet, weapon, target, game);
        (attack + aim, defence)
    });
    let p = match odds {
        Some((attack, defence)) if !sure => margin(attack, defence),
        _ => 1000,
    };
    // In KOTOR II a mighty player's blows are sized as the surest
    // hit: against its scaled enemies a weak build's chance sits at
    // its least, which left the ten-fold blow at half a plain one.
    // Not in KOTOR, which scales nothing: its routes are written
    // for the blows as they were (the Leviathan's armory: a Sith
    // felled at one blow left the other out of the fight, the party
    // in combat and the suit locker refused).
    let p = if mighty && game == Game::Tsl {
        p.max(rules::combat::margin::MOST)
    } else {
        p
    };
    let roll = weapon_roll(weapon, attacker, &mut stream_die(rng));
    let roll = if mighty {
        roll.saturating_mul(MIGHTY_TIMES)
    } else {
        roll
    };
    let d20 = i64::from(rng.below(rules::interaction::checks::DIE)) + 1;
    let confirm = attacker
        .zip(odds)
        .map(|(sheet, odds)| confirming(sheet, odds));
    let crit = critical(d20, weapon, target, confirm, &mut || {
        i64::from(rng.below(rules::interaction::checks::DIE)) + 1
    });
    let (hurt, row) = weapon_damage(
        weapon,
        attacker,
        target,
        roll,
        crit,
        sneak,
        game,
        &mut stream_die(rng),
    );
    Attack {
        centi: hurt * 100 * p / 1000,
        crit,
        row,
        guarded: hurt == 0,
    }
}

/// What a death effect (`EffectDeath`, `Source::Death`) takes, in
/// hundredths of an HP: more than any body has, so it always kills. No
/// damage roll comes near it, so an HP loss this large was a death effect's.
pub const DEATH_BLOW: i32 = i32::MAX;

/// The pace factor for an attack of `cadence_ms`, in thousandths (C2).
pub fn pace(cadence_ms: u32) -> i64 {
    PACE * i64::from(cadence_ms) * 1000 / ROUND_MS as i64
}

/// How `attacker` (`attacker_target` if any) stands toward `target` for a
/// single attack or grab: `module::relation`, except a creature outside the
/// party attacking or grabbing its own target counts as aimed
/// (`Relation::Outsider { aimed: true }`), whatever their faction standing
/// (a script's `ActionAttack` on an ally).
pub fn strike_relation(
    standing: Option<crate::module::Standing<'_>>,
    attacker: crate::module::Side,
    attacker_target: Option<crate::snapshot::SimId>,
    target: crate::module::Side,
) -> Relation {
    let aimed = !attacker.party && attacker_target == Some(crate::snapshot::SimId(target.id));
    match crate::module::relation(standing, attacker, target) {
        Relation::Outsider { .. } => Relation::Outsider { aimed },
        Relation::Party if aimed => Relation::Outsider { aimed },
        relation => relation,
    }
}

/// Whether the attacker may harm the target, at what share (thousandths)
/// (C17).
pub fn share(relation: Relation, source: &Source, target: &Sheet, mode: FriendlyFire) -> i64 {
    use rules::combat::friendly_fire;
    if matches!(source, Source::Death) {
        return 1000;
    }
    if target.flags & flags::PLOT != 0 {
        return 0;
    }
    // A script's damage hurts whoever it names, friend or foe, but not a
    // plot creature (as Aurora's `EffectDamage`).
    if let Source::Script { cast, .. } = source {
        let friends = matches!(relation, Relation::Party | Relation::Itself);
        if !(*cast && friends) {
            return 1000;
        }
        return match mode {
            FriendlyFire::Off => 0,
            _ if relation == Relation::Itself => friendly_fire::OWN,
            FriendlyFire::Area => friendly_fire::ALLY_AREA,
            FriendlyFire::Full => 1000,
        };
    }
    let area = matches!(
        source,
        Source::Weapon { area: true, .. } | Source::Power { area: true, .. } | Source::Blast { .. }
    );
    match (relation, mode) {
        (Relation::Hostile, _) => 1000,
        (Relation::Outsider { aimed: false }, _) => 0,
        (Relation::Outsider { aimed: true }, _) if area => 0,
        (Relation::Outsider { aimed: true }, _) => 1000,
        (Relation::Party | Relation::Itself, FriendlyFire::Off) => 0,
        (Relation::Party, FriendlyFire::Area) if !area => 0,
        (Relation::Party, FriendlyFire::Area) => friendly_fire::ALLY_AREA,
        (Relation::Party, FriendlyFire::Full) => 1000,
        (Relation::Itself, _) => friendly_fire::OWN,
    }
}

/// What `blow` is worth against `target`, drawing its dice from `rng` (the
/// `authority` stream); nothing changes yet.
pub fn assess(
    blow: &Blow,
    attacker: Option<&Sheet>,
    target: &Sheet,
    mode: FriendlyFire,
    game: Game,
    rng: &mut SimRng,
) -> Assessed {
    let mut outcome = Outcome::Hit;
    // Its types took all of it: no minimum hundredth.
    let mut guarded = false;
    let mut saved = false;
    let mut damage_type = None;
    // A test's mighty player (`kjk playthrough --mighty`): its blows count
    // `MIGHTY_TIMES` over, scripts' as they are; a weapon's before its
    // target's guards, as a stronger blow (a door's hardness of 125, the
    // Sky Ramp's damaged force shield, meets ten times the blade's roll).
    let mighty = attacker.is_some_and(|sheet| sheet.flags & flags::MIGHTY != 0)
        && !matches!(blow.source, Source::Script { .. });
    let (sized, pushes) = match blow.source {
        Source::Script {
            damage,
            damage_type: kind,
            ..
        } => {
            // Through the target's guards of its type, as a weapon's or a
            // grenade's: Force lightning (`k_sp1_generic`'s EffectDamage)
            // meets energy resistance and the Force shields.
            damage_type = kind;
            let hurt = kind.map_or(i64::from(damage), |kind| {
                target.guards.take(usize::from(kind), i64::from(damage))
            });
            let hurt = hurt - hurt.max(0) * passive::damage_reduction_percent(&target.feats) / 100;
            // Zero-damage scripts (such as Evasion calling EffectDamage(0))
            // deal 0 instead of clamping to LEAST.
            guarded = hurt == 0;
            (hurt * 100, false)
        }
        Source::Death => (i64::from(DEATH_BLOW), false),
        Source::Blast { row } => match grenades::effect(row) {
            Some(effect) => {
                damage_type = Some(effect.damage_type);
                let d20 = rng.below(rules::interaction::checks::DIE) as i32 + 1;
                saved = effect
                    .dc
                    .is_some_and(|dc| grenades::reflex(target, dc, d20));
                let points = if target.race == races::DROID {
                    effect.droid_points
                } else {
                    effect.points
                };
                // Evasion leaves nothing of what a save would halve.
                let points = match saved && effect.save_halves {
                    true if passive::evades(&target.feats) => 0,
                    true => points / rules::grenades::blast::SAVE_DIVIDES,
                    false => points,
                };
                let row = usize::from(effect.damage_type);
                let hurt = target.guards.take(row, i64::from(points));
                let hurt = hurt - passive::toughness(&target.feats, game, Some(row), hurt);
                guarded = hurt == 0;
                (hurt * 100, true)
            }
            None => (0, false),
        },
        Source::Power {
            points,
            extra,
            pushes,
            damage_type: typed,
            ..
        } => {
            damage_type = typed;
            let roll = if extra > 0 {
                rng.below(u32::from(extra) + 1)
            } else {
                0
            };
            let points = i64::from(points) + i64::from(roll);
            let sized = points.saturating_mul(i64::from(target.max_hp));
            let sized =
                sized - sized.max(0) * passive::damage_reduction_percent(&target.feats) / 100;
            (sized, pushes)
        }
        Source::Weapon {
            weapon,
            cadence_ms,
            share: part,
            second,
            sure,
            ..
        } => {
            let attack = |weapon: &Weapon, rng: &mut SimRng| {
                weapon_attack(
                    weapon,
                    attacker,
                    target,
                    mighty,
                    (blow.sneak, blow.aim, sure),
                    game,
                    rng,
                )
            };
            let main = attack(&weapon, rng);
            let more = second.map(|second| {
                let more = attack(&second.weapon, rng);
                Attack {
                    centi: more.centi * i64::from(second.share) / 1000,
                    ..more
                }
            });
            if main.crit || more.is_some_and(|more| more.crit) {
                outcome = Outcome::Critical;
            }
            damage_type = main.row.map(|row| row as u8);
            guarded = main.guarded && more.is_none_or(|more| more.guarded);
            let centi = (main.centi + more.map_or(0, |more| more.centi))
                .saturating_mul(pace(cadence_ms))
                / 1000;
            (
                centi.saturating_mul(i64::from(part)) / 1000,
                !matches!(weapon.delivery, Delivery::Saber(_)),
            )
        }
    };
    let located = sized.saturating_mul(blow.location.per_mille()) / 1000;
    let share = share(blow.relation, &blow.source, target, mode);
    // Knockback by JA-equivalent points (damage × 100 / max HP), from the
    // damage before the share, capped (`rules::combat::knockback`); a hit
    // that may not harm pushes nothing either (QUIRKS.md Q-0031, fixed).
    use rules::combat::knockback;
    let equivalent = (located / i64::from(target.max_hp.max(1))).min(knockback::MOST_POINTS) as i32;
    let push = blow
        .direction
        .filter(|_| pushes && equivalent > 0 && share > 0)
        .map(|dir| {
            let speed = knockback::PER_POINT * equivalent as f32;
            (
                dir.map(|axis| axis * speed),
                (equivalent * knockback::MS_PER_POINT)
                    .clamp(knockback::LEAST_MS, knockback::MOST_MS),
            )
        });
    let damage = if share == 0 {
        outcome = Outcome::Refused;
        0
    } else if guarded {
        0
    } else {
        (located.saturating_mul(share) / 1000).max(rules::combat::damage::LEAST)
    };
    let damage = if mighty && !matches!(blow.source, Source::Weapon { .. }) {
        damage.saturating_mul(MIGHTY_TIMES)
    } else {
        damage
    };
    Assessed {
        outcome,
        damage: i32::try_from(damage).unwrap_or(i32::MAX),
        push,
        saved,
        damage_type,
    }
}

/// Who a blow lands on, as `apply` decides whether it downs or kills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Member {
    /// A character outside the party. It dies at 0 HP.
    Outsider,
    /// A companion, driven by a seat or not. It goes down at 0 HP, and a
    /// script's `EffectDeath` kills it, standing or down. That death is the
    /// story's (I30 P13): Trask dies so in his scene on the Endar Spire.
    Companion,
    /// A seat's own character, the player's. It goes down at 0 HP, and a
    /// script's `EffectDeath` downs it too. The player's character then gets
    /// up after the fight like any party member, and the whole party down is
    /// the loss. Killed for good while its companions stood, it lay dead
    /// with the game going on and nothing to end it: the pillars that guard
    /// the Rakata's settlement on South Beach kill whoever is near them, and
    /// left the player's character so (`blow1`…`blowd6`).
    Player,
}

impl Member {
    /// Whether a script's `EffectDeath` kills this character rather than
    /// downing it.
    pub fn dies_of_death(self) -> bool {
        self != Member::Player
    }
}

/// Lands an assessed hit on `state` (the target's, with its sheet, `member`
/// who it is): Min1HP holds it at 1 HP, the hit points fall, a fall or a
/// death is marked, the attacker remembered and the event recorded. At 0 HP
/// a party member is downed (I30 P11) and anyone else dies; a
/// `Source::Death` kills a companion too, downed or standing, and downs the
/// player's character (`Member`).
pub fn apply(
    blow: &Blow,
    assessed: Assessed,
    target: &Sheet,
    state: &mut Fighter,
    now: u64,
    tick: u64,
    member: Member,
) -> Resolved {
    let mut damage = assessed.damage;
    if target.flags & (flags::MIN_ONE_HP | flags::IMMORTAL) != 0 {
        damage = damage.min(state.hp.saturating_sub(100).max(0));
    }
    let death = matches!(blow.source, Source::Death);
    let kills = death && member.dies_of_death();
    // A victim held in a grapple finisher falls only when the finisher lets
    // it go (`world::grapples`): a blow that would take its last hit point
    // leaves it at 1 and marks it to die then.
    if let Some(held) = state
        .grapple
        .as_mut()
        .filter(|held| !held.grabber && !death)
    {
        held.dead |= damage > 0 && damage >= state.hp;
        damage = damage.min(state.hp.saturating_sub(100).max(0));
    }
    state.hp = state.hp.saturating_sub(damage);
    let falls = state.hp <= 0 && (state.alive() || (kills && state.downed()));
    let downed = falls && member != Member::Outsider && !kills;
    let died = falls && !downed;
    if downed {
        state.fall(now);
    } else if died {
        state.life = Life::Dead;
        state.fallen = None;
    }
    // Attacked: a hit that harms, or a foe's that does not (a plot
    // character struck still hears of it and answers, as KOTOR's
    // OnPhysicalAttacked fires: Jolee and the katarns on Kashyyyk). The
    // story's death is no attack: TSL's OnApplyDeath signals its death event
    // alone, so those about it stay at what their scene has them do.
    let attacked =
        blow.attacker.is_some() && !death && (damage > 0 || blow.relation == Relation::Hostile);
    if let Some(by) = blow.attacker.filter(|_| attacked) {
        state.last_attacker = Some((by, now));
    }
    state.record(Event {
        sequence: 0,
        tick,
        by: blow.attacker,
        result: assessed.outcome,
        location: blow.location,
        damage,
        weapon: match blow.source {
            Source::Weapon { weapon, .. } => Some(weapon.delivery),
            Source::Script { shot, .. } => shot,
            _ => None,
        },
        at: None,
        visual: None,
        wild: false,
    });
    Resolved {
        outcome: assessed.outcome,
        damage,
        push: assessed.push,
        died,
        downed,
        attacked,
    }
}
