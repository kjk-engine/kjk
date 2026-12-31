//! What mods do to characters with `kjk.interact@1` (`sim_core::interact`): moves that two of them
//! do together, unconscious characters, stealth, noise and blows.

use bevy_ecs::prelude::*;
use sim_core::events::topics;
use sim_core::faction::{Factions as _, Regard};
use sim_core::interact::{
    ActorState, FaintLeft, Hold, InteractRequest, MOST_ANIMATION_NAME_BYTES, MOST_HOLD_MS,
    MOST_NOISE_METRES, MOST_PAIR_METRES, PairFacing, PairedMove, hold_flags,
};
use sim_core::{InternId, SimId};
use sim_world::combat::damage::{FriendlyFire, PreResolved, Source};
use sim_world::combat::fighter::Life;
use sim_world::combat::hold::{ActorLock, Faint};
use sim_world::combat::idle::{Acting, ActingOrigin, dying};
use sim_world::combat::{Outcome, passive};
use sim_world::creature_model;
use sim_world::motion::{self, Anim, MotionState};

use super::mod_campaign::{Reader, tell};
use super::scripts::Scripts;
use super::{
    Avatar, Clock, Fighting, Hit, Hits, Id, Object, Player, PlayerSheet, RuleBookRes, Static,
    falls, sheet_of,
};
use crate::events::Told;
use crate::kept::KeepsQueries as _;
use crate::math::{self, Vec3, scale};
use crate::module::ObjectKind;
use crate::script::actions::{Action, Queued, Target};
use crate::script::last;
use crate::script::mods::{Refusal, refusals};
use collision::{Contents, UNIT};

/// How much higher or lower than wanted the ground under a character may be, in metres, when a
/// move puts it there.
const MOST_STEP_M: f32 = 0.6;
/// How far from the place that the mod wants a wall may stop a character, in metres.
const MOST_MISS_M: f32 = 0.05;
/// How close a character comes to a noise that it looks for, in metres.
const LOOK_RANGE_M: f32 = rules::world::interactions::LOOK_RANGE;

/// What a character shows while a move holds it.
#[derive(Clone, Copy)]
enum Play {
    /// The pose that it has.
    Nothing,
    /// An animation of KOTOR or of a mod, by its number (`idle::Acting::animation`).
    Game(u16),
    /// An animation of Jedi Academy.
    Academy(Anim),
}

/// The animation with this name: `kotor:choke` by the name in the game's `animations.2da`,
/// `ja:BOTH_KYLE_GRAB` by the name in Jedi Academy's list, or `my_mod:anim/grab` by the id of a
/// mod's record.
fn play_of(world: &World, name: &str) -> Result<Play, Refusal> {
    if name.is_empty() {
        return Ok(Play::Nothing);
    }
    if name.len() > MOST_ANIMATION_NAME_BYTES {
        return Err(refusals::ANIMATION);
    }
    let level = &world.resource::<Static>().0;
    let found = match name.split_once(':') {
        Some(("kotor", clip)) => {
            let library = level.scripts();
            let row = library.and_then(|library| library.animation_named(clip));
            row.map(Play::Game)
        }
        Some(("ja", clip)) => Anim::from_name(clip).map(Play::Academy),
        _ => (level.animations().get(name)).map(|def| Play::Game(def.number)),
    };
    found.ok_or(refusals::ANIMATION)
}

/// A character that a move concerns.
struct Person {
    entity: Entity,
    motion: MotionState,
    /// Where its chest is, in metres.
    chest: Vec3,
    index: Option<u32>,
}

/// The living character `who`, when nothing else holds it.
fn free_person(world: &World, who: SimId) -> Result<Person, Refusal> {
    let entity = entity_of(world, who).ok_or(refusals::HOLDER)?;
    let fighter = &fighting(world, entity)?.0;
    if !fighter.alive() {
        return Err(refusals::HOLDER);
    }
    let sits = world.get::<sim_world::craft::Attached>(entity).is_some();
    if fighter.is_held() || fighter.saber.lock.is_some() || sits {
        return Err(refusals::HELD);
    }
    let motion = world.get::<Player>(entity).ok_or(refusals::HOLDER)?.0;
    let object = world.get::<Object>(entity);
    let bulk = super::object_bulk(object);
    Ok(Person {
        entity,
        motion,
        chest: scale(sim_world::muzzle::chest_of(&motion, bulk), UNIT),
        index: object.map(|object| object.index),
    })
}

