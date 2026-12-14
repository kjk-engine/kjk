//! The duel rules a session plays its blades by (`docs/SABER-RULES.md`):
//! JA's own (the default), or the duel mode players know from the Movie
//! Duels mod, re-made here from a description of how it plays.
//!
//! - **JA** (`SaberRules::Ja`): the blades block by state, as JA's do.
//! - **Advanced** (`SaberRules::DuelAdvanced`): a block button, perfect
//!   blocks and one bar of block points, which a player reads as Stamina.
//!   The Force pool is left to the powers.
//!
//! Movie Duels' plain mode (MD, blocks paid from the Force pool) is not
//! offered: a snapshot, replay or setting that names it plays MDA.
//!
//! The rules are the session's (the host's), kept in the world and in its
//! snapshots (`Snapshot::saber_rules`), so every seat and every replay plays
//! the same ones; a save loaded into play takes the host's setting
//! (`game.saber_rules`) again, as the rules are the player's choice, not
//! the story's. Every number they play by is the rulebook's chapter
//! `duel` (`data/rules/duel.toml`).
//!
//! - `standing`: what a character's own sheet decides (the maximum block
//!   points, the refill's speed, the perfect window, what a blocked swing
//!   costs);
//! - `meter`: the bar, what moves cost, what gives back, the refill and
//!   wear;
//! - `exchange`: what a blow meeting a blade decides (the block states,
//!   the costs, the bounce the attacker's own points pick);
//! - `shots`: bolts against the blade.
//!
//! The world applies them (`world::sabers`, the weapon step, the Force's
//! upkeep, the minds), each path read only under a duel mode.

pub mod aim;
pub mod exchange;
pub mod meter;
pub mod shots;
pub mod standing;
#[cfg(feature = "probes")]
pub mod tap;

use super::{Move, Style};
use crate::math::{self, Vec3};
use crate::wire::{DecodeError, Reader};

pub use sim_world::saber::duel::{Duel, LAST_HEALTH};
use sim_world::saber::duel::{FLAGS, NO_SWING, TIMES};
pub use sim_world::saber::{DuelPace as Pace, SaberRules};

/// How many flags it packed before the one bar.
const OLD_FLAGS: usize = FLAGS + 3;
/// Where each flag the one bar keeps stood in that older layout.
const OLD_BITS: [u16; FLAGS] = [1, 2, 3, 5, 6, 7, 8, 10];
/// Which time the older layout held that the one bar does not.
const OLD_DECAY_AFTER: usize = 3;
/// Where the retired Force refill timers stood.
const OLD_FORCE_AFTER: usize = 5;
/// The perfect parries a fighter may play.
const PERFECTS: usize = crate::skeleton::stance::PERFECTS;

pub(crate) trait DuelWire: Sized {
    fn decode(input: &mut Reader) -> Result<Self, DecodeError>;
}

impl DuelWire for Duel {
    fn decode(input: &mut Reader) -> Result<Duel, DecodeError> {
        let points = input.u8()?;
        let one_bar = input.since(crate::since::snapshot::FEAT_ADVANCED_COMBAT);
        if !one_bar {
            input.u8()?;
        }
        let at = input.at();
        let bits = input.u16()?;
        let packed = if one_bar { FLAGS } else { OLD_FLAGS };
        if bits >> packed != 0 {
            return Err(input.invalid("duel flags", at));
        }
        let flag = |nth: usize| {
            let bit = if one_bar { nth as u16 } else { OLD_BITS[nth] };
            bits >> bit & 1 != 0
        };
        let parries = input.since(crate::since::snapshot::STANCE_PARRIES);
        let no_force = input.since(crate::since::snapshot::FORCE_REBALANCE_FIXES);
        let mut times = [0u64; TIMES];
        let kept = if parries { TIMES } else { TIMES - 2 };
        for (nth, time) in times.iter_mut().enumerate().take(kept) {
            *time = input.u64()?;
            if !one_bar && nth == OLD_DECAY_AFTER {
                input.u64()?;
            }
            if !no_force && nth == OLD_FORCE_AFTER {
                input.u64()?;
                input.u64()?;
            }
        }
        if !parries {
            input.u64()?;
            input.u8()?;
        }
        let [
            perfect_until,
            perfect_at,
            riposte_until,
            refill_at,
            guard_until,
            aimed_at,
            meditate_at,
            wear_at,
            _retired_kick_guard,
            parry_at,
            parry_until,
        ] = times;
        let at = input.at();
        let pace = *Pace::ALL
            .get(usize::from(input.u8()?))
            .ok_or(input.invalid("duel pace", at))?;
        let wear = input.u16()?;
        let parry = {
            let at = input.at();
            match parries.then(|| input.u8()).transpose()? {
                None => 0,
                Some(parry) if usize::from(parry) <= PERFECTS => parry,
                Some(_) => return Err(input.invalid("duel parry", at)),
            }
        };
        let (mut windup_until, mut charging, mut swing_began) = (0, false, 0);
        let first = input.early(crate::wire::Early::FirstPacing);
        if input.since(crate::since::snapshot::FEAT_ADVANCED_PACING) || first {
            windup_until = input.u64()?;
            let at = input.at();
            charging = match input.u8()? {
                0 => false,
                1 => true,
                _ => return Err(input.invalid("duel charge", at)),
            };
            if !first {
                swing_began = input.u64()?;
            }
        }
        let mut late_swing = None;
        if input.since(crate::since::snapshot::FEAT_TARGETED_BLOCKS) {
            let at = input.at();
            late_swing = match input.u16()? {
                NO_SWING => None,
                index => Some(Move::from_index(index).ok_or(input.invalid("duel late swing", at))?),
            };
        }
        Ok(Duel {
            points,
            block_held: flag(0),
            warn: flag(1),
            broken: flag(2),
            aimed: flag(3),
            fake: flag(4),
            stance: flag(6),
            scened: flag(7),
            perfect_until,
            perfect_at,
            riposte_until,
            refill_at,
            guard_until,
            aimed_at,
            meditate_at,
            wear_at,
            pace,
            wear,
            parry,
            parry_at,
            parry_until,
            windup_until,
            charging,
            swing_began,
            late_swing,
        })
    }
}

