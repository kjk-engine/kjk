//! Stance sets: the sequences a character's stance plays in place of JA's
//! own while its blade is lit. A set holds 68 sequences. The first 10
//! stand for JA's stances, fidgets and walks (`SWAPPED`). The next 3 are a
//! held block's standing guards (`STANDING`), and the 15 after them are a
//! held block's parries (`PARRIES`, each toward one of `QUADRANTS`). Then
//! come 12 standing guards for a holder that moves (`STANDING` with each of
//! `STEPS`), and the 21 perfect parries (`PERFECT`, by where the blades
//! met and the weapon). The last 7 stand for JA's runs and backward walks
//! (`GAITS`). A set's frames are lent to the skeleton after its own frames
//! (`SkeletonData::with_lent`).

use std::sync::LazyLock;

use super::{Sequence, SkeletonData};
use crate::motion::{Anim, AnimTable};

/// JA's sequences a lit blade stands, fidgets or walks in, which a set may
/// replace, in a set's order. The fidgets go with the stance, or a
/// character in another stance would snap back to JA's now and then.
pub const SWAPPED: [Anim; 10] = [
    Anim::BOTH_STAND2,
    Anim::BOTH_STAND2IDLE1,
    Anim::BOTH_STAND2IDLE2,
    Anim::BOTH_SABERFAST_STANCE,
    Anim::BOTH_SABERSLOW_STANCE,
    Anim::BOTH_SABERDUAL_STANCE,
    Anim::BOTH_SABERSTAFF_STANCE,
    Anim::BOTH_WALK2,
    Anim::BOTH_WALK_DUAL,
    Anim::BOTH_WALK_STAFF,
];

/// The walks a lit blade's legs play, forward and back. Under a held block
/// the legs keep walking.
pub const WALKS: [Anim; 6] = [
    Anim::BOTH_WALK2,
    Anim::BOTH_WALK_DUAL,
    Anim::BOTH_WALK_STAFF,
    Anim::BOTH_WALKBACK2,
    Anim::BOTH_WALKBACK_DUAL,
    Anim::BOTH_WALKBACK_STAFF,
];

/// The runs a lit blade's legs play. Under a held block the legs keep
/// running, and the torso shows the guard as it does over a walk.
pub const RUNS: [Anim; 4] = [
    Anim::BOTH_RUN2,
    Anim::BOTH_RUNBACK2,
    Anim::BOTH_RUN_DUAL,
    Anim::BOTH_RUN_STAFF,
];

/// Whether `anim` is a lit blade's walk or run (`WALKS`, `RUNS`), which the
/// legs keep under a held block.
pub fn moves(anim: Anim) -> bool {
    WALKS.contains(&anim) || RUNS.contains(&anim)
}

/// JA's runs and backward walks of a lit blade, which a set may replace,
/// in a set's order after its perfect parries. Movie Duels gives a
/// character such as Galen Marek a run of his own by naming his own frames
/// with these names in his skeleton's `animation.cfg`. The game plays them
/// as it plays JA's.
pub const GAITS: [Anim; 7] = [
    Anim::BOTH_RUN2,
    Anim::BOTH_RUN_DUAL,
    Anim::BOTH_RUN_STAFF,
    Anim::BOTH_RUNBACK2,
    Anim::BOTH_WALKBACK2,
    Anim::BOTH_WALKBACK_DUAL,
    Anim::BOTH_WALKBACK_STAFF,
];

/// The place in a set of the sequence that plays in place of JA's `anim`,
/// when a set may replace it (`SWAPPED`, `GAITS`).
pub fn swap_place(anim: Anim) -> Option<usize> {
    SWAPPED
        .iter()
        .position(|&swapped| swapped == anim)
        .or_else(|| Some(GAITS_AT + GAITS.iter().position(|&gait| gait == anim)?))
}

/// Whether `place` of a set stands for one of JA's own sequences
/// (`SWAPPED`, `GAITS`) rather than a held block's pose.
pub fn swaps(place: usize) -> bool {
    place < STANDING_AT || (GAITS_AT..SEQUENCES).contains(&place)
}

/// A held block's standing guard for one blade, two blades and a staff.
/// JA's skeleton has none of them.
pub const STANDING: [&str; 3] = [
    "BOTH_STAND_BLOCKING_ON",
    "BOTH_STAND_BLOCKING_ON_DUAL",
    "BOTH_STAND_BLOCKING_ON_STAFF",
];

/// The endings of a standing guard's name (`STANDING`) that give the guard
/// a holder shows while it moves, in `Step`'s order. JA's skeleton has
/// none of them.
pub const STEPS: [&str; 4] = ["_FORWARD", "_BACK", "_LEFT", "_RIGHT"];