fn entity_of(world: &World, who: SimId) -> Option<Entity> {
    let mut people = world.try_query::<(Entity, &Id)>()?;
    let mut found = people.iter(world).filter(|(_, id)| id.0 == who);
    found.next().map(|(entity, _)| entity)
}

fn fighting(world: &World, entity: Entity) -> Result<&Fighting, Refusal> {
    world.get::<Fighting>(entity).ok_or(refusals::HOLDER)
}

/// Works with the fighter and the body of one character.
fn with_body<R>(
    world: &mut World,
    entity: Entity,
    work: impl FnOnce(&mut Fighting, &mut MotionState) -> R,
) -> Option<R> {
    let mut bodies = world.kept::<(&mut Fighting, &mut Player)>();
    let (mut fighting, mut player) = bodies.get_mut(world, entity).ok()?;
    Some(work(&mut fighting, &mut player.0))
}

/// Carries out what the mod `mod_id` asked for.
pub fn change(world: &mut World, mod_id: &str, request: InteractRequest) -> Result<(), Refusal> {
    let now = world.resource::<Clock>().time_ms;
    match request {
        InteractRequest::Begin(paired) => begin(world, mod_id, &paired),
        InteractRequest::Cancel { who } => {
            let entity = entity_of(world, who).ok_or(refusals::HOLDER)?;
            let lock = fighting(world, entity)?.0.lock.ok_or(refusals::HELD)?;
            if lock.of_mod != InternId::of(mod_id) {
                return Err(refusals::HELD);
            }
            release(world, &[(who, "mod")]);
            Ok(())
        }
        InteractRequest::Faint {
            who,
            duration_ms,
            wakes_on_damage,
        } => {
            let faint = Faint {
                since_ms: now,
                until_ms: duration_ms.map(|ms| now + u64::from(ms)),
                wakes_on_damage,
            };
            knock_out(world, mod_id, who, faint)
        }
        InteractRequest::Wake { who } => {
            let entity = entity_of(world, who).ok_or(refusals::HOLDER)?;
            let fighter = &fighting(world, entity)?.0;
            if !fighter.unconscious() && !fighter.downed() {
                return Err(refusals::NOT_NOW);
            }
            wake(world, who, "mod");
            Ok(())
        }
        InteractRequest::Stealth {
            who,
            enabled,
            force,
        } => hide(world, mod_id, who, enabled, force),
        InteractRequest::Noise {
            source,
            at_mm,
            radius_mm,
        } => {
            let at = at_mm.map(|mm| mm as f32 / 1000.0);
            make_noise(world, mod_id, source, (at, radius_mm as f32 / 1000.0))
        }
        InteractRequest::Blow {
            by,
            to,
            damage,
            is_silent,
        } => strike(world, (by, to), damage, is_silent),
    }
}

