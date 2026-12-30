//! The scripts' changes put into the world.

use std::sync::Arc;

use super::*;
use crate::combat::gesture::FighterGestureExt as _;
use crate::walk::WalkerExt as _;

/// Puts the scripts' changes into the world (jumps, facings, doors,
/// animations, sounds, sheets), and what they tell players into the
/// step's notices, by seat: one told to an object, its driver's; one told
/// to all, every seat the session holds, a body or not (a guest flying a
/// droid, or waiting on a downed companion, sees the movie too).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(in crate::world) fn apply(
    mut commands: Commands,
    entities: Query<(Entity, &Id)>,
    (level, rules, rulebook): (
        Res<Static>,
        Res<crate::world::Rules>,
        Res<crate::world::RuleBookRes>,
    ),
    clock: Res<Clock>,
    mut scripts: ResMut<Scripts>,
    (mut notices, (avatars, held), mut area, mut lost): (
        ResMut<crate::notice::Notices>,
        (
            Query<(&Id, &crate::world::Avatar)>,
            Option<Res<crate::world::SeatsHeld>>,
        ),
        ResMut<crate::world::Module>,
        ResMut<crate::world::falls::Lost>,
    ),
    mut players: Query<(&Id, &mut Player)>,
    mut objects: Query<(&Id, &mut Object)>,
    mut fighters: Query<(&Id, &mut Fighting)>,
    (lives, mut placed, mut shut): (
        Query<&crate::world::Lifetime>,
        Query<(&Id, &mut Placed), Without<Player>>,
        ResMut<crate::world::shut_in::DoorShut>,
    ),
    (mut pc_roster, mut sheets): (
        ResMut<crate::world::PcRoster>,
        Query<
            (
                &Id,
                Option<&crate::world::PcSlot>,
                Has<Away>,
                &mut PlayerSheet,
            ),
            bevy_ecs::query::Allow<Away>,
        >,
    ),
) {
    // The doors as they stand, for a jump's place.
    let states = level.0.states(
        objects
            .iter()
            .map(|(_, object)| (object.index, &object.state)),
    );
    for (to, notice) in std::mem::take(&mut scripts.notices) {
        let mut seats: Vec<_> = avatars
            .iter()
            .filter(|(id, _)| to.is_none_or(|to| id.0.0 == to.0))
            .map(|(_, avatar)| avatar.0)
            .collect();
        if to.is_none() {
            let held = held.as_ref().map_or(0, |held| held.0);
            seats.extend((0..held).map(crate::input::Seat));
        }
        seats.sort();
        seats.dedup();
        notices
            .0
            .extend(seats.into_iter().map(|seat| (seat, notice.clone())));
    }
    if std::mem::take(&mut scripts.lost) && lost.0.is_none() {
        lost.0 = Some(clock.time_ms);
    }
    if let Some(sound) = scripts.area_sound.take() {
        area.sound = sound;
    }
    if let Some(fade) = scripts.fade.take() {
        area.fade = Some(fade);
    }
    if let Some(world_fade_in) = scripts.world_fade_in.take() {
        area.world_fade_in = world_fade_in;
    }
    if let Some(video_effect) = scripts.video_effect.take() {
        area.video_effect = video_effect;
    }
    // The arrival's scripts have run: the engine lifts the fade, unless
    // they held it for a conversation.
    if area.world_fade_in == crate::snapshot::WorldFadeIn::AfterArrival {
        area.world_fade_in = crate::snapshot::WorldFadeIn::Done;
        area.fade = area.fade.map(|fade| fade.lifted(clock.time_ms));
    }
    // A module a script started: the party leaves as a door's link would
    // take it, the first seat asking for everyone.
    if let Some(new) = scripts.new_module.take()
        && let Some(seat) = avatars.iter().map(|(_, avatar)| avatar.0).min()
    {
        area.pending = Some(crate::snapshot::Transition {
            seat,
            via: SimId(new.by.0),
            module: new.module,
            tag: new.tag,
        });
    }
    // Objects scripts made: characters standing where they were put,
    // facing their way, their template's sheet riding in the snapshot.
    // One joining the party as it is made comes in following.
    let joining: Vec<ObjectId> = scripts
        .changes
        .iter()
        .filter_map(|change| match change {
            Change::Join { who } => Some(*who),
            _ => None,
        })
        .collect();
    // The living bodies standing: box origins (units) and personal spaces
    // (metres), for the places of the creatures made.
    let mut stood: Vec<([f32; 3], f32)> = players
        .iter()
        .filter(|(id, _)| {
            fighters
                .iter()
                .any(|(of, fighting)| of.0 == id.0 && fighting.0.alive())
        })
        .map(|(id, player)| {
            let own = objects
                .iter()
                .find(|(of, _)| of.0 == id.0)
                .and_then(|(_, object)| object.facts.as_ref())
                .map_or(0.0, |facts| facts.personal_space);
            (
                player.0.origin,
                crate::world::strikes::humanoid_space_with_rules(own, &rulebook.0),
            )
        })
        .collect();
    for mut made in std::mem::take(&mut scripts.made) {
        // One a script destroyed at once in the step that made it is never
        // put in (the entity would come after this step's changes, and the
        // destroy find nothing): TSL's Bao-Dur spawned twice as he joins
        // (`SpawnAvailableNPC`).
        let undone = scripts
            .changes
            .iter()
            .any(|change| matches!(change, Change::Destroy { who, ms: 0, .. } if *who == made.id));
        if undone {
            continue;
        }
        let kind = made.facts.kind;
        // A script that makes a placeable or door and turns it in the same
        // step (`AssignCommand(oCage, SetFacing(180.0))` in KOTOR 1's
        // Leviathan `k_plev_escsetup`) turns it before it enters the world.
        if kind != ObjectKind::Creature
            && let Some(turned) = scripts
                .changes
                .iter()
                .rev()
                .find_map(|change| match change {
                    Change::Face { who, yaw } if *who == made.id => Some(kind.yaw_facing(*yaw)),
                    _ => None,
                })
        {
            made.yaw = turned;
            Arc::make_mut(&mut made.facts).yaw = turned;
        }
        let index = area.instances.make(
            &level.0,
            crate::snapshot::Spawned {
                kind,
                template: made.facts.template.clone(),
                yaw: made.yaw,
                holds: crate::world::remains::holds(&made.facts),
            },
        );
        // A placeable or a laid mine: where it was made, no body (nothing
        // collides with it: the area's collision is built once). Its trap
        // bits set this step are its from the start (the entity is put in
        // after this step's changes). It starts in the look its template
        // places it in, as KOTOR's `CreateObject` reads the template's
        // `AnimationState`: Manaan's "Sitting Rodian" lies dead.
        if kind != ObjectKind::Creature {
            let trap = scripts
                .changes
                .iter()
                .find_map(|change| match change {
                    Change::Trap { object, bits } if *object == made.id => Some(*bits),
                    _ => None,
                })
                .unwrap_or(0);
            commands.spawn((
                Id(crate::SimId(made.id.0)),
                Object {
                    kind,
                    index,
                    state: crate::snapshot::ObjectState {
                        state: made.facts.state,
                        trap,
                        hidden: script::made_hidden(&made, &scripts.changes),
                        ..crate::snapshot::ObjectState::default()
                    },
                    facts: Some(made.facts),
                },
                Placed(made.at),
            ));
            continue;
        }
        // A companion the party table kept stands up as it was; a sheet
        // a script set on it as it was made (TSL's companion alignment)
        // is its from the start, as its trap bits are.
        let sheet = script::made_sheet(&made, &scripts.changes);
        // KOTOR II's enemy scaling, as it is made and before its spawn
        // script (`combat::balance`); never a companion of the party's.
        let balance = level
            .0
            .scripts()
            .filter(|_| made.kept.is_none() && !joining.contains(&made.id))
            .and_then(|library| library.experience().balance(made.facts.multiplier_set));
        let mut sheet = balance.map_or(sheet, |set| {
            set.scaled_with_rules(sheet, scripts.state.pc_level(), &rulebook.0)
        });
        // Where the safe-location search stands it, as a jump's
        // (`install::jump_place`), clear of the living bodies and of those
        // made before it; none found, where it was put. An arena's foe
        // also needs room for its whole body (`install::ARENA`).
        let space = crate::world::strikes::humanoid_space(made.facts.personal_space);
        let free = level.0.with(states.as_deref(), |world| {
            crate::install::stand_among(&level.0, world, made.at, &stood, (space, made.reach))
        });
        let origin = free.unwrap_or_else(|| {
            let mut origin = scale(made.at, 1.0 / collision::UNIT);
            origin[2] += 0.125 - crate::motion::SOLE_Z;
            origin
        });
        // A scaled creature stands whole, as TSL's executable leaves it.
        let whole = crate::combat::Fighter::of(&sheet);
        let mut fighter = match balance {
            Some(_) => {
                let mut scaled = whole;
                scaled.spawn_player_level =
                    scripts.state.pc_level().clamp(0, i32::from(u8::MAX)) as u8;
                scaled
            }
            None => whole.hurt_as(made.facts.hit_points, sheet.flags),
        };
        if fighter.alive() {
            stood.push((origin, space));
        }
        let named = (made.facts.template.as_str(), made.facts.tag.as_str(), false);
        fighter.stance_set = crate::world::stances::made_with(rules.0, &level.0, named);
        if let Some(kept) = made.kept {
            let whole = script::HUNDREDTHS;
            let (most_hp, most_fp) = (
                i32::from(sheet.max_hp) * whole,
                i32::from(sheet.pool()) * whole,
            );
            fighter.hp = kept.hp.clamp(whole, most_hp.max(whole));
            fighter.fp = kept.fp.clamp(0, most_fp);
        }
        // Joining or leaving the party and a faction a script gave it as it
        // was made (TSL's Exchange: the Gamorreans `a_vula` makes hostile)
        // are its from the start, in the order the scripts made them, as
        // the general loop below applies them to the creatures already
        // here: the entity is put in after this step's changes.
        for change in &scripts.changes {
            match *change {
                Change::Join { who } | Change::Leave { who } if who == made.id => {
                    join(&mut fighter, matches!(change, Change::Join { .. }));
                }
                _ => fighter.faction = script::faction_step(fighter.faction, change, made.id),
            }
        }
        if fighter.mind.leader.is_some() && sheet.flags & crate::combat::sheet::flags::TSL != 0 {
            sheet.mastery |= crate::combat::sheet::mastery::ELIGIBLE;
        }
        if let Some(career) = scripts.state.careers.get(&made.id.0) {
            sheet.mastery = crate::combat::sheet::mastery::with_classes(sheet.mastery, career);
        }
        // An animation a script played on it as it was made (TSL's medbay
        // body, made lying dead) is its from the start, as a trap's bits
        // are: the entity is put in after this step's changes.
        fighter.acting = script::last_change(&scripts.changes, |change| match *change {
            Change::Animate {
                who,
                play: (animation, ms),
                origin,
            } if who == made.id => Some(Acting {
                animation,
                since: clock.time_ms,
                ms,
                origin,
            }),
            _ => None,
        })
        .or(fighter.acting);
        // Its body as a script changed it as it was made (TSL's 107PER Kreia,
        // `a_kreia_cut`), else as the party table kept it.
        fighter.look = script::last_change(&scripts.changes, |change| match *change {
            Change::Look { who, look } if who == made.id => Some(look),
            _ => None,
        })
        .or(made.kept.map(|kept| kept.look))
        .unwrap_or(fighter.look);
        fighter.hidden = script::made_hidden(&made, &scripts.changes);
        commands.spawn((
            Id(crate::SimId(made.id.0)),
            Object {
                kind,
                index,
                state: crate::snapshot::ObjectState::default(),
                facts: Some(made.facts),
            },
            Placed(made.at),
            Player(if fighter.alive() {
                crate::motion::MotionState::standing(origin, made.yaw)
            } else {
                crate::motion::MotionState::dead(origin, made.yaw)
            }),
            Fighting(fighter),
            PlayerSheet(sheet),
        ));
    }
    // The step's destroys, by id: the soonest each (the first of equals).
    let mut destroys: BTreeMap<u32, (Entity, u32, Option<Going>)> = BTreeMap::new();
    let changes = std::mem::take(&mut scripts.changes);
    // The bodies a script destroyed at once this step: already gone for the
    // scripts (`GetObjectByTag` finds them no more), so they hold no place a
    // jump looks for.
    let destroyed_now: Vec<u32> = changes
        .iter()
        .filter_map(|change| match change {
            Change::Destroy { who, ms: 0, .. } => Some(who.0),
            _ => None,
        })
        .collect();
    for change in changes {
        match change {
            Change::Sound {
                object,
                state,
                volume,
                pitch,
                play,
                fade,
            } => {
                if let Some((_, mut found)) = objects.iter_mut().find(|(id, _)| id.0.0 == object.0)
                {
                    if let Some(state) = state {
                        found.state.state = state;
                    }
                    if let Some(volume) = volume {
                        found.state.volume = volume;
                    }
                    if let Some(pitch) = pitch {
                        found.state.pitch = pitch;
                    }
                    if play {
                        found.state.plays = found.state.plays.wrapping_add(1);
                    }
                    if let Some(fade) = fade {
                        found.state.fade = fade;
                    }
                }
            }
            Change::Jump { who, to, yaw, .. } => {
                // KOTOR's jump, held world or not (`install::jump_place`):
                // the mark on its walkmesh when it is free, else the first
                // free place of the rings about it within `install::JUMP` (the party
                // jumped beside Kashyyyk's Star Map guardian would stand in
                // its pedestal), clear of the other living bodies by the two
                // bodies' personal spaces; no place, no jump. A body a script
                // destroyed at once this step holds no place: Sunry's trial
                // takes the Republic prosecutor away as it jumps the Sith one
                // onto the same mark (`k_pman_26a_aread`, issue 703).
                let space = |id: u32| {
                    let own = objects
                        .iter()
                        .find(|(of, _)| of.0.0 == id)
                        .and_then(|(_, object)| object.facts.as_ref())
                        .map_or(0.0, |facts| facts.personal_space);
                    crate::world::strikes::humanoid_space(own) / collision::UNIT
                };
                let alive = |id: SimId| {
                    fighters
                        .iter()
                        .any(|(of, fighting)| of.0 == id && fighting.0.alive())
                };
                let mine = space(who.0);
                let stands =
                    |id: SimId| id.0 != who.0 && alive(id) && !destroyed_now.contains(&id.0);
                let taken: Vec<([f32; 3], f32)> = players
                    .iter()
                    .filter(|(id, _)| stands(id.0))
                    .map(|(id, player)| (player.0.origin, mine + space(id.0.0)))
                    .collect();
                let from = players
                    .iter()
                    .find(|(id, _)| id.0.0 == who.0)
                    .map(|(_, player)| player.0.origin);
                let object_states: std::collections::BTreeMap<u32, crate::snapshot::ObjectState> =
                    objects
                        .iter()
                        .filter(|(id, _)| !destroyed_now.contains(&id.0.0))
                        .map(|(_, object)| (object.index, object.state))
                        .collect();
                let state_of = |index: u32| {
                    object_states
                        .get(&index)
                        .copied()
                        .unwrap_or(crate::snapshot::ObjectState::GONE)
                };
                let reachable = |stand: [f32; 3]| {
                    from.is_none_or(|origin| {
                        crate::walk::leads_with_rules(
                            &level.0,
                            stand,
                            origin,
                            &state_of,
                            &rulebook.0,
                        )
                    })
                };
                let free = level.0.with(states.as_deref(), |world| {
                    crate::install::jump_place_reachable(
                        &level.0,
                        world,
                        to,
                        &taken,
                        (mine * collision::UNIT, crate::install::JUMP),
                        &reachable,
                    )
                });
                #[cfg(feature = "probes")]
                scripts.report.jumps.push(jumped(
                    (clock.time_ms, who),
                    (
                        to,
                        players
                            .iter()
                            .find(|(id, _)| id.0.0 == who.0)
                            .map_or([0.0; 3], |(_, player)| player.0.origin),
                        crate::install::on_walkmesh(&level.0, to),
                    ),
                    free,
                    players
                        .iter()
                        .filter(|(id, _)| stands(id.0))
                        .map(|(id, player)| (id.0.0, player.0.origin, mine + space(id.0.0))),
                ));
                if let Some(free) = free
                    && let Some((_, mut player)) =
                        players.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    let ps = &mut player.0;
                    slide::end(ps);
                    ps.origin = free;
                    ps.velocity = [0.0; 3];
                    ps.face(yaw);
                    // In a multi-PC session the protagonist's jump takes the
                    // guests' characters in the area along, but in a TSL
                    // formal duel (`party.forfeit`).
                    let protag_jump = sheets
                        .iter()
                        .any(|(id, slot, ..)| id.0.0 == who.0 && slot.is_some_and(|s| s.0 == 0));
                    if protag_jump && pc_roster.on && scripts.state.party.forfeit == 0 {
                        let mut guest_ids: Vec<SimId> = sheets
                            .iter()
                            .filter(|(_, slot, away, _)| slot.is_some_and(|s| s.0 > 0) && !*away)
                            .map(|(id, ..)| id.0)
                            .collect();
                        // Each guest's spot keeps clear of the spots found before
                        // it, so the guests go in `SimId` order: a restore does not
                        // keep the ECS's storage order.
                        guest_ids.sort_unstable();
                        let avoid_triggers: Vec<&crate::module::ObjectData> = level
                            .0
                            .placed()
                            .iter()
                            .map(Arc::as_ref)
                            .filter(|obj| {
                                obj.kind == ObjectKind::Trigger
                                    && obj.exit().is_none()
                                    && obj.scripts.iter().any(|(h, s)| {
                                        h.eq_ignore_ascii_case("ScriptOnEnter") && !s.is_empty()
                                    })
                                    && !level.0.in_trigger(obj, to)
                            })
                            .collect();
                        let guest_reachable = |origin: [f32; 3]| {
                            let pos = origin.map(|v| v * collision::UNIT);
                            avoid_triggers.iter().all(|t| !level.0.in_trigger(t, pos))
                                && crate::walk::leads_with_rules(
                                    &level.0,
                                    origin,
                                    free,
                                    &state_of,
                                    &rulebook.0,
                                )
                        };
                        for guest_id in guest_ids {
                            let taken: Vec<([f32; 3], f32)> = players
                                .iter()
                                .filter(|(id, _)| {
                                    id.0 != guest_id
                                        && alive(id.0)
                                        && !destroyed_now.contains(&id.0.0)
                                })
                                .map(|(id, player)| (player.0.origin, mine + space(id.0.0)))
                                .collect();
                            let guest_spot = level.0.with(states.as_deref(), |world| {
                                crate::install::jump_place_reachable(
                                    &level.0,
                                    world,
                                    to,
                                    &taken,
                                    (mine * collision::UNIT, crate::install::JUMP),
                                    &guest_reachable,
                                )
                            });
                            if let Some(spot) = guest_spot
                                && let Some((_, mut guest_player)) =
                                    players.iter_mut().find(|(id, _)| id.0 == guest_id)
                            {
                                let ps = &mut guest_player.0;
                                ps.origin = spot;
                                ps.velocity = [0.0; 3];
                                ps.face(yaw);
                            }
                        }
                    }
                    if let Some((_, mut fighting)) =
                        fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                    {
                        fighting.0.mind.yield_step = None;
                    }
                }
            }
            Change::Halt { who } => {
                if let Some((_, mut player)) = players.iter_mut().find(|(id, _)| id.0.0 == who.0) {
                    let ps = &mut player.0;
                    slide::end(ps);
                    ps.velocity = [0.0, 0.0, ps.velocity[2]];
                }
            }
            Change::Face { who, yaw } => {
                if let Some((_, mut player)) = players.iter_mut().find(|(id, _)| id.0.0 == who.0) {
                    player.0.face(yaw);
                } else if let Some((_, mut object)) =
                    objects.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    let bearing = object.kind.yaw_facing(yaw);
                    area.instances.set_yaw(object.index, bearing);
                    if let Some(facts) = &mut object.facts {
                        Arc::make_mut(facts).yaw = bearing;
                    }
                }
            }
            Change::TakeView { who, angles, view } => {
                if let Some((_, mut player)) = players.iter_mut().find(|(id, _)| id.0.0 == who.0) {
                    player.0.command_angles = angles;
                    player.0.set_view(view);
                }
            }
            Change::KeepAnimating {
                who,
                play: (animation, ms),
            } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                    && !fighting.0.dead()
                {
                    let acting = &mut fighting.0.acting;
                    match acting {
                        // Going on with it; one asked to loop until stopped
                        // now loops so.
                        Some(going)
                            if going.animation == animation && going.playing(clock.time_ms) =>
                        {
                            if ms == u32::MAX {
                                going.ms = ms;
                            }
                        }
                        _ => {
                            *acting = Some(Acting {
                                animation,
                                since: clock.time_ms,
                                ms,
                                origin: crate::combat::idle::ActingOrigin::Script,
                            });
                        }
                    }
                }
            }
            Change::Gesture { who, play, talk } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                    && !fighting.0.dead()
                {
                    fighting.0.gesture(play, talk, clock.time_ms);
                }
            }
            Change::StopAnimating { who, animation } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                    && fighting.0.acting.is_some_and(|acting| {
                        acting.animation == animation && acting.ms == u32::MAX
                    })
                {
                    fighting.0.end_gesture(false);
                }
            }
            Change::ResetDialogPose { who, keep_posture } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    if !fighting.0.debilitated(clock.time_ms) {
                        if keep_posture {
                            let clear_finite = fighting.0.gesture.is_none()
                                && fighting.0.acting.is_some_and(|acting| {
                                    acting.ms != u32::MAX
                                        && !crate::combat::gesture::posture(acting.animation)
                                });
                            if clear_finite {
                                fighting.0.acting = None;
                            }
                        } else if !fighting
                            .0
                            .acting
                            .is_some_and(|acting| crate::combat::gesture::lying(acting.animation))
                        {
                            fighting.0.acting = None;
                            fighting.0.gesture = None;
                        }
                    }
                    fighting.0.force.channel = None;
                    fighting.0.saber.thrown = None;
                    fighting.0.saber.lock = None;
                    fighting.0.saber.lock_until = 0;
                }
            }
            // A creature keeps the flag on its fighter, a door or a
            // placeable on its object state.
            Change::Render { who, enabled } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    fighting.0.hidden = !enabled;
                } else if let Some((_, mut object)) =
                    objects.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    object.state.hidden = !enabled;
                }
            }
            Change::Animate {
                who,
                play: (animation, ms),
                origin,
            } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    // The dead play their death alone.
                    if fighting.0.dead() {
                        continue;
                    }
                    fighting.0.acting = Some(Acting {
                        animation,
                        since: clock.time_ms,
                        ms,
                        origin,
                    });
                } else if let Some(look) = crate::snapshot::look::of_animation(animation)
                    && let Some((_, mut object)) = objects.iter_mut().find(|(id, object)| {
                        id.0.0 == who.0 && object.kind == ObjectKind::Placeable
                    })
                {
                    // A placeable takes the look the animation leaves it in
                    // (`snapshot::look`): the views play its way there.
                    object.state.state = look;
                }
            }
            Change::Struck { who, row } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    crate::script::effects::blows::struck(&mut fighting.0, row, clock.time_ms);
                }
            }
            Change::Walk { who, anew } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    let fighter = &mut fighting.0;
                    // A walk is something else playing: an animation looping
                    // on until then (`u32::MAX`) ends (S7).
                    if fighter.acting.is_some_and(|acting| acting.ms == u32::MAX) {
                        fighter.acting = None;
                    }
                    // Only a distinct new move (`anew: true`) resets the
                    // walker; forced-move retries (`anew: false`) preserve
                    // bump/blocker/stage state so normal and forced moves
                    // share the same escalation.
                    if let Some(walker) = fighter.mind.walker.as_mut() {
                        if anew {
                            walker.begin_anew();
                        } else if walker.stage == 0 {
                            walker.count_bumps_afresh();
                        }
                    }
                }
            }
            Change::Clear { who } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    let fighter = &mut fighting.0;
                    if !fighter.acting.is_some_and(Acting::outlives_a_clear) {
                        fighter.acting = None;
                    }
                    fighter.mind.last_seen = None;
                    fighter.mind.walker = None;
                    // An item's use its action began goes with the queue,
                    // and one asked for but not yet begun.
                    if fighter.pack.ordered {
                        crate::combat::items::break_off(fighter, clock.time_ms);
                    }
                    fighter.pack.queued = None;
                }
            }
            // A door opened by another opens away from it and runs its
            // `OnOpen` with that one its opener: from the next step's
            // scripts, the door open by then. One a script opens itself
            // takes its first way, and runs its `OnOpen` too, its opener
            // itself: Citadel Station's Exchange door is opened by its own
            // `ActionOpenDoor` (`k_drd_death`) and its `OnOpen` (`a_luxa`)
            // begins Slusk's scene.
            Change::Door { door, open, by } => {
                let target = objects
                    .iter()
                    .find(|(id, _)| id.0.0 == door.0)
                    .map(|(_, object)| (object.index, object.state, object.facts.clone()));
                let Some((index, state, facts)) = target else {
                    continue;
                };
                if (state.state != 0) == open {
                    continue;
                }
                // Nor does one broken open (`world::objects`).
                if !open && facts.as_deref().is_some_and(|facts| state.broken(facts)) {
                    continue;
                }
                // A door closes on no one passing through its doorway: it
                // would shut them in its panels (Manaan's Sith base, its wing
                // door behind an apprentice). KOTOR's executable closes it at
                // once (its close looks for no one in the way), so it closes
                // once no one in the doorway is on the move: its own queue
                // asks again (Citadel Station's Exchange door, shut and locked
                // behind Slusk as he walks through it to his desk). Nor does it
                // lock shut across the path of an active mover whose goal is
                // still through it (Peragus's airlock door `TO102PER` during
                // `k_102exit`). One standing still there with nothing left to
                // do does not keep it open: the door closes, and the body is
                // put beside it (`shut_in`), never left inside it. Grenn's
                // officer stops a metre short of his mark outside the Exile's
                // apartment in Residential 082 East, in the doorway, and the
                // apartment's door (`a_grenn_intro`) must close and lock behind
                // Grenn all the same.
                let door_states: std::collections::BTreeMap<u32, crate::snapshot::ObjectState> =
                    if !open {
                        objects
                            .iter()
                            .map(|(_, object)| (object.index, object.state))
                            .collect()
                    } else {
                        std::collections::BTreeMap::new()
                    };
                let passing = !open
                    && players.iter().any(|(id, player)| {
                        let fighter = fighters.iter().find(|(of, _)| of.0 == id.0);
                        let alive = fighter.is_none_or(|(_, fighting)| fighting.0.alive());
                        if !alive {
                            return false;
                        }
                        let [x, y, _] = player.0.velocity;
                        let busy = (scripts.state.actions.get(&id.0.0))
                            .is_some_and(|queue| !queue.is_empty());
                        let in_way = (x != 0.0 || y != 0.0 || busy)
                            && crate::world::in_doorway(
                                &level.0,
                                index,
                                player.0.origin,
                                player.0.maxs_z,
                            );
                        if in_way {
                            return true;
                        }
                        let not_stuck = fighter.is_none_or(|(_, fighting)| {
                            fighting.0.mind.walker.is_none_or(|w| !w.stuck())
                        });
                        not_stuck
                            && scripts.state.goals.get(&id.0.0).is_some_and(|goal| {
                                let target = crate::walk::on_floor_walkmesh_with_rules(
                                    &level.0,
                                    goal.point,
                                    &rulebook.0,
                                );
                                let open_state = |i: u32| {
                                    door_states
                                        .get(&i)
                                        .copied()
                                        .unwrap_or(crate::snapshot::ObjectState::GONE)
                                };
                                let shut_state = |i: u32| {
                                    if i == index {
                                        crate::snapshot::ObjectState {
                                            state: 0,
                                            lock: crate::snapshot::lock::LOCKED,
                                            ..open_state(i)
                                        }
                                    } else {
                                        open_state(i)
                                    }
                                };
                                crate::walk::leads_walkmesh_with_rules(
                                    &level.0,
                                    player.0.origin,
                                    target,
                                    &open_state,
                                    &rulebook.0,
                                ) && !crate::walk::leads_walkmesh_with_rules(
                                    &level.0,
                                    player.0.origin,
                                    target,
                                    &shut_state,
                                    &rulebook.0,
                                )
                            })
                    });
                if !open && passing {
                    let again = script::actions::Queued {
                        action: script::actions::Action::Door { door, open },
                        started_ms: None,
                    };
                    scripts
                        .state
                        .actions
                        .entry(door.0)
                        .or_default()
                        .insert(0, again);
                    continue;
                }
                let Some((_, mut object)) = objects.iter_mut().find(|(id, _)| id.0.0 == door.0)
                else {
                    continue;
                };
                let from = players
                    .iter()
                    .find(|(id, _)| id.0.0 == by.0 && by != door)
                    .map(|(_, player)| scale(player.0.origin, collision::UNIT));
                let facts = area.instances.get(object.index);
                let state = match facts {
                    Some(facts) if open => facts.opening(from),
                    _ => u8::from(open),
                };
                if open {
                    let open_ms = facts.map_or(0, |facts| facts.open_ms);
                    object.state.open_by_other(state, open_ms);
                } else {
                    object.state.state = state;
                    object.state.opening_ms = 0;
                }
                if !open {
                    shut.0 = true;
                }
                if open {
                    let opened = (door.0, script::last::OPENED);
                    scripts.state.last.insert(opened, by.0);
                    if let Some(script) = facts.and_then(|facts| Hook::Open.of(facts)) {
                        scripts.state.pending.push_back(Pending::new(script, door));
                    }
                }
            }
            Change::Lock { door, locked } => {
                if let Some((_, mut object)) = objects.iter_mut().find(|(id, _)| id.0.0 == door.0) {
                    object.state.lock = if locked { lock::LOCKED } else { lock::UNLOCKED };
                }
            }
            Change::Reveal(how) => {
                let chart = level.0.module().and_then(|module| module.map);
                let module = area.place.as_ref().map(|place| place.module.clone());
                if let (Some(chart), Some(module)) = (chart, module) {
                    crate::fog::reveal(
                        std::sync::Arc::make_mut(&mut area.explored),
                        &module,
                        &chart,
                        how,
                    );
                }
            }
            Change::MapPin {
                pin: waypoint,
                enabled,
            } => {
                if let Some((_, mut object)) = objects.iter_mut().find(|(id, object)| {
                    id.0.0 == waypoint.0 && object.kind == ObjectKind::Waypoint
                }) {
                    use crate::snapshot::pin;
                    object.state.state = if enabled { pin::ON } else { pin::OFF };
                }
            }
            Change::Trap { object, bits } => {
                if let Some((_, mut found)) = objects.iter_mut().find(|(id, _)| id.0.0 == object.0)
                {
                    found.state.trap = bits;
                }
            }
            // A companion follows the first seat and fights in the
            // player's faction; one that leaves is on its own again.
            Change::Join { who } | Change::Leave { who } => {
                let joins = matches!(change, Change::Join { .. });
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    join(&mut fighting.0, joins);
                }
                if let Some((.., mut ps)) = sheets
                    .iter_mut()
                    .find(|(id, _, away, _)| !*away && id.0.0 == who.0)
                    && ps.0.flags & crate::combat::sheet::flags::TSL != 0
                {
                    if joins {
                        ps.0.mastery |= crate::combat::sheet::mastery::ELIGIBLE;
                    } else {
                        ps.0.mastery &= !crate::combat::sheet::mastery::ELIGIBLE;
                    }
                }
            }
            Change::Faction { who, faction } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    fighting.0.faction = Some(faction);
                } else if let Some((_, mut object)) =
                    objects.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    object.state.faction = Some(faction);
                }
            }
            Change::Hand { who, ms } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    let until = clock.time_ms + u64::from(ms);
                    fighting.0.force.hand = Some((crate::combat::force::Gesture::Push, until));
                }
            }
            Change::Pay { who, cost } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    crate::combat::effects::charge_with_rules(
                        &mut fighting.0,
                        cost,
                        clock.time_ms,
                        &rulebook.0,
                    );
                }
            }
            Change::Stealth { who, on } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    fighting.0.covert.stealth = on;
                }
            }
            // A conversation began: those it brings, far off, come to it
            // (R1): a player's own its seat's companions no seat drives, a
            // party one every member and the seats' bodies (I30 P7).
            Change::Gather { around, who } => {
                if scripts.state.party.solo {
                    continue;
                }
                let member = |id: &Id, fighting: &Fighting| {
                    let mind = &fighting.0.mind;
                    fighting.0.alive()
                        && match who {
                            script::Gathered::Companions(seat) => {
                                mind.leader == Some(crate::input::Seat(seat))
                                    && mind.driver.is_none()
                                    || avatars.iter().any(|(of, avatar)| {
                                        of.0 == id.0 && avatar.0 == crate::input::Seat(seat)
                                    })
                            }
                            script::Gathered::Everyone => {
                                let seat = avatars.iter().any(|(of, _)| of.0 == id.0);
                                // A seat's body standing in a player's own
                                // conversation stays in it (R5).
                                let elsewhere = (seat || mind.driver.is_some())
                                    && scripts
                                        .state
                                        .talk
                                        .conversations
                                        .iter()
                                        .any(|c| !c.party && c.holds(ObjectId(id.0.0)));
                                (mind.leader.is_some() || seat) && !elsewhere
                            }
                        }
                };
                let mut members: Vec<SimId> = fighters
                    .iter()
                    .filter(|(id, fighting)| member(id, fighting))
                    .map(|(id, _)| id.0)
                    .collect();
                members.sort();
                let door_states: std::collections::BTreeMap<u32, crate::snapshot::ObjectState> =
                    objects
                        .iter()
                        .map(|(_, object)| (object.index, object.state))
                        .collect();
                let door_state = |index: u32| {
                    door_states
                        .get(&index)
                        .copied()
                        .unwrap_or(crate::snapshot::ObjectState::GONE)
                };
                let states = level.0.states(
                    objects
                        .iter()
                        .map(|(_, object)| (object.index, &object.state)),
                );
                crate::world::coop_talk::gather(
                    &level.0,
                    states.as_deref(),
                    &door_state,
                    SimId(around.0),
                    &members,
                    &mut players,
                    &rulebook.0,
                );
            }
            Change::HitPoints { who, hp } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                    && fighting.0.alive()
                {
                    fighting.0.hp = i32::from(hp.max(1)) * script::HUNDREDTHS;
                }
            }
            Change::Levelled { who, before, after } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                    && fighting.0.alive()
                {
                    let fighter = &mut fighting.0;
                    let book = &rulebook.0;
                    let now = |sheet| {
                        crate::combat::effects::sheet_now_with_rules(
                            sheet,
                            fighter,
                            clock.time_ms,
                            book,
                        )
                    };
                    let (before, after) = (now(before), now(after));
                    let gained = i32::from(after.force_points()) - i32::from(before.force_points());
                    fighter.hp = i32::from(after.max_hp) * script::HUNDREDTHS;
                    fighter.fp = (fighter.fp + gained * script::HUNDREDTHS).max(0);
                }
            }
            Change::Whole { who, sheet } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                    && fighting.0.alive()
                {
                    let fighter = &mut fighting.0;
                    let now = crate::combat::effects::sheet_now_with_rules(
                        sheet,
                        fighter,
                        clock.time_ms,
                        &rulebook.0,
                    );
                    fighter.hp = i32::from(now.max_hp) * script::HUNDREDTHS;
                    fighter.fp = i32::from(now.pool()) * script::HUNDREDTHS;
                }
            }
            Change::CancelCombat { who } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    let fighter = &mut fighting.0;
                    fighter.target = None;
                    fighter.combat_until = fighter.combat_until.min(clock.time_ms);
                    fighter.saber.out_until = fighter.saber.out_until.min(clock.time_ms);
                }
            }
            Change::Disengage { who } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    let fighter = &mut fighting.0;
                    fighter.target = None;
                    fighter.combat_until = fighter.combat_until.min(clock.time_ms);
                }
            }
            Change::InCombat { who } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    let fighter = &mut fighting.0;
                    fighter.combat_until = fighter
                        .combat_until
                        .max(clock.time_ms + rulebook.0.combat.timing.combat_ms);
                }
            }
            // TSL's fake combat: taken only out of a real fight, held until
            // a script lets go; let go only while it fakes.
            Change::FakeCombat { who, on } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    let fighter = &mut fighting.0;
                    let real = fighter.combat_until > clock.time_ms;
                    if on && !real {
                        if !matches!(fighter.sheath, Sheath::Lit | Sheath::Drawn) {
                            fighter.sheath = Sheath::Fight;
                        }
                        fighter.fake_until = crate::combat::fighter::HELD;
                    } else if !on && fighter.faking(clock.time_ms) {
                        fighter.fake_until = 0;
                    }
                }
            }
            // The weapon flourished (TSL's `CreatureFlourishWeapon`), once a
            // second at most, not by one fallen: out (a holstered one too),
            // in fake combat for `COMBAT_MS` unless it fights for real, so a
            // lightsaber lights with its style's draw flourish (`move_body`'s
            // `draws`). [verify] the executable's own flourish clip (10158)
            // on a blade already lit.
            Change::Flourish { who } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    let fighter = &mut fighting.0;
                    let now = clock.time_ms;
                    if fighter.alive() && fighter.flourish_ready <= now {
                        fighter.flourish_ready = now + rulebook.0.world.timings.flourish_ms;
                        if !matches!(fighter.sheath, Sheath::Lit | Sheath::Drawn) {
                            fighter.sheath = Sheath::Fight;
                        }
                        if fighter.combat_until <= now {
                            fighter.fake_until = fighter
                                .fake_until
                                .max(now + rulebook.0.combat.timing.combat_ms);
                        }
                    }
                }
            }
            Change::SaberPower { who, on, held } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                    && fighting.0.alive()
                {
                    fighting.0.saber.on = on;
                    fighting.0.sheath = if held { Sheath::Lit } else { Sheath::Fight };
                }
            }
            Change::HoldWeapon { who } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                    && fighting.0.alive()
                {
                    fighting.0.sheath = Sheath::Lit;
                }
            }
            Change::Destroy { who, ms, going } => {
                if let Some((entity, _)) = entities.iter().find(|(_, id)| id.0.0 == who.0)
                    && destroys
                        .get(&who.0)
                        .is_none_or(|(_, soonest, _)| ms < *soonest)
                {
                    destroys.insert(who.0, (entity, ms, going));
                }
            }
            // The sheet rides in the snapshot from now on (a creature's
            // module sheet no longer says what it wears).
            Change::Sheet { who, sheet } => {
                if let Some((entity, _)) = entities.iter().find(|(_, id)| id.0.0 == who.0) {
                    commands.entity(entity).insert(PlayerSheet(sheet));
                }
            }
            Change::DropCharge { who } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                    && fighting.0.last_command.buttons & crate::input::buttons::GRENADE != 0
                {
                    fighting.0.pack.charge_off = true;
                    fighting.0.pack.charging_from = None;
                }
            }
            Change::UseItem { who, row } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    fighting.0.pack.queued = Some(row);
                }
            }
            Change::ItemCast { who, row } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    fighting.0.pack.last = (row, clock.time_ms);
                }
            }
            Change::Swapped { who } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                    && fighting.0.combat_until > clock.time_ms
                {
                    let fighter = &mut fighting.0;
                    fighter.weapon_wait_ms = fighter.weapon_wait_ms.max(0) + crate::combat::SWAP_MS;
                }
            }
            // The hold on a changed feat line was for the weapon put away.
            Change::WeaponSetsSwitched { who } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    fighting.0.mind.feat_at = 0;
                }
            }
            Change::Usable { who, sheet, used } => {
                if let Some((entity, _)) = entities.iter().find(|(_, id)| id.0.0 == who.0) {
                    commands.entity(entity).insert(PlayerSheet(sheet));
                }
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    fighting.0.pack.used = used;
                }
            }
            Change::Look { who, look } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    fighting.0.look = look;
                }
            }
            Change::Place { object, to } => {
                if let Some((_, mut at)) = placed.iter_mut().find(|(id, _)| id.0.0 == object.0) {
                    at.0 = to;
                }
            }
            // Out of stealth without a word (`SetActivity`'s, as a
            // conversation begins).
            Change::Unstealth { who } => {
                if let Some((_, mut fighting)) = fighters.iter_mut().find(|(id, _)| id.0.0 == who.0)
                {
                    fighting.0.covert.stealth = false;
                }
            }
            // What a script did to the protagonist of a multi-PC session,
            // given to every guest's character, those parked too.
            Change::MirrorAlignment { good_evil } => {
                for (_, slot, _, mut sheet) in &mut sheets {
                    if pc_roster.on && slot.is_some_and(|s| s.0 > 0) {
                        sheet.0.good_evil = good_evil;
                    }
                }
            }
            Change::MirrorFeat { feat } => {
                for (_, slot, _, mut sheet) in &mut sheets {
                    if pc_roster.on
                        && slot.is_some_and(|s| s.0 > 0)
                        && !sheet.0.feats.has(feat)
                        && feat < crate::combat::sheet::Feats::ROWS
                    {
                        sheet.0.feats.insert(feat);
                        let levels = sheet.0.level;
                        crate::combat::passive::learn(&mut sheet.0, feat, levels);
                    }
                }
            }
            Change::MirrorSpell { row } => {
                for (_, slot, _, mut sheet) in &mut sheets {
                    if pc_roster.on
                        && slot.is_some_and(|s| s.0 > 0)
                        && row < crate::combat::sheet::Powers::ROWS
                    {
                        sheet.0.powers.insert(row);
                    }
                }
            }
            Change::PcTierUnlock => {
                for entry in &mut pc_roster.entries {
                    entry.pending_tier = entry.pending_tier.saturating_add(1);
                }
            }
            Change::ConsumePcTier { slot } => {
                if let Some(entry) = pc_roster.entries.iter_mut().find(|e| e.slot == slot) {
                    entry.pending_tier = entry.pending_tier.saturating_sub(1);
                }
            }
            Change::MirrorPcGear { saber, robe } => {
                if let Some(library) = level.0.scripts() {
                    let copies = pc_roster.entries.len();
                    crate::script::items::grant_mirrored_pc_gear(
                        &mut scripts.state,
                        library.items(),
                        saber,
                        robe,
                        copies,
                    );
                }
            }
            Change::MirrorMove { to, yaw } => {
                if pc_roster.on && scripts.state.party.forfeit == 0 {
                    let space = |id: u32| {
                        let own = objects
                            .iter()
                            .find(|(of, _)| of.0.0 == id)
                            .and_then(|(_, object)| object.facts.as_ref())
                            .map_or(0.0, |facts| facts.personal_space);
                        crate::world::strikes::humanoid_space(own) / collision::UNIT
                    };
                    let alive = |id: SimId| {
                        fighters
                            .iter()
                            .any(|(of, fighting)| of.0 == id && fighting.0.alive())
                    };
                    let mine = crate::world::strikes::humanoid_space(0.0) / collision::UNIT;
                    let states = level.0.states(
                        objects
                            .iter()
                            .map(|(_, object)| (object.index, &object.state)),
                    );
                    let mut guest_ids: Vec<SimId> = sheets
                        .iter()
                        .filter(|(_, slot, away, _)| slot.is_some_and(|s| s.0 > 0) && !*away)
                        .map(|(id, ..)| id.0)
                        .collect();
                    // Each guest's spot keeps clear of the spots found before
                    // it, so the guests go in `SimId` order: a restore does not
                    // keep the ECS's storage order.
                    guest_ids.sort_unstable();
                    let avoid_triggers: Vec<&crate::module::ObjectData> = level
                        .0
                        .placed()
                        .iter()
                        .map(Arc::as_ref)
                        .filter(|obj| {
                            obj.kind == ObjectKind::Trigger
                                && obj.exit().is_none()
                                && obj.scripts.iter().any(|(h, s)| {
                                    h.eq_ignore_ascii_case("ScriptOnEnter") && !s.is_empty()
                                })
                                && !level.0.in_trigger(obj, to)
                        })
                        .collect();
                    let object_states: std::collections::BTreeMap<
                        u32,
                        crate::snapshot::ObjectState,
                    > = objects
                        .iter()
                        .filter(|(id, _)| !destroyed_now.contains(&id.0.0))
                        .map(|(_, object)| (object.index, object.state))
                        .collect();
                    let state_of = |index: u32| {
                        object_states
                            .get(&index)
                            .copied()
                            .unwrap_or(crate::snapshot::ObjectState::GONE)
                    };
                    let protag_origin = sheets
                        .iter()
                        .find(|(_, slot, ..)| slot.is_some_and(|s| s.0 == 0))
                        .and_then(|(id, ..)| {
                            players
                                .iter()
                                .find(|(pid, _)| pid.0 == id.0)
                                .map(|(_, p)| p.0.origin)
                        });
                    let guest_reachable = |origin: [f32; 3]| {
                        let pos = origin.map(|v| v * collision::UNIT);
                        avoid_triggers.iter().all(|t| !level.0.in_trigger(t, pos))
                            && protag_origin.is_none_or(|anchor| {
                                crate::walk::leads_with_rules(
                                    &level.0,
                                    origin,
                                    anchor,
                                    &state_of,
                                    &rulebook.0,
                                )
                            })
                    };
                    for guest_id in guest_ids {
                        let taken: Vec<([f32; 3], f32)> = players
                            .iter()
                            .filter(|(id, _)| {
                                id.0 != guest_id && alive(id.0) && !destroyed_now.contains(&id.0.0)
                            })
                            .map(|(id, player)| (player.0.origin, mine + space(id.0.0)))
                            .collect();
                        let guest_spot = level.0.with(states.as_deref(), |world| {
                            crate::install::jump_place_reachable(
                                &level.0,
                                world,
                                to,
                                &taken,
                                (mine * collision::UNIT, crate::install::PARTY),
                                &guest_reachable,
                            )
                        });
                        if let Some(spot) = guest_spot
                            && let Some((_, mut guest_player)) =
                                players.iter_mut().find(|(id, _)| id.0 == guest_id)
                        {
                            let ps = &mut guest_player.0;
                            ps.origin = spot;
                            ps.velocity = [0.0; 3];
                            ps.face(yaw);
                        }
                    }
                }
            }
        }
    }
    // A gesture played once ends when it has played out, and every gesture
    // of a conversation ends with it: the body goes back to what the
    // gesture went over (`combat::gesture`).
    for (_, mut fighting) in &mut fighters {
        let Some(gesture) = fighting.0.gesture else {
            continue;
        };
        let over = !(scripts.state.talk.conversations.iter()).any(|c| c.id == gesture.talk);
        let acting = fighting.0.acting;
        if over
            || !gesture.shows(acting)
            || !acting.is_some_and(|acting| acting.playing(clock.time_ms))
        {
            fighting.0.end_gesture(over);
        }
    }
    // Out of the world after `ms`, drawn going; one going sooner already
    // keeps its way (the first destroy event taken), as does a body
    // already fading out (its fade goes on to its end).
    for (entity, ms, going) in destroys.into_values() {
        if lives
            .get(entity)
            .is_ok_and(|life| life.left_ms <= ms || matches!(life.going, Some(Going::Fades(_))))
        {
            continue;
        }
        commands.entity(entity).insert(crate::world::Lifetime {
            left_ms: ms.max(1),
            going,
        });
    }
}

/// A companion follows the first seat in the player's faction; one that
/// leaves is on its own again.
pub fn join(fighter: &mut crate::combat::Fighter, joins: bool) {
    fighter.mind.leader = joins.then_some(crate::world::LEADER_SEAT);
    fighter.faction = script::joined(fighter.faction, joins);
}
