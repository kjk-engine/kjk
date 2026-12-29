//! The step's hits through the damage pipeline, and the effects they
//! settle.

use super::*;
use crate::combat::force::{Flow, HoldKind, HoldSave};

/// How long nobody hears a character shout after a silent blow, in seconds.
const HUSHED_S: u64 = rules::world::interactions::HUSHED;

/// The step's hits, in order, through the damage pipeline
/// (`combat::damage`: `assess`, then `apply`), on the authority and in
/// replays; prediction shows no damage (I22 C20) and drops them. A hit
/// pushes as JA's knockback does and holds the body with the knockback
/// timer; a death plays JA's death for where and how hard the hit was, and
/// the body goes limp, but a blow KOTOR stages (`death::in_place`: in a
/// scene, a story's blow, a round's) pushes nothing, and a death by one
/// plays KOTOR's dying clip where it stands; a
/// creature that lives may flinch (JA's NPC pain:
/// `death::pain_chance`), doing nothing new until its pain has played.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn hurt(
    clock: Res<Clock>,
    level: Res<Static>,
    mut streams: ResMut<Streams>,
    mut hits: ResMut<Hits>,
    mut heals: ResMut<Heals>,
    mut scripts: ResMut<scripts::Scripts>,
    mut battering: ResMut<objects::Battering>,
    mut notices: ResMut<crate::notice::Notices>,
    mut module: ResMut<Module>,
    (
        scene_held,
        talking,
        saber_rules,
        damage_taken,
        rulebook,
        mut progressed,
        hooks,
        mut mod_components,
        sim_modes,
        mut helped,
    ): (
        Res<scene::Held>,
        Res<Talking>,
        Res<super::Rules>,
        Res<super::DamageTaken>,
        Res<super::RuleBookRes>,
        ResMut<super::Progressed>,
        Res<crate::hooks::Hooks>,
        ResMut<crate::components::ModComponentTables>,
        Res<super::modes::ActiveSimModes>,
        ResMut<sim_world::Helped>,
    ),
    mut states_ended: ResMut<scripts::StatesEnded>,
    // A benched character is out of the area in TSL (`Away`): found here too.
    benched: Query<(&Benched, &PlayerSheet), bevy_ecs::query::Allow<Away>>,
    mut actors: Query<(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        &mut Player,
        &mut Fighting,
    )>,
) {
    let rulebook = &rulebook.0;
    let mut hits = std::mem::take(&mut hits.0);
    let mut heals = std::mem::take(&mut heals.0);
    // A test's aids (`--god`, `--mighty`) are the player's, whatever body
    // its seat drives: a benched seat's own sheet lends them to the
    // creature it plays (Canderous breaking the party out of the
    // Leviathan's cells).
    let aids = |seat: Seat| {
        benched
            .iter()
            .find(|(bench, _)| bench.0 == seat)
            .map_or(0, |(_, sheet)| {
                sheet.0.flags
                    & (crate::combat::sheet::flags::IMMORTAL | crate::combat::sheet::flags::MIGHTY)
            })
    };
    if clock.reason == StepReason::Predict {
        return;
    }
    let mut actors: Vec<_> = actors.iter_mut().collect();
    actors.sort_by_key(|(id, ..)| id.0);
    // Pending grapple finishers (set by `combat_action::grapples` or a mode
    // switch during a grapple): turn each into the grabber's script hit for
    // the HP the victim has left, and clear the field.
    for (id, .., fighting) in actors.iter_mut() {
        let Some(grabber) = fighting.0.finisher.take() else {
            continue;
        };
        if !fighting.0.alive() {
            continue;
        }
        let left = u16::try_from((fighting.0.hp + 99) / 100)
            .unwrap_or(u16::MAX)
            .max(1);
        hits.push(Hit {
            attacker: grabber,
            target: id.0,
            source: Source::Script {
                damage: left,
                damage_type: None,
                cast: false,
                shot: None,
                staged: false,
            },
            point: None,
            direction: None,
        });
    }
    let find = |actors: &[(&Id, Option<&Avatar>, _, _, _, _)], id: SimId| {
        actors.binary_search_by_key(&id, |(own, ..)| own.0).ok()
    };
    // The effects the scripts applied last step (`script::effects`), in
    // order: damage and death as a script's hits (never filtered, C17),
    // heals with the others', FP within each one's pool; a modifier into
    // a lasting slot; a hold as C11's unless an immunity keeps it off; then
    // the lasting effects taken off.
    use crate::script::effects::Effect as ScriptEffect;
    let now = clock.time_ms;
    // A lightning or drain power's impact script rolls once a strike; what
    // it deals is dealt out in slices over the strike interval
    // (`force.channel.stream_every_ms`).
    let channel_rules = &rulebook.force.channel;
    let every = channel_rules.stream_every_ms.max(1);
    let slices = (channel_rules.impact_every_ms / every).clamp(1, u64::from(u8::MAX)) as u8;
    let pace = (now, every);
    // The step's hits whose damage is dealt in slices once assessed, and
    // the slices of earlier strikes due now (already assessed).
    let mut streamed = Vec::new();
    let mut sliced: Vec<(usize, i32)> = Vec::new();
    let mut hit_spells: Vec<(usize, u16)> = Vec::new();
    module.visuals.retain(|visual| visual.kept(now));
    let removed = std::mem::take(&mut scripts.state.removed);
    let remove = |actors: &mut Vec<_>, from: u32, to: u32| {
        for (object, id, _) in removed
            .iter()
            .filter(|(.., after)| (from..to).contains(after))
        {
            if let Some(at) = find(actors, SimId(*object)) {
                let row: &mut (
                    &Id,
                    Option<&Avatar>,
                    Option<&Object>,
                    Option<&PlayerSheet>,
                    Mut<Player>,
                    Mut<Fighting>,
                ) = &mut actors[at];
                effects::remove(&mut row.5.0, *id, now);
            }
        }
    };
    // The power each row casts as, a mod's shaped rows included.
    let shapes = force::Shapes::of(level.0.scripts().map(|library| &**library));
    let applied = std::mem::take(&mut scripts.state.applied);
    let count = applied.len() as u32;
    for (index, applied) in applied.into_iter().enumerate() {
        remove(&mut actors, index as u32, index as u32 + 1);
        #[cfg(feature = "probes")]
        scripts.report.took.push(applied.took(now));
        let (target, by) = (SimId(applied.target.0), SimId(applied.by.0));
        let at = find(&actors, target);
        let channelled = applied.cast()
            && matches!(
                shapes.of_row(applied.spell),
                Some((force::Power::Lightning | force::Power::Drain, _))
            );
        // A poison decides its link (`EffectLinkEffects`): kept off where
        // it lands (Knight Valor and up, the improved resistance, a
        // Fortitude save against its DC: Affliction's average poison, DC
        // 20; Plague's virulent one, DC 100, none), nothing linked to it
        // lasts; taken, what is linked lasts as long as its course (their
        // slow). One already running keeps a second off, as in both games.
        let leaves = applied.effect.leaves();
        let poison = leaves.iter().find_map(|leaf| match leaf {
            ScriptEffect::Poison(course) => Some(*course),
            _ => None,
        });
        let taken = poison.zip(at).and_then(|(course, at)| {
            let (.., object, sheet, _, fighting) = &mut actors[at];
            if fighting.0.pack.poison.is_some() {
                return None;
            }
            let sheet = effects::sheet_now_with_rules(
                sheet_of(*sheet, *object),
                &fighting.0,
                now,
                rulebook,
            );
            let saved = course.dc > 0 && {
                let d20 = i32::try_from(streams.authority.below(rulebook.interaction.checks.die))
                    .unwrap_or(0)
                    + 1;
                crate::combat::check(d20, sheet.save(0), i32::from(course.dc))
            };
            (!fighting.0.effects.poison_immune(now) && !saved).then_some(course)
        });
        let until = match (poison, taken) {
            (None, _) => applied.until,
            (Some(_), None) => None,
            (Some(_), Some(course)) => applied
                .until
                .map(|until| until.min(now + u64::from(course.for_ms))),
        };
        // A hold decides how its link shows, as C11 holds it: its visuals
        // and icon for as long as it holds, none where it is kept off. What
        // else is linked keeps its time; a permanent link (a scene's stasis)
        // keeps its look.
        let mut held = None;
        if let (Some(at), Some(until)) = (at, until) {
            for leaf in &leaves {
                if let ScriptEffect::Hold(hold) = leaf {
                    let kind = hold_kind(
                        &actors,
                        &scripts.state,
                        &level,
                        (at, by),
                        (*hold, until),
                        rulebook,
                    )
                    .map_or(HoldKind::Story, |fallback| {
                        HoldKind::Combat(Some(applied.save.unwrap_or(fallback)))
                    });
                    let (.., object, sheet, _, fighting) = &mut actors[at];
                    let feats = sheet_of(*sheet, *object).feats;
                    let fighter = &mut fighting.0;
                    let mind_immune = crate::combat::force::crowd::immunity::MIND_SPELLS;
                    let immune = hold.immunity().is_some_and(|kind| {
                        [kind, mind_immune]
                            .iter()
                            .any(|kind| fighter.effects.immune_to(*kind, now))
                    }) || hold.feat().is_some_and(|feat| feats.has(feat));
                    // Covering the ears keeps its own time and immunity.
                    let took = fighter.alive()
                        && !immune
                        && if *hold == Hold::Ears {
                            fighter.force.cover_ears_with_rules(now, rulebook)
                        } else {
                            fighter.force.hold_with_rules(
                                now,
                                until.saturating_sub(now),
                                kind,
                                rulebook,
                            )
                        };
                    if took {
                        fighter.force.hold = *hold;
                        let state_id = match hold {
                            Hold::Stun => effects::state::STUNNED,
                            Hold::Paralyze => effects::state::PARALYZED,
                            Hold::Fear => effects::state::FRIGHTENED,
                            Hold::Sleep => effects::state::SLEEP,
                            Hold::DroidStun => effects::state::DROID_STUN,
                            Hold::Whirlwind => effects::state::WHIRLWIND,
                            Hold::Choke => effects::state::CHOKE,
                            Hold::Ears => effects::state::PARALYZED,
                        };
                        let lasting = effects::Lasting {
                            modifies: effects::Modifies::Hold,
                            amount: 0,
                            of: state_id,
                            until: fighter.force.stunned_until,
                            spell: applied.spell,
                            by: by.0,
                            id: applied.id,
                            at: now,
                            third: 0,
                            subtype: applied.effect.subtype(),
                        };
                        effects::add_with_rules(fighter, lasting, now, rulebook);
                    } else if kind != HoldKind::Story
                        && *hold != Hold::Ears
                        && fighter.alive()
                        && fighter.force.weary_with_rules(now, rulebook)
                    {
                        float(&mut progressed, &level, target, FEEDBACK_IMMUNE, now);
                    }
                    let end = took.then_some(fighter.force.stunned_until);
                    held = Some(held.flatten().or(end));
                }
            }
        }
        let (shown, kept_off) = match held {
            Some(_) if until == Some(u64::MAX) => (until, false),
            Some(None) => (until, true),
            Some(end) => (end, false),
            None => (until, false),
        };
        for leaf in leaves {
            let mut source = None;
            match leaf {
                // `DAMAGE_TYPE_*` is a bit; bit `n` is damage type row `n`.
                ScriptEffect::Damage { amount, kind } => {
                    let row = (kind.count_ones() == 1).then(|| kind.trailing_zeros() as u8);
                    // A scene's melee blow is its attacker's weapon's (the
                    // views' hit sparks, blood and sound); a shot's bolt
                    // carries its own (`scripted_hit`).
                    let blade = find(&actors, by)
                        .filter(|_| applied.blow())
                        .map(|at| {
                            let (.., object, sheet, _, _) = &actors[at];
                            sheet_of(*sheet, *object).main_weapon().delivery
                        })
                        .filter(|delivery| !delivery.ranged());
                    source = Some(Source::Script {
                        damage: *amount,
                        damage_type: row,
                        cast: applied.cast(),
                        shot: blade,
                        staged: !applied.cast() && !applied.laid,
                    });
                }
                // The story's death (I30 P13): a party member's too.
                ScriptEffect::Death => source = Some(Source::Death),
                ScriptEffect::Heal(amount) => {
                    let centi = i32::from(*amount) * 100;
                    let centi = match at.filter(|_| channelled) {
                        Some(at) => {
                            let force = &mut actors[at].5.0.force;
                            force.stream(by, Flow::Heal, centi, slices, pace)
                        }
                        None => centi,
                    };
                    heals.push(Heal {
                        by,
                        to: target,
                        amount: centi,
                    });
                }
                ScriptEffect::HealForcePoints(amount) | ScriptEffect::DamageForcePoints(amount) => {
                    let gain = matches!(leaf, ScriptEffect::HealForcePoints(_));
                    let delta = i32::from(*amount) * 100 * if gain { 1 } else { -1 };
                    let changed = &scripts.state.reputation;
                    let is_refused = gain && !changed.lets_help(by.0, target.0);
                    if gain && by != target && !is_refused && changed.allegiances.is_some() {
                        helped.0.push((by, target));
                    }
                    if let Some(at) = at.filter(|_| !is_refused) {
                        let (.., object, sheet, _, fighting) = &mut actors[at];
                        let delta = if channelled {
                            fighting.0.force.stream(by, Flow::Pool, delta, slices, pace)
                        } else {
                            delta
                        };
                        let worn = sheet_of(*sheet, *object);
                        let most = i32::from(
                            effects::sheet_now_with_rules(worn, &fighting.0, now, rulebook)
                                .pool_with_rules(rulebook),
                        ) * 100;
                        fighting.0.fp = (fighting.0.fp + delta).clamp(0, most);
                    }
                }
                ScriptEffect::Modifier {
                    modifies,
                    amount,
                    of,
                } => {
                    let icon = *modifies == effects::Modifies::Icon;
                    if icon && kept_off {
                        continue;
                    }
                    let until = if icon { shown } else { until };
                    if let (Some(at), Some(until)) = (at, until) {
                        let (_, avatar, object, sheet, _, fighting) = &mut actors[at];
                        let fighter = &mut fighting.0;
                        let mut of = *of;
                        match *modifies {
                            effects::Modifies::ForcePoints | effects::Modifies::Vitality => {
                                effects::add_temporary_points(fighter, *modifies, *amount);
                            }
                            // Fury's kills are counted afresh.
                            effects::Modifies::Fury => fighter.effects.fury = Some(0),
                            // TSL's faction modifier: never on a player, only
                            // to a faction of the game's NPCs; the faction it
                            // had kept for its end, the actions it had cleared.
                            effects::Modifies::Faction => {
                                let factions =
                                    level.0.module.as_ref().map_or(0, |m| m.repute.rows.len());
                                let npc =
                                    usize::try_from(*amount).is_ok_and(|f| f > 0 && f < factions);
                                if avatar.is_some() || !npc || !fighter.alive() {
                                    continue;
                                }
                                of = faction_of(fighter, &sheet_of(*sheet, *object));
                                fighter.faction = Some(*amount as u8);
                                clear_actions(target, fighter, &mut scripts.state);
                            }
                            _ => {}
                        }
                        let lasting = effects::Lasting {
                            modifies: *modifies,
                            amount: *amount,
                            of,
                            until,
                            spell: applied.spell,
                            by: by.0,
                            id: applied.id,
                            at: now,
                            third: 0,
                            subtype: applied.effect.subtype(),
                        };
                        effects::add_with_rules(fighter, lasting, now, rulebook);
                    }
                }
                // One of three integers (a damage reduction, a damage
                // shield), its third kept on it.
                &ScriptEffect::Ints {
                    modifies,
                    amount,
                    of,
                    third,
                } => {
                    if let (Some(at), Some(until)) = (at, until) {
                        let lasting = effects::Lasting {
                            modifies,
                            amount,
                            of,
                            until,
                            spell: applied.spell,
                            by: by.0,
                            id: applied.id,
                            at: now,
                            third,
                            subtype: applied.effect.subtype(),
                        };
                        effects::add_with_rules(&mut actors[at].5.0, lasting, now, rulebook);
                    }
                }
                // Taken above, before what is linked to it.
                ScriptEffect::Hold(_) => {}
                // A KOTOR state into a lasting slot, unless refused (its
                // immunities; a cutscene's only by sleep immunity); which
                // state holds is settled after (`settle_effects`).
                ScriptEffect::State { state, cutscene } => {
                    if let (Some(at), Some(until)) = (at, until) {
                        let (.., object, sheet, _, fighting) = &mut actors[at];
                        let feats = sheet_of(*sheet, *object).feats;
                        let fighter = &mut fighting.0;
                        let refused = effects::state::refused(
                            *state,
                            *cutscene,
                            |kind| fighter.effects.immune_effect(kind, now),
                            |feat| feats.has(feat),
                        );
                        if fighter.alive() && !refused {
                            let lasting = effects::Lasting {
                                modifies: effects::Modifies::State,
                                amount: i16::from(*cutscene),
                                of: *state,
                                until,
                                spell: applied.spell,
                                by: by.0,
                                id: applied.id,
                                at: now,
                                third: 0,
                                subtype: applied.effect.subtype(),
                            };
                            effects::add_with_rules(fighter, lasting, now, rulebook);
                        }
                    }
                }
                // A visual: an event for the views (`fighter::Visual`), on
                // the character, at its place if it was put at one; one
                // lasting kept on it too, so removing it ends it. On a door
                // or placeable, kept by the module until it ends
                // (`crate::visuals`).
                ScriptEffect::Visual {
                    row: Some(row),
                    from,
                    part,
                } => {
                    if kept_off {
                        continue;
                    }
                    let until = shown;
                    let clamped_until = if let (Some(at), Some(until)) = (at, until) {
                        let lasting = effects::Lasting {
                            modifies: effects::Modifies::Visual,
                            amount: *row as i16,
                            of: 0,
                            until,
                            spell: applied.spell,
                            by: by.0,
                            id: applied.id,
                            at: now,
                            third: 0,
                            subtype: applied.effect.subtype(),
                        };
                        Some(effects::add_with_rules(
                            &mut actors[at].5.0,
                            lasting,
                            now,
                            rulebook,
                        ))
                    } else {
                        until
                    };
                    let ms = clamped_until.map_or(0, |until| {
                        until.saturating_sub(now).min(u64::from(u32::MAX)) as u32
                    });
                    let visual = crate::combat::fighter::Visual {
                        row: *row,
                        ms,
                        beam: from.is_some(),
                        part: *part,
                    };
                    if at.is_none() && applied.at.is_none() {
                        module.visuals.push(crate::visuals::OnObject {
                            id: applied.id,
                            on: target,
                            by: from.map_or(by, |from| SimId(from.0)),
                            visual,
                            since: now,
                        });
                    }
                    if let Some(at) = at {
                        let place = applied.at.map(|p| {
                            crate::combat::fighter::Event::units(scale(p, 1.0 / collision::UNIT))
                        });
                        let by = from.map(|from| SimId(from.0)).or(Some(by));
                        actors[at].5.0.record(crate::combat::fighter::Event::visual(
                            visual, by, place, clock.tick,
                        ));
                    }
                }
                // An energy shield up for its time, one at a time: an older
                // one taken down with its look (this one's comes linked).
                ScriptEffect::Shield {
                    types,
                    points,
                    vulnerable,
                    resist,
                    ..
                } => {
                    if let (Some(at), Some(until)) = (at, until) {
                        let fighter = &mut actors[at].5.0;
                        crate::combat::items::drop_shield(fighter, now);
                        fighter.pack.shield = Some(crate::combat::items::Shielded {
                            row: applied.spell,
                            types: *types,
                            left: *points,
                            until,
                            id: applied.id,
                            vulnerable: *vulnerable,
                            resist: *resist,
                            endless: *points == 0,
                        });
                    }
                }
                // A poison's course, taken (above).
                ScriptEffect::Poison(_) => {
                    if let (Some(at), Some(course)) = (at, taken) {
                        actors[at].5.0.pack.poison = Some(crate::combat::items::Poisoned::new(
                            by,
                            course,
                            now,
                            Some(applied.id),
                        ));
                    }
                }
                // A script's push: thrown down and back from its centre.
                ScriptEffect::Pushed { from } => {
                    let centre = from
                        .map(|metres| scale(metres, 1.0 / collision::UNIT))
                        .or_else(|| find(&actors, by).map(|them| actors[them].4.0.origin));
                    if let (Some(at), Some(centre)) = (at, centre) {
                        // Under Classic movement the push slides its target
                        // back along the floor, as the original games do. It
                        // does not move a turret. A place that a script names
                        // is on the floor, so the push starts at a body that
                        // stands there.
                        if sim_modes.ground_nav() {
                            let centre = from.map_or(centre, crate::script::standing);
                            let lent = super::lent(&scripts.state.party);
                            let (id, avatar, object, _, player, fighting) = &mut actors[at];
                            let seated = super::keyed_by(avatar.map(|a| a.0), id.0, lent).is_some();
                            let pushed_ms = until.map_or(0, |until| until.saturating_sub(now));
                            if !super::immobile(*object) {
                                slide::start(
                                    &mut player.0,
                                    &mut fighting.0,
                                    centre,
                                    (now, pushed_ms),
                                    seated,
                                    rulebook,
                                );
                            }
                            continue;
                        }
                        let (.., player, fighting) = &mut actors[at];
                        if fighting.0.alive() {
                            fighting.0.blasted_ms = now;
                        }
                        pushed(&mut player.0, &mut fighting.0, centre, now, rulebook);
                    }
                }
                // `EffectForceJump`: lifts and launches the target along a
                // ballistic arc so it lands just in front of `target` (or the
                // caster). Runs even when knocked down (Force Pull links both).
                ScriptEffect::ForceJump { target: dest, .. } => {
                    let force_jump = &rulebook.force_effects.force_jump;
                    let dest_origin = find(&actors, SimId(dest.0))
                        .or_else(|| find(&actors, by))
                        .map(|them| actors[them].4.0.origin);
                    if let (Some(at), Some(dest_origin)) = (at, dest_origin) {
                        let (.., player, fighting) = &mut actors[at];
                        if fighting.0.alive() && !fighting.0.is_held() {
                            let mut delta = math::sub(dest_origin, player.0.origin);
                            delta[2] = 0.0;
                            let distance = math::normalize(&mut delta);
                            let stop = force_jump.stop_m / collision::UNIT;
                            if distance > stop {
                                let span = distance - stop;
                                let speed = force_jump.speed_mps / collision::UNIT;
                                let t = (span / speed).clamp(force_jump.min_s, force_jump.max_s);
                                let dz = dest_origin[2] - player.0.origin[2];
                                let min_lift = force_jump.min_lift_mps / collision::UNIT;
                                let vz = (dz / t + 0.5 * rulebook.movement.air.gravity * t)
                                    .fmax(min_lift);
                                player.0.velocity =
                                    [delta[0] * (span / t), delta[1] * (span / t), vz];
                                player.0.ground = None;
                                fighting.0.blasted_ms = now;
                            }
                        }
                    }
                }
                // Thrown down for the effect's time and a little more
                // (`OnApplyKnockdown`), unless immune to knockdown.
                ScriptEffect::Knockdown => {
                    if let Some(at) = at {
                        let fighter = &mut actors[at].5.0;
                        let immune = fighter
                            .effects
                            .immune_effect(effects::state::KNOCKDOWN, now);
                        if fighter.alive() && !immune && !fighter.saber.floored() {
                            let held = until.map_or(0, |until| until.saturating_sub(now));
                            let ms = held.saturating_add(rulebook.force_effects.knockdown.extra_ms);
                            fighter.knock_down(now, ms);
                            let lasting = effects::Lasting {
                                modifies: effects::Modifies::Knockdown,
                                amount: 0,
                                of: 0,
                                until: now.saturating_add(ms),
                                spell: applied.spell,
                                by: by.0,
                                id: applied.id,
                                at: now,
                                third: 0,
                                subtype: applied.effect.subtype(),
                            };
                            effects::add_with_rules(fighter, lasting, now, rulebook);
                        }
                    }
                }
                // A downed party member up again (I30 P11's rise); one dead
                // gets up too, as KOTOR's resurrection raises the dead
                // (TSL's academy: Bao-Dur spawned in his cell, killed where
                // he lies by `EffectDeath`, and raised as the cells open,
                // `a_shutdowncells`, to speak to the Exile).
                ScriptEffect::Resurrection(percent) => {
                    let percent = *percent;
                    if let Some(at) = at {
                        let (_, _, object, sheet, player, fighting) = &mut actors[at];
                        if fighting.0.downed() || fighting.0.dead() {
                            let max_hp = i32::from(sheet_of(*sheet, *object).max_hp);
                            let hp = if percent > 0 {
                                (max_hp * i32::from(percent) / 100).clamp(1, max_hp) * 100
                            } else {
                                rulebook.downed.rising.rise_hp
                            };
                            falls::get_up(&mut player.0, &mut fighting.0, &level.0.anims, hp, now);
                        }
                    }
                }
                _ => {}
            }
            if let Some(source) = source {
                if channelled && matches!(source, Source::Script { .. }) {
                    streamed.push(hits.len());
                }
                if applied.spell != 0 {
                    hit_spells.push((hits.len(), applied.spell));
                }
                hits.push(Hit {
                    attacker: by,
                    target,
                    source,
                    point: None,
                    direction: None,
                });
            }
        }
    }
    remove(&mut actors, count, u32::MAX);
    // A mind trick or a droid's scramble breaks on a hostile its bearer
    // perceives within √10 m that is not in stealth; then what ended or
    // took hold on everyone is settled (`settle_effects`).
    let adjusted = scripts.state.reputation.clone();
    let repute = (level.0.module.as_ref()).map(|module| module.repute.with(&adjusted));
    let side = |at: usize| {
        let (id, avatar, object, sheet, _, fighting) = &actors[at];
        side_of(id.0, *avatar, &fighting.0, &sheet_of(*sheet, *object))
    };
    let alarmed: Vec<usize> = (0..actors.len())
        .filter(|&at| effects::state::fragile(actors[at].5.0.force.state))
        .filter(|&at| {
            let (id, .., player, _) = &actors[at];
            let Some(perceived) = scripts.state.perceived.get(&id.0.0) else {
                return false;
            };
            perceived.seen.iter().chain(&perceived.heard).any(|other| {
                find(&actors, SimId(*other)).is_some_and(|them| {
                    let apart = math::sub(actors[them].4.0.origin, player.0.origin);
                    let squared = math::dot(apart, apart) * collision::UNIT * collision::UNIT;
                    squared <= rulebook.force_effects.states.fragile_reach_squared
                        && !actors[them].5.0.covert.stealth
                        && crate::module::relation(repute, side(at), side(them))
                            == Relation::Hostile
                })
            })
        })
        .collect();
    for at in alarmed {
        break_fragile(&mut actors[at].5.0, now);
    }
    // A held character's saving throw each round to break free (C11): the
    // roll told to its own seat, "Saved" floated over it, and the hold's
    // looks ended with it.
    let lent = super::lent(&scripts.state.party);
    for (id, avatar, object, sheet, _, fighting) in actors.iter_mut() {
        let fighter = &mut fighting.0;
        if !fighter.alive() || fighter.force.due_with_rules(now, rulebook).is_none() {
            continue;
        }
        let sheet =
            effects::sheet_now_with_rules(sheet_of(*sheet, *object), fighter, now, rulebook);
        let end = fighter.force.stunned_until;
        let d20 = || {
            i32::try_from(streams.authority.below(rulebook.interaction.checks.die)).unwrap_or(0) + 1
        };
        let Some(rolled) =
            fighter
                .force
                .roll_free_with_rules(now, d20, |index| sheet.save(index), rulebook)
        else {
            continue;
        };
        if let Some(seat) = super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent) {
            notices.0.push((seat, save_notice(rolled)));
        }
        if rolled.saved {
            end_looks(fighter, end, now);
            float(&mut progressed, &level, id.0, FEEDBACK_SAVED, now);
        }
    }
    // The status hooks on every running lasting effect, before the effects
    // settle (`crate::hooks`).
    // Each hook runs once on every entry, and only the characters that had
    // an entry build their sheet.
    if !hooks.status.is_empty() {
        let mut batch = crate::hooks::StatusBatch::default();
        for (at, (id, .., fighting)) in actors.iter().enumerate() {
            batch.gather(at, id.0, &fighting.0, now);
        }
        for ticked in batch.run(&hooks.status, now, clock.msec) {
            let (.., object, sheet, _, fighting) = &mut actors[ticked.bearer];
            let worn = sheet_of(*sheet, *object);
            let effective = effects::sheet_now_with_rules(worn, &fighting.0, now, rulebook);
            let most = (effective.max_hp, effective.pool_with_rules(rulebook));
            batch.settle(&ticked, &mut fighting.0, most);
        }
    }
    // Host-only per-step mod component hooks (Phase 2B.3), settled through
    // the same vitality/FP clamping path as status hooks.
    if !hooks.component_tick.is_empty() && !mod_components.is_empty() {
        for (entity, delta) in crate::hooks::run_component_ticks(
            &hooks.component_tick,
            &mut mod_components,
            now,
            clock.msec,
        ) {
            if let Some(at) = find(&actors, entity) {
                let (.., object, sheet, _, fighting) = &mut actors[at];
                if fighting.0.alive() {
                    let worn = sheet_of(*sheet, *object);
                    let effective = effects::sheet_now_with_rules(worn, &fighting.0, now, rulebook);
                    let most = (effective.max_hp, effective.pool_with_rules(rulebook));
                    crate::hooks::apply_stat_delta(&mut fighting.0, delta, most);
                }
            }
        }
    }
    for (id, .., fighting) in actors.iter_mut() {
        settle_effects(
            id.0,
            &mut fighting.0,
            &mut scripts.state,
            &mut states_ended.0,
            (now, clock.tick),
        );
    }
    // The slices of earlier lightning and drain strikes due now: damage
    // as hits already assessed, healing with the others', Force points
    // within each one's pool. The dead take no more of theirs.
    for (id, _, object, sheet, _, fighting) in actors.iter_mut() {
        let fighter = &mut fighting.0;
        if !fighter.alive() {
            fighter.force.streams = Default::default();
            continue;
        }
        for (by, flow, slice) in fighter.force.due_slices(now, every) {
            match flow {
                Flow::Hurt(damage_type) => {
                    sliced.push((hits.len(), slice));
                    hits.push(Hit {
                        attacker: by,
                        target: id.0,
                        source: Source::Script {
                            damage: 0,
                            damage_type,
                            cast: true,
                            shot: None,
                            staged: false,
                        },
                        point: None,
                        direction: None,
                    });
                }
                Flow::Heal => heals.push(Heal {
                    by,
                    to: id.0,
                    amount: slice,
                }),
                Flow::Pool => {
                    let worn = sheet_of(*sheet, *object);
                    let most = i32::from(
                        effects::sheet_now_with_rules(worn, fighter, now, rulebook)
                            .pool_with_rules(rulebook),
                    ) * 100;
                    fighter.fp = (fighter.fp + slice).clamp(0, most);
                }
            }
        }
    }
    // Heals from others, up to each one's maximum. The rules of a duel or a war can refuse the
    // help of others.
    for Heal { by, to, amount } in heals {
        let changed = &scripts.state.reputation;
        if !changed.lets_help(by.0, to.0) {
            continue;
        }
        if let Some(at) = find(&actors, to) {
            let (.., object, sheet, _, fighting) = &mut actors[at];
            let worn = sheet_of(*sheet, *object);
            let max = i32::from(
                effects::sheet_now_with_rules(worn, &fighting.0, clock.time_ms, rulebook).max_hp,
            ) * 100;
            let hp = fighting.0.hp;
            if fighting.0.alive() {
                fighting.0.hp = (hp + amount).min(max).max(hp);
                if by != to && changed.allegiances.is_some() {
                    helped.0.push((by, to));
                }
            }
        }
    }
    // Poison's doses due, in id order (their pain rolls draw the authority
    // stream): an effect's damage from its poisoner, never filtered; immune
    // now (Knight Valor and up, the improved resistance), it ends.
    for (id, .., fighting) in actors.iter_mut() {
        let fighter = &mut fighting.0;
        if fighter.effects.poison_immune(clock.time_ms) {
            effects::end_poison(fighter, clock.time_ms);
        }
        if fighter.alive() {
            for (points, by) in fighter.pack.doses(clock.time_ms) {
                hits.push(Hit {
                    attacker: by,
                    target: id.0,
                    source: Source::Script {
                        damage_type: None,
                        damage: u16::from(points),
                        cast: false,
                        shot: None,
                        staged: false,
                    },
                    point: None,
                    direction: None,
                });
            }
        }
    }
    if hits.is_empty() {
        return;
    }
    // The companion leading the party (`lent`) is the first seat's body as
    // well: its player's aids are its own (Bao-Dur led to the old military
    // base's force fields and security doors on Telos).
    let lent = super::lent(&scripts.state.party);
    let leader_aids = actors
        .iter()
        .find(|(_, avatar, object, ..)| {
            object.is_none() && avatar.is_some_and(|a| a.0 == LEADER_SEAT)
        })
        .and_then(|(.., sheet, _, _)| *sheet)
        .map_or(0, |sheet| {
            sheet.0.flags
                & (crate::combat::sheet::flags::IMMORTAL | crate::combat::sheet::flags::MIGHTY)
        });
    // Who each character is, as the pipeline asks it.
    let who: Vec<(Sheet, Side)> = actors
        .iter()
        .map(|(id, avatar, object, sheet, _, fighting)| {
            // What runs on it (items, the Force's KOTOR effects) changes
            // what the pipeline reads.
            let mut sheet = effects::sheet_now_with_rules(
                sheet_of(*sheet, *object),
                &fighting.0,
                clock.time_ms,
                rulebook,
            );
            if let (Some(avatar), Some(_)) = (avatar, object) {
                sheet.flags |= aids(avatar.0);
            }
            // So is the character the first seat is switched to, while no
            // companion leads in its place (TSL's Mira, alone in Visquis's
            // pit against Hanharr).
            let switched = lent.is_none() && fighting.0.mind.driver == Some(LEADER_SEAT);
            if object.is_some() && (lent == Some(id.0) || switched) {
                sheet.flags |= leader_aids | aids(LEADER_SEAT);
            }
            let side = side_of(id.0, *avatar, &fighting.0, &sheet);
            (sheet, side)
        })
        .collect();
    // Attackers whose opener out of stealth a hit spent; those whose mind
    // trick a hit broke; those whose Shield Breaker strike landed.
    let mut spent = Vec::new();
    let mut broken = Vec::new();
    let mut shield_broken = Vec::new();
    let stage_plugins = level.0.stage_plugins();
    // Each hit in turn, a damage shield's blow back (`shields`) after the
    // rest.
    let mut next = 0;
    while let Some(&hit) = hits.get(next) {
        let index = next;
        next += 1;
        // A slice of a strike assessed earlier: its damage as it was dealt
        // out, past the target's guards already.
        let slice = sliced
            .iter()
            .find(|(at, _)| *at == index)
            .map(|(_, damage)| *damage);
        // One that found no character may have found a door or a
        // placeable (`objects`).
        let Some(at) = find(&actors, hit.target) else {
            battering.hit(&hit);
            continue;
        };
        let attacker = find(&actors, hit.attacker);
        // KOTOR II's enemy scaling: the dice of a scaled creature's weapon
        // hit count several times over, at the scaled creatures' own pace
        // (`combat::balance`); never a party member's.
        let mut hit = hit;
        // A beast's own attack (`strikes`): its claws or bite, nothing in
        // its hands.
        let strike = attacker.filter(|by| *by != at).is_some_and(|by| {
            let beast = actors[by]
                .2
                .and_then(|object| object.facts.as_ref())
                .is_some_and(|facts| facts.strike.is_some());
            let bare = matches!(
                held(&who[by].0, &actors[by].5.0).delivery,
                Delivery::Unarmed | Delivery::Baton
            );
            beast && bare && hit.source.is_weapon_like()
        });
        if let (
            Some(by),
            Source::Weapon {
                weapon, cadence_ms, ..
            },
        ) = (attacker, &mut hit.source)
            && !who[by].1.party
            && let Some(set) = actors[by]
                .2
                .and_then(|object| object.facts.as_ref())
                .zip(level.0.scripts())
                .and_then(|(facts, library)| library.experience().balance(facts.multiplier_set))
        {
            let spawn_level = match actors[by].5.0.spawn_player_level {
                0 => scripts.state.pc_level(),
                lvl => i32::from(lvl),
            };
            *weapon = set.weapon_with_rules(*weapon, spawn_level, rulebook);
            // A beast's attack deals the beasts' own damage a round
            // (`combat_action::strikes`), scaled or not.
            if !strike {
                *cadence_ms = crate::combat::balance::cadence_with_rules(*cadence_ms, rulebook);
            }
        }
        // A weapon's hit within its attacker's opener out of stealth
        // (`stealth::OPENER_MS`): on a target that has not perceived the
        // attacker it lands unaware (S14); the opener is spent.
        let opener = attacker
            .filter(|by| *by != at && hit.source.is_weapon_like())
            .filter(|by| actors[*by].5.0.covert.opener_until >= clock.time_ms)
            .map(|by| {
                spent.push(by);
                !scripts::perceived(&scripts.state, hit.target.0, hit.attacker.0)
            });
        let attacker_seat = attacker.and_then(|by| {
            super::keyed_by(actors[by].1.map(|avatar| avatar.0), actors[by].0.0, lent)
        });
        let (target_sheet, target_side) = who[at];
        let target_party = target_side.party;
        // A creature outside the party lands its attack on its target
        // whatever their standing, a faction friend too: KOTOR's attack and
        // its damage ask none (a script's `ActionAttack` on an ally).
        let relation = match attacker {
            Some(by) => {
                damage::strike_relation(repute, who[by].1, actors[by].5.0.target, target_side)
            }
            // The guns of a vehicle and the traps of nobody are no characters.
            None if scripts
                .state
                .reputation
                .protects(hit.attacker.0, hit.target.0) =>
            {
                Relation::Protected
            }
            None => Relation::Outsider { aimed: true },
        };
        let relation = hit.source.relation(relation);
        let delivery = |at: usize| held(&who[at].0, &actors[at].5.0).delivery;
        let attacker_delivery = attacker.map(delivery);
        let attacker_saber = matches!(attacker_delivery, Some(Delivery::Saber(_)));
        let attacker_blade = attacker_saber || attacker_delivery == Some(Delivery::Melee);
        let target_saber = matches!(delivery(at), Delivery::Saber(_));
        let attacker_origin = attacker.map(|by| actors[by].4.0.origin);
        // Speed's extra attacks a round scale a weapon hit's budget (C2),
        // as TSL's Juyo's do (`forms::extra_attacks`), each by half
        // (`effects::extra_attack_damage`).
        let extra = attacker.map_or(0, |by| {
            let theirs = &actors[by].5.0;
            effects::extra_attacks_with_rules(
                &theirs.force,
                &theirs.effects,
                clock.time_ms,
                rulebook,
            ) + crate::combat::forms::extra_attacks_with_rules(&who[by].0, rulebook)
        });
        let attacker_shield_breaker = attacker.is_some_and(|by| actors[by].5.0.shield_breaker);
        // A tough droid keeps its footing a while after it recovers from a
        // flinch (`death::footing_ms`).
        let footing_ms = death::footing_ms_with_rules(
            target_sheet.flags & flags::DROID != 0,
            actors[at]
                .2
                .and_then(|object| object.facts.as_ref())
                .map_or(0, |facts| facts.multiplier_set),
            actors[at].5.0.pain_until,
            rulebook,
        );
        // A creature its appearance gives no movement (`moverate` NOMOVE:
        // a turret) is pushed by no blow: KOTOR moves it not at all.
        // Nor is one in a grab: a grapple finisher holds both where it put
        // them (`world::grapples`).
        let immobile = super::immobile(actors[at].2) || actors[at].5.0.is_held();
        // An attacker is unseen when it is invisible (`Modifies::Invisibility`)
        // and its target does not see invisible creatures. The target loses
        // its Dexterity bonus to Defense against every hit from an unseen
        // attacker. The hit is also a sneak attack (`ambush`) while the
        // attacker's invisibility is a normal one. The attacker's attack ends
        // a normal invisibility, so only its opening hit is a sneak attack.
        // An invisibility of another type does not end, and its hits are not
        // sneak attacks.
        let (unseen, ambush) = attacker
            .filter(|by| *by != at)
            .filter(|_| {
                !actors[at].5.0.effects.sees_invisible(clock.time_ms)
                    && !target_sheet
                        .gear
                        .has(crate::combat::gear::traits::TRUE_SEEING)
            })
            .map_or((false, false), |by| {
                actors[by].5.0.effects.invisible(clock.time_ms)
            });
        // What the attacker's feats add to hit for where the fight stands
        // (`Blow::aim`): Dual Strike's when another of its side attacks the
        // target too, Close Combat's with a ranged weapon at short range.
        let aim = match (hit.source.weapon(), attacker, attacker_origin) {
            (Some(weapon), Some(by), Some(from)) if by != at => {
                let feats = &who[by].0.feats;
                let teamed = (0..actors.len()).any(|other| {
                    other != by
                        && other != at
                        && actors[other].5.0.alive()
                        && actors[other].5.0.target == Some(hit.target)
                        && crate::module::relation(repute, who[by].1, who[other].1)
                            == Relation::Party
                });
                let apart = math::length(math::sub(from, actors[at].4.0.origin));
                let close = crate::combat::passive::close_combat_with_rules(
                    feats,
                    &weapon,
                    apart * collision::UNIT,
                    rulebook,
                );
                let dual = crate::combat::passive::dual_strike_with_rules(feats, rulebook);
                close + if teamed { dual } else { 0 }
            }
            _ => 0,
        };
        let (_, avatar, _, _, player, fighting) = &mut actors[at];
        // A body a seat plays (`world::played`) never flinches. It is caught
        // unaware only by an attacker's opener out of stealth mode or by an
        // unseen attacker's opening hit (`ambush`).
        let played = super::played(hit.target, *avatar, lent);
        let member = match (target_party, avatar.is_some()) {
            (false, _) => damage::Member::Outsider,
            (true, false) => damage::Member::Companion,
            (true, true) => damage::Member::Player,
        };
        // The dead take nothing more; the downed nothing but the story's
        // death of a companion.
        let death = hit.source.is_death();
        let can_be_hit = fighting.0.alive() || fighting.0.unconscious();
        if !can_be_hit && !(death && fighting.0.downed() && member.dies_of_death()) {
            continue;
        }
        // In a move of a mod only the other character of it can hurt somebody whom the mod keeps
        // safe. The story's death goes on.
        let lock = fighting.0.lock;
        let is_partner = lock.is_some_and(|lock| lock.partner == Some(hit.attacker));
        if lock.is_some_and(|lock| lock.is_safe()) && !is_partner && !death {
            continue;
        }
        let was_down = fighting.0.downed() || fighting.0.unconscious();
        // A sneak attack: a weapon's hit on one who cannot answer it. A
        // `[sim]` mod's blow (`Source::PreResolved`) rolled its own.
        let sneak = match (hit.source.weapon().is_some(), attacker, attacker_origin) {
            (true, Some(by), Some(from)) if by != at => {
                let force = &fighting.0.force;
                let exposure = specials::Exposure {
                    behind: specials::behind(player.0.origin, player.0.view[1], from),
                    held: force.stunned(clock.time_ms)
                        || force.gripped_by.is_some()
                        || fighting.0.saber.floored(),
                    unaware: opener == Some(true)
                        || ambush
                        || !played
                            && (fighting.0.target.is_none()
                                || fighting.0.mind.aware_at > clock.time_ms),
                    distance: math::length(math::sub(from, player.0.origin)),
                };
                specials::sneak_dice_with_rules(&who[by].0, &target_sheet, exposure, rulebook)
            }
            _ => 0,
        };
        if let Some(seat) = attacker_seat.filter(|_| sneak > 0) {
            notices.0.push((
                seat,
                crate::notice::Notice::Line(locks::lines::SNEAK_ATTACK),
            ));
        }
        let ps = &mut player.0;
        let half = motion::HALF_WIDTH;
        let [x, y, z] = ps.origin;
        let location = hit.point.map_or(Location::None, |point| {
            location::locate_with_rules(
                point,
                [x - half, y - half, z + motion::SOLE_Z],
                [x + half, y + half, z + ps.maxs_z],
                ps.view[1],
                rulebook,
            )
        });
        let blow = Blow {
            attacker: Some(hit.attacker),
            relation,
            source: hit.source,
            location,
            direction: hit.direction,
            sneak,
            aim,
        };
        // KOTOR's defence penalty for the round after a feat attack; the
        // immunities to criticals and sneak attacks its effects give (its
        // items' are on its sheet).
        // TSL's Form defends against its own target or another
        // (`forms::defence`).
        let targeted = fighting.0.target == Some(hit.attacker);
        let mut defending =
            crate::combat::forms::defending_with_rules(&target_sheet, targeted, rulebook);
        if unseen {
            let dex = target_sheet.dex_defence().max(0);
            defending.defence = defending.defence.saturating_sub(dex.min(127) as i8);
        }
        let (_, exposed) = fighting.0.shooting.exposed(clock.time_ms);
        defending.defence = defending.defence.saturating_add(exposed);
        for kind in [gear::immunity::CRITICAL_HIT, gear::immunity::SNEAK_ATTACK] {
            if fighting.0.effects.immune_to(kind, clock.time_ms) {
                defending.gear.immune |= 1 << kind;
            }
        }
        let hit_spell = hit_spells
            .iter()
            .find_map(|&(at, sp)| (at == index).then_some(sp))
            .unwrap_or(0);
        let mut comp_writes = Vec::new();
        let assessed = match (slice, hit.source) {
            (Some(damage), Source::Script { damage_type, .. }) => damage::Assessed {
                outcome: crate::combat::Outcome::Hit,
                damage,
                push: None,
                saved: false,
                damage_type,
                // The strike's first assessment ran the damage hooks and
                // took their status request.
                status: None,
            },
            _ => damage::assess_with_rules(
                &blow,
                attacker.map(|by| &who[by].0),
                &defending,
                level.0.friendly_fire,
                level.0.game(),
                &mut streams.authority,
                rulebook,
                crate::hooks::DamageSite {
                    hooks: &hooks.damage,
                    target: hit.target,
                    effects: Some(&fighting.0.effects),
                    now: clock.time_ms,
                    spell: hit_spell,
                    components: Some(&mod_components),
                    writes: Some(&mut comp_writes),
                },
            ),
        };
        let surprised = fighting.0.target.is_none();
        // A hit makes anyone aware at once.
        fighting.0.mind.aware_at = fighting.0.mind.aware_at.min(clock.time_ms);
        let saved = assessed.saved;
        let mut assessed = assessed;
        // A blade turns a beast's attack (`CombatStageExt::strike_block`): no
        // damage, no push, and the attacker hears it was parried.
        if let (true, Some(by), Some(from), Some(weapon)) =
            (strike, attacker, attacker_origin, hit.source.weapon())
            && assessed.outcome != crate::combat::Outcome::Refused
        {
            let rules = scene_held.saber_rules(&talking.0, hit.target, saber_rules.0);
            let blow = sim_world::StrikeBlow {
                from,
                at: hit.point.unwrap_or(from),
                stronger: who[by].0.modifier(crate::combat::sheet::Ability::Strength)
                    - target_sheet.modifier(crate::combat::sheet::Ability::Strength),
                critical: assessed.outcome == crate::combat::Outcome::Critical,
                chance: damage::chance_with_rules(
                    &who[by].0,
                    &weapon,
                    &defending,
                    level.0.game(),
                    rulebook,
                ),
            };
            if sim_world::combat_stages(&stage_plugins).any(|plugin| {
                plugin.strike_block(
                    (rules, played),
                    &mut fighting.0,
                    ps,
                    &target_sheet,
                    blow,
                    clock.time_ms,
                    &mut streams.authority,
                    rulebook,
                )
            }) {
                assessed.outcome = crate::combat::Outcome::Parried;
                assessed.damage = 0;
                assessed.push = None;
            }
        }
        let parried = assessed.outcome == crate::combat::Outcome::Parried;
        // Nothing stands between the story and its death, nor between a
        // slice and its target: its strike met the guards whole.
        if !death && slice.is_none() {
            // The options' damage multipliers come first. A blow the story
            // stages keeps its number, so a scene plays out as written.
            if hit.source.scales_difficulty() {
                assessed.damage =
                    damage_taken
                        .0
                        .scaled_with_rules(assessed.damage, target_party, rulebook);
            }
            // After the pipeline, in order: speed's extra attacks scale a
            // weapon hit's budget (C2); an energy shield takes what it covers,
            // until spent; a battle stim's vitality goes before hit points;
            // protect turns its share of the rest (paid from FP); rage last.
            if extra > 0 && hit.source.weapon().is_some() {
                assessed.damage =
                    effects::extra_attack_damage_with_rules(assessed.damage, extra, rulebook);
            }
            if let Some(weapon) = hit.source.weapon() {
                if !weapon.delivery.ranged()
                    && !parried
                    && assessed.outcome != crate::combat::Outcome::Refused
                    && attacker_shield_breaker
                    && let Some(by) = attacker
                    && by != at
                    && !shield_broken.contains(&by)
                {
                    shield_broken.push(by);
                    fighting.0.pack.shield = None;
                }
                assessed.damage = reduced(
                    &mut fighting.0,
                    assessed.damage,
                    (assessed.damage_type, weapon.enhancement),
                    clock.time_ms,
                );
            }
            // A `[sim]` mod that applied the target's shield itself said how
            // much the shield took. The shield loses that many points and
            // the blow keeps its damage.
            match hit.source.mod_mitigated() {
                Some(drain) => {
                    if let Some(shield) = fighting.0.pack.shield.as_mut() {
                        shield.drain(drain);
                    }
                }
                None => {
                    assessed.damage -= items::absorb_with_rules(
                        &mut fighting.0.pack,
                        assessed.damage_type.map(usize::from),
                        assessed.damage,
                        rulebook,
                    );
                }
            }
            assessed.damage -= fighting.0.pack.soak(assessed.damage);
            let guard = fighting.0.force;
            // JA's damage prevention stands in for Force Aura, Force Shield
            // and Force Armor only where the power's script did not apply
            // KOTOR's own bonuses (QUIRKS.md Q-0753).
            let scripted_guard = fighting
                .0
                .effects
                .scripted(force::Power::Protect, clock.time_ms);
            if guard.protect_until > clock.time_ms
                && !scripted_guard
                && fighting.0.fp > 0
                && assessed.damage > 0
            {
                let (prevented, paid) = force::protect_with_rules(
                    guard.protect_level,
                    assessed.damage,
                    target_sheet.max_hp,
                    fighting.0.fp,
                    target_sheet.force_points(),
                    rulebook,
                );
                assessed.damage -= prevented;
                fighting.0.fp -= paid;
            }
            // Rage (I23 4.6.9): a character's hit ÷ (level + 1), and it can
            // kill (QUIRKS.md Q-0044, fixed).
            let rage = guard.raging(clock.time_ms);
            if rage > 0 && attacker.is_some() && assessed.damage > 0 {
                assessed.damage = (assessed.damage / (i32::from(rage) + 1)).max(1);
            }
        }
        // A weapon's on-hit properties, rolled on a hit that landed: a
        // death takes the rest of its hit points with the blow, the rest
        // once it has landed.
        let struck = match hit.source {
            Source::Weapon {
                weapon,
                cadence_ms,
                share: part,
                ..
            } if attacker.is_some_and(|by| by != at)
                && !parried
                && assessed.outcome != crate::combat::Outcome::Refused =>
            {
                // A hit worth less than a round (a chained punch) rolls that
                // share of each chance: its cadence's thousandths of a round.
                let round_ms = rulebook.combat.timing.round_ms;
                let share = match weapon.delivery {
                    crate::combat::Delivery::Unarmed | crate::combat::Delivery::Baton => {
                        (u64::from(cadence_ms) * 1000 / round_ms).min(1000)
                    }
                    _ => 1000,
                } as u32;
                let mut struck = gear::on_hits_with_rules(
                    &weapon,
                    &target_sheet,
                    &fighting.0,
                    (clock.time_ms, share),
                    &mut streams.authority,
                    rulebook,
                );
                if let Some(by) = attacker {
                    let feat_share = gear::round_share_with_rules(cadence_ms, part, rulebook);
                    struck.extend(gear::feat_on_hits_with_rules(
                        &who[by].0,
                        &weapon,
                        &target_sheet,
                        &fighting.0,
                        (clock.time_ms, feat_share),
                        &mut streams.authority,
                        rulebook,
                    ));
                }
                struck
            }
            Source::PreResolved(pre)
                if pre.weapon_like
                    && attacker.is_some_and(|by| by != at)
                    && !parried
                    && assessed.outcome.lands() =>
            {
                let by = attacker.unwrap();
                let att_sheet = &who[by].0;
                let weapon = if pre.off_hand {
                    att_sheet.weapons[1].unwrap_or_else(|| att_sheet.main_weapon())
                } else {
                    att_sheet.main_weapon()
                };
                let mut struck = gear::on_hits_with_rules(
                    &weapon,
                    &target_sheet,
                    &fighting.0,
                    (clock.time_ms, 1000),
                    &mut streams.authority,
                    rulebook,
                );
                if pre.first_attack {
                    struck.extend(gear::feat_on_hits_with_rules(
                        att_sheet,
                        &weapon,
                        &target_sheet,
                        &fighting.0,
                        (clock.time_ms, 1000),
                        &mut streams.authority,
                        rulebook,
                    ));
                }
                struck
            }
            _ => Vec::new(),
        };
        if struck.contains(&gear::Struck::Death) {
            assessed.damage = assessed.damage.max(fighting.0.hp);
        }
        // A lightning or drain strike's first slice now, the rest later.
        if streamed.contains(&index)
            && assessed.damage > 0
            && assessed.outcome != crate::combat::Outcome::Refused
        {
            assessed.damage = fighting.0.force.stream(
                hit.attacker,
                Flow::Hurt(assessed.damage_type),
                assessed.damage,
                slices,
                pace,
            );
        }
        let resolved = damage::apply(
            &blow,
            assessed,
            &target_sheet,
            &mut fighting.0,
            clock.time_ms,
            clock.tick,
            member,
        );
        // The status a damage hook asked for, on a blow that was not
        // parried, on a target that still stands.
        if let Some(status) = assessed.status.filter(|_| !parried && fighting.0.alive()) {
            crate::hooks::put_status(
                &mut fighting.0,
                status,
                hit.attacker,
                &mut scripts.state.next_effect,
                clock.time_ms,
            );
        }
        if !parried && fighting.0.alive() && !comp_writes.is_empty() {
            for (mod_index, write) in comp_writes {
                mod_components.apply_writes(mod_index, hit.target, &[write]);
            }
        }
        // A creature with Min1HP takes a blow's damage, but its hit points
        // stop at 1. Its damaged script still runs for the part the floor
        // held, so a script waiting for 1 HP sees the creature there on the
        // next blow. TSLRCM's Visas Marr yields so (`k_visas_damage`, #571).
        // Its first run at half health or less only marks that, so a blow
        // that took her from over half to 1 HP ran that part alone. Before
        // this, no later blow took any hit points, so the script never ran
        // again and the fight never ended.
        let held = assessed.damage.saturating_sub(resolved.damage);
        let min_one_held =
            held > 0 && !death && target_sheet.flags & crate::combat::sheet::flags::MIN_ONE_HP != 0;
        let scripted_cutscene_attack = scene_held.world
            && matches!(hit.source, Source::Weapon { .. })
            && scripts
                .state
                .actions
                .get(&hit.attacker.0)
                .is_some_and(|queue| {
                    queue.first().is_some_and(|queued| {
                        matches!(
                            queued.action,
                            crate::script::actions::Action::Attack { target, .. }
                                if target.0 == hit.target.0
                        )
                    })
                });
        if let Some(watched) = scripts.state.watch.seen.get_mut(&hit.target.0) {
            if min_one_held {
                watched.hp = watched.hp.max(fighting.0.hp.saturating_add(held));
            }
            if (hit.source.stages_death() && !death) || scripted_cutscene_attack {
                let staged_part =
                    resolved
                        .damage
                        .saturating_add(if min_one_held { held } else { 0 });
                if staged_part > 0 {
                    watched.staged_damage = watched.staged_damage.saturating_add(staged_part);
                }
            }
        }
        let assassin_share = match hit.source {
            Source::Weapon {
                cadence_ms,
                share: part,
                ..
            } => Some(gear::round_share_with_rules(cadence_ms, part, rulebook)),
            Source::PreResolved(pre)
                if pre.weapon_like
                    && pre.first_attack
                    && pre.delivery.is_some_and(Delivery::ranged) =>
            {
                Some(1000)
            }
            _ => None,
        };
        if assessed.outcome == crate::combat::Outcome::Critical
            && fighting.0.alive()
            && !parried
            && let (Some(by), Some(share)) = (attacker, assassin_share)
            && by != at
        {
            let loss = gear::assassin_protocol_loss_with_rules(
                &who[by].0,
                &target_sheet,
                fighting.0.hp,
                share,
                &mut streams.authority,
                rulebook,
            );
            if loss > 0 {
                fighting.0.hp = fighting.0.hp.saturating_sub(loss);
                if target_sheet.flags & crate::combat::sheet::flags::MIN_ONE_HP != 0
                    && fighting.0.hp == 100
                    && let Some(watched) = scripts.state.watch.seen.get_mut(&hit.target.0)
                {
                    watched.hp = watched.hp.max(fighting.0.hp.saturating_add(loss));
                }
            }
        }
        if fighting.0.alive() {
            for effect in struck {
                let weary = struck_by(
                    &mut fighting.0,
                    effect,
                    hit.attacker,
                    clock.time_ms,
                    &level.0,
                    rulebook,
                );
                if weary {
                    float(
                        &mut progressed,
                        &level,
                        hit.target,
                        FEEDBACK_IMMUNE,
                        clock.time_ms,
                    );
                }
            }
        }
        // Only an attack puts the target in combat (`Resolved::attacked`).
        // A neutral creature the player's blade passes through takes no
        // harm and stays out of combat. Its end-of-round script never runs
        // (Zhar's sets the Jedi trials to their end on Dantooine, #341).
        if resolved.attacked && !fighting.0.unconscious() {
            fighting.0.combat_until = clock.time_ms + rulebook.combat.timing.combat_ms;
        }
        // Damage can end a move of a mod and wake the unconscious (`world::mod_interact`).
        if resolved.damage > 0 {
            let is_third = !is_partner && hit.attacker != hit.target;
            if let Some(lock) = fighting.0.lock.as_mut().filter(|lock| lock.breaks())
                && is_third
            {
                lock.until_ms = 0;
            }
            if let Some(faint) = fighting.0.faint.as_mut().filter(|of| of.wakes_on_damage) {
                faint.until_ms = Some(0);
            }
        }
        let is_silent = hit.source.is_silent();
        if is_silent {
            let until = u32::try_from(clock.time_ms / 1000 + HUSHED_S).unwrap_or(u32::MAX);
            let key = (hit.target.0, crate::script::last::HUSHED);
            scripts.state.last.insert(key, until);
        }
        // The damage's types and what it took (`GetDamageDealtByType`):
        // both executables' `OnApplyDamage` keep, for each damage type, the
        // total the damage took after resistances if it was of that type,
        // until the next damage. The story's death is no damage effect, and
        // a missed, dodged, parried or refused blow dealt no damage.
        if !death && resolved.outcome.lands() {
            let last = &mut scripts.state.last;
            let types = assessed.damage_type.map_or(0, |row| 1u32 << row);
            let whole =
                (resolved.damage + crate::script::HUNDREDTHS / 2) / crate::script::HUNDREDTHS;
            last.insert((hit.target.0, crate::script::last::DAMAGE_TYPES), types);
            last.insert(
                (hit.target.0, crate::script::last::DAMAGE_DEALT),
                whole.max(0) as u32,
            );
        }
        // How the attacker's blow came out, for its AI (`GetLastAttackResult`).
        if hit.source.is_weapon_like() {
            let key = (hit.attacker.0, crate::script::last::ATTACK_RESULT);
            scripts.state.last.insert(key, resolved.outcome as u32);
        }
        // Pre-existing Fear ends on damage (C11); checked before a blast's own
        // secondary effect so Plasma Grenade's newly inflicted Fear stays active.
        let fear = &mut fighting.0.force;
        if fear.hold == Hold::Fear && resolved.damage > 0 {
            fear.hold = Hold::Stun;
            let end = fear.stunned_until;
            fear.release(clock.time_ms);
            end_looks(&mut fighting.0, end, clock.time_ms);
        }
        // A blast's secondary effect, unless a save spared it.
        if let Source::Blast { row } = hit.source
            && let Some(effect) = grenades::effect_with_rules(row, rulebook)
            && resolved.outcome != crate::combat::Outcome::Refused
            && !resolved.died
            && !resolved.downed
            && !(saved && effect.save_spares)
        {
            let weary = grenades::afflict_with_rules(
                &mut fighting.0,
                effect.secondary,
                effect.dc,
                hit.attacker,
                clock.time_ms,
                rulebook,
            );
            if weary {
                float(
                    &mut progressed,
                    &level,
                    hit.target,
                    FEEDBACK_IMMUNE,
                    clock.time_ms,
                );
            }
        }
        // A mind trick or a droid's scramble breaks on any damage, and on
        // another's attack reaching it.
        let attacked = attacker.is_some_and(|by| by != at) && hit.source.is_attack();
        if (resolved.damage > 0 || attacked) && break_fragile(&mut fighting.0, clock.time_ms) {
            broken.push(at);
        }
        // A weapon's kill feeds its attacker's Fury.
        let killed = resolved.died && hit.source.is_weapon_like();
        // A death KOTOR stages plays its dying clip where it stands.
        // KOTOR's rules: a blow it stages pushes nothing and makes no JA
        // flinch (a scene's blow plays its own reaction, `blows::HURT`).
        let scene =
            scene_held.scene(&talking.0, hit.target) || scene_held.scene(&talking.0, hit.attacker);
        let staged = death::in_place(&hit.source, scene, fighting.0.saber.floored());
        let in_place = resolved.died && !was_down && staged;
        // A hit does not turn aside a body that a script's push slides back.
        let sliding = slide::sliding(ps);
        if let Some((push, timer)) = resolved.push.filter(|_| !staged && !immobile && !sliding) {
            ps.velocity = math::add(ps.velocity, push);
            if ps.hold_ms == 0 {
                ps.hold_ms = timer;
                ps.flags |= motion::motion_flags::KNOCKBACK_HOLD;
            }
        }
        if in_place {
            ps.velocity = [0.0; 3];
            fighting.0.acting = Some(death::dying(clock.time_ms));
        }
        // A fall plays a death; a downed body that dies already lies.
        let skip_ja_flinch = fighting.0.lock.is_some()
            || sim_modes.replaced_now(crate::hooks::ModeCaps::COMBAT_ACTION, scene_held.world);
        if resolved.downed || (resolved.died && !was_down) {
            ps.flags |= motion::motion_flags::DEAD;
            let equivalent = resolved.damage / i32::from(target_sheet.max_hp.max(1));
            let moving = ps.velocity != [0.0; 3];
            let anim = death::pick(
                location,
                equivalent,
                moving,
                attacker_saber,
                &mut streams.authority,
            );
            motion::react(ps, &level.0.anims, anim, false);
        } else if !played
            && !staged
            && !skip_ja_flinch
            && resolved.damage > 0
            && clock.time_ms >= fighting.0.pain_until + footing_ms
        {
            // Under the duel modes a blade's graze flinches by the chance
            // alone (`rules::combat::flinch::BLADE_SHARE`); JA's every blade
            // blow flinches, and a scene plays by JA's. For multi-swing moves
            // whose cadence is longer than a whole roll, scale `share` by
            // `pace(cadence_ms).max(1000)` so a full kata/spin pass counts as a
            // real cut rather than a graze.
            let cut = match hit.source {
                Source::Weapon {
                    cadence_ms, share, ..
                } if saber_rules.0.duel() && !scene => {
                    let effective = i64::from(share)
                        * crate::combat::damage::pace_with_rules(cadence_ms, rulebook).max(1000)
                        / 1000;
                    effective >= i64::from(rulebook.combat.flinch.blade_share)
                }
                _ => true,
            };
            // A shot that is not a blade's flinches by its share of one
            // KOTOR attack, as its damage is (`rules::combat::flinch`).
            let share = match hit.source {
                Source::Weapon { cadence_ms, .. } if !attacker_blade => {
                    crate::combat::damage::pace_with_rules(cadence_ms, rulebook).min(1000)
                }
                _ => 1000,
            };
            let chance = death::pain_chance_with_rules(
                resolved.damage,
                fighting.0.hp,
                target_sheet.max_hp,
                surprised,
                attacker_blade && cut,
                target_sheet.flags & flags::DROID != 0,
                share,
                rulebook,
            );
            // Spins, specials, knockdowns, rolls and flips go on.
            if i64::from(streams.authority.below(1000)) < chance && !motion::shrugs_off_pain(ps) {
                let anim = death::pain(location, target_saber, &mut streams.authority);
                motion::react(ps, &level.0.anims, anim, false);
                let length = level.0.anims.get(anim).length_ms().max(0) as u64;
                fighting.0.pain_until = clock.time_ms + length;
                fighting.0.weapon_wait_ms = 0;
                // The next swing is a quick one when the character has the fast
                // style unlocked, and the move in hand is dropped (as JA's NPCs
                // do in pain); a pair, a staff, or a fighter without fast keeps
                // its style.
                let hand = fighting.0.hand;
                let saber = &mut fighting.0.saber;
                if saber.style.is_some_and(Style::is_single) {
                    let target_kit =
                        Kit::of_with_styles(&target_sheet, rulebook, level.0.style_unlocks());
                    if target_kit.blade(hand).is_some_and(|blade| {
                        target_kit.level_with_rules(Style::Fast, blade, rulebook) > 0
                    }) {
                        saber.style = Some(Style::Fast);
                    }
                    saber.current_move = SaberMove::READY;
                }
            }
        }
        // Each damage shield on it strikes back at a melee attacker whose
        // blow landed (TSL's `ResolveDamageShields`).
        let landed = matches!(
            resolved.outcome,
            crate::combat::Outcome::Hit
                | crate::combat::Outcome::Critical
                | crate::combat::Outcome::Automatic
        );
        if attacker_blade
            && landed
            && attacker.is_some_and(|by| by != at)
            && hit.source.triggers_shields()
        {
            let back: Vec<Hit> = fighting
                .0
                .effects
                .shields(clock.time_ms)
                .map(|shield| shield_blow_with_rules(shield, hit, &mut streams.authority, rulebook))
                .collect();
            hits.extend(back);
        }
        if let Some(by) = attacker {
            let theirs = &mut actors[by].5.0;
            // The story's death is no fight of its giver's, and a silent blow is none either.
            if !death && !is_silent {
                theirs.combat_until = clock.time_ms + COMBAT_MS;
            }
            // A normal invisibility ends as its bearer attacks.
            if attacked && theirs.effects.invisible(clock.time_ms).1 {
                let ids: Vec<u32> = theirs
                    .effects
                    .running(clock.time_ms)
                    .filter(|l| {
                        l.modifies == effects::Modifies::Invisibility
                            && l.amount == effects::INVISIBLE_NORMAL
                    })
                    .map(|l| l.id)
                    .collect();
                for id in ids {
                    effects::remove(theirs, Some(id), clock.time_ms);
                }
            }
            if killed && by != at {
                let effects = &mut theirs.effects;
                effects.fury = effects
                    .fury
                    .map(|kills| (kills + 1).min(rulebook.force_effects.fury.most));
            }
        }
    }
    for by in spent {
        actors[by].5.0.covert.opener_until = 0;
    }
    for by in shield_broken {
        actors[by].5.0.shield_breaker = false;
    }
    for at in broken {
        let (id, .., fighting) = &mut actors[at];
        settle_effects(
            id.0,
            &mut fighting.0,
            &mut scripts.state,
            &mut states_ended.0,
            (clock.time_ms, clock.tick),
        );
    }
}