/// Two characters begin a move together.
fn begin(world: &mut World, mod_id: &str, paired: &PairedMove) -> Result<(), Refusal> {
    let [who, partner] = paired.actors;
    let offset = paired.offset_mm.map(|mm| mm as f32 / 1000.0);
    let is_known = paired.flags & !hold_flags::ALL == 0;
    if who == partner
        || !(1..=MOST_HOLD_MS).contains(&paired.duration_ms)
        || math::length(offset) > MOST_PAIR_METRES
        || !is_known
    {
        return Err(refusals::NOT_NOW);
    }
    let people = [free_person(world, who)?, free_person(world, partner)?];
    let plays = [
        play_of(world, &paired.animations[0])?,
        play_of(world, &paired.animations[1])?,
    ];
    let [doer, other] = &people;
    let way = math::sub(doer.motion.origin, other.motion.origin);
    if math::length(way) * UNIT > MOST_PAIR_METRES {
        return Err(refusals::TOO_FAR);
    }
    let level = world.resource::<Static>().0.clone();
    let states = super::sim_v7::collect_door_states(world);
    let states = states.as_deref();
    let target = other.index.unwrap_or(u32::MAX);
    if !crate::target::in_sight(&level, states, doer.chest, other.chest, target) {
        return Err(refusals::SIGHT);
    }
    let yaw = other.motion.view[1];
    let origin = place_beside(&level, states, &people, (offset, yaw))?;
    let yaws = match paired.facing {
        PairFacing::AsTheyAre => [doer.motion.view[1], yaw],
        PairFacing::SameWay => [yaw, yaw],
        PairFacing::EachOther => {
            let to_other = math::sub(other.motion.origin, origin);
            let to_other = math::atan2_deg(to_other[1], to_other[0]);
            [
                to_other,
                sim_world::saber::blades::normalize_180(to_other + 180.0),
            ]
        }
    };
    let now = world.resource::<Clock>().time_ms;
    let is_fight = paired.flags & hold_flags::SILENT == 0 && are_enemies(world, who, partner);
    let combat_ms = world.resource::<RuleBookRes>().0.combat.timing.combat_ms;
    for nth in [0, 1] {
        let lock = ActorLock {
            of_mod: InternId::of(mod_id),
            partner: Some(paired.actors[1 - nth]),
            since_ms: now,
            until_ms: now + u64::from(paired.duration_ms),
            flags: paired.flags,
            leads: nth == 0,
        };
        with_body(world, people[nth].entity, |fighting, body| {
            if nth == 0 {
                body.origin = origin;
            }
            body.velocity = [0.0; 3];
            body.set_view([0.0, yaws[nth], 0.0]);
            let fighter = &mut fighting.0;
            fighter.lock = Some(lock);
            fighter.unarmed.kick_charge_ms = 0;
            if is_fight {
                fighter.combat_until = now + combat_ms;
            }
            show(fighter, body, &level.anims, plays[nth], &lock);
        });
    }
    let duration = paired.duration_ms.to_string();
    let facts = [("mod", mod_id), ("duration_ms", duration.as_str())];
    let actors = [Some(who.0), Some(partner.0)];
    tell(world, Told::new(topics::ACTOR_HELD, actors, &facts));
    Ok(())
}

/// Where the first of the two stands, when it can stand `offset` (metres forward, to the left and
/// up) from the second one, who looks to `yaw`.
fn place_beside(
    level: &super::Level,
    states: Option<&[u8]>,
    [doer, other]: &[Person; 2],
    (offset, yaw): (Vec3, f32),
) -> Result<Vec3, Refusal> {
    if offset == [0.0; 3] {
        // The mod does not say where. The character stays where it is.
        return Ok(doer.motion.origin);
    }
    let (forward, right, _) = math::angle_vectors([0.0, yaw, 0.0]);
    let mut wanted = math::mad(other.motion.origin, offset[0] / UNIT, forward);
    wanted = math::mad(wanted, -offset[1] / UNIT, right);
    wanted[2] += offset[2] / UNIT;
    let ground = crate::walk::floor_under(level, wanted);
    let on_ground = level
        .nav()
        .is_none_or(|_| crate::walk::stands(level, ground));
    if !on_ground || (ground[2] - wanted[2]).abs() * UNIT > MOST_STEP_M {
        return Err(refusals::ROOM);
    }
    // Neither a wall nor a closed door is in the way there, from the place of either of the two.
    let shape = collision::player::body_extents(&rules::DEFAULTS, doer.motion.maxs_z);
    level.with(states, |world| {
        let from = scale(other.motion.origin, UNIT);
        let trace = world.trace(from, scale(ground, UNIT), &shape, Contents::SOLID);
        let miss = math::length(math::sub(trace.end, scale(ground, UNIT)));
        if trace.start_solid || miss > MOST_MISS_M {
            return Err(refusals::ROOM);
        }
        Ok(ground)
    })
}

