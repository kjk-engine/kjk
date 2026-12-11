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
use crate::hooks::{DamageSite, SourceKind, StatusRequest};
use crate::inventory::properties::OWN_TYPE;
use crate::rng::SimRng;
use crate::snapshot::SimId;

/// I22's pace constant P (C2).
pub const PACE: i64 = rules::combat::damage::PACE;
/// KOTOR's round: the time the pace is measured against.
pub use crate::combat::ROUND_MS;
/// The cadence a whole roll is paced at (ms): KOTOR's round over P.
pub const WHOLE_CADENCE_MS: u32 = (ROUND_MS / PACE as u64) as u32;

/// [`WHOLE_CADENCE_MS`] reading a live [`rules::RuleBook`].
pub fn whole_cadence_ms(book: &rules::RuleBook) -> u32 {
    (book.combat.timing.round_ms / book.combat.damage.pace as u64) as u32
}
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
    /// A blow a `[sim]` mod resolved itself (PR 5.1): its own attack roll,
    /// its own damage and its own outcome (`PreResolved`).
    PreResolved(PreResolved),
}

/// A blow a `[sim]` mod resolved itself (`Source::PreResolved`, PR 5.1).
///
/// The game skips its own attack roll, its weapon damage and its scaling by
/// the attack's speed and by where the blow struck. The friendly-fire
/// rules, the mods' damage hooks and the options' damage multipliers (when
/// `scales_difficulty`) still apply. The target's damage immunities and
/// resistances of the blow's type and its energy shield apply too, unless
/// the blow is `mitigated`. A blow whose outcome does not land
/// (`Outcome::lands`: a miss, a dodge, a parry) deals no damage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreResolved {
    /// Whole hit points the blow deals before the target's resistances.
    pub damage: i32,
    /// The damage type (a `sheet::DAMAGE_TYPES` row), if the blow is typed.
    pub damage_type: Option<u8>,
    /// What struck, for the view's sparks and sounds, if anything did.
    pub delivery: Option<Delivery>,
    /// How the blow came out.
    pub outcome: Outcome,
    /// Whether the blow counts as a weapon's attack: it reports its outcome
    /// to the attacker's scripts (`GetLastAttackResult`), counts a kill for
    /// Fury, breaks a mind trick and bashes doors and placeables.
    pub weapon_like: bool,
    /// Whether a damage shield on the target strikes back at the attacker.
    pub triggers_shields: bool,
    /// Whether the story stages the blow: a death by it plays the dying
    /// clip where the body stands.
    pub stages_death: bool,
    /// Whether the options' damage multipliers scale the blow.
    pub scales_difficulty: bool,
    /// Whether the mod already took the target's damage immunities, damage
    /// resistances and energy shield off `damage`. The game then skips
    /// them, so that they do not reduce the blow a second time, and drains
    /// `shield_drain` points from the target's shield instead.
    pub mitigated: bool,
    /// The points a `mitigated` blow drains from the target's energy
    /// shield. A blow that is not `mitigated` ignores it.
    pub shield_drain: u16,
    /// Whether this blow is attack index 0 of a Classic combat round (used to
    /// gate first-attack riders such as Assassin Protocol and unarmed knockback).
    pub first_attack: bool,
    /// Whether this blow was made with the off-hand weapon.
    pub off_hand: bool,
}

/// What each kind of blow does. Code outside this module asks these
/// questions and does not match on the variants, so that a new kind of blow
/// needs an answer here and nowhere else.
impl Source {
    /// Whether the blow is a weapon's attack: a blade's, a gun's, fists' or a
    /// beast's claws. Only such a blow can be a sneak attack, roll its
    /// weapon's on-hit properties, report an attack result to the attacker's
    /// AI and count a kill for Fury.
    pub fn is_weapon_like(&self) -> bool {
        match self {
            Source::Weapon { .. } => true,
            Source::PreResolved(blow) => blow.weapon_like,
            _ => false,
        }
    }

    /// The weapon of a weapon's attack, and `None` for any other blow.
    pub fn weapon(&self) -> Option<Weapon> {
        match self {
            Source::Weapon { weapon, .. } => Some(*weapon),
            _ => None,
        }
    }

