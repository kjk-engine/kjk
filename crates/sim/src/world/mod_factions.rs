//! What mods read and change about factions, reputation, agreements and groups
//! (`sim_core::faction`), and what each area works out from it for `module::relation`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy_ecs::prelude::*;
use bevy_ecs::query::Allow;
use sim_core::campaign::{Conversations, HelperRule, ModRequest, Owner, Request, SessionRules};
use sim_core::events::topics;
use sim_core::faction::{
    Agreement, AgreementKind, Ends, FactionRequest, Factions, MOST_AGREEMENTS, MOST_ENTRIES,
    MOST_FACTION_NAME_BYTES, MOST_MEMBERSHIPS, MOST_NEW_FACTIONS, MOST_RELATION, Membership,
    Regard, Reputation,
};
use sim_core::{InternId, SimId};
use sim_world::Helped;
use sim_world::combat::sheet::factions::PLAYER;
use sim_world::craft::Seats;
use vehicle_api::Access;

use super::craft_facts::CellPlace;
use super::craft_seats::Insides;
use super::mod_campaign::{Reader, SCRIPTS, cell_of, is_cell, tell};
use super::scene::{Held, HeldExt as _};
use super::scripts::Scripts;
use super::{Avatar, Away, Benched, Clock, Fighting, Id, RuleBookRes, Static, Talking};
use crate::Level;
use crate::events::Told;
use crate::hooks::Hooks;
use crate::input::Seat;
use crate::module::{Adjustments, Repute, Side, Standing, relation};
use crate::script::State;
use crate::script::factions::{
    Asked, FactionBook, FactionLedger, Mark, Present, Running, day_of, pair,
};
use crate::script::mods::{HeldTrade, LAST_GROUP, Refusal, refusals};

/// What the area worked out last, so that it does nothing while nothing changes.
#[derive(Resource, Default)]
pub(crate) struct Worked {
    ledger: Arc<FactionLedger>,
    present: Vec<Present>,
    system: Option<InternId>,
    result: Arc<Adjustments>,
}

/// The crafts that hit somebody in this tick, each with the craft that it hit. It is empty
/// between two ticks, because [`finish`] takes the whole list at the end of every tick.
#[derive(Resource, Default)]
pub(crate) struct CraftAttacks(pub Vec<(SimId, SimId)>);

fn ledger_of(world: &World) -> &Arc<FactionLedger> {
    &world.resource::<Scripts>().state.mods.factions
}

fn ledger_mut(world: &mut World) -> &mut FactionLedger {
    let scripts = world.resource_mut::<Scripts>().into_inner();
    Arc::make_mut(&mut scripts.state.mods.factions)
}

/// Reads the ledger of the world `world` with everything that belongs to it.
fn book(world: &World) -> FactionBook<'_> {
    let level = &world.resource::<Static>().0;
    let state = &world.resource::<Scripts>().state;
    FactionBook {
        catalog: level.faction_records(),
        ledger: &state.mods.factions,
        standing: level.repute().map(|table| table.with(&state.reputation)),
        session: world.resource::<Hooks>().session,
        area: level.module().map_or("", |module| &module.name),
        system: system_of(world),
        players: world.resource::<Hooks>().players.as_deref(),
    }
}

/// The star system in which a part of space is.
fn system_of(world: &World) -> Option<InternId> {
    let place = world.get_resource::<CellPlace>()?.0?;
    place.system()
}

/// Whether a character with this side can use a seat with this access.
pub(super) fn lets_in(world: &World, side: Side, access: Access<'_>) -> bool {
    access == Access::Everybody || book(world).lets_in(side, access)
}

/// Whether the craft `craft` can use a dock port with this access. One member in a seat of it
/// is enough, and so is a pilot without a body.
pub(super) fn lets_dock(world: &World, craft: SimId, access: Access<'_>) -> bool {
    if access == Access::Everybody {
        return true;
    }
    let reader = Reader::new(vec![world]);
    let crew = reader.crew(craft).into_iter();
    let mut sides = (crew.filter_map(|who| reader.side(who))).chain(reader.side(craft));
    let own = book(world);
    sides.any(|side| own.lets_in(side, access))
}

/// The name of a faction, as events have it.
fn name_of(world: &World, faction: InternId) -> String {
    book(world).name(faction)
}

/// Whether the players talk while the others play on, and somebody here talks now.
fn has_private_talks(hooks: &Hooks, talking: &Talking) -> bool {
    hooks.session.conversations == Conversations::Private && !talking.0.conversations.is_empty()
}

/// Whether the place or the story protects somebody who is here (the first rule of
/// `module::relation`).
fn is_safe(world: &World, reader: &Reader<'_>, who: SimId) -> bool {
    let ledger = ledger_of(world);
    if ledger.protected.contains(&who.0) {
        return true;
    }
    let talking = world.resource::<Talking>();
    if has_private_talks(world.resource::<Hooks>(), talking)
        && world.resource::<Held>().talks(&talking.0, who)
    {
        return true;
    }
    let Some(own) = reader.condition(who) else {
        return false;
    };
    let is_near = |(at, metres): (&u32, &u32)| {
        let zone = reader.condition(SimId(*at));
        zone.is_some_and(|zone| !is_farther(zone.at_m, own.at_m, f64::from(*metres)))
    };
    ledger.safe_zones.iter().any(is_near)
}

/// Whether two places are farther from each other than `metres`.
fn is_farther(a: [f32; 3], b: [f32; 3], metres: f64) -> bool {
    let away = sim_core::math::sub(a, b).map(f64::from);
    let away: f64 = away.iter().map(|part| part * part).sum();
    away > metres * metres
}

/// Everybody in the area who can be on a side, by rising number.
fn present(world: &World) -> Vec<Present> {
    let reader = Reader::new(vec![world]);
    let mut all: Vec<Present> = Vec::new();
    if let Some(mut people) = world.try_query_filtered::<(&Id, &Fighting), Allow<Away>>() {
        for (id, _) in people.iter(world) {
            all.extend(reader.side(id.0).map(|side| Present {
                side,
                crew: Vec::new(),
                is_safe: is_safe(world, &reader, id.0),
            }));
        }
    }
    if let Some(mut crafts) =
        world.try_query::<(&Id, &sim_world::craft::CraftBody, Option<&Seats>)>()
    {
        for (id, _, seats) in crafts.iter(world) {
            let seats = seats.into_iter().flat_map(|seats| &seats.0);
            let crew = seats.filter_map(|seat| seat.occupant.map(|who| who.0));
            all.extend(reader.side(id.0).map(|side| Present {
                side,
                crew: crew.collect(),
                is_safe: is_safe(world, &reader, id.0),
            }));
        }
    }
    all.sort_unstable_by_key(|own| own.side.id);
    all.dedup_by_key(|own| own.side.id);
    all
}

/// Whether the area has to do anything with factions.
fn has_work(world: &World) -> bool {
    let state = &world.resource::<Scripts>().state;
    has_work_with(
        state,
        world.resource::<Hooks>(),
        world.resource::<Talking>(),
    )
}

