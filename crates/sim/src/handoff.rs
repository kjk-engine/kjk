//! What goes from one universe to another.
//!
//! A server can run several universes, for example one for each area on the ground. A ship
//! or a character that goes from one of them to another is written into a [`Handoff`] with a
//! number that no other handoff has. The old universe has it no longer from then on. The new
//! one takes each number in only once, so nothing is there twice when the same handoff comes
//! again after a crash (`Universe::hand_off`, `Universe::take_in`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sim_core::campaign::{Belonging, Owner, PurseId, credits};
use sim_core::{CellId, CraftPos, DetQuat, IdMarks, IdShare, SimId, UniverseId};
use sim_world::SharedSections;

use crate::campaign::CampaignState;
use crate::components::{self, ComponentSection};
use crate::fog::Explored;
use crate::input::Seat;
use crate::inventory::{Item, PARTY};
use crate::persona::{self, Persona};
use crate::script::mods::{ModCampaign, Purse, group_holder, group_of_holder, owner_by};
use crate::script::{AREA, CampaignScriptState, CellScriptState, State};
use crate::universe_stash::StashedCellEntry;
use crate::wire::{DecodeError, Reader, Versions, Writer};

const MAGIC: &[u8; 4] = b"KJKH";
const ARRIVAL_MAGIC: &[u8; 4] = b"KJKA";
const FORMAT: u32 = 1;

/// The number of a handoff. The universe `from` counts its handoffs to each other universe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HandoffId {
    /// The universe that something leaves ([`IdShare::nth`]).
    pub from: u16,
    /// The universe that it goes to.
    pub to: u16,
    pub nth: u64,
}

impl HandoffId {
    pub(crate) fn encode(self, out: &mut Writer) {
        out.u16(self.from);
        out.u16(self.to);
        out.u64(self.nth);
    }

    pub(crate) fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            from: input.u16()?,
            to: input.u16()?,
            nth: input.u64()?,
        })
    }
}

/// As it is in the name of a file.
impl std::fmt::Display for HandoffId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{}-{}", self.from, self.to, self.nth)
    }
}

impl std::str::FromStr for HandoffId {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        let wrong = || format!("\"{name}\" is not the number of a handoff");
        let mut parts = name.split('-');
        let mut next = || parts.next().ok_or_else(wrong);
        let (from, to, nth) = (next()?, next()?, next()?);
        let id = Self {
            from: from.parse().map_err(|_| wrong())?,
            to: to.parse().map_err(|_| wrong())?,
            nth: nth.parse().map_err(|_| wrong())?,
        };
        // Only one name stands for each handoff.
        (id.to_string() == name).then_some(id).ok_or_else(wrong)
    }
}

/// Why something cannot go to another universe, or cannot come from one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandoffRefused {
    /// The server has no universe with this number, or the handoff is for another one.
    OtherUniverse,
    /// The universe has no such ship or character.
    Gone(SimId),
    /// It is docked, or it sits in a seat, so it cannot go alone.
    Bound,
    /// A doorway leads into the inside of the ship, or another cell depends on it.
    Doorway,
    /// It charges its hyperdrive or flies fast within a star system.
    Travels,
    /// Somebody of them talks, trades or wrestles.
    Busy,
    /// A player of them plays a companion.
    PlaysCompanion,
    /// The clock of the universe has not come to the time of the handoff.
    Early,
    /// The cell that it arrives in does not run.
    NotActive(CellId),
    /// The seat has a character already, or the universe does not have the seat.
    Seat(Seat),
    /// No more cells can be active, or the place is out of the reach of the cell.
    NoRoom,
    /// The bytes or the levels are wrong.
    Damaged(String),
    /// The inside of the ship is an area of the game that this server does not have.
    NoArea(String),
    /// The inside of the ship is an area of the game, and the universe has this area already. A
    /// universe has each area only once.
    AreaTaken(String),
}

