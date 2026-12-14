//! Pure leaf helpers for unarmed punches, stun baton swings, and beast strikes.

use collision::{Body, UNIT};
use sim_core::SimId;

use crate::bulk::Bulk;
use crate::combat::fighter::Fists;
use crate::math::{self, Vec3};
use crate::motion::{self, Anim, AnimTable, MotionState};
use crate::object::Strike;
use crate::step::{BODY, humanoid_space_with_rules};
use crate::world::{body, round_of};

/// How far `strike`'s blows reach from the striker's centre to the target's
/// in JA units.
#[inline]
pub fn reach_with_rules(strike: &Strike, personal_space: f32, book: &rules::RuleBook) -> f32 {
    let hit = strike
        .hit_distance
        .min(book.creatures.beasts.max_hit_distance_m);
    (personal_space + hit) / UNIT + motion::HALF_WIDTH
}

/// How far a beast's `strike` reaches in JA units from its personal space in
/// metres.
#[inline]
pub fn strike_reach(strike: &Strike, personal_space: f32) -> f32 {
    strike_reach_with_rules(strike, personal_space, &rules::DEFAULTS)
}

/// [`strike_reach`] reading a live [`rules::RuleBook`].
#[inline]
pub fn strike_reach_with_rules(
    strike: &Strike,
    personal_space: f32,
    book: &rules::RuleBook,
) -> f32 {
    reach_with_rules(strike, personal_space, book)
}

/// How far a humanoid's punch reaches in JA units from its personal space in
/// metres.
#[inline]
pub fn punch_reach(personal_space: f32) -> f32 {
    punch_reach_with_rules(personal_space, &rules::DEFAULTS)
}

/// [`punch_reach`] reading a live [`rules::RuleBook`].
#[inline]
pub fn punch_reach_with_rules(personal_space: f32, book: &rules::RuleBook) -> f32 {
    reach_with_rules(
        &fists(0, book),
        humanoid_space_with_rules(personal_space, book),
        book,
    )
}

/// How far a player's punch reaches centre to centre in metres.
#[inline]
pub fn player_punch_reach_m() -> f32 {
    punch_reach(0.0) * UNIT
}

/// The horizontal centre and extra radius above humanoid width of a character's
/// body round in JA units.
#[inline]
pub fn met_round(id: SimId, ps: &MotionState, bulk: Option<&Bulk>) -> ([f32; 2], f32) {
    let (centre, radius) = round_of(&body(id, ps, bulk));
    (centre, (radius - motion::HALF_WIDTH).max(0.0))
}

/// How far in metres a striker at `from` stands from a creature standing as
/// `foe` with optional `bulk`, measured to its met round.
#[inline]
pub fn player_punch_apart_m(from: Vec3, foe: &MotionState, bulk: Option<&Bulk>) -> f32 {
    let ([x, y], wider) = met_round(SimId(0), foe, bulk);
    (math::flat_length([x - from[0], y - from[1], 0.0]) - wider) * UNIT
}

/// The fists represented as a `Strike` with hit moment `hit_ms`.
#[inline]
pub fn fists(hit_ms: u16, book: &rules::RuleBook) -> Strike {
    Strike {
        weapon: None,
        hit_distance: book.creatures.fists.reach_m,
        hit_ms,
    }
}

/// The punch animation thrown after `chain` punches.
#[inline]
pub fn punch(chain: u8) -> Anim {
    if chain.is_multiple_of(2) {
        Anim::BOTH_MELEE1
    } else {
        Anim::BOTH_MELEE2
    }
}

/// A stun baton swing: clip name, hit moment in ms, and interval until the
/// next swing in ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatonSwing {
    pub clip: &'static str,
    pub hit_ms: u16,
    pub interval_ms: u16,
}

/// The stun baton swing thrown after `chain` swings.
#[inline]
pub fn baton_swing(chain: u8) -> BatonSwing {
    baton_swing_with_rules(chain, &rules::DEFAULTS)
}

/// [`baton_swing`] reading a live [`rules::RuleBook`].
#[inline]
pub fn baton_swing_with_rules(chain: u8, book: &rules::RuleBook) -> BatonSwing {
    let baton = &book.weapons.baton;
    let (clip, hit_ms) = match chain.is_multiple_of(2) {
        true => ("g1a1", baton.g1a1_hit_ms),
        false => ("g1a2", baton.g1a2_hit_ms),
    };
    BatonSwing {
        clip,
        hit_ms,
        interval_ms: hit_ms + baton.next_after_hit_ms,
    }
}

/// When `anim`'s punch blow strikes in ms at normal speed.
#[inline]
pub fn punch_hit_ms_with_rules(anims: &AnimTable, anim: Anim, book: &rules::RuleBook) -> u16 {
    let length = anims.get(anim).length_ms();
    let length = if length > 0 {
        length
    } else {
        book.combat.timing.round_ms as i32
    };
    (length / 2).clamp(0, i32::from(u16::MAX)) as u16
}