/// A held block's parries for one blade, two blades and a staff. Each name
/// is followed by its quadrant (`QUADRANTS`).
pub const PARRIES: [&str; 3] = ["BOTH_P1_S1_", "BOTH_P6_S6_", "BOTH_P7_S7_"];

/// The parries' quadrants, in `Quadrant`'s order.
pub const QUADRANTS: [&str; 5] = ["T_", "TL", "TR", "BL", "BR"];

/// The perfect parries (`docs/SABER-RULES.md` 3.1), one row for each place
/// the blades may meet (`Met`, in its order) and a last row for a
/// creature's good parry met at the centre. Each row names the parry for
/// one blade, two blades and a staff. The torso plays one over the ready
/// move after a perfect block.
pub const PERFECT: [[&str; 3]; 7] = [
    ["BOTH_K1_S1_TR_MD", "BOTH_B6_TR___", "BOTH_B7_TR___"],
    ["BOTH_K1_S1_TL_MD", "BOTH_B6_TL___", "BOTH_B7_TL___"],
    ["BOTH_B1_T____", "BOTH_B6_T____", "BOTH_B7_T____"],
    ["BOTH_B1_BR___", "BOTH_B6_BR___", "BOTH_B7_BR___"],
    ["BOTH_B1_BL___", "BOTH_B6_BL___", "BOTH_B7_BL___"],
    ["BOTH_P1_S1_B_", "BOTH_P6_S1_B_", "BOTH_P7_S1_B_"],
    ["BOTH_P1_S1_T__MD", "BOTH_P6_S6_T__MD", "BOTH_P7_S7_T__MD"],
];

/// The row of `PERFECT` whose parries are also the aimed block's pose of a
/// holder that stands still: Movie Duels' own top parry for each weapon.
pub const AIMED_STILL: usize = PERFECT.len() - 1;

/// The number of perfect parries a set holds (`PERFECT`).
pub const PERFECTS: usize = PERFECT.len() * STANDING.len();

/// Where a perfect parry met the blow, as seen from the blocker
/// (`docs/SABER-RULES.md` 3.1). The upper and the middle bands share their
/// parries, and the low band has no centre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Met {
    Right,
    Left,
    Centre,
    LowRight,
    LowLeft,
    Behind,
}

impl Met {
    /// The index in `PERFECT`'s rows and columns of the parry for a blow
    /// met here, by a fighter holding `blades` (0 for one blade, 1 for two,
    /// 2 for a staff). A creature's `good` parry at the centre takes the
    /// last row.
    pub fn perfect(self, blades: usize, good: bool) -> u8 {
        let row = if good && self == Met::Centre {
            PERFECT.len() - 1
        } else {
            self as usize
        };
        (row * STANDING.len() + blades.min(STANDING.len() - 1)) as u8
    }
}

/// The sequences of a set: 10 swaps, 3 standing guards, 15 parries
/// (blades * 5 + quadrant), 12 standing guards while moving (blades * 4 +
/// step), 21 perfect parries (row * 3 + blades) and 7 runs and backward
/// walks.
pub const SEQUENCES: usize = 68;

/// The most sets a level holds. A fighter numbers its set in a `u8`, and 0
/// is no set.
pub const MAX_SETS: usize = 255;

/// A set's place of its first standing guard.
pub const STANDING_AT: usize = SWAPPED.len();

/// A set's place of its first parry.
pub const PARRIES_AT: usize = STANDING_AT + STANDING.len();

/// A set's place of its first standing guard while moving.
pub const MOVING_AT: usize = PARRIES_AT + PARRIES.len() * QUADRANTS.len();

/// A set's place of its first perfect parry.
pub const PERFECT_AT: usize = MOVING_AT + STANDING.len() * STEPS.len();

/// A set's place of its first run (`GAITS`).
pub const GAITS_AT: usize = PERFECT_AT + PERFECTS;

/// The number of JA's first parry. JA's parries take the numbers 1 to 15.
const JA_PARRY: u16 = 1;

/// The number of the first set's first sequence.
const FIRST_SET: u16 = JA_PARRY + (PARRIES.len() * QUADRANTS.len()) as u16;

/// How many places a set held before the moving guards and the perfect
/// parries (`Played::of_short_sets`).
const SHORT_SET: u16 = MOVING_AT as u16;
const _: () = assert!(SHORT_SET == 28);

/// The name JA gives its broken parries for one blade. Each name is
/// followed by its quadrant (`QUADRANTS`).
const BROKEN: &str = "BOTH_H1_S1_";

