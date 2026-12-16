//! Cutscene combat and Classic grenade flight fallback used when no
//! `StagePlugin` supplies real-time combat (`combat-action` feature off).
//!
//! Melee cutscene fights and `CutsceneAttack` melee blows already execute
//! through `minds::think` and `script::run_due_with_rules`. This module adds
//! the two remaining pieces that a Classic-only build needs:
//! - [`fire`] handles grenade throws, wrist-launcher shots, scripted
//!   `CutsceneAttack` blaster shots, and non-passive blaster fire during held
//!   conversations in `Stage::CombatFire`, sharing `sim_world::bolts` helpers
//!   with `combat_action`.
//! - [`fly`] advances lobbed grenades (`Bolt` with `lob.is_some()`), scripted
//!   cutscene blaster bolts (`bolt.scripted`), and held-cutscene blaster bolts
//!   in `Stage::CombatBolts`, calling the same shared `sim_world::bolts`
//!   helpers as `combat_action`.

use bevy_ecs::prelude::{Commands, Entity, Query, Res, ResMut};
use collision::{Bodies, CollisionWorld as _, Extents, UNIT};
use sim_core::SimId;
use sim_core::rng::SimRng;
use sim_world::bolts::{
    GrenadeThrow, bolt_hit, bolt_source, disabled_shooter, priming_grenade, scripted_hit, step_lob,
    throw_grenade,
};
use sim_world::combat::blows;
use sim_world::combat::damage::{Source, fighter_in_hand_with_rules as in_hand_with_rules};
use sim_world::combat::{Delivery, effects, gear, grenades, items, weapons};
use sim_world::input::{buttons, holds};
use sim_world::math::{self, scale};
use sim_world::motion;
use sim_world::muzzle::{eye, hand_muzzle};
use sim_world::{
    Avatar, BODY, BashableRegard, Battering, Bolt, Casts, Clock, CombatLevel, FactionReputation,
    Fighting, Hit, Hits, Id, Missile, NextId, Object, ObjectKind, PartyLeader, Player, PlayerSheet,
    Reached, Regard, RuleBookRes, SABER, SHOT, SceneHeld, SceneStrikes, Sides, Spent, StepReason,
    Targets, TorsoSent, in_party, object_bodies, object_bulk, played, sheet_of, shot_targets,
};