    /// Whether a damage shield on the target strikes back at the attacker.
    /// Only a weapon's attack makes a shield strike back.
    pub fn triggers_shields(&self) -> bool {
        match self {
            Source::Weapon { .. } => true,
            Source::PreResolved(blow) => blow.triggers_shields,
            _ => false,
        }
    }

    /// Whether the blow is another character's attack: a weapon's attack or
    /// a grenade's blast. Such a blow breaks a mind trick even when it deals
    /// no damage, and it bashes doors and placeables.
    pub fn is_attack(&self) -> bool {
        match self {
            Source::Weapon { .. } | Source::Blast { .. } => true,
            Source::PreResolved(blow) => blow.weapon_like,
            _ => false,
        }
    }

    /// Whether the blow is a grenade's blast.
    pub fn is_blast(&self) -> bool {
        matches!(self, Source::Blast { .. })
    }

    /// Whether the blow is a script's effect: its `EffectDamage` or its
    /// `EffectDeath`. A script's effect hurts any door or placeable that can
    /// break.
    pub fn is_scripted(&self) -> bool {
        matches!(self, Source::Script { .. } | Source::Death)
    }

    /// Whether the blow is the story's death, a script's `EffectDeath`.
    pub fn is_death(&self) -> bool {
        matches!(self, Source::Death)
    }

    /// Whether the story stages the blow: a script's own staged
    /// `EffectDamage` or its `EffectDeath`. A death by such a blow plays the
    /// dying clip where the body stands.
    pub fn stages_death(&self) -> bool {
        match self {
            Source::Script { staged, .. } => *staged,
            Source::Death => true,
            Source::PreResolved(blow) => blow.stages_death,
            _ => false,
        }
    }

    /// Whether the options' damage multipliers scale the blow. They scale
    /// every blow except one the story stages, so that a scene plays out as
    /// written. A `[sim]` mod's blow says itself.
    pub fn scales_difficulty(&self) -> bool {
        match self {
            Source::PreResolved(blow) => blow.scales_difficulty,
            _ => !self.stages_death(),
        }
    }

    /// The points to drain from the target's energy shield when a `[sim]`
    /// mod already applied the target's immunities, resistances and shield
    /// itself (`PreResolved::mitigated`), and `None` for every other blow.
    pub fn mod_mitigated(&self) -> Option<u16> {
        match self {
            Source::PreResolved(blow) if blow.mitigated => Some(blow.shield_drain),
            _ => None,
        }
    }

    /// What struck: a weapon's attack its weapon's delivery, a scripted
    /// shot or a scene's blow the weapon it came from, and any other blow
    /// nothing.
    pub fn delivery(&self) -> Option<Delivery> {
        match self {
            Source::Weapon { weapon, .. } => Some(weapon.delivery),
            Source::Script { shot, .. } => *shot,
            Source::PreResolved(blow) => blow.delivery,
            _ => None,
        }
    }

    /// The kind of blow, as a mod hook sees it (`crate::hooks`).
    pub fn kind(&self) -> SourceKind {
        match self {
            Source::Weapon { .. } => SourceKind::Weapon,
            Source::Power { .. } => SourceKind::Power,
            Source::Script { .. } => SourceKind::Script,
            Source::Blast { .. } => SourceKind::Blast,
            Source::Death => SourceKind::Death,
            // The mods' ABI has no kind of its own for it (`mod_abi`): a
            // weapon-like blow is a weapon's, any other a script's.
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
    /// The lasting effect a damage hook asked to put on the target
    /// (`crate::hooks`), if any.
    pub status: Option<StatusRequest>,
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
        Taken::new_with_rules(party, enemies, &rules::DEFAULTS)
    }

    /// [`Taken::new`] reading a live [`rules::RuleBook`].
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
        self.scaled_with_rules(damage, party, &rules::DEFAULTS)
    }

