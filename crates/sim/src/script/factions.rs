//! What the campaign knows about factions beside the games' own table: who is a member, what the
//! factions remember of characters, who fights whom by agreement, and the groups of players.
//!
//! [`FactionLedger`] belongs to the campaign. Only the host has it, a save keeps it, and mods
//! change it (`kjk.faction@1`). [`FactionBook`] reads it together with the records of the
//! factions. It works out what each area needs for `module::relation` ([`Allegiances`]).
//!
//! None of it exists in a game whose mods do not use factions.

use std::collections::{BTreeMap, BTreeSet};

use faction_api::{FactionCatalog, FactionDef};
use sim_core::campaign::{Belonging, Owner, SessionRules};
use sim_core::faction::{
    Agreement, AgreementKind, Ends, MOST_MEMBERSHIPS, MOST_RELATION, MOST_REPUTATION, Membership,
    Regard, Reputation,
};
use sim_core::{InternId, SimId};
use sim_world::factions::{Allegiance, Allegiances, FIRST_LABEL, Label};
use vehicle_api::Access;

use super::mods::{decode_owner, encode_owner};
use crate::module::{Side, Standing, party_faction};
use crate::wire::{DecodeError, Reader, Writer};

/// One day on the campaign's clock.
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// An agreement that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    /// The mod that asked for it.
    pub mod_id: String,
    pub agreement: Agreement,
    /// The campaign's clock at which it ends.
    pub until_ms: Option<u64>,
}

/// A faction that a mod made while the game runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFaction {
    /// The id as a text, such as `my_mod:faction/wolves`.
    pub name: String,
    pub title: String,
    /// The faction whose record it follows.
    pub like: InternId,
    pub mod_id: String,
}

/// A character attacked somebody who was no enemy. The side of the victim fights the attacker
/// until some time has passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    /// The simulation time at which it ends.
    pub until_ms: u64,
    /// The faction of the game that the victim was in.
    pub faction: u8,
    /// The group of a victim who belongs to the players.
    pub group: Option<u32>,
}

/// See the module documentation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FactionLedger {
    pub reputations: BTreeMap<(Owner, InternId), Reputation>,
    /// The day on the campaign's clock until which the factions forgot infamy.
    pub faded_day: u64,
    /// What two factions think of each other after a mod changed it. The smaller number comes
    /// first in each pair.
    pub relations: BTreeMap<(InternId, InternId), i16>,
    /// The factions of each member, by their numbers.
    pub members: BTreeMap<u32, Vec<Membership>>,
    /// The bounties of those whom a faction looks for.
    pub wanted: BTreeMap<(Owner, InternId), u32>,
    /// The agreements that run, the oldest one first.
    pub agreements: BTreeMap<u64, Running>,
    pub next_agreement: u64,
    /// The characters of the players who are not in the group 0.
    pub groups: BTreeMap<u32, u32>,
    /// The factions that mods made while the game runs.
    pub made: BTreeMap<InternId, NewFaction>,
    /// By the attacker and the victim.
    pub marks: BTreeMap<(u32, u32), Mark>,
}

/// The order of two factions in [`FactionLedger::relations`].
pub fn pair(a: InternId, b: InternId) -> (InternId, InternId) {
    (a.min(b), a.max(b))
}

impl FactionLedger {
    pub fn is_blank(&self) -> bool {
        *self == Self::default()
    }

    pub fn rank(&self, who: SimId, faction: InternId) -> Option<i16> {
        let mut of = self.members.get(&who.0)?.iter();
        of.find(|member| member.faction == faction)
            .map(|member| member.rank)
    }

    /// The group of a character of the players.
    pub fn group(&self, who: u32) -> u32 {
        self.groups.get(&who).copied().unwrap_or(0)
    }