/// [`has_work`] for a system that has these parts of the area already.
pub(super) fn has_work_with(state: &State, hooks: &Hooks, talking: &Talking) -> bool {
    !state.mods.factions.is_blank()
        || state.reputation.allegiances.is_some()
        || hooks.session.attack_mark_ms.is_some()
        || hooks.players.is_some()
        || has_private_talks(hooks, talking)
}

/// Works it out again when the universe changed what the campaign knows about factions, so that
/// the next step of this cell has it.
pub(crate) fn follow(world: &mut World) {
    let ledger = ledger_of(world);
    let is_known = Arc::ptr_eq(&world.resource::<Worked>().ledger, ledger);
    if !is_known && !(ledger.is_blank() && world.resource::<Worked>().ledger.is_blank()) {
        work_out(world);
    }
}

/// Works out what the characters here have beside the factions of the game. The next step reads
/// it.
pub(crate) fn work_out(world: &mut World) {
    let present = present(world);
    let state = &world.resource::<Scripts>().state;
    let (ledger, changed) = (&state.mods.factions, &state.reputation);
    let was = world.resource::<Worked>();
    let system = system_of(world);
    let is_same = (Arc::ptr_eq(&was.ledger, ledger) || was.ledger == *ledger)
        && was.present == present
        && was.system == system
        && was.result.iter().eq(changed.iter())
        && was.result.boardings == changed.boardings;
    let result = if is_same {
        Arc::clone(&was.result)
    } else {
        adjusted(world, &present)
    };
    if result.allegiances != changed.allegiances {
        world.resource_mut::<Scripts>().state.reputation = Arc::clone(&result);
    }
    let ledger = Arc::clone(ledger_of(world));
    *world.resource_mut::<Worked>() = Worked {
        ledger,
        present,
        system,
        result,
    };
}

/// How the scripts changed the factions of the game, and what the characters `present` have beside
/// these factions in the area `world`.
fn adjusted(world: &World, present: &[Present]) -> Arc<Adjustments> {
    let changed = &world.resource::<Scripts>().state.reputation;
    let allegiances = book(world).allegiances(present).map(|mut all| {
        let known = changed.with_allegiances(Some(Arc::new(all.clone())));
        let table = table_of(world);
        let party: Vec<Side> = (present.iter().map(|own| own.side))
            .filter(|side| side.party)
            .collect();
        all.find_rivals(|a, b| relation(Some(table.with(&known)), a, b), &party);
        Arc::new(all)
    });
    Arc::new(changed.with_allegiances(allegiances))
}

/// The table of the games' factions. An area without one has an empty table, in which each
/// faction is only a friend of itself.
fn table_of(world: &World) -> &Repute {
    static NONE: Repute = Repute { rows: Vec::new() };
    let level = &world.resource::<Static>().0;
    level.repute().unwrap_or(&NONE)
}

/// The attacks of this tick, each with the attacker and the victim. `by_craft` are those of the
/// crafts. A project without a rule about attacks has none.
fn attacks(world: &World, by_craft: Vec<(SimId, SimId)>) -> Vec<(SimId, SimId)> {
    let session = world.resource::<Hooks>().session;
    if session.attack_mark_ms.is_none() && session.helpers != HelperRule::Joins {
        return Vec::new();
    }
    let now = world.resource::<Clock>().time_ms;
    let mut attacks = by_craft;
    if let Some(mut people) = world.try_query::<(&Id, &Fighting)>() {
        for (id, fighting) in people.iter(world) {
            let last = fighting.0.last_attacker.filter(|(_, at)| *at >= now);
            attacks.extend(last.map(|(by, _)| (by, id.0)));
        }
    }
    attacks.sort_unstable();
    attacks.dedup();
    attacks
}

/// Who joins a side of a duel or a war in this tick, because it helped the side. A heal and a
/// revive are help. An attack on the other side is help too, unless the two are enemies anyway.
fn joiners(world: &mut World, attacks: &[(SimId, SimId)]) -> Vec<FactionRequest> {
    let helped = std::mem::take(&mut world.resource_mut::<Helped>().0);
    if world.resource::<Hooks>().session.helpers != HelperRule::Joins {
        return Vec::new();
    }
    let reader = Reader::new(vec![&*world]);
    let own = book(world);
    // Whether a character or somebody in the craft is on each side.
    let sides = |running: &Running, who: SimId| {
        let mut all: Vec<Side> = reader.side(who).into_iter().collect();
        all.extend(
            reader
                .crew(who)
                .into_iter()
                .filter_map(|who| reader.side(who)),
        );
        let is_on = |nth: usize| all.iter().any(|side| own.is_on(running, nth == 1, *side));
        [0, 1].map(is_on)
    };
    let attacked = attacks
        .iter()
        .filter(|(attacker, victim)| reader.regard(*attacker, *victim) != Some(Regard::Enemy));
    let deeds =
        (helped.iter().map(|pair| (*pair, false))).chain(attacked.map(|pair| (*pair, true)));
    let mut joiners: Vec<(u64, SimId, bool)> = Vec::new();
    for ((who, other), is_attack) in deeds {
        for (order, running) in &own.ledger.agreements {
            let kind = running.agreement.kind;
            if !matches!(kind, AgreementKind::Duel | AgreementKind::War) {
                continue;
            }
            let is_second = match sides(running, other) {
                [true, false] => false,
                [false, true] => true,
                _ => continue,
            };
            if who != other && sides(running, who) == [false, false] {
                joiners.push((*order, who, is_second != is_attack));
            }
        }
    }
    joiners.sort_unstable();
    joiners.dedup_by_key(|(order, who, _)| (*order, *who));
    let joiners = joiners.into_iter();
    joiners
        .map(|(order, who, is_second)| FactionRequest::Help {
            order,
            who,
            is_second,
        })
        .collect()
}

/// Marks those who attacked somebody in this tick who was no enemy.
fn mark_attacks(world: &mut World, attacks: Vec<(SimId, SimId)>) {
    let Some(lasts_ms) = world.resource::<Hooks>().session.attack_mark_ms else {
        return;
    };
    if attacks.is_empty() {
        return;
    }
    let now = world.resource::<Clock>().time_ms;
    let reader = Reader::new(vec![&*world]);
    let ledger = ledger_of(world);
    let changed = &world.resource::<Scripts>().state.reputation.allegiances;
    let mut marks = Vec::new();
    for (attacker, victim) in attacks {
        let (Some(from), Some(to)) = (reader.side(attacker), reader.side(victim)) else {
            continue;
        };
        let key = (attacker.0, victim.0);
        let group = |side: Side| side.party.then(|| ledger.group(side.id));
        let is_own = from.party && group(from) == group(to);
        // An attack on somebody whom a faction looks for, or one of a contract, is allowed.
        let is_fair = (changed.as_ref()).is_some_and(|all| all.is_fair(attacker.0, victim.0));
        let is_enemy = is_fair || reader.regard(attacker, victim) == Some(Regard::Enemy);
        if attacker == victim || is_own || is_enemy && !ledger.marks.contains_key(&key) {
            continue;
        }
        let mark = Mark {
            until_ms: now.saturating_add(u64::from(lasts_ms)),
            faction: to.faction,
            group: group(to),
        };
        marks.push((key, mark));
        // The mark goes with everybody in the craft, wherever they go next.
        for who in reader.crew(attacker) {
            marks.push(((who.0, victim.0), mark));
        }
    }
    if !marks.is_empty() {
        ledger_mut(world).marks.extend(marks);
    }
}