    /// [`Taken::scaled`] reading a live [`rules::RuleBook`].
    pub fn scaled_with_rules(self, damage: i32, party: bool, book: &rules::RuleBook) -> i32 {
        let percent = if party { self.party } else { self.enemies };
        if damage <= 0 || percent == 100 {
            return damage;
        }
        let scaled = i64::from(damage) * i64::from(percent) / 100;
        i32::try_from(scaled.max(book.combat.damage.least)).unwrap_or(i32::MAX)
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
    attack_bonus_with_rules(sheet, weapon, game, &rules::DEFAULTS)
}

/// [`attack_bonus`] reading a live [`rules::RuleBook`].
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
    odds_with_rules(attacker, weapon, target, game, &rules::DEFAULTS)
}

/// [`odds`] reading a live [`rules::RuleBook`].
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
    confirming_with_rules(attacker, (attack, defence), &rules::DEFAULTS)
}

/// [`confirming`] reading a live [`rules::RuleBook`].
pub fn confirming_with_rules(
    attacker: &Sheet,
    (attack, defence): (i32, i32),
    book: &rules::RuleBook,
) -> (i32, i32) {
    (attack + forms::confirm_with_rules(attacker, book), defence)
}

/// A weapon hit's own roll (whole points): its dice, its bonus dice and
/// its item bonus, with its attacker's STR (`strength`), its
/// specialization's bonus, Precise Shot's with a ranged weapon
/// (`passive::precise_shot`) and Unarmed Specialist's dice with fists
/// (`passive::unarmed_dice`); at least `rules::combat::damage::LEAST_ROLL`.
pub fn weapon_roll(weapon: &Weapon, attacker: Option<&Sheet>, die: Die<'_>) -> i64 {
    weapon_roll_with_rules(weapon, attacker, die, &rules::DEFAULTS)
}

/// [`weapon_roll`] reading a live [`rules::RuleBook`].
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

/// The weapon `sheet` fights with in `hand` (0 right, 1 left; an empty
/// hand fights with the right's weapon, else with fists). It is the item
/// as TSL's Form in use changes it (`forms::weapon`). Its deflection gains
/// what the Form and Force Redirection add. Its attack bonus gains what the
/// hands' feats do to its aim (`passive::hand_attack`).
pub fn in_hand(sheet: &Sheet, hand: u8) -> Weapon {
    in_hand_with_rules(sheet, hand, &rules::DEFAULTS)
}

/// [`in_hand`] reading a live [`rules::RuleBook`].
pub fn in_hand_with_rules(sheet: &Sheet, hand: u8, book: &rules::RuleBook) -> Weapon {
    let mut weapon = forms::weapon_with_rules(sheet, sheet.held(hand), book);
    let deflect = forms::deflection_with_rules(sheet, book)
        .saturating_add(crate::combat::force::deflection::bonus_with_rules(
            sheet, book,
        ))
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
/// the target's guards (whole points). It is the hit's own roll
/// (`weapon_roll`) and the damage of other types the weapon's properties
/// add, once with every die at 1 and once with every die at its highest.
/// KOTOR 2's equip screen shows this range under the weapon.
pub fn damage_range(sheet: &Sheet, weapon: &Weapon) -> (i64, i64) {
    damage_range_with_rules(sheet, weapon, &rules::DEFAULTS)
}

/// [`damage_range`] reading a live [`rules::RuleBook`].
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

/// KOTOR's chance to hit, in thousandths (C1, `rules::combat::margin`).
pub fn margin(attack_bonus: i32, defence: i32) -> i64 {
    margin_with_rules(attack_bonus, defence, &rules::DEFAULTS)
}

/// [`margin`] reading a live [`rules::RuleBook`].
pub fn margin_with_rules(attack_bonus: i32, defence: i32, book: &rules::RuleBook) -> i64 {
    let m = &book.combat.margin;
    (i64::from(m.base + attack_bonus - defence) * 1000 / m.step).clamp(m.least, m.most)
}

/// KOTOR's chance that `attacker`'s `weapon` hits `target`, in thousandths
/// (`odds` through `margin`).
pub fn chance(attacker: &Sheet, weapon: &Weapon, target: &Sheet, game: Game) -> i64 {
    chance_with_rules(attacker, weapon, target, game, &rules::DEFAULTS)
}

/// [`chance`] reading a live [`rules::RuleBook`].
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
    book: &rules::RuleBook,
) -> Attack {
    let odds = attacker.map(|sheet| {
        let (attack, defence) = odds_with_rules(sheet, weapon, target, game, book);
        (attack + aim, defence)
    });
    let p = match odds {
        Some((attack, defence)) if !sure => margin_with_rules(attack, defence, book),
        _ => 1000,
    };
    let p = if mighty && game == Game::Tsl {
        p.max(book.combat.margin.most)
    } else {
        p
    };
    let roll = weapon_roll_with_rules(weapon, attacker, &mut stream_die(rng), book);
    let roll = if mighty {
        roll.saturating_mul(book.combat.damage.mighty_times)
    } else {
        roll
    };
    let die_sides = book.interaction.checks.die;
    let d20 = i64::from(rng.below(die_sides)) + 1;
    let confirm = attacker
        .zip(odds)
        .map(|(sheet, odds)| confirming_with_rules(sheet, odds, book));
    let crit = critical(d20, weapon, target, confirm, &mut || {
        i64::from(rng.below(die_sides)) + 1
    });
    let (hurt, row) = weapon_damage_with_rules(
        weapon,
        attacker,
        target,
        roll,
        crit,
        sneak,
        game,
        &mut stream_die(rng),
        book,
    );
    Attack {
        centi: hurt * 100 * p / 1000,
        crit,
        row,
        guarded: hurt == 0,
    }
}