    /// The number of the agreement that the mod `mod_id` calls `number`.
    pub fn agreement_of(&self, mod_id: &str, number: u32) -> Option<u64> {
        let mut all = self.agreements.iter();
        let is_it = |own: &Running| own.mod_id == mod_id && own.agreement.number == number;
        all.find(|(_, own)| is_it(own)).map(|(order, _)| *order)
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u8(u8::from(!self.is_blank()));
        if self.is_blank() {
            return;
        }
        out.u32(self.reputations.len() as u32);
        for ((owner, faction), reputation) in &self.reputations {
            encode_owner(Some(*owner), out);
            faction.encode(out);
            out.u16(reputation.fame);
            out.u16(reputation.infamy);
        }
        out.u64(self.faded_day);
        out.u32(self.relations.len() as u32);
        for ((a, b), relation) in &self.relations {
            a.encode(out);
            b.encode(out);
            out.u16(*relation as u16);
        }
        out.u32(self.members.len() as u32);
        for (who, of) in &self.members {
            out.u32(*who);
            out.u8(of.len() as u8);
            for member in of {
                member.faction.encode(out);
                out.u16(member.rank as u16);
            }
        }
        out.u32(self.wanted.len() as u32);
        for ((owner, faction), bounty) in &self.wanted {
            encode_owner(Some(*owner), out);
            faction.encode(out);
            out.u32(*bounty);
        }
        out.u32(self.agreements.len() as u32);
        for (order, own) in &self.agreements {
            out.u64(*order);
            own.encode(out);
        }
        out.u64(self.next_agreement);
        out.u32(self.groups.len() as u32);
        for (who, group) in &self.groups {
            out.u32(*who);
            out.u32(*group);
        }
        out.u32(self.made.len() as u32);
        for faction in self.made.values() {
            out.string(&faction.name);
            out.string(&faction.title);
            faction.like.encode(out);
            out.string(&faction.mod_id);
        }
        out.u32(self.marks.len() as u32);
        for ((attacker, victim), mark) in &self.marks {
            out.u32(*attacker);
            out.u32(*victim);
            out.u64(mark.until_ms);
            out.u8(mark.faction);
            out.u8(u8::from(mark.group.is_some()));
            out.u32(mark.group.unwrap_or(0));
        }
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let mut ledger = Self::default();
        if input.u8()? == 0 {
            return Ok(ledger);
        }
        for _ in 0..input.u32()? {
            let key = decode_key(input)?;
            let at = input.at();
            let (fame, infamy) = (input.u16()?, input.u16()?);
            if fame.max(infamy) > MOST_REPUTATION {
                return Err(input.invalid("reputation", at));
            }
            ledger.reputations.insert(key, Reputation { fame, infamy });
        }
        ledger.faded_day = input.u64()?;
        for _ in 0..input.u32()? {
            let (a, b) = (InternId::decode(input)?, InternId::decode(input)?);
            let at = input.at();
            let relation = input.u16()? as i16;
            if a >= b || !(-MOST_RELATION..=MOST_RELATION).contains(&relation) {
                return Err(input.invalid("relation of two factions", at));
            }
            ledger.relations.insert((a, b), relation);
        }
        for _ in 0..input.u32()? {
            let who = input.u32()?;
            let at = input.at();
            let count = usize::from(input.u8()?);
            if count > MOST_MEMBERSHIPS {
                return Err(input.invalid("factions of a character", at));
            }
            let of = (0..count).map(|_| {
                Ok(Membership {
                    faction: InternId::decode(input)?,
                    rank: input.u16()? as i16,
                })
            });
            let of = of.collect::<Result<_, DecodeError>>()?;
            ledger.members.insert(who, of);
        }
        for _ in 0..input.u32()? {
            let key = decode_key(input)?;
            ledger.wanted.insert(key, input.u32()?);
        }
        for _ in 0..input.u32()? {
            let order = input.u64()?;
            ledger.agreements.insert(order, Running::decode(input)?);
        }
        ledger.next_agreement = input.u64()?;
        for _ in 0..input.u32()? {
            let (who, group) = (input.u32()?, input.u32()?);
            ledger.groups.insert(who, group);
        }
        for _ in 0..input.u32()? {
            let faction = NewFaction {
                name: input.string()?,
                title: input.string()?,
                like: InternId::decode(input)?,
                mod_id: input.string()?,
            };
            let id = InternId::of(&faction.name);
            ledger.made.insert(id, faction);
        }
        for _ in 0..input.u32()? {
            let key = (input.u32()?, input.u32()?);
            let (until_ms, faction) = (input.u64()?, input.u8()?);
            let has_group = input.u8()? != 0;
            let number = input.u32()?;
            let group = has_group.then_some(number);
            ledger.marks.insert(
                key,
                Mark {
                    until_ms,
                    faction,
                    group,
                },
            );
        }
        Ok(ledger)
    }