/// The character shows what the move wants.
fn show(
    fighter: &mut sim_world::Fighter,
    body: &mut MotionState,
    anims: &motion::AnimTable,
    play: Play,
    lock: &ActorLock,
) {
    let ms = (lock.until_ms - lock.since_ms) as u32;
    match play {
        Play::Nothing => {}
        Play::Game(animation) => {
            fighter.acting = Some(Acting {
                animation,
                since: lock.since_ms,
                ms,
                origin: ActingOrigin::Script,
            });
        }
        Play::Academy(anim) => {
            motion::react_anew(body, anims, anim);
            body.legs.timer = ms as i32;
            body.torso.timer = ms as i32;
        }
    }
    fighter.weapon_wait_ms = fighter.weapon_wait_ms.max(ms as i32);
}

/// Whether the two fight each other.
fn are_enemies(world: &World, a: SimId, b: SimId) -> bool {
    regard(world, a, b) == Some(Regard::Enemy)
}

/// How the first of the two stands to the second one.
fn regard(world: &World, a: SimId, b: SimId) -> Option<Regard> {
    Reader::new(vec![world]).regard(a, b)
}

/// The moves that hold these characters end, each for the reason beside it. The other character of
/// a move is free then too.
fn release(world: &mut World, ends: &[(SimId, &str)]) {
    for (who, reason) in ends {
        let Some(entity) = entity_of(world, *who) else {
            continue;
        };
        let Some(lock) = free(world, entity) else {
            continue;
        };
        let partner = lock.partner.and_then(|partner| entity_of(world, partner));
        if let Some(partner) = partner {
            let holds = |world: &World| world.get::<Fighting>(partner).and_then(|of| of.0.lock);
            if holds(world).is_some_and(|theirs| theirs.partner == Some(*who)) {
                free(world, partner);
            }
        }
        let (first, second) = match lock.leads {
            true => (Some(who.0), lock.partner.map(|partner| partner.0)),
            false => (lock.partner.map(|partner| partner.0), Some(who.0)),
        };
        let facts = [("reason", *reason)];
        tell(
            world,
            Told::new(topics::ACTOR_RELEASED, [first, second], &facts),
        );
    }
}

/// Takes the hold off one character and stops what the move had it show.
fn free(world: &mut World, entity: Entity) -> Option<ActorLock> {
    with_body(world, entity, |fighting, body| {
        let fighter = &mut fighting.0;
        let lock = fighter.lock.take()?;
        let is_of_lock = |acting: &Acting| acting.since == lock.since_ms;
        if fighter.alive() {
            fighter.acting = fighter.acting.filter(|acting| !is_of_lock(acting));
            body.legs.timer = 0;
            body.torso.timer = 0;
            fighter.weapon_wait_ms = 0;
        }
        Some(lock)
    })
    .flatten()
}

/// The character `who` falls and lies unconscious.
fn knock_out(world: &mut World, mod_id: &str, who: SimId, faint: Faint) -> Result<(), Refusal> {
    let entity = entity_of(world, who).ok_or(refusals::HOLDER)?;
    let fighter = &fighting(world, entity)?.0;
    let sits = world.get::<sim_world::craft::Attached>(entity).is_some();
    if fighter.dead() || fighter.downed() {
        return Err(refusals::HOLDER);
    }
    if fighter.grapple.is_some() || sits {
        return Err(refusals::HELD);
    }
    let was_awake = fighter.alive();
    let is_creature_model = has_creature_model(world, entity);
    let level = world.resource::<Static>().0.clone();
    with_body(world, entity, |fighting, body| {
        let fighter = &mut fighting.0;
        fighter.life = Life::Unconscious;
        fighter.faint = Some(faint);
        if !was_awake {
            return;
        }
        fighter.combat_until = 0;
        fighter.target = None;
        fighter.saber.on = false;
        fighter.covert.stealth = false;
        fighter.mind.last_seen = None;
        fighter.mind.walker = None;
        fighter.weapon_wait_ms = 0;
        fighter.acting = is_creature_model.then(|| dying(faint.since_ms));
        body.velocity = [0.0; 3];
        body.flags |= motion::motion_flags::DEAD;
        motion::react(body, &level.anims, Anim::BOTH_DEATH1, false);
    });
    if was_awake {
        leave_bag(world, entity, who, faint.since_ms);
    }
    let left = faint.until_ms.map(|until| until - faint.since_ms);
    let left = left.map_or_else(|| "none".to_string(), |ms| ms.to_string());
    let facts = [("mod", mod_id), ("duration_ms", left.as_str())];
    let by = world.get::<Fighting>(entity).and_then(|of| of.0.lock);
    let by = by.and_then(|lock| lock.partner).map(|by| by.0);
    tell(
        world,
        Told::new(topics::ACTOR_UNCONSCIOUS, [Some(who.0), by], &facts),
    );
    Ok(())
}

