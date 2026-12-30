//! What mods read and change about factions, reputation and agreements (`kjk.faction@1`).
//!
//! Reading goes through [`Factions`], which `crate::campaign::Campaign::factions` gives. Every
//! change is a [`FactionRequest`], which the host carries out with the other requests of the tick.

pub use mod_abi::faction::{
    AgreementKind, AgreementRow, MOST_AGREEMENTS, MOST_ENTRIES, MOST_FACTION_NAME_BYTES,
    MOST_MEMBERSHIPS, MOST_NEW_FACTIONS, MOST_RELATION, MOST_REPUTATION, Regard,
};

use crate::campaign::Owner;
use crate::{InternId, SimId};

/// What a faction thinks of somebody. Both numbers go from 0 to [`MOST_REPUTATION`]. One does not
/// take away from the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Reputation {
    pub fame: u16,
    pub infamy: u16,
}

impl Reputation {
    /// The reputation after a change.
    pub fn changed(self, fame: i32, infamy: i32) -> Self {
        let add = |now: u16, by: i32| {
            let to = i32::from(now).saturating_add(by);
            to.clamp(0, i32::from(MOST_REPUTATION)) as u16
        };
        Self {
            fame: add(self.fame, fame),
            infamy: add(self.infamy, infamy),
        }
    }
}

/// A character is a member of a faction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Membership {
    pub faction: InternId,
    pub rank: i16,
}

/// When an agreement ends by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Ends {
    /// After this time on the campaign's clock.
    pub seconds: Option<u32>,
    /// When the two characters who are its sides are farther from each other, in millimetres.
    pub distance_mm: Option<u32>,
    /// When a character who is a side has less than this part of its vitality, from 1 to 100.
    pub health_percent: Option<u8>,
}

/// A rule for two sides that goes before their factions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Agreement {
    /// The number that the mod chose for it.
    pub number: u32,
    pub kind: AgreementKind,
    /// Each side is a character, a craft, a group or a faction.
    pub sides: [Owner; 2],
    pub ends: Ends,
}

impl Agreement {
    /// An agreement as a WASM module wrote it. `None` when a value of it is not possible.
    pub fn of_row(row: &AgreementRow) -> Option<Self> {
        let [a, b] = row.owners()?;
        let far = (row.metres * 1000.0).round();
        if row.health_percent > 100 || !(0.0..=u32::MAX as f32).contains(&far) {
            return None;
        }
        Some(Self {
            number: row.number,
            kind: AgreementKind::of_number(row.kind)?,
            sides: [Owner::from(a), Owner::from(b)],
            ends: Ends {
                seconds: Some(row.seconds).filter(|value| *value > 0),
                distance_mm: Some(far as u32).filter(|value| *value > 0),
                health_percent: Some(row.health_percent).filter(|value| *value > 0),
            },
        })
    }

    /// The agreement for a WASM module. `is_foreign` says whether another mod made it.
    pub fn row(&self, is_foreign: bool) -> AgreementRow {
        let numbers = self
            .sides
            .map(|side| mod_abi::campaign::Owner::from(side).numbers());
        AgreementRow {
            sides: numbers.map(|(_, which)| which),
            side_kinds: numbers.map(|(kind, _)| kind),
            number: self.number,
            kind: self.kind as u8,
            health_percent: self.ends.health_percent.unwrap_or(0),
            is_foreign: u8::from(is_foreign),
            reserved: 0,
            seconds: self.ends.seconds.unwrap_or(0),
            metres: self.ends.distance_mm.unwrap_or(0) as f32 / 1000.0,
        }
    }
}

impl Ends {
    /// The words why an agreement ended by itself, in the event `relation.agreement.ended`.
    pub const DEATH: &'static str = "death";
    pub const HEALTH: &'static str = "health";
    pub const DISTANCE: &'static str = "distance";
    /// One of the two fighters of a duel is no longer in the same place.
    pub const PLACE: &'static str = "place";
    pub const TIME: &'static str = "time";
    /// A side gave up.
    pub const SURRENDER: &'static str = "surrender";
}

