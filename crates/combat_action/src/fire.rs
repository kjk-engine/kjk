//! `combat.fire` stage: real-time ranged weapon firing, items, grenades,
//! hitscan traces, and projectile spawning.

pub mod bloom;
#[cfg(feature = "probes")]
pub mod bloom_probes;
pub mod pair;
pub mod specials;

pub use sim_world::combat::weapons;

use bevy_ecs::prelude::*;
use collision::{Bodies, CollisionWorld, Contents, Extents, UNIT};
use sim_core::SimId;
use sim_core::rng::SimRng;
use sim_world::combat::damage::{
    fighter_in_hand_with_rules as in_hand_with_rules, held_with_rules,
};
use sim_world::combat::sheet::Delivery;
use sim_world::combat::{
    Fighter, Fighting, Hit, Hits, Missile, Source, effects, gear, grenades, items, troop,
};
use sim_world::input::{buttons, holds};
use sim_world::level::CombatLevel;
use sim_world::math::{self, scale};
use sim_world::motion::{self, Anim, SOLE_Z};
use sim_world::muzzle::{aim, crosshair, eye, hand_muzzle, muzzle, shot_muzzle};
use sim_world::object::{Object, ObjectKind};
use sim_world::saber::{Blades, Block, Change, Hand};
use sim_world::stages::{Stage, StageSet};
use sim_world::step::{
    Avatar, BODY, Clock, Heals, Id, NextId, Placed, RuleBookRes, ShotTraps, Spent, StepReason,
    TorsoSent,
};
use sim_world::{
    BashableRegard, Battering, Bolt, Casts, ConversationHold, FactionReputation, History,
    PartyLeader, Player, PlayerSheet, Regard, Rules, SHOT, SceneHeld, SceneStrikes, SeatInputs,
    Sheet, ShootableMines, Sides, SpellCast, Targets, faction_of, in_party, keyed_by,
    object_bodies, object_bulk, played, sheet_of, shootable_mine_bodies_with_rules, shot_targets,
};

pub(crate) fn register(schedule: &mut Schedule) {
    schedule.add_systems(fire.in_set(StageSet(Stage::CombatFire)));
}

/// Speed (units per second) of a wrist-launched dart or rocket over `distance`
/// using the default rulebook.
#[inline]
pub fn homing_speed(distance: f32) -> f32 {
    homing_speed_with_rules(distance, &rules::DEFAULTS)
}

/// [`homing_speed`] reading a live [`rules::RuleBook`].
#[inline]
pub fn homing_speed_with_rules(distance: f32, book: &rules::RuleBook) -> f32 {
    let metres = (distance * UNIT).max(1.0);
    let launched = &book.grenades.launched;
    (launched.speed_per_log * collision::trig::ln(metres) + launched.speed_base)
        * launched.homing_times
        / UNIT
}

/// Advances blaster raise-to-aim state for `msec` while the player's aim input
/// is active. Creatures never aim.
#[inline]
pub fn raise_to_aim(
    fighter: &mut Fighter,
    sheet: &Sheet,
    creature: bool,
    now: u64,
    msec: u32,
    book: &rules::RuleBook,
) {
    let raising =
        weapons::aims_with_rules(&fighter.last_command, fighter, sheet, creature, now, book);
    fighter.shooting.aim_step_with_rules(raising, msec, book);
}

