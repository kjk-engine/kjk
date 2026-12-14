//! Projectile flight and blaster bolt collisions (`Stage::CombatBolts`).

use bevy_ecs::prelude::*;
use collision::{Bodies, CollisionWorld as _, Extents, UNIT};
use sim_core::SimId;
use sim_world::bolts::{blast, caught_by_blast, lob};
use sim_world::combat::blows;
use sim_world::combat::damage::Source;
use sim_world::combat::{grenades, missiles, passive};
use sim_world::math::{self, scale};
use sim_world::saber::defence::{
    BoltFate, bolt_block_with_rules, could_turn_with_rules, creature_fate_with_rules,
    overwhelmed_with_rules,
};
use sim_world::saber::grace;
use sim_world::{
    Avatar, BODY, BashableRegard, Battering, Blades, Bolt, Casts, Clock, CombatLevel,
    ConversationHold, FactionReputation, Fighting, Hit, Hits, Id, Missile, Object, ObjectKind,
    PartyLeader, Placed, Player, PlayerSheet, Reached, Regard, RuleBookRes, Rules, SABER, SHOT,
    SceneHeld, SceneStrikes, SeatInputs, Sheet, ShootableMines, ShotTraps, Sides, SpellCast, Stage,
    StageSet, StepReason, Streams, Targets, in_party, object_bodies, object_bulk, object_middle,
    played, sheet_of, shootable_mine_bodies_with_rules, shot_targets,
};

pub(crate) fn register(schedule: &mut Schedule) {
    schedule.add_systems(fly.in_set(StageSet(Stage::CombatBolts)));
}