/// Guaranteed minimum damage (centi-HP) a weapon hit delivers to `target`
/// at `cadence_ms` and `share` (thousandths), assuming every die rolls 1,
/// no critical hit, and no sneak attack bonus (zero RNG consumption).
/// Used by `world::sabers` to deliver already-lethal saber passes right as
/// the blade cleaves across a target rather than waiting for exit (Option A).
#[allow(clippy::too_many_arguments)]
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

/// What a death effect (`EffectDeath`, `Source::Death`) takes, in
/// hundredths of an HP: more than any body has, so it always kills. No
/// damage roll comes near it, so an HP loss this large was a death effect's.
pub const DEATH_BLOW: i32 = i32::MAX;

/// The pace factor for an attack of `cadence_ms`, in thousandths (C2).
pub fn pace(cadence_ms: u32) -> i64 {
    pace_with_rules(cadence_ms, &rules::DEFAULTS)
}

/// [`pace`] reading a live [`rules::RuleBook`].
pub fn pace_with_rules(cadence_ms: u32, book: &rules::RuleBook) -> i64 {
    book.combat.damage.pace * i64::from(cadence_ms) * 1000 / book.combat.timing.round_ms as i64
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
    share_with_rules(relation, source, target, mode, &rules::DEFAULTS)
}

/// [`share`] reading a live [`rules::RuleBook`].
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
    // A script's damage hurts whoever it names, friend or foe, but not a
    // plot creature (as Aurora's `EffectDamage`).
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
        (Relation::Hostile, _) => 1000,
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
    assess_with_rules(
        blow,
        attacker,
        target,
        mode,
        game,
        rng,
        &rules::DEFAULTS,
        DamageSite::none(),
    )
}

