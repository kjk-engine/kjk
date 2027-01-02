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
use sim_core::campaign::{Belonging, HelperRule, Owner, SessionRules};
use sim_core::faction::{
    Agreement, AgreementKind, Ends, MOST_MEMBERSHIPS, MOST_RELATION, MOST_REPUTATION, Membership,
    Regard, Reputation,
};
use sim_core::{InternId, SimId};
use sim_world::factions::{Allegiance, Allegiances, FIRST_LABEL, Label, OnSides, Question, Terms};
use sim_world::native_hooks::{PlayersRule, Strangers};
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
    /// The characters who helped a side and so joined it, each with whether that is the second
    /// side (`HelperRule::Joins`).
    pub helpers: BTreeMap<u32, bool>,
    /// The players' characters who gave up. A group gives up when all of its players did.
    pub gave_up: BTreeSet<u32>,
}

/// A duel or a war that begins when the players of both sides accept it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub running: Running,
    /// The players' characters who have not answered yet.
    pub waits_for: BTreeSet<u32>,
    /// The simulation time at which the question is over.
    pub until_ms: u64,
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
    /// The duels and wars that wait for an answer. They get their numbers together with
    /// `agreements`.
    pub asked: BTreeMap<u64, Asked>,
    /// The safe zones, by the character, the thing or the craft in the middle of each, with the
    /// radius in metres.
    pub safe_zones: BTreeMap<u32, u32>,
    /// The characters and crafts that the story protects.
    pub protected: BTreeSet<u32>,
    /// The disguised characters, each with the faction that others take it for a member of.
    pub disguises: BTreeMap<u32, InternId>,
}

/// The order of two factions in [`FactionLedger::relations`].
pub fn pair(a: InternId, b: InternId) -> (InternId, InternId) {
    (a.min(b), a.max(b))
}

