//! KOTOR's melee round between creatures as K1's executable plays it: which
//! clip the attacker swings and which its target answers with, and when the
//! blow lands (`context/artifacts/2026-10-24-gang-war/EXE.md`).
//!
//! - **The round.** It is choreographed when both sides hold a blade in the
//!   right hand (no stun baton, no gun, not bare hands): the attacker swings
//!   its class's cinematic set, `c<class>a1` to `c<class>a5`. Any other
//!   round is plain, `g<class>a1` or `g<class>a2`; one against a creature
//!   model (a beast's own bones) the melee set, `m<class>a1` or `m<class>a2`.
//!   A stun baton swings `g1a1` or `g1a2` against anyone; bare hands
//!   `g8a1` or `g8a2`. (A creature model attacker strikes by its own
//!   clips, `world::strikes`, not by these rounds.)
//! - **The pace.** Each fighter attacks once a round (`ROUND_MS`), a duel's
//!   two in turn half a round apart (`HALF_ROUND_MS`), as the executable's
//!   round holds one attack action a side of 1500 ms.
//! - **A feat attack** swings its feat's own clip by the attacker's class
//!   (`feat_swing`): a baton's Critical Strike and Power Attack `g1a1`, its
//!   Flurry `g1a2`; a blade's `f<class>a1` to `f<class>a4`. KOTOR 2 has a
//!   clip for each rank of the first three and names them with a letter at
//!   the end, `f<class>a1a` for the basic feat, then `b` and `c`.
//! - **The answer.** `combatanimations.2da`, by the swing's
//!   `animations.2da` row, names the target's clip for a parry, a dodge and
//!   a hit by the target's class (a creature model's is 0), and the
//!   moment (`hit1`, ms into the swing) the blow lands. A cell left empty
//!   plays nothing. A hit plays the damage cell; a round's miss the parry
//!   cell for a target holding a blade or a baton, else the dodge
//!   [verify: the executable's roll between them]; a script's result
//!   (`CutsceneAttack`) names its own.
//!
//! Rows are `animations.2da`'s: the views draw a row's own clip by its name.
//! The table is the game's (`Table`, `script::Library::with_rounds`); the
//! choice rules are the executable's.

use std::collections::BTreeMap;

use crate::combat::Delivery;
use crate::combat::sheet::Sheet;

/// A cell or row the table leaves empty.
pub const NONE: u16 = u16::MAX;
/// Weapon classes past the last (`combatanimations.2da`'s columns `…0` to
/// `…8`).
pub const CLASSES: usize = 9;
/// Bare hands' class.
pub const UNARMED: u8 = 8;
/// Half a round (ms): an attack action's length, the moment a blow lands
/// into a swing the table has none for (a gun's), and how far apart a
/// duel's two attacks begin.
pub const HALF_ROUND_MS: u16 = (crate::combat::ROUND_MS / 2) as u16;
/// A creature model's class, as its target's column reads it.
pub const CREATURE: u8 = 0;

/// How a target answers a blow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Parry = 0,
    Dodge = 1,
    Damage = 2,
}

impl Answer {
    /// A round's answer for a blow that `landed` or not on `target`.
    pub fn of_round(landed: bool, target: Side) -> Answer {
        let armed = matches!(
            target.sheet.main_weapon().delivery,
            Delivery::Melee | Delivery::Saber(_) | Delivery::Baton
        );
        match landed {
            true => Answer::Damage,
            false if armed && !target.creature => Answer::Parry,
            false => Answer::Dodge,
        }
    }
}

/// One row of `combatanimations.2da`: when the blow lands (ms into the
/// swing, `NONE` where the row gives none) and the target's clip (an
/// `animations.2da` row, `NONE` for none) by its class and `Answer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answers {
    pub hit_ms: u16,
    pub cells: [[u16; 3]; CLASSES],
}

