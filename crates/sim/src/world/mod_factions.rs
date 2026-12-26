//! What mods read and change about factions, reputation, agreements and groups
//! (`sim_core::faction`), and what each area works out from it for `module::relation`.

use std::sync::Arc;

use bevy_ecs::prelude::*;
use bevy_ecs::query::Allow;
use sim_core::campaign::{ModRequest, Owner, Request};
use sim_core::events::topics;
use sim_core::faction::{
    Agreement, FactionRequest, Factions, MOST_AGREEMENTS, MOST_FACTION_NAME_BYTES,
    MOST_MEMBERSHIPS, MOST_NEW_FACTIONS, MOST_RELATION, Membership, Regard, Reputation,
};
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions::PLAYER;
use sim_world::craft::Seats;
use vehicle_api::Access;

use super::mod_campaign::{Reader, SCRIPTS, cell_of, is_cell, tell};
use super::scripts::Scripts;
use super::{Away, Clock, Fighting, Id, Static};
use crate::events::Told;
use crate::hooks::Hooks;
use crate::module::{Adjustments, Repute, Side, relation};
use crate::script::factions::{FactionBook, FactionLedger, Mark, Present, Running, day_of, pair};
use crate::script::mods::{Refusal, refusals};

/// What the area worked out last, so that it does nothing while nothing changes.
#[derive(Resource, Default)]
pub(crate) struct Worked {
    ledger: Arc<FactionLedger>,
    present: Vec<Present>,
    result: Arc<Adjustments>,
}

/// The crafts that hit somebody in this tick, each with the craft that it hit. It is empty
/// between two ticks.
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
    }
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
    let made = ledger_of(world).made.get(&faction).map(|made| &made.name);
    let level = &world.resource::<Static>().0;
    let known = || level.faction_records().get(faction).map(|def| &def.name);
    made.or_else(known)
        .map_or_else(|| faction.0.to_string(), Clone::clone)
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
            }));
        }
    }
    all.sort_unstable_by_key(|own| own.side.id);
    all.dedup_by_key(|own| own.side.id);
    all
}

/// Whether the area has to do anything with factions.
pub(crate) fn has_work(world: &World) -> bool {
    let state = &world.resource::<Scripts>().state;
    !state.mods.factions.is_blank()
        || state.reputation.allegiances.is_some()
        || world.resource::<Hooks>().session.attack_mark_ms.is_some()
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
    let is_same = (Arc::ptr_eq(&was.ledger, ledger) || was.ledger == *ledger)
        && was.present == present
        && was.result.iter().eq(changed.iter())
        && was.result.boardings == changed.boardings;
    let result = if is_same {
        Arc::clone(&was.result)
    } else {
        let allegiances = book(world).allegiances(&present).map(|mut all| {
            let known = changed.with_allegiances(Some(Arc::new(all.clone())));
            let table = table_of(world);
            let party: Vec<Side> = (present.iter().map(|own| own.side))
                .filter(|side| side.party)
                .collect();
            all.find_rivals(|a, b| relation(Some(table.with(&known)), a, b), &party);
            Arc::new(all)
        });
        Arc::new(changed.with_allegiances(allegiances))
    };
    if result.allegiances != changed.allegiances {
        world.resource_mut::<Scripts>().state.reputation = Arc::clone(&result);
    }
    let ledger = Arc::clone(ledger_of(world));
    *world.resource_mut::<Worked>() = Worked {
        ledger,
        present,
        result,
    };
}

/// The table of the games' factions. An area without one has an empty table, in which each
/// faction is only a friend of itself.
fn table_of(world: &World) -> &Repute {
    static NONE: Repute = Repute { rows: Vec::new() };
    let level = &world.resource::<Static>().0;
    level.repute().unwrap_or(&NONE)
}