/// Whether [`keep_up`] has anything to do.
pub(crate) fn is_due(world: &World) -> bool {
    let ledger = ledger_of(world);
    if ledger.is_blank() {
        return false;
    }
    let now = world.resource::<Clock>().time_ms;
    let campaign_ms = super::state::moment(world).campaign_ms;
    ledger.marks.values().any(|mark| mark.until_ms <= now)
        || ledger.asked.values().any(|asked| asked.until_ms <= now)
        || !book(world).overdue(campaign_ms).is_empty()
        || !ledger.reputations.is_empty() && ledger.faded_day != day_of(campaign_ms)
}

/// What only time changes: agreements, questions and marks end, and factions forget infamy. In a
/// universe one cell does it for all of them.
pub(crate) fn keep_up(world: &mut World) {
    let now = world.resource::<Clock>().time_ms;
    let campaign_ms = super::state::moment(world).campaign_ms;
    let own = book(world);
    let (overdue, faded) = (own.overdue(campaign_ms), own.faded(campaign_ms));
    let ledger = ledger_of(world);
    let is_new_day = !ledger.reputations.is_empty() && ledger.faded_day != day_of(campaign_ms);
    if ledger.marks.values().any(|mark| mark.until_ms <= now) {
        let marks = &mut ledger_mut(world).marks;
        marks.retain(|_, mark| mark.until_ms > now);
    }
    if is_new_day {
        ledger_mut(world).faded_day = day_of(campaign_ms);
    }
    for ((owner, faction), to) in faded {
        // The entry is there already, so there is room for it.
        let _ = set_reputation(world, (owner, faction), to, "time");
    }
    for order in overdue {
        end(world, order, Ends::TIME, None);
    }
    let asked = ledger_of(world).asked.iter();
    let late = asked.filter(|(_, asked)| asked.until_ms <= now);
    let late: Vec<u64> = late.map(|(order, _)| *order).collect();
    for order in late {
        withdraw(world, order, Ends::TIME, None);
    }
}

/// The agreements that end because of what the characters here do, each with the reason and the
/// side that lost by it.
fn broken(world: &World) -> Vec<(u64, &'static str, Option<bool>)> {
    let reader = Reader::new(vec![world]);
    let own = |side: Owner| match side {
        Owner::Holder(who) => reader.condition(who),
        _ => None,
    };
    let mut broken = Vec::new();
    for (order, running) in &ledger_of(world).agreements {
        let Agreement { sides, ends, .. } = running.agreement;
        let is_holder = |side: &Owner| matches!(side, Owner::Holder(_));
        let are_holders = sides.iter().all(is_holder);
        let sides = sides.map(own);
        let least = i32::from(ends.health_percent.unwrap_or(0));
        // The first of the two sides of which this is true. Nobody lost when it is true of both.
        let loser = |is_lost: &dyn Fn(&Condition) -> bool| {
            let lost = sides
                .each_ref()
                .map(|side| side.as_ref().is_some_and(is_lost));
            match lost {
                [false, false] => None,
                [true, true] => Some(None),
                [_, is_second] => Some(Some(is_second)),
            }
        };
        let is_weak = |side: &Condition| side.percent.is_some_and(|percent| percent < least);
        if let Some(loser) = loser(&|side| side.is_dead) {
            broken.push((*order, Ends::DEATH, loser));
        } else if let Some(loser) = loser(&is_weak) {
            broken.push((*order, Ends::HEALTH, loser));
        } else if let ([Some(a), Some(b)], Some(most_mm)) = (sides, ends.distance_mm)
            && is_farther(a.at_m, b.at_m, f64::from(most_mm) / 1000.0)
        {
            broken.push((*order, Ends::DISTANCE, None));
        } else if let ([Some(_), None] | [None, Some(_)], true) = (sides, are_holders) {
            // One of the two is in another place. Nobody knows here which of them left.
            let is_duel = running.agreement.kind == AgreementKind::Duel;
            if ends.distance_mm.is_some() {
                broken.push((*order, Ends::DISTANCE, None));
            } else if is_duel {
                broken.push((*order, Ends::PLACE, None));
            }
        }
    }
    broken
}

/// The work of an area at the end of its tick, after the requests of the mods. It is called in
/// every tick, also when there is nothing to do.
pub(crate) fn finish(world: &mut World) {
    // An attack counts only in its own tick. So the list is emptied before anything else, also
    // in an area that does nothing with it.
    let by_craft = std::mem::take(&mut world.resource_mut::<CraftAttacks>().0);
    if !has_work(world) {
        return;
    }
    let mut attacks = attacks(world, by_craft);
    let mut asks = joiners(world, &attacks);
    // Whoever joined a side by an attack is an enemy by that.
    let joined: Vec<SimId> = asks.iter().filter_map(FactionRequest::who).collect();
    attacks.retain(|(attacker, _)| !joined.contains(attacker));
    mark_attacks(world, attacks);
    let broken = broken(world).into_iter();
    asks.extend(broken.map(|(order, reason, loser)| FactionRequest::Stop {
        order,
        reason,
        loser,
    }));
    if is_cell(world) {
        let cell = cell_of(world);
        if !asks.is_empty() {
            let overlay = world.get_resource_or_insert_with(sim_world::CampaignOverlay::default);
            let overlay = overlay.into_inner();
            for request in asks {
                overlay.push(sim_world::CampaignIntent::ModRequest(ModRequest {
                    mod_index: SCRIPTS,
                    cell,
                    request: Request::Faction(request),
                }));
            }
        }
    } else {
        if is_due(world) {
            keep_up(world);
        }
        for request in asks {
            // Both kinds of request are always possible.
            let _ = change(world, &[], super::mod_campaign::SCRIPTS_ID, request);
        }
    }
    work_out(world);
}

/// The characters of all players, wherever they are.
fn players(world: &World) -> Vec<(Seat, SimId)> {
    let view = world.get_resource::<sim_world::UniversePartyView>();
    match view.filter(|view| !view.entities.is_empty()) {
        Some(view) => (view.entities.values())
            .filter_map(|entity| Some((entity.seat?, entity.id)))
            .collect(),
        None => super::mod_screens::players(world),
    }
}

