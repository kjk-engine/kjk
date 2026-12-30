//! What mods added to the running campaign, beside their own values and tables
//! (`crate::kv`): the time that was skipped, money beside the party's credits, trades that wait
//! for an answer, and the creatures that mods made.
//!
//! It belongs to the campaign, so every cell of a universe has it, and a save keeps it. None of
//! it exists in a game whose mods ask for nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sim_core::campaign::{
    Good, Leg, MOST_ITEMS, MOST_LEGS, MOST_MONEY, MOST_NEW_ITEMS, MOST_PURSES, MOST_WAITING_TRADES,
    Owner, PurseId, Trade,
};
use sim_core::screens::NO_ID;
use sim_core::{InternId, SimId, UniverseId};

use crate::inventory::{CREDITS, Catalog, PARTY};
use crate::wire::{DecodeError, Reader, Writer};
use script_ncs::vm::ObjectId;

use super::factions::FactionLedger;
use super::{Library, State, key};

/// The holder of the items that trades without an answer took.
pub const HELD: u32 = 0x7e00_0005;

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
    /// The players by their seats, when each of them has something of their own
    /// (`[session.belongs_to]`). It is empty when everything belongs to the party.
    pub players: BTreeMap<u8, Purse>,
    /// What each of `players` has for themselves. Without players it is nothing.
    pub own: Shares,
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

/// A player with credits, items or experience of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Purse {
    /// The player's own character. The credits, the items and the experience are its.
    pub own: u32,
    /// The character that the player plays now.
    pub acts: u32,
}

impl Purse {
    /// Whether the player plays `body` or has it as their own character.
    pub fn has(&self, body: u32) -> bool {
        self.own == body || self.acts == body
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

/// What the character of each player has for itself, by the rules of the project. The party has
/// the rest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Shares {
    pub credits: bool,
    pub items: bool,
    pub experience: bool,
}

/// The bits beside the number of players that say what is their own. A state from before them
/// has players only when the credits are their own.
const SHARED_CREDITS: u32 = 1 << 29;
const OWN_ITEMS: u32 = 1 << 30;
const OWN_EXPERIENCE: u32 = 1 << 31;

impl Shares {
    pub fn of(rules: &sim_core::campaign::SessionRules) -> Self {
        let is_own = |of| of == sim_core::campaign::Belonging::Character;
        Self {
            credits: rules.own_credits,
            items: is_own(rules.items),
            experience: is_own(rules.experience),
        }
    }

    pub fn any(self) -> bool {
        self.credits || self.items || self.experience
    }

    /// The bits for a list of players.
    fn bits(self) -> u32 {
        let bit = |is_on: bool, bit| if is_on { bit } else { 0 };
        bit(self.any() && !self.credits, SHARED_CREDITS)
            | bit(self.items, OWN_ITEMS)
            | bit(self.experience, OWN_EXPERIENCE)
    }

