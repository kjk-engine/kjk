//! KOTOR's own attack, after the blades: for creatures JA's swings cannot
//! drive (a model of type S or L in `appearance.2da`: beasts, droids and
//! aliens with bones of their own; `module::Strike`), a katarn's gore, a
//! kath hound's bite, a rancor's claws; and for a humanoid with nothing in
//! its hands, its fists. On the authority and in replays, and in prediction
//! for the players' own (as their shots: `fire`).
//!
//! A creature with a strike and nothing in its hands (its weapon timer
//! runs in move_body's plain step, as fists' does) begins an attack when its
//! mind holds attack and its target stands within its reach: its personal
//! space (`perspace`) and its `hitdist` past it, to the target's body. The
//! attack takes `beasts::EVERY_MS` (longer where its model's hit moment
//! comes later: `round_ms`), and its attacks deal `beasts::PER_ROUND`
//! KOTOR attacks' damage over a round between them (`cadence`; Knight and
//! Master Speed's extra attacks scale the hit in `hurt`, as for every
//! weapon hit, C2). Its blow lands at its model's hit
//! moment (`Strike::hit_ms`) on the target, if it is still within reach: a
//! hit of its creature weapon (bare, `Weapon::UNARMED`, without one)
//! through the pipeline every weapon hit takes (`combat::damage`), unless
//! the target's blade turns it (`sabers::strike_block`, in `harm`). Both
//! sides count as in combat from then (`hurt`), and the target hears it was
//! attacked (its `last_attacker`, which raises its `OnAttacked`).
//!
//! A creature of these types holding a weapon fights with it as a humanoid
//! does (a Gamorrean's axe swings JA's way); humanoids (types B and F) never
//! strike so.
//!
//! A humanoid with nothing in its hands, a player or a creature, punches
//! (as JA's melee weapon does) with its fists, `Weapon::UNARMED`: `BOTH_MELEE1` and
//! `BOTH_MELEE2` in turn on the torso (by `SaberState::chain`'s parity, which
//! a change of weapons puts back to the first), held their length, so the
//! snapshot carries the punch to every view. A player's attack throws one
//! whoever stands there; a mind's, as a beast's, only with its target
//! within reach. A punch is a beast's attack in all else: its reach a
//! body's personal space (its appearance's; a player's a humanoid's,
//! `HUMAN_SPACE_M`) and `FIST_M` past it, about as far as JA's punch
//! reaches (20 units out, 8 on, a 6-unit box), its blow halfway through the
//! punch (`punch_hit_ms`), a round's cadence. Its blow lands on the foe in
//! front within reach (`FRONT`): its target if that is one, else the
//! nearest; with friendly fire off the party's fists pass through the party
//! as its shots do (`Targets::met_by`).
//!
//! Under the Advanced rules bare hands chain their punches instead
//! (`chained`): each punch lasts its own clip, and the next one starts as
//! soon as it ends, while attack is held or after a press made during the
//! punch (`Fighter::fists`). Its blow lands at its hit moment counted from
//! when it began (`Fighter::punched_at`), so a spin kick out of it adds no
//! second blow. Each blow counts the punch's length (`cadence`), so the
//! punches of a round deal one round's damage.
//!
//! A stun baton (`baseitems.2da` row 1, TSL's plasma torch among them: no
//! blade the weapon step swings, `combat::saber::Held::Other`) swings
//! KOTOR's own baton swings, `g1a1` and `g1a2` in turn (`baton_swing`; the
//! view draws them on the upper body), reaching as the fists do. Each swing
//! begins a short while after the last one's blow
//! (`rules::weapons::baton`), so a held attack swings without a stop, and
//! each blow is paced by that interval (`blow_cadence_ms`): the swings of a
//! round deal one round's damage. Its blow is a hit of the baton itself, so
//! the party breaks a door with it as with any blow (`objects`; the
//! torch's Door Cutting).
//!
//! A humanoid's fists and stun baton carry the melee feat line chosen for
//! them (`Picks::hands`, the next-feat key), as KOTOR's action menu offers
//! Power Attack, Critical Strike and Flurry for every attack that is not a
//! ranged weapon's: the blow's weapon as the line shapes it (`Kit::carry`),
//! with Flurry a shorter round (`round_ms`, `Kit::line_speed`) and a lowered
//! Defense for the round after (`Kit::line_defence`). A beast's strike
//! carries none.

