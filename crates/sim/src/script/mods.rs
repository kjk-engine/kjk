//! What mods added to the running campaign, beside their own values and tables
//! (`crate::kv`): the time that was skipped, money beside the party's credits, trades that wait
//! for an answer, and the creatures that mods made.
//!
//! It belongs to the campaign, so every cell of a universe has it, and a save keeps it. None of
//! it exists in a game whose mods ask for nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sim_core::campaign::{
    Belonging, Good, Leg, MOST_ITEMS, MOST_LEGS, MOST_MONEY, MOST_NEW_ITEMS, MOST_PURSES,
    MOST_WAITING_TRADES, Owner, PurseId, Trade, credits,
};
use sim_core::id_space::SCRIPT_INVALID_ID;
use sim_core::screens::NO_ID;
use sim_core::{InternId, SimId, UniverseId};

use crate::inventory::{CREDITS, Catalog, PARTY};
use crate::wire::{DecodeError, Reader, Writer};
use script_ncs::vm::ObjectId;

use super::factions::FactionLedger;
use super::{Library, State, key};

/// The holder of the items that trades without an answer took.
pub const HELD: u32 = 0x7e00_0005;

/// The group 1 has its things under the number after this one, the group 2 under the next one,
/// and so on. The group 0 is the party and has them under `PARTY`.
const GROUP_HOLDERS: u32 = 0x7f00_0000;

/// The highest number that a group of players can have.
pub const LAST_GROUP: u32 = SCRIPT_INVALID_ID - 1 - GROUP_HOLDERS;

/// Who has the items, the credits and the experience of a group of players, when each group has
/// its own.
pub fn group_holder(group: u32) -> u32 {
    match group {
        1..=LAST_GROUP => GROUP_HOLDERS + group,
        _ => PARTY,
    }
}

/// The group that has its things under this number (`group_holder`).
pub(crate) fn group_of_holder(holder: u32) -> Option<u32> {
    match holder {
        PARTY => Some(0),
        _ => (holder.checked_sub(GROUP_HOLDERS)).filter(|group| (1..=LAST_GROUP).contains(group)),
    }
}

/// A trade that waits for an answer. What it takes is reserved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldTrade {
    /// The mod that asked for it.
    pub mod_id: String,
    pub trade: Trade,
    /// The simulation time at which it is refused without an answer.
    pub until_ms: u64,
    pub reserved: Reserved,
}

/// What a trade takes, until it is carried out or given back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reserved {
    /// The money, with the purses that it came from.
    pub money: Vec<(PurseId, u32)>,
    /// The items, which `HELD` has meanwhile.
    pub items: Vec<ReservedItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReservedItem {
    pub item: u32,
    /// Who had it before. An item that was made for the trade has none.
    pub from: Option<u32>,
    /// The part of the trade that it belongs to.
    pub leg: u8,
}

/// Why a trade or another change does not happen, as the mod reads it.
pub type Refusal = &'static str;

/// The words of [`Refusal`].
pub mod refusals {
    use super::Refusal;

    /// The character who acts does not exist, or is dead.
    pub const ACTOR: Refusal = "actor";
    /// A purse has too little money.
    pub const MONEY: Refusal = "money";
    /// Somebody has too few of an item.
    pub const ITEMS: Refusal = "items";
    /// An owner does not exist here, or cannot have items.
    pub const HOLDER: Refusal = "holder";
    /// The area does not know the item or the creature.
    pub const TEMPLATE: Refusal = "template";
    /// There is no room for more.
    pub const FULL: Refusal = "full";
    /// The trade has no parts or too many.
    pub const PARTS: Refusal = "parts";
    /// The project's approver did not answer in time.
    pub const TIME: Refusal = "time";
    /// The project's rules do not allow it.
    pub const RULES: Refusal = "rules";
    /// Players are in several places, and not all of them agreed.
    pub const PLAYERS: Refusal = "players";
    /// The mod declares nothing with this name.
    pub const NAME: Refusal = "name";
    /// There is no such vehicle, or it is one that cannot be changed so.
    pub const VEHICLE: Refusal = "vehicle";
    /// The vehicle has no such hardpoint or no part there, or the part does not fit.
    pub const PART: Refusal = "part";
    /// There is no such seat, or it is not free.
    pub const SEAT: Refusal = "seat";
    /// There is no room at that place.
    pub const ROOM: Refusal = "room";
    /// No dock port within reach takes the vehicle.
    pub const RANGE: Refusal = "range";
    /// Something in the situation of the vehicle or of the character forbids it.
    pub const NOT_NOW: Refusal = "not_now";
    /// A ship does not know the place, or it is there already.
    pub const PLACE: Refusal = "place";
    /// A ship is too close to a body or a station to travel.
    pub const TOO_CLOSE: Refusal = "too_close";
    /// A ship is too far away to land.
    pub const TOO_FAR: Refusal = "too_far";
    /// No way leads there.
    pub const NO_WAY: Refusal = "no_way";
    /// A ship has no jump drive that works.
    pub const NO_DRIVE: Refusal = "no_drive";
    /// The faction has no such rank.
    pub const RANK: Refusal = "rank";
    /// The character has too little fame or too much infamy for the rank.
    pub const REPUTATION: Refusal = "reputation";
    /// The character is a member of the faction already, or it is none.
    pub const MEMBER: Refusal = "member";
    /// The mod has an agreement with this number already, or it has none.
    pub const NUMBER: Refusal = "number";
    /// A move holds the character already, or the mod did not begin the move that it wants to end.
    pub const HELD: Refusal = "held";
    /// The two characters do not see each other.
    pub const SIGHT: Refusal = "sight";
    /// There is no animation with this name.
    pub const ANIMATION: Refusal = "animation";
    /// No player plays the character now.
    pub const PLAYER: Refusal = "player";
    /// The number is too high for a group of players.
    pub const GROUP: Refusal = "group";

    /// A sentence for the log of the scripts, for the refusals of what they ask about vehicles.
    pub fn explained(why: Refusal) -> &'static str {
        match why {
            ACTOR => "The character does not exist, or it is dead.",
            FULL => "There are too many of them already.",
            NAME => "There is no record with this name.",
            VEHICLE => "There is no such vehicle, or it cannot be changed so.",
            PART => "There is no such hardpoint, or nothing is in it, or the part does not fit.",
            SEAT => "There is no such seat, or it is not free.",
            ROOM => "There is no room at that place.",
            RANGE => "No docking port in reach takes the vehicle.",
            PLACE => "The ship does not know the place, or it is there already.",
            TOO_CLOSE => "The ship is too close to a planet or a station.",
            TOO_FAR => "The ship is too far away.",
            NO_WAY => "No way leads there.",
            NO_DRIVE => "The ship has no jump drive that works.",
            PLAYER => "No player plays the character now.",
            _ => "It is not possible now.",
        }
    }
}

