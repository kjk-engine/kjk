//! Unarmed punches, stun baton swings, and creature strikes (`Stage::CombatStrikes`).

use bevy_ecs::prelude::*;
use collision::{Body, UNIT};
use sim_core::SimId;
use sim_world::combat::damage::{self, FriendlyFire, Second, Source};
use sim_world::combat::fighter::Fists;
use sim_world::combat::items;
use sim_world::combat::picks::Melee;
use sim_world::combat::sheet::Delivery;
use sim_world::input::buttons;
use sim_world::math::{self, Vec3};
use sim_world::motion::{self, AnimTable, MotionState};
use sim_world::object::Strike;
use sim_world::saber::{Change, Kit, Style, duel};
use sim_world::step::BODY;
use sim_world::{
    Avatar, BashableRegard, Clock, CombatLevel, ConversationHold, FactionReputation, Fighter,
    Fighting, Hit, Hits, Id, Object, PartyLeader, Player, PlayerSheet, Regard, RuleBookRes, Rules,
    SceneHeld, Sheet, Stage, StageSet, StepReason, chest_of, in_party, object_bodies, object_bulk,
    played, sheet_of,
};

use sim_world::combat::strikes::{
    BatonSwing, baton_swing_with_rules, beast_in_arc_with_rules, fists, in_cone, met_round, punch,
    punch_timing_of, strike_reach_with_rules,
};
use sim_world::humanoid_space_with_rules;

/// Registers the strikes stage system into `schedule`.
pub(crate) fn register(schedule: &mut Schedule) {
    schedule.add_systems(strikes.in_set(StageSet(Stage::CombatStrikes)));
}