/// The number of JA's first broken parry. JA's broken parries take the five
/// numbers after the last set's last sequence, in `QUADRANTS`' order.
const JA_BROKEN: u16 = FIRST_SET + (MAX_SETS * SEQUENCES) as u16;

/// The number of JA's first parry played as an attempt at a perfect block
/// (`Wield::attempt`). These take the 15 numbers after JA's broken parries,
/// by blades * 5 + quadrant.
const JA_ATTEMPT: u16 = JA_BROKEN + QUADRANTS.len() as u16;

const _: () = assert!(GAITS_AT + GAITS.len() == SEQUENCES);
const _: () = assert!(JA_ATTEMPT as usize + PARRIES.len() * QUADRANTS.len() <= u16::MAX as usize);

/// Where a held block's parry faces (`QUADRANTS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quadrant {
    Top,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Quadrant {
    /// The parry a held block shows while its holder moves by a command's
    /// `forward` and `right`, as Movie Duels' directional blocking does.
    /// Moving back and to a side, or to a side alone, gives the top left
    /// or the top right. Moving forward and to a side gives the bottom left
    /// or the bottom right. Moving straight back or forward gives the top.
    /// Standing still gives none.
    pub fn of(forward: i8, right: i8) -> Option<Quadrant> {
        Some(match (forward.signum(), right.signum()) {
            (0, 0) => return None,
            (1, -1) => Quadrant::BottomLeft,
            (1, 1) => Quadrant::BottomRight,
            (_, -1) => Quadrant::TopLeft,
            (_, 1) => Quadrant::TopRight,
            _ => Quadrant::Top,
        })
    }
}

/// Which way the holder of a held block moves, for the standing guard it
/// shows while it moves (`STEPS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Forward,
    Back,
    Left,
    Right,
}

impl Step {
    /// The step of a command's `forward` and `right`. A move with a
    /// sideways part counts as a move to that side. Standing still gives
    /// none.
    pub fn of(forward: i8, right: i8) -> Option<Step> {
        Some(match (forward.signum(), right.signum()) {
            (_, -1) => Step::Left,
            (_, 1) => Step::Right,
            (1, _) => Step::Forward,
            (-1, _) => Step::Back,
            _ => return None,
        })
    }
}

/// A held block. `aimed` says whether attack is held with it. `way` and
/// `step` say where its holder moves, as a parry's quadrant and as a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guard {
    pub aimed: bool,
    pub way: Option<Quadrant>,
    pub step: Option<Step>,
}

impl Guard {
    /// A held block, `aimed` or not, whose holder moves by a command's
    /// `forward` and `right`.
    pub fn new(aimed: bool, forward: i8, right: i8) -> Guard {
        Guard {
            aimed,
            way: Quadrant::of(forward, right),
            step: Step::of(forward, right),
        }
    }
}

/// A perfect parry the torso plays: its index in `PERFECT` (row * 3 +
/// blades) and the sim time it began at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parry {
    pub index: u8,
    pub at: u64,
}

/// What a fighter's stance is asked to show: whether its blade is `lit`,
/// its held block `guard` (none when no block is held), and the perfect
/// `parry` its torso plays, if any. `pushed` is set while a player's held
/// block parries an ordinary blow
/// (`world::sabers::parries_held`). `attempt` is the sim time of the press
/// of attack that opened a perfect block window, while that window is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Wield {
    pub lit: bool,
    pub guard: Option<Guard>,
    pub parry: Option<Parry>,
    pub pushed: bool,
    pub attempt: Option<u64>,
}

/// What a part plays in place of its animation's own sequence. 0 is the
/// animation's own. 1 to 15 is JA's own parry (1 + blades * 5 + quadrant).
/// 16 to 17355 is 16 + (set - 1) * `SEQUENCES` + the sequence's place in
/// the set. 17356 to 17360 is JA's broken parry for one blade (17356 +
/// quadrant). 17361 to 17375 is JA's parry played as an attempt at a
/// perfect block (17361 + blades * 5 + quadrant).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Played(pub u16);

impl Played {
    pub const OWN: Played = Played(0);

    /// The number a snapshot from before the moving guards and the perfect
    /// parries gave (`v0.17.1-md-rc.1`'s saves), when a set held its first
    /// `SHORT_SET` places alone. Those places keep their order, so a
    /// sequence of a set moves to the same place of the same set.
    pub(crate) fn of_short_sets(number: u16) -> Played {
        let Some(within) = number.checked_sub(FIRST_SET) else {
            return Played(number);
        };
        let (set, place) = (within / SHORT_SET, within % SHORT_SET);
        match usize::from(set) < MAX_SETS {
            true => Played(FIRST_SET + set * SEQUENCES as u16 + place),
            false => Played::OWN,
        }
    }