/// The attacks only a perfect block stops (`docs/SABER-RULES.md` 6.1, the
/// spec's animations as this move table names them): the back attacks,
/// the butterflies, the jump and flip attacks, the spins, the long leap,
/// the stabs down, the katas, the pull's attacks and the pair's.
pub fn unblockable(mv: Move) -> bool {
    use Move::*;
    mv.kata()
        || matches!(
            mv,
            A_BACK
                | A_BACKSTAB
                | A_BACK_CR
                | A_BACKFLIP_ATK
                | BUTTERFLY_LEFT
                | BUTTERFLY_RIGHT
                | JUMPATTACK_STAFF_LEFT
                | JUMPATTACK_STAFF_RIGHT
                | JUMPATTACK_DUAL
                | A_JUMP_T__B_
                | A_FLIP_STAB
                | A_FLIP_SLASH
                | SPINATTACK
                | SPINATTACK_DUAL
                | SPINATTACK_ALORA
                | LEAP_ATTACK
                | STABDOWN
                | STABDOWN_STAFF
                | STABDOWN_DUAL
                | PULL_ATTACK_STAB
                | PULL_ATTACK_SWING
                | DUAL_FB
                | DUAL_LR
        )
}

/// A lunge or a spin: what a tired blocker cannot stop.
pub fn lunge_or_spin(mv: Move) -> bool {
    matches!(
        mv,
        Move::A_LUNGE | Move::SPINATTACK | Move::SPINATTACK_DUAL | Move::SPINATTACK_ALORA
    )
}

/// A heavy style's blow for fatigued parries (Strong and Desann; `docs/SABER-RULES.md` 4.3).
pub fn heavy(style: Style) -> bool {
    style.spec().heavy_parry
}

/// Whether blocked blows from `style` deal heavy hilt wear (Strong, Desann and
/// Tavion; `docs/SABER-RULES.md` 7.5).
pub fn heavy_wear(style: Style) -> bool {
    style.spec().heavy_wear
}

/// How long the perfect window stays open at the duel's difficulty, before
/// the blocker's own Reflex save is counted (`standing::window_ms`).
pub fn window() -> u64 {
    window_with_rules(&rules::DEFAULTS)
}

/// [`window`] reading a live [`rules::RuleBook`].
pub fn window_with_rules(book: &rules::RuleBook) -> u64 {
    let w = &book.duel.perfect.window_ms;
    w[book.duel.difficulty.level.min(w.len() - 1)]
}

/// Whether the disarm guard refuses a disarm at `now` (`docs/SABER-RULES.md`
/// 4.6): the first starts the guard and is refused, as is any during it;
/// one after it (within as long again) takes the saber, and a later one
/// starts a guard anew. None at the hard difficulty.
pub fn guarded(duel: &mut Duel, now: u64) -> bool {
    guarded_with_rules(duel, now, &rules::DEFAULTS)
}