/// The own characters of all players in these areas by their seats, also of the players who are
/// away. For a player who plays somebody else in the place of the own character, it is that one.
pub(crate) fn own_characters(worlds: &[&World]) -> BTreeMap<u8, u32> {
    type Players = Or<(With<Avatar>, With<Benched>)>;
    let mut own = BTreeMap::new();
    let mut waiting = Vec::new();
    for world in worlds {
        // The components are known as soon as the world has done a tick.
        let people = world
            .try_query_filtered::<(&Id, Option<&Avatar>, Option<&Benched>), (Players, Allow<Away>)>(
            );
        let Some(mut people) = people else {
            continue;
        };
        for (id, avatar, benched) in people.iter(world) {
            match (avatar, benched) {
                (Some(avatar), _) => drop(own.insert(avatar.0.0, id.0.0)),
                (None, Some(benched)) => waiting.push((benched.0.0, id.0.0)),
                (None, None) => {}
            }
        }
    }
    waiting.sort_unstable();
    for (seat, who) in waiting {
        own.entry(seat).or_insert(who);
    }
    own
}

/// The players' characters who decide for a side of an agreement. For a craft these are the
/// players in its seats and those who walk about inside of it, and for a group all of its players.
/// Whoever joins a faction agrees to its wars, so nobody decides for a faction.
fn deciders(reader: &Reader<'_>, side: Owner) -> BTreeSet<u32> {
    let world = reader.worlds[0];
    let players = players(world).into_iter().map(|(_, who)| who);
    match side {
        Owner::Holder(who) => {
            let crew = reader.crew(who);
            players
                .filter(|own| {
                    *own == who || crew.contains(own) || walks_in(world, *own) == Some(who)
                })
                .map(|who| who.0)
                .collect()
        }
        Owner::Group(group) => {
            let ledger = ledger_of(world);
            players
                .map(|who| who.0)
                .filter(|who| ledger.group(*who) == group)
                .collect()
        }
        Owner::Character(_) | Owner::Faction(_) | Owner::World => BTreeSet::new(),
    }
}

/// The craft that the player's character `who` walks about in. The character can be in another cell.
fn walks_in(world: &World, who: SimId) -> Option<SimId> {
    let view = world.get_resource::<sim_world::UniversePartyView>()?;
    let cell = view.entities.get(&who)?.cell;
    world.get_resource::<Insides>()?.around(cell)
}

/// The players' characters who have to accept an agreement before it starts. Nobody has to when
/// only one side has players.
fn asks_whom(reader: &Reader<'_>, agreement: &Agreement) -> BTreeSet<u32> {
    let needs = reader.worlds[0].resource::<Hooks>().session.needs_consent
        && matches!(agreement.kind, AgreementKind::Duel | AgreementKind::War);
    if !needs {
        return BTreeSet::new();
    }
    let [a, b] = agreement.sides.map(|side| deciders(reader, side));
    match a.is_empty() || b.is_empty() {
        true => BTreeSet::new(),
        false => &a | &b,
    }
}

/// A player accepts or refuses the duel or the war with the number `number`, or the oldest one that
/// waits for it (`Action::AnswerAgreement`).
pub(super) fn answer(world: &mut World, seat: Seat, number: Option<u64>, accepts: bool) {
    let players = players(world);
    let Some((_, who)) = players.into_iter().find(|(of, _)| *of == seat) else {
        return;
    };
    let is_asked = |asked: &Asked| asked.waits_for.contains(&who.0);
    let ledger = ledger_of(world);
    let mut own = ledger.asked.iter().filter(|(_, asked)| is_asked(asked));
    let found = own.find(|(order, _)| number.is_none_or(|number| number == **order));
    let Some(number) = found.map(|(order, _)| *order) else {
        return;
    };
    if !accepts {
        withdraw(world, number, "refused", Some(who));
        return;
    }
    let asked = &mut ledger_mut(world).asked;
    let Some(own) = asked.get_mut(&number) else {
        return;
    };
    own.waits_for.remove(&who.0);
    if own.waits_for.is_empty()
        && let Some(own) = asked.remove(&number)
    {
        let reason = own.running.mod_id.clone();
        begin(world, number, own.running, &reason);
    }
}

/// A player gives up every duel and every war that the character is in (`Action::GiveUp`). A group
/// loses when all of its players gave up. A helper only leaves the fight.
pub(super) fn give_up(world: &mut World, seat: Seat) {
    let players = players(world);
    let Some((_, who)) = players.into_iter().find(|(of, _)| *of == seat) else {
        return;
    };
    let ledger = ledger_of(world);
    let fights = ledger.agreements.iter().filter(|(_, own)| {
        let kind = own.agreement.kind;
        matches!(kind, AgreementKind::Duel | AgreementKind::War)
    });
    let reader = Reader::new(vec![&*world]);
    let mut deeds = Vec::new();
    for (order, own) in fights {
        if let Some(is_second) = own.helpers.get(&who.0) {
            deeds.push((*order, *is_second, None));
            continue;
        }
        let of = own.agreement.sides.map(|side| deciders(&reader, side));
        for (side, is_second) in of.into_iter().zip([false, true]) {
            if side.contains(&who.0) {
                deeds.push((*order, is_second, Some(side)));
            }
        }
    }
    for (order, is_second, side) in deeds {
        let Some(own) = ledger_mut(world).agreements.get_mut(&order) else {
            continue;
        };
        match side {
            None => {
                own.helpers.remove(&who.0);
                let own = own.clone();
                say_helper(world, &own, (who, is_second, false));
            }
            Some(side) => {
                own.gave_up.insert(who.0);
                if side.is_subset(&own.gave_up) {
                    end(world, order, Ends::SURRENDER, Some(is_second));
                }
            }
        }
    }
}

/// The character that `owner` is, when it is one.
fn owner_actor(owner: Owner) -> Option<u32> {
    match owner {
        Owner::Holder(who) => Some(who.0),
        Owner::Character(who) => who.entity().map(|who| who.0),
        Owner::Group(_) | Owner::Faction(_) | Owner::World => None,
    }
}