/// What a character carries lies in a bag beside it, so that the players can take it. A member of
/// the party keeps everything.
fn leave_bag(world: &mut World, entity: Entity, who: SimId, now: u64) {
    let Some(of) = world.get::<Fighting>(entity) else {
        return;
    };
    if world.get::<Avatar>(entity).is_some() || of.0.mind.leader.is_some() {
        return;
    }
    let Some(body) = world.get::<Player>(entity) else {
        return;
    };
    let at = crate::target::feet_at(body.0.origin);
    let yaw = body.0.view[1];
    let facts = world.get::<Object>(entity).and_then(|of| of.facts.clone());
    let level = world.resource::<Static>().0.clone();
    let Some(module) = level.module() else {
        return;
    };
    let state = &mut world.resource_mut::<Scripts>().state;
    let of = (who.0, facts.as_deref());
    super::remains::fainted(module, state, of, (at, yaw), now);
}

/// Whether the body of a character is a model of a creature, which falls in its own way.
fn has_creature_model(world: &World, entity: Entity) -> bool {
    creature_model(world.get::<Object>(entity))
}

/// The unconscious character `who` gets up.
fn wake(world: &mut World, who: SimId, reason: &str) {
    let Some(entity) = entity_of(world, who) else {
        return;
    };
    let now = world.resource::<Clock>().time_ms;
    let level = world.resource::<Static>().0.clone();
    with_body(world, entity, |fighting, body| {
        let fighter = &mut fighting.0;
        fighter.acting = None;
        // One hundredth of a point is the least that a living character has.
        falls::get_up(body, fighter, &level.anims, 1, now);
    });
    let facts = [("reason", reason)];
    tell(
        world,
        Told::new(topics::ACTOR_WOKE, [Some(who.0), None], &facts),
    );
}

/// The character `who` begins to hide or stops.
fn hide(
    world: &mut World,
    mod_id: &str,
    who: SimId,
    enabled: bool,
    force: bool,
) -> Result<(), Refusal> {
    let entity = entity_of(world, who).ok_or(refusals::HOLDER)?;
    let fighter = &fighting(world, entity)?.0;
    let now = world.resource::<Clock>().time_ms;
    if enabled && !fighter.alive() {
        return Err(refusals::HOLDER);
    }
    if fighter.covert.stealth == enabled {
        return Ok(());
    }
    if enabled && !force {
        let game = world.resource::<Static>().0.game();
        let sheet = sheet_of(
            world.get::<PlayerSheet>(entity),
            world.get::<Object>(entity),
        );
        let is_barred = world.resource::<Scripts>().state.party.restrict;
        let can = passive::can_enter_stealth(&sheet, game) && !is_barred;
        if !can || fighter.combat_until > now {
            return Err(refusals::NOT_NOW);
        }
    }
    let marks = &mut world.resource_mut::<Scripts>().state.last;
    match enabled && force {
        true => marks.insert((who.0, last::FORCED_STEALTH), 1),
        false => marks.remove(&(who.0, last::FORCED_STEALTH)),
    };
    with_body(world, entity, |fighting, _| {
        fighting.0.covert.stealth = enabled;
        if enabled {
            fighting.0.combat_until = 0;
        }
    });
    let word = if enabled { "true" } else { "false" };
    let facts = [("mod", mod_id), ("enabled", word)];
    tell(
        world,
        Told::new(topics::ACTOR_STEALTH, [Some(who.0), None], &facts),
    );
    Ok(())
}

