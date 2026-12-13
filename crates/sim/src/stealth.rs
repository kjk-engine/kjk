//! Stealth and Awareness (`docs/COMBAT.md`):
//! a skill's total, the rolls a creature holds, and whether an observer
//! spots or hears a stealthed one. Pure: the authority gathers the inputs
//! (`world::covert`, `world::scripts`, `world::minds`).

#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
pub use crate::world::covert::probes::{
    Armed, Hilts, Keys, OpenerRun, Seen, armed_opener, armed_openers, keyed_run, sneak_holding,
    unlit_sabers, wind_up_openers,
};
#[cfg(feature = "probes")]
pub use probes::{probes, untrained_probes};

use crate::combat::Sheet;
use crate::combat::sheet::Ability;
use crate::rng::SimRng;
use crate::script::Library;
use crate::wire::{DecodeError, Reader, Writer};

pub const ROLL_EVERY_MS: u64 = rules::stealth::rolls::EVERY_MS;
pub const OPENER_MS: u64 = rules::stealth::mode::OPENER_MS;

/// Whether a body moving at `velocity` (units a second) stands still, and
/// whether it runs.
pub fn pace(velocity: [f32; 3]) -> (bool, bool) {
    pace_with_rules(velocity, &rules::DEFAULTS)
}

/// [`pace`] reading a live [`rules::RuleBook`].
pub fn pace_with_rules(velocity: [f32; 3], book: &rules::RuleBook) -> (bool, bool) {
    let pace = &book.stealth.pace;
    let speed = (velocity[0] * velocity[0] + velocity[1] * velocity[1]).sqrt();
    (speed < pace.still_speed, speed > pace.run_speed)
}

/// The skills only those with ranks of their own may use (`skills.2da`
/// `untrained` 0: Demolitions, Stealth, Security, in both games).
const NEEDS_RANKS: [bool; 8] = [false, true, true, false, false, false, true, false];
/// The skills a droid may use (`skills.2da` `droidcanuse` 1: Computer Use,
/// Demolitions, Awareness, Repair, Security).
const DROID_CAN_USE: [bool; 8] = [true, true, false, true, false, true, true, false];

/// Whether `worn` has `skill` for `GetHasSkill`: any skill that needs no
/// training (unless it is a droid barred from `skill` by `DROID_CAN_USE`)
/// or a skill in which `worn` has at least one rank.
pub fn has_skill(worn: &Sheet, skill: usize) -> bool {
    if skill >= NEEDS_RANKS.len() {
        return false;
    }
    if worn.race == crate::combat::sheet::races::DROID && !DROID_CAN_USE[skill] {
        return false;
    }
    !NEEDS_RANKS[skill] || worn.skills[skill] > 0
}
/// Each skill's key ability where no library says (K1's `keyability`).
const KEY: [Ability; 8] = [
    Ability::Intelligence,
    Ability::Intelligence,
    Ability::Dexterity,
    Ability::Wisdom,
    Ability::Charisma,
    Ability::Intelligence,
    Ability::Wisdom,
    Ability::Wisdom,
];

/// Skill `skill`'s total: its ranks as effects and items leave them
/// with what feats add (`now`, `Sheet::skill`: Gear Head, Skill Focus,
/// Caution, Perceptive), its key ability's modifier; `None` for a skill
/// only the trained use that `worn` (the sheet without effects or items)
/// has no ranks in.
pub fn total(library: Option<&Library>, worn: &Sheet, now: &Sheet, skill: usize) -> Option<i16> {
    let base = *worn.skills.get(skill)?;
    if NEEDS_RANKS[skill] && base == 0 {
        return None;
    }
    let ability = library
        .and_then(|library| library.skill_ability(skill))
        .unwrap_or(KEY[skill]);
    Some((now.skill(skill) + now.modifier(ability)).clamp(-128, 127) as i16)
}