/// The duration and hit moment in ms of a bare-handed punch for `fists` and
/// `chain`.
#[inline]
pub fn punch_timing_of(
    fists: Fists,
    chain: u8,
    anims: &AnimTable,
    book: &rules::RuleBook,
) -> (i32, u16) {
    if fists.finishing() {
        return finisher_timing(fists, book);
    }
    let anim = punch(chain);
    let hit = i32::from(punch_hit_ms_with_rules(anims, anim, book));
    at_style_speed(fists, chained(anims, anim, book), hit, book)
}

/// The duration and hit moment in ms of the bare-handed finisher in `fists`.
#[inline]
pub fn finisher_timing(fists: Fists, book: &rules::RuleBook) -> (i32, u16) {
    let rules = &book.duel.fists;
    let at = usize::from(fists.style.min(Fists::STYLES - 1)) * usize::from(Fists::FINISHERS)
        + usize::from(fists.finisher.clamp(1, Fists::FINISHERS) - 1);
    let hit = rules.finisher_hit_ms[at.min(rules.finisher_hit_ms.len() - 1)];
    at_style_speed(fists, rules.finisher_ms, hit, book)
}

/// Scales `length` and `hit` in ms by `fists`'s style speed.
#[inline]
fn at_style_speed(fists: Fists, length: i32, hit: i32, book: &rules::RuleBook) -> (i32, u16) {
    let speed = book.duel.speed.fists[usize::from(fists.style.min(Fists::STYLES - 1))].max(1);
    let hit = (hit * 100 / speed).clamp(0, i32::from(u16::MAX)) as u16;
    ((length * 100 / speed).max(1), hit)
}

/// How long a chained punch `anim` lasts in ms.
#[inline]
fn chained(anims: &AnimTable, anim: Anim, book: &rules::RuleBook) -> i32 {
    match anims.get(anim).length_ms() {
        length if length > 0 => length,
        _ => book.combat.timing.round_ms as i32,
    }
}

/// Whether `[cx, cy]` stands inside the horizontal forward cone of `ps` with
/// cosine threshold `min_dot`.
#[inline]
pub fn in_cone(ps: &MotionState, [cx, cy]: [f32; 2], min_dot: f32) -> bool {
    let (forward, ..) = math::angle_vectors([0.0, ps.view[1], 0.0]);
    let mut way = [cx - ps.origin[0], cy - ps.origin[1], 0.0];
    let apart = math::normalize(&mut way);
    apart == 0.0 || math::dot(way, forward) >= min_dot
}

/// Whether `target_center` stands inside a beast's forward strike arc.
#[inline]
pub fn beast_in_arc_with_rules(
    ps: &MotionState,
    target_center: [f32; 2],
    book: &rules::RuleBook,
) -> bool {
    in_cone(ps, target_center, book.creatures.beasts.front)
}

/// The cadence in ms for a humanoid blow: a baton swing interval or a full
/// combat round.
#[inline]
pub fn blow_cadence_ms(swing: Option<BatonSwing>, book: &rules::RuleBook) -> u32 {
    swing.map_or(book.combat.timing.round_ms as u32, |swing| {
        u32::from(swing.interval_ms)
    })
}

/// A character or bashable target position snapshot for strike targeting.
#[derive(Clone, Copy)]
pub struct Standing {
    pub id: SimId,
    pub origin: Vec3,
    pub round: ([f32; 2], f32),
    pub chest: Vec3,
    pub alive: bool,
    pub party: bool,
}

/// Projects a bashable door or placeable `body` to its closest point from
/// `origin` in JA units.
#[inline]
pub fn nearest(body: &Body, origin: Vec3) -> Standing {
    let point: Vec3 = std::array::from_fn(|i| {
        let at = origin[i] * UNIT;
        if at < body.min[i] || at > body.max[i] {
            at.clamp(body.min[i], body.max[i]) / UNIT
        } else {
            origin[i]
        }
    });
    Standing {
        id: SimId(body.entity & !BODY),
        origin: point,
        round: ([point[0], point[1]], 0.0),
        chest: point,
        alive: true,
        party: false,
    }
}

/// Selects the target in front of `ps` matching `meets`, preferring `target`
/// then nearest.
pub fn in_front(
    ps: &MotionState,
    bodies: &[Standing],
    own: SimId,
    target: Option<SimId>,
    meets: impl Fn(&Standing) -> bool,
    book: &rules::RuleBook,
) -> Option<Standing> {
    let front = book.creatures.fists.front;
    let flat = |body: &Standing| {
        let ([x, y], _) = body.round;
        [x - ps.origin[0], y - ps.origin[1], 0.0]
    };
    let mut met = bodies
        .iter()
        .filter(|body| body.id != own && meets(body) && in_cone(ps, body.round.0, front));
    let nearest = met
        .clone()
        .min_by(|a, b| math::length(flat(a)).total_cmp(&math::length(flat(b))));
    met.find(|body| Some(body.id) == target)
        .or(nearest)
        .copied()
}