/// Bolts in id order: each traced from where it was a step ago to where it
/// is, against the level, the living bodies its shooter's shots meet
/// (`Targets`) except the shooter's own, and the tick's saber boxes
/// (`Blades`). A body it meets is hit, a wall stops it, and it disappears
/// when its life is out. On the authority a lightsaber or Force deflection
/// may turn it first (`defence::bolt_block_with_rules`). A bolt a remote
/// player could block is kept for its grace (`missiles::Held`).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn fly(
    clock: Res<Clock>,
    level: Res<CombatLevel>,
    inputs: Res<SeatInputs>,
    (blades, rules, scene, talk_hold, rulebook): (
        Res<Blades>,
        Res<Rules>,
        Res<SceneHeld>,
        Res<ConversationHold>,
        Res<RuleBookRes>,
    ),
    (party_leader, reputation, regard_factions, shootable_mines): (
        Res<PartyLeader>,
        Res<FactionReputation>,
        Res<BashableRegard>,
        Res<ShootableMines>,
    ),
    mut streams: ResMut<Streams>,
    (mut hits, mut battering, mut shot, mut scene_strikes, mut casts): (
        ResMut<Hits>,
        ResMut<Battering>,
        ResMut<ShotTraps>,
        ResMut<SceneStrikes>,
        ResMut<Casts>,
    ),
    objects: Query<&Object>,
    placed: Query<(&Id, &Object)>,
    mines: Query<(&Id, &Object, &Placed)>,
    mut actors: Query<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &Player,
        &mut Fighting,
    )>,
    mut bolts: Query<(Entity, &Id, &mut Bolt)>,
    mut commands: Commands,
) {
    let rulebook = &rulebook.0;
    let now = clock.time_ms;
    let authority = clock.reason != StepReason::Predict;
    let states = level.door_states(objects.iter());
    let shots = Sides::of_actors(
        level.repute.as_ref(),
        &reputation.0,
        actors
            .iter()
            .map(|(id, avatar, object, sheet, _, fighting)| {
                (id.0, avatar, object, sheet, fighting)
            }),
    );
    let targets = Targets::of(
        level.friendly_fire,
        actors
            .iter()
            .map(|(id, avatar, object, _, player, fighting)| {
                (
                    id.0,
                    &player.0,
                    object_bulk(object),
                    fighting.0.alive(),
                    in_party(avatar, &fighting.0),
                )
            }),
    );
    let mut actors: Vec<_> = actors.iter_mut().collect();
    actors.sort_by_key(|(id, ..)| id.0);
    let origins: Vec<(SimId, [f32; 3])> = actors
        .iter()
        .map(|(id, .., player, _)| (id.0, player.0.origin))
        .collect();
    let find = |id: SimId| origins.binary_search_by_key(&id, |(own, _)| *own).ok();
    let lent = party_leader.0;
    let played: Vec<bool> = actors
        .iter()
        .map(|(id, avatar, ..)| played(id.0, *avatar, lent))
        .collect();
    let chests: Vec<Reached> = actors
        .iter()
        .filter(|(.., fighting)| fighting.0.alive())
        .map(|(id, _, object, _, player, _)| Reached::body(id.0, &player.0, object_bulk(*object)))
        .collect();
    let regard = Regard::of(level.repute.as_ref(), &reputation.0, &regard_factions.0);
    let bashable = object_bodies(
        placed
            .iter()
            .filter(|(_, object)| object.kind == ObjectKind::Placeable),
        regard,
    );
    let mines = shootable_mine_bodies_with_rules(&level, &shootable_mines, mines.iter(), rulebook);
    let mut bolts: Vec<_> = bolts.iter_mut().collect();
    bolts.sort_by_key(|(_, id, _)| id.0);
    for (entity, _, mut bolt) in bolts {
        let bolt = &mut bolt.0;
        if bolt.lob.is_some() {
            let burst = lob(
                &level,
                states.as_deref(),
                bolt,
                &shots.met(bolt.owner, targets.met_by(bolt.owner)),
                now,
                clock.msec,
                rulebook,
            );
            if let Some((at, struck)) = burst {
                let row = bolt.lob.map(|lob| lob.row);
                let scripted = row.filter(|row| level.has_impact_spell(*row));
                let bashed: Vec<Reached> = object_bodies(placed.iter(), regard)
                    .iter()
                    .map(|body| Reached::point(SimId(body.entity & !BODY), object_middle(body)))
                    .collect();
                let states = states.as_deref();
                match scripted {
                    Some(row) if authority => {
                        casts.0.push(SpellCast {
                            caster: bolt.owner,
                            row,
                            target: struck.filter(|_| grenades::homing(row)),
                            at: scale(at, UNIT),
                            caught: caught_by_blast(&level, states, &chests, at, rulebook)
                                .into_iter()
                                .map(|(id, _)| id)
                                .collect(),
                            from_item: true,
                        });
                        blast(&level, states, &bashed, bolt, at, &mut hits.0, rulebook);
                    }
                    Some(_) => {}
                    None => {
                        let caught: Vec<Reached> = chests.iter().chain(&bashed).copied().collect();
                        blast(&level, states, &caught, bolt, at, &mut hits.0, rulebook);
                    }
                }
                commands.entity(entity).despawn();
            }
            continue;
        }
        if let Some(hold) = bolt.held {
            let Some(at_target) = find(hold.target).filter(|_| authority) else {
                if authority {
                    commands.entity(entity).despawn();
                }
                continue;
            };
            let shooter = find(bolt.owner).map(|by| origins[by].1);
            let penalty = find(bolt.owner).map_or(0, |by| {
                precise(sheet_of(actors[by].3, actors[by].2), bolt, rulebook)
            });
            let (_, avatar, object, sheet, player, fighting) = &mut actors[at_target];
            let sheet = sheet_of(*sheet, *object);
            let at = bolt.base;
            let saw = avatar.is_some_and(|avatar| {
                inputs.get(avatar.0).is_some()
                    && grace::saw_before(
                        clock.tick,
                        inputs.view_lag(avatar.0),
                        clock.msec,
                        hold.tick,
                    )
            });
            let rules = scene.saber_rules_held(&talk_hold, hold.target, rules.0);
            let fate = saw
                .then(|| {
                    bolt_block_with_rules(
                        (rules, played[at_target]),
                        &mut fighting.0,
                        &player.0,
                        &sheet,
                        bolt,
                        at,
                        false,
                        (shooter, penalty),
                        (now, clock.tick),
                        &mut streams.authority,
                        rulebook,
                    )
                })
                .flatten();
            if let Some(fate) = fate {
                bolt.held = None;
                if turn(bolt, fate, at, hold.target, now, rulebook) {
                    commands.entity(entity).despawn();
                }
            } else if clock.tick >= hold.until() {
                hits.0.push(bolt_hit(bolt, hold.target, at));
                commands.entity(entity).despawn();
            }
            continue;
        }
        if now >= bolt.until_ms {
            commands.entity(entity).despawn();
            continue;
        }
        let from = bolt.at(now - u64::from(clock.msec));
        let to = bolt.at(now);
        let half = bolt.half_size * UNIT;
        let extents = Extents {
            mins: [-half; 3],
            maxs: [half; 3],
        };
        let creatures = shots.met(bolt.owner, targets.met_by(bolt.owner));
        let player = find(bolt.owner).is_some_and(|at| played[at]);
        let bodies = shot_targets(
            &creatures,
            Some(&blades),
            (&targets, &shots),
            bolt.owner,
            (player, bolt.scripted),
            &bashable,
            &mines,
        );
        let trace = |to: [f32; 3]| {
            level.with(states.as_deref(), |world| {
                Bodies::new(world, &bodies)
                    .skipping(bolt.owner.0 | BODY)
                    .trace(scale(from, UNIT), scale(to, UNIT), &extents, SHOT)
            })
        };
        let mut met = trace(to);
        if !met.hit() {
            continue;
        }
        if met.start_solid && met.entity.is_none() {
            met = trace(from);
        }
        let at = scale(met.end, 1.0 / UNIT);
        if bolt.scripted {
            let body = met.entity.filter(|entity| entity & (BODY | SABER) == BODY);
            if let Some(entity_hit) = body.filter(|_| authority)
                && let Some((hit, row)) =
                    scripted_hit(&mut scene_strikes, bolt, SimId(entity_hit & !BODY), at)
            {
                if let Some(at_target) = find(hit.target) {
                    blows::struck(&mut actors[at_target].5.0, row, now);
                }
                hits.0.push(hit);
            }
            commands.entity(entity).despawn();
            continue;
        }
        if let Some(mine) = met
            .entity
            .filter(|entity| mines.iter().any(|body| body.entity == *entity))
        {
            if authority {
                shot.0.push(SimId(mine & !BODY));
            }
            commands.entity(entity).despawn();
            continue;
        }
        if let Some(entity_hit) = met.entity.filter(|entity| entity & BODY != 0) {
            let on_blade = entity_hit & SABER != 0;
            let target = SimId(entity_hit & !(BODY | SABER));
            let mut lands_through_blade = false;
            if authority && let Some(at_target) = find(target) {
                let shooter = find(bolt.owner).map(|by| origins[by].1);
                let penalty = find(bolt.owner).map_or(0, |by| {
                    precise(sheet_of(actors[by].3, actors[by].2), bolt, rulebook)
                });
                let (_, avatar, object, sheet, player, fighting) = &mut actors[at_target];
                let sheet = sheet_of(*sheet, *object);
                let rules = scene.saber_rules_held(&talk_hold, target, rules.0);
                let npc = !played[at_target];
                let rng = &mut streams.authority;
                let overwhelmed = npc
                    && overwhelmed_with_rules(
                        &fighting.0,
                        &sheet,
                        (clock.tick, clock.msec),
                        rng,
                        rulebook,
                    );
                lands_through_blade =
                    rules.bolt_blocks() || overwhelmed || !fighting.0.can_defend(now);
                let fate = (!overwhelmed)
                    .then(|| {
                        bolt_block_with_rules(
                            (rules, played[at_target]),
                            &mut fighting.0,
                            &player.0,
                            &sheet,
                            bolt,
                            at,
                            on_blade,
                            (shooter, penalty),
                            (now, clock.tick),
                            rng,
                            rulebook,
                        )
                    })
                    .flatten()
                    .map(|fate| {
                        if npc {
                            creature_fate_with_rules(fate, &sheet, rng, rulebook)
                        } else {
                            fate
                        }
                    });
                if let Some(fate) = fate {
                    if turn(bolt, fate, at, target, now, rulebook) {
                        commands.entity(entity).despawn();
                    }
                    continue;
                }
                let wait = avatar.map_or(0, |avatar| {
                    grace::wait(inputs.view_lag(avatar.0), clock.msec)
                });
                if !on_blade
                    && wait > 0
                    && could_turn_with_rules(rules, &fighting.0, &sheet, bolt, now, rulebook)
                {
                    bolt.base = at;
                    bolt.from_ms = now;
                    bolt.held = Some(missiles::Held {
                        target,
                        tick: clock.tick,
                        wait,
                    });
                    continue;
                }
            }
            if !on_blade || lands_through_blade {
                hits.0.push(bolt_hit(bolt, target, at));
            }
        } else {
            battering.shot(met.entity, bolt.owner, bolt_source(bolt));
        }
        commands.entity(entity).despawn();
    }
}