/// A skill's rank as both games' `GetSkillRank` reads it
/// (`CSWSCreatureStats::GetSkillRank` without its base-only flag), which is
/// also the total both games' skill screens show. It is the `total` of the
/// stored rank, what effects and worn items add, what feats add and the key
/// ability's modifier. It is 0 for a skill only the trained may use that
/// `worn` has no ranks in, and 0 for a skill with no row. `worn` is the
/// character's own sheet, without effects or items, and `now` is the sheet
/// as they leave it. `tsl` adds TSL's Force Camouflage rule and its
/// Improved/Master Stealth bonuses.
pub fn rank(library: Option<&Library>, worn: &Sheet, now: &Sheet, skill: usize, tsl: bool) -> i32 {
    rank_with_rules(library, worn, now, skill, tsl, &rules::DEFAULTS)
}

/// [`rank`] reading a live [`rules::RuleBook`].
pub fn rank_with_rules(
    library: Option<&Library>,
    worn: &Sheet,
    now: &Sheet,
    skill: usize,
    tsl: bool,
    book: &rules::RuleBook,
) -> i32 {
    let has_camo = tsl
        && skill == crate::combat::sheet::skills::STEALTH
        && crate::combat::passive::has_tsl_force_camouflage(&worn.powers);
    let camouflaged = has_camo && worn.skills.get(skill) == Some(&0);
    let base = if camouflaged {
        let camouflage_rank = book.force.routines.camouflage_stealth;
        let (mut worn, mut now) = (*worn, *now);
        worn.skills[skill] = camouflage_rank;
        now.skills[skill] = now.skills[skill].saturating_add(camouflage_rank);
        total(library, &worn, &now, skill)
    } else {
        total(library, worn, now, skill)
    };
    let Some(base) = base else {
        return 0;
    };
    let bonus = if has_camo {
        crate::combat::passive::force_camouflage_bonus(&worn.powers, book)
    } else {
        0
    };
    (i32::from(base) + bonus).clamp(-128, 127)
}

/// The rolls a creature holds for perception, drawn every
/// `ROLL_EVERY_MS`: as a sneaker its stealth roll against sight (`hide`)
/// and hearing (`hush`), `rolls::SNEAK_BASE` + a `rolls::SNEAK_DIE` each;
/// as an observer its spot and listen rolls, a `rolls::WATCH_DIE` each.
/// `drawn_at` 0: never drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rolls {
    pub hide: u8,
    pub hush: u8,
    pub spot: u8,
    pub listen: u8,
    pub drawn_at: u64,
}

impl Rolls {
    /// Each roll's middle: what a stage without scripts (no random
    /// stream kept for perception) uses.
    pub const MEAN: Rolls = Rolls {
        hide: 15,
        hush: 15,
        spot: 10,
        listen: 10,
        drawn_at: 1,
    };

    pub fn due(&self, now: u64) -> bool {
        self.due_with_rules(now, &rules::DEFAULTS)
    }

    /// [`Rolls::due`] reading a live [`rules::RuleBook`].
    pub fn due_with_rules(&self, now: u64, book: &rules::RuleBook) -> bool {
        self.drawn_at == 0 || now >= self.drawn_at + book.stealth.rolls.every_ms
    }

    pub fn draw(rng: &mut SimRng, now: u64) -> Rolls {
        Self::draw_with_rules(rng, now, &rules::DEFAULTS)
    }

    /// [`Rolls::draw`] reading a live [`rules::RuleBook`].
    pub fn draw_with_rules(rng: &mut SimRng, now: u64, book: &rules::RuleBook) -> Rolls {
        let rolls = &book.stealth.rolls;
        Rolls {
            hide: rolls.sneak_base + 1 + rng.below(rolls.sneak_die) as u8,
            hush: rolls.sneak_base + 1 + rng.below(rolls.sneak_die) as u8,
            spot: 1 + rng.below(rolls.watch_die) as u8,
            listen: 1 + rng.below(rolls.watch_die) as u8,
            drawn_at: now.max(1),
        }
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.bytes(&[self.hide, self.hush, self.spot, self.listen]);
        out.u64(self.drawn_at);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Rolls, DecodeError> {
        let [hide, hush, spot, listen] = input.array()?;
        Ok(Rolls {
            hide,
            hush,
            spot,
            listen,
            drawn_at: input.u64()?,
        })
    }
}

/// An observer as the checks read it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Watcher {
    pub awareness: i16,
    pub rolls: Rolls,
    pub in_combat: bool,
    pub running: bool,
    pub still: bool,
    /// A creature (not a player's character).
    pub npc: bool,
    /// Its facing across the floor (unit).
    pub facing: [f32; 2],
    /// Its worn items give True Seeing: it sees the stealthed.
    pub true_seeing: bool,
}