/// Marks those who attacked somebody in this tick who was no enemy.
pub(crate) fn mark_attacks(world: &mut World) {
    let by_craft = std::mem::take(&mut world.resource_mut::<CraftAttacks>().0);
    let Some(lasts_ms) = world.resource::<Hooks>().session.attack_mark_ms else {
        return;
    };
    let now = world.resource::<Clock>().time_ms;
    let mut attacks = by_craft;
    if let Some(mut people) = world.try_query::<(&Id, &Fighting)>() {
        for (id, fighting) in people.iter(world) {
            let last = fighting.0.last_attacker.filter(|(_, at)| *at >= now);
            attacks.extend(last.map(|(by, _)| (by, id.0)));
        }
    }
    if attacks.is_empty() {
        return;
    }
    attacks.sort_unstable();
    attacks.dedup();
    let reader = Reader::new(vec![&*world]);
    let ledger = ledger_of(world);
    let mut marks = Vec::new();
    for (attacker, victim) in attacks {
        let (Some(from), Some(to)) = (reader.side(attacker), reader.side(victim)) else {
            continue;
        };
        let key = (attacker.0, victim.0);
        let group = |side: Side| side.party.then(|| ledger.group(side.id));
        let is_own = from.party && group(from) == group(to);
        let is_enemy = reader.regard(attacker, victim) == Some(Regard::Enemy);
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
        || !book(world).overdue(campaign_ms).is_empty()
        || !ledger.reputations.is_empty() && ledger.faded_day != day_of(campaign_ms)
}

/// What only time changes: agreements and marks end, and factions forget infamy. In a universe
/// one cell does it for all of them.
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
        set_reputation(world, (owner, faction), to, "time");
    }
    for order in overdue {
        end(world, order, "time");
    }
}

/// The agreements that end because of what the characters here do, each with the reason.
fn broken(world: &World) -> Vec<(u64, &'static str)> {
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
        let mut here = sides.iter().flatten();
        if here.clone().any(|side| side.is_dead) {
            broken.push((*order, "death"));
        } else if here.any(|side| side.percent.is_some_and(|percent| percent < least)) {
            broken.push((*order, "health"));
        } else if let Some(most_mm) = ends.distance_mm {
            let is_far = match sides {
                [Some(a), Some(b)] => {
                    let away = sim_core::math::sub(a.at_m, b.at_m).map(f64::from);
                    let away: f64 = away.iter().map(|part| part * part).sum();
                    let most = f64::from(most_mm) / 1000.0;
                    away > most * most
                }
                [None, None] => false,
                // Somebody who is in another place is too far away.
                _ => are_holders,
            };
            if is_far {
                broken.push((*order, "distance"));
            }
        }
    }
    broken
}