impl FactionLedger {
    /// Whether it says nothing. Every area asks this in every tick.
    pub fn is_blank(&self) -> bool {
        let Self {
            reputations,
            faded_day,
            relations,
            members,
            wanted,
            agreements,
            next_agreement,
            groups,
            made,
            marks,
            asked,
            safe_zones,
            protected,
            disguises,
        } = self;
        (*faded_day, *next_agreement) == (0, 0)
            && reputations.is_empty()
            && relations.is_empty()
            && members.is_empty()
            && wanted.is_empty()
            && agreements.is_empty()
            && groups.is_empty()
            && made.is_empty()
            && marks.is_empty()
            && asked.is_empty()
            && safe_zones.is_empty()
            && protected.is_empty()
            && disguises.is_empty()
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

    /// The number of the agreement that the mod `mod_id` calls `number`. It runs, or it waits for
    /// an answer.
    pub fn agreement_of(&self, mod_id: &str, number: u32) -> Option<u64> {
        let waiting = self.asked.iter().map(|(order, own)| (order, &own.running));
        let mut all = self.agreements.iter().chain(waiting);
        let is_it = |own: &Running| own.mod_id == mod_id && own.agreement.number == number;
        all.find(|(_, own)| is_it(own)).map(|(order, _)| *order)
    }

    /// Whether the ledger has something that its first form in a save had no place for.
    fn has_more(&self) -> bool {
        let has_more = |own: &Running| !own.helpers.is_empty() || !own.gave_up.is_empty();
        self.agreements.values().any(has_more)
            || !self.asked.is_empty()
            || !self.safe_zones.is_empty()
            || !self.protected.is_empty()
            || !self.disguises.is_empty()
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        let has_more = self.has_more();
        out.u8(match (self.is_blank(), has_more) {
            (true, _) => 0,
            (false, false) => 1,
            (false, true) => 2,
        });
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
        if has_more {
            self.encode_more(out);
        }
    }

    fn encode_more(&self, out: &mut Writer) {
        for own in self.agreements.values() {
            own.encode_more(out);
        }
        out.u32(self.asked.len() as u32);
        for (order, own) in &self.asked {
            out.u64(*order);
            own.running.encode(out);
            encode_ids(&own.waits_for, out);
            out.u64(own.until_ms);
        }
        out.u32(self.safe_zones.len() as u32);
        for (at, metres) in &self.safe_zones {
            out.u32(*at);
            out.u32(*metres);
        }
        encode_ids(&self.protected, out);
        out.u32(self.disguises.len() as u32);
        for (who, faction) in &self.disguises {
            out.u32(*who);
            faction.encode(out);
        }
    }

    fn decode_more(&mut self, input: &mut Reader) -> Result<(), DecodeError> {
        for own in self.agreements.values_mut() {
            own.decode_more(input)?;
        }
        for _ in 0..input.u32()? {
            let order = input.u64()?;
            let own = Asked {
                running: Running::decode(input)?,
                waits_for: decode_ids(input)?,
                until_ms: input.u64()?,
            };
            self.asked.insert(order, own);
        }
        for _ in 0..input.u32()? {
            let (at, metres) = (input.u32()?, input.u32()?);
            self.safe_zones.insert(at, metres);
        }
        self.protected = decode_ids(input)?;
        for _ in 0..input.u32()? {
            let who = input.u32()?;
            self.disguises.insert(who, InternId::decode(input)?);
        }
        Ok(())
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let mut ledger = Self::default();
        let at = input.at();
        let form = input.u8()?;
        match form {
            0 => return Ok(ledger),
            1 | 2 => {}
            _ => return Err(input.invalid("form of what is known about factions", at)),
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
        if form == 2 {
            ledger.decode_more(input)?;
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
        let stays = |own: &Running| !own.agreement.sides.iter().any(|side| is_theirs(*side));
        self.agreements.retain(|_, own| stays(own));
        for own in self.agreements.values_mut() {
            own.helpers.retain(|who, _| !goes(*who));
            own.gave_up.retain(|who| !goes(*who));
        }
        (self.asked)
            .retain(|_, own| stays(&own.running) && !own.waits_for.iter().any(|who| goes(*who)));
        let safe_zones = self.safe_zones.extract_if(.., |at, _| goes(*at));
        to.safe_zones.extend(safe_zones);
        let protected = self.protected.extract_if(.., |who| goes(*who));
        to.protected.extend(protected);
        let disguises = self.disguises.extract_if(.., |who, _| goes(*who));
        to.disguises.extend(disguises);
        // The other universe has to know the factions that the characters are members of.
        let mut named: BTreeSet<InternId> =
            to.members.values().flatten().map(|of| of.faction).collect();
        named.extend(to.reputations.keys().map(|(_, faction)| *faction));
        named.extend(to.wanted.keys().map(|(_, faction)| *faction));
        named.extend(to.disguises.values());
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
        self.safe_zones.extend(from.safe_zones.clone());
        self.protected.extend(from.protected.clone());
        self.disguises.extend(from.disguises.clone());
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

fn encode_ids(ids: &BTreeSet<u32>, out: &mut Writer) {
    out.u32(ids.len() as u32);
    for id in ids {
        out.u32(*id);
    }
}

fn decode_ids(input: &mut Reader) -> Result<BTreeSet<u32>, DecodeError> {
    (0..input.u32()?).map(|_| input.u32()).collect()
}

impl Running {
    /// What the first form of the ledger in a save had no place for.
    fn encode_more(&self, out: &mut Writer) {
        out.u32(self.helpers.len() as u32);
        for (who, is_second) in &self.helpers {
            out.u32(*who);
            out.u8(u8::from(*is_second));
        }
        encode_ids(&self.gave_up, out);
    }

    fn decode_more(&mut self, input: &mut Reader) -> Result<(), DecodeError> {
        for _ in 0..input.u32()? {
            let (who, is_second) = (input.u32()?, input.u8()? != 0);
            self.helpers.insert(who, is_second);
        }
        self.gave_up = decode_ids(input)?;
        Ok(())
    }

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
            helpers: BTreeMap::new(),
            gave_up: BTreeSet::new(),
        })
    }
}

/// A character or a craft in an area, for [`FactionBook::allegiances`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Present {
    pub side: Side,
    /// The characters in the seats of a craft. It is on the side of each of them.
    pub crew: Vec<u32>,
    /// It is in a safe zone or in a scene, or the story protects it.
    pub is_safe: bool,
}

/// The ledger with the records of the factions and the rules of the session.
#[derive(Clone, Copy)]
pub struct FactionBook<'a> {
    pub catalog: &'a FactionCatalog,
    pub ledger: &'a FactionLedger,
    /// How the games' own factions stand to each other in the area.
    pub standing: Option<Standing<'a>>,
    pub session: SessionRules,
    /// The name of the area, in lower case letters. It is empty in space.
    pub area: &'a str,
    /// The star system that the place is in.
    pub system: Option<InternId>,
    /// What native code of the project says about players in different groups
    /// (`NativeHooks::players`).
    pub players: Option<&'a dyn PlayersRule>,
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

