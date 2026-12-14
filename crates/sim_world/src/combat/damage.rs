//! Shared damage pipeline data types (`Source`, `Blow`, `Outcome`, `Visual`,
//! `FriendlyFire`, `Relation`, `PreResolved`, `Second`, `Assessed`, `Resolved`, `Taken`).

use sim_core::SimId;
use sim_core::hooks::{SourceKind, StatusRequest};
use sim_core::wire::{ByteReader, DecodeError, Writer};

use crate::combat::ROUND_MS;
use crate::combat::sheet::{Delivery, Weapon};
use crate::location::Location;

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
        self == FriendlyFire::Off && matches!(relation, Relation::Itself | Relation::Party)
    }
}

/// How the attacker stands to the target (`module::relation`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    Itself,
    Party,
    Hostile,
    Outsider { aimed: bool },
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
}

impl Source {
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

/// Whether `sheet` has a lightsaber in its right hand.
#[inline]
fn has_right_saber(sheet: &crate::combat::sheet::Sheet) -> bool {
    matches!(
        sheet.weapons[0].map(|weapon| weapon.delivery),
        Some(Delivery::Saber(_))
    )
}

/// Active TSL Form for `sheet`, or 0 when none is active.
#[inline]
fn active_form(sheet: &crate::combat::sheet::Sheet) -> u16 {
    combat_rules::forms::active_realtime(sheet.form, has_right_saber(sheet))
}

/// The weapon in `hand` of `sheet` with Form, Force Redirection, and passive
/// feat bonuses applied.
#[inline]
pub fn in_hand_with_rules(
    sheet: &crate::combat::sheet::Sheet,
    hand: u8,
    book: &rules::RuleBook,
) -> Weapon {
    let mut weapon = sheet.held(hand);
    let form = active_form(sheet);
    let damage = combat_rules::forms::damage_bonus_with_rules(form, book);
    if damage != 0 {
        weapon.damage_bonus = weapon.damage_bonus.saturating_add(damage);
    }
    let mult = combat_rules::forms::crit_mult_bonus_with_rules(form, book);
    if mult != 0 {
        weapon.crit_mult = weapon.crit_mult.saturating_add(mult);
    }
    weapon.crit_threat = combat_rules::forms::apply_weapon_threat_realtime_with_rules(
        form,
        weapon.crit_threat,
        book,
    );
    let deflect = combat_rules::forms::deflection_with_rules(form, book)
        .saturating_add(combat_rules::deflect::force_redirection_bonus_with_rules(
            &sheet.powers,
            book,
        ))
        .saturating_add(if matches!(weapon.delivery, Delivery::Saber(_)) {
            crate::combat::passive::deflect_bonus_with_rules(sheet, book)
        } else {
            0
        });
    weapon.deflect = weapon.deflect.saturating_add(deflect);
    let aim = crate::combat::passive::hand_attack_with_rules(sheet, hand, book);
    weapon.attack_bonus = (i32::from(weapon.attack_bonus) + aim).clamp(-128, 127) as i8;
    weapon
}

/// The weapon in `hand` of `sheet` for `fighter`, including battle stim damage.
#[inline]
pub fn fighter_in_hand_with_rules(
    sheet: &crate::combat::sheet::Sheet,
    fighter: &crate::combat::Fighter,
    hand: u8,
    book: &rules::RuleBook,
) -> Weapon {
    let mut weapon = in_hand_with_rules(sheet, hand, book);
    let bonus = match fighter.pack.stim() {
        Some(crate::combat::items::Stim::Battle { bonus, .. }) => bonus as i8,
        _ => 0,
    };
    weapon.damage_bonus = weapon.damage_bonus.saturating_add(bonus);
    weapon
}

/// The weapon in `fighter`'s active hand, including battle stim damage.
#[inline]
pub fn held_with_rules(
    sheet: &crate::combat::sheet::Sheet,
    fighter: &crate::combat::Fighter,
    book: &rules::RuleBook,
) -> Weapon {
    fighter_in_hand_with_rules(sheet, fighter, fighter.hand, book)
}