use bevy_ecs::prelude::*;
use collision::UNIT;

use super::{
    Avatar, Clock, Fighting, Hit, Hits, Id, Object, Player, PlayerSheet, Static, StepReason, held,
    in_party, sheet_of,
};
use crate::combat::Weapon;
use crate::combat::damage::{self, FriendlyFire, ROUND_MS, Source};
use crate::combat::items;
use crate::combat::mind;
use crate::combat::picks::Melee;
use crate::combat::saber::Change;
use crate::combat::saber::Kit;
use crate::combat::sheet::Delivery;
use crate::input::buttons;
use crate::math::{self, Vec3};
use crate::module::Strike;
use crate::motion::{self, Anim, AnimTable};
use crate::snapshot::SimId;
use rules::creatures::beasts;

/// A humanoid's one punch a round (ms).
const CADENCE_MS: i32 = ROUND_MS as i32;

/// How far past its personal space a punch lands (metres).
const FIST_M: f32 = rules::creatures::fists::REACH_M;
/// A humanoid's personal space where nothing gives one (a player's body,
/// whose appearance the sim does not hold).
const HUMAN_SPACE_M: f32 = rules::creatures::fists::HUMAN_SPACE_M;
/// A punch lands on a body this near where its thrower looks (the cosine).
const FRONT: f32 = rules::creatures::fists::FRONT;

/// How far `strike`'s blows reach from the striker's centre to the
/// target's (units): its personal space and `hitdist` (metres), and the
/// target's body.
fn reach(strike: &Strike, personal_space: f32) -> f32 {
    (personal_space + strike.hit_distance) / UNIT + motion::HALF_WIDTH
}

/// How far a beast's `strike` reaches (units, as `reach`), from its
/// personal space (metres).
pub(super) fn strike_reach(strike: &Strike, personal_space: f32) -> f32 {
    reach(strike, personal_space)
}

/// How far a humanoid's punch reaches (units, as `reach`), from its
/// personal space (metres; 0 for none known).
pub(super) fn punch_reach(personal_space: f32) -> f32 {
    reach(&fists(0), humanoid_space(personal_space))
}

/// How far a player's punch reaches (metres, centre to centre): a
/// humanoid's personal space, `FIST_M` past it, and a humanoid target's
/// body (the playthrough's chase steps in to it with nothing in hand,
/// measured by `player_punch_apart_m`).
pub fn player_punch_reach_m() -> f32 {
    punch_reach(0.0) * UNIT
}

/// A body as a blow meets it (units, from above): the middle of its round
/// and how much wider than a humanoid's that round is (`movement::round_of`,
/// the round bodies meet each other by). A humanoid's is its origin and 0;
/// one met where its model is drawn (`module::Bulk`: a boma, a droid) may
/// stand wider, its middle off its origin, and a blow reaches it there, as
/// a body walking up to it stops at its round.
fn met_round(
    id: SimId,
    ps: &motion::MotionState,
    bulk: Option<&crate::module::Bulk>,
) -> ([f32; 2], f32) {
    let (centre, radius) = super::movement::round_of(&super::body(id, ps, bulk));
    (centre, (radius - motion::HALF_WIDTH).max(0.0))
}

/// How far (metres) one standing at `from` (units) stands from a creature
/// standing as `foe` (its `bulk` where its model is drawn), as a blow
/// measures it: from the middle of its round, less however much wider than
/// a humanoid's that is (`met_round`), so a punch reaches it within
/// `player_punch_reach_m` (the playthrough's chase steps in by this; a
/// boma's round, 1.07 m wide and its middle 1.2 m before its origin, held
/// the player past the punch measured to its origin).
pub fn player_punch_apart_m(
    from: Vec3,
    foe: &motion::MotionState,
    bulk: Option<&crate::module::Bulk>,
) -> f32 {
    let ([x, y], wider) = met_round(SimId(0), foe, bulk);
    (math::flat_length([x - from[0], y - from[1], 0.0]) - wider) * UNIT
}

/// A humanoid's personal space: its own, else `HUMAN_SPACE_M`.
pub(crate) fn humanoid_space(personal_space: f32) -> f32 {
    if personal_space > 0.0 {
        personal_space
    } else {
        HUMAN_SPACE_M
    }
}

/// The fists as a strike, its blow `hit_ms` into the punch.
fn fists(hit_ms: u16) -> Strike {
    Strike {
        weapon: None,
        hit_distance: FIST_M,
        hit_ms,
    }
}