/// Spawns cutscene grenades, wrist-launcher shots, scripted `CutsceneAttack`
/// blaster bolts, and held-cutscene blaster shots when real-time combat is not
/// registered (`Stage::CombatFire`).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn fire(
    clock: Res<Clock>,
    level: Res<CombatLevel>,
    (sent, scene, party_leader, rulebook): (
        Res<TorsoSent>,
        Res<SceneHeld>,
        Res<PartyLeader>,
        Res<RuleBookRes>,
    ),
    (reputation, regard_factions, scene_strikes): (
        Res<FactionReputation>,
        Res<BashableRegard>,
        Res<SceneStrikes>,
    ),
    (mut next_id, mut spent, mut hits, mut battering): (
        ResMut<NextId>,
        ResMut<Spent>,
        ResMut<Hits>,
        ResMut<Battering>,
    ),
    objects: Query<&Object>,
    placed: Query<(&Id, &Object)>,
    mut actors: Query<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &mut Player,
        &mut Fighting,
    )>,
    mut commands: Commands,
) {
    let rulebook = &rulebook.0;
    let authority = clock.reason != StepReason::Predict;
    let lent = party_leader.0;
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
    let mut bashable = None;
    let mut actors: Vec<_> = actors.iter_mut().collect();
    actors.sort_by_key(|(id, avatar, ..)| (avatar.is_none(), avatar.map(|a| a.0), id.0));
    for (id, avatar, object, sheet, mut player, mut fighting) in actors {
        if clock.reason == StepReason::Predict && !played(id.0, avatar, lent) {
            continue;
        }
        let fighter = &mut fighting.0;
        if disabled_shooter(fighter, clock.time_ms) {
            continue;
        }
        let base = sheet_of(sheet, object);
        let sheet = effects::sheet_now_with_rules(base, fighter, clock.time_ms, rulebook);
        let throwing = fighter.alive() && fighter.last_command.buttons & buttons::GRENADE != 0;
        let scene_throw = scene.world && fighter.pack.queued.is_some();
        let launcher = sheet.gear.has(gear::traits::WRIST_LAUNCHER);
        let usable = grenades::usable(&sheet.items, launcher);
        let readied = fighter.pack.readied == items::Readied::On;
        if readied
            && fighter.pack.charging_from.is_none()
            && fighter
                .pack
                .next(&usable, |u| u == items::Use::Grenade)
                .is_none()
        {
            items::stow_grenade(fighter, items::Readied::Off, false);
        }
        let firing_launcher =
            launcher && fighter.alive() && fighter.last_command.holds & holds::LAUNCHER != 0;
        // A thrower in a held scene that carries none of the grenade its
        // talent chose throws that grenade all the same. Such a throw spends
        // nothing (`grenades::pull_unheld`).
        let unheld = grenades::unheld_with_rules(&fighter.pack, &usable, scene_throw, rulebook);
        let pulled = match unheld {
            Some(row) => grenades::pull_unheld(
                &mut fighter.pack,
                row,
                fighter.weapon_wait_ms,
                throwing,
                clock.time_ms,
                rulebook,
            ),
            None => grenades::pull_with_rules(
                &mut fighter.pack,
                (&usable, sheet.picks.item(items::Shelf::Grenade)),
                fighter.weapon_wait_ms,
                throwing,
                clock.time_ms,
                rulebook,
            ),
        };
        let shot = pulled
            .map(|(carried, strength)| (carried, strength, scene_throw))
            .or_else(|| {
                if !firing_launcher || fighter.weapon_wait_ms > 0 {
                    return None;
                }
                let (at, carried) =
                    fighter
                        .pack
                        .keyed(&sheet, items::Shelf::Launcher, clock.time_ms)?;
                fighter.pack.spend(at, carried.row, clock.time_ms);
                Some((carried, 1.0, false))
            });
        if let Some((carried, strength, scene_throw)) = shot {
            let missile = throw_grenade(
                &level,
                states.as_deref(),
                &shots,
                &targets,
                id.0,
                &sheet,
                &mut player.0,
                fighter,
                GrenadeThrow {
                    carried,
                    strength,
                    launcher,
                    scene_throw,
                    readied,
                    now: clock.time_ms,
                    // A grenade that the thrower did not carry is not spent.
                    authority: authority && unheld.is_none(),
                },
                &mut spent.0,
                rulebook,
            );
            commands.spawn((Id(SimId(next_id.0)), Bolt(missile)));
            next_id.0 += 1;
            continue;
        }
        if priming_grenade(
            fighter,
            &sheet,
            &usable,
            throwing,
            firing_launcher,
            clock.time_ms,
        ) {
            fighter.shooting.lower();
            continue;
        }
        let scripted = scene_strikes.is_scripted_shooter(id.0);
        if (!scripted && !scene.world)
            || !fighter.alive()
            || fighter.last_command.buttons & buttons::ATTACK == 0
            || fighter.weapon_away(clock.time_ms)
        {
            continue;
        }
        if !scripted && fighter.weapon_wait_ms > 0 {
            continue;
        }
        let pair = sheet.pistol_pair();
        let hand = if pair {
            if scripted {
                fighter.last_command.weapon.min(1)
            } else {
                let next = u8::from(fighter.shooting.next_off);
                fighter.shooting.next_off = !fighter.shooting.next_off;
                next
            }
        } else {
            fighter.hand
        };
        let weapon = in_hand_with_rules(&sheet, fighter, hand, rulebook);
        let Delivery::Blaster(blaster) = weapon.delivery else {
            continue;
        };
        let spec = weapons::primary_with_rules(blaster, rulebook);
        let refire_ms = (spec.refire_ms as f32
            * fighter.force.refire_with_rules(clock.time_ms, rulebook))
            as u32;
        let cadence_ms = if scripted {
            clock.msec
        } else {
            weapons::pace_ms_with_rules(blaster, rulebook).max(refire_ms)
        };
        if !scripted {
            fighter.weapon_wait_ms = cadence_ms as i32;
        }
        fighter.combat_until = clock.time_ms + rulebook.combat.timing.combat_ms;
        fighter.covert.attacked(clock.time_ms);
        fighter.force.tricked = 0;
        let anim = motion::gun_shot(weapon.one_handed());
        let shown = sent.0.get(&id.0).copied().unwrap_or(player.0.torso.anim);
        motion::begin_torso(&mut player.0, &level.anims, anim, shown);
        let hand_of = if pair { hand } else { 0 };
        let muzzle = hand_muzzle(&player.0, spec.muzzle, hand_of);
        let eye_at = eye(&player.0);
        let share = (1000 / u16::from(spec.shards.max(1))).max(1);
        let solid_targets = (spec.speed.is_none() && !scripted).then(|| {
            let bashable = bashable.get_or_insert_with(|| {
                let regard = Regard::of(level.repute.as_ref(), &reputation.0, &regard_factions.0);
                object_bodies(
                    placed
                        .iter()
                        .filter(|(_, object)| object.kind == ObjectKind::Placeable),
                    regard,
                )
            });
            let bodies = shots.met(id.0, targets.met_by(id.0));
            shot_targets(
                &bodies,
                None,
                (&targets, &shots),
                id.0,
                (played(id.0, avatar, lent), scripted),
                bashable,
                &[],
            )
        });
        for shard in 0..spec.shards {
            let mut view = player.0.view;
            if spec.spread > 0.0 && (shard > 0 || spec.shards == 1) {
                let mut spread = SimRng::new(clock.tick, u64::from(id.0.0) << 8 | u64::from(shard));
                view[0] += spread.range(-spec.spread, spec.spread);
                view[1] += spread.range(-spec.spread, spec.spread);
            }
            let (direction, ..) = math::angle_vectors(view);
            match spec.speed {
                None => {
                    let Some(solid_targets) = solid_targets.as_deref() else {
                        // Instant disruptor scripted blow timing is handled in the script stage.
                        continue;
                    };
                    let end = math::mad(eye_at, rulebook.weapons.disruptor.range, direction);
                    let trace = level.with(states.as_deref(), |world| {
                        Bodies::new(world, solid_targets)
                            .skipping(id.0.0 | BODY)
                            .shot(scale(eye_at, UNIT), scale(end, UNIT), &Extents::POINT, SHOT)
                    });
                    let source = Source::Weapon {
                        weapon,
                        cadence_ms,
                        share,
                        area: false,
                        second: None,
                        sure: false,
                    };
                    if let Some(target) = trace.entity.filter(|entity| entity & BODY != 0) {
                        hits.0.push(Hit {
                            attacker: id.0,
                            target: SimId(target & !BODY),
                            source,
                            point: Some(scale(trace.end, 1.0 / UNIT)),
                            direction: Some(direction),
                        });
                    } else {
                        battering.shot(trace.entity, id.0, source);
                    }
                }
                Some(speed) => {
                    let velocity = scale(direction, speed).map(f32::round_ties_even);
                    commands.spawn((
                        Id(SimId(next_id.0)),
                        Bolt(Missile {
                            owner: id.0,
                            weapon,
                            cadence_ms,
                            share,
                            base: muzzle,
                            from_ms: clock.time_ms,
                            velocity,
                            half_size: spec.half_size,
                            blockable: spec.blockable,
                            until_ms: clock.time_ms + rulebook.weapons.flight.life_ms,
                            lob: None,
                            held: None,
                            scripted,
                            power: false,
                        }),
                    ));
                    next_id.0 += 1;
                }
            }
        }
    }
}

/// Advances lobbed grenades (`bolt.lob.is_some()`), scripted cutscene blaster
/// bolts (`bolt.scripted`), and held-cutscene blaster bolts when real-time
/// combat is not registered (`Stage::CombatBolts`).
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
    (mut hits, mut scene_strikes, mut casts, mut battering): (
        ResMut<Hits>,
        ResMut<SceneStrikes>,
        ResMut<Casts>,
        ResMut<Battering>,
    ),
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
            let met_bodies = shots.met(bolt.owner, targets.met_by(bolt.owner));
            if step_lob(
                &level,
                states.as_deref(),
                bolt,
                &met_bodies,
                placed.iter(),
                regard,
                &chests,
                (now, clock.msec, authority),
                &mut casts.0,
                &mut hits.0,
                rulebook,
            ) {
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
            None,
            (&targets, &shots),
            bolt.owner,
            (player, bolt.scripted),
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
        if let Some(entity_hit) = met.entity.filter(|entity| entity & BODY != 0) {
            let target = SimId(entity_hit & !(BODY | SABER));
            hits.0.push(bolt_hit(bolt, target, at));
        } else {
            battering.shot(met.entity, bolt.owner, bolt_source(bolt));
        }
        commands.entity(entity).despawn();
    }
}