    /// Whose reputation counts for `owner`. `is_party` says whether a character belongs to the
    /// players.
    pub fn reputation_owner(&self, owner: Owner, is_party: impl Fn(SimId) -> bool) -> Owner {
        let who = match owner {
            Owner::Holder(who) => Some(who),
            Owner::Character(who) => who.entity(),
            _ => None,
        };
        who.map_or(owner, |who| {
            self.reputation_of(Side {
                id: who.0,
                faction: 0,
                party: is_party(who),
            })
        })
    }

    /// The id of a faction. It is a number when nobody knows the faction.
    pub fn name(&self, faction: InternId) -> String {
        let made = self.ledger.made.get(&faction).map(|made| &made.name);
        let known = || self.catalog.get(faction).map(|def| &def.name);
        made.or_else(known)
            .map_or_else(|| faction.0.to_string(), Clone::clone)
    }

    /// The agreements in which `of` is a side, each with the mod that made it.
    pub fn agreements(&self, of: Owner) -> Vec<(String, Agreement)> {
        let of = match of {
            Owner::Character(who) => who.entity().map_or(of, Owner::Holder),
            of => of,
        };
        let all = self.ledger.agreements.values();
        all.filter(|own| own.agreement.sides.contains(&of))
            .map(|own| (own.mod_id.clone(), own.agreement))
            .collect()
    }

    /// The marks for which `faction` looks for a character, each with its owner and the bounty. The
    /// mark can be on a group or a faction that the character belongs to. Whoever looks for a
    /// disguised character does not know it, so it has none.
    fn marks_on(&self, side: Side, faction: InternId) -> impl Iterator<Item = (Owner, u32)> {
        let wanted = &self.ledger.wanted;
        let is_known = !wanted.is_empty() && !self.ledger.disguises.contains_key(&side.id);
        let marks = wanted
            .iter()
            .filter(move |((owner, by), _)| is_known && *by == faction && self.is_of(*owner, side));
        marks.map(|((owner, _), bounty)| (*owner, *bounty))
    }

    /// The bounty, when the faction looks for `of`. A character has one exactly when a mark makes
    /// the members of the faction attack it. Its own bounty counts before that of a group or a
    /// faction that it belongs to, and the highest one of these counts. `side` gives the side of a
    /// character. For one without a side only its own mark is known.
    pub fn wanted(
        &self,
        of: Owner,
        faction: InternId,
        side: impl Fn(SimId) -> Option<Side>,
    ) -> Option<u32> {
        let of = match of {
            Owner::Character(who) => Owner::Holder(who.entity()?),
            of => of,
        };
        let side = match of {
            Owner::Holder(who) => side(who),
            _ => None,
        };
        let Some(side) = side else {
            return self.ledger.wanted.get(&(of, faction)).copied();
        };
        let marks = self.marks_on(side, faction);
        let best = marks.max_by_key(|(owner, bounty)| (*owner == of, *bounty));
        best.map(|(_, bounty)| bounty)
    }