    /// The number a snapshot from before the runs and backward walks
    /// (`GAITS`) gave, when a set held its first `PERFECT_AT + PERFECTS`
    /// places alone. Those places keep their order, so a sequence of a set
    /// moves to the same place of the same set. JA's broken parries and
    /// attempts, which came after the last set, keep their meaning.
    pub(crate) fn of_sets_without_gaits(number: u16) -> Played {
        const PLACES: u16 = GAITS_AT as u16;
        let Some(within) = number.checked_sub(FIRST_SET) else {
            return Played(number);
        };
        let (set, place) = (within / PLACES, within % PLACES);
        if usize::from(set) < MAX_SETS {
            return Played(FIRST_SET + set * SEQUENCES as u16 + place);
        }
        let after = within - MAX_SETS as u16 * PLACES;
        match usize::from(after) < QUADRANTS.len() + PARRIES.len() * QUADRANTS.len() {
            true => Played(JA_BROKEN + after),
            false => Played::OWN,
        }
    }

    /// Whether this is JA's parry played as an attempt at a perfect block
    /// (`Wield::attempt`).
    pub fn attempts(self) -> bool {
        self.0
            .checked_sub(JA_ATTEMPT)
            .is_some_and(|index| usize::from(index) < PARRIES.len() * QUADRANTS.len())
    }

    /// Whether this is the pose of a held block: JA's own parry toward the
    /// way its holder moves, or a set's standing guard, parry or standing
    /// guard while moving. A perfect parry, a broken parry, an attempt at a
    /// perfect block and the aimed block of a holder standing still are
    /// not, and neither is a set's sequence that stands for one of JA's
    /// own.
    pub fn guards(self) -> bool {
        let parries = (PARRIES.len() * QUADRANTS.len()) as u16;
        if (JA_PARRY..JA_PARRY + parries).contains(&self.0) {
            return true;
        }
        self.0
            .checked_sub(FIRST_SET)
            .filter(|&number| usize::from(number) < MAX_SETS * SEQUENCES)
            .is_some_and(|number| {
                (STANDING_AT..PERFECT_AT).contains(&(usize::from(number) % SEQUENCES))
            })
    }

    /// Whether this is a set's perfect parry at `index` of `PERFECT`. The
    /// aimed block of a holder standing still shows a place of the same
    /// row (`AIMED_STILL`), which is no parry being played.
    pub fn parries_perfectly(self, index: u8) -> bool {
        self.0.checked_sub(FIRST_SET).is_some_and(|number| {
            usize::from(number) % SEQUENCES == PERFECT_AT + usize::from(index)
        })
    }
}

/// One stance set: its name, its sequences by place (none where the set
/// lacks one), and its digest (`set_digest`).
#[derive(Debug, Clone, PartialEq)]
pub struct StanceSet {
    pub name: String,
    pub sequences: [Option<Sequence>; SEQUENCES],
    pub digest: [u8; 32],
}

/// One row of the stance table. A character takes the row's set (1-based)
/// when its template matches one of `templates`, its tag matches one of
/// `tags`, or it is a player's character and `player` is set.
#[derive(Debug, Clone, PartialEq)]
pub struct StanceRow {
    pub templates: Vec<String>,
    pub tags: Vec<String>,
    pub player: bool,
    pub set: u8,
}

/// The digest and count of the sets that existed before mod style sets were
/// added (`StanceSets::with_more`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Base {
    digest: [u8; 32],
    count: usize,
}

/// A level's stance sets and the table that gives each character one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StanceSets {
    sets: Vec<StanceSet>,
    rows: Vec<StanceRow>,
    default: u8,
    base: Option<Base>,
}

impl StanceSets {
    /// The sets, the table's rows, and the set a character takes when no
    /// row matches it (0 for none). Sets past `MAX_SETS` are dropped.
    pub fn new(mut sets: Vec<StanceSet>, rows: Vec<StanceRow>, default: u8) -> StanceSets {
        sets.truncate(MAX_SETS);
        StanceSets {
            sets,
            rows,
            default,
            base: None,
        }
    }

    pub fn len(&self) -> usize {
        self.sets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sets.is_empty()
    }

    /// Set `number`, counted from 1. Number 0 and numbers past the list
    /// give none.
    pub fn set(&self, number: u8) -> Option<&StanceSet> {
        self.sets.get(usize::from(number.checked_sub(1)?))
    }

    /// The name and the digest of every set, in order.
    pub fn ids(&self) -> Vec<(String, [u8; 32])> {
        self.sets
            .iter()
            .map(|set| (set.name.clone(), set.digest))
            .collect()
    }