    /// Moves everything that belongs to the characters in `goes` into `to`, when they go to
    /// another universe. What they are in the middle of with others here ends.
    pub(crate) fn move_out(&mut self, goes: impl Fn(u32) -> bool, to: &mut FactionLedger) {
        let is_theirs = |owner: Owner| match owner {
            Owner::Holder(who) => goes(who.0),
            _ => false,
        };
        let members = self.members.extract_if(.., |who, _| goes(*who));
        to.members.extend(members);
        let reputations = &mut self.reputations;
        let reputations = reputations.extract_if(.., |(owner, _), _| is_theirs(*owner));
        to.reputations.extend(reputations);
        let wanted = self
            .wanted
            .extract_if(.., |(owner, _), _| is_theirs(*owner));
        to.wanted.extend(wanted);
        let groups = self.groups.extract_if(.., |who, _| goes(*who));
        to.groups.extend(groups);
        self.marks
            .retain(|(attacker, victim), _| !goes(*attacker) && !goes(*victim));
        self.agreements
            .retain(|_, own| !own.agreement.sides.iter().any(|side| is_theirs(*side)));
        // The other universe has to know the factions that the characters are members of.
        let mut named: BTreeSet<InternId> =
            to.members.values().flatten().map(|of| of.faction).collect();
        named.extend(to.reputations.keys().map(|(_, faction)| *faction));
        named.extend(to.wanted.keys().map(|(_, faction)| *faction));
        let made = self.made.iter().filter(|(id, _)| named.contains(id));
        to.made
            .extend(made.map(|(id, faction)| (*id, faction.clone())));
        to.faded_day = self.faded_day;
    }

    /// Adds what characters from another universe bring along. What this universe knows about a
    /// faction stays.
    pub(crate) fn move_in(&mut self, from: &FactionLedger) {
        if self.reputations.is_empty() {
            self.faded_day = from.faded_day;
        }
        self.members.extend(from.members.clone());
        self.reputations.extend(from.reputations.clone());
        self.wanted.extend(from.wanted.clone());
        self.groups.extend(from.groups.clone());
        for (id, faction) in &from.made {
            self.made.entry(*id).or_insert_with(|| faction.clone());
        }
    }
}

fn decode_key(input: &mut Reader) -> Result<(Owner, InternId), DecodeError> {
    let at = input.at();
    let owner = decode_owner(input)?.ok_or_else(|| input.invalid("owner of a reputation", at))?;
    Ok((owner, InternId::decode(input)?))
}

impl Running {
    fn encode(&self, out: &mut Writer) {
        out.string(&self.mod_id);
        let agreement = &self.agreement;
        out.u32(agreement.number);
        out.u8(agreement.kind as u8);
        for side in agreement.sides {
            encode_owner(Some(side), out);
        }
        let ends = &agreement.ends;
        out.u32(ends.seconds.unwrap_or(0));
        out.u32(ends.distance_mm.unwrap_or(0));
        out.u8(ends.health_percent.unwrap_or(0));
        out.u64(self.until_ms.unwrap_or(0));
    }

    fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let mod_id = input.string()?;
        let number = input.u32()?;
        let at = input.at();
        let kind = AgreementKind::of_number(input.u8()?);
        let kind = kind.ok_or_else(|| input.invalid("kind of an agreement", at))?;
        let mut side = || -> Result<Owner, DecodeError> {
            let at = input.at();
            decode_owner(input)?.ok_or_else(|| input.invalid("side of an agreement", at))
        };
        let sides = [side()?, side()?];
        let ends = Ends {
            seconds: Some(input.u32()?).filter(|value| *value > 0),
            distance_mm: Some(input.u32()?).filter(|value| *value > 0),
            health_percent: Some(input.u8()?).filter(|value| *value > 0),
        };
        Ok(Self {
            mod_id,
            agreement: Agreement {
                number,
                kind,
                sides,
                ends,
            },
            until_ms: Some(input.u64()?).filter(|value| *value > 0),
        })
    }
}

/// A character or a craft in an area, for [`FactionBook::allegiances`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Present {
    pub side: Side,
    /// The characters in the seats of a craft. It is on the side of each of them.
    pub crew: Vec<u32>,
}

/// The ledger with the records of the factions and the rules of the session.
#[derive(Clone, Copy)]
pub struct FactionBook<'a> {
    pub catalog: &'a FactionCatalog,
    pub ledger: &'a FactionLedger,
    /// How the games' own factions stand to each other in the area.
    pub standing: Option<Standing<'a>>,
    pub session: SessionRules,
}