/// Clears `fighter`'s (`id`'s) actions as a KOTOR state taking hold or a
/// faction changing does (`ClearAllActions`): its queue, what it plays, its
/// chase of a foe out of sight. The queue goes as a script's clear does
/// (`State::clear_queue`), its host none: a queued pause or resume names
/// the conversation it acts on (`Action::Hold::talk`).
pub(super) fn clear_actions(id: SimId, fighter: &mut Fighter, state: &mut crate::script::State) {
    let none = script_ncs::vm::ObjectId::INVALID;
    state.clear_queue(script_ncs::vm::ObjectId(id.0), [none; 2]);
    // A move of a mod goes on, and an unconscious creature goes on lying there.
    if fighter.lock.is_none() && !fighter.unconscious() {
        fighter.acting = None;
    }
    fighter.mind.last_seen = None;
    fighter.mind.walker = None;
}

/// The global TSL's confusion powers set while their faction modifier
/// runs, by spell row (Force Confusion, Beast Confusion, Droid
/// Confusion), set back to 0 as it ends.
pub(super) fn confusion_global(spell: u16) -> Option<&'static str> {
    match spell {
        200 => Some("000_Human_Conf_Active"),
        184 => Some("000_Beast_Conf_Active"),
        269 => Some("000_Droid_Conf_Active"),
        _ => None,
    }
}