/// The game's tables a round reads: the attack clips' `animations.2da`
/// rows by name, and `combatanimations.2da` by the swing's row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table {
    pub rows: BTreeMap<String, u16>,
    pub answers: BTreeMap<u16, Answers>,
}

/// The kind of round, as the executable tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Round {
    Choreographed,
    Plain,
    /// A choreographed one with a creature model on a side.
    Creature,
}

/// A side of a round: its sheet and whether its body is a creature model
/// (`appearance.2da` model type S or L).
#[derive(Clone, Copy)]
pub struct Side<'a> {
    pub sheet: &'a Sheet,
    pub creature: bool,
}

impl Side<'_> {
    /// Its weapon class (`Sheet::wield_number`); a creature model's target
    /// column is `CREATURE`.
    fn class(&self) -> u8 {
        if self.creature {
            CREATURE
        } else {
            self.sheet.wield_number()
        }
    }

    /// A ranged weapon (blaster) in the right hand.
    fn ranged(&self) -> bool {
        self.sheet.main_weapon().delivery.ranged()
    }

    /// A blade in the right hand: no baton, gun or bare hands.
    fn blade(&self) -> bool {
        matches!(
            self.sheet.main_weapon().delivery,
            Delivery::Melee | Delivery::Saber(_)
        )
    }
}

/// The round `by` fights `target` in.
pub fn round(by: Side, target: Side) -> Round {
    if by.creature || target.creature {
        Round::Creature
    } else if by.blade() && target.blade() {
        Round::Choreographed
    } else {
        Round::Plain
    }
}

/// How many swings a round's set has (`variant` runs from 1).
pub fn variants(round: Round) -> u8 {
    match round {
        Round::Choreographed => 5,
        _ => 2,
    }
}

/// The swing's clip name for an attacker of `class` in `round`.
pub fn swing_name(class: u8, round: Round, variant: u8) -> String {
    let set = match (class, round) {
        (2..=4, Round::Choreographed) => 'c',
        (2..=4, Round::Creature) => 'm',
        _ => 'g',
    };
    format!("{set}{class}a{variant}")
}

/// Ordered clip-name candidates for a feat attack by an attacker of `class`,
/// from the feat's own rank (KOTOR 2's `c`, `b` or `a`) down to KOTOR 1's one
/// clip for all ranks, which has no letter.
pub fn feat_swing_candidates(feat: u16, class: u8) -> Vec<String> {
    use crate::combat::sheet::feats;
    if feats::RAPID_SHOT.contains(&feat) {
        return match class {
            0 | 5..=9 => vec![format!("b{class}a2")],
            _ => Vec::new(),
        };
    }
    if feats::POWER_BLAST.contains(&feat) || feats::SNIPER_SHOT.contains(&feat) {
        return match class {
            0 | 5..=9 => vec![format!("b{class}a1")],
            _ => Vec::new(),
        };
    }
    let tier_of = |ranks: &[u16; 3]| ranks.iter().position(|&id| id == feat);
    let (n, tier) = if let Some(t) = tier_of(&feats::CRITICAL_STRIKE) {
        (1, t)
    } else if let Some(t) = tier_of(&feats::FLURRY_RANKS) {
        (2, t)
    } else if let Some(t) = tier_of(&feats::POWER_ATTACK) {
        (3, t)
    } else if feats::FORCE_JUMP.contains(&feat) {
        (4, 0)
    } else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let push_tiers = |out: &mut Vec<String>, prefix: &str| {
        if n != 4 {
            let ranks = ['a', 'b', 'c'].iter().take(tier + 1).rev();
            out.extend(ranks.map(|rank| format!("{prefix}{n}{rank}")));
        }
        out.push(format!("{prefix}{n}"));
    };
    match class {
        1 if n == 2 => out.push("g1a2".into()),
        1 if n != 4 => out.push("g1a1".into()),
        2..=4 => push_tiers(&mut out, &format!("f{class}a")),
        UNARMED if n != 4 => {
            push_tiers(&mut out, "f10a");
            out.push(format!("g10a{n}"));
            out.push(format!("g8a{n}"));
            out.push("g8a1".into());
        }
        _ => {}
    }
    out
}