/// A stealthed one as the checks read it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sneaker {
    pub stealth: i16,
    pub rolls: Rolls,
    pub still: bool,
    /// A player's character.
    pub player: bool,
    /// `appearance.2da` `sizecategory` (1 tiny … 5 huge).
    pub size: u8,
    /// Its worn items dampen its sound (TSL's Dampen Sound): never heard.
    pub silent: bool,
}

/// The spot check's score (seen when above 0): Awareness and the spot
/// roll against Stealth and the stealth roll, less or more by the rules of
/// `rules::stealth::spot` (running, behind, in combat, standing still, the
/// distance); an observer with True Seeing always sees. `toward` is the sneaker less the
/// observer across the floor (metres).
pub fn spot_score(watcher: &Watcher, sneaker: &Sneaker, toward: [f32; 2]) -> i32 {
    spot_score_with_rules(watcher, sneaker, toward, &rules::DEFAULTS)
}

/// [`spot_score`] reading a live [`rules::RuleBook`].
pub fn spot_score_with_rules(
    watcher: &Watcher,
    sneaker: &Sneaker,
    toward: [f32; 2],
    book: &rules::RuleBook,
) -> i32 {
    if watcher.true_seeing {
        return i32::MAX;
    }
    let spot = &book.stealth.spot;
    let distance = (toward[0] * toward[0] + toward[1] * toward[1]).sqrt();
    let mut score = i32::from(watcher.awareness) + i32::from(watcher.rolls.spot)
        - i32::from(sneaker.stealth)
        - i32::from(sneaker.rolls.hide);
    if watcher.running {
        score -= spot.running;
    }
    let behind = distance > 1e-4
        && (watcher.facing[0] * toward[0] + watcher.facing[1] * toward[1]) / distance
            <= spot.behind_cos;
    if watcher.npc && sneaker.player && behind {
        score -= spot.behind;
    }
    if watcher.in_combat {
        score -= spot.in_combat;
    }
    if sneaker.still {
        score -= spot.still_sneaker;
    }
    if watcher.still {
        score += spot.still_watcher;
    }
    let thirds = (distance / spot.metres_a_point) as i32;
    if thirds > spot.free_points {
        score -= thirds - spot.free_points;
    }
    score
}

/// What a creature's size (`sizecategory` 1 to 5) adds to being heard.
fn size_heard(size: u8, book: &rules::RuleBook) -> i32 {
    usize::from(size)
        .checked_sub(1)
        .and_then(|at| book.stealth.listen.size.get(at))
        .copied()
        .unwrap_or(0)
}

/// The listen check's score (heard when above 0): Awareness and the listen
/// roll against Stealth and the stealth roll, a point off each
/// `listen::METRES_A_POINT`, the sneaker's size, the area's
/// `ModListenCheck`, `listen::WALL_A_METRE` off each metre of wall between
/// them; a silent sneaker is never heard.
pub fn listen_score(
    watcher: &Watcher,
    sneaker: &Sneaker,
    distance_m: f32,
    mod_listen: i8,
    wall_m: f32,
) -> i32 {
    listen_score_with_rules(
        watcher,
        sneaker,
        distance_m,
        mod_listen,
        wall_m,
        &rules::DEFAULTS,
    )
}

/// [`listen_score`] reading a live [`rules::RuleBook`].
pub fn listen_score_with_rules(
    watcher: &Watcher,
    sneaker: &Sneaker,
    distance_m: f32,
    mod_listen: i8,
    wall_m: f32,
    book: &rules::RuleBook,
) -> i32 {
    if sneaker.silent {
        return i32::MIN;
    }
    let listen = &book.stealth.listen;
    i32::from(watcher.awareness) + i32::from(watcher.rolls.listen)
        - i32::from(sneaker.stealth)
        - i32::from(sneaker.rolls.hush)
        - (distance_m / listen.metres_a_point) as i32
        + size_heard(sneaker.size, book)
        + i32::from(mod_listen)
        - (wall_m * listen.wall_a_metre) as i32
}