/// Settles `fighter`'s (`id`'s) lasting effects at `now` (step `tick`;
/// `effects::settle`): a state that ended runs its end-of-round script
/// (`ended`) where it does; one taking hold clears its actions and shows
/// its visual for its time, as a copy of its effect (its id: removing it
/// ends both); a faction modifier that ended gives the faction back, clears
/// its actions and sets its power's global to 0.
pub(super) fn settle_effects(
    id: SimId,
    fighter: &mut Fighter,
    state: &mut crate::script::State,
    ended: &mut Vec<SimId>,
    (now, tick): (u64, u64),
) {
    let settled = effects::settle(fighter, now);
    if settled.ended.is_some_and(effects::state::ends_round) {
        ended.push(id);
    }
    let mut clear = false;
    if let Some(took) = settled.took {
        clear = true;
        if let Some(row) = effects::state::visual(took.of) {
            let lasting = effects::Lasting {
                modifies: effects::Modifies::Visual,
                amount: row as i16,
                of: 0,
                at: now,
                third: 0,
                ..took
            };
            effects::add(fighter, lasting, now);
            let ms = took.until.saturating_sub(now).min(u64::from(u32::MAX)) as u32;
            let visual = crate::combat::fighter::Visual {
                row,
                ms,
                beam: false,
                part: 0,
            };
            let by = Some(SimId(took.by));
            fighter.record(crate::combat::fighter::Event::visual(
                visual, by, None, tick,
            ));
        }
    }
    for (faction, spell) in settled.restored {
        fighter.faction = Some(faction);
        clear = true;
        if let Some(name) = confusion_global(spell) {
            crate::script::set_global(&mut state.numbers, name, 0);
        }
    }
    if clear {
        clear_actions(id, fighter, state);
    }
}