/// See the module documentation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModCampaign {
    /// How far the campaign's clock is ahead of the time that was played, because somebody
    /// rested, waited or travelled.
    pub skipped_ms: u64,
    /// The players by their seats, when something belongs to each of them or to their groups
    /// (`[session.belongs_to]`). It is empty when everything belongs to the party or to
    /// everybody. A player who is away stays in it.
    pub players: BTreeMap<u8, Purse>,
    /// Whom the things of the players belong to.
    pub own: Shares,
    /// Every group of players has its own things, because a mod made groups. Before that all
    /// players are the party.
    pub apart: bool,
    /// Money beside the credits of the party (`State::gold`) and of the creatures
    /// (`State::purses`). The players' own credits are here too.
    pub money: BTreeMap<PurseId, i64>,
    /// The trades that wait, by the numbers that their answers name.
    pub trades: BTreeMap<u64, HeldTrade>,
    /// The number of the next trade that waits.
    pub next_trade: u64,
    /// The creatures and the vehicles that mods made, with their mods.
    pub made: BTreeMap<u32, String>,
    /// The players who want to skip time while others are in other areas, by their seats.
    pub waits: BTreeMap<u8, Wait>,
    /// What the campaign knows about factions beside the games' own table.
    pub factions: Arc<FactionLedger>,
    /// The screens of mods that players have open, by the seats of the players.
    pub screens: BTreeMap<u8, OpenScreen>,
}

/// A screen of a mod that a player has open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenScreen {
    /// Its name with the mod in front, such as `my-mod:market_terminal`.
    pub screen: String,
    /// What it is about, such as the terminal that the player used.
    pub about: Option<SimId>,
}

/// A player whose things are not the party's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Purse {
    /// The player's own character. The credits, the items and the experience are its, or those of
    /// its group. In what the computers of the players get, this is who has them.
    pub own: u32,
    /// The character that the player plays now.
    pub acts: u32,
}

impl Purse {
    /// Whether the player plays `body` or has it as their own character.
    pub fn has(&self, body: u32) -> bool {
        self.own == body || self.acts == body
    }

    /// A player who plays the own character.
    pub(crate) fn of(own: u32) -> Self {
        Self { own, acts: own }
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u32(self.own);
        out.u32(self.acts);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Self {
            own: input.u32()?,
            acts: input.u32()?,
        })
    }
}

/// Whom the credits, the items and the experience of the players belong to, by the rules of the
/// project. Without rules they are the party's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Shares {
    pub credits: Belonging,
    pub items: Belonging,
    pub experience: Belonging,
}

/// The bits beside the number of players that say whom something belongs to. A state from before
/// them has players only when the credits are their own.
const GROUPS_APART: u32 = 1 << 25;
const WORLD_EXPERIENCE: u32 = 1 << 26;
const WORLD_ITEMS: u32 = 1 << 27;
const WORLD_CREDITS: u32 = 1 << 28;
const SHARED_CREDITS: u32 = 1 << 29;
const OWN_ITEMS: u32 = 1 << 30;
const OWN_EXPERIENCE: u32 = 1 << 31;
const NO_PLAYERS: u32 = GROUPS_APART
    | WORLD_EXPERIENCE
    | WORLD_ITEMS
    | WORLD_CREDITS
    | SHARED_CREDITS
    | OWN_ITEMS
    | OWN_EXPERIENCE;

impl Shares {
    pub fn of(rules: &sim_core::campaign::SessionRules) -> Self {
        Self {
            credits: rules.credits,
            items: rules.items,
            experience: rules.experience,
        }
    }

    fn has(self, of: Belonging) -> bool {
        [self.credits, self.items, self.experience].contains(&of)
    }

    /// Whether the campaign has to know the players for these rules. `apart` says whether each
    /// group has its own things.
    pub fn needs_players(self, apart: bool) -> bool {
        self.has(Belonging::Character) || apart && self.has(Belonging::Group)
    }

    /// These rules in a campaign that knows no players.
    pub(crate) fn without_players(self) -> Self {
        let without = |of| match of {
            Belonging::Character => Belonging::Group,
            of => of,
        };
        Self {
            credits: without(self.credits),
            items: without(self.items),
            experience: without(self.experience),
        }
    }

    /// The bits for a number of players.
    fn bits(self, players: usize) -> u32 {
        let bit = |is_on: bool, bit| if is_on { bit } else { 0 };
        let shares = players > 0 && self.credits != Belonging::Character;
        bit(shares, SHARED_CREDITS)
            | bit(self.items == Belonging::Character, OWN_ITEMS)
            | bit(self.experience == Belonging::Character, OWN_EXPERIENCE)
            | bit(self.credits == Belonging::World, WORLD_CREDITS)
            | bit(self.items == Belonging::World, WORLD_ITEMS)
            | bit(self.experience == Belonging::World, WORLD_EXPERIENCE)
    }

    /// Takes the bits off the number of players.
    fn from_bits(count: u32) -> (Self, u32) {
        let players = count & !NO_PLAYERS;
        let of = |is_own: bool, world: u32| match count & world != 0 {
            true => Belonging::World,
            false if is_own => Belonging::Character,
            false => Belonging::Group,
        };
        let has_own_credits = players > 0 && count & SHARED_CREDITS == 0;
        let own = Self {
            credits: of(has_own_credits, WORLD_CREDITS),
            items: of(count & OWN_ITEMS != 0, WORLD_ITEMS),
            experience: of(count & OWN_EXPERIENCE != 0, WORLD_EXPERIENCE),
        };
        (own, players)
    }
}

/// How long a player wants to rest or wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wait {
    pub seconds: u32,
    /// The simulation time at which the player no longer waits for the others.
    pub until_ms: u64,
}

impl ModCampaign {
    pub fn is_blank(&self) -> bool {
        *self == Self::default()
    }

    /// The money in one of the purses that are kept here.
    pub fn money(&self, purse: PurseId) -> i64 {
        self.money.get(&purse).copied().unwrap_or(0)
    }

    /// Changes the money in one of the purses that are kept here. It never goes below 0. Gives
    /// back by how much it changed.
    pub fn add(&mut self, purse: PurseId, amount: i64) -> i64 {
        let was = self.money(purse);
        let now = was.saturating_add(amount).clamp(0, MOST_MONEY);
        // The purse of a character stays when it is empty. The others can be of owners that a mod
        // makes up, such as a group without players.
        if now == 0 && !matches!(purse.owner, Owner::Holder(_)) {
            self.money.remove(&purse);
        } else {
            self.money.insert(purse, now);
        }
        now - was
    }

