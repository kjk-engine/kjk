//! Character creation: the character a player made, as the game makes its
//! player creature. Its scores are bought with points from a floor up to a
//! top (a raise costing the score's modifier, within
//! `rules::progression::creation::RAISE_COST`), or start at the scores its
//! class recommends (`makeable`); its first level is a
//! level of its class taken from nothing (`levels::Classes::take`, the
//! rules a level-up follows): the class's hit die and CON modifier, its
//! attack, saves and defence, the feats the class grants, the feats picked
//! (the game's picks for those left unpicked), the skill ranks bought, and
//! the feats TSL's creation grants a player besides (`Class::pc_granted`:
//! `CSWGuiFeatsCharGen::InitiateFeats` asks `AddGrantedFeats` for them
//! before the feat screen is built, so the screen shows them known and
//! never offers them as picks; `unmade_of`). It
//! knows no powers: neither game's creation offers them (TSL's Jedi first
//! level would pick two, `classpowergain.2da`; its creation screens have no
//! such step and its character is saved knowing none). It wears and holds
//! nothing (the Endar Spire's footlocker dresses it), stands at neutral
//! alignment, and is a human of the player's faction. Who it is goes to its
//! seat's persona.

use crate::combat::Sheet;
use crate::combat::sheet::{Rows, races};
use crate::levels::{Career, Choices, Classes};
use crate::persona::Persona;

/// Points to buy scores with, and the scores' range.
pub const POINTS: u8 = rules::progression::creation::POINTS;
pub const LOWEST: u8 = rules::progression::creation::LOWEST;
pub const HIGHEST: u8 = rules::progression::creation::HIGHEST;
/// Where a new character's alignment stands.
const NEUTRAL: u8 = rules::progression::creation::NEUTRAL;

/// What character creation chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Creation {
    pub persona: Persona,
    /// Strength to charisma.
    pub abilities: [u8; 6],
    /// The first level: its class, skill ranks, feats and powers picked.
    pub choices: Choices,
}

impl Creation {
    pub(crate) fn encode(&self, out: &mut crate::wire::Writer) {
        self.persona.encode(out);
        for ability in self.abilities {
            out.u8(ability);
        }
        self.choices.encode(out);
    }

    pub(crate) fn decode(
        input: &mut crate::wire::Reader,
    ) -> Result<Self, crate::wire::DecodeError> {
        let persona = Persona::decode_one(input)?;
        let abilities = input.array()?;
        let choices = Choices::decode(input)?;
        Ok(Creation {
            persona,
            abilities,
            choices,
        })
    }
}

/// What raising a score from `score` costs.
pub fn cost(score: u8) -> u8 {
    let [least, most] = rules::progression::creation::RAISE_COST;
    ((i32::from(score) - 10).div_euclid(2)).clamp(least, most) as u8
}

/// The points a score costs bought from `LOWEST`. A score below `LOWEST`
/// counts as the points that raising it to `LOWEST` would cost, taken off.
fn bought(score: u8) -> i32 {
    let costs = |scores: std::ops::Range<u8>| scores.map(|from| i32::from(cost(from))).sum::<i32>();
    if score >= LOWEST {
        costs(LOWEST..score)
    } else {
        -costs(score..LOWEST)
    }
}

/// The points `abilities` cost bought from `LOWEST`, if each is in range.
pub fn spent(abilities: &[u8; 6]) -> Option<u32> {
    abilities
        .iter()
        .map(|&score| {
            (LOWEST..=HIGHEST)
                .contains(&score)
                .then(|| bought(score) as u32)
        })
        .sum()
}

/// Whether the creation screen can make `abilities` for a class that
/// recommends `recommended` (`Class::recommended`).
///
/// The screen makes scores in two ways. The first starts every score at
/// `LOWEST` with `POINTS` to spend, and raises a score no higher than
/// `HIGHEST`. The second starts at the recommended scores with no points
/// left: quick creation, or the Recommended button. From there a score may
/// be lowered for the points it refunds and another raised with them. A
/// mod's `classes.2da` may recommend scores that cost more than `POINTS`,
/// or that lie outside `LOWEST` to `HIGHEST`. The original game takes such
/// scores as they are, and so does this check.
pub fn makeable(abilities: &[u8; 6], recommended: &[u8; 6]) -> bool {
    let total = |scores: &[u8; 6]| scores.iter().map(|&score| bought(score)).sum::<i32>();
    let bought_freely = spent(abilities).is_some_and(|spent| spent <= u32::from(POINTS));
    let from_recommended =
        abilities.iter().zip(recommended).all(|(&score, &advised)| {
            (advised.min(LOWEST)..=advised.max(HIGHEST)).contains(&score)
        }) && total(abilities) <= total(recommended);
    bought_freely || from_recommended
}