impl std::fmt::Display for HandoffRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OtherUniverse => write!(f, "the handoff is not for this universe"),
            Self::Gone(id) => write!(f, "{id:?} is not in this universe"),
            Self::Bound => write!(f, "it is docked, or it sits in a seat"),
            Self::Doorway => write!(f, "a doorway leads into the inside of the ship"),
            Self::Travels => write!(f, "it prepares a journey, or flies within a star system"),
            Self::Busy => write!(f, "somebody of them talks, trades or wrestles"),
            Self::PlaysCompanion => write!(f, "a player of them plays a companion"),
            Self::Early => write!(f, "this universe has not come to the time of the handoff"),
            Self::NotActive(cell) => write!(f, "the cell {cell:?} does not run"),
            Self::Seat(seat) => write!(f, "{seat:?} is not free"),
            Self::NoRoom => write!(f, "there is no room for it"),
            Self::Damaged(why) => write!(f, "{why}"),
            Self::NoArea(module) => write!(
                f,
                "this server does not have the area {module}, which is inside of the ship"
            ),
            Self::AreaTaken(module) => write!(
                f,
                "this universe has the area {module} already, which is inside of the ship"
            ),
        }
    }
}

impl std::error::Error for HandoffRefused {}

/// Where something arrives.
#[derive(Debug, Clone, PartialEq)]
pub struct Arrival {
    /// The cell that it comes into. A ship that is on its way brings its own cell, and this
    /// is the number that the cell gets (`Universe::arrival_of`).
    pub cell: CellId,
    /// The middle of the ship or the origin of the character.
    pub at: CraftPos,
    pub rot: DetQuat,
    /// The seat that each player gets, by the seat in the old universe.
    pub seats: BTreeMap<Seat, Seat>,
    /// The number of the cell for each inside, in the order of [`Handoff::insides`]. An area of
    /// the game has the number that the host of the universe has for it.
    pub insides: Vec<CellId>,
}

impl Arrival {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.bytes(ARRIVAL_MAGIC);
        out.u32(FORMAT);
        Versions::WRITTEN.encode(&mut out);
        self.encode(&mut out);
        out.0
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut input = Reader::new("Arrival", bytes);
        input.header(ARRIVAL_MAGIC, FORMAT)?;
        let versions = Versions::decode(&mut input)?;
        let mut input = input.with_versions(versions);
        let read = Self::decode(&mut input)?;
        input.finish()?;
        Ok(read)
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u32(self.cell.0);
        self.at.encode(out);
        self.rot.encode(out);
        out.u32(self.seats.len() as u32);
        for (old, new) in &self.seats {
            out.u8(old.0);
            out.u8(new.0);
        }
        out.u32(self.insides.len() as u32);
        for cell in &self.insides {
            out.u32(cell.0);
        }
    }

    pub(crate) fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            cell: CellId(input.u32()?),
            at: CraftPos::decode(input)?,
            rot: DetQuat::decode(input)?,
            seats: (0..input.u32()?)
                .map(|_| Ok((Seat(input.u8()?), Seat(input.u8()?))))
                .collect::<Result<_, DecodeError>>()?,
            insides: (0..input.u32()?)
                .map(|_| Ok(CellId(input.u32()?)))
                .collect::<Result<_, DecodeError>>()?,
        })
    }
}

/// A ship with everybody and everything aboard, or a character, on the way from one
/// universe to another.
#[derive(Debug, Clone)]
pub struct Handoff {
    pub id: HandoffId,
    /// When it left.
    pub tick: u64,
    pub time_ms: u64,
    /// The ship or the character.
    pub lead: SimId,
    /// The ship is in a jump, or between space and an area. It goes on with its journey in
    /// the other universe, and the ships of its squad go along.
    pub travels: bool,
    /// Where it was. It goes back there when the other universe does not take it.
    pub left: Arrival,
    /// All who go, by rising number.
    pub everybody: Vec<SimId>,
    /// The cell with the lead in it, and after it the inside of each ship.
    pub(crate) cells: Vec<StashedCellEntry>,
    pub(crate) kept: Belongings,
    /// How far the universe had given out its numbers. When it is loaded from an older save,
    /// it must not give out the numbers of those who left a second time.
    pub(crate) numbered: IdMarks,
}

impl Handoff {
    /// The insides of the ships, each with its module. Whoever takes the handoff in needs
    /// the level of each.
    pub fn insides(&self) -> impl Iterator<Item = &str> {
        self.cells.iter().skip(1).map(|cell| &*cell.module_name)
    }

