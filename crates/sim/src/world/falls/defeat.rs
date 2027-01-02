//! What a project makes of a defeat (`sim_core::campaign::DefeatRule`). A group of players is
//! defeated when nobody of it stands any more, wherever its members are. The companions that
//! nobody plays belong to the host's group.
//!
//! With `LoadSave` the game is lost instead when nobody of the whole party stands (`falls`), and
//! nothing here runs. With the other rules a defeated character is held where it lies: its revive
//! is one by itself (`Revive::by`), so nobody else can revive it, and it does not get up when the
//! fight ends.

use std::collections::BTreeSet;

use bevy_ecs::prelude::*;
use collision::UNIT;
use sim_core::campaign::DefeatRule;
use sim_core::events::topics;
use sim_core::math::Vec3;
use sim_world::craft::Attached;

use super::super::mod_campaign::tell;
use super::super::scripts::Scripts;
use super::super::state::spawn_offset_m;
use super::super::{Avatar, Clock, Fighting, Id, Object, Player, PlayerSheet, RuleBookRes, Static};
use super::super::{craft_seats, in_party, sheet_of};
use crate::combat::fighter::{Fighter, FighterSimExt as _, Revive};
use crate::events::Told;
use crate::hooks::Hooks;
use crate::input::Seat;
use crate::kept::KeepsQueries as _;
use crate::motion::{self, MotionState};
use crate::snapshot::SimId;

/// A member of the party, here or in another cell.
struct Member {
    id: SimId,
    /// In this cell.
    entity: Option<Entity>,
    group: u32,
    stands: bool,
    is_held: bool,
}

/// Whether a defeat holds `who` (see the module's documentation).
pub fn is_held(who: SimId, fighter: &Fighter) -> bool {
    let revive = fighter.fallen.and_then(|fallen| fallen.revive);
    revive.is_some_and(|revive| revive.by == who)
}

/// Everybody of the party, by their numbers.
fn members(world: &mut World, now: u64) -> Vec<Member> {
    let view = world
        .get_resource::<sim_world::UniversePartyView>()
        .cloned();
    let ledger = world.resource::<Scripts>().state.mods.factions.clone();
    let mut people = world.kept::<(Entity, &Id, Option<&Avatar>, &Fighting)>();
    let mut host = None;
    let mut all: Vec<Member> = Vec::new();
    // The companions, who get the host's group at the end.
    let mut companions = BTreeSet::new();
    for (entity, id, avatar, of) in people.iter(world) {
        let fighter = &of.0;
        if !in_party(avatar, fighter) {
            continue;
        }
        if avatar.is_some_and(|avatar| avatar.0 == Seat(0)) {
            host = Some(id.0);
        }
        if avatar.is_none() {
            companions.insert(id.0);
        }
        // Somebody who fell in this step can still be raised by the script of the area. Somebody
        // who faints for a while wakes by itself.
        let wakes = fighter.faint.is_some_and(|faint| faint.until_ms.is_some());
        let fell_now = fighter.fallen.is_some_and(|fallen| fallen.since_ms >= now);
        all.push(Member {
            id: id.0,
            entity: Some(entity),
            group: ledger.group(id.0.0),
            stands: fighter.alive() || wakes || fell_now,
            is_held: is_held(id.0, fighter),
        });
    }
    let here: BTreeSet<SimId> = all.iter().map(|member| member.id).collect();
    let elsewhere = view.iter().flat_map(|view| {
        let cell = view.local_cell;
        view.entities.values().filter(move |of| of.cell != cell)
    });
    for of in elsewhere.filter(|of| of.in_party && !here.contains(&of.id)) {
        match of.seat {
            Some(Seat(0)) => host = Some(of.id),
            Some(_) => {}
            None => {
                companions.insert(of.id);
            }
        }
        all.push(Member {
            id: of.id,
            entity: None,
            group: ledger.group(of.id.0),
            stands: of.alive && !of.downed,
            is_held: false,
        });
    }
    let group = host.map_or(0, |host| ledger.group(host.0));
    for member in &mut all {
        if companions.contains(&member.id) {
            member.group = group;
        }
    }
    all.sort_unstable_by_key(|member| member.id);
    all
}

