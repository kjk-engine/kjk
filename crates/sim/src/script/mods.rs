//! What mods added to the running campaign, beside their own values and tables
//! (`crate::kv`): the time that was skipped, money beside the party's credits, trades that wait
//! for an answer, and the creatures that mods made.
//!
//! It belongs to the campaign, so every cell of a universe has it, and a save keeps it. None of
//! it exists in a game whose mods ask for nothing.

use std::collections::BTreeMap;

use sim_core::campaign::{Good, Leg, MOST_LEGS, MOST_MONEY, Owner, PurseId, Trade};
use sim_core::{InternId, SimId};

use crate::inventory::PARTY;
use crate::wire::{DecodeError, Reader, Writer};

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
    /// The money that is reserved, with its purses.
    pub money: Vec<(PurseId, u32)>,
    /// The items that are reserved (`HELD`), each with its holder before.
    pub items: Vec<(u32, u32)>,
}

/// See the module documentation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModCampaign {
    /// How far the campaign's clock is ahead of the time that was played, because somebody
    /// rested, waited or travelled.
    pub skipped_ms: u64,
    /// The players' own characters, when each of them has credits of their own
    /// (`[session.belongs_to]`). Without it the party has one purse for everybody. The first
    /// one is the character of the first player.
    pub own_purses: Option<Vec<u32>>,
    /// Money beside the credits of the party (`State::gold`) and of the creatures
    /// (`State::purses`). The players' own credits are here too.
    pub money: BTreeMap<PurseId, i64>,
    /// How long a trade waits for the project's approver. Without one a trade that is possible
    /// is carried out at once.
    pub approval_ms: Option<u32>,
    /// The trades that wait, by the numbers that their answers name.
    pub trades: BTreeMap<u64, HeldTrade>,
    /// The number of the next trade that waits.
    pub next_trade: u64,
    /// The creatures that mods made, with their mods.
    pub made: BTreeMap<u32, String>,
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
        // A player's own purse stays when it is empty.
        self.money.insert(purse, now);
        now - was
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u8(u8::from(!self.is_blank()));
        if self.is_blank() {
            return;
        }
        out.u64(self.skipped_ms);
        out.u8(u8::from(self.own_purses.is_some()));
        if let Some(players) = &self.own_purses {
            out.u8(players.len() as u8);
            players.iter().for_each(|player| out.u32(*player));
        }
        out.u32(self.money.len() as u32);
        for (purse, money) in &self.money {
            encode_purse(*purse, out);
            out.u64(*money as u64);
        }
        out.u32(self.approval_ms.unwrap_or(0));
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
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        if input.u8()? == 0 {
            return Ok(Self::default());
        }
        let skipped_ms = input.u64()?;
        let own_purses = match input.u8()? {
            0 => None,
            _ => Some(
                (0..input.u8()?)
                    .map(|_| input.u32())
                    .collect::<Result<_, _>>()?,
            ),
        };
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
        let approval_ms = Some(input.u32()?).filter(|ms| *ms > 0);
        let trades = (0..input.u32()?)
            .map(|_| Ok((input.u64()?, HeldTrade::decode(input)?)))
            .collect::<Result<_, DecodeError>>()?;
        Ok(Self {
            skipped_ms,
            own_purses,
            money,
            approval_ms,
            trades,
            next_trade: input.u64()?,
            made: (0..input.u32()?)
                .map(|_| Ok((input.u32()?, input.string()?)))
                .collect::<Result<_, DecodeError>>()?,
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
        out.u32(self.money.len() as u32);
        for (purse, amount) in &self.money {
            encode_purse(*purse, out);
            out.u32(*amount);
        }
        out.u32(self.items.len() as u32);
        for (item, holder) in &self.items {
            out.u32(*item);
            out.u32(*holder);
        }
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
            money: (0..input.u32()?)
                .map(|_| Ok((decode_purse(input)?, input.u32()?)))
                .collect::<Result<_, DecodeError>>()?,
            items: (0..input.u32()?)
                .map(|_| Ok((input.u32()?, input.u32()?)))
                .collect::<Result<_, DecodeError>>()?,
        })
    }
}

fn encode_owner(owner: Option<Owner>, out: &mut Writer) {
    let (kind, number) = match owner {
        None => (0, 0),
        Some(Owner::World) => (1, 0),
        Some(Owner::Group(group)) => (2, u64::from(group)),
        Some(Owner::Faction(faction)) => (3, faction.0),
        Some(Owner::Holder(who)) => (4, u64::from(who.0)),
    };
    out.u8(kind);
    out.u64(number);
}

fn decode_owner(input: &mut Reader) -> Result<Option<Owner>, DecodeError> {
    let at = input.at();
    let (kind, number) = (input.u8()?, input.u64()?);
    let small = u32::try_from(number).unwrap_or(u32::MAX);
    Ok(match kind {
        0 => None,
        1 => Some(Owner::World),
        2 => Some(Owner::Group(small)),
        3 => Some(Owner::Faction(InternId(number))),
        4 => Some(Owner::Holder(SimId(small))),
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

impl super::State {
    /// Whose credits the player spends whose own character is `own`: the character's, when
    /// each has their own, or else the party's. Without a character it is the first player.
    pub fn purse_of_player(&self, own: Option<u32>) -> u32 {
        let Some(players) = &self.mods.own_purses else {
            return PARTY;
        };
        own.filter(|own| players.contains(own))
            .or(players.first().copied())
            .unwrap_or(PARTY)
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
            Owner::Group(0) if self.mods.own_purses.is_none() => Some(PARTY),
            Owner::Holder(who) => Some(who.0),
            _ => None,
        }
    }

    /// Whether the character `who` is a player's own one with a purse of its own.
    pub(super) fn has_own_purse(&self, who: u32) -> bool {
        (self.mods.own_purses.as_ref()).is_some_and(|players| players.contains(&who))
    }
}