/// The feat attack the clip `name` (lowercase) swings, by its number: 1
/// Critical Strike, 2 Flurry, 3 Power Attack, 4 the Force Jump. It reads the
/// names of both games, `f<class>a<number>` and KOTOR 2's with the letter of
/// the feat's rank at the end. None for any other clip.
pub fn feat_attack_of(name: &str) -> Option<u8> {
    let (class, attack) = name.strip_prefix('f')?.split_once('a')?;
    if class.is_empty() || !class.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match attack.as_bytes() {
        [n @ b'1'..=b'4'] | [n @ b'1'..=b'3', b'a'..=b'c'] => Some(n - b'0'),
        _ => None,
    }
}

impl Table {
    /// The `animations.2da` row of the clip named `name`.
    #[inline]
    pub fn row(&self, name: &str) -> Option<u16> {
        self.rows.get(name).copied()
    }

    /// The row of the clip the feat attack `feat` swings for an attacker of
    /// `class`: the first of `feat_swing_candidates` the table has.
    pub fn feat_row(&self, feat: u16, class: u8) -> Option<u16> {
        feat_swing_candidates(feat, class)
            .iter()
            .find_map(|name| self.row(name))
    }

    /// The row `by` swings or fires at `target`: its feat's clip where it uses
    /// one that has one (trying TSL tier-specific clips before lower tiers),
    /// else for ranged weapons `b{class}a{variant}` (falling back to `b{class}a1`,
    /// e.g. `b0a1` for blaster-armed battle droids so they never play melee
    /// `g0a1`/`g0a2`), else its melee round set at the `variant` drawn by `die`
    /// (1 to the set's size).
    pub fn swing(
        &self,
        (by, target): (Side, Side),
        feat: Option<u16>,
        die: impl FnOnce(u8) -> u8,
    ) -> Option<u16> {
        let class = by.class();
        if let Some(row) = feat.and_then(|feat| self.feat_row(feat, class)) {
            return Some(row);
        }
        if by.ranged() {
            let v = die(2);
            let preferred = format!("b{class}a{v}");
            let fallback = format!("b{class}a1");
            return self
                .row(&preferred)
                .or_else(|| self.row(&fallback))
                .or_else(|| self.row("b0a1"));
        }
        let round = round(by, target);
        self.row(&swing_name(class, round, die(variants(round))))
    }

    /// The clip `target` answers swing `row` with as `answer`; none where
    /// the table leaves it empty, or has no column for the target's class (a
    /// heavy repeater's 9, past `combatanimations.2da`'s `…8`: the Unknown
    /// World's dark way had a Sith trooper holding one struck [verify the
    /// executable's answer]).
    #[inline]
    pub fn answer(&self, row: u16, answer: Answer, target: Side) -> Option<u16> {
        let class = target.class();
        let cell = self.answers.get(&row)?.cells.get(usize::from(class))?[answer as usize];
        (cell != NONE).then_some(cell)
    }

    /// When swing `row`'s blow lands (ms into it): its `hit1`; none for a
    /// row the table gives no moment (a gun's).
    #[inline]
    pub fn hit_ms(&self, row: u16) -> Option<u16> {
        let ms = self.answers.get(&row)?.hit_ms;
        (ms != NONE).then_some(ms)
    }

    /// Hashed into a library's digest.
    pub fn digest(&self, hasher: &mut blake3::Hasher) {
        hasher.update(b"rounds");
        for (name, row) in &self.rows {
            hasher.update(name.as_bytes());
            hasher.update(&row.to_le_bytes());
        }
        for (row, answers) in &self.answers {
            hasher.update(&row.to_le_bytes());
            hasher.update(&answers.hit_ms.to_le_bytes());
            for cell in answers.cells.iter().flatten() {
                hasher.update(&cell.to_le_bytes());
            }
        }
    }
}