/// On the authority, at the end of a step. See the module's documentation.
pub(in crate::world) fn defeats(world: &mut World) {
    let rule = world.resource::<Hooks>().session.defeat;
    if rule == DefeatRule::LoadSave {
        return;
    }
    let now = world.resource::<Clock>().time_ms;
    let all = members(world, now);
    let wait_ms = world.resource::<RuleBookRes>().0.downed.waking.wait_ms;
    let groups: BTreeSet<u32> = all.iter().map(|member| member.group).collect();
    for group in groups {
        let of = || all.iter().filter(|member| member.group == group);
        let here = || of().filter_map(|member| Some((member, member.entity?)));
        let is_beaten = of().all(|member| !member.stands);
        if is_beaten {
            let is_new = here().any(|(member, _)| !member.is_held);
            for (member, entity) in here().filter(|(member, _)| !member.is_held) {
                hold(world, (entity, member.id), rule, (now, wait_ms));
            }
            // One cell tells the mods: the one with the first of the group.
            let first = of().next().filter(|first| first.entity.is_some());
            if let Some(first) = first.filter(|_| is_new) {
                let group = group.to_string();
                let facts = [("group", group.as_str())];
                let told = Told::new(topics::GROUP_DEFEATED, [Some(first.id.0), None], &facts);
                tell(world, told);
            }
        }
        match rule {
            DefeatRule::SafePlace => {
                let count = here().count();
                for (nth, (member, entity)) in here().enumerate() {
                    if member.is_held {
                        wake(world, entity, (nth, count), now);
                    }
                }
            }
            // A mod got somebody up, who can help the others now.
            _ if !is_beaten => {
                for (_, entity) in here().filter(|(member, _)| member.is_held) {
                    if let Some(mut of) = world.get_mut::<Fighting>(entity)
                        && let Some(fallen) = &mut of.0.fallen
                    {
                        fallen.revive = None;
                    }
                }
            }
            _ => {}
        }
    }
}

/// Holds a defeated character where it lies.
fn hold(
    world: &mut World,
    (entity, id): (Entity, SimId),
    rule: DefeatRule,
    (now, wait_ms): (u64, u32),
) {
    let Some(mut of) = world.get_mut::<Fighting>(entity) else {
        return;
    };
    let fighter = &mut of.0;
    if fighter.fallen.is_none() {
        fighter.fall(now);
    }
    if let Some(fallen) = &mut fighter.fallen {
        fallen.revive = Some(Revive {
            by: id,
            from_ms: now,
            needs_ms: match rule {
                DefeatRule::SafePlace => wait_ms,
                _ => u32::MAX,
            },
        });
    }
}

/// Wakes a held character at its safe place when it has lain there long enough: where the area
/// begins, or where it lies when it is aboard of a ship or a vehicle. It is the `nth` of `count`.
fn wake(world: &mut World, entity: Entity, (nth, count): (usize, usize), now: u64) {
    let Some(of) = world.get::<Fighting>(entity) else {
        return;
    };
    let revive = of.0.fallen.and_then(|fallen| fallen.revive);
    if !revive.is_some_and(|revive| now >= revive.from_ms + u64::from(revive.needs_ms)) {
        return;
    }
    let level = world.resource::<Static>().0.clone();
    let percent = world
        .resource::<RuleBookRes>()
        .0
        .downed
        .waking
        .vitality_percent;
    let sheet = sheet_of(
        world.get::<PlayerSheet>(entity),
        world.get::<Object>(entity),
    );
    // In hundredths of a point.
    let hp = (i32::from(sheet.max_hp) * percent).max(1);
    let is_aboard = world.get::<Attached>(entity).is_some();
    let entry = level.module().map(|module| module.entry);
    let place = entry.filter(|_| !is_aboard).and_then(|entry| {
        let number = |number: usize| u8::try_from(number).unwrap_or(u8::MAX);
        let [dx, dy] = spawn_offset_m(number(nth), number(count));
        let [x, y, z] = entry.position;
        let beside: Vec3 = [x + dx, y + dy, z];
        let room = [beside, entry.position].into_iter();
        let mut room =
            room.filter_map(|soles| craft_seats::foothold(&level, entry.position, soles));
        let origin = room.next()?;
        Some((origin.map(|part| part / UNIT), entry.yaw))
    });
    let mut bodies = world.kept::<(&mut Fighting, &mut Player)>();
    let Ok((mut of, mut player)) = bodies.get_mut(world, entity) else {
        return;
    };
    match place {
        Some((origin, yaw)) => {
            of.0.rise(hp, now);
            player.0 = MotionState::standing(origin, yaw);
            player.0.set_view([0.0, yaw, 0.0]);
        }
        None => super::get_up(&mut player.0, &mut of.0, &level.anims, hp, now),
    }
    player.0.flags &= !motion::motion_flags::DEAD;
}