/// `feedbacktext.2da`'s rows that float over a held character: "Immune"
/// over one refused for its recent holds, "Saved" over one that broke free.
const FEEDBACK_IMMUNE: usize = 1;
const FEEDBACK_SAVED: usize = 2;

/// Floats `feedbacktext.2da` row `row` over `over` from `now`.
fn float(progressed: &mut super::Progressed, level: &Static, over: SimId, row: usize, now: u64) {
    let strref = level
        .0
        .scripts()
        .and_then(|library| library.presentation().feedback.get(row).copied())
        .unwrap_or(0);
    std::sync::Arc::make_mut(&mut progressed.0)
        .feedback
        .push(crate::snapshot::Feedback {
            over: over.0,
            strref,
            at_ms: now,
        });
}

/// How a script's hold on `actors[at]` by `by` until `until` takes hold
/// (C11): `None` for a story's (a choke, a permanent hold, one whose
/// creator is not hostile to its target), else the save it rolls each
/// round when the script asked none: the creator's power DC
/// (`force::save_dc`, `GetSpellSaveDC`), with Fortitude for a stun, a
/// paralysis and a droid's stun, Reflex for a whirlwind, and Will for fear
/// and sleep.
#[allow(clippy::type_complexity)]
fn hold_kind(
    actors: &[(
        &Id,
        Option<&Avatar>,
        Option<&Object>,
        Option<&PlayerSheet>,
        Mut<Player>,
        Mut<Fighting>,
    )],
    scripts: &crate::script::State,
    level: &Static,
    (at, by): (usize, SimId),
    (hold, until): (Hold, u64),
    rulebook: &rules::RuleBook,
) -> Option<HoldSave> {
    let caster = actors.binary_search_by_key(&by, |(own, ..)| own.0).ok()?;
    if hold == Hold::Choke || until == u64::MAX {
        return None;
    }
    let repute = (level.0.module.as_ref()).map(|module| module.repute.with(&scripts.reputation));
    let side = |at: usize| {
        let (id, avatar, object, sheet, _, fighting) = &actors[at];
        side_of(id.0, *avatar, &fighting.0, &sheet_of(*sheet, *object))
    };
    if crate::module::relation(repute, side(caster), side(at)) != Relation::Hostile {
        return None;
    }
    let (_, _, object, sheet, ..) = &actors[caster];
    let index = match hold {
        Hold::Fear | Hold::Sleep => 2,
        Hold::Whirlwind => 1,
        _ => 0,
    };
    Some(HoldSave {
        index,
        dc: crate::combat::force::save_dc_with_rules(&sheet_of(*sheet, *object), rulebook),
    })
}