    /// The players who go along.
    pub fn seats(&self) -> impl Iterator<Item = Seat> {
        self.left.seats.keys().copied()
    }

    /// The money that goes along, by its purses.
    pub fn money(&self) -> &BTreeMap<PurseId, i64> {
        &self.kept.scripts.mods.money
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.bytes(MAGIC);
        out.u32(FORMAT);
        Versions::WRITTEN.encode(&mut out);
        self.id.encode(&mut out);
        out.u64(self.tick);
        out.u64(self.time_ms);
        out.u32(self.lead.0);
        out.u8(u8::from(self.travels));
        self.left.encode(&mut out);
        out.u32(self.everybody.len() as u32);
        for id in &self.everybody {
            out.u32(id.0);
        }
        out.u32(self.cells.len() as u32);
        for cell in &self.cells {
            cell.encode_wire(&mut out);
        }
        self.kept.encode(&mut out);
        self.numbered.encode(&mut out);
        let digest = *blake3::hash(&out.0).as_bytes();
        out.bytes(&digest);
        out.0
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut input = Reader::new("Handoff", bytes);
        let broken = |input: &Reader<'_>| input.invalid("digest", 0);
        let (bytes, digest) = (bytes.split_last_chunk::<32>()).ok_or_else(|| broken(&input))?;
        if blake3::hash(bytes).as_bytes() != digest {
            return Err(broken(&input));
        }
        input.header(MAGIC, FORMAT)?;
        let versions = Versions::decode(&mut input)?;
        let mut input = input.with_versions(versions);
        let read = Self {
            id: HandoffId::decode(&mut input)?,
            tick: input.u64()?,
            time_ms: input.u64()?,
            lead: SimId(input.u32()?),
            travels: input.u8()? != 0,
            left: Arrival::decode(&mut input)?,
            everybody: (0..input.u32()?)
                .map(|_| Ok(SimId(input.u32()?)))
                .collect::<Result<_, DecodeError>>()?,
            cells: (0..input.u32()?)
                .map(|_| StashedCellEntry::decode_wire(&mut input))
                .collect::<Result<_, DecodeError>>()?,
            kept: Belongings::decode(&mut input)?,
            numbered: IdMarks::decode(&mut input)?,
        };
        if read.cells.is_empty() || read.left.insides.len() + 1 != read.cells.len() {
            return Err(input.invalid("number of cells", 0));
        }
        input.take(digest.len())?;
        input.finish()?;
        Ok(read)
    }
}

/// What the campaign of a universe keeps of those who go: their things, their money, their
/// experience and their looks.
///
/// What belongs to a group of players goes along with the last player of the group who leaves
/// the universe. As long as another player of the group is here, also one who is away, it stays.
/// The party is a group too. The experience is no thing that somebody else has less of, so it goes
/// along with everybody.
///
/// When the inside of a ship is an area of the game, the items on its floor go along, and so does
/// what the campaign knows of this area alone ([`Areas`]). What belongs to the world stays. This is
/// the journal, the variables that all scripts share, the party and the galaxy map.
#[derive(Debug, Clone, Default)]
pub(crate) struct Belongings {
    /// Nothing but what belongs to them is in here.
    scripts: CampaignScriptState,
    personas: Vec<Persona>,
    /// The rows of mods that stay for the whole game, those for all and those that only the
    /// host has.
    rows: [Vec<ComponentSection>; 2],
}

/// The areas of the game inside of the ships that go to another universe.
#[derive(Debug, Clone, Default)]
pub(crate) struct Areas {
    /// Their modules, in small letters.
    pub modules: BTreeSet<String>,
    /// The numbers of the items on their floors.
    pub floor: BTreeSet<u32>,
}

impl Belongings {
    /// Takes what the campaign knows of the `areas` alone: whether their first scripts have run,
    /// whether the party can leave them, and the items on their floors.
    pub fn take_areas(&mut self, campaign: &mut CampaignState, areas: &Areas) {
        let (from, to) = (&mut campaign.scripts, &mut self.scripts);
        for item in &areas.floor {
            if from.items.get(item).is_some_and(|own| own.holder == AREA.0) {
                take_item(from, to, *item);
            }
        }
        for module in &areas.modules {
            for (from, to) in [
                (&mut from.spawned, &mut to.spawned),
                (&mut from.unescapable, &mut to.unescapable),
            ] {
                to.extend(from.take(module));
            }
            to.stealth_xp.extend(from.stealth_xp.remove_entry(module));
            to.transit.extend(from.transit.remove_entry(module));
            to.left.extend(from.left.remove_entry(module));
        }
    }

