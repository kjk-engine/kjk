//! What mods read and change of a running campaign (`kjk.economy@1` and `kjk.world@1`): money,
//! goods, quests and the clock.
//!
//! Reading goes through [`Campaign`]. Every change is a [`Request`]. The host carries the
//! requests of a tick out after all hooks of that tick, in their order, and refuses those that
//! are not possible. A hook that fails has asked for nothing.

use mod_abi::campaign as abi;
pub use mod_abi::campaign::{
    MOST_CREATURES, MOST_ITEMS, MOST_LEGS, MOST_NEW_ITEMS, MOST_PURSES, MOST_QUESTS,
    MOST_WAITING_TRADES,
};

use crate::cold_cx::KvValue;
use crate::craft::{CraftRequest, Crafts};
use crate::faction::{FactionRequest, Factions, Regard};
use crate::interact::{ActorState, Hold, InteractRequest};
use crate::screens::ScreenRequest;
use crate::{CellId, InternId, SimId, TransitionRule, UniverseId};

/// The most changes that one mod can ask for in one tick.
pub const MOST_REQUESTS_OF_MOD: usize = 64;
/// The most money of one purse.
pub const MOST_MONEY: i64 = 1 << 53;
/// The name of KOTOR's money.
pub const CREDITS: &str = "credits";

/// This stands between the name of an area and the name of its copy. No file has it in its name.
const COPY: char = '@';

/// The name of the copy `copy` of the area `module`. Both have the same files, but they are
/// different places, and what happens in one of them does not happen in the other.
pub fn copy_of_area(module: &str, copy: &str) -> String {
    format!("{module}{COPY}{copy}")
}

/// The module or the map whose files the area `area` has. For an area that is no copy this is its
/// own name.
pub fn files_of_area(area: &str) -> &str {
    area.split_once(COPY).map_or(area, |(module, _)| module)
}

/// The number of KOTOR's money among the currencies.
pub fn credits() -> InternId {
    InternId::of(CREDITS)
}

/// Whom something belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    /// Everybody in this world.
    World,
    /// Characters who play together. The party of KOTOR is the group 0.
    Group(u32),
    /// A faction or a guild.
    Faction(InternId),
    /// One character, or a thing that can hold something, such as a store or a chest.
    Holder(SimId),
    /// The same by its permanent number. Money for a character who is somewhere else waits
    /// until the character comes.
    Character(UniverseId),
}

impl From<abi::Owner> for Owner {
    fn from(owner: abi::Owner) -> Self {
        match owner {
            abi::Owner::World => Owner::World,
            abi::Owner::Group(group) => Owner::Group(group),
            abi::Owner::Faction(name) => Owner::Faction(InternId(name)),
            abi::Owner::Holder(id) => Owner::Holder(SimId(id)),
            abi::Owner::Character(permanent) => Owner::Character(UniverseId(permanent)),
        }
    }
}

impl From<Owner> for abi::Owner {
    fn from(owner: Owner) -> Self {
        match owner {
            Owner::World => Self::World,
            Owner::Group(group) => Self::Group(group),
            Owner::Faction(name) => Self::Faction(name.0),
            Owner::Holder(id) => Self::Holder(id.0),
            Owner::Character(permanent) => Self::Character(permanent.0),
        }
    }
}

/// One purse of an owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PurseId {
    pub owner: Owner,
    pub currency: InternId,
}

impl PurseId {
    /// The credits of an owner.
    pub fn credits_of(owner: Owner) -> Self {
        Self {
            owner,
            currency: credits(),
        }
    }
}

impl Owner {
    /// Whether this is the character or the thing `who`.
    pub fn is(self, who: SimId) -> bool {
        match self {
            Owner::Holder(id) => id == who,
            Owner::Character(permanent) => permanent.entity() == Some(who),
            Owner::World | Owner::Group(_) | Owner::Faction(_) => false,
        }
    }
}

/// What one part of a trade moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Good {
    Money { currency: InternId, amount: u32 },
    Items { template: String, count: u16 },
}

/// One part of a trade. Something without a `from` is new, and something without a `to` is
/// gone afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leg {
    pub from: Option<Owner>,
    pub to: Option<Owner>,
    pub good: Good,
}

impl Leg {
    /// A part of a trade as a WASM module wrote it. `None` when it moves more items than one
    /// stack can have, or items without a name.
    pub fn of_mod(leg: &abi::Leg) -> Option<Leg> {
        Some(Leg {
            from: leg.from.map(Owner::from),
            to: leg.to.map(Owner::from),
            good: match &leg.good {
                abi::Good::Money { currency, amount } => Good::Money {
                    currency: InternId(*currency),
                    amount: *amount,
                },
                abi::Good::Items { template, .. } if template.as_str().is_empty() => return None,
                abi::Good::Items { template, count } => Good::Items {
                    template: template.as_str().to_ascii_lowercase(),
                    count: u16::try_from(*count).ok()?,
                },
            },
        })
    }
}