/// The facts of an event about `owner`: its kind, and the number of a group or the id of a
/// faction.
fn owner_facts(world: &World, owner: Owner) -> [(&'static str, String); 3] {
    let (kind, group, faction) = match owner {
        Owner::Holder(_) | Owner::Character(_) => ("character", String::new(), String::new()),
        Owner::Group(group) => ("group", group.to_string(), String::new()),
        Owner::Faction(faction) => ("faction", String::new(), name_of(world, faction)),
        Owner::World => ("world", String::new(), String::new()),
    };
    [
        ("owner", kind.to_string()),
        ("group", group),
        ("owner_faction", faction),
    ]
}

/// Tells the mods of a change.
fn say(world: &mut World, topic: &'static str, actors: [Option<u32>; 2], facts: &[(&str, String)]) {
    let facts = facts.iter().filter(|(_, value)| !value.is_empty());
    let facts: Vec<(&str, &str)> = facts.map(|(key, value)| (*key, value.as_str())).collect();
    tell(world, Told::new(topic, actors, &facts));
}

fn set_reputation(
    world: &mut World,
    (owner, faction): (Owner, InternId),
    to: Reputation,
    reason: &str,
) -> Result<(), Refusal> {
    let today = day_of(super::state::moment(world).campaign_ms);
    let ledger = ledger_mut(world);
    if ledger.reputations.is_empty() {
        ledger.faded_day = today;
    }
    let key = (owner, faction);
    let was = match to == Reputation::default() {
        true => ledger.reputations.remove(&key),
        false => {
            has_room(&ledger.reputations, &key)?;
            ledger.reputations.insert(key, to)
        }
    };
    let was = was.unwrap_or(Reputation::default());
    if was == to {
        return Ok(());
    }
    let [kind, group, own_faction] = owner_facts(world, owner);
    let facts = [
        kind,
        group,
        own_faction,
        ("faction", name_of(world, faction)),
        ("fame", to.fame.to_string()),
        ("infamy", to.infamy.to_string()),
        ("old_fame", was.fame.to_string()),
        ("old_infamy", was.infamy.to_string()),
        ("reason", reason.to_string()),
    ];
    let actors = [owner_actor(owner), None];
    say(world, topics::FACTION_REPUTATION, actors, &facts);
    Ok(())
}

/// Refuses one more entry of a list when it has the most that it can have
/// ([`MOST_ENTRIES`]). An entry that is there already can still change.
fn has_room<K: Ord, V>(list: &BTreeMap<K, V>, key: &K) -> Result<(), Refusal> {
    if list.len() < MOST_ENTRIES || list.contains_key(key) {
        Ok(())
    } else {
        Err(refusals::FULL)
    }
}

/// A faction as events write it when it is a side.
fn side_text(world: &World, side: Owner) -> String {
    match side {
        Owner::Group(group) => format!("group:{group}"),
        Owner::Faction(faction) => format!("faction:{}", name_of(world, faction)),
        Owner::Holder(who) => format!("holder:{}", who.0),
        Owner::Character(_) | Owner::World => String::new(),
    }
}

/// The name of a side of an agreement among the facts of an event.
const fn side_word(is_second: bool) -> &'static str {
    if is_second { "side_b" } else { "side_a" }
}

/// What an event says about an agreement.
fn agreement_facts(world: &World, own: &Running, reason: &str) -> Vec<(&'static str, String)> {
    let [a, b] = own.agreement.sides;
    vec![
        ("kind", own.agreement.kind.word().to_string()),
        ("number", own.agreement.number.to_string()),
        ("by", own.mod_id.clone()),
        ("side_a", side_text(world, a)),
        ("side_b", side_text(world, b)),
        ("reason", reason.to_string()),
    ]
}

fn say_agreement(world: &mut World, topic: &'static str, own: &Running, reason: &str) {
    let facts = agreement_facts(world, own, reason);
    let actors = own.agreement.sides.map(owner_actor);
    say(world, topic, actors, &facts);
}

/// Tells that `who` joined a side of a duel or a war as a helper, or left it.
fn say_helper(world: &mut World, own: &Running, (who, is_second, joined): (SimId, bool, bool)) {
    let reason = if joined { "help" } else { Ends::SURRENDER };
    let mut facts = agreement_facts(world, own, reason);
    facts.push(("side", side_word(is_second).to_string()));
    facts.push(("joined", joined.to_string()));
    say(world, topics::AGREEMENT_HELPER, [Some(who.0), None], &facts);
}

/// An agreement starts now.
fn begin(world: &mut World, order: u64, mut running: Running, reason: &str) {
    let now = super::state::moment(world).campaign_ms;
    let lasts = running.agreement.ends.seconds;
    let lasts = lasts.map(|seconds| u64::from(seconds) * 1000);
    running.until_ms = lasts.map(|lasts| now.saturating_add(lasts));
    ledger_mut(world).agreements.insert(order, running.clone());
    say_agreement(world, topics::AGREEMENT_STARTED, &running, reason);
}

/// An agreement ends. `loser` says which side lost, when one did.
fn end(world: &mut World, order: u64, reason: &str, loser: Option<bool>) {
    let Some(own) = ledger_mut(world).agreements.remove(&order) else {
        return;
    };
    let mut facts = agreement_facts(world, &own, reason);
    facts.extend(loser.map(|is_second| ("loser", side_word(is_second).to_string())));
    let actors = own.agreement.sides.map(owner_actor);
    say(world, topics::AGREEMENT_ENDED, actors, &facts);
}

/// A duel or a war that waits for an answer does not start. `by` is the character of the player who
/// refused it.
fn withdraw(world: &mut World, order: u64, reason: &str, by: Option<SimId>) {
    let Some(own) = ledger_mut(world).asked.remove(&order) else {
        return;
    };
    let facts = agreement_facts(world, &own.running, reason);
    let actors = [by.map(|who| who.0), None];
    say(world, topics::AGREEMENT_REFUSED, actors, &facts);
}

/// The owner of a reputation or a mark, as the ledger has it.
fn kept(reader: &Reader<'_>, owner: Owner) -> Result<Owner, Refusal> {
    match owner {
        Owner::Character(who) => who.entity().map(Owner::Holder).ok_or(refusals::HOLDER),
        Owner::Holder(who) if reader.known_side(who).is_none() => Err(refusals::HOLDER),
        Owner::Faction(faction) if reader.book().def(faction).is_none() => Err(refusals::NAME),
        owner => Ok(owner),
    }
}

/// Whether a character with this reputation can have the rank `rank` in `faction`.
fn check_rank(
    own: &FactionBook<'_>,
    side: Side,
    faction: InternId,
    rank: i16,
) -> Result<(), Refusal> {
    let def = own.def(faction).ok_or(refusals::NAME)?;
    if def.record.ranks.is_empty() && rank == 0 {
        return Ok(());
    }
    let (_, record) = def.rank(rank).ok_or(refusals::RANK)?;
    let reputation = own.reputation(own.reputation_of(side), faction);
    if record.allows(reputation) {
        Ok(())
    } else {
        Err(refusals::REPUTATION)
    }
}