    /// Takes what `campaign` keeps of `everybody`, among whom are the players `seats`. `players`
    /// has the own characters of all players of the universe by their seats. Without them, all
    /// that belongs to groups stays.
    pub fn take(
        campaign: &mut CampaignState,
        everybody: &BTreeSet<SimId>,
        seats: &BTreeSet<Seat>,
        players: &BTreeMap<u8, u32>,
    ) -> Self {
        let mut kept = Self::default();
        let (from, to) = (&mut campaign.scripts, &mut kept.scripts);
        take_from_groups(from, to, everybody, players);
        for SimId(id) in everybody {
            take_items(from, to, *id);
            macro_rules! by_id {
                ($($map:ident).+) => {
                    if let Some(own) = from.$($map).+.remove(id) {
                        to.$($map).+.insert(*id, own);
                    }
                };
            }
            by_id!(xp);
            by_id!(hoards);
            by_id!(careers);
            by_id!(unspent);
            by_id!(party.ai_styles);
            by_id!(mods.made);
        }
        let goes = |id: u32| everybody.contains(&SimId(id));
        let known = &mut from.mods.players;
        let known: BTreeMap<u8, Purse> =
            known.extract_if(.., |_, player| goes(player.own)).collect();
        let all = players.iter().filter(|(_, own)| goes(**own));
        let all = all.map(|(seat, own)| (*seat, Purse::of(*own)));
        to.mods.players.extend(all);
        to.mods.players.extend(known);
        if !to.mods.players.is_empty() {
            (to.mods.own, to.mods.apart) = (from.mods.own, from.mods.apart);
        }
        if from.mods.players.is_empty() {
            from.mods.own = from.mods.own.without_players();
        }
        let purses = &mut from.mods.money;
        let own = purses.extract_if(.., |purse, _| match purse.owner {
            Owner::Holder(who) => everybody.contains(&who),
            Owner::Character(who) => who.entity().is_some_and(|who| everybody.contains(&who)),
            _ => false,
        });
        to.mods.money.extend(own);
        if !from.mods.factions.is_blank() {
            let factions = Arc::make_mut(&mut from.mods.factions);
            factions.move_out(goes, Arc::make_mut(&mut to.mods.factions));
        }
        to.levelling = from.levelling.extract_if(.., |(id, _)| goes(*id)).collect();
        if campaign
            .personas
            .iter()
            .any(|own| seats.contains(&own.seat))
        {
            let all = Arc::make_mut(&mut campaign.personas);
            kept.personas = (all.extract_if(.., |own| seats.contains(&own.seat))).collect();
        }
        kept.rows = [
            &mut campaign.game_components_all,
            &mut campaign.game_components_authority,
        ]
        .map(|sections| take_rows(sections, everybody));
        kept
    }