/// Deflection penalty applied by the shooter's Precise Shot feat.
#[inline]
fn precise(sheet: Sheet, bolt: &Missile, book: &rules::RuleBook) -> i8 {
    passive::deflect_penalty_with_rules(&sheet.feats, &bolt.weapon, book)
}

/// Updates `bolt` after `blocker` deflects it at `at` at time `now`. Returns
/// true when the bolt is absorbed and must be despawned.
pub fn turn(
    bolt: &mut Missile,
    fate: BoltFate,
    at: [f32; 3],
    blocker: SimId,
    now: u64,
    book: &rules::RuleBook,
) -> bool {
    match fate {
        BoltFate::Absorbed => true,
        BoltFate::Turned(direction) => {
            let speed = math::length(bolt.velocity);
            bolt.base = at;
            bolt.from_ms = now;
            bolt.velocity = scale(direction, speed).map(f32::round_ties_even);
            bolt.owner = blocker;
            bolt.until_ms = now + book.weapons.flight.life_ms;
            false
        }
    }
}

/// Builds a [`Hit`] for `bolt` striking `target` at `at`.
pub fn bolt_hit(bolt: &Missile, target: SimId, at: [f32; 3]) -> Hit {
    let mut direction = bolt.velocity;
    math::normalize(&mut direction);
    Hit {
        attacker: bolt.owner,
        target,
        source: bolt_source(bolt),
        point: Some(at),
        direction: Some(direction),
    }
}

/// Resolves a scripted shot striking `target` at `at` against waiting
/// `CutsceneAttack` strikes.
pub fn scripted_hit(
    strikes: &mut SceneStrikes,
    bolt: &Missile,
    target: SimId,
    at: [f32; 3],
) -> Option<(Hit, u16)> {
    let strike = strikes.take_landed(bolt.owner, target)?;
    let mut direction = bolt.velocity;
    math::normalize(&mut direction);
    let hit = Hit {
        attacker: bolt.owner,
        target,
        source: Source::Script {
            damage: strike.amount,
            damage_type: None,
            cast: false,
            shot: Some(bolt.weapon.delivery),
            staged: true,
        },
        point: Some(at),
        direction: Some(direction),
    };
    Some((hit, strike.answer))
}

/// Builds the weapon [`Source`] for `bolt`.
pub fn bolt_source(bolt: &Missile) -> Source {
    Source::Weapon {
        weapon: bolt.weapon,
        cadence_ms: bolt.cadence_ms,
        share: bolt.share,
        area: false,
        second: None,
        sure: false,
    }
}