/// Carries out what the mod `mod_id` asked for. `others` are the other areas of the universe that
/// run.
pub(super) fn change(
    world: &mut World,
    others: &[&World],
    mod_id: &str,
    request: FactionRequest,
) -> Result<(), Refusal> {
    let areas = std::iter::once(&*world).chain(others.iter().copied());
    let reader = Reader::new(areas.collect());
    let own = book(world);
    let exists = |faction| own.def(faction).map(drop).ok_or(refusals::NAME);
    let member = |who: SimId| reader.known_side(who).ok_or(refusals::HOLDER);
    match request {
        FactionRequest::Reputation {
            of,
            faction,
            fame,
            infamy,
        } => {
            exists(faction)?;
            let of = own.reputation_owner(kept(&reader, of)?, |who| reader.is_party(who));
            let to = own.reputation(of, faction).changed(fame, infamy);
            set_reputation(world, (of, faction), to, mod_id)?;
        }
        FactionRequest::Pardon { of, faction } => {
            let def = own.def(faction).ok_or(refusals::NAME)?;
            if !def.record.can_pardon {
                return Err(refusals::RULES);
            }
            let of = own.reputation_owner(kept(&reader, of)?, |who| reader.is_party(who));
            let to = Reputation {
                infamy: 0,
                ..own.reputation(of, faction)
            };
            set_reputation(world, (of, faction), to, mod_id)?;
        }
        FactionRequest::Relation {
            factions: [a, b],
            to,
        } => {
            let was = own.relation(a, b).ok_or(refusals::NAME)?;
            // The table of the game and its scripts decide about the game's own factions.
            if a == b || own.row(a).is_some() && own.row(b).is_some() {
                return Err(refusals::RULES);
            }
            let to = to.clamp(-MOST_RELATION, MOST_RELATION);
            has_room(&own.ledger.relations, &pair(a, b))?;
            ledger_mut(world).relations.insert(pair(a, b), to);
            if was != to {
                let facts = [
                    ("faction_a", name_of(world, a)),
                    ("faction_b", name_of(world, b)),
                    ("relation", to.to_string()),
                    ("old_relation", was.to_string()),
                    ("reason", mod_id.to_string()),
                ];
                say(world, topics::FACTION_RELATION, [None, None], &facts);
            }
        }
        FactionRequest::Join { who, faction, rank } => {
            exists(faction)?;
            let side = member(who)?;
            let of = own.ledger.members.get(&who.0).map_or(0, Vec::len);
            if own.ledger.rank(who, faction).is_some() {
                return Err(refusals::MEMBER);
            }
            if of >= MOST_MEMBERSHIPS {
                return Err(refusals::FULL);
            }
            check_rank(&own, side, faction, rank)?;
            has_room(&own.ledger.members, &who.0)?;
            let of = ledger_mut(world).members.entry(who.0).or_default();
            of.push(Membership { faction, rank });
            of.sort_unstable();
            say_member(world, who, faction, (None, Some(rank)), mod_id);
        }
        FactionRequest::Rank { who, faction, rank } => {
            exists(faction)?;
            let side = member(who)?;
            let was = own.ledger.rank(who, faction).ok_or(refusals::MEMBER)?;
            if was == rank {
                return Ok(());
            }
            check_rank(&own, side, faction, rank)?;
            let of = ledger_mut(world).members.entry(who.0).or_default();
            for member in of.iter_mut().filter(|member| member.faction == faction) {
                member.rank = rank;
            }
            say_member(world, who, faction, (Some(was), Some(rank)), mod_id);
        }
        FactionRequest::Leave { who, faction } => {
            let was = own.ledger.rank(who, faction).ok_or(refusals::MEMBER)?;
            leave(world, who, faction);
            say_member(world, who, faction, (Some(was), None), mod_id);
        }
        FactionRequest::Start(agreement) => {
            let sides = [
                kept(&reader, agreement.sides[0])?,
                kept(&reader, agreement.sides[1])?,
            ];
            if sides[0] == sides[1] || sides.contains(&Owner::World) {
                return Err(refusals::HOLDER);
            }
            for side in sides {
                if let Owner::Faction(faction) = side {
                    exists(faction)?;
                }
            }
            if own.ledger.agreement_of(mod_id, agreement.number).is_some() {
                return Err(refusals::NUMBER);
            }
            if own.ledger.agreements.len() + own.ledger.asked.len() >= MOST_AGREEMENTS {
                return Err(refusals::FULL);
            }
            let running = Running {
                mod_id: mod_id.to_string(),
                agreement: Agreement { sides, ..agreement },
                until_ms: None,
                helpers: Default::default(),
                gave_up: BTreeSet::new(),
            };
            let waits_for = asks_whom(&reader, &running.agreement);
            let ledger = ledger_mut(world);
            let order = ledger.next_agreement;
            ledger.next_agreement = order + 1;
            if waits_for.is_empty() {
                begin(world, order, running, mod_id);
                return Ok(());
            }
            let answer_ms = world
                .get_resource::<RuleBookRes>()
                .map_or(rules::world::factions::ANSWER_MS, |book| {
                    book.0.world.factions.answer_ms
                });
            let until_ms = world.resource::<Clock>().time_ms.saturating_add(answer_ms);
            let asked = Asked {
                running: running.clone(),
                waits_for,
                until_ms,
            };
            ledger_mut(world).asked.insert(order, asked);
            say_agreement(world, topics::AGREEMENT_ASKED, &running, mod_id);
        }
        FactionRequest::End { number } => {
            let order = own.ledger.agreement_of(mod_id, number);
            let order = order.ok_or(refusals::NUMBER)?;
            withdraw(world, order, mod_id, None);
            end(world, order, mod_id, None);
        }
        FactionRequest::Stop {
            order,
            reason,
            loser,
        } => end(world, order, reason, loser),
        FactionRequest::Help {
            order,
            who,
            is_second,
        } => {
            // Another cell can have ended the agreement in the same tick.
            let agreements = &mut ledger_mut(world).agreements;
            if let Some(own) = agreements.get_mut(&order)
                && own.helpers.insert(who.0, is_second).is_none()
            {
                let own = own.clone();
                say_helper(world, &own, (who, is_second, true));
            }
        }
        FactionRequest::SafeZone { at, metres } => {
            if metres > 0 && reader.row(at).is_none() {
                return Err(refusals::HOLDER);
            }
            if metres > 0 {
                has_room(&own.ledger.safe_zones, &at.0)?;
            }
            let zones = &mut ledger_mut(world).safe_zones;
            let was = match metres {
                0 => zones.remove(&at.0),
                _ => zones.insert(at.0, metres),
            };
            if was.unwrap_or(0) != metres {
                let facts = [
                    ("metres", metres.to_string()),
                    ("reason", mod_id.to_string()),
                ];
                say(world, topics::SAFE_ZONE_CHANGED, [Some(at.0), None], &facts);
            }
        }
        FactionRequest::Protect { who, on } => {
            if on {
                member(who)?;
                let protected = &own.ledger.protected;
                if protected.len() >= MOST_ENTRIES && !protected.contains(&who.0) {
                    return Err(refusals::FULL);
                }
            }
            let protected = &mut ledger_mut(world).protected;
            let is_new = match on {
                true => protected.insert(who.0),
                false => protected.remove(&who.0),
            };
            if is_new {
                let facts = [
                    ("protected", on.to_string()),
                    ("reason", mod_id.to_string()),
                ];
                say(
                    world,
                    topics::PROTECTED_CHANGED,
                    [Some(who.0), None],
                    &facts,
                );
            }
        }
        FactionRequest::Disguise { who, faction } => {
            if let Some(faction) = faction {
                exists(faction)?;
                member(who)?;
                has_room(&own.ledger.disguises, &who.0)?;
            }
            let disguises = &mut ledger_mut(world).disguises;
            let was = match faction {
                Some(faction) => disguises.insert(who.0, faction),
                None => disguises.remove(&who.0),
            };
            if was != faction {
                let mut facts = vec![
                    ("disguised", faction.is_some().to_string()),
                    ("reason", mod_id.to_string()),
                ];
                facts.extend(faction.map(|faction| ("faction", name_of(world, faction))));
                say(world, topics::DISGUISE_CHANGED, [Some(who.0), None], &facts);
            }
        }
        FactionRequest::Wanted {
            of,
            faction,
            bounty,
        } => {
            exists(faction)?;
            let of = kept(&reader, of)?;
            if bounty.is_some() {
                has_room(&own.ledger.wanted, &(of, faction))?;
            }
            let wanted = &mut ledger_mut(world).wanted;
            let was = match bounty {
                Some(bounty) => wanted.insert((of, faction), bounty),
                None => wanted.remove(&(of, faction)),
            };
            if was != bounty {
                let [kind, group, own_faction] = owner_facts(world, of);
                let facts = [
                    kind,
                    group,
                    own_faction,
                    ("faction", name_of(world, faction)),
                    ("bounty", bounty.unwrap_or(0).to_string()),
                    ("wanted", bounty.is_some().to_string()),
                    ("reason", mod_id.to_string()),
                ];
                let actors = [owner_actor(of), None];
                say(world, topics::WANTED_CHANGED, actors, &facts);
            }
        }
        FactionRequest::Group { who, group } => {
            if !reader.is_party(who) {
                return Err(refusals::ACTOR);
            }
            if group > LAST_GROUP {
                return Err(refusals::GROUP);
            }
            if own.ledger.group(who.0) != group {
                let everybody = own_characters(&reader.worlds);
                let mut scripts = world.resource_mut::<Scripts>();
                scripts.state.part_groups(everybody);
                let was = scripts.state.change_group(who.0, group);
                scripts.gather_goods_again();
                let facts = [
                    ("group", group.to_string()),
                    ("old_group", was.to_string()),
                    ("reason", mod_id.to_string()),
                ];
                say(world, topics::GROUP_CHANGED, [Some(who.0), None], &facts);
            }
        }
        FactionRequest::Create { id, title, like } => {
            let begins = format!("{mod_id}:faction/");
            let is_letter = |byte: u8| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
            };
            let short = id.strip_prefix(&begins).unwrap_or("");
            let is_good = !short.is_empty()
                && short.bytes().all(is_letter)
                && id.len().max(title.len()) <= MOST_FACTION_NAME_BYTES;
            let faction = InternId::of(&id);
            if !is_good || own.def(faction).is_some() || own.catalog.get(like).is_none() {
                return Err(refusals::NAME);
            }
            if own.ledger.made.len() >= MOST_NEW_FACTIONS {
                return Err(refusals::FULL);
            }
            let facts = [
                ("faction", id.clone()),
                ("title", title.clone()),
                ("reason", mod_id.to_string()),
            ];
            let made = crate::script::factions::NewFaction {
                name: id,
                title,
                like,
                mod_id: mod_id.to_string(),
            };
            ledger_mut(world).made.insert(faction, made);
            say(world, topics::FACTION_CREATED, [None, None], &facts);
        }
        FactionRequest::Remove { faction } => {
            let made = own.ledger.made.get(&faction);
            if made.is_none_or(|made| made.mod_id != mod_id) {
                return Err(refusals::NAME);
            }
            remove(world, faction, mod_id);
        }
    }
    Ok(())
}