/// The punch thrown after `chain` punches: the left, then the right (JA's
/// weapon step alternates them).
pub(crate) fn punch(chain: u8) -> Anim {
    if chain.is_multiple_of(2) {
        Anim::BOTH_MELEE1
    } else {
        Anim::BOTH_MELEE2
    }
}

/// A stun baton's swing (TSL's plasma torch's too): KOTOR's own clip,
/// when its blow hits (ms into it), and how long until the next swing
/// begins while attack is held (ms; `rules::weapons::baton`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatonSwing {
    pub clip: &'static str,
    pub hit_ms: u16,
    pub interval_ms: u16,
}

/// The swing thrown after `chain` swings: `g1a1`, then `g1a2`, in turn.
pub fn baton_swing(chain: u8) -> BatonSwing {
    use rules::weapons::baton;
    let (clip, hit_ms) = match chain.is_multiple_of(2) {
        true => ("g1a1", baton::G1A1_HIT_MS),
        false => ("g1a2", baton::G1A2_HIT_MS),
    };
    BatonSwing {
        clip,
        hit_ms,
        interval_ms: hit_ms + baton::NEXT_AFTER_HIT_MS,
    }
}

/// The cadence a humanoid's blow is paced by (`damage::pace`): a baton
/// swing's interval, else a whole round.
fn blow_cadence_ms(swing: Option<BatonSwing>) -> u32 {
    swing.map_or(CADENCE_MS as u32, |swing| u32::from(swing.interval_ms))
}

/// When `anim`'s blow lands (ms into it): halfway, the fist out; half a
/// round where the table lacks it.
pub(crate) fn punch_hit_ms(anims: &AnimTable, anim: Anim) -> u16 {
    let length = anims.get(anim).length_ms();
    let length = if length > 0 { length } else { CADENCE_MS };
    (length / 2).clamp(0, i32::from(u16::MAX)) as u16
}

/// A character as a blow may meet it: its place, its body's round
/// (`met_round`), its chest, whether it lives, whether it is of the party.
#[derive(Clone, Copy)]
struct Standing {
    id: SimId,
    origin: Vec3,
    round: ([f32; 2], f32),
    chest: Vec3,
    alive: bool,
    party: bool,
}