    /// Takes the bits off the number of players.
    fn from_bits(count: u32) -> (Self, u32) {
        let players = count & !(SHARED_CREDITS | OWN_ITEMS | OWN_EXPERIENCE);
        let own = Self {
            credits: players > 0 && count & SHARED_CREDITS == 0,
            items: count & OWN_ITEMS != 0,
            experience: count & OWN_EXPERIENCE != 0,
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

    pub fn encode(&self, out: &mut Writer) {
        out.u8(u8::from(!self.is_blank()));
        if self.is_blank() {
            return;
        }
        out.u64(self.skipped_ms);
        out.u32(self.players.len() as u32 | self.own.bits());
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
        let (own_things, count) = Shares::from_bits(input.u32()?);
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

/// The holder of the items of an owner. The items of the party are `PARTY`'s. A world, a
/// faction or another group has none.
pub fn holder_of(owner: Owner) -> Option<u32> {
    match owner {
        Owner::Group(0) => Some(PARTY),
        Owner::Holder(who) => Some(who.0),
        _ => None,
    }
}

impl State {
    /// Whose credits a character of the party spends: those of the player who plays it, when
    /// each player has their own, or else the party's. The first player pays for a companion
    /// whom nobody plays.
    pub fn payer(&self, body: u32) -> u32 {
        self.owner_of(self.mods.own.credits, body)
    }

    /// Who carries the items of a character of the party: the own character of the player who
    /// plays it, when each player has their own items, or else the party. A companion whom
    /// nobody plays uses the items of the first player.
    pub fn pack_of(&self, body: u32) -> u32 {
        self.owner_of(self.mods.own.items, body)
    }

    /// Whose experience a character of the party has: that of the player who plays it, when
    /// each player has their own, or else the party's. A companion whom nobody plays has that
    /// of the first player.
    pub fn learner(&self, body: u32) -> u32 {
        self.owner_of(self.mods.own.experience, body)
    }

    fn owner_of(&self, is_own: bool, body: u32) -> u32 {
        let players = || self.mods.players.values().filter(|_| is_own);
        let player = players().find(|player| player.has(body));
        player
            .or(players().next())
            .map_or(PARTY, |player| player.own)
    }

    /// Whether `holder` carries items of the party or of a player (`pack_of`).
    pub fn is_pack(&self, holder: u32) -> bool {
        let mut players = self.mods.players.values();
        holder == PARTY || (self.mods.own.items && players.any(|player| player.own == holder))
    }

    /// Whether `holder` has the experience of the party or of a player (`learner`).
    pub(crate) fn is_learner(&self, holder: u32) -> bool {
        let mut players = self.mods.players.values();
        holder == PARTY || (self.mods.own.experience && players.any(|player| player.own == holder))
    }

    /// Everybody whom `pack_of` can name. The party is always one of them.
    pub(crate) fn packs(&self) -> Vec<u32> {
        let players = self.mods.players.values();
        let own = players.filter(|_| self.mods.own.items);
        std::iter::once(PARTY)
            .chain(own.map(|player| player.own))
            .collect()
    }

    /// The players with items of their own, for the screens.
    pub(crate) fn player_packs(&self) -> Vec<Purse> {
        let players = self.mods.players.values().copied();
        players.filter(|_| self.mods.own.items).collect()
    }

    /// The credits of each player, by seat. It is empty when the party has one purse.
    pub fn player_purses(&self) -> Vec<(u8, i32)> {
        let players = self.mods.players.iter();
        let players = players.filter(|_| self.mods.own.credits);
        players
            .map(|(seat, player)| (*seat, self.gold_of(player.own)))
            .collect()
    }

    /// Follows the session's rules about whom credits, items and experience belong to. `here`
    /// has the players of this world, each with their own character and the character that they
    /// play, and `elsewhere` the seats of the players in other cells. The credits and the items
    /// stay with a player whose character is another one now, and the experience stays with the
    /// character. When a rule was changed, the first player gets what the party had, or the
    /// party gets what all players had. The experience of the party is then that of the player
    /// with the most. `start` says how much experience a new character has. An area that cannot tell
    /// leaves that to the next one.
    pub(crate) fn follow_rule(
        &mut self,
        rule: Shares,
        here: &BTreeMap<u8, Purse>,
        elsewhere: &BTreeSet<u8>,
        start: impl Fn(&Self, u32) -> Option<i32>,
    ) {
        // Every cell works on a copy of the campaign. Only one of them may move a purse, or it
        // would be moved twice. That is the cell of the player, or that of the first player.
        let first = here.keys().next().copied();
        let is_first = first.is_some_and(|first| elsewhere.iter().all(|other| *other > first));
        let is_ours =
            |seat: u8| here.contains_key(&seat) || (is_first && !elsewhere.contains(&seat));
        let players = self.mods.players.iter();
        let ours: Vec<(u8, Purse)> = players
            .filter(|(seat, _)| is_ours(**seat))
            .map(|(seat, player)| (*seat, *player))
            .collect();
        for (_, player) in &ours {
            self.join_party(rule, player.own);
        }
        if !rule.any() {
            for (seat, _) in ours {
                self.mods.players.remove(&seat);
            }
            self.mods.own = Shares::default();
            return;
        }
        for (&seat, &player) in here {
            let was = self.mods.players.get(&seat).copied();
            if was == Some(player) {
                continue;
            }
            if let Some(was) = was.filter(|was| was.own != player.own) {
                let purse = |who| PurseId::credits_of(Owner::Holder(SimId(who)));
                if rule.credits {
                    let own = self.mods.money.remove(&purse(was.own)).unwrap_or(0);
                    self.mods.add(purse(player.own), own);
                }
                if rule.items {
                    self.move_pack(was.own, player.own);
                }
            }
            self.mods.players.insert(seat, player);
        }
        self.mods.own = match self.mods.players.is_empty() {
            true => Shares::default(),
            false => rule,
        };
        // What a story begins with belongs to the party.
        if is_first && let Some(player) = first.and_then(|first| here.get(&first)) {
            let own = player.own;
            if rule.credits && self.gold > 0 {
                let gold = std::mem::take(&mut self.gold);
                self.add_gold(own, gold);
            }
            if rule.items {
                self.move_pack(PARTY, own);
            }
            let xp = self.xp(PARTY);
            if rule.experience && xp > 0 {
                self.xp.remove(&PARTY);
                self.give_xp(own, xp);
            }
        }
        if rule.experience {
            for player in here.values() {
                if !self.xp.contains_key(&player.own)
                    && let Some(xp) = start(self, player.own)
                {
                    self.xp.insert(player.own, xp);
                }
            }
        }
    }

    /// The party gets what the player with the character `own` no longer has for themselves.
    fn join_party(&mut self, rule: Shares, own: u32) {
        if !rule.credits {
            let purse = PurseId::credits_of(Owner::Holder(SimId(own)));
            let credits = self.mods.money.remove(&purse).unwrap_or(0);
            let credits = i32::try_from(credits).unwrap_or(i32::MAX);
            self.gold = self.gold.saturating_add(credits);
        }
        if !rule.items && self.mods.own.items {
            self.move_pack(own, PARTY);
        }
        if !rule.experience
            && self.mods.own.experience
            && let Some(xp) = self.xp.remove(&own)
        {
            let party = self.xp(PARTY);
            self.xp.insert(PARTY, party.max(xp));
        }
    }

    /// Everything that `from` carries goes to `to`. What `from` wears stays.
    fn move_pack(&mut self, from: u32, to: u32) {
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
    }

    /// The money in a purse. The credits of the party and of the characters are where the
    /// game keeps them.
    pub fn money(&self, purse: PurseId) -> i64 {
        match self.game_purse(purse) {
            Some(holder) => i64::from(self.gold_of(holder)),
            None => self.mods.money(purse),
        }
    }

    /// Changes the money in a purse, which never goes below 0. Gives back by how much it
    /// changed.
    pub fn add_money(&mut self, purse: PurseId, amount: i64) -> i64 {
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
        if purse.currency != sim_core::campaign::credits() {
            return None;
        }
        match purse.owner {
            // With credits of their own the group's purse is one more purse.
            Owner::Group(0) if !self.mods.own.credits => Some(PARTY),
            Owner::Holder(who) => Some(who.0),
            _ => None,
        }
    }

    /// Whether the character `who` is a player's own one with a purse of its own.
    pub(crate) fn has_own_purse(&self, who: u32) -> bool {
        self.mods.own.credits && self.mods.players.values().any(|player| player.own == who)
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
        if leg.to.is_some_and(|to| holder_of(to).is_none()) {
            return Err(refusals::HOLDER);
        }
        let from = match leg.from {
            Some(owner) => Some(holder_of(owner).ok_or(refusals::HOLDER)?),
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
        let is_new = |purse: &PurseId| {
            self.game_purse(*purse).is_none() && !self.mods.money.contains_key(purse)
        };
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
    /// money, and `purse` has it when the items are for the whole party. What the party's pools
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
                .and_then(holder_of);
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
                    let purse = match to {
                        PARTY => purse,
                        to => PurseId::credits_of(match self.payer(to) {
                            PARTY => Owner::Group(0),
                            own => Owner::Holder(SimId(own)),
                        }),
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