/// Everybody within the radius hears a noise. An enemy of the character who makes it goes to look,
/// unless it is busy.
fn make_noise(
    world: &mut World,
    mod_id: &str,
    source: SimId,
    (at, radius): (Vec3, f32),
) -> Result<(), Refusal> {
    entity_of(world, source).ok_or(refusals::HOLDER)?;
    if !(0.0..=MOST_NOISE_METRES).contains(&radius) {
        return Err(refusals::NOT_NOW);
    }
    let now = world.resource::<Clock>().time_ms;
    let hearers = {
        let Some(mut people) = world.try_query::<(&Id, &Object, &Player, &Fighting)>() else {
            return Ok(());
        };
        let book = &world.resource::<RuleBookRes>().0;
        let hears = people.iter(world).filter(|(id, object, player, of)| {
            let way = math::sub(scale(player.0.origin, UNIT), at);
            object.kind == ObjectKind::Creature
                && id.0 != source
                && of.0.alive()
                && of.0.mind.leader.is_none()
                && !of.0.force.deaf_with_rules(now, book)
                && math::length(way) <= radius
        });
        let mut hears: Vec<(SimId, bool)> = hears
            .map(|(id, _, _, of)| {
                let is_busy = of.0.is_held() || of.0.combat_until > now || of.0.target.is_some();
                (id.0, is_busy)
            })
            .collect();
        hears.sort_unstable();
        hears
    };
    for (who, is_busy) in hearers {
        let is_enemy = are_enemies(world, who, source);
        let state = &mut world.resource_mut::<Scripts>().state;
        let is_waiting = state.actions.get(&who.0).is_none_or(Vec::is_empty)
            && !state.uncommandable.contains(&who.0);
        let goes = is_enemy && !is_busy && is_waiting;
        if goes {
            let look = Queued {
                action: Action::Move {
                    to: Target::Point(at, 0.0),
                    run: false,
                    range: LOOK_RANGE_M,
                    force_ms: None,
                },
                started_ms: None,
            };
            state.actions.insert(who.0, vec![look]);
        }
        let word = if goes { "true" } else { "false" };
        let facts = [("mod", mod_id), ("goes", word)];
        tell(
            world,
            Told::new(topics::ACTOR_HEARD, [Some(who.0), Some(source.0)], &facts),
        );
    }
    Ok(())
}

/// A blow that hits in the next step.
fn strike(
    world: &mut World,
    (by, to): (SimId, SimId),
    damage: u32,
    silent: bool,
) -> Result<(), Refusal> {
    let hit = entity_of(world, to).ok_or(refusals::HOLDER)?;
    let fighter = &fighting(world, hit)?.0;
    if entity_of(world, by).is_none() || fighter.dead() || fighter.downed() {
        return Err(refusals::HOLDER);
    }
    // Friends cannot hurt each other while friendly fire is off, and a mod does not change that.
    let is_off = world.resource::<Static>().0.friendly_fire() == FriendlyFire::Off;
    let are_friends = matches!(regard(world, by, to), Some(Regard::Friend | Regard::Itself));
    if is_off && are_friends {
        return Err(refusals::RULES);
    }
    let blow = PreResolved {
        damage: i32::try_from(damage).unwrap_or(i32::MAX),
        damage_type: None,
        delivery: None,
        outcome: Outcome::Automatic,
        weapon_like: false,
        triggers_shields: false,
        stages_death: false,
        scales_difficulty: false,
        mitigated: false,
        shield_drain: 0,
        first_attack: false,
        off_hand: false,
        silent,
        aimed: true,
    };
    world.resource_mut::<Hits>().0.push(Hit {
        attacker: by,
        target: to,
        source: Source::PreResolved(blow),
        point: None,
        direction: None,
    });
    Ok(())
}