fn leave(world: &mut World, who: SimId, faction: InternId) {
    let members = &mut ledger_mut(world).members;
    if let Some(of) = members.get_mut(&who.0) {
        of.retain(|member| member.faction != faction);
        if of.is_empty() {
            members.remove(&who.0);
        }
    }
}

/// A faction that a mod made disappears with everything that is known about it, and with its
/// money. A later faction with the same id begins without any.
fn remove(world: &mut World, faction: InternId, mod_id: &str) {
    let name = name_of(world, faction);
    let is_side = |own: &Running| own.agreement.sides.contains(&Owner::Faction(faction));
    let agreements = ledger_of(world).agreements.iter();
    let agreements: Vec<u64> = (agreements.filter(|(_, own)| is_side(own)))
        .map(|(order, _)| *order)
        .collect();
    for order in agreements {
        end(world, order, "faction", None);
    }
    let own = ledger_of(world);
    let members = own.members.keys().map(|who| SimId(*who));
    let members: Vec<(SimId, i16)> = members
        .filter_map(|who| Some((who, own.rank(who, faction)?)))
        .collect();
    for (who, rank) in members {
        leave(world, who, faction);
        say_member(world, who, faction, (Some(rank), None), mod_id);
    }
    let mods = &mut world.resource_mut::<Scripts>().state.mods;
    let is_its = |owner: Owner| owner == Owner::Faction(faction);
    mods.money.retain(|purse, _| !is_its(purse.owner));
    // What a trade that still waits would pay or give back to the faction is gone too.
    let has_part = |held: &HeldTrade| {
        let mut money = held.reserved.money.iter();
        money.any(|(from, _)| is_its(from.owner))
            || held.trade.legs.iter().any(|leg| leg.to.is_some_and(is_its))
    };
    for held in mods.trades.values_mut().filter(|held| has_part(held)) {
        held.reserved.money.retain(|(from, _)| !is_its(from.owner));
        for leg in &mut held.trade.legs {
            leg.to = leg.to.filter(|to| !is_its(*to));
        }
    }
    let ledger = ledger_mut(world);
    ledger.made.remove(&faction);
    ledger.reputations.retain(|(_, of), _| *of != faction);
    ledger.wanted.retain(|(_, of), _| *of != faction);
    ledger.disguises.retain(|_, of| *of != faction);
    ledger
        .relations
        .retain(|(a, b), _| *a != faction && *b != faction);
    let facts = [("faction", name), ("reason", mod_id.to_string())];
    say(world, topics::FACTION_REMOVED, [None, None], &facts);
}

/// Tells that somebody joined or left a faction or has another rank in it.
fn say_member(
    world: &mut World,
    who: SimId,
    faction: InternId,
    (was, is): (Option<i16>, Option<i16>),
    reason: &str,
) {
    let name = name_of(world, faction);
    let text = |rank: Option<i16>| rank.map_or_else(String::new, |rank| rank.to_string());
    if was.is_some() != is.is_some() {
        let facts = [
            ("faction", name.clone()),
            ("joined", is.is_some().to_string()),
            ("rank", text(is.or(was))),
            ("reason", reason.to_string()),
        ];
        say(world, topics::FACTION_MEMBER, [Some(who.0), None], &facts);
    } else {
        let facts = [
            ("faction", name),
            ("rank", text(is)),
            ("old_rank", text(was)),
            ("reason", reason.to_string()),
        ];
        say(world, topics::FACTION_RANK, [Some(who.0), None], &facts);
    }
}

/// How a character or a craft is now, for the ends of an agreement.
#[derive(Clone, Copy)]
struct Condition {
    is_dead: bool,
    /// How much of its vitality or its hull is left.
    percent: Option<i32>,
    at_m: [f32; 3],
}