/// The work of an area at the end of its tick, after the requests of the mods.
pub(crate) fn finish(world: &mut World) {
    mark_attacks(world);
    let broken = broken(world);
    if is_cell(world) {
        let cell = cell_of(world);
        if !broken.is_empty() {
            let overlay = world.get_resource_or_insert_with(sim_world::CampaignOverlay::default);
            let overlay = overlay.into_inner();
            for (order, reason) in broken {
                let request = FactionRequest::Stop { order, reason };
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
        for (order, reason) in broken {
            end(world, order, reason);
        }
    }
    work_out(world);
}

/// The facts of an event about `owner`: its kind, and the number of a group.
fn owner_facts(owner: Owner) -> (Option<u32>, [(&'static str, String); 2]) {
    let (who, kind, group) = match owner {
        Owner::Holder(who) => (Some(who.0), "character", String::new()),
        Owner::Character(who) => (who.entity().map(|who| who.0), "character", String::new()),
        Owner::Group(group) => (None, "group", group.to_string()),
        Owner::Faction(faction) => (None, "faction", faction.0.to_string()),
        Owner::World => (None, "world", String::new()),
    };
    (who, [("owner", kind.to_string()), ("group", group)])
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
) {
    let today = day_of(super::state::moment(world).campaign_ms);
    let ledger = ledger_mut(world);
    if ledger.reputations.is_empty() {
        ledger.faded_day = today;
    }
    let key = (owner, faction);
    let was = match to == Reputation::default() {
        true => ledger.reputations.remove(&key),
        false => ledger.reputations.insert(key, to),
    };
    let was = was.unwrap_or(Reputation::default());
    if was == to {
        return;
    }
    let (who, [kind, group]) = owner_facts(owner);
    let facts = [
        kind,
        group,
        ("faction", name_of(world, faction)),
        ("fame", to.fame.to_string()),
        ("infamy", to.infamy.to_string()),
        ("old_fame", was.fame.to_string()),
        ("old_infamy", was.infamy.to_string()),
        ("reason", reason.to_string()),
    ];
    say(world, topics::FACTION_REPUTATION, [who, None], &facts);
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

fn say_agreement(world: &mut World, topic: &'static str, own: &Running, reason: &str) {
    let [a, b] = own.agreement.sides;
    let facts = [
        ("kind", own.agreement.kind.word().to_string()),
        ("number", own.agreement.number.to_string()),
        ("by", own.mod_id.clone()),
        ("side_a", side_text(world, a)),
        ("side_b", side_text(world, b)),
        ("reason", reason.to_string()),
    ];
    let actors = [a, b].map(|side| owner_facts(side).0);
    say(world, topic, actors, &facts);
}

fn end(world: &mut World, order: u64, reason: &str) {
    if let Some(own) = ledger_mut(world).agreements.remove(&order) {
        say_agreement(world, topics::AGREEMENT_ENDED, &own, reason);
    }
}

/// The owner of a reputation or a mark, as the ledger has it.
fn kept(reader: &Reader<'_>, owner: Owner) -> Result<Owner, Refusal> {
    match owner {
        Owner::Character(who) => who.entity().map(Owner::Holder).ok_or(refusals::HOLDER),
        Owner::Holder(who) if reader.side(who).is_none() && !reader.is_party(who) => {
            Err(refusals::HOLDER)
        }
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

/// Carries out what the mod `mod_id` asked for.
pub(super) fn change(
    world: &mut World,
    mod_id: &str,
    request: FactionRequest,
) -> Result<(), Refusal> {
    let reader = Reader::new(vec![&*world]);
    let own = book(world);
    let exists = |faction| own.def(faction).map(drop).ok_or(refusals::NAME);
    let member = |who: SimId| {
        let party = || {
            reader.is_party(who).then_some(Side {
                id: who.0,
                faction: PLAYER,
                party: true,
            })
        };
        reader.side(who).or_else(party).ok_or(refusals::HOLDER)
    };
    match request {
        FactionRequest::Reputation {
            of,
            faction,
            fame,
            infamy,
        } => {
            exists(faction)?;
            let of = reader.reputation_owner(kept(&reader, of)?);
            let to = own.reputation(of, faction).changed(fame, infamy);
            set_reputation(world, (of, faction), to, mod_id);
        }
        FactionRequest::Pardon { of, faction } => {
            let def = own.def(faction).ok_or(refusals::NAME)?;
            if !def.record.can_pardon {
                return Err(refusals::RULES);
            }
            let of = reader.reputation_owner(kept(&reader, of)?);
            let to = Reputation {
                infamy: 0,
                ..own.reputation(of, faction)
            };
            set_reputation(world, (of, faction), to, mod_id);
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
            if own.ledger.agreements.len() >= MOST_AGREEMENTS {
                return Err(refusals::FULL);
            }
            let now = super::state::moment(world).campaign_ms;
            let lasts = agreement
                .ends
                .seconds
                .map(|seconds| u64::from(seconds) * 1000);
            let running = Running {
                mod_id: mod_id.to_string(),
                agreement: Agreement { sides, ..agreement },
                until_ms: lasts.map(|lasts| now.saturating_add(lasts)),
            };
            let ledger = ledger_mut(world);
            let order = ledger.next_agreement;
            ledger.next_agreement = order + 1;
            ledger.agreements.insert(order, running.clone());
            say_agreement(world, topics::AGREEMENT_STARTED, &running, mod_id);
        }
        FactionRequest::End { number } => {
            let order = own.ledger.agreement_of(mod_id, number);
            end(world, order.ok_or(refusals::NUMBER)?, mod_id);
        }
        FactionRequest::Stop { order, reason } => end(world, order, reason),
        FactionRequest::Wanted {
            of,
            faction,
            bounty,
        } => {
            exists(faction)?;
            let of = kept(&reader, of)?;
            let wanted = &mut ledger_mut(world).wanted;
            let was = match bounty {
                Some(bounty) => wanted.insert((of, faction), bounty),
                None => wanted.remove(&(of, faction)),
            };
            if was != bounty {
                let (who, [kind, group]) = owner_facts(of);
                let facts = [
                    kind,
                    group,
                    ("faction", name_of(world, faction)),
                    ("bounty", bounty.unwrap_or(0).to_string()),
                    ("wanted", bounty.is_some().to_string()),
                    ("reason", mod_id.to_string()),
                ];
                say(world, topics::WANTED_CHANGED, [who, None], &facts);
            }
        }
        FactionRequest::Group { who, group } => {
            if !reader.is_party(who) {
                return Err(refusals::ACTOR);
            }
            let groups = &mut ledger_mut(world).groups;
            let was = match group {
                0 => groups.remove(&who.0),
                _ => groups.insert(who.0, group),
            };
            let was = was.unwrap_or(0);
            if was != group {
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

/// A faction that a mod made disappears with everything that is known about it.
fn remove(world: &mut World, faction: InternId, mod_id: &str) {
    let name = name_of(world, faction);
    let is_side = |own: &Running| own.agreement.sides.contains(&Owner::Faction(faction));
    let agreements = ledger_of(world).agreements.iter();
    let agreements: Vec<u64> = (agreements.filter(|(_, own)| is_side(own)))
        .map(|(order, _)| *order)
        .collect();
    for order in agreements {
        end(world, order, "faction");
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
    let ledger = ledger_mut(world);
    ledger.made.remove(&faction);
    ledger.reputations.retain(|(_, of), _| *of != faction);
    ledger.wanted.retain(|(_, of), _| *of != faction);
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

    fn book(&self) -> FactionBook<'_> {
        book(self.worlds[0])
    }

    /// Whose reputation counts for `owner`.
    fn reputation_owner(&self, owner: Owner) -> Owner {
        match owner {
            Owner::Holder(who) => self.book().reputation_of(Side {
                id: who.0,
                faction: 0,
                party: self.is_party(who),
            }),
            Owner::Character(who) => match who.entity() {
                Some(who) => self.reputation_owner(Owner::Holder(who)),
                None => owner,
            },
            owner => owner,
        }
    }
}

impl Factions for Reader<'_> {
    fn reputation(&self, of: Owner, faction: InternId) -> Reputation {
        self.book().reputation(self.reputation_owner(of), faction)
    }

    fn relation(&self, a: InternId, b: InternId) -> Option<i16> {
        self.book().relation(a, b)
    }

    fn name(&self, faction: InternId) -> Option<String> {
        self.book().def(faction)?;
        Some(name_of(self.worlds[0], faction))
    }

    fn memberships(&self, who: SimId) -> Vec<Membership> {
        let members = &ledger_of(self.worlds[0]).members;
        members.get(&who.0).map_or_else(Vec::new, Clone::clone)
    }

    fn regard(&self, a: SimId, b: SimId) -> Option<Regard> {
        let (from, to) = (self.side(a)?, self.side(b)?);
        let world = self.world_of(a);
        let changed = &world.resource::<Scripts>().state.reputation;
        let standing = Some(table_of(world).with(changed));
        let regard = sim_world::factions::regard(standing, from, to);
        let is_craft = |who| self.row(who).is_some_and(|row| row.is_craft);
        if regard == Regard::Neutral
            && (is_craft(a) || is_craft(b))
            && sim_world::factions::attacks(
                world.resource::<sim_world::CombatLevel>().repute.as_ref(),
                &world.resource::<sim_world::FactionReputation>().0,
                from,
                to,
            )
        {
            return Some(Regard::Enemy);
        }
        Some(regard)
    }

    fn agreements(&self, of: Owner) -> Vec<(String, Agreement)> {
        let of = match of {
            Owner::Character(who) => who.entity().map_or(of, Owner::Holder),
            of => of,
        };
        let all = ledger_of(self.worlds[0]).agreements.values();
        all.filter(|own| own.agreement.sides.contains(&of))
            .map(|own| (own.mod_id.clone(), own.agreement))
            .collect()
    }

    fn wanted(&self, of: Owner, faction: InternId) -> Option<u32> {
        let of = match of {
            Owner::Character(who) => Owner::Holder(who.entity()?),
            of => of,
        };
        let wanted = &ledger_of(self.worlds[0]).wanted;
        wanted.get(&(of, faction)).copied()
    }

    fn group(&self, who: SimId) -> Option<u32> {
        let is_party = self.is_party(who);
        is_party.then(|| ledger_of(self.worlds[0]).group(who.0))
    }
}