/// A trade. The host carries out all parts of it or none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trade {
    /// The mod's own number for the trade. The answer has it.
    pub number: u32,
    /// The character who acts.
    pub actor: SimId,
    pub legs: Vec<Leg>,
}

impl Trade {
    /// Whether the character or the thing `who` acts, gives or gets something.
    pub fn concerns(&self, who: SimId) -> bool {
        let owners = self.legs.iter().flat_map(|leg| [leg.from, leg.to]);
        self.actor == who || owners.flatten().any(|owner| owner.is(who))
    }
}

/// A change that a mod asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// The mod gets `trade.accepted` or `trade.refused` on a later tick.
    Trade(Trade),
    /// A store gets more of an item, or has less of it.
    Stock {
        store: SimId,
        template: String,
        change: i32,
    },
    /// The campaign's clock goes forward.
    SkipTime { seconds: u32 },
    /// A quest of the journal reaches a stage.
    Quest { quest: String, stage: u32 },
    /// Creatures of the encounter `name`, which the mod declares, appear near a character.
    Encounter { name: String, near: SimId },
    /// A creature that this mod created disappears.
    Despawn { creature: SimId },
    /// Something about a craft changes.
    Craft(CraftRequest),
    /// Something about factions, reputation or agreements changes.
    Faction(FactionRequest),
    /// Something happens to a character, such as a move that two of them do together.
    Interact(InteractRequest),
    /// A player sees a screen of a mod, or something new on it.
    Screen(ScreenRequest),
}

/// A request with the mod that made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModRequest {
    pub mod_index: u32,
    /// The cell in which the hook ran.
    pub cell: CellId,
    pub request: Request,
}

/// Some equal items of a holder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stack {
    pub template: String,
    pub count: u32,
    /// Whether the holder, which is a store then, never runs out of it.
    pub is_endless: bool,
}

/// Where a character is.
#[derive(Debug, Clone, PartialEq)]
pub struct Whereabouts {
    /// The name of the area's module, in lower case letters.
    pub module: String,
    pub cell: CellId,
    /// In metres from the origin of the area.
    pub at_m: [f32; 3],
}

/// What a mod can read of the running campaign.
pub trait Campaign {
    /// The money in a purse. A purse that nobody used has 0.
    fn money(&self, purse: PurseId) -> i64;
    /// Whom the credits belong to that this character spends. The session's rules decide it.
    fn purse_of(&self, who: SimId) -> Owner;
    /// What an owner has, sorted by the names of the items.
    fn items(&self, owner: Owner) -> Vec<Stack>;
    /// What an item is worth by the game's data, before any store's markup.
    fn cost(&self, template: &str) -> Option<u32>;
    /// The object number `nth` with this tag in the area.
    fn find(&self, tag: &str, nth: u32) -> Option<SimId>;
    fn whereabouts(&self, who: SimId) -> Option<Whereabouts>;
    /// The stage that a quest of the journal has reached.
    fn quest(&self, quest: &str) -> Option<u32>;
    /// The value of one of the game's global variables.
    fn global(&self, name: &str) -> Option<KvValue>;
    /// The crafts that the hook sees.
    fn crafts(&self) -> Option<&dyn Crafts> {
        None
    }
    /// The factions, who is in them, and who fights whom.
    fn factions(&self) -> Option<&dyn Factions> {
        None
    }
    /// What holds a character, and whether it is unconscious. `None` when it is not here.
    fn hold_of(&self, _who: SimId) -> Option<Hold> {
        None
    }
    /// Where a character is and how it is. `None` when it is not here.
    fn actor_state(&self, _who: SimId) -> Option<ActorState> {
        None
    }
    /// The characters within `radius_m` metres of `who` in the same cell, without `who`. The
    /// nearest one comes first.
    fn near(&self, _who: SimId, _radius_m: f32) -> Vec<SimId> {
        Vec::new()
    }
    /// Whether `who` sees `other` now, by the rules of the game for awareness and stealth.
    fn has_noticed(&self, _who: SimId, _other: SimId) -> bool {
        false
    }
    /// The characters whose players have this screen open, with what it is about.
    fn viewers(&self, _screen: &str) -> Vec<(SimId, Option<SimId>)> {
        Vec::new()
    }
}

/// What an approver says about a trade.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Approval {
    Yes,
    /// The reason, for the mod and the log.
    No(String),
    /// The answer comes later (`SimWorld::answer_trade`). What the trade takes is reserved
    /// until then.
    Later,
}

/// Decides about the trades of a project, for example with a database. Without one the
/// simulation accepts every trade that is possible.
pub trait TradeApprover: Send + Sync {
    /// `number` names the trade in the answer.
    fn ask(&self, number: u64, trade: &Trade) -> Approval;

    /// The answers that came since the last call, for the trades to which `ask` said `Later`.
    fn answers(&self) -> Vec<(u64, Approval)> {
        Vec::new()
    }
}

/// Whom something of a character of the players belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Belonging {
    /// The group that the character is in. KOTOR has one group for the whole party.
    #[default]
    Group,
    Character,
    /// Everybody.
    World,
}