impl<'a> FactionBook<'a> {
    /// The record that a faction follows. `None` when it does not exist.
    pub fn def(&self, faction: InternId) -> Option<&'a FactionDef> {
        self.catalog.get(faction).or_else(|| {
            let made = self.ledger.made.get(&faction)?;
            self.catalog.get(made.like)
        })
    }

    /// The row of the games' own table that a faction stands for.
    pub fn row(&self, faction: InternId) -> Option<u8> {
        self.catalog.get(faction)?.record.game_faction
    }

    /// Whether a character can use a seat or a dock port with this access. A soldier of one of
    /// the games' own factions is a member of it without a rank.
    pub fn lets_in(&self, side: Side, access: Access<'_>) -> bool {
        let Access::Members(faction, rank) = access else {
            return true;
        };
        let faction = InternId::of(faction);
        let own = self.ledger.rank(SimId(side.id), faction);
        let Some(def) = self.def(faction) else {
            return false;
        };
        match rank {
            None => own.is_some() || self.row(faction) == Some(party_faction(side)),
            Some(rank) => {
                let least = def.record.ranks.get(rank).map(|rank| rank.rank);
                (own.zip(least)).is_some_and(|(own, least)| i32::from(own) >= least)
            }
        }
    }

    /// What two factions think of each other. `None` when one of them does not exist.
    pub fn relation(&self, a: InternId, b: InternId) -> Option<i16> {
        let (of_a, of_b) = (self.def(a)?, self.def(b)?);
        if a == b {
            return Some(MOST_RELATION);
        }
        if let Some(relation) = self.ledger.relations.get(&pair(a, b)) {
            return Some(*relation);
        }
        if let (Some(a), Some(b)) = (self.row(a), self.row(b)) {
            // The table of the games goes from 0 to 100, and 50 is in the middle.
            let score = self.standing.map(|standing| standing.of(a, b));
            return Some(score.map_or(0, |score| (i16::from(score) - 50) * (MOST_RELATION / 50)));
        }
        let says = |of: &FactionDef, other: InternId| {
            let like = || self.ledger.made.get(&other).map(|made| made.like);
            of.default_relation(other)
                .or_else(|| of.default_relation(like()?))
        };
        Some(match (says(of_a, b), says(of_b, a)) {
            (Some(one), Some(other)) => one.min(other),
            (one, other) => one.or(other).unwrap_or(0),
        })
    }

    /// Whose reputation counts for a character.
    pub fn reputation_of(&self, side: Side) -> Owner {
        match self.session.reputation {
            _ if !side.party => Owner::Holder(SimId(side.id)),
            Belonging::Character => Owner::Holder(SimId(side.id)),
            Belonging::Group => Owner::Group(self.ledger.group(side.id)),
            Belonging::World => Owner::World,
        }
    }

    pub fn reputation(&self, of: Owner, faction: InternId) -> Reputation {
        let known = self.ledger.reputations.get(&(of, faction));
        known.copied().unwrap_or(Reputation::default())
    }

    /// The factions that the characters here are in, each with its label.
    fn labels(&self, all: &[Present]) -> BTreeMap<InternId, Label> {
        let mut labels: BTreeMap<InternId, Label> = BTreeMap::new();
        let ids = all
            .iter()
            .flat_map(|own| own.crew.iter().chain([&own.side.id]));
        let members = ids.filter_map(|id| self.ledger.members.get(id));
        for member in members.flatten() {
            labels.insert(member.faction, 0);
        }
        // What the ledger still has of a mod that is gone counts for nothing.
        labels.retain(|faction, _| self.def(*faction).is_some());
        for (label, nth) in labels.values_mut().zip(FIRST_LABEL..) {
            *label = nth;
        }
        for (row, of) in self.catalog.of_game() {
            labels.insert(of.id, Label::from(row));
        }
        labels
    }

    /// What the characters and the crafts of an area have beside the factions of the game. `None`
    /// when they have nothing. `all` has them by rising number.
    pub fn allegiances(&self, all: &[Present]) -> Option<Allegiances> {
        let labels = self.labels(all);
        let mut next = FIRST_LABEL + labels.len() as Label;
        // The groups and the characters that somebody attacked.
        let mut victims: BTreeMap<u32, Label> = BTreeMap::new();
        let mut groups: BTreeMap<u32, Label> = BTreeMap::new();
        let is_here = |id: u32| all.binary_search_by_key(&id, |own| own.side.id).is_ok();
        let marks = self.ledger.marks.iter();
        for ((_, victim), mark) in marks.filter(|((attacker, _), _)| is_here(*attacker)) {
            victims.entry(*victim).or_insert_with(|| {
                next += 1;
                next
            });
            if let Some(group) = mark.group {
                groups.entry(group).or_insert_with(|| {
                    next += 1;
                    next
                });
            }
        }
        let is_on = |owner: Owner, side: Side| match owner {
            Owner::Holder(who) => who.0 == side.id,
            Owner::Character(who) => who.entity() == Some(SimId(side.id)),
            Owner::Group(group) => side.party && self.ledger.group(side.id) == group,
            Owner::Faction(faction) => {
                self.ledger.rank(SimId(side.id), faction).is_some()
                    || !side.party && self.row(faction) == Some(side.faction)
                    || side.party && self.row(faction) == Some(crate::module::party_faction(side))
            }
            Owner::World => true,
        };
        let mut fights = Vec::new();
        let mut agreements: Vec<&Agreement> = Vec::new();
        for own in self.ledger.agreements.values() {
            let agreement = &own.agreement;
            let is_here = |side: Owner| all.iter().any(|own| is_on(side, own.side));
            if agreement.sides.iter().any(|side| is_here(*side)) && fights.len() < 1 << 15 {
                fights.push(agreement.kind.is_fight());
                agreements.push(agreement);
            }
        }
        let of = |side: Side| {
            let id = side.id;
            let members = self.ledger.members.get(&id).map_or(&[][..], Vec::as_slice);
            let mut own = Allegiance {
                id,
                group: if side.party { self.ledger.group(id) } else { 0 },
                ..Allegiance::default()
            };
            for (agreement, nth) in agreements.iter().zip(0..) {
                let [a, b] = agreement.sides.map(|owner| is_on(owner, side));
                own.agreements.extend(a.then_some((nth, false)));
                own.agreements.extend(b.then_some((nth, true)));
            }
            let known = members.iter().filter(|of| labels.contains_key(&of.faction));
            own.is.extend(known.clone().map(|of| labels[&of.faction]));
            own.is.extend(victims.get(&id));
            if side.party {
                own.is.extend(groups.get(&own.group));
            }
            let counts = self.reputation_of(side);
            let (enemies, friends) = (
                rules::world::factions::MOD_ENEMIES_AT_MOST,
                rules::world::factions::MOD_FRIENDS_AT_LEAST,
            );
            for (faction, label) in &labels {
                let Some(def) = self.def(*faction) else {
                    continue;
                };
                let reputation = self.reputation(counts, *faction);
                let is_wanted = !self.ledger.wanted.is_empty()
                    && (self.ledger.wanted)
                        .keys()
                        .any(|(owner, by)| by == faction && is_on(*owner, side));
                let mut relations = known
                    .clone()
                    .filter(|of| of.faction != *faction)
                    .filter_map(|of| self.relation(of.faction, *faction));
                let is_foe = is_wanted
                    || def.attacks(reputation)
                    || relations.clone().any(|relation| relation <= enemies);
                if is_foe {
                    own.foes.push(*label);
                } else if def.welcomes(reputation) || relations.any(|relation| relation >= friends)
                {
                    own.friends.push(*label);
                }
            }
            for ((_, victim), mark) in self.ledger.marks.range((id, 0)..=(id, u32::MAX)) {
                own.foes.extend(victims.get(victim));
                match mark.group {
                    Some(group) => own.foes.extend(groups.get(&group)),
                    None => own.foes.push(Label::from(mark.faction)),
                }
                let of = self.ledger.members.get(victim).into_iter().flatten();
                own.foes.extend(of.filter_map(|of| labels.get(&of.faction)));
            }
            own
        };
        let mut people: BTreeMap<u32, Allegiance> = BTreeMap::new();
        for present in all {
            people.insert(present.side.id, of(present.side));
        }
        // A craft is on the side of everybody in it.
        for present in all.iter().filter(|own| !own.crew.is_empty()) {
            let crew = present.crew.iter().filter_map(|id| people.get(id).cloned());
            let crew: Vec<Allegiance> = crew.collect();
            let Some(own) = people.get_mut(&present.side.id) else {
                continue;
            };
            for one in crew {
                if present.side.party {
                    own.group = own.group.max(one.group);
                }
                own.agreements.extend(one.agreements);
                own.is.extend(one.is);
                own.foes.extend(one.foes);
                own.friends.extend(one.friends);
            }
        }
        let people = people.into_values().map(|mut own| {
            own.agreements.sort_unstable();
            own.agreements.dedup();
            for labels in [&mut own.is, &mut own.foes, &mut own.friends] {
                labels.sort_unstable();
                labels.dedup();
            }
            own
        });
        let people: Vec<Allegiance> = people.filter(|own| !own.is_plain()).collect();
        (!people.is_empty()).then(|| Allegiances {
            people,
            fights,
            groups: self.session.players,
            rivals: Vec::new(),
        })
    }

    /// The agreements whose time is over.
    pub fn overdue(&self, campaign_ms: u64) -> Vec<u64> {
        let all = self.ledger.agreements.iter();
        let is_over = |own: &Running| own.until_ms.is_some_and(|until| until <= campaign_ms);
        all.filter(|(_, own)| is_over(own))
            .map(|(order, _)| *order)
            .collect()
    }

    /// The reputations of which the factions forget something, because days passed, with their
    /// new values.
    pub fn faded(&self, campaign_ms: u64) -> Vec<((Owner, InternId), Reputation)> {
        let days = (campaign_ms / DAY_MS).saturating_sub(self.ledger.faded_day);
        if days == 0 {
            return Vec::new();
        }
        let all = self.ledger.reputations.iter();
        all.filter_map(|(key, reputation)| {
            let each = u64::from(self.def(key.1)?.record.infamy_decay_per_day);
            let less = days.saturating_mul(each).min(u64::from(MOST_REPUTATION)) as i32;
            let to = reputation.changed(0, -less);
            (to != *reputation).then_some((*key, to))
        })
        .collect()
    }
}

