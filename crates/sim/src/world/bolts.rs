//! Bolts in flight, grenades lobbed and their blasts.

use super::*;

/// Bolts in id order: each traced from where it was a step ago to where it
/// is, against the level, the living bodies its owner's shots meet
/// (`Targets`) but the owner's own, and the tick's saber boxes
/// (`sabers::Blades`); a body it meets is hit, a wall stops it, and it goes
/// unseen when its life is out. A bolt that starts inside something is
/// traced again where it stands, to learn what it is in (JA's
/// `G_RunMissile`): a body it is in is hit. On the authority a lightsaber
/// may turn it first (`sabers::bolt_block`: absorbed, or sent on as its
/// blocker's), on its holder's body by state or on the blade itself. A bolt
/// a remote player could block meets its body and is held there for its
/// grace (`missiles::Held`, C19): turned by a late block, or landing when
/// the hold ends. A bolt of a body a player controls also meets the
/// bashable placeables and the mines the party has found
/// (`traps::shootable`). A mine it meets stops it, and the authority
/// records the mine in `traps::Shot` for the scripts' step.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn fly(
    clock: Res<Clock>,
    level: Res<Static>,
    inputs: Res<Inputs>,
    (blades, rules, scene, talking, rulebook): (
        Res<sabers::Blades>,
        Res<super::Rules>,
        Res<super::scene::Held>,
        Res<super::Talking>,
        Res<super::RuleBookRes>,
    ),
    mut streams: ResMut<Streams>,
    (mut hits, mut battering, mut shot): (
        ResMut<Hits>,
        ResMut<objects::Battering>,
        ResMut<traps::Shot>,
    ),
    mut scripts: ResMut<scripts::Scripts>,
    mut casts: ResMut<scripts::Casts>,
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
    let states = door_states(&level.0, &objects);
    let shots = sides_of(
        &level.0,
        &scripts,
        actors
            .iter()
            .map(|(id, avatar, object, sheet, _, fighting)| {
                (id.0, avatar, object, sheet, fighting)
            }),
    );
    let targets = Targets::of(
        level.0.friendly_fire,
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
    // Whether a seat plays each, in the same order: its bolts break what a
    // player's do, and its blade turns bolts as a player's.
    let lent = super::lent(&scripts.state.party);
    let played: Vec<bool> = actors
        .iter()
        .map(|(id, avatar, ..)| super::played(id.0, *avatar, lent))
        .collect();
    // The living's bodies, what a blast reaches.
    let chests: Vec<Reached> = actors
        .iter()
        .filter(|(.., fighting)| fighting.0.alive())
        .map(|(id, _, object, _, player, _)| Reached::body(id.0, &player.0, object_bulk(*object)))
        .collect();
    // The placeables that may be bashed, as a player's own bolt meets them:
    // their bodies, as a fist does (a footlocker has no brushes to stop a
    // shot: TSL's prologue's, K1's). A door's brushes stop a shot already;
    // a companion's bolts fly at its foes past them, as before.
    let bashable = objects::bodies(
        placed
            .iter()
            .filter(|(_, object)| object.kind == ObjectKind::Placeable),
        objects::Regard::of(&level.0, &scripts.state),
    );
    // The mines a player's own bolt sets off (`traps::shootable`): their
    // boxes (`traps::shot_box`) by id, in id order. Other bolts fly through.
    let mines =
        traps::shootable_bodies_with_rules(&level.0, &scripts.state, mines.iter(), rulebook);
    let mut bolts: Vec<_> = bolts.iter_mut().collect();
    bolts.sort_by_key(|(_, id, _)| id.0);
    for (entity, _, mut bolt) in bolts {
        let bolt = &mut bolt.0;
        if bolt.lob.is_some() {
            let burst = lob(
                &level.0,
                states.as_deref(),
                bolt,
                &shots.met(bolt.owner, targets.met_by(bolt.owner)),
                now,
                clock.msec,
                rulebook,
            );
            if let Some((at, struck)) = burst {
                // A grenade whose row has an impact script (`k_sup_grenade`)
                // is cast where it bursts, its script deciding whom it
                // catches and what it does to them; else the native blast.
                let row = bolt.lob.map(|lob| lob.row);
                let scripted = row.filter(|row| {
                    level
                        .0
                        .scripts()
                        .is_some_and(|library| library.impact(*row).is_some())
                });
                // What may be bashed is caught by any blast (`objects`), its
                // body's middle: KOTOR's grenade script asks for creatures
                // alone.
                let bashed: Vec<Reached> =
                    objects::bodies(placed.iter(), objects::Regard::of(&level.0, &scripts.state))
                        .iter()
                        .map(|body| {
                            Reached::point(SimId(body.entity & !BODY), objects::middle(body))
                        })
                        .collect();
                let states = states.as_deref();
                match scripted {
                    Some(row) if authority => {
                        casts.0.push(crate::script::Cast {
                            caster: script_ncs::vm::ObjectId(bolt.owner.0),
                            row,
                            // A launched shot's target is the body it met
                            // (`k_sup_grenade`'s rockets and darts strike
                            // it); a thrown grenade's, none.
                            target: struck
                                .filter(|_| grenades::homing(row))
                                .map_or(script_ncs::vm::ObjectId::INVALID, |id| {
                                    script_ncs::vm::ObjectId(id.0)
                                }),
                            at: scale(at, UNIT),
                            caught: caught_by_blast(&level.0, states, &chests, at, rulebook)
                                .into_iter()
                                .map(|(id, _)| script_ncs::vm::ObjectId(id.0))
                                .collect(),
                            rolled: Vec::new(),
                            from_item: true,
                            area_effect: None,
                        });
                        blast(&level.0, states, &bashed, bolt, at, &mut hits.0, rulebook);
                    }
                    Some(_) => {}
                    None => {
                        let caught: Vec<Reached> = chests.iter().chain(&bashed).copied().collect();
                        blast(&level.0, states, &caught, bolt, at, &mut hits.0, rulebook);
                    }
                }
                commands.entity(entity).despawn();
            }
            continue;
        }
        if let Some(hold) = bolt.held {
            // Held for its target's grace: turned by a late block, or lands.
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
                inputs.0.get(avatar.0).is_some()
                    && grace::saw_before(
                        clock.tick,
                        inputs.0.view_lag(avatar.0),
                        clock.msec,
                        hold.tick,
                    )
            });
            // Its target's rules: JA's in a scene (`saber_rules`).
            let rules = scene.saber_rules(&talking.0, hold.target, rules.0);
            let fate = saw
                .then(|| {
                    sabers::bolt_block_with_rules(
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
        // The bodies it may hit and the hostile saber boxes that may turn it
        // (rulebook 5.6), plus bashable placeables and shootable mines for a
        // player's bolt.
        let creatures = shots.met(bolt.owner, targets.met_by(bolt.owner));
        let player = find(bolt.owner).is_some_and(|at| played[at]);
        let bodies = firing::shot_targets(
            &creatures,
            Some(&blades),
            (&targets, &shots),
            bolt.owner,
            (player, bolt.scripted),
            &bashable,
            &mines,
        );
        let trace = |to: [f32; 3]| {
            level.0.with(states.as_deref(), |world| {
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
        // A script's shot is the script's: no blade turns it, and it lands
        // only its blow, on its target.
        if bolt.scripted {
            let body = met
                .entity
                .filter(|entity| entity & (BODY | sabers::SABER) == BODY);
            if let Some(entity_hit) = body.filter(|_| authority)
                && let Some((hit, row)) = scripted_hit(
                    &mut scripts.state.strikes,
                    bolt,
                    SimId(entity_hit & !BODY),
                    at,
                )
            {
                if let Some(at_target) = find(hit.target) {
                    crate::script::effects::blows::struck(&mut actors[at_target].5.0, row, now);
                }
                hits.0.push(hit);
            }
            commands.entity(entity).despawn();
            continue;
        }
        // A mine met: the authority records it, and the mine goes off in the
        // scripts' step (`traps::shot`). The bolt is spent either way.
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
            let on_blade = entity_hit & sabers::SABER != 0;
            let target = SimId(entity_hit & !(BODY | sabers::SABER));
            // Under the Advanced rules a bolt no blade turns lands on the
            // body behind it; under JA's a blade that turns nothing stops it.
            let mut lands_through_blade = false;
            // A saber may turn it: the server's call (C20).
            if authority && let Some(at_target) = find(target) {
                let shooter = find(bolt.owner).map(|by| origins[by].1);
                let penalty = find(bolt.owner).map_or(0, |by| {
                    precise(sheet_of(actors[by].3, actors[by].2), bolt, rulebook)
                });
                let (_, avatar, object, sheet, player, fighting) = &mut actors[at_target];
                let sheet = sheet_of(*sheet, *object);
                let rules = scene.saber_rules(&talking.0, target, rules.0);
                // A blade whose holder cannot defend itself (stunned, held
                // or knocked down) stops nothing: the bolt lands on the body
                // under either rule set.
                // An NPC that turned many bolts lately may let this one
                // through, onto its body, under either rule set.
                let npc = !played[at_target];
                let rng = &mut streams.authority;
                let overwhelmed = npc
                    && sabers::overwhelmed_with_rules(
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
                        sabers::bolt_block_with_rules(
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
                            sabers::creature_fate_with_rules(fate, &sheet, rng, rulebook)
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
                // On the body of a remote player who could block it: held
                // there for its grace.
                let wait = avatar.map_or(0, |avatar| {
                    grace::wait(inputs.0.view_lag(avatar.0), clock.msec)
                });
                if !on_blade
                    && wait > 0
                    && sabers::could_turn_with_rules(
                        rules,
                        &fighting.0,
                        &sheet,
                        bolt,
                        now,
                        rulebook,
                    )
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

/// What the shooter with `sheet` takes off the deflection bonus of whoever
/// tries to turn its `bolt`: its Precise Shot's (`passive::deflect_penalty`).
fn precise(sheet: Sheet, bolt: &Missile, book: &rules::RuleBook) -> i8 {
    crate::combat::passive::deflect_penalty_with_rules(&sheet.feats, &bolt.weapon, book)
}

/// `bolt` turned at `at` by `blocker` at `now` (`sabers::bolt_block`'s
/// fate): sent on as the blocker's; whether it is gone (absorbed).
pub(super) fn turn(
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

/// `bolt`'s hit on `target` at `at`, along its flight.
pub(super) fn bolt_hit(bolt: &Missile, target: SimId, at: [f32; 3]) -> Hit {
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

/// A script's shot `bolt` meeting `target` at `at`: the blow its script
/// decided its owner lands on it (`CutsceneAttack`'s hit), taken from those
/// waiting, landed now as the script's damage from the shot's weapon, with
/// the row its target answers with; none for anyone else, a miss, or a
/// blow landed already.
pub(super) fn scripted_hit(
    strikes: &mut Vec<crate::script::effects::Strike>,
    bolt: &Missile,
    target: SimId,
    at: [f32; 3],
) -> Option<(Hit, u16)> {
    let index = strikes.iter().position(|strike| {
        strike.by.0 == bolt.owner.0 && strike.target.0 == target.0 && strike.landed
    })?;
    let strike = strikes.remove(index);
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

/// What `bolt` strikes with: its weapon's attack.
pub(super) fn bolt_source(bolt: &Missile) -> Source {
    Source::Weapon {
        weapon: bolt.weapon,
        cadence_ms: bolt.cadence_ms,
        share: bolt.share,
        area: false,
        second: None,
        sure: false,
    }
}

/// A grenade's step (`combat::grenades`): traced from where it was to
/// where it is against the level and the bodies its owner's shots meet; a
/// body bursts it there, a surface bounces it (or it comes to rest; a
/// homing one, `grenades::homing`, bursts there too), and its fuse's end
/// bursts it where it is. Where it bursts, if it does, and the body it met.
pub(super) fn lob(
    level: &Level,
    states: Option<&[u8]>,
    bolt: &mut Missile,
    bodies: &[Body],
    now: u64,
    msec: u32,
    book: &rules::RuleBook,
) -> Option<([f32; 3], Option<SimId>)> {
    let resting = bolt.lob.is_some_and(|lob| lob.resting);
    // A scene's flies to where it was thrown, as KOTOR's projectile moves to
    // its position on a timer (`CSWCProjectile::MoveProjectileToPosition`
    // traces nothing); a fight's bounces.
    if !resting && !bolt.scripted {
        let (from, to) = (bolt.at(now - u64::from(msec)), bolt.at(now));
        let half = bolt.half_size * UNIT;
        let extents = Extents {
            mins: [-half; 3],
            maxs: [half; 3],
        };
        let met = level.with(states, |world| {
            Bodies::new(world, bodies)
                .skipping(bolt.owner.0 | BODY)
                .trace(scale(from, UNIT), scale(to, UNIT), &extents, SHOT)
        });
        let at = scale(met.end, 1.0 / UNIT);
        if let Some(entity) = met.entity.filter(|entity| entity & BODY != 0) {
            // It bursts where the body stands, as KOTOR's grenade thrown at
            // a creature goes off at the creature's location. A rancor's box
            // is 14.5 m across, so a burst on its face would be farther than
            // the blast's 4 m from the rancor.
            let at = bodies
                .iter()
                .find(|body| body.entity == entity)
                .map_or(at, |body| {
                    let middle = |axis: usize| (body.min[axis] + body.max[axis]) * 0.5;
                    scale([middle(0), middle(1), body.min[2]], 1.0 / UNIT)
                });
            return Some((at, Some(SimId(entity & !BODY))));
        }
        let homing = bolt.lob.is_some_and(|lob| grenades::homing(lob.row));
        if met.hit() && homing {
            return Some((at, None));
        }
        if met.hit() {
            // Off the surface a little, so the next trace starts clear.
            let normal = met.plane.normal;
            let bounced = grenades::bounce_with_rules(bolt.velocity_at(now), normal, book);
            bolt.base = math::mad(at, 0.25, normal);
            bolt.from_ms = now;
            bolt.velocity = bounced.unwrap_or([0.0; 3]);
            if let (None, Some(lob)) = (bounced, bolt.lob.as_mut()) {
                lob.resting = true;
            }
        }
    }
    (now >= bolt.until_ms).then(|| (bolt.at(now), None))
}

/// What a blast may reach of one thing (units): its chest, what the blast
/// must see and pushes away, and the height of its body's bottom. The blast
/// reaches it when any point straight down from the chest to that bottom is
/// within the radius. KOTOR's grenade script measures from the burst to a
/// creature's location on the ground, so a rancor whose chest is 3.8 m up
/// is caught by a grenade at its feet.
#[derive(Debug, Clone, Copy)]
pub(super) struct Reached {
    pub id: SimId,
    pub chest: [f32; 3],
    pub bottom: f32,
}

impl Reached {
    /// A creature's body (`mind::chest_of`): from its soles, or the bottom
    /// of its model's box (a hovering droid's), up to its chest.
    pub fn body(id: SimId, player: &MotionState, bulk: Option<&crate::module::Bulk>) -> Reached {
        let chest = mind::chest_of(player, bulk);
        let soles = player.origin[2] + motion::SOLE_Z;
        let bottom = soles + bulk.map_or(0.0, |bulk| bulk.min[2] / UNIT);
        Reached {
            id,
            chest,
            bottom: bottom.min(chest[2]),
        }
    }

    /// A thing reached at one point (a placeable's middle).
    pub fn point(id: SimId, at: [f32; 3]) -> Reached {
        Reached {
            id,
            chest: at,
            bottom: at[2],
        }
    }
}

/// Whom a grenade bursting at `at` (units) reaches: each one in `reached`
/// within its radius (`Reached`) whose chest it sees with nothing solid
/// between (the thrower too: the friendly-fire rule decides), and the way
/// from the burst to its chest.
pub(super) fn caught_by_blast(
    level: &Level,
    states: Option<&[u8]>,
    reached: &[Reached],
    at: [f32; 3],
    book: &rules::RuleBook,
) -> Vec<(SimId, [f32; 3])> {
    // From a little above where it lies, so a floor does not hide it.
    let centre = [at[0], at[1], at[2] + 8.0];
    let radius = book.grenades.blast.radius_m / collision::UNIT;
    reached
        .iter()
        .filter_map(
            |&Reached {
                 id: target,
                 chest,
                 bottom,
             }| {
                let nearest = [chest[0], chest[1], centre[2].clamp(bottom, chest[2])];
                if math::length(math::sub(nearest, centre)) > radius {
                    return None;
                }
                let mut away = math::sub(chest, centre);
                let clear = level.with(states, |world| {
                    world
                        .trace(
                            scale(centre, UNIT),
                            scale(chest, UNIT),
                            &Extents::POINT,
                            Contents::SOLID,
                        )
                        .fraction
                        >= 1.0
                });
                math::normalize(&mut away);
                clear.then_some((target, away))
            },
        )
        .collect()
}

/// A grenade's blast at `at`: a hit on every one `caught_by_blast` finds,
/// pushing it away from the burst.
pub(super) fn blast(
    level: &Level,
    states: Option<&[u8]>,
    reached: &[Reached],
    bolt: &Missile,
    at: [f32; 3],
    hits: &mut Vec<Hit>,
    book: &rules::RuleBook,
) {
    let Some(lob) = bolt.lob else {
        return;
    };
    for (target, direction) in caught_by_blast(level, states, reached, at, book) {
        hits.push(Hit {
            attacker: bolt.owner,
            target,
            source: Source::Blast { row: lob.row },
            point: None,
            direction: Some(direction),
        });
    }
}