/// The strikes system (see the module documentation).
#[allow(clippy::type_complexity)]
pub(super) fn strikes(
    clock: Res<Clock>,
    level: Res<Static>,
    mut hits: ResMut<Hits>,
    (scripts, scene, talking, rules): (
        Res<super::scripts::Scripts>,
        Res<super::scene::Held>,
        Res<super::Talking>,
        Res<super::Rules>,
    ),
    mut actors: Query<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &mut Player,
        &mut Fighting,
    )>,
    placed: Query<(&Id, &Object), Without<Player>>,
) {
    let now = clock.time_ms;
    let msec = clock.msec as i32;
    let anims = &level.0.anims;
    // Everyone as they stand after the moves, by id.
    let mut bodies: Vec<Standing> = actors
        .iter()
        .map(|(id, avatar, object, _, player, fighting)| {
            let ps = &player.0;
            let bulk = super::object_bulk(object);
            Standing {
                id: id.0,
                origin: ps.origin,
                round: met_round(id.0, ps, bulk),
                chest: mind::chest_of(ps, bulk),
                alive: fighting.0.alive(),
                party: in_party(avatar, &fighting.0),
            }
        })
        .collect();
    bodies.sort_by_key(|body| body.id);
    let bashable = super::objects::bodies(
        placed.iter(),
        super::objects::Regard::of(&level.0, &scripts.state),
    );
    // The companion leading the party (`lent`) is its player's hands: it
    // throws a punch at their press, and punches what may be bashed, as
    // their own body does (TSL's Bao-Dur led to strike a force field open:
    // `a_ffield_baodur`).
    let lent = super::lent(&scripts.state.party);
    let mut rows: Vec<_> = actors.iter_mut().collect();
    rows.sort_by_key(|(id, ..)| id.0);
    for (id, avatar, object, sheet, mut player, mut fighting) in rows {
        if clock.reason == StepReason::Predict && avatar.is_none() {
            continue;
        }
        let facts = object.and_then(|object| object.facts.as_ref());
        let fighter = &mut fighting.0;
        let sheet = sheet_of(sheet, object);
        let in_hand = held(&sheet, fighter);
        // A grab's clips hold the weapon timer as JA's do, with no punch
        // under way (`grapples`).
        let grabbing = fighter.grapple.is_some() || motion::is_grapple(player.0.torso.anim);
        if !fighter.alive()
            || grabbing
            || !matches!(in_hand.delivery, Delivery::Unarmed | Delivery::Baton)
        {
            continue;
        }
        let personal_space = facts.map_or(0.0, |facts| facts.personal_space);
        let beast = facts.and_then(|facts| facts.strike);
        // A stun baton (or TSL's plasma torch) swings KOTOR's own baton
        // swings. The one under way is the one before the chain's next.
        let swings = beast.is_none() && in_hand.delivery == Delivery::Baton;
        let baton = swings.then(|| baton_swing(fighter.saber.chain.wrapping_add(1)));
        // Under the Advanced rules bare hands chain their punches
        // (`chained`). Under JA's they throw one a round.
        let chains = beast.is_none()
            && in_hand.delivery == Delivery::Unarmed
            && scene.saber_rules(&talking.0, id.0, rules.0).duel();
        let pressed = fighter.last_command.buttons & buttons::ATTACK != 0;
        let keys = fighter.fists;
        fighter.fists.held = pressed;
        // A punch under way is likewise the one before the chain's next. A
        // baton's blow is one of what is in hand.
        let (strike, space) = match (beast, baton) {
            (Some(strike), _) => (strike, personal_space),
            (None, Some(swing)) => (
                Strike {
                    weapon: Some(in_hand),
                    ..fists(swing.hit_ms)
                },
                humanoid_space(personal_space),
            ),
            (None, None) => (
                fists(punch_hit_ms(
                    anims,
                    punch(fighter.saber.chain.wrapping_add(1)),
                )),
                humanoid_space(personal_space),
            ),
        };
        let ps = &player.0;
        let reach = reach(&strike, space);
        // Across the floor, as a mind closes in, to the body where it is met
        // (`met_round`); not a floor away.
        let within = |body: &Standing| {
            let ([cx, cy], wider) = body.round;
            let (x, y) = (cx - ps.origin[0], cy - ps.origin[1]);
            let z = body.origin[2] - ps.origin[2];
            body.alive && (x * x + y * y).sqrt() <= reach + wider && z.abs() <= reach
        };
        let target = fighter
            .target
            .and_then(|target| bodies.binary_search_by_key(&target, |body| body.id).ok())
            .map(|at| bodies[at])
            .filter(within);
        let held_up = fighter.force.stunned(now) || fighter.pain_until > now;
        let wait = fighter.weapon_wait_ms;
        // The punch under way, the chain's last.
        let thrown = punch(fighter.saber.chain.wrapping_add(1));
        // A baton swing lasts its interval, and a chained punch its clip.
        let base = match (baton, chains) {
            (Some(swing), _) => i32::from(swing.interval_ms),
            (None, true) => chained(anims, thrown),
            (None, false) => CADENCE_MS,
        };
        let round = round_ms(&sheet, beast.map(|strike| strike.hit_ms), base);
        if wait > 0 {
            // A press during a chained punch throws the next one as it ends.
            if chains && pressed && !keys.held {
                fighter.fists.queued = true;
            }
            // A baton's blow lands only in a swing it began, not as a timer
            // a grenade's throw or a weapon change raised runs down.
            let swinging = baton.is_none_or(|swing| {
                fighter.swung_at > 0
                    && now.saturating_sub(fighter.swung_at) <= u64::from(swing.interval_ms)
            });
            // The blow, the step the attack passes its hit moment. A chained
            // punch's lands only in the punch itself (`punched_at`), not as
            // a kick out of it runs the timer down past the mark.
            let landing = match chains {
                true => {
                    let since = now.saturating_sub(fighter.punched_at) as i64;
                    let hit = i64::from(strike.hit_ms);
                    fighter.punched_at > 0 && since >= hit && since - i64::from(msec) < hit
                }
                false => {
                    let mark = (round - i32::from(strike.hit_ms)).max(1);
                    swinging && wait <= mark && wait + msec > mark
                }
            };
            let foe = match beast {
                _ if !landing || held_up => None,
                Some(_) => target,
                None => {
                    let party = in_party(avatar, fighter) || lent == Some(id.0);
                    let apart = level.0.friendly_fire == FriendlyFire::Off && party;
                    // The party punches what may be bashed too (`objects`).
                    let near: Vec<Standing> = match party {
                        true => (bodies.iter().copied())
                            .chain(bashable.iter().map(|body| nearest(body, ps.origin)))
                            .collect(),
                        false => bodies.clone(),
                    };
                    in_front(ps, &near, id.0, target.map(|body| body.id), |body| {
                        within(body) && !(apart && body.party)
                    })
                }
            };
            if let Some(foe) = foe {
                let (kit, line) = feat_line(&sheet, beast.is_some());
                let mut weapon = kit.carry(
                    line,
                    strike.weapon.unwrap_or(Weapon::UNARMED),
                    level.0.game(),
                );
                weapon.damage_bonus = weapon
                    .damage_bonus
                    .saturating_add(items::stim_damage(&fighter.pack));
                let mut direction = math::sub(foe.origin, ps.origin);
                direction[2] = 0.0;
                math::normalize(&mut direction);
                hits.0.push(Hit {
                    attacker: id.0,
                    target: foe.id,
                    source: Source::Weapon {
                        weapon,
                        cadence_ms: match (beast, baton) {
                            (Some(_), _) => cadence(round, true),
                            (None, Some(_)) => blow_cadence_ms(baton),
                            (None, None) => cadence(base, false),
                        },
                        share: 1000,
                        area: false,
                        second: None,
                        sure: false,
                    },
                    // Its chest, on the striker's side.
                    point: Some(math::mad(foe.chest, -motion::HALF_WIDTH, direction)),
                    direction: Some(direction),
                });
            }
            continue;
        }
        let wanted = pressed || (chains && fighter.fists.queued);
        fighter.fists.queued = false;
        if !wanted || held_up {
            continue;
        }
        let force = &fighter.force;
        let saber = &fighter.saber;
        let starts = match beast {
            Some(_) => target.is_some(),
            // Not gripped, its hand out, changing weapons or down (as a
            // shot waits: `fire`).
            None => {
                (super::played(id.0, avatar, lent) || target.is_some())
                    && force.gripped_by.is_none()
                    && !force.hand_out(now)
                    && saber.change == Change::None
                    && !saber.floored()
            }
        };
        if !starts {
            continue;
        }
        // A new attack; the timer's overrun carries into it, so the rounds
        // keep their length. A baton's next swing lasts its own interval,
        // and a chained punch as long as its own clip.
        let next = match (swings, chains) {
            (true, _) => i32::from(baton_swing(fighter.saber.chain).interval_ms),
            (false, true) => chained(anims, punch(fighter.saber.chain)),
            (false, false) => base,
        };
        fighter.weapon_wait_ms =
            wait.max(-msec) + round_ms(&sheet, beast.map(|strike| strike.hit_ms), next);
        fighter.combat_until = now + super::COMBAT_MS;
        if beast.is_none() {
            let (kit, line) = feat_line(&sheet, false);
            let lowered = kit.line_defence(line, level.0.game());
            if lowered > 0 {
                fighter.shooting.lower_defence(lowered, now);
            }
            let chain = fighter.saber.chain;
            fighter.saber.chain = (chain % 2) ^ 1;
            // Attacking shows a mind-tricking character again (JA).
            fighter.force.tricked = 0;
            // Only a punch with bare hands can be followed by the spin
            // kick, not a stun baton's blow.
            if in_hand.delivery == Delivery::Unarmed {
                fighter.punched_at = now;
            }
            // A baton's swing is KOTOR's own clip, which the view draws on
            // the upper body. Fists throw JA's punch.
            match swings {
                true => fighter.swung_at = now,
                false => motion::react(&mut player.0, anims, punch(chain), true),
            }
        }
    }
}