    /// Puts it into `campaign`, where each player has the seat that `seats` says. `here` has the
    /// own characters of all players of the universe by their seats.
    pub fn put(
        &self,
        campaign: &mut CampaignState,
        seats: &BTreeMap<Seat, Seat>,
        here: &BTreeMap<u8, u32>,
    ) {
        let to = &mut campaign.scripts;
        self.put_players(&mut to.mods, seats, here);
        for (id, item) in &self.scripts.items {
            let of = |mods: &ModCampaign| mods.own.items;
            let holder = self.new_holder(&to.mods, of, item.holder);
            let item = item.clone();
            to.items.insert(*id, Item { holder, ..item });
        }
        for (template, facts) in &self.scripts.known {
            (to.known.entry(template.clone())).or_insert_with(|| facts.clone());
        }
        to.items.touch();
        for (holder, xp) in &self.scripts.xp {
            let of = |mods: &ModCampaign| mods.own.experience;
            let holder = self.new_holder(&to.mods, of, *holder);
            let own = to.xp.entry(holder).or_insert(*xp);
            *own = (*own).max(*xp);
        }
        for (holder, (components, chemicals)) in &self.scripts.hoards {
            if (*components, *chemicals) == (0, 0) {
                continue;
            }
            let of = |mods: &ModCampaign| mods.own.items;
            let [had_components, had_chemicals] =
                stock_mut(to, self.new_holder(&to.mods, of, *holder));
            *had_components = had_components.saturating_add(*components);
            *had_chemicals = had_chemicals.saturating_add(*chemicals);
        }
        to.spawned.extend(self.scripts.spawned.iter().cloned());
        (to.unescapable).extend(self.scripts.unescapable.iter().cloned());
        to.stealth_xp.extend(self.scripts.stealth_xp.clone());
        to.transit.extend(self.scripts.transit.clone());
        to.left.extend((*self.scripts.left).clone());
        (to.careers).extend((*self.scripts.careers).clone());
        to.unspent.extend(&self.scripts.unspent);
        (to.party.ai_styles).extend(&self.scripts.party.ai_styles);
        to.levelling.extend(self.scripts.levelling.iter().cloned());
        let money = self.scripts.mods.money.iter();
        let is_empty =
            |purse: &PurseId, amount: i64| amount == 0 && matches!(purse.owner, Owner::Group(_));
        for (purse, amount) in money.filter(|(purse, amount)| !is_empty(purse, **amount)) {
            self.put_money(to, *purse, *amount);
        }
        (to.mods.made).extend(self.scripts.mods.made.clone());
        if !self.personas.is_empty() {
            let all = Arc::make_mut(&mut campaign.personas);
            for own in &self.personas {
                let seat = seats.get(&own.seat).copied().unwrap_or(own.seat);
                all.retain(|other| other.seat != seat);
                all.push(Persona {
                    seat,
                    ..own.clone()
                });
            }
            all.sort_by_key(|own| own.seat);
        }
        let [all, authority] = &self.rows;
        put_rows(&mut campaign.game_components_all, all);
        put_rows(&mut campaign.game_components_authority, authority);
    }

    /// The players come into the campaign with their groups.
    fn put_players(
        &self,
        to: &mut ModCampaign,
        seats: &BTreeMap<Seat, Seat>,
        here: &BTreeMap<u8, u32>,
    ) {
        let mods = &self.scripts.mods;
        if to.players.is_empty() && !mods.players.is_empty() {
            to.own = mods.own;
        }
        // All players here were the party until now, and they keep what it has.
        let has_groups = mods.apart || !mods.factions.groups.is_empty();
        to.apart |= has_groups && to.factions.groups.is_empty();
        if !mods.factions.is_blank() {
            Arc::make_mut(&mut to.factions).move_in(&mods.factions);
        }
        if to.has_several_owners() {
            for (seat, own) in here {
                to.players.entry(*seat).or_insert(Purse::of(*own));
            }
            for (seat, player) in &mods.players {
                let seat = seats.get(&Seat(*seat)).map_or(*seat, |seat| seat.0);
                to.players.insert(seat, *player);
            }
        }
    }

    /// The player who brings what `holder` has. `of` says whom such things belong to.
    fn bringer(&self, of: impl Fn(&ModCampaign) -> Belonging, holder: u32) -> Option<u32> {
        group_of_holder(holder)?;
        let mods = &self.scripts.mods;
        let own = mods.players.values().map(|player| player.own);
        let mut own = own.filter(|own| mods.holder_for(of(mods), *own) == holder);
        own.next()
    }

    /// Who has in the campaign `to` what `holder` has here. What belongs to a group goes to those
    /// whom it belongs to there.
    fn new_holder(
        &self,
        to: &ModCampaign,
        of: impl Fn(&ModCampaign) -> Belonging,
        holder: u32,
    ) -> u32 {
        let player = self.bringer(&of, holder);
        player.map_or(holder, |player| to.holder_for(of(to), player))
    }