    /// Whether one more trade of the mod `mod_id` can wait for its answer.
    pub(crate) fn has_room_for_trade(&self, mod_id: &str) -> bool {
        let own = self.trades.values().filter(|held| held.mod_id == mod_id);
        own.count() < MOST_WAITING_TRADES
    }

    /// Who has what belongs to `belongs`, for the player with the own character `own`.
    pub(crate) fn holder_for(&self, belongs: Belonging, own: u32) -> u32 {
        match belongs {
            _ if !self.is_split(belongs) => PARTY,
            Belonging::Character => own,
            _ => group_holder(self.factions.group(own)),
        }
    }

    /// Whether what belongs to `belongs` can have several owners now.
    fn is_split(&self, belongs: Belonging) -> bool {
        match belongs {
            Belonging::World => false,
            Belonging::Group => self.apart,
            Belonging::Character => true,
        }
    }

    /// Whether not all players have the same credits, items or experience now.
    pub(crate) fn has_several_owners(&self) -> bool {
        self.own.needs_players(self.apart)
    }

    /// The money that waits for characters who were somewhere else, with its purses.
    pub fn waiting(&self) -> impl Iterator<Item = (PurseId, SimId, i64)> {
        let first = PurseId {
            owner: Owner::Character(UniverseId::NONE),
            currency: InternId(0),
        };
        let purses = self.money.range(first..);
        purses.filter_map(|(purse, amount)| match purse.owner {
            Owner::Character(who) => Some((*purse, who.entity()?, *amount)),
            _ => None,
        })
    }

    /// Whether money waits for a character who was somewhere else, or a trade for its answer.
    pub(crate) fn waits_for_somebody(&self) -> bool {
        !self.trades.is_empty() || self.waiting().next().is_some()
    }

    pub fn encode(&self, out: &mut Writer) {
        out.u8(u8::from(!self.is_blank()));
        if self.is_blank() {
            return;
        }
        out.u64(self.skipped_ms);
        let apart = if self.apart { GROUPS_APART } else { 0 };
        out.u32(self.players.len() as u32 | self.own.bits(self.players.len()) | apart);
        for (seat, player) in &self.players {
            out.u8(*seat);
            player.encode(out);
        }
        out.u32(self.money.len() as u32);
        for (purse, money) in &self.money {
            encode_purse(*purse, out);
            out.u64(*money as u64);
        }
        out.u32(self.trades.len() as u32);
        for (number, held) in &self.trades {
            out.u64(*number);
            held.encode(out);
        }
        out.u64(self.next_trade);
        out.u32(self.made.len() as u32);
        for (creature, mod_id) in &self.made {
            out.u32(*creature);
            out.string(mod_id);
        }
        out.u32(self.waits.len() as u32);
        for (seat, wait) in &self.waits {
            out.u8(*seat);
            out.u32(wait.seconds);
            out.u64(wait.until_ms);
        }
        self.factions.encode(out);
        out.u8(self.screens.len() as u8);
        for (seat, open) in &self.screens {
            out.u8(*seat);
            out.string(&open.screen);
            out.u32(open.about.map_or(NO_ID, |about| about.0));
        }
    }

    pub fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        if input.u8()? == 0 {
            return Ok(Self::default());
        }
        let skipped_ms = input.u64()?;
        let mut players = BTreeMap::new();
        let count = input.u32()?;
        let apart = count & GROUPS_APART != 0;
        let (own_things, count) = Shares::from_bits(count);
        for _ in 0..count {
            players.insert(input.u8()?, Purse::decode(input)?);
        }
        let mut money = BTreeMap::new();
        for _ in 0..input.u32()? {
            let at = input.at();
            let purse = decode_purse(input)?;
            let amount = input.u64()? as i64;
            if !(0..=MOST_MONEY).contains(&amount) {
                return Err(input.invalid("money in a purse", at));
            }
            money.insert(purse, amount);
        }
        let trades = (0..input.u32()?)
            .map(|_| Ok((input.u64()?, HeldTrade::decode(input)?)))
            .collect::<Result<_, DecodeError>>()?;
        let is_new = input.since(crate::since::snapshot::M5_SPACE_VEHICLES_SHIPS);
        Ok(Self {
            skipped_ms,
            players,
            own: own_things,
            apart,
            money,
            trades,
            next_trade: input.u64()?,
            made: (0..input.u32()?)
                .map(|_| Ok((input.u32()?, input.string()?)))
                .collect::<Result<_, DecodeError>>()?,
            waits: (0..input.u32()?)
                .map(|_| {
                    let (seat, seconds, until_ms) = (input.u8()?, input.u32()?, input.u64()?);
                    Ok((seat, Wait { seconds, until_ms }))
                })
                .collect::<Result<_, DecodeError>>()?,
            factions: match is_new {
                true => Arc::new(FactionLedger::decode(input)?),
                false => Arc::default(),
            },
            screens: match is_new {
                true => (0..input.u8()?)
                    .map(|_| {
                        let (seat, screen) = (input.u8()?, input.string()?);
                        let about = Some(SimId(input.u32()?)).filter(|about| about.0 != NO_ID);
                        Ok((seat, OpenScreen { screen, about }))
                    })
                    .collect::<Result<_, DecodeError>>()?,
                false => BTreeMap::new(),
            },
        })
    }
}

impl HeldTrade {
    fn encode(&self, out: &mut Writer) {
        out.string(&self.mod_id);
        out.u32(self.trade.number);
        out.u32(self.trade.actor.0);
        out.u8(self.trade.legs.len() as u8);
        for leg in &self.trade.legs {
            encode_owner(leg.from, out);
            encode_owner(leg.to, out);
            match &leg.good {
                Good::Money { currency, amount } => {
                    out.u8(0);
                    currency.encode(out);
                    out.u32(*amount);
                }
                Good::Items { template, count } => {
                    out.u8(1);
                    out.string(template);
                    out.u16(*count);
                }
            }
        }
        out.u64(self.until_ms);
        self.reserved.encode(out);
    }

    fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let mod_id = input.string()?;
        let (number, actor) = (input.u32()?, SimId(input.u32()?));
        let at = input.at();
        let count = usize::from(input.u8()?);
        if count > MOST_LEGS {
            return Err(input.invalid("parts of a trade", at));
        }
        let mut legs = Vec::with_capacity(count);
        for _ in 0..count {
            let (from, to) = (decode_owner(input)?, decode_owner(input)?);
            let at = input.at();
            let good = match input.u8()? {
                0 => Good::Money {
                    currency: InternId::decode(input)?,
                    amount: input.u32()?,
                },
                1 => Good::Items {
                    template: input.string()?,
                    count: input.u16()?,
                },
                _ => return Err(input.invalid("good of a trade", at)),
            };
            legs.push(Leg { from, to, good });
        }
        Ok(Self {
            mod_id,
            trade: Trade {
                number,
                actor,
                legs,
            },
            until_ms: input.u64()?,
            reserved: Reserved::decode(input)?,
        })
    }
}