    /// The name and the digest of every set from before mod style sets were
    /// added (`with_more`), in order.
    pub fn base_ids(&self) -> Vec<(String, [u8; 32])> {
        let count = self.base.map_or(self.sets.len(), |base| base.count);
        self.sets[..count]
            .iter()
            .map(|set| (set.name.clone(), set.digest))
            .collect()
    }

    /// BLAKE3 of the number of sets, every set's name and digest in order,
    /// the table's rows in order and its default. Two machines with the
    /// same digest give every character the same set.
    pub fn digest(&self) -> [u8; 32] {
        let mut h = collision::Digester::new();
        let text = |h: &mut collision::Digester, text: &str| {
            h.update(&(text.len() as u32).to_le_bytes());
            h.update(text.as_bytes());
        };
        let texts = |h: &mut collision::Digester, texts: &[String]| {
            h.update(&(texts.len() as u32).to_le_bytes());
            for one in texts {
                text(h, one);
            }
        };
        h.update(b"KJK stance sets 2");
        h.update(&(self.sets.len() as u32).to_le_bytes());
        for set in &self.sets {
            text(&mut h, &set.name);
            h.update(&set.digest);
        }
        h.update(&(self.rows.len() as u32).to_le_bytes());
        for row in &self.rows {
            texts(&mut h, &row.templates);
            texts(&mut h, &row.tags);
            h.update(&[u8::from(row.player), row.set]);
        }
        h.update(&[self.default]);
        *h.finalize().as_bytes()
    }

    /// The digest of the sets and rows from before mod style sets were added
    /// (`with_more`). Co-op peers compare this digest in the handshake so a
    /// mod style's sets do not prevent joining.
    pub fn base_digest(&self) -> [u8; 32] {
        self.base.map_or_else(|| self.digest(), |base| base.digest)
    }

    /// A copy of the set named `name` (any case) under the name `as_name`,
    /// with the same sequences and a digest that mixes in `as_name`. None when
    /// no set has the name.
    pub fn copy_of(&self, name: &str, as_name: String) -> Option<StanceSet> {
        let set = self
            .sets
            .iter()
            .find(|set| set.name.eq_ignore_ascii_case(name))?;
        let mut h = collision::Digester::new();
        h.update(b"KJK stance set copy 1");
        h.update(&set.digest);
        h.update(&(as_name.len() as u32).to_le_bytes());
        h.update(as_name.as_bytes());
        Some(StanceSet {
            name: as_name,
            digest: *h.finalize().as_bytes(),
            ..set.clone()
        })
    }

    /// The number (counted from 1) of the set named `name`, in any case.
    pub fn number_of(&self, name: &str) -> Option<u8> {
        let at = self
            .sets
            .iter()
            .position(|set| set.name.eq_ignore_ascii_case(name))?;
        u8::try_from(at + 1).ok()
    }

    /// These sets with `sets` added after their own, and `rows` before the
    /// table's own rows. Sets past `MAX_SETS` are dropped. The digest and set
    /// IDs from before the first addition are kept (`base_digest`, `base_ids`).
    pub fn with_more(&self, sets: Vec<StanceSet>, rows: Vec<StanceRow>) -> StanceSets {
        if sets.is_empty() && rows.is_empty() {
            return self.clone();
        }
        let base = self.base.unwrap_or_else(|| Base {
            digest: self.digest(),
            count: self.sets.len(),
        });
        let mut all = self.sets.clone();
        all.extend(sets);
        all.truncate(MAX_SETS);
        let mut table = rows;
        table.extend(self.rows.iter().cloned());
        StanceSets {
            sets: all,
            rows: table,
            default: self.default,
            base: Some(base),
        }
    }

    /// The set the table gives a character. The first row that matches it
    /// decides, and the default decides when no row does. A player's
    /// character matches only a row with `player` set. Any other character
    /// matches a row by its template or its tag. An empty or blank name in a
    /// row matches no character.
    pub fn row_for(&self, template: &str, tag: &str, player: bool) -> u8 {
        let named = |patterns: &[String], name: &str| {
            patterns
                .iter()
                .any(|pattern| !pattern.trim().is_empty() && glob(pattern, name))
        };
        self.rows
            .iter()
            .find(|row| match player {
                true => row.player,
                false => named(&row.templates, template) || named(&row.tags, tag),
            })
            .map_or(self.default, |row| row.set)
    }