/// Why a creation is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Scores the creation screen cannot make (`makeable`).
    Scores,
    /// Its first level is not the class's to take (`Classes::take`).
    Level,
    /// A class no character starts in (`Classes::may_start`), or one the
    /// game's creation screen does not offer (`starting_classes`).
    Class,
    /// A name longer than `NAME_BYTES`.
    Name,
}

/// The longest name a character made by a player may have, in bytes.
pub const NAME_BYTES: usize = crate::snapshot::PLAYER_NAME_BYTES;

/// The `classes.2da` rows the game's creation screen offers: K1's
/// Scoundrel, Scout and Soldier, TSL's Consular, Sentinel and Guardian.
pub fn starting_classes(game: crate::combat::passive::Game) -> &'static [u8] {
    match game {
        crate::combat::passive::Game::K1 => &K1_STARTING,
        crate::combat::passive::Game::Tsl => &TSL_STARTING,
    }
}

const K1_STARTING: [u8; 3] = [0, 1, 2];
const TSL_STARTING: [u8; 3] = [3, 4, 5];

/// `sheet` for a character a guest made in `game`, refused as well for a
/// class the game's creation screen does not offer and for a name longer
/// than `NAME_BYTES`: a guest's machine sends its creation, and the host
/// takes only what its own creation screen could have made.
pub fn sheet_in(
    classes: &Classes,
    game: crate::combat::passive::Game,
    creation: &Creation,
    faction: u8,
) -> Result<(Sheet, Career, u8), Refused> {
    if !starting_classes(game).contains(&creation.choices.class) {
        return Err(Refused::Class);
    }
    if creation.persona.name.len() > NAME_BYTES {
        return Err(Refused::Name);
    }
    sheet(classes, creation, faction)
}

/// The sheet and career `creation` starts with, and the skill points it
/// leaves unspent: a level-0 character of its scores, of `faction`, taking
/// its first level. Refused for scores the creation screen cannot make,
/// for a class no character starts in (`Classes::may_start`) and for a
/// first level the class does not offer.
pub fn sheet(
    classes: &Classes,
    creation: &Creation,
    faction: u8,
) -> Result<(Sheet, Career, u8), Refused> {
    if !classes.may_start(creation.choices.class) {
        return Err(Refused::Class);
    }
    let recommended = classes
        .classes
        .get(usize::from(creation.choices.class))
        .map_or([LOWEST; 6], |class| class.recommended);
    if !makeable(&creation.abilities, &recommended) {
        return Err(Refused::Scores);
    }
    first_level(classes, creation.abilities, faction, &creation.choices).ok_or(Refused::Level)
}

/// The first level of `choices.class` taken by a character of `abilities`
/// and `faction` made from nothing: the level's picks are `choices`, and
/// the game's own for those left unpicked, with no powers. The sheet, the
/// career and the skill points left unspent, or `None` when the level is
/// not the class's to take. Character creation and the Debug Mode
/// terminal's rebuild (`world::arena::edits`) both make a first level so.
pub fn first_level(
    classes: &Classes,
    abilities: [u8; 6],
    faction: u8,
    choices: &Choices,
) -> Option<(Sheet, Career, u8)> {
    let class = choices.class;
    let unmade = unmade_of(classes, class, abilities, faction);
    let none = Career::new();
    let choices = Choices {
        powers: Vec::new(),
        ..classes.complete(&unmade, &none, choices)
    };
    let (mut sheet, career, unspent) = classes.take(&unmade, &none, &choices, 0)?;
    for &feat in pc_granted(classes, class) {
        crate::combat::passive::learn(&mut sheet, feat, 0);
    }
    Some((sheet, career, unspent))
}

/// The feats TSL's creation grants a player of `class` besides its class's
/// own (`Class::pc_granted`); none in K1.
fn pc_granted(classes: &Classes, class: u8) -> &[u16] {
    classes
        .classes
        .get(usize::from(class))
        .map_or(&[], |of| of.pc_granted.as_slice())
}

/// A character of `abilities` and `faction` before its first level of
/// `class`, as the creation screens see it (`unmade`): it already knows the
/// feats TSL's creation grants a player of that class (`pc_granted`), so
/// its first level neither offers them nor picks them for it.
pub fn unmade_of(classes: &Classes, class: u8, abilities: [u8; 6], faction: u8) -> Sheet {
    let mut sheet = unmade(abilities, faction);
    for &feat in pc_granted(classes, class) {
        sheet.feats.insert(feat);
    }
    sheet
}

/// A character of `abilities` and `faction` before its first level: level
/// 0, no hit points, nothing known, worn or held.
pub fn unmade(abilities: [u8; 6], faction: u8) -> Sheet {
    Sheet {
        abilities,
        level: 0,
        max_hp: 0,
        faction,
        race: races::HUMAN,
        feats: Rows::default(),
        good_evil: NEUTRAL,
        ..Sheet::commoner()
    }
}