    fn put_money(&self, to: &mut CampaignScriptState, purse: PurseId, amount: i64) {
        let of = |mods: &ModCampaign| mods.own.credits;
        let Owner::Group(group) = purse.owner else {
            to.mods.add(purse, amount);
            return;
        };
        let was = group_holder(group);
        let holder = self.new_holder(&to.mods, of, was);
        let owner = owner_by(of(&to.mods), holder);
        let went = match (holder, purse.currency == credits()) {
            (PARTY, true) => {
                let had = to.gold;
                to.gold = had.saturating_add(i32::try_from(amount).unwrap_or(i32::MAX));
                i64::from(to.gold) - i64::from(had)
            }
            _ => to.mods.add(PurseId { owner, ..purse }, amount),
        };
        // What the purse has no room for waits for the player who brought it.
        if let Some(player) = self.bringer(of, was).filter(|_| went < amount) {
            let owner = Owner::Character(UniverseId::of(SimId(player)));
            to.mods.add(PurseId { owner, ..purse }, amount - went);
        }
    }

    /// Takes the things that are listed here out of `campaign`, whoever has them there. The campaign
    /// is from a save that is older than the handoff, and `others` are the own characters of the
    /// players who did not go.
    ///
    /// When the things of a group went along, the group has nothing in this campaign either. It
    /// can still have players here who were in another group later. Then it keeps what the
    /// handoff does not have. The group of the player who took the things along can be another one
    /// here. The rest is taken from that one, so that no credit is in two universes.
    pub fn take_things(&self, campaign: &mut CampaignState, others: &[u32]) {
        let from = &mut campaign.scripts;
        for item in self.scripts.items.keys() {
            from.items.remove(item);
        }
        // Who can have it here, and whether players who are here still use it.
        type Of = fn(&ModCampaign) -> Belonging;
        let holders = |mods: &ModCampaign, of: Of, holder: u32| {
            let player = self.bringer(of, holder);
            let now = player.map(|own| mods.holder_for(of(mods), own));
            let now = now.filter(|now| *now != holder && group_of_holder(*now).is_some());
            let is_used = |holder: u32| {
                let mut others = others.iter();
                others.any(|other| mods.holder_for(of(mods), *other) == holder)
            };
            let all = [Some(holder), now].into_iter().flatten();
            all.map(|holder| (holder, is_used(holder)))
                .collect::<Vec<(u32, bool)>>()
        };
        let of: Of = |mods| mods.own.credits;
        for (purse, amount) in &self.scripts.mods.money {
            let Owner::Group(group) = purse.owner else {
                continue;
            };
            let mut left = *amount;
            for (holder, is_used) in holders(&from.mods, of, group_holder(group)) {
                let owner = owner_by(of(&from.mods), holder);
                let most = if is_used { left } else { i64::MAX };
                left -= match (holder, purse.currency == credits()) {
                    (PARTY, true) => {
                        let part = i32::try_from(most).unwrap_or(i32::MAX).min(from.gold);
                        from.gold -= part;
                        i64::from(part)
                    }
                    _ => -from.mods.add(PurseId { owner, ..*purse }, -most),
                };
                left = left.max(0);
            }
        }
        let of: Of = |mods| mods.own.items;
        for (holder, (components, chemicals)) in &self.scripts.hoards {
            if group_of_holder(*holder).is_none() {
                continue;
            }
            let mut left = [*components, *chemicals];
            for (holder, is_used) in holders(&from.mods, of, *holder) {
                for (has, left) in stock_mut(from, holder).into_iter().zip(&mut left) {
                    let part = if is_used { (*left).min(*has) } else { *has };
                    *has -= part;
                    *left = (*left - part).max(0);
                }
                if !is_used {
                    for item in from.items.ids_held_by(holder) {
                        from.items.remove(&item);
                    }
                }
            }
        }
    }

    fn encode(&self, out: &mut Writer) {
        let mut scripts = Writer::default();
        let campaign = self.scripts.clone();
        State::join_campaign_cell(campaign, CellScriptState::default()).encode(&mut scripts);
        out.section(&scripts.0);
        persona::encode(&self.personas, out);
        for rows in &self.rows {
            components::encode_sections(rows, out);
        }
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let versions = input.versions();
        let mut scripts = Reader::new("Handoff scripts", input.section()?).with_versions(versions);
        Ok(Self {
            scripts: State::decode(&mut scripts)?.split_campaign_cell().0,
            personas: persona::decode(input)?,
            rows: [
                components::decode_sections(input)?,
                components::decode_sections(input)?,
            ],
        })
    }
}