    /// The factions that a character is a member of.
    pub fn memberships(&self, who: SimId) -> Vec<Membership> {
        let members = self.ledger.members.get(&who.0);
        members.map_or_else(Vec::new, Clone::clone)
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
        for id in ids {
            let members = self.ledger.members.get(id).into_iter().flatten();
            labels.extend(members.map(|member| (member.faction, 0)));
            labels.extend(self.ledger.disguises.get(id).map(|faction| (*faction, 0)));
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

    /// Whether `side` is `owner` or belongs to it.
    fn is_of(&self, owner: Owner, side: Side) -> bool {
        match owner {
            Owner::Holder(who) => who.0 == side.id,
            Owner::Character(who) => who.entity() == Some(SimId(side.id)),
            Owner::Group(group) => side.party && self.ledger.group(side.id) == group,
            Owner::Faction(faction) => {
                self.ledger.rank(SimId(side.id), faction).is_some()
                    || self.row(faction) == Some(party_faction(side))
            }
            Owner::World => true,
        }
    }

    /// Whether `side` fights on the first or the second side of an agreement, as a helper too.
    pub fn is_on(&self, running: &Running, is_second: bool, side: Side) -> bool {
        self.is_of(running.agreement.sides[usize::from(is_second)], side)
            || running.helpers.get(&side.id) == Some(&is_second)
    }

    /// Whether `faction` rules the place.
    fn is_territory_of(&self, faction: InternId) -> bool {
        let is_here = |name: &String| {
            name.eq_ignore_ascii_case(self.area) || Some(InternId::of(name)) == self.system
        };
        (self.def(faction)).is_some_and(|def| def.record.territory.iter().any(is_here))
    }

    /// What an agreement makes of its sides.
    fn terms(&self, kind: AgreementKind) -> Terms {
        match kind {
            AgreementKind::Truce => Terms::Peace,
            AgreementKind::Bounty => Terms::Bounty,
            AgreementKind::Duel | AgreementKind::War
                if self.session.helpers == HelperRule::Refused =>
            {
                Terms::Closed
            }
            _ => Terms::Fight,
        }
    }

    /// What native code of the project says about the players here who are in different groups,
    /// where it is something else than the rule of the session.
    fn strangers(&self, all: &[Present]) -> Vec<((u32, u32), Regard)> {
        let Some(rule) = self.players else {
            return Vec::new();
        };
        let players = all.iter().map(|own| own.side).filter(|side| side.party);
        let players: Vec<(u32, u32)> = players
            .map(|side| (side.id, self.ledger.group(side.id)))
            .collect();
        let mut found = Vec::new();
        for (nth, (a, group)) in players.iter().enumerate() {
            for (b, other) in players[nth + 1..].iter().filter(|(_, of)| of != group) {
                let regard = rule.of(&Strangers {
                    who: [SimId(*a), SimId(*b)],
                    groups: [*group, *other],
                    area: self.area,
                });
                if regard != self.session.players {
                    found.push(((*a, *b), regard));
                }
            }
        }
        found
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
        let is_on = |owner: Owner, side: Side| self.is_of(owner, side);
        let mut fights = Vec::new();
        let mut agreements: Vec<&Running> = Vec::new();
        for own in self.ledger.agreements.values() {
            let agreement = &own.agreement;
            let is_here = |side: Owner| all.iter().any(|own| is_on(side, own.side));
            if agreement.sides.iter().any(|side| is_here(*side)) && fights.len() < 1 << 15 {
                fights.push(self.terms(agreement.kind));
                agreements.push(own);
            }
        }
        let looks_for =
            |side: Side, faction: InternId| self.marks_on(side, faction).next().is_some();
        let of = |side: Side| {
            let id = side.id;
            let disguise = self.ledger.disguises.get(&id).map(|faction| Membership {
                faction: *faction,
                rank: 0,
            });
            let members = match &disguise {
                Some(disguise) => std::slice::from_ref(disguise),
                None => self.ledger.members.get(&id).map_or(&[][..], Vec::as_slice),
            };
            let mut own = Allegiance {
                id,
                group: if side.party { self.ledger.group(id) } else { 0 },
                ..Allegiance::default()
            };
            for (running, nth) in agreements.iter().zip(0..) {
                for is_second in [false, true] {
                    if self.is_on(running, is_second, side) {
                        own.agreements.insert(nth, is_second);
                    }
                }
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
                let reputation = match disguise {
                    Some(_) => Reputation::default(),
                    None => self.reputation(counts, *faction),
                };
                let is_wanted = looks_for(side, *faction);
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
        // Those whom somebody looks for, in the territory of the faction that does.
        let mut outlaws: BTreeSet<u32> = BTreeSet::new();
        let claims = (self.ledger.wanted.keys()).map(|(_, faction)| *faction);
        let claims: BTreeSet<InternId> = claims.filter(|of| self.is_territory_of(*of)).collect();
        for present in all {
            let side = present.side;
            people.insert(side.id, of(side));
            if claims.iter().any(|faction| looks_for(side, *faction)) {
                outlaws.insert(side.id);
            }
        }
        // A craft is on the side of everybody in it.
        for present in all.iter().filter(|own| !own.crew.is_empty()) {
            if present.crew.iter().any(|who| outlaws.contains(who)) {
                outlaws.insert(present.side.id);
            }
            let crew = present.crew.iter().filter_map(|id| people.get(id).cloned());
            let crew: Vec<Allegiance> = crew.collect();
            let Some(own) = people.get_mut(&present.side.id) else {
                continue;
            };
            for one in crew {
                if present.side.party {
                    own.group = own.group.max(one.group);
                }
                own.agreements.join(&one.agreements);
                own.is.extend(one.is);
                own.foes.extend(one.foes);
                own.friends.extend(one.friends);
            }
        }
        let people = people.into_values().map(|mut own| {
            for labels in [&mut own.is, &mut own.foes, &mut own.friends] {
                labels.sort_unstable();
                labels.dedup();
            }
            own
        });
        let disguised = (self.ledger.disguises.iter())
            .filter(|(who, _)| is_here(**who))
            .filter_map(|(who, faction)| Some((*who, self.row(*faction)?)));
        let asked = self.ledger.asked.iter();
        let asked = asked.filter(|(_, own)| own.waits_for.iter().any(|who| is_here(*who)));
        let found = Allegiances {
            people: people.filter(|own| !own.is_plain()).collect(),
            fights,
            groups: self.session.players,
            rivals: Vec::new(),
            safe: (all.iter().filter(|own| own.is_safe))
                .map(|own| own.side.id)
                .collect(),
            outlaws: outlaws.into_iter().collect(),
            disguised: disguised.collect(),
            players: self.strangers(all),
            asked: asked
                .map(|(number, own)| Question {
                    number: *number,
                    kind: own.running.agreement.kind,
                    sides: own.running.agreement.sides,
                    waits_for: own.waits_for.iter().copied().collect(),
                })
                .collect(),
        };
        let is_plain = found.people.is_empty()
            && found.safe.is_empty()
            && found.outlaws.is_empty()
            && found.disguised.is_empty()
            && found.players.is_empty()
            && found.asked.is_empty();
        (!is_plain).then_some(found)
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

/// Set in the first byte when more follows the rivals. The byte has a [`Regard`], which never needs
/// this bit.
const HAS_MORE: u8 = 1 << 7;

pub fn encode_allegiances(own: &Allegiances, out: &mut Writer) {
    let has_more = !own.safe.is_empty()
        || !own.outlaws.is_empty()
        || !own.disguised.is_empty()
        || !own.players.is_empty()
        || !own.asked.is_empty();
    out.u8(own.groups as u8 | if has_more { HAS_MORE } else { 0 });
    out.u16(own.fights.len() as u16);
    for terms in &own.fights {
        out.u8(*terms as u8);
    }
    out.u32(own.people.len() as u32);
    for one in &own.people {
        out.u32(one.id);
        out.u32(one.group);
        out.u16(one.agreements.count() as u16);
        for (nth, is_second) in one.agreements.iter() {
            // There are fewer than 32,768 agreements in one area.
            out.u16(nth << 1 | u16::from(is_second));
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
    if !has_more {
        return;
    }
    let list = |ids: &[u32], out: &mut Writer| {
        out.u32(ids.len() as u32);
        for id in ids {
            out.u32(*id);
        }
    };
    list(&own.safe, out);
    list(&own.outlaws, out);
    out.u32(own.disguised.len() as u32);
    for (who, row) in &own.disguised {
        out.u32(*who);
        out.u8(*row);
    }
    out.u32(own.players.len() as u32);
    for ((a, b), regard) in &own.players {
        out.u32(*a);
        out.u32(*b);
        out.u8(*regard as u8);
    }
    out.u32(own.asked.len() as u32);
    for question in &own.asked {
        out.u64(question.number);
        out.u8(question.kind as u8);
        for side in question.sides {
            encode_owner(Some(side), out);
        }
        list(&question.waits_for, out);
    }
}

/// Numbers in rising order.
fn decode_rising(input: &mut Reader) -> Result<Vec<u32>, DecodeError> {
    let mut ids: Vec<u32> = Vec::new();
    for _ in 0..input.u32()? {
        ids.push(rising(input, ids.last().copied())?);
    }
    Ok(ids)
}

fn decode_regard(input: &mut Reader) -> Result<Regard, DecodeError> {
    let at = input.at();
    let regard = Regard::of_number(i32::from(input.u8()?));
    regard.ok_or_else(|| input.invalid("relation of groups", at))
}

/// What follows the rivals.
fn decode_more(input: &mut Reader, own: &mut Allegiances) -> Result<(), DecodeError> {
    own.safe = decode_rising(input)?;
    own.outlaws = decode_rising(input)?;
    for _ in 0..input.u32()? {
        let who = rising(input, own.disguised.last().map(|(who, _)| *who))?;
        own.disguised.push((who, input.u8()?));
    }
    for _ in 0..input.u32()? {
        let at = input.at();
        let pair = (input.u32()?, input.u32()?);
        if own.players.last().is_some_and(|(last, _)| *last >= pair) {
            return Err(input.invalid("order of pairs of players", at));
        }
        own.players.push((pair, decode_regard(input)?));
    }
    for _ in 0..input.u32()? {
        let number = input.u64()?;
        let at = input.at();
        let kind = AgreementKind::of_number(input.u8()?);
        let kind = kind.ok_or_else(|| input.invalid("kind of an agreement", at))?;
        let mut side = || -> Result<Owner, DecodeError> {
            let at = input.at();
            decode_owner(input)?.ok_or_else(|| input.invalid("side of an agreement", at))
        };
        let sides = [side()?, side()?];
        own.asked.push(Question {
            number,
            kind,
            sides,
            waits_for: decode_rising(input)?,
        });
    }
    Ok(())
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

pub fn decode_allegiances(input: &mut Reader) -> Result<Allegiances, DecodeError> {
    let at = input.at();
    let first = input.u8()?;
    let groups = Regard::of_number(i32::from(first & !HAS_MORE));
    let groups = groups.ok_or_else(|| input.invalid("relation of groups", at))?;
    let fights = (0..input.u16()?).map(|_| {
        let at = input.at();
        let terms = Terms::of_number(input.u8()?);
        terms.ok_or_else(|| input.invalid("terms of an agreement", at))
    });
    let fights = fights.collect::<Result<Vec<Terms>, DecodeError>>()?;
    let mut people: Vec<Allegiance> = Vec::new();
    for _ in 0..input.u32()? {
        let id = rising(input, people.last().map(|one| one.id))?;
        let group = input.u32()?;
        let mut agreements = OnSides::default();
        let mut last = None;
        for _ in 0..input.u16()? {
            let at = input.at();
            let both = input.u16()?;
            if last.is_some_and(|last| last >= both) {
                return Err(input.invalid("order of the agreements of a character", at));
            }
            if usize::from(both >> 1) >= fights.len() {
                return Err(input.invalid("agreement of a character", at));
            }
            agreements.insert(both >> 1, both & 1 != 0);
            last = Some(both);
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
    let mut own = Allegiances {
        people,
        fights,
        groups,
        rivals,
        ..Allegiances::default()
    };
    if first & HAS_MORE != 0 {
        decode_more(input, &mut own)?;
    }
    Ok(own)
}