/// A roll to break free as the game's saving throw line.
fn save_notice(rolled: crate::combat::force::Struggled) -> crate::notice::Notice {
    let save = match rolled.save.index {
        0 => locks::lines::FORTITUDE_SAVE,
        1 => locks::lines::REFLEX_SAVE,
        _ => locks::lines::WILL_SAVE,
    };
    let clamp = |value: i32| value.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    crate::notice::Notice::Save {
        save,
        roll: rolled.roll.clamp(0, i32::from(u8::MAX)) as u8,
        total: clamp(rolled.total),
        dc: clamp(rolled.save.dc),
        success: rolled.saved,
    }
}

/// Ends the looks of a hold that ended early at `now` (a save, a fear's
/// damage): its icons and visuals, which were to last until its `end`.
fn end_looks(fighter: &mut Fighter, end: u64, now: u64) {
    if end <= now {
        return;
    }
    for slot in &mut fighter.effects.lasting {
        if slot.is_some_and(|l| {
            l.until == end
                && matches!(
                    l.modifies,
                    effects::Modifies::Icon | effects::Modifies::Visual
                )
        }) {
            *slot = None;
        }
    }
}

/// Ends every mind trick and droid's scramble on `fighter` at `now`
/// (`effects::state::fragile`; their visuals with them); whether there was
/// one.
pub(super) fn break_fragile(fighter: &mut Fighter, now: u64) -> bool {
    let ids: Vec<u32> = fighter
        .effects
        .running(now)
        .filter(|l| l.modifies == effects::Modifies::State && effects::state::fragile(l.of))
        .map(|l| l.id)
        .collect();
    for id in &ids {
        effects::remove(fighter, Some(*id), now);
    }
    !ids.is_empty()
}