/// The melee feat line a humanoid's fists or stun baton carry, with the
/// sheet's kit that shapes it; none for a beast's strike.
pub(super) fn feat_line(sheet: &crate::combat::Sheet, beast: bool) -> (Kit, Melee) {
    let line = match beast {
        true => Melee::None,
        false => sheet.picks.hands(),
    };
    (Kit::of(sheet), line)
}

/// How long an attack lasts (ms). A beast's (`beast`, its model's hit
/// moment) takes `beasts::EVERY_MS`, or as long as its hit moment where
/// that comes later. A humanoid's punch takes `base`: KOTOR's round, or a
/// chained punch's own clip (`chained`). A baton swing takes its interval.
/// It is shorter by the attack speed the line chosen for the fists or baton
/// carries (`Kit::line_speed`, Flurry's), and its blow still deals the
/// damage of `base` (`cadence`).
fn round_ms(sheet: &crate::combat::Sheet, beast: Option<u16>, base: i32) -> i32 {
    if let Some(hit_ms) = beast {
        return beasts::EVERY_MS.max(i32::from(hit_ms));
    }
    if sheet.picks.hands() != Melee::Flurry {
        return base;
    }
    let (kit, line) = feat_line(sheet, false);
    base * 1000 / i32::from(kit.line_speed(line))
}