/// The day of a moment on the campaign's clock.
pub const fn day_of(campaign_ms: u64) -> u64 {
    campaign_ms / DAY_MS
}

fn encode_labels(labels: &[Label], out: &mut Writer) {
    out.u16(labels.len() as u16);
    for label in labels {
        out.u16(*label);
    }
}

fn decode_labels(input: &mut Reader) -> Result<Vec<Label>, DecodeError> {
    let mut labels: Vec<Label> = Vec::new();
    for _ in 0..input.u16()? {
        let at = input.at();
        let label = input.u16()?;
        if labels.last().is_some_and(|last| *last >= label) {
            return Err(input.invalid("order of the labels of a character", at));
        }
        labels.push(label);
    }
    Ok(labels)
}

pub(crate) fn encode_allegiances(own: &Allegiances, out: &mut Writer) {
    out.u8(own.groups as u8);
    out.u16(own.fights.len() as u16);
    for is_fight in &own.fights {
        out.u8(u8::from(*is_fight));
    }
    out.u32(own.people.len() as u32);
    for one in &own.people {
        out.u32(one.id);
        out.u32(one.group);
        out.u16(one.agreements.len() as u16);
        for (nth, is_second) in &one.agreements {
            // There are fewer than 32,768 agreements in one area.
            out.u16(nth << 1 | u16::from(*is_second));
        }
        encode_labels(&one.is, out);
        encode_labels(&one.foes, out);
        encode_labels(&one.friends, out);
    }
    out.u32(own.rivals.len() as u32);
    for (who, others) in &own.rivals {
        out.u32(*who);
        out.u32(others.len() as u32);
        for other in others {
            out.u32(*other);
        }
    }
}