/// What is left of `damage` (hundredths) of `(type row, enhancement)`
/// after the damage reduction holding on `fighter` (TSL's
/// `DoDamageReduction`): the highest amount alone, on physical damage of a
/// weapon whose enhancement is below its power. A limit is drained by the
/// whole blow first, whatever its power: one the blow spends ends the
/// effect, and takes off only what was left of it.
pub fn reduced(
    fighter: &mut Fighter,
    damage: i32,
    (row, enhancement): (Option<u8>, u8),
    now: u64,
) -> i32 {
    let physical = row.is_some_and(|row| row <= crate::combat::sheet::type_rows::SLASHING);
    let Some(slot) = fighter.effects.reduction(now).filter(|_| physical) else {
        return damage;
    };
    let Some(reduction) = fighter.effects.lasting[slot] else {
        return damage;
    };
    let whole = (damage / 100).max(0) as u32;
    let mut off = i32::from(reduction.amount);
    if reduction.third > 0 {
        if reduction.third > whole {
            if let Some(lasting) = fighter.effects.lasting[slot].as_mut() {
                lasting.third = reduction.third - whole;
            }
        } else {
            off = reduction.third as i32;
            effects::remove(fighter, Some(reduction.id), now);
        }
    }
    if enhancement >= reduction.of {
        return damage;
    }
    (damage - off * 100).max(0)
}