/// Ends the moves whose time is over or that something broke, and wakes the characters whose time
/// is over.
pub(super) fn keep_up(world: &mut World) {
    let now = world.resource::<Clock>().time_ms;
    let mut held: Vec<(SimId, ActorLock)> = Vec::new();
    let mut woken: Vec<(SimId, &str)> = Vec::new();
    {
        let mut people = world.kept::<(&Id, &Fighting)>();
        for (id, of) in people.iter(world) {
            held.extend(of.0.lock.map(|lock| (id.0, lock)));
            let until = of.0.faint.and_then(|faint| faint.until_ms);
            if let Some(until) = until.filter(|until| *until <= now) {
                // Damage sets the end to 0 (`world::harm`).
                woken.push((id.0, if until == 0 { "damage" } else { "time" }));
            }
        }
    }
    held.sort_unstable_by_key(|(id, _)| *id);
    woken.sort_unstable();
    let has = |who: SimId, partner: SimId| {
        held.iter()
            .any(|(id, lock)| *id == partner && lock.partner == Some(who))
    };
    let ends = held.iter().filter_map(|(who, lock)| {
        let is_alone = lock.partner.is_some_and(|partner| !has(*who, partner));
        let reason = match () {
            // Damage sets the end to 0 (`world::harm`).
            () if lock.until_ms == 0 => "damage",
            () if lock.until_ms <= now => "time",
            () if is_alone => "partner",
            () => return None,
        };
        Some((*who, reason))
    });
    let mut ends: Vec<(SimId, &str)> = ends.collect();
    // The reason that is no plain end of the time counts for both.
    ends.sort_by_key(|(who, reason)| (*reason == "time", *who));
    release(world, &ends);
    for (who, reason) in woken {
        wake(world, who, reason);
    }
}

/// Where a character is and how it is.
pub(super) fn actor_state(world: &World, who: SimId) -> Option<ActorState> {
    let entity = entity_of(world, who)?;
    let fighter = &world.get::<Fighting>(entity)?.0;
    let body = &world.get::<Player>(entity)?.0;
    let of = (
        world.get::<PlayerSheet>(entity),
        world.get::<Object>(entity),
    );
    let sheet = sheet_of(of.0, of.1);
    let now = world.resource::<Clock>().time_ms;
    let book = &world.resource::<RuleBookRes>().0;
    let sheet = sim_world::combat::effects::sheet_now_with_rules(sheet, fighter, now, book);
    // A fighter counts its vitality in hundredths of a point.
    let points = |hundredths: i32| (hundredths.max(0) + 99) / 100;
    Some(ActorState {
        at_m: scale(body.origin, UNIT),
        yaw_deg: body.view[1],
        vitality: points(fighter.hp),
        most_vitality: i32::from(sheet.max_hp),
        state: super::mod_actors::state_of(fighter, of, now),
    })
}

/// What holds a character, and whether it is unconscious.
pub fn hold_of(world: &World, who: SimId) -> Option<Hold> {
    let entity = entity_of(world, who)?;
    let fighter = &world.get::<Fighting>(entity)?.0;
    let now = world.resource::<Clock>().time_ms;
    let left = |until: u64| u32::try_from(until.saturating_sub(now)).unwrap_or(u32::MAX - 1);
    let lock = fighter.lock.as_ref();
    Some(Hold {
        partner: lock.and_then(|lock| lock.partner),
        hold_left_ms: lock.map_or(0, |lock| left(lock.until_ms)),
        faint: fighter.faint.map(|faint| match faint.until_ms {
            Some(until) => FaintLeft::Ms(left(until)),
            None => FaintLeft::UntilWoken,
        }),
        flags: lock.map_or(0, |lock| lock.flags),
        of_mod: lock.map(|lock| lock.of_mod),
    })
}