/// [`guarded`] reading a live [`rules::RuleBook`].
pub fn guarded_with_rules(duel: &mut Duel, now: u64, book: &rules::RuleBook) -> bool {
    let g = &book.duel.disarm.guard_ms;
    let guard = g[book.duel.difficulty.level.min(g.len() - 1)];
    if guard == 0 {
        return false;
    }
    if duel.guard_until == 0 || now >= duel.guard_until + guard {
        duel.guard_until = now + guard;
        return true;
    }
    if now < duel.guard_until {
        return true;
    }
    duel.guard_until = 0;
    false
}

/// Whether `from` lies in front of one at `origin` facing `yaw`
/// (`block::CONE`, the flat way's dot with the facing).
pub fn in_front(origin: Vec3, yaw: f32, from: Vec3) -> bool {
    in_front_with_rules(origin, yaw, from, &rules::DEFAULTS)
}

/// [`in_front`] reading a live [`rules::RuleBook`].
pub fn in_front_with_rules(origin: Vec3, yaw: f32, from: Vec3, book: &rules::RuleBook) -> bool {
    let (forward, _, _) = math::angle_vectors([0.0, yaw, 0.0]);
    let mut way = math::sub(from, origin);
    way[2] = 0.0;
    math::normalize(&mut way);
    math::dot(way, forward) > book.duel.block.cone
}

/// Whether a swinging blade from `attacker` hitting `origin` (facing `yaw`) at
/// `point` along `direction` enters within the duel blocking arc (`duel.block.cone`
/// for players, `duel.block.npc_cone` for NPCs).
pub fn blade_in_front(
    origin: Vec3,
    yaw: f32,
    npc: bool,
    attacker: Vec3,
    point: Vec3,
    direction: Vec3,
) -> bool {
    blade_in_front_with_rules(
        origin,
        yaw,
        npc,
        attacker,
        point,
        direction,
        &rules::DEFAULTS,
    )
}

/// [`blade_in_front`] reading a live [`rules::RuleBook`].
pub fn blade_in_front_with_rules(
    origin: Vec3,
    yaw: f32,
    npc: bool,
    attacker: Vec3,
    point: Vec3,
    direction: Vec3,
    book: &rules::RuleBook,
) -> bool {
    let threshold = if npc {
        book.duel.block.npc_cone
    } else {
        book.duel.block.cone
    };
    super::defence::blade_arc_check(origin, yaw, threshold, attacker, point, direction, book)
}

/// Where a blow met at `point` (units) meets a blocker standing at
/// `origin` with its eyes `eye_height` above it and facing `yaw`
/// (`docs/SABER-RULES.md` 3.1). Behind is tested first, and only for a
/// blocker that `guards_behind` (one with Jedi Defense). Then the point's
/// height against the eyes gives the band, and its side against the
/// blocker's right gives the side.
pub fn parry_met(
    origin: Vec3,
    eye_height: f32,
    yaw: f32,
    point: Vec3,
    guards_behind: bool,
) -> crate::skeleton::Met {
    parry_met_with_rules(
        origin,
        eye_height,
        yaw,
        point,
        guards_behind,
        &rules::DEFAULTS,
    )
}

/// [`parry_met`] reading a live [`rules::RuleBook`].
pub fn parry_met_with_rules(
    origin: Vec3,
    eye_height: f32,
    yaw: f32,
    point: Vec3,
    guards_behind: bool,
    book: &rules::RuleBook,
) -> crate::skeleton::Met {
    use crate::skeleton::Met;
    let p = &book.duel.perfect;
    let (forward, right, _) = math::angle_vectors([0.0, yaw, 0.0]);
    let flat = |from: Vec3| {
        let mut way = math::sub(point, from);
        way[2] = 0.0;
        math::normalize(&mut way);
        way
    };
    if guards_behind && math::dot(flat(origin), forward) <= p.behind {
        return Met::Behind;
    }
    let eyes = [origin[0], origin[1], origin[2] + eye_height];
    let height = point[2] - eyes[2];
    let side = math::dot(flat(eyes), right);
    let [upper, middle] = p.bands;
    let edge = if height > upper {
        p.sides[0]
    } else if height >= middle {
        p.sides[1]
    } else {
        return if side >= 0.0 {
            Met::LowRight
        } else {
            Met::LowLeft
        };
    };
    if side > edge {
        Met::Right
    } else if side < -edge {
        Met::Left
    } else {
        Met::Centre
    }
}

/// The weapon a perfect parry's table column names (`skeleton::stance::
/// PERFECT`): two blades for the dual style, a staff for the staff style,
/// and one blade for every other.
pub fn parry_blades(style: Option<Style>) -> usize {
    match style {
        Some(Style::Dual) => 1,
        Some(Style::Staff) => 2,
        _ => 0,
    }
}