/// Processes ranged firing, item use, and grenade throws in character order.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn fire(
    clock: Res<Clock>,
    level: Res<CombatLevel>,
    blades: Res<Blades>,
    inputs: Res<SeatInputs>,
    history: Res<History>,
    sent: Res<TorsoSent>,
    mut next_id: ResMut<NextId>,
    (mut hits, mut battering, mut shot_traps): (ResMut<Hits>, ResMut<Battering>, ResMut<ShotTraps>),
    mut heals: ResMut<Heals>,
    (scene, talk_hold, rules, rulebook): (
        Res<SceneHeld>,
        Res<ConversationHold>,
        Res<Rules>,
        Res<RuleBookRes>,
    ),
    (leader, reputation, regard_factions, shootable_mines, scene_strikes): (
        Res<PartyLeader>,
        Res<FactionReputation>,
        Res<BashableRegard>,
        Res<ShootableMines>,
        Res<SceneStrikes>,
    ),
    (mut casts, mut spent): (ResMut<Casts>, ResMut<Spent>),
    (objects, placed, mines): (
        Query<&Object>,
        Query<(&Id, &Object)>,
        Query<(&Id, &Object, &Placed)>,
    ),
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
    let states = level.door_states(objects.iter());
    let lent = leader.0;
    let scripted = |row: u16| level.has_impact_spell(row);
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
    let regard = Regard::of(level.repute.as_ref(), &reputation.0, &regard_factions.0);
    let bashable = object_bodies(
        placed
            .iter()
            .filter(|(_, object)| object.kind == ObjectKind::Placeable),
        regard,
    );
    let mines = shootable_mine_bodies_with_rules(&level, &shootable_mines, mines.iter(), rulebook);
    // Each living character's side and position, for squad stim reach checks.
    let sides: Vec<(SimId, [f32; 3], bool, u8)> = actors
        .iter()
        .filter(|(.., fighting)| fighting.0.alive())
        .map(|(id, avatar, object, sheet, player, fighting)| {
            let faction = faction_of(&fighting.0, &sheet_of(sheet, object));
            (
                id.0,
                player.0.origin,
                in_party(avatar, &fighting.0),
                faction,
            )
        })
        .collect();
    let mut actors: Vec<_> = actors.iter_mut().collect();
    actors.sort_by_key(|(id, avatar, ..)| (avatar.is_none(), avatar.map(|a| a.0), id.0));
    for (id, avatar, object, sheet, mut player, mut fighting) in actors {
        if clock.reason == StepReason::Predict && !played(id.0, avatar, lent) {
            continue;
        }
        let fighter = &mut fighting.0;
        let force = &fighter.force;
        let stopped =
            force.gripped_by.is_some() || force.stunned(clock.time_ms) || fighter.saber.floored();
        if stopped || force.hand_out(clock.time_ms) || fighter.saber.change != Change::None {
            let held = fighter.last_command.buttons;
            fighter.shooting.interrupt();
            fighter.shooting.alt_held = fighter.last_command.holds & holds::FEAT != 0;
            fighter.pack.hold(held);
            fighter.pack.charging_from = None;
            if stopped {
                items::break_off(fighter, clock.time_ms);
            }
            continue;
        }
        let base = sheet_of(sheet, object);
        let sheet = effects::sheet_now_with_rules(base, fighter, clock.time_ms, rulebook);
        let authority = clock.reason != StepReason::Predict;
        let held_buttons = if fighter.alive() {
            fighter.last_command.buttons
        } else {
            0
        };
        let items::Pressed {
            squad,
            used,
            cast,
            spent: row,
        } = items::press_with_rules(
            fighter,
            &sheet,
            held_buttons,
            (clock.time_ms, u64::from(clock.msec)),
            authority,
            scripted,
            rulebook,
        );
        if let Some(row) = row.filter(|_| authority) {
            spent.0.push((id.0, row));
        }
        if let Some(row) = cast.filter(|_| authority) {
            casts.0.push(SpellCast {
                caster: id.0,
                row,
                target: Some(id.0),
                at: player.0.origin.map(|axis| axis * UNIT),
                caught: Vec::new(),
                from_item: true,
            });
        }
        if let Some(points) = squad {
            let squad_reach = rulebook.items.squad_stim.reach_m / UNIT;
            let mine = sides.iter().find(|(own, ..)| *own == id.0);
            for &(other, at, party, faction) in &sides {
                let near = mine.is_some_and(|&(_, here, my_party, my_faction)| {
                    math::length(math::sub(at, here)) <= squad_reach
                        && party == my_party
                        && (party || faction == my_faction)
                });
                if near {
                    heals.0.push((other, i32::from(points) * 100));
                }
            }
        }
        if let Some((_, until)) = fighter.pack.using.filter(|_| used) {
            let wait = until.saturating_sub(clock.time_ms) as i32;
            fighter.weapon_wait_ms = fighter.weapon_wait_ms.max(wait);
        }
        if used || fighter.pack.using.is_some() {
            if !used && held_with_rules(&sheet, fighter, rulebook).delivery.ranged() {
                weapons::count_down(&mut fighter.weapon_wait_ms, clock.msec);
            }
            fighter.shooting.lower();
            continue;
        }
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
        let shot = grenades::pull_with_rules(
            &mut fighter.pack,
            (&usable, sheet.picks.item(items::Shelf::Grenade)),
            fighter.weapon_wait_ms,
            throwing,
            clock.time_ms,
            rulebook,
        )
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
            if authority {
                spent.0.push((id.0, carried.row));
            }
            if readied {
                items::stow_grenade(fighter, items::Readied::Off, false);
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
            let row = if launcher {
                grenades::launched(carried.row)
            } else {
                carried.row
            };
            fighter.pack.last.0 = row;
            let homing = grenades::homing(row);
            let (velocity, fuse_ms) = if homing {
                let launch_reach = rulebook.grenades.launched.reach_m / UNIT;
                let end = math::mad(base, launch_reach, forward);
                let bodies = shots.met(id.0, targets.met_by(id.0));
                let met = level.with(states.as_deref(), |world| {
                    Bodies::new(world, &bodies).skipping(id.0.0 | BODY).trace(
                        scale(base, UNIT),
                        scale(end, UNIT),
                        &Extents::POINT,
                        SHOT,
                    )
                });
                let speed = homing_speed_with_rules(launch_reach * met.fraction, rulebook);
                let reach_ms = (launch_reach / speed * 1000.0) as u64;
                (scale(forward, speed), reach_ms)
            } else {
                let mut velocity = scale(forward, throw_rules.speed * strength);
                velocity[2] += throw_rules.lift;
                let fuse_ms = if scene_throw {
                    let drop = base[2] - (ps.origin[2] + SOLE_Z) - throw_rules.half_size;
                    let flight = grenades::lob_seconds_with_rules(velocity[2], drop, rulebook);
                    ((flight * 1000.0) as u64).min(fuse_ms_rule)
                } else {
                    fuse_ms_rule
                };
                (velocity, fuse_ms)
            };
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
                        row,
                        resting: false,
                    }),
                    held: None,
                    scripted: scene_throw && !homing,
                    power: false,
                }),
            ));
            next_id.0 += 1;
            fighter.shooting.lower();
            continue;
        }
        let weapon = held_with_rules(&sheet, fighter, rulebook);
        let readying = (throwing
            && !fighter.pack.charge_off
            && fighter
                .pack
                .next(&usable, |u| u == items::Use::Grenade)
                .is_some())
            || (firing_launcher
                && fighter
                    .pack
                    .keyed(&sheet, items::Shelf::Launcher, clock.time_ms)
                    .is_some());
        if readying || fighter.pack.charging_from.is_some() {
            if weapon.delivery.ranged() {
                weapons::count_down(&mut fighter.weapon_wait_ms, clock.msec);
            }
            fighter.shooting.lower();
            continue;
        }
        let hybrid = rulebook
            .weapons
            .pistol
            .allow_saber_blaster
            .then(|| sheet.hybrid_offhand_blaster())
            .flatten();
        let (blaster, is_hybrid) = match (weapon.delivery, hybrid) {
            (Delivery::Blaster(blaster), _) => (blaster, false),
            (_, Some((_, off_blaster))) => (off_blaster, true),
            _ => {
                fighter.shooting.interrupt();
                continue;
            }
        };
        if fighter.weapon_away(clock.time_ms) {
            fighter.shooting.interrupt();
            continue;
        }
        let pair = sheet.pistol_pair();
        let wanted = fighter.last_command.weapon;
        let switching = !pair
            && !is_hybrid
            && wanted != fighter.hand
            && sheet
                .weapons
                .get(usize::from(wanted))
                .is_some_and(Option::is_some);
        if switching {
            fighter.shooting.drop_steadying();
        }
        let blasters =
            [0, 1].map(
                |hand| match in_hand_with_rules(&sheet, fighter, hand, rulebook).delivery {
                    Delivery::Blaster(own) if pair || is_hybrid => own,
                    _ => blaster,
                },
            );
        let special = specials::Special::of(&sheet, blaster);
        let creature = !played(id.0, avatar, lent);
        let troop = fighter.mind.troop;
        let paced = (creature && troop.pace_ms > 0).then_some(troop.pace_ms);
        raise_to_aim(
            fighter,
            &sheet,
            creature,
            clock.time_ms,
            clock.msec,
            rulebook,
        );
        let scripted = scene_strikes.is_scripted_shooter(id.0);
        let pressed = |button: u16| fighter.alive() && fighter.last_command.buttons & button != 0;
        let feat = fighter.alive() && fighter.last_command.holds & holds::FEAT != 0;
        let refires = blasters.map(|own| {
            if scripted {
                clock.msec
            } else {
                (weapons::primary_with_rules(own, rulebook).refire_ms as f32
                    * fighter.force.refire_with_rules(clock.time_ms, rulebook))
                    as u32
            }
        });
        let trigger = specials::Trigger {
            attack: pressed(buttons::ATTACK) && !feat,
            alt: feat,
            now: clock.time_ms,
            msec: clock.msec,
            refire_ms: refires[0],
            pace_ms: paced.unwrap_or_else(|| weapons::pace_ms_with_rules(blaster, rulebook)),
        };
        let duel = scene
            .saber_rules_held(&talk_hold, id.0, rules.0)
            .block_points();
        let bar = specials::Bar::of_with_rules(&base, fighter, duel, rulebook);
        let mut pool = bar.pool;
        let fired: [Option<(specials::Shot, u8)>; 2] = if is_hybrid {
            let alt_pressed = pressed(buttons::ALT_ATTACK);
            weapons::count_down(&mut fighter.shooting.off_ms, clock.msec);
            let saber_busy = fighter.saber.current_move.attack()
                || fighter.saber.blocking != Block::No
                || fighter.saber.lock.is_some()
                || fighter.saber.hand == Hand::Knockdown;
            let trigger_off = fighter.alive() && feat && !alt_pressed && !saber_busy;
            if trigger_off && fighter.shooting.off_ms <= 0 {
                fighter.shooting.off_ms = refires[1] as i32;
                fighter.shooting.hands = 1 << 1;
                [
                    Some((
                        specials::Shot {
                            special: None,
                            cadence_ms: refires[1],
                        },
                        1,
                    )),
                    None,
                ]
            } else {
                [None, None]
            }
        } else if pair {
            if scripted {
                fighter.shooting.next_off = fighter.last_command.weapon == 1;
            }
            let hands = pair::Hands {
                refires,
                paces: blasters
                    .map(|own| paced.unwrap_or_else(|| weapons::pace_ms_with_rules(own, rulebook))),
            };
            let shots = pair::pull_special_with_rules(
                &mut fighter.shooting,
                (&mut fighter.weapon_wait_ms, &mut pool),
                (special, bar.cost),
                trigger,
                hands,
                rulebook,
            );
            [0, 1].map(|hand| shots[usize::from(hand)].map(|shot| (shot, hand)))
        } else {
            weapons::count_down(&mut fighter.shooting.off_ms, clock.msec);
            let shot = specials::pull_with_rules(
                &mut fighter.shooting,
                &mut fighter.weapon_wait_ms,
                &mut pool,
                special,
                bar.cost,
                trigger,
                rulebook,
            );
            if shot.is_some() {
                fighter.shooting.hands = 1 << fighter.hand.min(1);
            }
            [shot.map(|shot| (shot, fighter.hand)), None]
        };
        bar.settle(fighter, pool);
        let step_shooting = fighter.shooting;
        let mut torso_started = is_hybrid;
        for (shot, hand) in fired.into_iter().flatten() {
            fighter.shooting.record_shot(hand);
            let mut weapon = weapon;
            let blaster = if pair || is_hybrid {
                weapon = in_hand_with_rules(&sheet, fighter, hand, rulebook);
                blasters[usize::from(hand)]
            } else {
                blaster
            };
            let spec = weapons::primary_with_rules(blaster, rulebook);
            if let Some(special) = shot.special {
                weapon = special.shot_with_rules(weapon, rulebook);
                match special {
                    specials::Special::SniperShot(_) if sheet.gear.has(gear::traits::SNIPER) => {
                        weapon.attack_bonus = weapon
                            .attack_bonus
                            .saturating_add(rulebook.world.shots.sniper_bonus);
                    }
                    specials::Special::RapidShot(_) if sheet.gear.has(gear::traits::RAPID_SHOT) => {
                        specials::ease_with_rules(&mut fighter.shooting, clock.time_ms, rulebook);
                    }
                    _ => {}
                }
            }
            let (penalty, _) = fighter.shooting.exposed(clock.time_ms);
            weapon.attack_bonus = weapon.attack_bonus.saturating_add(penalty);
            fighter.combat_until = clock.time_ms + rulebook.combat.timing.combat_ms;
            fighter.covert.attacked(clock.time_ms);
            fighter.force.tricked = 0;
            if !std::mem::replace(&mut torso_started, true) {
                let anim = motion::gun_shot(weapon.one_handed());
                let shown = sent.0.get(&id.0).copied().unwrap_or(player.0.torso.anim);
                motion::begin_torso(&mut player.0, &level.anims, anim, shown);
            }
            let ps = &player.0;
            let eye_at = eye(ps);
            let hand_of = if pair || is_hybrid { hand } else { 0 };
            let eyes = !creature && fighter.last_command.holds & holds::EYES != 0;
            let raised = match shot.special {
                _ if !eyes => 0.0,
                Some(specials::Special::SniperShot(_)) => 1.0,
                _ => step_shooting.raised_with_rules(rulebook),
            };
            let hip = hand_muzzle(ps, spec.muzzle, hand_of);
            let muzzle = if raised > 0.0 && spec.speed.is_some() {
                let sights = shot_muzzle(ps, spec.muzzle, hand_of, raised);
                let between = level.with(states.as_deref(), |world| {
                    world.trace(
                        scale(eye_at, UNIT),
                        scale(sights, UNIT),
                        &Extents::POINT,
                        Contents(Contents::SOLID.0 | Contents::SHAPE.0),
                    )
                });
                if between.fraction < 1.0 || between.start_solid {
                    hip
                } else {
                    sights
                }
            } else {
                hip
            };
            let share = (1000 / u16::from(spec.shards.max(1))).max(1);
            let view = match keyed_by(avatar.map(|a| a.0), id.0, lent) {
                Some(seat) if clock.reason != StepReason::Predict => {
                    history.view_tick(clock.tick, inputs.view_lag(seat), clock.msec, rulebook)
                }
                _ => None,
            };
            let rewound = view.map(|tick| history.targets_at(tick, level.friendly_fire));
            let active_targets = rewound.as_ref().unwrap_or(&targets);
            let bodies = shots.met(id.0, active_targets.met_by(id.0));
            let lag_ms = view.map_or(0, |tick| (clock.tick - tick) * u64::from(clock.msec));
            let now = clock.time_ms;
            let steadied = matches!(shot.special, Some(specials::Special::SniperShot(_)));
            let (kick, cone, aim_sway) = if creature {
                if duel {
                    fighter.shooting.fired_at = now;
                }
                ([0.0; 2], spec.spread, 0.0)
            } else {
                let kick = bloom::kick_at_with_rules(&step_shooting, now, rulebook);
                let (cone, aim_sway) = bloom::shot_spread_and_sway_with_rules(
                    ps,
                    &step_shooting,
                    blaster,
                    spec.shards,
                    spec.spread,
                    now,
                    rulebook,
                );
                let tune = bloom::tune_with_rules(blaster, rulebook);
                let mut side =
                    SimRng::new(clock.tick, u64::from(id.0.0) << 8 | 0x40 | u64::from(hand));
                let side = side.range(-tune.kick_side, tune.kick_side);
                bloom::on_shot_with_rules(&mut fighter.shooting, &tune, now, side, rulebook);
                (kick, cone, aim_sway)
            };
            let (kick, cone, aim_sway) = if steadied {
                ([0.0; 2], 0.0, 0.0)
            } else {
                (kick, cone, aim_sway)
            };
            let sway = if aim_sway > 0.0 {
                let mut sway_rng =
                    SimRng::new(clock.tick, u64::from(id.0.0) << 8 | 0x20 | u64::from(hand));
                bloom::disc(&mut sway_rng, aim_sway)
            } else {
                [0.0; 2]
            };
            let aim_view = [
                ps.view[0] + kick[0] + sway[0],
                ps.view[1] + kick[1] + sway[1],
                ps.view[2],
            ];
            let (forward, ..) = math::angle_vectors(aim_view);
            let solid_targets = shot_targets(
                &bodies,
                None,
                (active_targets, &shots),
                id.0,
                (!creature, scripted),
                &bashable,
                &mines,
            );
            let aimed_at = (!creature).then(|| {
                let from = crosshair(ps);
                let end = math::mad(from, rulebook.weapons.disruptor.range, forward);
                let seen = shot_targets(
                    &bodies,
                    Some(&blades),
                    (active_targets, &shots),
                    id.0,
                    (true, scripted),
                    &bashable,
                    &mines,
                );
                let met = level.with(states.as_deref(), |world| {
                    Bodies::new(world, &seen).skipping(id.0.0 | BODY).shot(
                        scale(from, UNIT),
                        scale(end, UNIT),
                        &Extents::POINT,
                        SHOT,
                    )
                });
                scale(met.end, 1.0 / UNIT)
            });
            for shard in 0..spec.shards {
                let origin = if spec.speed.is_some() { muzzle } else { eye_at };
                let ahead = |point: &[f32; 3]| math::dot(math::sub(*point, origin), forward) > 0.0;
                let mut view = aimed_at.filter(ahead).map_or(aim_view, |point| {
                    let (pitch, yaw) = aim(origin, point);
                    [pitch, yaw, 0.0]
                });
                if cone > 0.0 && (shard > 0 || spec.shards == 1) {
                    let mut spread =
                        SimRng::new(clock.tick, u64::from(id.0.0) << 8 | u64::from(shard));
                    let [pitch, yaw] = if creature {
                        [spread.range(-cone, cone), spread.range(-cone, cone)]
                    } else {
                        bloom::disc(&mut spread, cone)
                    };
                    view[0] += pitch;
                    view[1] += yaw;
                }
                if creature && troop.rated != 0 && !scripted {
                    let wide = troop::spread_with_rules(troop.aim, rulebook);
                    let mut off =
                        SimRng::new(clock.tick, u64::from(id.0.0) << 8 | 0x80 | u64::from(shard));
                    view[0] += off.range(-wide, wide);
                    view[1] += off.range(-wide, wide);
                }
                let (direction, ..) = math::angle_vectors(view);
                let source = Source::Weapon {
                    weapon,
                    cadence_ms: shot.cadence_ms,
                    share,
                    area: false,
                    second: None,
                    sure: false,
                };
                let is_mine =
                    |entity: u32| !creature && mines.iter().any(|body| body.entity == entity);
                match spec.speed {
                    None => {
                        let end = math::mad(eye_at, rulebook.weapons.disruptor.range, direction);
                        let trace = level.with(states.as_deref(), |world| {
                            Bodies::new(world, &solid_targets)
                                .skipping(id.0.0 | BODY)
                                .shot(scale(eye_at, UNIT), scale(end, UNIT), &Extents::POINT, SHOT)
                        });
                        if scripted {
                            // Scripted blow timing is handled in the script stage.
                        } else if let Some(mine) = trace.entity.filter(|&e| is_mine(e)) {
                            if authority {
                                shot_traps.0.push(SimId(mine & !BODY));
                            }
                        } else if let Some(target) =
                            trace.entity.filter(|entity| entity & BODY != 0)
                        {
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
                        let bolt = Missile {
                            owner: id.0,
                            weapon,
                            cadence_ms: shot.cadence_ms,
                            share,
                            base: muzzle,
                            from_ms: clock.time_ms - lag_ms,
                            velocity,
                            half_size: spec.half_size,
                            blockable: spec.blockable,
                            until_ms: clock.time_ms + rulebook.weapons.flight.life_ms,
                            lob: None,
                            held: None,
                            scripted,
                            power: matches!(shot.special, Some(specials::Special::PowerBlast(_))),
                        };
                        if lag_ms > 0 {
                            let half = bolt.half_size * UNIT;
                            let extents = Extents {
                                mins: [-half; 3],
                                maxs: [half; 3],
                            };
                            let reach = bolt.at(clock.time_ms);
                            let met = level.with(states.as_deref(), |world| {
                                Bodies::new(world, &solid_targets)
                                    .skipping(id.0.0 | BODY)
                                    .shot(scale(muzzle, UNIT), scale(reach, UNIT), &extents, SHOT)
                            });
                            if met.hit() {
                                if let Some(mine) = met.entity.filter(|&e| is_mine(e)) {
                                    if authority {
                                        shot_traps.0.push(SimId(mine & !BODY));
                                    }
                                } else if let Some(target) =
                                    met.entity.filter(|entity| entity & BODY != 0)
                                {
                                    hits.0.push(Hit {
                                        attacker: id.0,
                                        target: SimId(target & !BODY),
                                        source,
                                        point: Some(scale(met.end, 1.0 / UNIT)),
                                        direction: Some(direction),
                                    });
                                } else {
                                    battering.shot(met.entity, id.0, source);
                                }
                                continue;
                            }
                        }
                        commands.spawn((Id(SimId(next_id.0)), Bolt(bolt)));
                        next_id.0 += 1;
                    }
                }
            }
        }
    }
}