/// The components and the chemicals that `holder` has.
fn stock_mut(of: &mut CampaignScriptState, holder: u32) -> [&mut i32; 2] {
    if holder == PARTY {
        return [&mut of.components, &mut of.chemicals];
    }
    let (components, chemicals) = of.hoards.entry(holder).or_default();
    [components, chemicals]
}

/// Takes the items of `holder`, with what is known of them.
fn take_items(from: &mut CampaignScriptState, to: &mut CampaignScriptState, holder: u32) {
    for item in from.items.ids_held_by(holder) {
        take_item(from, to, item);
    }
}

fn take_item(from: &mut CampaignScriptState, to: &mut CampaignScriptState, item: u32) {
    let Some(thing) = from.items.remove(&item) else {
        return;
    };
    let known = from.known.get(&thing.template);
    (to.known).extend(known.map(|facts| (thing.template.clone(), facts.clone())));
    to.items.insert(item, thing);
}

/// Adds what is `new` to the maps `all`, which are in the order of their modules.
pub(crate) fn add_explored(all: &mut Arc<Vec<Explored>>, new: &[Explored]) {
    for map in new {
        let all = Arc::make_mut(all);
        match all.binary_search_by(|own| own.module.cmp(&map.module)) {
            Ok(at) => all[at].add(map),
            Err(at) => all.insert(at, map.clone()),
        }
    }
}

/// Takes what belongs to the groups of the players among `everybody`, when no other one of
/// `players` is in the group ([`Belongings`]).
fn take_from_groups(
    from: &mut CampaignScriptState,
    to: &mut CampaignScriptState,
    everybody: &BTreeSet<SimId>,
    players: &BTreeMap<u8, u32>,
) {
    let (go, stay): (Vec<u32>, Vec<u32>) =
        (players.values()).partition(|own| everybody.contains(&SimId(**own)));
    let own = from.mods.own;
    for who in go {
        // Who has it, when it goes along.
        let goes = |mods: &ModCampaign, of: Belonging| {
            let holder = mods.holder_for(of, who);
            let mut others = stay.iter().map(|other| mods.holder_for(of, *other));
            (of == Belonging::Group && others.all(|other| other != holder)).then_some(holder)
        };
        if own.experience != Belonging::Character {
            let holder = from.mods.holder_for(own.experience, who);
            if let Some(xp) = from.xp.get(&holder) {
                to.xp.insert(holder, *xp);
            }
        }
        if let Some(holder) = goes(&from.mods, own.credits) {
            let owner = owner_by(own.credits, holder);
            let is_its = |purse: &PurseId, _: &mut i64| purse.owner == owner;
            to.mods.money.extend(from.mods.money.extract_if(.., is_its));
            let gold = match holder {
                PARTY => std::mem::take(&mut from.gold),
                _ => 0,
            };
            // An empty purse goes along too. It says that the group has none left here.
            let purse = to.mods.money.entry(PurseId::credits_of(owner));
            *purse.or_insert(0) += i64::from(gold);
        }
        if let Some(holder) = goes(&from.mods, own.items) {
            take_items(from, to, holder);
            // It goes along without any components too, as the purse does.
            let [components, chemicals] = stock_mut(from, holder).map(std::mem::take);
            let stock = to.hoards.entry(holder).or_default();
            *stock = (stock.0 + components, stock.1 + chemicals);
            if holder != PARTY {
                from.hoards.remove(&holder);
            }
        }
    }
}

/// Takes the rows of `everybody` out of `sections`.
fn take_rows(
    sections: &mut SharedSections<ComponentSection>,
    everybody: &BTreeSet<SimId>,
) -> Vec<ComponentSection> {
    let goes = |(id, _): &(SimId, Vec<u8>)| everybody.contains(id);
    if !sections.iter().any(|section| section.rows.iter().any(goes)) {
        return Vec::new();
    }
    let mut taken = Vec::new();
    let mut stay = Vec::new();
    for section in &*sections {
        let (go, rest): (Vec<_>, Vec<_>) = section.rows.iter().cloned().partition(goes);
        for (rows, list) in [(go, &mut taken), (rest, &mut stay)] {
            if !rows.is_empty() {
                list.push(ComponentSection {
                    rows,
                    ..section.clone()
                });
            }
        }
    }
    *sections = SharedSections::from_vec(stay);
    taken
}