    /// The name of the sequence `played` names, for logs. A set's sequence
    /// is named by the set and the place it fills. The animation's own
    /// sequence gives none.
    pub fn name_of(&self, played: Played) -> Option<String> {
        if let Some(index) = played.0.checked_sub(JA_ATTEMPT) {
            let index = usize::from(index);
            return (index < PARRIES.len() * QUADRANTS.len()).then(|| parry_name(index));
        }
        if let Some(quadrant) = played.0.checked_sub(JA_BROKEN) {
            return Some(format!("{BROKEN}{}", QUADRANTS.get(usize::from(quadrant))?));
        }
        let parry = played.0.checked_sub(JA_PARRY)?;
        let Some(number) = played.0.checked_sub(FIRST_SET) else {
            return Some(parry_name(usize::from(parry)));
        };
        let (set, place) = (
            usize::from(number) / SEQUENCES,
            usize::from(number) % SEQUENCES,
        );
        let set = self.sets.get(set)?;
        Some(format!("{} {}", set.name, place_name(place)))
    }

    /// The perfect parry at `index` of `PERFECT` (row * 3 + blades) in set
    /// `set`, if the set has it.
    pub fn perfect(&self, set: u8, index: u8) -> Option<Sequence> {
        self.set(set)?
            .sequences
            .get(PERFECT_AT + usize::from(index))
            .copied()
            .flatten()
    }

    /// What the legs and the torso play in place of `anims` (legs, torso)
    /// for a character in set `set` (0 for none) that shows `wield`. None
    /// is the animation's own.
    pub fn resolve(
        &self,
        set: u8,
        wield: Wield,
        anims: [Anim; 2],
        table: &AnimTable,
    ) -> [Option<(Played, Sequence)>; 2] {
        let chosen = self.set(set).map(|found| (set, found));
        resolve_in(chosen, wield, anims, table)
    }
}

/// `StanceSets::resolve` for a level without sets. Only JA's own parries
/// show, under a held block.
pub fn resolve_plain(
    wield: Wield,
    anims: [Anim; 2],
    table: &AnimTable,
) -> [Option<(Played, Sequence)>; 2] {
    resolve_in(None, wield, anims, table)
}

/// The rule both `resolve`s follow, for set `set` (its number and the set)
/// or none.
///
/// An unlit blade plays its own on both parts. While a perfect parry
/// plays, the torso plays the set's parry over any animation. Without a
/// set, while a player's held block parries an ordinary blow
/// (`Wield::pushed`), the torso plays JA's broken parry for one blade in
/// place of JA's parry of the same quadrant, so that the blocker is seen
/// pushed back. Without a set, while a player's perfect block window is
/// open (`Wield::attempt`), the guarded torso plays the attempt's parry
/// (`attempt`) in place of the held block's pose. A part is
/// guarded under a held block when its animation is a stance, a fidget, a
/// walk or a run, or the lowering of a blade to rest and back, and when it
/// is the torso or does not walk or run. While a perfect parry plays, the
/// legs are guarded over any animation but a walk or a run, because the
/// parry plays on the torso alone. A guarded part plays the guard's pose.
/// Any other part plays the set's sequence for its animation, if the set
/// has one. When the torso plays its own, the legs play their own too,
/// because a stance on the legs turns the hips away from the pose the
/// torso plays.
fn resolve_in(
    set: Option<(u8, &StanceSet)>,
    wield: Wield,
    anims: [Anim; 2],
    table: &AnimTable,
) -> [Option<(Played, Sequence)>; 2] {
    if !wield.lit {
        return [None; 2];
    }
    let parts = [0, 1].map(|part| {
        let anim = anims[part];
        let parried = wield
            .parry
            .filter(|_| part == 1)
            .and_then(|parry| from_set(set, PERFECT_AT + usize::from(parry.index)));
        if parried.is_some() {
            return parried;
        }
        let pushed = (wield.pushed && part == 1 && set.is_none())
            .then(|| broken(table, anim))
            .flatten();
        if pushed.is_some() {
            return pushed;
        }
        let under = guarded(anim) || (part == 0 && wield.parry.is_some());
        let guarded = wield
            .guard
            .filter(|_| under && (part == 1 || !moves(anim)))
            .and_then(|guard| {
                wield
                    .attempt
                    .filter(|_| part == 1 && set.is_none())
                    .and_then(|_| attempt(table, anim, guard))
                    .or_else(|| guard_pose(set, table, anim, guard))
            });
        guarded.or_else(|| from_set(set, swap_place(anim)?))
    });
    if parts[1].is_none() {
        return [None; 2];
    }
    parts
}

