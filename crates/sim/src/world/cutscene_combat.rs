//! Cutscene combat and Classic grenade flight fallback used when no
//! `StagePlugin` supplies real-time combat (`combat-action` feature off).
//!
//! Melee cutscene fights and `CutsceneAttack` melee blows already execute
//! through `minds::think` and `script::run_due_with_rules`. This module adds
//! the two remaining pieces that a Classic-only build needs:
//! - [`fire`] spawns scripted `CutsceneAttack` blaster bolts and cutscene
//!   thrown grenades during `Stage::CombatFire` (while `scene::Held::world`
//!   enables `modes::combat_action_live`).
//! - [`fly`] advances lobbed grenades (`Bolt` with `lob.is_some()`) and
//!   scripted cutscene blaster bolts (`bolt.scripted`) during
//!   `Stage::CombatBolts`, resolving `sim_world::bolts::lob` blasts and
//!   `SceneStrikes::take_landed` hits with the same formulas as
//!   `combat_action`.

use bevy_ecs::prelude::{Commands, Entity, Query, Res, ResMut};
use collision::{Bodies, CollisionWorld as _, Extents, UNIT};
use sim_core::SimId;
use sim_world::bolts::{blast, caught_by_blast, lob};
use sim_world::combat::blows;
use sim_world::combat::damage::{Source, in_hand_with_rules};
use sim_world::combat::{Delivery, gear, grenades, items, weapons};
use sim_world::input::buttons;
use sim_world::math::{self, scale};
use sim_world::motion::{self, Anim, SOLE_Z};
use sim_world::{
    Avatar, BODY, BashableRegard, Bolt, Casts, Clock, CombatLevel, FactionReputation, Fighting,
    Hit, Hits, Id, Missile, NextId, Object, ObjectKind, PartyLeader, Player, PlayerSheet, Reached,
    Regard, RuleBookRes, SABER, SHOT, SceneHeld, SceneStrikes, Sides, SpellCast, Spent, StepReason,
    Targets, TorsoSent, hand_muzzle, in_party, muzzle, object_bodies, object_bulk, object_middle,
    played, sheet_of, shot_targets,
};

