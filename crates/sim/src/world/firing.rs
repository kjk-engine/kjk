//! Weapons fired in the characters' move order, and the targets and sides
//! a shot meets.

use super::*;
use crate::combat::bloom;
use crate::input::holds;

/// Weapons, in the characters' move order: each ranged weapon's cadence
/// (`weapons::cadence`) with its trigger; a shot leaves the muzzle as
/// bolts (entities) or, for a hitscan, strikes at once. A creature's
/// trigger is its mind's, which runs on the authority only, so prediction
/// fires the players' weapons alone. Spread comes from a hash of the tick,
/// the shooter and the shard (`SimRng::new` as the hash), not a stream: a
/// predicted shot spreads as the authority's does, whoever else fired.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn fire(
    clock: Res<Clock>,
    level: Res<Static>,
    blades: Res<sabers::Blades>,
    inputs: Res<Inputs>,
    history: Res<history::History>,
    sent: Res<TorsoSent>,
    mut next_id: ResMut<NextId>,
    (mut hits, mut battering, mut shot_traps): (
        ResMut<Hits>,
        ResMut<objects::Battering>,
        ResMut<traps::Shot>,
    ),
    mut heals: ResMut<Heals>,
    (scripts, scene, talking, rules, rulebook): (
        Res<scripts::Scripts>,
        Res<super::scene::Held>,
        Res<super::Talking>,
        Res<super::Rules>,
        Res<super::RuleBookRes>,
    ),
    (mut casts, mut spent): (ResMut<scripts::Casts>, ResMut<scripts::Spent>),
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
    let states = door_states(&level.0, &objects);
    let lent = super::lent(&scripts.state.party);
    // The step's spent items were cleared before this stage, whether the
    // game's own combat runs or a `[sim]` mod replaces it
    // (`modes::pre_combat_reset`).
    // An item whose row has an impact script is cast, its script doing what
    // it does (`combat::items::press`).
    let scripted = |row: u16| {
        level
            .0
            .scripts()
            .is_some_and(|library| library.impact(row).is_some())
    };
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
    let bashable = objects::bodies(
        placed
            .iter()
            .filter(|(_, object)| object.kind == crate::module::ObjectKind::Placeable),
        objects::Regard::of(&level.0, &scripts.state),
    );
    let mines =
        traps::shootable_bodies_with_rules(&level.0, &scripts.state, mines.iter(), rulebook);
    // Each living character's side and place, for a squad stim's reach.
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
        if clock.reason == StepReason::Predict && !super::played(id.0, avatar, lent) {
            continue;
        }
        let fighter = &mut fighting.0;
        // A grip's victim cannot fire (JA's crippled), nor can the stunned,
        // nor a hand held out (JA's hand extends), nor anyone changing
        // weapons or knocked down (the weapon step keeps the timer then).
        let force = &fighter.force;
        // Held (a grip's choke, a stun) or knocked down.
        let stopped =
            force.gripped_by.is_some() || force.stunned(clock.time_ms) || fighter.saber.floored();
        if stopped || force.hand_out(clock.time_ms) || fighter.saber.change != Change::None {
            // Its buttons' edges still move on: a press meanwhile is a
            // press after.
            let held = fighter.last_command.buttons;
            fighter.shooting.interrupt();
            fighter.shooting.alt_held = fighter.last_command.holds & holds::FEAT != 0;
            fighter.pack.hold(held);
            fighter.pack.charging_from = None;
            // An item's use with it (KOTOR's stun or knockdown ends the
            // action under way). A weapon change or a power waits for the
            // use (`Pack::busy`): one met here (a script's hand) holds it,
            // and it lands once that is over.
            if stopped {
                items::break_off(fighter, clock.time_ms);
            }
            continue;
        }
        // The bar's size is the sheet's own (`Sheet::pool`), whatever runs
        // on it; the rest reads what runs on it.
        let base = sheet_of(sheet, object);
        let sheet = effects::sheet_now_with_rules(base, fighter, clock.time_ms, rulebook);
        // An item: its use begun on a press (spent then) or from its
        // action (`Pack::queued`, spent as it lands), landing at its
        // end; the weapon waits for it.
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
        // The item leaves its holder's goods as a button's use begins, or
        // as an action's lands (`item_uses::spend`).
        if let Some(row) = row.filter(|_| authority) {
            spent.0.push((id.0, row));
        }
        if let Some(row) = cast.filter(|_| authority) {
            casts.0.push(crate::script::Cast {
                caster: script_ncs::vm::ObjectId(id.0.0),
                row,
                target: script_ncs::vm::ObjectId(id.0.0),
                at: player.0.origin.map(|axis| axis * UNIT),
                caught: Vec::new(),
                rolled: Vec::new(),
                from_item: true,
                area_effect: None,
            });
        }
        // A squad stim heals its user's side nearby (the party, or its
        // faction).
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
            // A gun's timer runs on while an item is used (a blade's runs
            // in its own step), so it is ready when the use lands.
            if !used && held_with_rules(&sheet, fighter, rulebook).delivery.ranged() {
                weapons::count_down(&mut fighter.weapon_wait_ms, clock.msec);
            }
            fighter.shooting.lower();
            continue;
        }
        // A grenade: charged while its button is held, thrown on release,
        // whatever is in hand.
        let throwing = fighter.alive() && fighter.last_command.buttons & buttons::GRENADE != 0;
        // A talent's throw (its row queued, `Pack::queued`) while a
        // conversation holds the world is a scene's. A fight's, `k_ai_master`'s
        // talents too, is any grenade.
        let scene_throw = scene.world && fighter.pack.queued.is_some();
        // A wrist launcher worn fires grenades, rockets and darts; without
        // one, rockets and darts stay carried.
        let launcher = sheet.gear.has(gear::traits::WRIST_LAUNCHER);
        let usable = grenades::usable(&sheet.items, launcher);
        // A grenade readied (`ready_grenades`) is put away once the
        // character has none left to throw.
        let readied = fighter.pack.readied == items::Readied::On;
        if readied
            && fighter.pack.charging_from.is_none()
            && fighter
                .pack
                .next(&usable, |u| u == items::Use::Grenade)
                .is_none()
        {
            stow_grenade(fighter, items::Readied::Off, false);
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
            // A readied grenade is thrown once: the character draws its
            // weapon again after the throw.
            if readied {
                stow_grenade(fighter, items::Readied::Off, false);
            }
            let throw_rules = &rulebook.grenades.throw;
            let fuse_ms_rule = rulebook.grenades.flight.fuse_ms;
            fighter.weapon_wait_ms = fighter.weapon_wait_ms.max(0) + throw_rules.refire_ms;
            fighter.combat_until = clock.time_ms + rulebook.combat.timing.combat_ms;
            fighter.covert.attacked(clock.time_ms);
            fighter.force.tricked = 0;
            motion::react(
                &mut player.0,
                &level.0.anims,
                motion::Anim::BOTH_ATTACK3,
                true,
            );
            let ps = &player.0;
            let (forward, ..) = math::angle_vectors(ps.view);
            let base = muzzle(ps, throw_rules.muzzle);
            let row = if launcher {
                grenades::launched(carried.row)
            } else {
                carried.row
            };
            // A launched shot (`grenades::homing`) flies straight at what lies
            // along the aim, at the speed for its distance, bursting on what
            // it meets or where its reach ends. A scene's lob bursts as it
            // lands (`Missile::scripted`); any other on its fuse.
            // The row fired is the one its use shows (`Pack::last`).
            fighter.pack.last.0 = row;
            let homing = grenades::homing(row);
            let (velocity, fuse_ms) = if homing {
                let launch_reach = rulebook.grenades.launched.reach_m / UNIT;
                let end = math::mad(base, launch_reach, forward);
                let bodies = shots.met(id.0, targets.met_by(id.0));
                let met = level.0.with(states.as_deref(), |world| {
                    Bodies::new(world, &bodies).skipping(id.0.0 | BODY).trace(
                        scale(base, UNIT),
                        scale(end, UNIT),
                        &Extents::POINT,
                        SHOT,
                    )
                });
                let speed =
                    grenades::homing_speed_with_rules(launch_reach * met.fraction, rulebook);
                let reach_ms = (launch_reach / speed * 1000.0) as u64;
                (scale(forward, speed), reach_ms)
            } else {
                let mut velocity = scale(forward, throw_rules.speed * strength);
                velocity[2] += throw_rules.lift;
                let fuse_ms = if scene_throw {
                    let drop = base[2] - (ps.origin[2] + motion::SOLE_Z) - throw_rules.half_size;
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
        // The grenade button takes over from the trigger: a gun's timer
        // runs out (a blade's runs in its own step) and the charge begins.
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
        // Only a blaster aims, unless the character wields a hybrid
        // lightsaber + off-hand blaster pairing (`allow_saber_blaster`).
        let (blaster, is_hybrid) = match (weapon.delivery, hybrid) {
            (Delivery::Blaster(blaster), _) => (blaster, false),
            (_, Some((_, off_blaster))) => (off_blaster, true),
            _ => {
                fighter.shooting.interrupt();
                continue;
            }
        };
        // A gun put away fires not: the press raises it first (`move_body`).
        if fighter.weapon_away(clock.time_ms) {
            fighter.shooting.interrupt();
            continue;
        }
        // A pistol in each hand: each gun its own (`combat::pair`).
        let pair = sheet.pistol_pair();
        // A weapon switch starts only once the gun is ready. A Sniper Shot
        // still steadying, or waiting for the gun, is dropped as soon as the
        // switch is asked for, so it never leaves first.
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
        // A creature's mind spaces its shots (`combat::troop`): their damage
        // keeps to that pace (C2), and they spread by its aim. A body a seat
        // plays (its avatar, a companion it drives, the one leading the
        // party) shoots as its player.
        let creature = !super::played(id.0, avatar, lent);
        let troop = fighter.mind.troop;
        let paced = (creature && troop.pace_ms > 0).then_some(troop.pace_ms);
        // The aim moves before the trigger, so a shot on the step the gun
        // is fully raised leaves aimed (`specials::pull` reads it).
        raise_to_aim(
            fighter,
            &sheet,
            creature,
            clock.time_ms,
            clock.msec,
            rulebook,
        );
        // A scene's attacker (`CutsceneAttack`, a passive attack) fires the
        // script's shots, and a gunner with a blow decided for it (an
        // assured one) that blow's: what they do is the script's (`fly`),
        // fired when its clip fires them (`minds::scene_attack`), whatever
        // the gun's own refire.
        let state = &scripts.state;
        let scripted = state
            .intents
            .get(&id.0.0)
            .is_some_and(|intent| intent.passive)
            || state.strikes.iter().any(|strike| strike.by.0 == id.0.0);
        let pressed = |button: u16| fighter.alive() && fighter.last_command.buttons & button != 0;
        // [Feat attack] fires the feat attack, and while it is held [Attack]
        // counts as not held. [Alt attack] does nothing with a blaster.
        let feat = fighter.alive() && fighter.last_command.holds & holds::FEAT != 0;
        let refires = blasters.map(|own| {
            if scripted {
                clock.msec
            } else {
                // Rage fires faster, its recovery slower (as JA's weapon step has it).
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
        // What each hand fires this step (a Power Blast both at once). A
        // special is paid from the bar it reads (`specials::Bar`).
        let duel = scene.saber_rules(&talking.0, id.0, rules.0).block_points();
        let bar = specials::Bar::of_with_rules(&base, fighter, duel, rulebook);
        let mut pool = bar.pool;
        let fired: [Option<(specials::Shot, u8)>; 2] = if is_hybrid {
            // Hybrid saber + off-hand blaster: count down the off-hand refire
            // independently without ever calling `interrupt()`, and fire on
            // `holds::FEAT` when not blocking, mid-swing, locked, or knocked
            // down. RMB remains reserved for saber blocking (`ALT_ATTACK` clear).
            let alt_pressed = pressed(buttons::ALT_ATTACK);
            weapons::count_down(&mut fighter.shooting.off_ms, clock.msec);
            let saber_busy = fighter.saber.current_move.attack()
                || fighter.saber.blocking != crate::combat::saber::Block::No
                || fighter.saber.lock.is_some()
                || fighter.saber.hand == crate::combat::saber::Hand::Knockdown;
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
            // A scene's shot leaves the hand its clip fires it from
            // (`minds::scene_attack`, `Discharge::hand`).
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
            // One gun: the off hand's timer runs on here. A raise sets it
            // beside the gun's own (`pair::raise`), and the torso takes the
            // ready stance only once both timers are out (`motion::weapon`'s
            // plain step). The official v0.25.0 counts it down for a pair
            // and for a lightsaber with a pistol alone. With one gun it never
            // ran out, and the torso stayed in the raise for good.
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
        // The spread and kick the crosshair showed for this step: both guns
        // of a pair firing at once leave by it, the bloom of the first not
        // yet on the second (`combat::bloom`).
        let step_shooting = fighter.shooting;
        // The torso starts its shot once in a step, even when both guns of
        // a pair fire in it (a Sniper Shot, a Power Blast). A second start
        // would toggle the flip bit back, and a torso already in its shot
        // would then look unchanged to a view, which sees no shot, so it
        // plays no sound and no muzzle flash (issue 556).
        // In hybrid stance, skip `begin_torso` so the off-hand blaster never
        // clobbers the lightsaber torso animation.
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
            // A special shapes its shot; the round's penalty to hit after one
            // rides on every shot. TSL's Sniper Bonus items add 4 to a Sniper
            // Shot's to hit; its Rapid Shot Bonus ones take a point off a Rapid
            // Shot's penalty.
            if let Some(special) = shot.special {
                weapon = special.shot_with_rules(weapon, rulebook);
                match special {
                    specials::Special::SniperShot(_) if sheet.gear.has(gear::traits::SNIPER) => {
                        weapon.attack_bonus = weapon
                            .attack_bonus
                            .saturating_add(rulebook.world.shots.sniper_bonus);
                    }
                    specials::Special::RapidShot(_) if sheet.gear.has(gear::traits::RAPID_SHOT) => {
                        fighter.shooting.ease_with_rules(clock.time_ms, rulebook);
                    }
                    _ => {}
                }
            }
            let (penalty, _) = fighter.shooting.exposed(clock.time_ms);
            weapon.attack_bonus = weapon.attack_bonus.saturating_add(penalty);
            fighter.combat_until = clock.time_ms + rulebook.combat.timing.combat_ms;
            fighter.covert.attacked(clock.time_ms);
            // Attacking shows a mind-tricking character again (JA).
            fighter.force.tricked = 0;
            if !std::mem::replace(&mut torso_started, true) {
                let anim = motion::gun_shot(weapon.one_handed());
                let shown = sent.0.get(&id.0).copied().unwrap_or(player.0.torso.anim);
                motion::begin_torso(&mut player.0, &level.0.anims, anim, shown);
            }
            let ps = &player.0;
            let eye = mind::eye(ps);
            // A player who looks through the character's own eyes fires a
            // gun raised to the eye from the crosshair line, under which the
            // view holds the gun (`shot_muzzle`). A Sniper Shot leaves from
            // there too, as its steadying holds the gun at the eye. A wall or a
            // placeable between the eyes and that point leaves the shot at
            // the hip's muzzle, so no shot starts on a wall's far side.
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
                let between = level.0.with(states.as_deref(), |world| {
                    world.trace(
                        scale(eye, UNIT),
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
            // A player's shot meets the others as it saw them (I25, C18).
            let view = match super::keyed_by(avatar.map(|a| a.0), id.0, lent) {
                Some(seat) if clock.reason != StepReason::Predict => {
                    history.view_tick(clock.tick, inputs.0.view_lag(seat), clock.msec, rulebook)
                }
                _ => None,
            };
            let rewound = view.map(|tick| history.targets_at(tick, level.0.friendly_fire));
            let active_targets = rewound.as_ref().unwrap_or(&targets);
            let bodies = shots.met(id.0, active_targets.met_by(id.0));
            let lag_ms = view.map_or(0, |tick| (clock.tick - tick) * u64::from(clock.msec));
            // A player (or a body a seat drives) shoots at what its crosshair
            // line meets, a hostile lit blade, bashable placeable or found mine
            // too (as its bolts do), from the muzzle (a bolt) or the eye (a
            // hitscan): the gun is below and beside the line the screen's
            // middle is on. A creature shoots along its view.
            // A player's own shots bloom and kick (`combat::bloom`): the
            // spread is the one its crosshair showed, and the kick turns the
            // line it aims along, never the view it looks along.
            let now = clock.time_ms;
            // A Sniper Shot flies with no spread and no kick. The bloom
            // still grows after it.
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
                let from = mind::crosshair(ps);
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
                let met = level.0.with(states.as_deref(), |world| {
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
                // (A point not ahead of where the shot leaves, a wall at the
                // muzzle, is shot along the view.)
                let origin = if spec.speed.is_some() { muzzle } else { eye };
                let ahead = |point: &[f32; 3]| math::dot(math::sub(*point, origin), forward) > 0.0;
                let mut view = aimed_at.filter(ahead).map_or(aim_view, |point| {
                    let (pitch, yaw) = mind::aim(origin, point);
                    [pitch, yaw, 0.0]
                });
                // The first of several shards flies true; the rest, and every
                // bolt of a spraying weapon, spread.
                // A player's strays inside a disc, as round as its crosshair;
                // a creature's on each axis.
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
                // A creature's aim, wide at first and closing as it keeps a
                // clear shot (JA's NPCs' `currentAim`).
                if creature && troop.rated != 0 && !scripted {
                    let wide = crate::combat::troop::spread_with_rules(troop.aim, rulebook);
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
                    // A hitscan: from the eye, at once.
                    None => {
                        let end = math::mad(eye, rulebook.weapons.disruptor.range, direction);
                        let trace = level.0.with(states.as_deref(), |world| {
                            Bodies::new(world, &solid_targets)
                                .skipping(id.0.0 | BODY)
                                .shot(scale(eye, UNIT), scale(end, UNIT), &Extents::POINT, SHOT)
                        });
                        if scripted {
                            // Its script's blow lands when it is due.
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
                        // It left the muzzle when the shooter saw it leave: as
                        // far on as its view lag (C18), the way there traced
                        // against the others as the shooter saw them.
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
                            let met = level.0.with(states.as_deref(), |world| {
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

/// Whether `command` raises the gun in `fighter`'s hand at `now`. The body
/// must be alive and not a `creature`, the command must hold [Aim], the
/// weapon in hand must be a blaster, and the gun must not be put away.
pub(super) fn aims_with_rules(
    command: &Command,
    fighter: &Fighter,
    sheet: &Sheet,
    creature: bool,
    now: u64,
    book: &rules::RuleBook,
) -> bool {
    !creature
        && fighter.alive()
        && command.holds & holds::AIM != 0
        && matches!(
            held_with_rules(sheet, fighter, book).delivery,
            Delivery::Blaster(_)
        )
        && !fighter.weapon_away(now)
}

/// Raises the blaster in `fighter`'s hand for `msec` while its player holds
/// [Aim] (`aims`), and lowers it otherwise. A `creature` never aims. Its
/// mind keeps its own accuracy and speed.
pub(super) fn raise_to_aim(
    fighter: &mut Fighter,
    sheet: &Sheet,
    creature: bool,
    now: u64,
    msec: u32,
    book: &rules::RuleBook,
) {
    let raising = aims_with_rules(&fighter.last_command, fighter, sheet, creature, now, book);
    fighter.shooting.aim_step_with_rules(raising, msec, book);
}

/// Where a shot or a throw leaves a character standing as `ps`: `offsets`
/// units forward, right and up of its eye along its view
/// (`CalcMuzzlePoint`), snapped to whole units.
pub fn muzzle(ps: &MotionState, [f, r, u]: [f32; 3]) -> [f32; 3] {
    let (forward, right, up) = math::angle_vectors(ps.view);
    math::add(
        math::add(math::mad(mind::eye(ps), f, forward), scale(right, r)),
        scale(up, u),
    )
    .map(f32::round_ties_even)
}

/// Where a shot from `hand` (0 the right, 1 the left) leaves: the left's
/// muzzle the right's mirrored across the view (`muzzle`).
pub fn hand_muzzle(ps: &MotionState, [f, r, u]: [f32; 3], hand: u8) -> [f32; 3] {
    muzzle(ps, [f, if hand == 1 { -r } else { r }, u])
}

/// How far from the eyes (units, across the view) the crosshair line may
/// be taken for a raised gun's muzzle (`shot_muzzle`): 0.8 m. The own eyes
/// stand about 0.2 m from the sim's eye height when the player stands
/// still. For 0.15 s after a crouch they stand up to 0.8 m from it, while
/// the first-person eye eases the drop out (`game::first_person`). A line
/// further off, which no view of the own eyes sends, moves the muzzle no
/// further than this.
pub const SIGHTS_REACH: f32 = 32.0;

/// Where a player's shot from `hand` leaves when its gun is `raised` of the
/// way to the eye, from 0 at the hip to 1 at the eye, while the player
/// looks through the character's own eyes (`holds::EYES`).
///
/// - At 0 the shot leaves from the hip's muzzle (`hand_muzzle` with
///   `offsets`), below and beside the eyes.
/// - At 1 it leaves from the crosshair line (`mind::crosshair`), as far in
///   front of the eyes as the hip's muzzle is. Through the own eyes that
///   line passes through the camera, and the view holds a raised gun just
///   under it. So the bolt flies along the line the eye looks along, as the
///   gun's barrel points.
/// - Between the two the muzzle moves in a straight line.
///
/// The line is taken at most `SIGHTS_REACH` from the eyes. The point is
/// snapped to whole units, as `muzzle`'s is.
///
/// A raised gun's shot from the hip's muzzle would leave 0.15 m right of the
/// eyes and 0.15 m below them. Seen through the own eyes, its bolt would
/// leave the raised gun, swing right and down off the sights, and close on
/// the crosshair again further out.
pub fn shot_muzzle(ps: &MotionState, offsets: [f32; 3], hand: u8, raised: f32) -> [f32; 3] {
    let hip = hand_muzzle(ps, offsets, hand);
    let raised = raised.clamp(0.0, 1.0);
    if raised == 0.0 {
        return hip;
    }
    let (forward, ..) = math::angle_vectors(ps.view);
    let eye = mind::eye(ps);
    // The crosshair line's point level with the eyes along the view.
    let line = mind::crosshair(ps);
    let level = math::mad(line, math::dot(math::sub(eye, line), forward), forward);
    let across = math::sub(level, eye);
    let off = math::length(across);
    let across = if off > SIGHTS_REACH {
        scale(across, SIGHTS_REACH / off)
    } else {
        across
    };
    let sights = math::mad(math::add(eye, across), offsets[0], forward);
    std::array::from_fn(|i| (hip[i] + (sights[i] - hip[i]) * raised).round_ties_even())
}

/// The weapon a character holds: its sheet's in the hand it has out, else
/// its main one; a battle stim's damage rides on it.
pub(super) fn held(sheet: &Sheet, fighter: &Fighter) -> crate::combat::Weapon {
    held_with_rules(sheet, fighter, &rules::DEFAULTS)
}

/// [`held`] reading a live [`rules::RuleBook`].
pub(super) fn held_with_rules(
    sheet: &Sheet,
    fighter: &Fighter,
    book: &rules::RuleBook,
) -> crate::combat::Weapon {
    in_hand_with_rules(sheet, fighter, fighter.hand, book)
}

/// The weapon in `hand` of `sheet` (0 or 1), else its main one, with
/// `fighter`'s battle stim's damage, what the hands' feats do to its aim
/// (two-weapon fighting, Dueling: `combat::passive`) and what TSL's Form in
/// use does to it (`combat::forms`).
pub(super) fn in_hand(sheet: &Sheet, fighter: &Fighter, hand: u8) -> crate::combat::Weapon {
    in_hand_with_rules(sheet, fighter, hand, &rules::DEFAULTS)
}

/// [`in_hand`] reading a live [`rules::RuleBook`].
pub(super) fn in_hand_with_rules(
    sheet: &Sheet,
    fighter: &Fighter,
    hand: u8,
    book: &rules::RuleBook,
) -> crate::combat::Weapon {
    let mut weapon = crate::combat::damage::in_hand_with_rules(sheet, hand, book);
    weapon.damage_bonus = weapon
        .damage_bonus
        .saturating_add(items::stim_damage(&fighter.pack));
    weapon
}

/// What shots meet: the living bodies, by entity number, and the same
/// without the party's. With friendly fire off the party's shots pass
/// through the party (a delegated decision: in JA a teammate's bolt stops
/// on a teammate and does nothing, which in co-op only wastes shots and
/// blocks doorways; KOTOR's attacks never meet allies at all).
pub(super) struct Targets {
    all: Vec<Body>,
    outside: Vec<Body>,
    /// The party's ids, in order.
    party: Vec<SimId>,
    friendly_fire: FriendlyFire,
}

impl Targets {
    /// From each actor's id, movement, bulk (`world::body`), life and
    /// party membership (the players, until companions join, I27).
    pub(super) fn of<'a>(
        friendly_fire: FriendlyFire,
        actors: impl Iterator<Item = (SimId, &'a MotionState, Option<&'a Bulk>, bool, bool)>,
    ) -> Targets {
        Targets::of_bodies(
            friendly_fire,
            actors.map(|(id, player, bulk, alive, party)| {
                (id, alive.then(|| body(id, player, bulk)), party)
            }),
        )
    }

    /// From each character's id, body (if alive) and party membership.
    pub(super) fn of_bodies(
        friendly_fire: FriendlyFire,
        actors: impl Iterator<Item = (SimId, Option<Body>, bool)>,
    ) -> Targets {
        let mut targets = Targets {
            all: Vec::new(),
            outside: Vec::new(),
            party: Vec::new(),
            friendly_fire,
        };
        for (id, body, party) in actors {
            if party {
                targets.party.push(id);
            }
            if let Some(body) = body {
                targets.all.push(body);
                if !party {
                    targets.outside.push(body);
                }
            }
        }
        targets.all.sort_by_key(|body| body.entity);
        targets.outside.sort_by_key(|body| body.entity);
        targets.party.sort();
        targets
    }

    /// Whether `shooter`'s shots may meet `target`'s body or blade.
    pub(super) fn meets(&self, shooter: SimId, target: SimId) -> bool {
        !(self.friendly_fire == FriendlyFire::Off
            && self.party.binary_search(&shooter).is_ok()
            && self.party.binary_search(&target).is_ok())
    }

    /// The bodies `shooter`'s shots meet.
    pub(super) fn met_by(&self, shooter: SimId) -> &[Body] {
        if self.friendly_fire == FriendlyFire::Off && self.party.binary_search(&shooter).is_ok() {
            &self.outside
        } else {
            &self.all
        }
    }
}

/// What `shooter`'s shot stops on: `creatures`, hostile lit saber boxes (when
/// `blades` is given), and, when `player` is true, bashable placeables and
/// (unless `scripted`) shootable `mines`.
pub(super) fn shot_targets(
    creatures: &[Body],
    blades: Option<&sabers::Blades>,
    (targets, sides): (&Targets, &Sides),
    shooter: SimId,
    (player, scripted): (bool, bool),
    bashable: &[Body],
    mines: &[Body],
) -> Vec<Body> {
    let mut out = creatures.to_vec();
    if let Some(blades) = blades {
        out.extend(blades.bodies_for(shooter, targets, sides));
    }
    if player {
        out.extend(bashable.iter().cloned());
        if !scripted {
            out.extend(mines.iter().copied());
        }
    }
    out.sort_by_key(|body| body.entity);
    out
}

/// Whom a shot may stop on, as KOTOR's attacks reach the one they are made
/// at and nobody stands in another's line of fire: its shooter's foes, the
/// one its shooter's mind attacks, and the party's own when friendly fire
/// lets `Targets::met_by` keep them. An ally or a neutral between a shooter
/// and its target lets the bolt by (a Sith grenadier on the Leviathan shot
/// into a service droid in the way, which no shot may harm, for ever).
pub(super) struct Sides {
    /// Each character's side and its mind's target, by id.
    of: Vec<(Side, Option<SimId>)>,
    /// The pairs of ids hostile to each other now (`module::relation`, the
    /// module's table as scripts left it), sorted.
    foes: Vec<(u32, u32)>,
}

impl Sides {
    pub(super) fn of(
        module: Option<&ModuleData>,
        adjusted: &crate::module::Adjustments,
        actors: impl Iterator<Item = (Side, Option<SimId>)>,
    ) -> Sides {
        let mut of: Vec<_> = actors.collect();
        of.sort_by_key(|(side, _)| side.id);
        let standing = module.map(|module| module.repute.with(adjusted));
        let foes = of
            .iter()
            .flat_map(|(a, _)| of.iter().map(move |(b, _)| (*a, *b)))
            .filter(|(a, b)| crate::module::relation(standing, *a, *b) == Relation::Hostile)
            .map(|(a, b)| (a.id, b.id))
            .collect();
        Sides { of, foes }
    }

    pub(super) fn side(&self, id: SimId) -> Option<&(Side, Option<SimId>)> {
        let at = self
            .of
            .binary_search_by_key(&id.0, |(side, _)| side.id)
            .ok()?;
        Some(&self.of[at])
    }

    /// Whether `shooter`'s shots may stop on `target`'s body or blade.
    pub(super) fn meets(&self, shooter: SimId, target: SimId) -> bool {
        let Some(&(from, aim)) = self.side(shooter) else {
            return true;
        };
        self.side(target).is_none_or(|&(to, _)| {
            aim == Some(target)
                || (from.party && to.party)
                || self.foes.binary_search(&(from.id, to.id)).is_ok()
        })
    }

    /// Of `bodies` (`Targets::met_by`'s), those `shooter`'s shot may stop on.
    pub(super) fn met(&self, shooter: SimId, bodies: &[Body]) -> Vec<Body> {
        bodies
            .iter()
            .filter(|body| self.meets(shooter, SimId(body.entity & !BODY)))
            .copied()
            .collect()
    }
}

/// The bodies other than its own that `shooter`'s shots may stop on in
/// `world` now, by entity number (`SimId`), as `fire` picks them:
/// `Targets::met_by`, then `Sides::met` (the shot's trace skips the
/// shooter's own body). The probes hold the view's
/// `Snapshot::shot_stops_on` to it.
#[cfg(feature = "probes")]
pub(crate) fn stopped_by(world: &mut World, shooter: SimId) -> Vec<u32> {
    let level = world.resource::<Static>().0.clone();
    let mut actors = world.query::<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &Player,
        &Fighting,
    )>();
    let scripts = world.resource::<scripts::Scripts>();
    let sides = sides_of(
        &level,
        scripts,
        (actors.iter(world)).map(|(id, avatar, object, sheet, _, fighting)| {
            (id.0, avatar, object, sheet, fighting)
        }),
    );
    let targets = Targets::of(
        level.friendly_fire,
        (actors.iter(world)).map(|(id, avatar, object, _, player, fighting)| {
            (
                id.0,
                &player.0,
                object_bulk(object),
                fighting.0.alive(),
                in_party(avatar, &fighting.0),
            )
        }),
    );
    let mut stopped: Vec<u32> = (sides.met(shooter, targets.met_by(shooter)).iter())
        .map(|body| body.entity & !BODY)
        .filter(|&entity| entity != shooter.0)
        .collect();
    stopped.sort();
    stopped
}

/// `Sides` of the characters `actors` holds, with what scripts changed of
/// the factions' standing.
pub(super) fn sides_of<'a>(
    level: &Level,
    scripts: &scripts::Scripts,
    actors: impl Iterator<
        Item = (
            SimId,
            Option<&'a Avatar>,
            Option<&'a Object>,
            Option<&'a PlayerSheet>,
            &'a Fighting,
        ),
    >,
) -> Sides {
    Sides::of(
        level.module.as_deref(),
        &scripts.state.reputation,
        actors.map(|(id, avatar, object, sheet, fighting)| {
            let fighter = &fighting.0;
            (
                side_of(id, avatar, fighter, &sheet_of(sheet, object)),
                fighter.target,
            )
        }),
    )
}

/// What a shot stops at: the level and bodies (not the containment's
/// player clip).
pub const SHOT: Contents = Contents(Contents::SOLID.0 | Contents::BODY.0);