/// Whether a held block's pose shows over `anim`. It shows over a lit
/// blade's stance, fidget, walk or run, and over its lowering to rest and
/// back, because the sim's idle blade lowers while block is held.
fn guarded(anim: Anim) -> bool {
    SWAPPED.contains(&anim)
        || moves(anim)
        || matches!(
            anim,
            Anim::BOTH_STAND2TO1
                | Anim::BOTH_STAND1TO2
                | Anim::BOTH_S1_S6
                | Anim::BOTH_S6_S1
                | Anim::BOTH_S1_S7
                | Anim::BOTH_S7_S1
        )
}

/// The blades `anim` holds, as an index of `STANDING` and `PARRIES`. The
/// dual stance, walks and run hold two blades (1), the staff's hold a
/// staff (2), and any other holds one blade (0).
pub fn blades(anim: Anim) -> usize {
    match anim {
        Anim::BOTH_SABERDUAL_STANCE
        | Anim::BOTH_WALK_DUAL
        | Anim::BOTH_WALKBACK_DUAL
        | Anim::BOTH_RUN_DUAL => 1,
        Anim::BOTH_SABERSTAFF_STANCE
        | Anim::BOTH_WALK_STAFF
        | Anim::BOTH_WALKBACK_STAFF
        | Anim::BOTH_RUN_STAFF => 2,
        _ => 0,
    }
}

/// The pose a held block shows over `anim`.
///
/// Without attack held, a holder that moves shows the standing guard for
/// its step, and a holder that stands still shows the standing guard.
/// Where the guard for a step is missing, the standing guard shows. With
/// attack held, a holder that stands still shows the set's aimed top parry
/// (`AIMED_STILL`, `docs/SABER-RULES.md` 11.5), so the aimed block reads
/// apart from the plain one with every weapon. With attack held otherwise,
/// or where a pose is missing, the pose is the parry toward the move, and
/// the top parry last.
fn guard_pose(
    set: Option<(u8, &StanceSet)>,
    table: &AnimTable,
    anim: Anim,
    guard: Guard,
) -> Option<(Played, Sequence)> {
    let blades = blades(anim);
    let standing = || {
        guard
            .step
            .and_then(|step| from_set(set, MOVING_AT + blades * STEPS.len() + step as usize))
            .or_else(|| from_set(set, STANDING_AT + blades))
    };
    let still = || from_set(set, PERFECT_AT + AIMED_STILL * STANDING.len() + blades);
    match (guard.aimed, guard.way) {
        (false, _) => standing(),
        (true, None) => still(),
        (true, Some(_)) => None,
    }
    .or_else(|| parry(set, table, blades, guard.way?))
    .or_else(|| parry(set, table, blades, Quadrant::Top))
}

/// One pose of a held block for `blades` (an index of `STANDING` and
/// `PARRIES`), whatever way its holder moves. With no `quadrant` it is the
/// pose of a holder that stands still (`guard_pose`): the set's standing
/// guard, or JA's top parry where the set has none. With a `quadrant` it is
/// the parry toward it. The view shows a body looked through its own eyes
/// in this one pose for as long as its block is held.
pub fn held_pose(
    set: Option<(u8, &StanceSet)>,
    table: &AnimTable,
    blades: usize,
    quadrant: Option<Quadrant>,
) -> Option<(Played, Sequence)> {
    match quadrant {
        None => {
            from_set(set, STANDING_AT + blades).or_else(|| parry(set, table, blades, Quadrant::Top))
        }
        Some(quadrant) => parry(set, table, blades, quadrant),
    }
}

/// A held block's parry for `blades` toward `quadrant`. The set's own
/// parry comes first, and JA's own parry from `table` after it.
fn parry(
    set: Option<(u8, &StanceSet)>,
    table: &AnimTable,
    blades: usize,
    quadrant: Quadrant,
) -> Option<(Played, Sequence)> {
    let index = blades * QUADRANTS.len() + quadrant as usize;
    from_set(set, PARRIES_AT + index).or_else(|| {
        let info = table.get(JA_PARRIES[index]?);
        (!info.missing()).then(|| {
            (
                Played(JA_PARRY + index as u16),
                crate::combat::saber::blades::sequence(info),
            )
        })
    })
}

/// The parry an attempt at a perfect block plays over `anim`, without a
/// set. It is JA's top right parry for the weapon `anim` holds, or the top
/// left parry while the holder moves to the top right. It plays from the
/// press (`Posed::follow`), so the blade snaps from the held pose to the
/// side and stays there until the window ends.
fn attempt(table: &AnimTable, anim: Anim, guard: Guard) -> Option<(Played, Sequence)> {
    let quadrant = match guard.way {
        Some(Quadrant::TopRight) => Quadrant::TopLeft,
        _ => Quadrant::TopRight,
    };
    let index = blades(anim) * QUADRANTS.len() + quadrant as usize;
    let info = table.get(JA_PARRIES[index]?);
    (!info.missing()).then(|| {
        (
            Played(JA_ATTEMPT + index as u16),
            crate::combat::saber::blades::sequence(info),
        )
    })
}