/// [`assess`] reading a live [`rules::RuleBook`], with the damage hooks of
/// `hooked` run on the final damage of a hit that is not refused. The hooks
/// never run on the story's death (`Source::Death`).
#[allow(clippy::too_many_arguments)]
pub fn assess_with_rules(
    blow: &Blow,
    attacker: Option<&Sheet>,
    target: &Sheet,
    mode: FriendlyFire,
    game: Game,
    rng: &mut SimRng,
    book: &rules::RuleBook,
    mut hooked: DamageSite<'_>,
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
            let hurt = hurt
                - hurt.max(0) * passive::damage_reduction_percent_with_rules(&target.feats, book)
                    / 100;
            // Zero-damage scripts (such as Evasion calling EffectDamage(0))
            // deal 0 instead of clamping to LEAST.
            guarded = hurt == 0;
            (hurt * 100, false)
        }
        Source::Death => (i64::from(DEATH_BLOW), false),
        // A `[sim]` mod rolled the attack and sized the blow. Only the
        // target's guards of its type stand between it and the target, and
        // not even those when the mod applied them itself.
        Source::PreResolved(resolved) => {
            outcome = resolved.outcome;
            damage_type = resolved.damage_type;
            let damage = i64::from(resolved.damage);
            let hurt = match resolved.damage_type {
                _ if !resolved.outcome.lands() => 0,
                Some(kind) if !resolved.mitigated => target.guards.take(usize::from(kind), damage),
                _ => damage,
            };
            guarded = hurt <= 0;
            (hurt.max(0) * 100, false)
        }
        Source::Blast { row } => match grenades::effect_with_rules(row, book) {
            Some(effect) => {
                damage_type = Some(effect.damage_type);
                let d20 = rng.below(book.interaction.checks.die) as i32 + 1;
                saved = grenades::save_with_rules(target, &effect, d20, book);
                let points = if target.race == races::DROID {
                    effect.droid_points
                } else {
                    effect.points
                };
                // In KOTOR 2, Evasion leaves nothing of what a successful
                // Reflex save would halve. KOTOR 1 has no grenade Evasion.
                let points = match saved && effect.save_halves {
                    true if game == Game::Tsl
                        && effect.save_index == 1
                        && passive::evades(&target.feats) =>
                    {
                        0
                    }
                    true => points / book.grenades.blast.save_divides,
                    false => points,
                };
                let row = usize::from(effect.damage_type);
                let hurt = target.guards.take(row, i64::from(points));
                let hurt = hurt
                    - passive::toughness_with_rules(&target.feats, game, Some(row), hurt, book);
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
            let sized = sized
                - sized.max(0) * passive::damage_reduction_percent_with_rules(&target.feats, book)
                    / 100;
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
                    book,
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
                .saturating_mul(pace_with_rules(cadence_ms, book))
                / 1000;
            (
                centi.saturating_mul(i64::from(part)) / 1000,
                !matches!(weapon.delivery, Delivery::Saber(_)),
            )
        }
    };
    // Where the blow struck scales it, but for a `[sim]` mod's blow, which
    // the mod sized whole.
    let located = if matches!(blow.source, Source::PreResolved(_)) {
        sized
    } else {
        sized.saturating_mul(blow.location.per_mille_with_rules(book)) / 1000
    };
    let share = share_with_rules(blow.relation, &blow.source, target, mode, book);
    // Knockback by JA-equivalent points (damage × 100 / max HP), from the
    // damage before the share, capped (`rules::combat::knockback`); a hit
    // that may not harm pushes nothing either (QUIRKS.md Q-0031, fixed).
    let kb = &book.combat.knockback;
    let equivalent = (located / i64::from(target.max_hp.max(1))).min(kb.most_points) as i32;
    let push = blow
        .direction
        .filter(|_| pushes && equivalent > 0 && share > 0)
        .map(|dir| {
            let speed = kb.per_point * equivalent as f32;
            (
                dir.map(|axis| axis * speed),
                (equivalent * kb.ms_per_point).clamp(kb.least_ms, kb.most_ms),
            )
        });
    let damage = if share == 0 {
        outcome = Outcome::Refused;
        0
    } else if guarded {
        0
    } else {
        (located.saturating_mul(share) / 1000).max(book.combat.damage.least)
    };
    let damage = if mighty && !matches!(blow.source, Source::Weapon { .. }) {
        damage.saturating_mul(book.combat.damage.mighty_times)
    } else {
        damage
    };
    let damage = i32::try_from(damage).unwrap_or(i32::MAX);
    let (damage, status) = if hooked.runs_on(blow) && outcome.lands() {
        hooked.run(blow, damage, damage_type)
    } else {
        (damage, None)
    };
    Assessed {
        outcome,
        damage,
        push,
        saved,
        damage_type,
        status,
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
        weapon: blow.source.delivery(),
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