impl Reader<'_> {
    fn condition(&self, who: SimId) -> Option<Condition> {
        let row = self.row(who)?;
        let percent = match row.is_craft {
            true => self.hull_percent(who),
            false => row.percent,
        };
        Some(Condition {
            is_dead: match row.is_craft {
                true => percent == Some(0),
                false => row.is_alive == Some(false),
            },
            percent,
            at_m: row.at_m,
        })
    }

    /// The world in which a character or a craft is.
    fn world_of(&self, who: SimId) -> &World {
        let at = self.row(who).map_or(0, |row| row.world);
        self.worlds[at]
    }

    /// The side of a character or a craft that is here.
    pub(super) fn side(&self, who: SimId) -> Option<Side> {
        let row = self.row(who)?;
        if row.is_craft {
            return self.craft_side(who);
        }
        Some(Side {
            id: who.0,
            faction: row.faction?,
            party: row.is_party,
        })
    }

    /// The side of a character or a craft that is here, or of a player's character in an area
    /// that this reader does not see.
    fn known_side(&self, who: SimId) -> Option<Side> {
        let party = || {
            self.is_party(who).then_some(Side {
                id: who.0,
                faction: PLAYER,
                party: true,
            })
        };
        self.side(who).or_else(party)
    }

    fn book(&self) -> FactionBook<'_> {
        book(self.worlds[0])
    }

    /// Whether two characters or crafts are in the same area.
    fn are_together(&self, a: SimId, b: SimId) -> bool {
        let at = |who| self.row(who).map(|row| row.world);
        at(a) == at(b)
    }

    /// What `a` and `b` have beside the factions of the game. An area knows that of everybody in
    /// it. When the two are in different areas, it is worked out here, in the area of `a`.
    fn adjustments(&self, a: SimId, b: SimId) -> Arc<Adjustments> {
        let world = self.world_of(a);
        if self.are_together(a, b) || !has_work(world) && !has_work(self.world_of(b)) {
            return Arc::clone(&world.resource::<Scripts>().state.reputation);
        }
        let mut both: Vec<Present> = Vec::new();
        for who in [a, b] {
            let world = self.world_of(who);
            let reader = Reader::new(vec![world]);
            let crew = reader.crew(who);
            for one in crew.iter().copied().chain([who]) {
                both.extend(reader.side(one).map(|side| Present {
                    side,
                    crew: match one == who {
                        true => crew.iter().map(|who| who.0).collect(),
                        false => Vec::new(),
                    },
                    is_safe: is_safe(world, &reader, one),
                }));
            }
        }
        both.sort_unstable_by_key(|own| own.side.id);
        both.dedup_by_key(|own| own.side.id);
        adjusted(world, &both)
    }
}

impl Factions for Reader<'_> {
    fn reputation(&self, of: Owner, faction: InternId) -> Reputation {
        let book = self.book();
        let of = book.reputation_owner(of, |who| self.is_party(who));
        book.reputation(of, faction)
    }

    fn relation(&self, a: InternId, b: InternId) -> Option<i16> {
        self.book().relation(a, b)
    }

    fn name(&self, faction: InternId) -> Option<String> {
        let book = self.book();
        book.def(faction).map(|_| book.name(faction))
    }

    fn memberships(&self, who: SimId) -> Vec<Membership> {
        self.book().memberships(who)
    }

    fn regard(&self, a: SimId, b: SimId) -> Option<Regard> {
        let (from, to) = (self.side(a)?, self.side(b)?);
        let world = self.world_of(a);
        let changed = self.adjustments(a, b);
        let standing = Some(table_of(world).with(&changed));
        let regard = sim_world::factions::regard(standing, from, to);
        let of_crafts = match self.are_together(a, b) {
            true => &world.resource::<sim_world::FactionReputation>().0,
            false => &changed,
        };
        let is_craft = |who| self.row(who).is_some_and(|row| row.is_craft);
        if regard == Regard::Neutral
            && (is_craft(a) || is_craft(b))
            && sim_world::factions::attacks(
                world.resource::<sim_world::CombatLevel>().repute.as_ref(),
                of_crafts,
                from,
                to,
            )
        {
            return Some(Regard::Enemy);
        }
        Some(regard)
    }

    fn may_hurt(&self, a: SimId, b: SimId) -> Option<bool> {
        let (from, to) = (self.side(a)?, self.side(b)?);
        let world = self.world_of(a);
        let changed = self.adjustments(a, b);
        let is_craft = |who| self.row(who).is_some_and(|row| row.is_craft);
        // The guns of a craft hurt whatever they hit.
        if is_craft(a) || is_craft(b) {
            return Some(!changed.protects(a.0, b.0));
        }
        let standing = Some(table_of(world).with(&changed));
        Some(sim_world::factions::may_hurt(standing, from, to))
    }

    fn agreements(&self, of: Owner) -> Vec<(String, Agreement)> {
        self.book().agreements(of)
    }

    fn wanted(&self, of: Owner, faction: InternId) -> Option<u32> {
        (self.book()).wanted(of, faction, |who| self.known_side(who))
    }

    fn group(&self, who: SimId) -> Option<u32> {
        let is_party = self.is_party(who);
        is_party.then(|| ledger_of(self.worlds[0]).group(who.0))
    }
}

/// The factions as a condition of a conversation sees them. The scripts of the area run at that
/// time, so nobody can read the world. This is what was true when they began.
pub(super) struct Here<'a> {
    pub level: &'a Level,
    pub ledger: Arc<FactionLedger>,
    /// How the scripts changed the games' own factions.
    pub changed: Arc<Adjustments>,
    pub session: SessionRules,
    /// The characters of the area.
    pub side: &'a dyn Fn(SimId) -> Option<Side>,
}

impl Here<'_> {
    fn standing(&self) -> Option<Standing<'_>> {
        self.level.repute().map(|table| table.with(&self.changed))
    }

    fn book(&self) -> FactionBook<'_> {
        FactionBook {
            catalog: self.level.faction_records(),
            ledger: &self.ledger,
            standing: self.standing(),
            session: self.session,
            // Only who attacks whom depends on these three, and `changed` has that already.
            area: "",
            system: None,
            players: None,
        }
    }

    fn is_party(&self, who: SimId) -> bool {
        (self.side)(who).is_some_and(|side| side.party)
    }
}

impl Factions for Here<'_> {
    fn reputation(&self, of: Owner, faction: InternId) -> Reputation {
        let book = self.book();
        let of = book.reputation_owner(of, |who| self.is_party(who));
        book.reputation(of, faction)
    }

    fn relation(&self, a: InternId, b: InternId) -> Option<i16> {
        self.book().relation(a, b)
    }

    fn name(&self, faction: InternId) -> Option<String> {
        let book = self.book();
        book.def(faction).map(|_| book.name(faction))
    }

    fn memberships(&self, who: SimId) -> Vec<Membership> {
        self.book().memberships(who)
    }

    fn regard(&self, a: SimId, b: SimId) -> Option<Regard> {
        let (from, to) = ((self.side)(a)?, (self.side)(b)?);
        Some(sim_world::factions::regard(self.standing(), from, to))
    }

    fn may_hurt(&self, a: SimId, b: SimId) -> Option<bool> {
        let (from, to) = ((self.side)(a)?, (self.side)(b)?);
        Some(sim_world::factions::may_hurt(self.standing(), from, to))
    }

    fn agreements(&self, of: Owner) -> Vec<(String, Agreement)> {
        self.book().agreements(of)
    }

    fn wanted(&self, of: Owner, faction: InternId) -> Option<u32> {
        self.book().wanted(of, faction, self.side)
    }

    fn group(&self, who: SimId) -> Option<u32> {
        self.is_party(who).then(|| self.ledger.group(who.0))
    }
}