fn put_rows(sections: &mut SharedSections<ComponentSection>, new: &[ComponentSection]) {
    if new.is_empty() {
        return;
    }
    let mut all: Vec<ComponentSection> = sections.iter().cloned().collect();
    let name = |section: &ComponentSection| (section.mod_id.clone(), section.component_id.clone());
    for own in new {
        match all.iter_mut().find(|section| name(section) == name(own)) {
            Some(section) => {
                section.rows.extend(own.rows.iter().cloned());
                section.rows.sort_by_key(|(id, _)| *id);
            }
            None => all.push(own.clone()),
        }
    }
    all.sort_by_key(name);
    *sections = SharedSections::from_vec(all);
}

/// Which handoffs from one universe to another are done.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Done {
    /// All below this one.
    below: u64,
    /// And these, which are above it.
    more: BTreeSet<u64>,
}

impl Done {
    fn has(&self, nth: u64) -> bool {
        nth < self.below || self.more.contains(&nth)
    }

    fn add(&mut self, nth: u64) {
        if !self.has(nth) {
            self.more.insert(nth);
        }
        while self.more.remove(&self.below) {
            self.below += 1;
        }
    }
}

/// What a universe remembers of its handoffs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HandoffMarks {
    /// Which universe of the server it is.
    pub(crate) share: IdShare,
    /// The number of its next handoff to each other universe.
    next: BTreeMap<u16, u64>,
    /// The handoffs that this universe took in or turned down, by where they came from and
    /// where they went. Those that it took back are its own.
    done: BTreeMap<(u16, u16), Done>,
}

impl HandoffMarks {
    /// Which universe of the server it is.
    pub const fn share(&self) -> IdShare {
        self.share
    }

    /// The number of a new handoff to the universe `to`.
    pub(crate) fn number(&mut self, to: u16) -> HandoffId {
        let next = self.next.entry(to).or_default();
        let nth = *next;
        *next += 1;
        HandoffId {
            from: self.share.nth,
            to,
            nth,
        }
    }

    /// Whether this universe wrote the handoff `id`, as far as it knows.
    pub fn wrote(&self, id: HandoffId) -> bool {
        id.from == self.share.nth && self.next.get(&id.to).is_some_and(|next| id.nth < *next)
    }

    /// From now on the handoff `id` counts as written.
    pub(crate) fn write(&mut self, id: HandoffId) {
        let next = self.next.entry(id.to).or_default();
        *next = (*next).max(id.nth + 1);
    }

    /// Whether this universe took the handoff in, turned it down or took it back.
    pub fn is_done(&self, id: HandoffId) -> bool {
        (self.done.get(&(id.from, id.to))).is_some_and(|done| done.has(id.nth))
    }

    pub(crate) fn finish(&mut self, id: HandoffId) {
        self.done.entry((id.from, id.to)).or_default().add(id.nth);
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u16(self.share.nth);
        out.u16(self.share.of);
        out.u32(self.next.len() as u32);
        for (to, next) in &self.next {
            out.u16(*to);
            out.u64(*next);
        }
        out.u32(self.done.len() as u32);
        for ((from, to), done) in &self.done {
            out.u16(*from);
            out.u16(*to);
            out.u64(done.below);
            out.u32(done.more.len() as u32);
            for nth in &done.more {
                out.u64(*nth);
            }
        }
    }

    pub(crate) fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        let share = IdShare {
            nth: input.u16()?,
            of: input.u16()?,
        };
        Ok(Self {
            share: (share.checked()).ok_or_else(|| input.invalid("share of the numbers", at))?,
            next: (0..input.u32()?)
                .map(|_| Ok((input.u16()?, input.u64()?)))
                .collect::<Result<_, DecodeError>>()?,
            done: (0..input.u32()?)
                .map(|_| {
                    let way = (input.u16()?, input.u16()?);
                    let below = input.u64()?;
                    let more = (0..input.u32()?).map(|_| input.u64());
                    let more = more.collect::<Result<_, DecodeError>>()?;
                    Ok((way, Done { below, more }))
                })
                .collect::<Result<_, DecodeError>>()?,
        })
    }
}