/// A perfect parry's weapon timer (`docs/SABER-RULES.md` 3.1): a roll of
/// `roll` between the shortest and longest of `perfect::BLOCK_WAIT_MS`
/// after a `perfect` block, else of `perfect::PARRY_WAIT_MS` (a creature's
/// good parry).
pub fn parry_wait(perfect: bool, roll: impl FnOnce(i32, i32) -> i32) -> i32 {
    parry_wait_with_rules(perfect, roll, &rules::DEFAULTS)
}

/// [`parry_wait`] reading a live [`rules::RuleBook`].
pub fn parry_wait_with_rules(
    perfect: bool,
    roll: impl FnOnce(i32, i32) -> i32,
    book: &rules::RuleBook,
) -> i32 {
    let [shortest, longest] = if perfect {
        book.duel.perfect.block_wait_ms
    } else {
        book.duel.perfect.parry_wait_ms
    };
    roll(shortest, longest)
}

/// What holding the block button needs of the one holding it
/// (`docs/SABER-RULES.md` 2.2), as the weapon step sees it.
#[derive(Debug, Clone, Copy)]
pub struct Hold {
    /// A blade in hand (a lightsaber lit or to be lit, a sword, a
    /// vibroblade or a staff), not thrown. Every blade blocks under the
    /// Advanced rules: neither the Jedi Defense feat nor the weapon's
    /// proficiency feat decides whether the block button works. A character
    /// without the proficiency feat blocks at a penalty to their Defense
    /// instead (`standing::block_chance`). A stun baton and bare fists hold
    /// no block, because the weapon step reaches this rule only with a
    /// blade in hand.
    pub blade: bool,
    /// Its block points (`meter::meter`).
    pub meter: i32,
    pub on_ground: bool,
    /// Down, rolling, locked, in a special, a bounce, a knockaway or a
    /// broken move, swinging, or pressing another attack or a power.
    pub busy: bool,
}

/// Whether the block button blocks (`docs/SABER-RULES.md` 2.2).
pub fn can_hold(hold: &Hold) -> bool {
    can_hold_with_rules(hold, &rules::DEFAULTS)
}

/// [`can_hold`] reading a live [`rules::RuleBook`].
pub fn can_hold_with_rules(hold: &Hold, book: &rules::RuleBook) -> bool {
    hold.blade && hold.meter >= book.duel.meters.least && hold.on_ground && !hold.busy
}

/// Whether a block held while running blocks (`meters::RUN_LEAST`).
pub fn runs_blocking(meter: i32) -> bool {
    runs_blocking_with_rules(meter, &rules::DEFAULTS)
}

/// [`runs_blocking`] reading a live [`rules::RuleBook`].
pub fn runs_blocking_with_rules(meter: i32, book: &rules::RuleBook) -> bool {
    meter >= book.duel.meters.run_least
}

/// How fast `style` swings under the Advanced rules (`speed::STYLES`); a
/// melee weapon that is not a lightsaber (`None`) swings at the medium speed.
pub fn swing_speed(style: Option<Style>) -> f32 {
    swing_speed_with_rules(style, &rules::DEFAULTS)
}

/// [`swing_speed`] reading a live [`rules::RuleBook`].
pub fn swing_speed_with_rules(style: Option<Style>, book: &rules::RuleBook) -> f32 {
    let s = &book.duel.speed.styles;
    match style {
        Some(style) => s[style.spec().duel_speed_idx],
        None => s[1],
    }
}

/// The pace a saber move plays at beyond its own under the Advanced rules.
/// A swing is the start that winds it up and the attack itself. It plays at
/// its style's speed, and slower again while the fighter is tired. An
/// attack that follows a perfect block is quicker (a riposte). A reaction
/// plays at the speed of why it plays (`pace`). A return, which always plays
/// its full length, and a transition keep their own pace.
pub fn play_speed(duel: &Duel, style: Option<Style>, next: Move, now: u64) -> f32 {
    play_speed_with_rules(duel, style, next, now, &rules::DEFAULTS)
}

/// [`play_speed`] reading a live [`rules::RuleBook`].
pub fn play_speed_with_rules(
    duel: &Duel,
    style: Option<Style>,
    next: Move,
    now: u64,
    book: &rules::RuleBook,
) -> f32 {
    let mut factor = 1.0;
    if next.attack() && duel.riposte_until > now {
        factor /= book.duel.perfect.riposte_time;
    }
    let reaction = next.bounce() || next.broken() || next.ret();
    if reaction && duel.pace != Pace::Own {
        return factor * book.duel.speed.bounces[duel.pace as usize - 1];
    }
    if !(next.attack() || next.start()) {
        return factor;
    }
    let tired = if i32::from(duel.points) <= book.duel.meters.tired {
        book.duel.speed.tired
    } else {
        1.0
    };
    factor * swing_speed_with_rules(style, book) * tired
}