impl Reserved {
    fn encode(&self, out: &mut Writer) {
        out.u32(self.money.len() as u32);
        for (purse, amount) in &self.money {
            encode_purse(*purse, out);
            out.u32(*amount);
        }
        out.u32(self.items.len() as u32);
        for held in &self.items {
            out.u32(held.item);
            out.u32(held.from.unwrap_or(0));
            out.u8(held.leg);
        }
    }

    fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Self {
            money: (0..input.u32()?)
                .map(|_| Ok((decode_purse(input)?, input.u32()?)))
                .collect::<Result<_, DecodeError>>()?,
            items: (0..input.u32()?)
                .map(|_| {
                    Ok(ReservedItem {
                        item: input.u32()?,
                        from: Some(input.u32()?).filter(|holder| *holder > 0),
                        leg: input.u8()?,
                    })
                })
                .collect::<Result<_, DecodeError>>()?,
        })
    }
}

pub(super) fn encode_owner(owner: Option<Owner>, out: &mut Writer) {
    let (kind, number) = match owner {
        None => (0, 0),
        Some(Owner::World) => (1, 0),
        Some(Owner::Group(group)) => (2, u64::from(group)),
        Some(Owner::Faction(faction)) => (3, faction.0),
        Some(Owner::Holder(who)) => (4, u64::from(who.0)),
        Some(Owner::Character(who)) => (5, who.0),
    };
    out.u8(kind);
    out.u64(number);
}

pub(super) fn decode_owner(input: &mut Reader) -> Result<Option<Owner>, DecodeError> {
    let at = input.at();
    let (kind, number) = (input.u8()?, input.u64()?);
    let small = u32::try_from(number).unwrap_or(u32::MAX);
    Ok(match kind {
        0 => None,
        1 => Some(Owner::World),
        2 => Some(Owner::Group(small)),
        3 => Some(Owner::Faction(InternId(number))),
        4 => Some(Owner::Holder(SimId(small))),
        5 => Some(Owner::Character(UniverseId(number))),
        _ => return Err(input.invalid("owner", at)),
    })
}

fn encode_purse(purse: PurseId, out: &mut Writer) {
    encode_owner(Some(purse.owner), out);
    purse.currency.encode(out);
}

fn decode_purse(input: &mut Reader) -> Result<PurseId, DecodeError> {
    let at = input.at();
    let owner = decode_owner(input)?.ok_or_else(|| input.invalid("owner of a purse", at))?;
    Ok(PurseId {
        owner,
        currency: InternId::decode(input)?,
    })
}

/// How this holder of credits or items is called as an owner, when they belong to `of`.
pub(crate) fn owner_by(of: Belonging, holder: u32) -> Owner {
    match group_of_holder(holder) {
        Some(0) if of == Belonging::World => Owner::World,
        Some(group) => Owner::Group(group),
        None => Owner::Holder(SimId(holder)),
    }
}

impl State {
    /// Whose credits a character of the players spends: the party's (`PARTY`), those of its
    /// group (`group_holder`) or those of the player who plays it (the player's own character),
    /// as the project says. `PARTY` has the credits of everybody too, when they belong to the
    /// world. A companion whom nobody plays spends the credits that the first player spends.
    pub fn payer(&self, body: u32) -> u32 {
        self.owner_of(self.mods.own.credits, body)
    }

    /// Who carries the items of a character of the players, as `payer` tells it for credits.
    pub fn pack_of(&self, body: u32) -> u32 {
        self.owner_of(self.mods.own.items, body)
    }

    /// Whose experience a character of the players has, as `payer` tells it for credits.
    pub fn learner(&self, body: u32) -> u32 {
        self.owner_of(self.mods.own.experience, body)
    }

    fn owner_of(&self, belongs: Belonging, body: u32) -> u32 {
        if !self.is_split(belongs) {
            return PARTY;
        }
        let players = || self.mods.players.values();
        let player = players().find(|player| player.has(body));
        let player = player.or(players().next());
        player.map_or(PARTY, |player| self.holder_for(belongs, player.own))
    }

    /// `ModCampaign::holder_for`.
    fn holder_for(&self, belongs: Belonging, own: u32) -> u32 {
        self.mods.holder_for(belongs, own)
    }

    /// `ModCampaign::is_split`.
    fn is_split(&self, belongs: Belonging) -> bool {
        self.mods.is_split(belongs)
    }

    /// Whether not all players have the same experience (`learner`).
    pub(super) fn has_several_learners(&self) -> bool {
        self.is_split(self.mods.own.experience)
    }

    /// Whether `holder` is one of those whom `owner_of` can name.
    fn is_owner(&self, belongs: Belonging, holder: u32) -> bool {
        let mut players = self.mods.players.values();
        holder == PARTY
            || match belongs {
                Belonging::World => false,
                Belonging::Group => self.mods.apart && group_of_holder(holder).is_some(),
                Belonging::Character => players.any(|player| player.own == holder),
            }
    }

    /// Whether `holder` carries items of the party, of a group or of a player (`pack_of`).
    pub fn is_pack(&self, holder: u32) -> bool {
        self.is_owner(self.mods.own.items, holder)
    }

    /// Whether `holder` has the experience of the party, of a group or of a player (`learner`).
    pub(crate) fn is_learner(&self, holder: u32) -> bool {
        self.is_owner(self.mods.own.experience, holder)
    }

    /// Everybody whom `pack_of` can name for the players. The party is always one of them.
    pub(crate) fn packs(&self) -> Vec<u32> {
        let mut packs = vec![PARTY];
        if self.is_split(self.mods.own.items) {
            for player in self.mods.players.values() {
                let pack = self.holder_for(self.mods.own.items, player.own);
                if !packs.contains(&pack) {
                    packs.push(pack);
                }
            }
        }
        packs
    }

    /// Whether `holder` carries the items of the party or of a group, and is no character.
    pub(crate) fn is_shared_pack(&self, holder: u32) -> bool {
        self.mods.own.items != Belonging::Character && self.is_pack(holder) || holder == PARTY
    }

    /// Who gets what the character `who` carried when it leaves the party for good. What the
    /// party gets goes on to the first player when all players have their own items.
    pub(super) fn leaves_items_to(&self, who: u32) -> u32 {
        match self.mods.own.items {
            Belonging::Character => PARTY,
            _ => self.pack_of(who),
        }
    }