/// Spawns scripted `CutsceneAttack` blaster bolts and cutscene thrown grenades
/// when real-time combat is not registered (`Stage::CombatFire`).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn fire(
    clock: Res<Clock>,
    level: Res<CombatLevel>,
    (sent, scene, rulebook): (Res<TorsoSent>, Res<SceneHeld>, Res<RuleBookRes>),
    scene_strikes: Res<SceneStrikes>,
    (mut next_id, mut spent): (ResMut<NextId>, ResMut<Spent>),
    mut actors: Query<(
        &Id,
        Option<&Object>,
        Option<&PlayerSheet>,
        &mut Player,
        &mut Fighting,
    )>,
    mut commands: Commands,
) {
    let rulebook = &rulebook.0;
    let authority = clock.reason != StepReason::Predict;
    let mut actors: Vec<_> = actors.iter_mut().collect();
    actors.sort_by_key(|(id, ..)| id.0);
    for (id, object, sheet, mut player, mut fighting) in actors {
        let fighter = &mut fighting.0;
        if !fighter.alive() {
            continue;
        }
        let sheet = sheet_of(sheet, object);
        let throwing = fighter.last_command.buttons & buttons::GRENADE != 0;
        if scene.world
            && (throwing || fighter.pack.charging_from.is_some() || fighter.pack.queued.is_some())
        {
            let launcher = sheet.gear.has(gear::traits::WRIST_LAUNCHER);
            let usable = grenades::usable(&sheet.items, launcher);
            if let Some((carried, strength)) = grenades::pull_with_rules(
                &mut fighter.pack,
                (&usable, sheet.picks.item(items::Shelf::Grenade)),
                fighter.weapon_wait_ms,
                throwing,
                clock.time_ms,
                rulebook,
            ) {
                if authority {
                    spent.0.push((id.0, carried.row));
                }
                let throw_rules = &rulebook.grenades.throw;
                let fuse_ms_rule = rulebook.grenades.flight.fuse_ms;
                fighter.weapon_wait_ms = fighter.weapon_wait_ms.max(0) + throw_rules.refire_ms;
                fighter.combat_until = clock.time_ms + rulebook.combat.timing.combat_ms;
                fighter.covert.attacked(clock.time_ms);
                fighter.force.tricked = 0;
                motion::react(&mut player.0, &level.anims, Anim::BOTH_ATTACK3, true);
                let ps = &player.0;
                let (forward, ..) = math::angle_vectors(ps.view);
                let base = muzzle(ps, throw_rules.muzzle);
                fighter.pack.last.0 = carried.row;
                let mut velocity = scale(forward, throw_rules.speed * strength);
                velocity[2] += throw_rules.lift;
                let drop = base[2] - (ps.origin[2] + SOLE_Z) - throw_rules.half_size;
                let flight = grenades::lob_seconds_with_rules(velocity[2], drop, rulebook);
                let fuse_ms = ((flight * 1000.0) as u64).min(fuse_ms_rule);
                commands.spawn((
                    Id(SimId(next_id.0)),
                    Bolt(Missile {
                        owner: id.0,
                        weapon: sheet.main_weapon(),
                        cadence_ms: 0,
                        share: 1000,
                        base,
                        from_ms: clock.time_ms,
                        velocity: velocity.map(f32::round_ties_even),
                        half_size: throw_rules.half_size,
                        blockable: false,
                        until_ms: clock.time_ms + fuse_ms,
                        lob: Some(grenades::Lob {
                            row: carried.row,
                            resting: false,
                        }),
                        held: None,
                        scripted: true,
                        power: false,
                    }),
                ));
                next_id.0 += 1;
                continue;
            }
        }
        if !scene_strikes.is_scripted_shooter(id.0)
            || fighter.last_command.buttons & buttons::ATTACK == 0
            || fighter.weapon_away(clock.time_ms)
        {
            continue;
        }
        let pair = sheet.pistol_pair();
        let hand = if pair {
            fighter.last_command.weapon.min(1)
        } else {
            fighter.hand
        };
        let weapon = in_hand_with_rules(&sheet, hand, rulebook);
        let Delivery::Blaster(blaster) = weapon.delivery else {
            continue;
        };
        let spec = weapons::primary_with_rules(blaster, rulebook);
        fighter.combat_until = clock.time_ms + rulebook.combat.timing.combat_ms;
        fighter.covert.attacked(clock.time_ms);
        fighter.force.tricked = 0;
        let anim = motion::gun_shot(weapon.one_handed());
        let shown = sent.0.get(&id.0).copied().unwrap_or(player.0.torso.anim);
        motion::begin_torso(&mut player.0, &level.anims, anim, shown);
        let Some(speed) = spec.speed else {
            // Instant disruptor scripted blow timing is handled in the script stage.
            continue;
        };
        let hand_of = if pair { hand } else { 0 };
        let origin = hand_muzzle(&player.0, spec.muzzle, hand_of);
        let (direction, ..) = math::angle_vectors(player.0.view);
        let velocity = scale(direction, speed).map(f32::round_ties_even);
        let share = (1000 / u16::from(spec.shards.max(1))).max(1);
        commands.spawn((
            Id(SimId(next_id.0)),
            Bolt(Missile {
                owner: id.0,
                weapon,
                cadence_ms: clock.msec,
                share,
                base: origin,
                from_ms: clock.time_ms,
                velocity,
                half_size: spec.half_size,
                blockable: spec.blockable,
                until_ms: clock.time_ms + rulebook.weapons.flight.life_ms,
                lob: None,
                held: None,
                scripted: true,
                power: false,
            }),
        ));
        next_id.0 += 1;
    }
}

/// Advances lobbed grenades (`bolt.lob.is_some()`) and scripted cutscene
/// blaster bolts (`bolt.scripted`) when real-time combat is not registered
/// (`Stage::CombatBolts`).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn fly(
    clock: Res<Clock>,
    level: Res<CombatLevel>,
    rulebook: Res<RuleBookRes>,
    (party_leader, reputation, regard_factions): (
        Res<PartyLeader>,
        Res<FactionReputation>,
        Res<BashableRegard>,
    ),
    (mut hits, mut scene_strikes, mut casts): (ResMut<Hits>, ResMut<SceneStrikes>, ResMut<Casts>),
    objects: Query<&Object>,
    placed: Query<(&Id, &Object)>,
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
    if bolts.is_empty() {
        return;
    }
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
    let ids: Vec<SimId> = actors.iter().map(|(id, ..)| id.0).collect();
    let find = |id: SimId| ids.binary_search(&id).ok();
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
        if now >= bolt.until_ms {
            commands.entity(entity).despawn();
            continue;
        }
        if !bolt.scripted {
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
            None,
            (&targets, &shots),
            bolt.owner,
            (player, true),
            &bashable,
            &[],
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
        let body = met.entity.filter(|entity| entity & (BODY | SABER) == BODY);
        if let Some(entity_hit) = body.filter(|_| authority) {
            let target = SimId(entity_hit & !BODY);
            if let Some(strike) = scene_strikes.take_landed(bolt.owner, target) {
                let mut direction = bolt.velocity;
                math::normalize(&mut direction);
                if let Some(at_target) = find(target) {
                    blows::struck(&mut actors[at_target].5.0, strike.answer, now);
                }
                hits.0.push(Hit {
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
                });
            }
        }
        commands.entity(entity).despawn();
    }
}