/// Runs creature strikes, bare-handed punches, and stun baton swings for one tick.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn strikes(
    clock: Res<Clock>,
    level: Res<CombatLevel>,
    mut hits: ResMut<Hits>,
    (party_leader, reputation, regard_factions, scene, talk_hold, rules, rulebook): (
        Res<PartyLeader>,
        Res<FactionReputation>,
        Res<BashableRegard>,
        Res<SceneHeld>,
        Res<ConversationHold>,
        Res<Rules>,
        Res<RuleBookRes>,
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
    let book = &rulebook.0;
    let now = clock.time_ms;
    let msec = clock.msec as i32;
    let anims = level.anims.as_ref();
    let mut bodies: Vec<Standing> = actors
        .iter()
        .map(|(id, avatar, object, _, player, fighting)| {
            let ps = &player.0;
            let bulk = object_bulk(object);
            Standing {
                id: id.0,
                origin: ps.origin,
                round: met_round(id.0, ps, bulk),
                chest: chest_of(ps, bulk),
                alive: fighting.0.alive(),
                party: in_party(avatar, &fighting.0),
            }
        })
        .collect();
    bodies.sort_by_key(|body| body.id);
    let bashable = object_bodies(
        placed.iter(),
        Regard::of(level.repute.as_ref(), &reputation.0, &regard_factions.0),
    );
    let lent = party_leader.0;
    let mut rows: Vec<_> = actors.iter_mut().collect();
    rows.sort_by_key(|(id, ..)| id.0);
    for (id, avatar, object, sheet, mut player, mut fighting) in rows {
        if clock.reason == StepReason::Predict && avatar.is_none() {
            continue;
        }
        let facts = object.and_then(|object| object.facts.as_ref());
        let fighter = &mut fighting.0;
        let sheet = sheet_of(sheet, object);
        let in_hand = damage::held(&sheet, fighter);
        let grabbing = fighter.grapple.is_some() || motion::is_grapple(player.0.torso.anim);
        if !fighter.alive()
            || grabbing
            || !matches!(in_hand.delivery, Delivery::Unarmed | Delivery::Baton)
        {
            continue;
        }
        let personal_space = facts.map_or(0.0, |facts| facts.personal_space);
        let beast = facts.and_then(|facts| facts.strike);
        let swings = beast.is_none() && in_hand.delivery == Delivery::Baton;
        let baton =
            swings.then(|| baton_swing_with_rules(fighter.saber.chain.wrapping_add(1), book));
        let chains = beast.is_none() && in_hand.delivery == Delivery::Unarmed;
        let pressed = fighter.last_command.buttons & buttons::ATTACK != 0;
        let keys = fighter.fists;
        fighter.fists.held = pressed;
        let (strike, space) = match (beast, baton) {
            (Some(strike), _) => (strike, personal_space),
            (None, Some(swing)) => (
                Strike {
                    weapon: Some(damage::in_hand_with_rules(&sheet, fighter.hand, book)),
                    ..fists(swing.hit_ms, book)
                },
                humanoid_space_with_rules(personal_space, book),
            ),
            (None, None) => (
                Strike {
                    weapon: Some(damage::in_hand_with_rules(&sheet, fighter.hand, book)),
                    ..fists(punch_timing(fighter, anims, book).1, book)
                },
                humanoid_space_with_rules(personal_space, book),
            ),
        };
        let ps = &player.0;
        let reach = strike_reach_with_rules(&strike, space, book);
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
        let fist_style = sheet.picks.hands().fist_style();
        let beast_hit = beast.map(|strike| strike.hit_ms);
        let punching = chains.then(|| punch_timing(fighter, anims, book).0);
        let round = attack_ms(&sheet, beast_hit, baton, punching, book);
        if wait > 0 {
            if chains && pressed && !keys.held {
                fighter.fists.queued = true;
            }
            let swinging = baton.is_none_or(|swing| {
                fighter.swung_at > 0
                    && now.saturating_sub(fighter.swung_at) <= u64::from(swing.interval_ms)
            });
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
                Some(_) => target.filter(|body| beast_in_arc_with_rules(ps, body.round.0, book)),
                None => {
                    let party = in_party(avatar, fighter) || lent == Some(id.0);
                    // Two of the party spare each other unless their crews fight for a ship.
                    let spares = |body: &Standing| {
                        let boardings = &reputation.0.boardings;
                        let is_foe = || boardings.iter().any(|own| own.parts(id.0.0, body.id.0));
                        level.friendly_fire == FriendlyFire::Off && party && body.party && !is_foe()
                    };
                    let near: Vec<Standing> = match party {
                        true => (bodies.iter().copied())
                            .chain(bashable.iter().map(|body| nearest(body, ps.origin)))
                            .collect(),
                        false => bodies.clone(),
                    };
                    in_front(
                        ps,
                        &near,
                        id.0,
                        target.map(|body| body.id),
                        |body| within(body) && !spares(body),
                        book,
                    )
                }
            };
            if let Some(foe) = foe {
                let (kit, line) = feat_line_with_rules(&sheet, beast.is_some(), book);
                let mut weapon = kit.carry_with_rules(
                    line,
                    strike
                        .weapon
                        .unwrap_or(sim_world::combat::sheet::Weapon::UNARMED),
                    level.game,
                    book,
                );
                let stim = items::stim_damage(&fighter.pack);
                weapon.damage_bonus = weapon.damage_bonus.saturating_add(stim);
                let second = baton.and_then(|_| {
                    let off = sheet.weapons[1].filter(|w| {
                        matches!(
                            w.delivery,
                            Delivery::Baton | Delivery::Melee | Delivery::Saber(_)
                        )
                    })?;
                    let mut off_weapon = kit.carry_with_rules(
                        line,
                        damage::in_hand_with_rules(&sheet, 1, book),
                        level.game,
                        book,
                    );
                    let _ = off;
                    off_weapon.damage_bonus = off_weapon.damage_bonus.saturating_add(stim);
                    Some(Second {
                        weapon: off_weapon,
                        share: Style::Dual.second_attack_with_rules(book).unwrap_or(1000),
                    })
                });
                let mut direction = math::sub(foe.origin, ps.origin);
                direction[2] = 0.0;
                math::normalize(&mut direction);
                hits.0.push(Hit {
                    attacker: id.0,
                    target: foe.id,
                    source: Source::Weapon {
                        weapon,
                        cadence_ms: match (beast, baton) {
                            (Some(_), _) => cadence(round, true, book),
                            (None, Some(_)) => blow_cadence_ms(baton, book),
                            (None, None) => cadence(
                                punching.unwrap_or(book.combat.timing.round_ms as i32),
                                false,
                                book,
                            ),
                        },
                        share: 1000,
                        area: false,
                        second,
                        sure: false,
                    },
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
            None => {
                (played(id.0, avatar, lent) || target.is_some())
                    && force.gripped_by.is_none()
                    && !force.hand_out(now)
                    && saber.change == Change::None
                    && !saber.floored()
            }
        };
        if !starts {
            continue;
        }
        if chains {
            let fists = &book.duel.fists;
            let paused = now.saturating_sub(fighter.punched_at) > fists.chain_reset_ms;
            let count = match fighter.punched_at == 0 || paused {
                true => 0,
                false => fighter.fists.count,
            };
            let finishes = i32::from(count) >= fists.chain;
            fighter.fists.finisher = if finishes { finisher_pick(now) } else { 0 };
            fighter.fists.style = fist_style as u8;
            fighter.fists.count = if finishes { 0 } else { count + 1 };
        }
        let next_swing = swings.then(|| baton_swing_with_rules(fighter.saber.chain, book));
        let next_punch =
            chains.then(|| punch_timing_of(fighter.fists, fighter.saber.chain, anims, book).0);
        let next = attack_ms(&sheet, beast_hit, next_swing, next_punch, book);
        fighter.weapon_wait_ms = wait.max(-msec) + next;
        fighter.combat_until = now + book.combat.timing.combat_ms;
        if beast.is_none() {
            let (kit, line) = feat_line_with_rules(&sheet, false, book);
            let lowered = kit.line_defence_with_rules(line, level.game, book);
            if lowered > 0 {
                fighter.shooting.lower_defence(lowered, now);
            }
            let chain = fighter.saber.chain;
            fighter.saber.chain = (chain % 2) ^ 1;
            fighter.force.tricked = 0;
            if in_hand.delivery == Delivery::Unarmed {
                fighter.punched_at = now;
                if scene
                    .saber_rules_held(&talk_hold, id.0, rules.0)
                    .block_points()
                {
                    let cap = duel::cap_with_rules(kit.level, book);
                    let cost = book.duel.costs.punch[fist_style.min(2)];
                    duel::spend(fighter, cost, cap);
                }
            }
            match swings {
                true => fighter.swung_at = now,
                false => motion::react(&mut player.0, anims, punch(chain), true),
            }
        }
    }
}

/// Returns the melee feat line and weapon kit for a humanoid's fists or stun
/// baton, or `Melee::None` for a beast strike.
#[inline]
pub fn feat_line_with_rules(sheet: &Sheet, beast: bool, book: &rules::RuleBook) -> (Kit, Melee) {
    let line = match beast {
        true => Melee::None,
        false => sheet.picks.hands(),
    };
    (Kit::of_with_rules(sheet, book), line)
}

/// Returns the duration and hit moment in ms of `fighter`'s current punch.
#[inline]
fn punch_timing(fighter: &Fighter, anims: &AnimTable, book: &rules::RuleBook) -> (i32, u16) {
    punch_timing_of(
        fighter.fists,
        fighter.saber.chain.wrapping_add(1),
        anims,
        book,
    )
}

/// The duration in ms of one strike attack.
fn attack_ms(
    sheet: &Sheet,
    beast: Option<u16>,
    baton: Option<BatonSwing>,
    punch: Option<i32>,
    book: &rules::RuleBook,
) -> i32 {
    match (baton, punch) {
        (_, Some(length)) => length,
        (Some(swing), None) => round_ms(sheet, beast, i32::from(swing.interval_ms), book),
        (None, None) => round_ms(sheet, beast, book.combat.timing.round_ms as i32, book),
    }
}

/// The duration in ms of one non-chained strike attack, shortened by Flurry.
fn round_ms(sheet: &Sheet, beast: Option<u16>, base: i32, book: &rules::RuleBook) -> i32 {
    if let Some(hit_ms) = beast {
        return book.creatures.beasts.every_ms.max(i32::from(hit_ms));
    }
    if sheet.picks.hands() != Melee::Flurry {
        return base;
    }
    let (kit, line) = feat_line_with_rules(sheet, false, book);
    base * 1000 / i32::from(kit.line_speed_with_rules(line, book))
}

/// Picks a finisher index from `1..=Fists::FINISHERS` deterministically from `now`.
fn finisher_pick(now: u64) -> u8 {
    let mixed = now.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32;
    (mixed % u64::from(Fists::FINISHERS)) as u8 + 1
}

/// The cadence duration in ms used to pace one blow's damage.
fn cadence(round: i32, beast: bool, book: &rules::RuleBook) -> u32 {
    if !beast {
        return round.max(1) as u32;
    }
    let counted =
        i64::from(round) * i64::from(book.creatures.beasts.per_round) / book.combat.damage.pace;
    counted.max(1) as u32
}

/// Returns the cadence in ms for a humanoid blow: a baton swing interval or a
/// full combat round.
#[inline]
pub fn blow_cadence_ms(swing: Option<BatonSwing>, book: &rules::RuleBook) -> u32 {
    swing.map_or(book.combat.timing.round_ms as u32, |swing| {
        u32::from(swing.interval_ms)
    })
}

/// Character or bashable target position snapshot for strike targeting.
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

/// Checks that a puncher standing inside a bashable doorway touches it from any
/// facing direction (`nearest`, `in_front`).
#[cfg(feature = "probes")]
pub fn doorway_punch_probe() -> (&'static str, Result<String, String>) {
    let origin = [1422.7007, 7747.086, 295.0653];
    let door = Body {
        entity: 7 | BODY,
        min: [35.2, 196.2, 6.9],
        max: [36.5, 197.4, 9.9],
        contents: collision::Contents::default(),
    };
    let faced: Vec<bool> = [0.0f32, 90.0, 175.3, 270.0]
        .into_iter()
        .map(|yaw| {
            let ps = MotionState::standing(origin, yaw);
            let body = nearest(&door, ps.origin);
            in_front(&ps, &[body], SimId(1), None, |_| true, &rules::DEFAULTS)
                .is_some_and(|met| met.id == SimId(7))
        })
        .collect();
    let detail = format!("met facing 0, 90, 175.3, 270 degrees: {faced:?}");
    let result = if faced.iter().all(|met| *met) {
        Ok(detail)
    } else {
        Err(detail)
    };
    ("punch_lands_from_a_doorway", result)
}

/// Checks that stun baton blows pace by their swing interval while unarmed blows
/// pace by a full combat round (`blow_cadence_ms`).
#[cfg(feature = "probes")]
pub fn baton_cadence_probe() -> (&'static str, Result<String, String>) {
    let cadences: Vec<(u32, u16)> = (0..2)
        .map(|chain| {
            let swing = sim_world::combat::strikes::baton_swing(chain);
            (
                blow_cadence_ms(Some(swing), &rules::DEFAULTS),
                swing.interval_ms,
            )
        })
        .collect();
    let ok = cadences
        .iter()
        .all(|(cadence, interval)| *cadence == u32::from(*interval))
        && blow_cadence_ms(None, &rules::DEFAULTS) == sim_world::combat::ROUND_MS as u32;
    let detail = format!("baton cadences and intervals {cadences:?}");
    let result = if ok { Ok(detail) } else { Err(detail) };
    ("baton_hit_paced_by_interval", result)
}