    /// The own character of the first player who uses this pack of a group and is among those
    /// for whom `is_here` holds.
    pub(super) fn user_of_pack(&self, pack: u32, is_here: impl Fn(u32) -> bool) -> Option<u32> {
        let items = self.mods.own.items;
        if items != Belonging::Group || !self.mods.apart {
            return None;
        }
        let own = self.mods.players.values().map(|player| player.own);
        own.filter(|own| self.holder_for(items, *own) == pack)
            .find(|own| is_here(*own))
    }

    /// Those of `packs` that more than one character can use: the party and the groups.
    pub(crate) fn shared_packs(&self) -> Vec<u32> {
        match self.mods.own.items {
            Belonging::Character => vec![PARTY],
            _ => self.packs(),
        }
    }

    /// Whose things the characters of each player use, for the screens. It is empty when the
    /// party has all of them. With things of the groups, `Purse::own` is the group's holder, and
    /// a player who plays another character than their own has a line for each of the two.
    fn owners_for_screens(&self, belongs: Belonging) -> Vec<Purse> {
        let mut owners = Vec::new();
        if !self.is_split(belongs) {
            return owners;
        }
        for player in self.mods.players.values() {
            let own = self.holder_for(belongs, player.own);
            let acts = player.acts;
            owners.push(Purse { own, acts });
            if own != player.own && acts != player.own {
                let acts = player.own;
                owners.push(Purse { own, acts });
            }
        }
        owners
    }

    /// Who carries the items of each player, for the screens (`owners_for_screens`).
    pub(crate) fn player_packs(&self) -> Vec<Purse> {
        self.owners_for_screens(self.mods.own.items)
    }

    /// The experience of each player, for the screens (`owners_for_screens`).
    pub(crate) fn player_learners(&self) -> Vec<(Purse, i32)> {
        let learners = self.owners_for_screens(self.mods.own.experience);
        let learners = learners.into_iter();
        learners.map(|own| (own, self.xp(own.own))).collect()
    }

    /// The credits of each player, by seat. It is empty when the party has one purse.
    pub fn player_purses(&self) -> Vec<(u8, i32)> {
        let belongs = self.mods.own.credits;
        let players = self.mods.players.iter();
        let players = players.filter(|_| self.is_split(belongs));
        players
            .map(|(seat, player)| {
                let payer = self.holder_for(belongs, player.own);
                (*seat, self.gold_of(payer))
            })
            .collect()
    }

    /// The owner of the money that `payer` names.
    pub(crate) fn purse_owner(&self, payer: u32) -> Owner {
        owner_by(self.mods.own.credits, payer)
    }

    /// The owner of the items that `pack_of` names.
    pub(crate) fn pack_owner(&self, pack: u32) -> Owner {
        owner_by(self.mods.own.items, pack)
    }

    /// The holder of the items of an owner. A faction has none, and neither has a group while
    /// all players share their items.
    pub(crate) fn holder_of(&self, owner: Owner) -> Option<u32> {
        let belongs = self.mods.own.items;
        match owner {
            Owner::Group(0) => Some(PARTY),
            Owner::Group(group @ 1..=LAST_GROUP) => {
                (belongs == Belonging::Group && self.mods.apart).then(|| group_holder(group))
            }
            Owner::World => (belongs == Belonging::World).then_some(PARTY),
            Owner::Holder(who) => Some(who.0),
            _ => None,
        }
    }

    /// Follows the session's rules about whom credits, items and experience belong to. `here`
    /// has the players of this world, each with their own character and the character that they
    /// play, and `elsewhere` the seats of the players in other cells. The credits, the items and
    /// the group stay with a player whose character is another one now, and the experience of a
    /// character stays with the character.
    ///
    /// When a rule was changed, everything goes to those whom it belongs to now (`rearrange`).
    /// `start` says how much experience a new character has. An area that cannot tell leaves that
    /// to the next one.
    pub(crate) fn follow_rule(
        &mut self,
        rule: Shares,
        here: &BTreeMap<u8, Purse>,
        elsewhere: &BTreeSet<u8>,
        start: impl Fn(&Self, u32) -> Option<i32>,
    ) {
        // Every cell works on a copy of the campaign. Only one of them may move a purse, or it
        // would be moved twice. That is the cell of the player, or that of the first player.
        let first = here
            .first_key_value()
            .map(|(seat, player)| (*seat, *player));
        let first = first.filter(|(first, _)| elsewhere.iter().all(|other| other > first));
        let apart = self.mods.apart || !self.mods.factions.groups.is_empty();
        let is_changed = (self.mods.own, self.mods.apart) != (rule, apart);
        if is_changed && first.is_none() {
            return;
        }
        let needs_players = rule.needs_players(apart);
        if is_changed || needs_players {
            self.note_players(here);
        }
        if is_changed {
            self.rearrange(rule, apart);
        }
        if !needs_players {
            if first.is_some() {
                self.mods.players.clear();
            }
            return;
        }
        // What a story begins with belongs to the party.
        if let Some((_, player)) = first {
            let own = player.own;
            if rule.credits == Belonging::Character && self.gold > 0 {
                let gold = std::mem::take(&mut self.gold);
                self.add_gold(own, gold);
            }
            if rule.items == Belonging::Character {
                self.move_pack(PARTY, own);
            }
            let xp = self.xp(PARTY);
            if rule.experience == Belonging::Character && xp > 0 {
                self.xp.remove(&PARTY);
                self.give_xp(own, xp);
            }
        }
        if self.is_split(rule.experience) {
            for (seat, player) in here {
                let learner = self.holder_for(rule.experience, player.own);
                // Only one cell may begin the experience of a group, or it would add up.
                let mut others = elsewhere.range(..seat).map(|seat| {
                    let other = self.mods.players.get(seat);
                    other.map_or(PARTY, |other| self.holder_for(rule.experience, other.own))
                });
                if !self.xp.contains_key(&learner)
                    && others.all(|other| other != learner)
                    && let Some(xp) = start(self, player.own)
                {
                    self.xp.insert(learner, xp);
                }
            }
        }
    }

    /// Takes down the players `here`. One whose own character is another one now keeps what
    /// belongs to the player, and stays in the group.
    fn note_players(&mut self, here: &BTreeMap<u8, Purse>) {
        for (&seat, &player) in here {
            let was = self.mods.players.insert(seat, player);
            let Some(was) = was.filter(|was| was.own != player.own) else {
                continue;
            };
            let Shares { credits, items, .. } = self.mods.own;
            if credits == Belonging::Character {
                self.move_money((credits, was.own), (credits, player.own));
            }
            if items == Belonging::Character {
                self.move_pack(was.own, player.own);
            }
            let group = self.mods.factions.group(was.own);
            if group != self.mods.factions.group(player.own) {
                self.set_group(player.own, group);
            }
            let mut companions = self.party.available.values();
            if group != 0 && companions.any(|npc| npc.object == Some(was.own)) {
                self.set_group(was.own, 0);
            }
        }
    }