/// A change of what [`Factions`] reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactionRequest {
    /// The fame and the infamy of somebody change.
    Reputation {
        of: Owner,
        faction: InternId,
        fame: i32,
        infamy: i32,
    },
    /// The faction forgets the infamy of somebody.
    Pardon {
        of: Owner,
        faction: InternId,
    },
    Relation {
        factions: [InternId; 2],
        to: i16,
    },
    Join {
        who: SimId,
        faction: InternId,
        rank: i16,
    },
    Rank {
        who: SimId,
        faction: InternId,
        rank: i16,
    },
    Leave {
        who: SimId,
        faction: InternId,
    },
    Start(Agreement),
    End {
        number: u32,
    },
    /// An area saw that the agreement with the number `order` in the campaign is over. No mod
    /// asks for this.
    Stop {
        order: u64,
        reason: &'static str,
        /// The side that lost, when one did: whether it is the second one.
        loser: Option<bool>,
    },
    /// Somebody helped a side of the agreement `order` and joins it. No mod asks for this.
    Help {
        order: u64,
        who: SimId,
        is_second: bool,
    },
    Wanted {
        of: Owner,
        faction: InternId,
        /// `None` when the faction no longer looks for them.
        bounty: Option<u32>,
    },
    Group {
        who: SimId,
        group: u32,
    },
    /// Nobody can hurt anybody near a character, a thing or a craft. With 0 metres that ends.
    SafeZone {
        at: SimId,
        metres: u32,
    },
    /// The story protects a character or a craft, or it no longer does.
    Protect {
        who: SimId,
        on: bool,
    },
    /// Others take a character for a member of a faction. `None` ends it.
    Disguise {
        who: SimId,
        faction: Option<InternId>,
    },
    /// A faction that a mod makes while the game runs.
    Create {
        id: String,
        title: String,
        like: InternId,
    },
    Remove {
        faction: InternId,
    },
}

impl FactionRequest {
    /// The word for the request in the event `change.refused`.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Reputation { .. } => "reputation",
            Self::Pardon { .. } => "pardon",
            Self::Relation { .. } => "relation",
            Self::Join { .. } => "join",
            Self::Rank { .. } => "rank",
            Self::Leave { .. } => "leave",
            Self::Start(_) => "agreement",
            Self::End { .. } | Self::Stop { .. } => "end",
            Self::Wanted { .. } => "wanted",
            Self::Group { .. } => "group",
            Self::Help { .. } => "help",
            Self::SafeZone { .. } => "safe_zone",
            Self::Protect { .. } => "protect",
            Self::Disguise { .. } => "disguise",
            Self::Create { .. } => "create",
            Self::Remove { .. } => "remove",
        }
    }

    /// The character that the request is about.
    pub fn who(&self) -> Option<SimId> {
        let of = |owner: &Owner| match owner {
            Owner::Holder(who) => Some(*who),
            Owner::Character(who) => who.entity(),
            Owner::World | Owner::Group(_) | Owner::Faction(_) => None,
        };
        match self {
            Self::Reputation { of: owner, .. }
            | Self::Pardon { of: owner, .. }
            | Self::Wanted { of: owner, .. } => of(owner),
            Self::Join { who, .. }
            | Self::Rank { who, .. }
            | Self::Leave { who, .. }
            | Self::Group { who, .. }
            | Self::Help { who, .. }
            | Self::SafeZone { at: who, .. }
            | Self::Protect { who, .. }
            | Self::Disguise { who, .. } => Some(*who),
            Self::Start(agreement) => of(&agreement.sides[0]),
            Self::Relation { .. }
            | Self::End { .. }
            | Self::Stop { .. }
            | Self::Create { .. }
            | Self::Remove { .. } => None,
        }
    }
}

/// What a mod can read about factions.
pub trait Factions {
    /// The reputation that counts for `of`. The session's rules decide whether that of a character
    /// belongs to it, to its group or to everybody.
    fn reputation(&self, of: Owner, faction: InternId) -> Reputation;
    /// What two factions think of each other. `None` when one of them does not exist.
    fn relation(&self, a: InternId, b: InternId) -> Option<i16>;
    /// The id of a faction. `None` when it does not exist.
    fn name(&self, faction: InternId) -> Option<String>;
    /// The factions that a character is a member of, by their numbers.
    fn memberships(&self, who: SimId) -> Vec<Membership>;
    /// How `a` stands to `b`. `None` when one of them is not here.
    fn regard(&self, a: SimId, b: SimId) -> Option<Regard>;
    /// Whether an attack of `a` that is meant for `b` does damage. This is another question than
    /// [`regard`](Self::regard), which says who attacks on sight. `None` when one of them is not
    /// here.
    fn may_hurt(&self, a: SimId, b: SimId) -> Option<bool>;
    /// The agreements in which `of` is a side, each with the mod that made it.
    fn agreements(&self, of: Owner) -> Vec<(String, Agreement)>;
    /// The bounty, when the faction looks for `of`.
    fn wanted(&self, of: Owner, faction: InternId) -> Option<u32>;
    /// The group of a character of the players.
    fn group(&self, who: SimId) -> Option<u32>;
}