/// What a player who joins somebody's world plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GuestPlays {
    /// One of the companions of the party, as in KOTOR.
    #[default]
    Companion,
    /// A character of its own.
    Character,
    /// Nobody can join.
    Nobody,
}

/// What a conversation of one player does to the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Conversations {
    /// As in KOTOR. The others play on, and some conversations gather the party.
    #[default]
    Gather,
    /// The place stands still until the conversation ends.
    StopPlace,
    /// The others always play on, and nobody is gathered.
    Private,
}

/// Who can move the campaign's clock forward by waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClockRule {
    /// Somebody in each place with players has to want it.
    #[default]
    Free,
    /// Somebody in each group of players has to want it.
    Agreed,
    /// Nobody, neither a player nor a mod.
    Fixed,
}

/// Who can pause the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PauseRule {
    #[default]
    Anyone,
    /// Only the player on whose computer the world runs.
    Host,
    Nobody,
}

/// What happens when nobody of a group of players stands any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DefeatRule {
    /// The players choose a save, as in KOTOR.
    #[default]
    LoadSave,
    /// The characters of the group wake up at their safe place. The others play on.
    SafePlace,
    /// A mod decides. The engine tells it about the defeat and does nothing itself.
    Script,
}

/// What happens to the character of a player who is away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AbsentRule {
    /// It stands where it was, as today.
    #[default]
    Stays,
    /// It is gone until the player comes back.
    Disappears,
    /// It sleeps aboard its ship. Without a ship it is gone.
    SleepsAboard,
    /// It follows its group as a companion under the control of the game.
    Companion,
}

/// What a character may bring along from another world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Newcomers {
    pub items: bool,
    /// The most credits that come along.
    pub most_credits: u32,
}

/// What happens when a third character heals or helps a side of a duel or a war.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HelperRule {
    /// Nothing. Anybody can help.
    #[default]
    Free,
    /// The helper joins that side.
    Joins,
    /// The help is refused.
    Refused,
}

/// What a project decides about its sessions (`[session]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionRules {
    /// The character of each player has credits of its own. Otherwise all players share the
    /// credits of the party.
    pub own_credits: bool,
    /// How long a trade of a mod waits for the answer of the project's approver. Without it the
    /// simulation carries out every trade that is possible.
    pub approval_ms: Option<u32>,
    pub clock: ClockRule,
    /// Whose reputation counts for a character of the players.
    pub reputation: Belonging,
    /// How two players in different groups stand to each other when no agreement, no mark and no
    /// faction says it.
    pub players: Regard,
    /// A character who attacks somebody who is no enemy becomes an enemy of the other side for
    /// this long after the last attack. Without it nothing like that happens.
    pub attack_mark_ms: Option<u32>,
    /// The most players. Without it the game decides, which is 3 in KOTOR.
    pub seats: Option<u8>,
    pub guests: GuestPlays,
    /// Whose the items are that a character of the players picks up, buys or gets.
    pub items: Belonging,
    /// Who gets the experience that a character of the players earns.
    pub experience: Belonging,
    pub conversations: Conversations,
    pub pause: PauseRule,
    pub defeat: DefeatRule,
    pub absent: AbsentRule,
    /// Whom `StartNewModule` moves. Without it everybody moves, as in KOTOR.
    pub new_module: TransitionRule,
    /// How often the host saves the world by itself.
    pub save_every_ms: Option<u32>,
    /// A character from another world can come in, with this. Without it nobody can bring one.
    pub newcomers: Option<Newcomers>,
    pub helpers: HelperRule,
    /// Two players have to accept a duel or a war between them before it starts.
    pub needs_consent: bool,
    /// Only a member with this rank or a higher one can take money from the purse of a faction,
    /// and only a member of a group from the purse of that group. Without it a mod's trade can
    /// take money from both for everybody.
    pub purse_rank: Option<i16>,
}

impl SessionRules {
    /// How many players can be in one world. `usual` is the number when the project does not say
    /// it. A project without guests has one player.
    pub fn most_seats(&self, usual: u8) -> u8 {
        match self.guests {
            GuestPlays::Nobody => 1,
            GuestPlays::Companion | GuestPlays::Character => self.seats.unwrap_or(usual).max(1),
        }
    }
}

impl Default for SessionRules {
    fn default() -> Self {
        Self {
            own_credits: false,
            approval_ms: None,
            clock: ClockRule::Free,
            reputation: Belonging::Group,
            players: Regard::Friend,
            attack_mark_ms: None,
            seats: None,
            guests: GuestPlays::Companion,
            items: Belonging::Group,
            experience: Belonging::Group,
            conversations: Conversations::Gather,
            pause: PauseRule::Anyone,
            defeat: DefeatRule::LoadSave,
            absent: AbsentRule::Stays,
            new_module: TransitionRule::Everybody,
            save_every_ms: None,
            newcomers: None,
            helpers: HelperRule::Free,
            needs_consent: true,
            purse_rank: None,
        }
    }
}