    /// Changes the group of a character in the ledger. The answer is the group before.
    fn set_group(&mut self, who: u32, group: u32) -> u32 {
        let groups = &mut Arc::make_mut(&mut self.mods.factions).groups;
        let was = match group {
            0 => groups.remove(&who),
            _ => groups.insert(who, group),
        };
        was.unwrap_or(0)
    }

    /// Everybody who has something now that belongs to `belongs`, each with the player who gets
    /// it when it belongs to characters later. This is the player with the lowest seat.
    fn owners(&self, belongs: Belonging) -> Vec<(u32, u32)> {
        let mut owners: Vec<(u32, u32)> = Vec::new();
        for player in self.mods.players.values() {
            let holder = self.holder_for(belongs, player.own);
            if owners.iter().all(|(other, _)| *other != holder) {
                owners.push((holder, player.own));
            }
        }
        owners
    }

    /// Moves everything to those whom it belongs to by `rule`. `apart` says whether each group
    /// has its own things from now on. The campaign has to know the players.
    ///
    /// - What belonged to everybody or to the party goes to the first player or to the group of
    ///   the first player.
    /// - What belonged to a group goes to its first player.
    /// - What belonged to a character goes to the group of the character.
    /// - All of it goes to everybody when it belongs to the world.
    /// - Experience is never added up. An owner has at least as much as each of those had from whom
    ///   it comes, and every group begins with the experience of the party.
    fn rearrange(&mut self, rule: Shares, apart: bool) {
        let was = self.mods.own;
        let purses = self.owners(was.credits);
        let packs = self.owners(was.items);
        let learners = self.owners(was.experience);
        let shared_xp = (!self.is_split(was.experience)).then(|| self.xp(PARTY));
        (self.mods.own, self.mods.apart) = (rule, apart);
        for (holder, own) in purses {
            let to = self.holder_for(rule.credits, own);
            self.move_money((was.credits, holder), (rule.credits, to));
        }
        if rule.credits == Belonging::World {
            // The purse of the party has another name then, also when no player was in group 0.
            self.move_money((Belonging::Group, PARTY), (rule.credits, PARTY));
        }
        // A purse that was one more purse until now, and that is the players' from now on.
        let same = |owner: Owner| match rule.credits {
            Belonging::World => matches!(owner, Owner::World | Owner::Group(0)),
            Belonging::Group => owner == Owner::Group(0),
            Belonging::Character => false,
        };
        for owner in [Owner::World, Owner::Group(0)] {
            let purse = PurseId::credits_of(owner);
            if same(owner)
                && let Some(more) = self.mods.money.remove(&purse)
            {
                let left = more - self.add_money(purse, more);
                self.keep_rest(purse, left);
            }
        }
        for (holder, own) in packs {
            let to = self.holder_for(rule.items, own);
            self.move_pack(holder, to);
        }
        for (holder, own) in learners {
            let to = self.holder_for(rule.experience, own);
            // A character without any gets what its level needs.
            let has = self.xp(holder) > 0 || rule.experience != Belonging::Character;
            if to != holder
                && has
                && let Some(xp) = self.xp.remove(&holder)
            {
                self.raise_xp(to, xp);
            }
        }
        if rule.experience == Belonging::Group
            && let Some(xp) = shared_xp.filter(|xp| *xp > 0)
        {
            let groups: BTreeSet<u32> = self.mods.factions.groups.values().copied().collect();
            for group in groups.into_iter().chain([0]) {
                self.raise_xp(group_holder(group), xp);
            }
        }
    }

    /// `holder` has at least the experience `xp` from now on.
    pub(crate) fn raise_xp(&mut self, holder: u32, xp: i32) {
        let now = self.xp(holder).max(xp);
        self.xp.insert(holder, now);
    }

    /// From now on each group of players has its own things. `everybody` has the own characters
    /// of all players of the universe by their seats, also of those who are away.
    pub(crate) fn part_groups(&mut self, everybody: impl IntoIterator<Item = (u8, u32)>) {
        for (seat, own) in everybody {
            self.mods.players.entry(seat).or_insert(Purse::of(own));
        }
        if !self.mods.apart {
            self.rearrange(self.mods.own, true);
        }
    }

    /// The character `who` goes into the group `group`. The answer is the group before.
    ///
    /// A player who comes into a group uses its things from then on and brings nothing along. The
    /// last player of a group takes everything along, so nothing stays behind that nobody can
    /// use. The new group has at least the experience of the old one.
    pub(crate) fn change_group(&mut self, who: u32, group: u32) -> u32 {
        let was = self.set_group(who, group);
        let is_player = self.mods.players.values().any(|player| player.own == who);
        if was == group || !is_player || !self.mods.apart {
            return was;
        }
        let [from, to] = [was, group].map(group_holder);
        let is_last = !self.has_players(from);
        let of = self.mods.own;
        if of.experience == Belonging::Group && from != to {
            let xp = self.xp(from);
            self.raise_xp(to, xp);
            if is_last {
                self.xp.remove(&from);
            }
        }
        if is_last && of.credits == Belonging::Group {
            self.move_money((of.credits, from), (of.credits, to));
        }
        if is_last && of.items == Belonging::Group {
            self.move_pack(from, to);
        }
        was
    }

    /// Whether a player of this universe is in the group with this holder, also one who is away.
    fn has_players(&self, holder: u32) -> bool {
        let mut players = self.mods.players.values();
        players.any(|player| group_holder(self.mods.factions.group(player.own)) == holder)
    }

    /// All the money of one holder goes to another one. Each has it by a rule about whom credits
    /// belong to. A trade that waits gives it back to the new one, and pays the new one.
    fn move_money(&mut self, (was, from): (Belonging, u32), (is, to): (Belonging, u32)) {
        let [old, new] = [owner_by(was, from), owner_by(is, to)];
        if old == new {
            return;
        }
        // The credits of the party are not among the purses here.
        let amount = match from {
            PARTY => i64::from(std::mem::take(&mut self.gold)),
            _ => (self.mods.money)
                .remove(&PurseId::credits_of(old))
                .unwrap_or(0),
        };
        let went = match to {
            PARTY => i64::from(self.add_gold(PARTY, i32::try_from(amount).unwrap_or(i32::MAX))),
            // The party had no credits, so nobody gets a purse for them.
            _ if from == PARTY && amount == 0 => 0,
            _ => self.mods.add(PurseId::credits_of(new), amount),
        };
        self.keep_rest(PurseId::credits_of(old), amount - went);
        let others = self.mods.money.keys().copied();
        let others: Vec<PurseId> = others
            .filter(|purse| purse.owner == old && purse.currency != credits())
            .collect();
        for purse in others {
            let amount = self.mods.money.remove(&purse).unwrap_or(0);
            let went = self.mods.add(
                PurseId {
                    owner: new,
                    ..purse
                },
                amount,
            );
            self.keep_rest(purse, amount - went);
        }
        for held in self.mods.trades.values_mut() {
            for (purse, _) in &mut held.reserved.money {
                if purse.owner == old {
                    purse.owner = new;
                }
            }
            let legs = held.trade.legs.iter_mut();
            for leg in legs.filter(|leg| matches!(leg.good, Good::Money { .. })) {
                for owner in [&mut leg.from, &mut leg.to] {
                    if *owner == Some(old) {
                        *owner = Some(new);
                    }
                }
            }
        }
    }