/// The sequence at `place` of `set`, if the set has one.
fn from_set(set: Option<(u8, &StanceSet)>, place: usize) -> Option<(Played, Sequence)> {
    let (number, set) = set?;
    let sequence = set.sequences[place]?;
    let first = FIRST_SET + u16::from(number - 1) * SEQUENCES as u16;
    Some((Played(first + place as u16), sequence))
}

/// JA's own parries (`PARRIES` and `QUADRANTS`), by blades * 5 + quadrant.
static JA_PARRIES: LazyLock<[Option<Anim>; PARRIES.len() * QUADRANTS.len()]> =
    LazyLock::new(|| std::array::from_fn(|index| Anim::from_name(&parry_name(index))));

/// JA's broken parries for one blade (`BROKEN`), by quadrant.
static JA_BROKEN_PARRIES: LazyLock<[Option<Anim>; QUADRANTS.len()]> = LazyLock::new(|| {
    std::array::from_fn(|quadrant| Anim::from_name(&format!("{BROKEN}{}", QUADRANTS[quadrant])))
});

/// JA's broken parry for one blade in place of `anim`, when `anim` is JA's
/// parry for one blade. The broken parry faces the parry's quadrant.
fn broken(table: &AnimTable, anim: Anim) -> Option<(Played, Sequence)> {
    let quadrant = JA_PARRIES[..QUADRANTS.len()]
        .iter()
        .position(|&parry| parry == Some(anim))?;
    let info = table.get(JA_BROKEN_PARRIES[quadrant]?);
    (!info.missing()).then(|| {
        (
            Played(JA_BROKEN + quadrant as u16),
            crate::combat::saber::blades::sequence(info),
        )
    })
}

/// The name of the parry at `index` (blades * 5 + quadrant).
fn parry_name(index: usize) -> String {
    format!(
        "{}{}",
        PARRIES[index / QUADRANTS.len()],
        QUADRANTS[index % QUADRANTS.len()]
    )
}

/// The name of the sequence that place `place` of a set stands for: JA's
/// name for a swap and a parry, and the name a skeleton gives a standing
/// guard or a perfect parry.
pub fn place_name(place: usize) -> String {
    if let Some(anim) = SWAPPED.get(place) {
        anim.name().to_string()
    } else if place < PARRIES_AT {
        STANDING[place - STANDING_AT].to_string()
    } else if place < MOVING_AT {
        parry_name(place - PARRIES_AT)
    } else if place < PERFECT_AT {
        let index = place - MOVING_AT;
        format!(
            "{}{}",
            STANDING[index / STEPS.len()],
            STEPS[index % STEPS.len()]
        )
    } else if place < GAITS_AT {
        let index = place - PERFECT_AT;
        PERFECT[index / STANDING.len()][index % STANDING.len()].to_string()
    } else {
        GAITS[place - GAITS_AT].name().to_string()
    }
}

/// BLAKE3 of a set's 68 places. For each place it covers whether the set
/// has a sequence there, and for a sequence its frame count, its
/// `frame_lerp`, whether it loops, and every frame's key for every bone of
/// `data`, as bits. Where the frames sit among the lent ones is left out.
/// Snapshots, saves and recordings name absolute frame numbers in every
/// playback. Two machines with equal digests therefore agree only if the
/// place of every lent frame follows from the ordered list of sets alone.
pub fn set_digest(sequences: &[Option<Sequence>; SEQUENCES], data: &SkeletonData) -> [u8; 32] {
    let mut h = collision::Digester::new();
    h.update(b"KJK stance set 2");
    for slot in sequences {
        let Some(sequence) = slot else {
            h.update(&[0]);
            continue;
        };
        h.update(&[1]);
        h.update(&sequence.frames.to_le_bytes());
        h.update(&sequence.frame_lerp.to_le_bytes());
        h.update(&[u8::from(sequence.looping)]);
        for frame in sequence.first_frame..sequence.first_frame + sequence.frames {
            for bone in 0..data.bones().len() {
                for value in data.key(frame, bone) {
                    h.update(&value.to_le_bytes());
                }
            }
        }
    }
    *h.finalize().as_bytes()
}

/// Whether `name` matches `pattern`, in any case. A `*` in the pattern
/// stands for any run of characters.
pub fn glob(pattern: &str, name: &str) -> bool {
    let (pattern, name) = (pattern.to_ascii_lowercase(), name.to_ascii_lowercase());
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}