/// A damage shield's blow back at the one whose blow `hit` landed: its
/// points and its bonus (`rules::force_effects::damage_shield`), of its
/// damage type's row (the highest flag set; none past the rows).
#[cfg(feature = "probes")]
pub fn shield_blow(shield: &effects::Lasting, hit: Hit, rng: &mut crate::rng::SimRng) -> Hit {
    shield_blow_with_rules(shield, hit, rng, &rules::DEFAULTS)
}

/// [`shield_blow`] reading a live [`rules::RuleBook`].
pub(super) fn shield_blow_with_rules(
    shield: &effects::Lasting,
    hit: Hit,
    rng: &mut crate::rng::SimRng,
    book: &rules::RuleBook,
) -> Hit {
    let ds = &book.force_effects.damage_shield;
    let bonus = match shield.of {
        0 => 0,
        flat if flat < ds.flat_below => i32::from(flat),
        dice => {
            let pair = usize::from(dice - ds.flat_below) * 2;
            match ds.bonus_dice.get(pair..pair + 2) {
                Some(&[count, sides]) => (0..count)
                    .map(|_| rng.below(u32::from(sides)) as i32 + 1)
                    .sum(),
                _ => 0,
            }
        }
    };
    let row = (shield.third != 0)
        .then(|| (31 - shield.third.leading_zeros()) as u8)
        .filter(|row| usize::from(*row) < crate::combat::sheet::DAMAGE_TYPES);
    Hit {
        attacker: hit.target,
        target: hit.attacker,
        source: Source::Script {
            damage_type: row,
            damage: (i32::from(shield.amount) + bonus).clamp(0, i32::from(u16::MAX)) as u16,
            cast: false,
            shot: None,
            staged: false,
        },
        point: None,
        direction: None,
    }
}