/// A number that has to be above `last`.
fn rising(input: &mut Reader, last: Option<u32>) -> Result<u32, DecodeError> {
    let at = input.at();
    let id = input.u32()?;
    if last.is_some_and(|last| last >= id) {
        return Err(input.invalid("order of characters", at));
    }
    Ok(id)
}

pub(crate) fn decode_allegiances(input: &mut Reader) -> Result<Allegiances, DecodeError> {
    let at = input.at();
    let groups = Regard::of_number(i32::from(input.u8()?));
    let groups = groups.ok_or_else(|| input.invalid("relation of groups", at))?;
    let fights = (0..input.u16()?).map(|_| Ok(input.u8()? != 0));
    let fights = fights.collect::<Result<Vec<bool>, DecodeError>>()?;
    let mut people: Vec<Allegiance> = Vec::new();
    for _ in 0..input.u32()? {
        let id = rising(input, people.last().map(|one| one.id))?;
        let group = input.u32()?;
        let mut agreements: Vec<(u16, bool)> = Vec::new();
        for _ in 0..input.u16()? {
            let at = input.at();
            let both = input.u16()?;
            let side = (both >> 1, both & 1 != 0);
            if agreements.last().is_some_and(|last| *last >= side) {
                return Err(input.invalid("order of the agreements of a character", at));
            }
            agreements.push(side);
        }
        people.push(Allegiance {
            id,
            group,
            agreements,
            is: decode_labels(input)?,
            foes: decode_labels(input)?,
            friends: decode_labels(input)?,
        });
    }
    let mut rivals: Vec<(u32, Vec<u32>)> = Vec::new();
    for _ in 0..input.u32()? {
        let who = rising(input, rivals.last().map(|(id, _)| *id))?;
        let mut others: Vec<u32> = Vec::new();
        for _ in 0..input.u32()? {
            others.push(rising(input, others.last().copied())?);
        }
        rivals.push((who, others));
    }
    Ok(Allegiances {
        people,
        fights,
        groups,
        rivals,
    })
}
