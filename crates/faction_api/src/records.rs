//! The records of factions, in the form that a mod writes them.

use std::collections::BTreeMap;

use record_types::{FromRecord, Shape, ShownText, record};

/// The kind in the id of a faction's record (`my_mod:faction/guild`).
pub const FACTION: &str = "faction";

/// The kinds of records that this crate reads, each with its schema.
pub fn schemas() -> [(&'static str, Shape); 1] {
    [(FACTION, FactionRecord::shape())]
}

record! {
    /// A group that characters can be members of, such as a guild, an army or a gang.
    pub struct FactionRecord {
        /// The name that the player reads.
        name: ShownText,
        /// The picture that screens show beside the name.
        icon: Option<String> = None,
        /// Words that mods sort factions by.
        tags: Vec<String> = Vec::new(),
        /// The members attack somebody on sight whose infamy has reached this number, from 1 to
        /// 1000, and is higher than the fame. Without it they never attack somebody for infamy.
        attack_at_infamy: Option<u16> = None,
        /// The members are friends of somebody whose fame has reached this number, from 1 to
        /// 1000.
        friendly_at_fame: Option<u16> = None,
        /// How much infamy the faction forgets in each day on the campaign's clock.
        infamy_decay_per_day: u16 = 0,
        /// Whether a mod can take all infamy with the faction away (`pardon`).
        can_pardon: bool = false,
        /// What the faction thinks of others, by their ids, from -1000 to 1000. At -500 and
        /// below they are enemies. At 500 and above they are friends. When both factions say
        /// something about each other, the lower number counts. A mod can change a relation
        /// while the game runs.
        default_relations: BTreeMap<String, i16> = BTreeMap::new(),
        /// The places that the faction rules. Each is the name of an area, such as `tar_m02aa`,
        /// or the id of a star system. Everybody may attack somebody there whom the faction looks
        /// for.
        territory: Vec<String> = Vec::new(),
        /// The ranks of members, each under its own name.
        ranks: BTreeMap<String, RankRecord> = BTreeMap::new(),
        /// The faction stands for this row of the game's own table of factions
        /// (`repute.2da`). Every character of that row is a member of it.
        game_faction: Option<u8> = None,
    }
}

record! {
    /// A rank of a member.
    pub struct RankRecord {
        /// The number of the rank. A higher rank has a higher number.
        rank: i32,
        /// The title that the player reads.
        title: ShownText,
        /// Nobody with less fame can have the rank.
        min_fame: u16 = 0,
        /// Nobody with more infamy can have the rank.
        max_infamy: Option<u16> = None,
    }
}