    /// Money for which another purse has no room stays in this one.
    fn keep_rest(&mut self, purse: PurseId, amount: i64) {
        if amount > 0 {
            self.mods.add(purse, amount);
        }
    }

    /// Everything that `from` carries goes to `to`. What `from` wears stays. A trade that waits
    /// gives its items back to `to`, and pays `to`.
    fn move_pack(&mut self, from: u32, to: u32) {
        if from == to {
            return;
        }
        let carried = self.items.held_by(from);
        let carried: Vec<u32> = carried
            .filter(|(_, item)| item.slot.is_none())
            .map(|(id, _)| id)
            .collect();
        for id in carried {
            if let Some(mut item) = self.items.get_mut(&id) {
                item.holder = to;
            }
        }
        for lab in [false, true] {
            let had = self.stock_of(from, lab);
            if had > 0 {
                self.change_stock(from, lab, -had);
                self.change_stock(to, lab, had);
            }
        }
        let new = self.pack_owner(to);
        let has = |owner: Owner| match owner {
            Owner::World => from == PARTY,
            Owner::Group(group) => from == group_holder(group),
            Owner::Holder(who) => from == who.0,
            _ => false,
        };
        for held in self.mods.trades.values_mut() {
            for item in &mut held.reserved.items {
                if item.from == Some(from) {
                    item.from = Some(to);
                }
            }
            let legs = held.trade.legs.iter_mut();
            for leg in legs.filter(|leg| matches!(leg.good, Good::Items { .. })) {
                for owner in [&mut leg.from, &mut leg.to] {
                    if owner.is_some_and(has) {
                        *owner = Some(new);
                    }
                }
            }
        }
    }

    /// The owner of a purse by the name that counts now. When credits belong to the world, the
    /// purse of the party is that of the world.
    pub(crate) fn named(&self, owner: Owner) -> Owner {
        match owner {
            Owner::Group(0) if self.mods.own.credits == Belonging::World => Owner::World,
            owner => owner,
        }
    }

    /// The money in a purse. The credits of the party and of the characters are where the
    /// game keeps them.
    pub fn money(&self, purse: PurseId) -> i64 {
        let owner = self.named(purse.owner);
        let purse = PurseId { owner, ..purse };
        match self.game_purse(purse) {
            Some(holder) => i64::from(self.gold_of(holder)),
            None => self.mods.money(purse),
        }
    }

    /// Changes the money in a purse, which never goes below 0. Gives back by how much it
    /// changed.
    pub fn add_money(&mut self, purse: PurseId, amount: i64) -> i64 {
        let owner = self.named(purse.owner);
        let purse = PurseId { owner, ..purse };
        match self.game_purse(purse) {
            Some(holder) => {
                let most = i64::from(i32::MAX);
                let amount = amount.clamp(-most, most) as i32;
                i64::from(self.add_gold(holder, amount))
            }
            None => self.mods.add(purse, amount),
        }
    }

    /// The holder of a purse that the game itself keeps (`State::gold_of`).
    fn game_purse(&self, purse: PurseId) -> Option<u32> {
        if purse.currency != credits() {
            return None;
        }
        // The purse of a group is one more purse when credits belong to somebody else. So is the
        // purse of the world.
        let belongs = self.mods.own.credits;
        match (self.named(purse.owner), belongs) {
            (Owner::World, Belonging::World) | (Owner::Group(0), Belonging::Group) => Some(PARTY),
            (Owner::Group(group @ 1..=LAST_GROUP), Belonging::Group) if self.mods.apart => {
                Some(group_holder(group))
            }
            (Owner::Holder(who), _) => Some(who.0),
            _ => None,
        }
    }

    /// Whether the character `who` is a player's own one with a purse of its own.
    pub(crate) fn has_own_purse(&self, who: u32) -> bool {
        self.mods.own.credits == Belonging::Character
            && self.mods.players.values().any(|player| player.own == who)
    }

    /// The purse with the credits of `holder`, when it is one of those that are kept here. The
    /// game keeps the credits of the party and of the creatures.
    pub(super) fn kept_purse(&self, holder: u32) -> Option<PurseId> {
        let owner = match group_of_holder(holder) {
            Some(0) => return None,
            Some(group) => Owner::Group(group),
            None if self.has_own_purse(holder) => Owner::Holder(SimId(holder)),
            None => return None,
        };
        Some(PurseId::credits_of(owner))
    }

    /// Takes everything that the parts of a trade need, and makes the items that are new. When
    /// something is missing, everything is as it was before.
    pub(crate) fn reserve(&mut self, catalog: &Catalog, legs: &[Leg]) -> Result<Reserved, Refusal> {
        let mut reserved = Reserved::default();
        for nth in 0..legs.len() {
            if let Err(why) = self.reserve_part(catalog, &legs[..=nth], &mut reserved) {
                self.give_back(catalog, reserved);
                return Err(why);
            }
        }
        Ok(reserved)
    }