/// How long a chained punch `anim` lasts (ms): its clip, or a round where
/// the table lacks it. Under the Advanced rules bare hands punch again as
/// soon as the last punch ends, on each press of attack or while it is
/// held. A press made during a punch is kept and throws the next one as it
/// ends.
fn chained(anims: &AnimTable, anim: Anim) -> i32 {
    match anims.get(anim).length_ms() {
        length if length > 0 => length,
        _ => CADENCE_MS,
    }
}

/// The time a blow's damage is counted over (ms, `damage::pace`). A punch
/// counts the time it takes without Flurry (`base`): a whole round, or a
/// chained punch's clip, so the punches of a round deal one round's
/// damage. A beast's attack that takes `round` counts as much of it as
/// makes its attacks deal `beasts::PER_ROUND` KOTOR attacks' damage over a
/// round where every other attacker's deal `damage::PACE`.
fn cadence(round: i32, beast: bool) -> u32 {
    if !beast {
        return round.max(1) as u32;
    }
    let counted = i64::from(round) * i64::from(beasts::PER_ROUND) / damage::PACE;
    counted.max(1) as u32
}

/// A door or placeable that may be bashed (`body`, metres) as a punch
/// meets it: at its point nearest a striker standing at `origin` (units),
/// as though a body stood there.
fn nearest(body: &collision::Body, origin: Vec3) -> Standing {
    // Within the body's span on an axis, the thrower's own coordinate, not
    // one scaled there and back: one standing in a force field's doorway
    // touches it (no way to it at all, so in front), where the round trip
    // left a hair's way off in any direction (TSL's Bao-Dur in the old
    // military base's field by the reactor, punching the air).
    let point: Vec3 = std::array::from_fn(|i| {
        let at = origin[i] * UNIT;
        if at < body.min[i] || at > body.max[i] {
            at.clamp(body.min[i], body.max[i]) / UNIT
        } else {
            origin[i]
        }
    });
    Standing {
        id: SimId(body.entity & !super::BODY),
        origin: point,
        round: ([point[0], point[1]], 0.0),
        chest: point,
        alive: true,
        party: false,
    }
}

/// The body in front of `ps` (`FRONT`) that `meets` lets a punch land on:
/// `target` if it is one, else the nearest (the lowest id of the nearest),
/// never the thrower `own`.
fn in_front(
    ps: &motion::MotionState,
    bodies: &[Standing],
    own: SimId,
    target: Option<SimId>,
    meets: impl Fn(&Standing) -> bool,
) -> Option<Standing> {
    let (forward, ..) = math::angle_vectors([0.0, ps.view[1], 0.0]);
    // To the middle of its round, where a blow meets it (`met_round`).
    let flat = |body: &Standing| {
        let ([x, y], _) = body.round;
        [x - ps.origin[0], y - ps.origin[1], 0.0]
    };
    let mut met = bodies.iter().filter(|body| {
        let mut way = flat(body);
        let apart = math::normalize(&mut way);
        body.id != own && meets(body) && (apart == 0.0 || math::dot(way, forward) >= FRONT)
    });
    let nearest = met
        .clone()
        .min_by(|a, b| math::length(flat(a)).total_cmp(&math::length(flat(b))));
    met.find(|body| Some(body.id) == target)
        .or(nearest)
        .copied()
}

#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
pub use probes::{
    baton_probes, blade_taken_probes, bystander_probes, fist_probes, hold_probes, probes,
    sheath_probes,
};
/// The blow at the end of a Force leap (`motion::Move::force_leap`), the
/// step its leap passes `motion::LEAP_BLOW_MS`: one attack of the
/// lightsaber in hand on the enemy it leapt at, if that one is alive and
/// still within `specials::LEAP_REACH` of the leaper, as a whole roll
/// through the pipeline every weapon hit takes (`combat::damage`), so the
/// enemy's blade may turn it. Advanced Force Jump and Force Jump Mastery
/// add `specials::LEAP_BONUS` to its attack and damage. As it leaves the
/// ground and as it lands, the leaper shows KOTOR's Force Jump effect
/// (`specials::LEAP_VISUAL`). On the authority
/// and in replays, and in prediction for the players' own, as `strikes`.
#[allow(clippy::type_complexity)]
pub(super) fn leap_blows(
    clock: Res<Clock>,
    scripts: Res<super::scripts::Scripts>,
    mut hits: ResMut<Hits>,
    mut actors: Query<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &Player,
        &mut Fighting,
    )>,
) {
    use rules::saber_moves::specials;
    let now = clock.time_ms;
    let msec = u64::from(clock.msec);
    let lent = super::lent(&scripts.state.party);
    let mut bodies: Vec<(SimId, Vec3, Vec3, bool, f32)> = actors
        .iter()
        .map(|(id, _, object, _, player, fighting)| {
            let bulk = super::object_bulk(object);
            let radius = (super::movement::personal_space(object) / UNIT).max(motion::HALF_WIDTH);
            (
                id.0,
                player.0.origin,
                mind::chest_of(&player.0, bulk),
                fighting.0.alive(),
                radius,
            )
        })
        .collect();
    bodies.sort_by_key(|(id, ..)| *id);
    let mut rows: Vec<_> = actors.iter_mut().collect();
    rows.sort_by_key(|(id, ..)| id.0);
    for (id, avatar, object, sheet, player, mut fighting) in rows {
        if clock.reason == StepReason::Predict && !super::played(id.0, avatar, lent) {
            continue;
        }
        let Some(leap) = fighting.0.leap.filter(|_| fighting.0.alive()) else {
            continue;
        };
        let since = leap.elapsed(now);
        // KOTOR's Force Jump effect as it leaves the ground and as it lands.
        // The takeoff is timed from when it left (`Leap::took_off`). A leap
        // started in the air has its start set back past
        // `motion::LEAP_TAKEOFF_MS`, so that mark is never crossed.
        let crossed = |mark: u64| since >= mark && since < mark + msec;
        let took_off = leap.flown && now >= leap.took_off && now < leap.took_off + msec;
        if took_off || crossed(motion::LEAP_LANDING_MS) {
            let visual = crate::combat::fighter::Visual {
                row: specials::LEAP_VISUAL,
                ms: 0,
                beam: false,
                part: 0,
            };
            fighting.0.record(crate::combat::fighter::Event::visual(
                visual,
                Some(id.0),
                None,
                clock.tick,
            ));
        }
        let fighter = &fighting.0;
        if !(since >= motion::LEAP_BLOW_MS && since < motion::LEAP_BLOW_MS + msec) {
            continue;
        }
        let sheet = sheet_of(sheet, object);
        let saber = &fighter.saber;
        let lit_saber = saber.on
            && saber.thrown.is_none()
            && Kit::of(&sheet)
                .blade(fighter.hand)
                .is_some_and(|blade| blade.saber);
        if !lit_saber {
            continue;
        }
        let Some(&(_, origin, chest, alive, foe_radius)) = bodies
            .binary_search_by_key(&leap.target, |(id, ..)| *id)
            .ok()
            .map(|at| &bodies[at])
        else {
            continue;
        };
        let ps = &player.0;
        let mut direction = math::sub(origin, ps.origin);
        let rise = direction[2];
        direction[2] = 0.0;
        let apart = math::normalize(&mut direction);
        let reach = specials::LEAP_REACH + (foe_radius - motion::HALF_WIDTH).max(0.0);
        if !alive || apart > reach || rise.abs() > specials::LEAP_REACH {
            continue;
        }
        let mut weapon = held(&sheet, fighter);
        let bonus = specials::LEAP_BONUS[usize::from(leap.rank.clamp(1, 3)) - 1];
        weapon.attack_bonus = weapon.attack_bonus.saturating_add(bonus);
        weapon.damage_bonus = weapon.damage_bonus.saturating_add(bonus);
        hits.0.push(Hit {
            attacker: id.0,
            target: leap.target,
            source: Source::Weapon {
                weapon,
                cadence_ms: damage::WHOLE_CADENCE_MS,
                share: 1000,
                area: false,
                second: None,
                sure: false,
            },
            point: Some(math::mad(chest, -foe_radius, direction)),
            direction: Some(direction),
        });
    }
}