    /// Takes what the last one of these parts needs.
    fn reserve_part(
        &mut self,
        catalog: &Catalog,
        legs: &[Leg],
        reserved: &mut Reserved,
    ) -> Result<(), Refusal> {
        let Some((leg, before)) = legs.split_last() else {
            return Ok(());
        };
        let nth = u8::try_from(before.len()).map_err(|_| refusals::FULL)?;
        let (template, count) = match &leg.good {
            Good::Money { currency, amount } => {
                let purse = |owner| PurseId {
                    owner,
                    currency: *currency,
                };
                let sum = i64::from(*amount);
                if let Some(to) = leg.to.map(purse) {
                    let most = match self.game_purse(to) {
                        Some(_) => i64::from(i32::MAX),
                        None => MOST_MONEY,
                    };
                    // The parts before this one pay into the same purse later.
                    let comes = before.iter().filter_map(|leg| match &leg.good {
                        Good::Money { currency, amount } if leg.to == Some(to.owner) => {
                            (*currency == to.currency).then_some(i64::from(*amount))
                        }
                        _ => None,
                    });
                    if self.money(to) + comes.sum::<i64>() + sum > most
                        || !self.has_room_for_purse(to, before)
                    {
                        return Err(refusals::FULL);
                    }
                }
                if let Some(from) = leg.from.map(purse) {
                    if self.money(from) < sum {
                        return Err(refusals::MONEY);
                    }
                    self.add_money(from, -sum);
                    reserved.money.push((from, *amount));
                }
                return Ok(());
            }
            Good::Items { template, count } => (key(template), *count),
        };
        let facts = (self.item_facts(catalog, &template)).ok_or(refusals::TEMPLATE)?;
        let (template, most) = (facts.template.clone(), facts.stacking.max(1));
        if leg.to.is_some_and(|to| self.holder_of(to).is_none()) {
            return Err(refusals::HOLDER);
        }
        let from = match leg.from {
            Some(owner) => Some(self.holder_of(owner).ok_or(refusals::HOLDER)?),
            None => None,
        };
        let has = |state: &State, holder: u32, endless: bool| -> Vec<(bool, u32, u16)> {
            let held = state.items.held_by(holder).filter(|(_, item)| {
                item.slot.is_none() && item.infinite == endless && item.template == template
            });
            held.map(|(id, item)| {
                let is_changed =
                    item.upgrades != 0 || item.fitted.iter().any(|part| !part.is_empty());
                (is_changed, id, item.stack)
            })
            .collect()
        };
        let from = from.filter(|holder| has(self, *holder, true).is_empty());
        let mut left = count;
        let Some(holder) = from else {
            // The items are new, or a store that never runs out of them has them.
            let new = usize::from(left.div_ceil(most));
            if new > MOST_NEW_ITEMS || self.items.len() + new > MOST_ITEMS {
                return Err(refusals::FULL);
            }
            while left > 0 {
                let stack = left.min(most);
                let made = self.restore_item_unstacked(catalog, &template, HELD, stack, None);
                let item = made.ok_or(refusals::FULL)?.0;
                reserved.items.push(ReservedItem {
                    item,
                    from: None,
                    leg: nth,
                });
                left -= stack;
            }
            return Ok(());
        };
        // Items without upgrades go first.
        let mut stacks = has(self, holder, false);
        stacks.sort_unstable();
        for (_, item, stack) in stacks {
            if left == 0 {
                break;
            }
            let taken = stack.max(1).min(left);
            let part = self.part_of(ObjectId(item), taken).ok_or(refusals::FULL)?;
            if let Some(mut item) = self.items.get_mut(&part.0) {
                item.holder = HELD;
            }
            reserved.items.push(ReservedItem {
                item: part.0,
                from: Some(holder),
                leg: nth,
            });
            left -= taken;
        }
        if left > 0 {
            Err(refusals::ITEMS)
        } else {
            Ok(())
        }
    }

    /// Whether the campaign can have the purse `to` as well. `before` are the parts of the trade
    /// that also get purses.
    fn has_room_for_purse(&self, to: PurseId, before: &[Leg]) -> bool {
        // The number of the groups is up to the mods too, but every player can have a purse.
        let is_players = |purse: &PurseId| {
            let holder = self.game_purse(*purse);
            holder.is_some_and(|holder| group_of_holder(holder).is_none_or(|group| group == 0))
        };
        let is_new = |purse: &PurseId| !is_players(purse) && !self.mods.money.contains_key(purse);
        if !is_new(&to) {
            return true;
        }
        let others = before.iter().filter_map(|leg| match (&leg.good, leg.to) {
            (Good::Money { currency, .. }, Some(owner)) => Some(PurseId {
                owner,
                currency: *currency,
            }),
            _ => None,
        });
        let others: BTreeSet<PurseId> = others
            .filter(|purse| *purse != to && is_new(purse))
            .collect();
        self.mods.money.len() + others.len() < MOST_PURSES
    }

    /// Gives back what a trade that does not happen took.
    pub(crate) fn give_back(&mut self, catalog: &Catalog, reserved: Reserved) {
        for held in reserved.items.into_iter().rev() {
            match held.from {
                Some(holder) => self.add_to(catalog, held.item, holder),
                None => drop(self.items.remove(&held.item)),
            }
        }
        for (purse, amount) in reserved.money {
            self.add_money(purse, i64::from(amount));
        }
    }

    /// Carries a trade out with what `reserve` took. Credits that are items become money, as
    /// they do when a player takes them out of a container. The player who gets them has the
    /// money, and so has a group with credits of its own. `purse` has it when the items are for
    /// the whole party. What the party's pools
    /// of components and chemicals gained comes back.
    pub(crate) fn deliver(
        &mut self,
        library: Option<&Library>,
        legs: &[Leg],
        reserved: Reserved,
        purse: PurseId,
    ) -> super::workbench::Acquired {
        let none = Catalog::default();
        let catalog = library.map_or(&none, |library| library.items());
        for leg in legs {
            if let (Good::Money { currency, amount }, Some(owner)) = (&leg.good, leg.to) {
                let purse = PurseId {
                    owner,
                    currency: *currency,
                };
                self.add_money(purse, i64::from(*amount));
            }
        }
        for held in reserved.items {
            let to = (legs.get(usize::from(held.leg)))
                .and_then(|leg| leg.to)
                .and_then(|owner| self.holder_of(owner));
            let Some(item) = self.items.get(&held.item) else {
                continue;
            };
            let stack = item.stack;
            let is_money = (self.item_facts(catalog, &item.template))
                .is_some_and(|facts| facts.base_item == CREDITS);
            let is_endless = to.is_some_and(|to| {
                let mut has = self.items.held_by(to);
                has.any(|(_, has)| has.infinite && has.template == item.template)
            });
            match to {
                Some(to) if is_money && self.is_pack(to) => {
                    self.items.remove(&held.item);
                    let has_own = self.is_split(Belonging::Group)
                        && self.mods.own.credits == Belonging::Group;
                    let purse = match group_of_holder(to) {
                        Some(group) if has_own => PurseId::credits_of(Owner::Group(group)),
                        Some(_) => purse,
                        None => PurseId::credits_of(self.purse_owner(self.payer(to))),
                    };
                    self.add_money(purse, i64::from(stack));
                }
                Some(to) if !is_endless => self.add_to(catalog, held.item, to),
                _ => drop(self.items.remove(&held.item)),
            }
        }
        library.map_or_else(Default::default, |library| self.pool_packs(library))
    }

    /// Takes an item that never runs out off a store's list.
    pub(crate) fn end_endless(&mut self, store: u32, template: &str) {
        let endless = self.items.held_by(store);
        let endless: Vec<u32> = endless
            .filter(|(_, item)| item.infinite && item.is(template))
            .map(|(id, _)| id)
            .collect();
        for item in endless {
            self.items.remove(&item);
        }
    }
}
