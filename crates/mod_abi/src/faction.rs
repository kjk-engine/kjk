//! The capability `kjk.faction@1`: factions, their members, fame and infamy, and who fights whom.
//!
//! A faction is a record of the kind `faction`, such as `my_mod:faction/guild`. A mod can also
//! make one while the game runs. The number of a faction is [`crate::campaign::name_number`] of
//! its id.
//!
//! A mod never changes any of it itself. It asks for a change, and the host carries it out after
//! all hooks of the tick or refuses it. A change that happens gives one of the events
//! `faction.reputation.changed`, `faction.rank.changed`, `faction.membership.changed`,
//! `faction.relation.changed`, `faction.disguise.changed`, `relation.agreement.asked`,
//! `relation.agreement.started`, `relation.agreement.ended`, `relation.wanted.changed`,
//! `relation.group.changed`, `relation.safe_zone.changed` and `relation.protected.changed`. A
//! change that is refused gives the event `change.refused`.

use crate::campaign::Owner;

/// The capability that lets a mod read and change factions and who fights whom.
pub const FACTION_CAPABILITY: &str = "kjk.faction@1";
/// The module that the functions of `kjk.faction@1` are imported from.
pub const FACTION_MODULE: &str = "kjk_faction_v1";

/// `faction_reputation(owner_kind, owner, faction) -> fame | infamy << 16`
pub const IMPORT_REPUTATION: &str = "faction_reputation";
/// `faction_relation(faction_a, faction_b, out) -> 0`
pub const IMPORT_RELATION: &str = "faction_relation";
/// `faction_rank(who, faction, out) -> 0`
pub const IMPORT_RANK: &str = "faction_rank";
/// `list_actor_factions(who, out, max_rows) -> rows`
pub const IMPORT_LIST_FACTIONS: &str = "list_actor_factions";
/// `relation_of(a, b) -> regard`
pub const IMPORT_RELATION_OF: &str = "relation_of";
/// `may_hurt(a, b) -> 0 | 1`
pub const IMPORT_MAY_HURT: &str = "may_hurt";
/// `list_agreements(owner_kind, owner, skip, out, max_rows) -> rows`
pub const IMPORT_LIST_AGREEMENTS: &str = "list_agreements";
/// `read_wanted(owner_kind, owner, faction) -> bounty`
pub const IMPORT_READ_WANTED: &str = "read_wanted";
/// `read_group(who) -> group`
pub const IMPORT_READ_GROUP: &str = "read_group";
/// `add_reputation(owner_kind, owner, faction, fame, infamy) -> 0`
pub const IMPORT_ADD_REPUTATION: &str = "add_reputation";
/// `pardon(owner_kind, owner, faction) -> 0`
pub const IMPORT_PARDON: &str = "pardon";
/// `set_faction_relation(faction_a, faction_b, relation) -> 0`
pub const IMPORT_SET_RELATION: &str = "set_faction_relation";
/// `set_faction_rank(who, faction, rank) -> 0`
pub const IMPORT_SET_RANK: &str = "set_faction_rank";
/// `add_faction_membership(who, faction, rank) -> 0`
pub const IMPORT_JOIN: &str = "add_faction_membership";
/// `remove_faction_membership(who, faction) -> 0`
pub const IMPORT_LEAVE: &str = "remove_faction_membership";
/// `start_agreement(agreement) -> 0`
pub const IMPORT_START_AGREEMENT: &str = "start_agreement";
/// `end_agreement(number) -> 0`
pub const IMPORT_END_AGREEMENT: &str = "end_agreement";
/// `set_wanted(owner_kind, owner, faction, bounty) -> 0`
pub const IMPORT_SET_WANTED: &str = "set_wanted";
/// `clear_wanted(owner_kind, owner, faction) -> 0`
pub const IMPORT_CLEAR_WANTED: &str = "clear_wanted";
/// `set_group(who, group) -> 0`
pub const IMPORT_SET_GROUP: &str = "set_group";
/// `set_safe_zone(who, metres) -> 0`
pub const IMPORT_SET_SAFE_ZONE: &str = "set_safe_zone";
/// `set_protected(who, on) -> 0`
pub const IMPORT_SET_PROTECTED: &str = "set_protected";
/// `set_disguise(who, faction) -> 0`
pub const IMPORT_SET_DISGUISE: &str = "set_disguise";
/// `clear_disguise(who) -> 0`
pub const IMPORT_CLEAR_DISGUISE: &str = "clear_disguise";
/// `create_faction(id, id_len, title, title_len, like) -> 0`
pub const IMPORT_CREATE_FACTION: &str = "create_faction";
/// `remove_faction(faction) -> 0`
pub const IMPORT_REMOVE_FACTION: &str = "remove_faction";

/// The highest fame and the highest infamy.
pub const MOST_REPUTATION: u16 = 1000;
/// The best relation of two factions. The worst one is the same number below 0.
pub const MOST_RELATION: i16 = 1000;
/// The most factions that one character can be a member of.
pub const MOST_MEMBERSHIPS: usize = 8;
/// The most agreements that run at the same time.
pub const MOST_AGREEMENTS: usize = 1024;
/// The most factions that mods make while the game runs.
pub const MOST_NEW_FACTIONS: usize = 1024;
/// The most entries of each list that a campaign keeps about factions. The lists are the
/// reputations, the bounties, the relations, the members, the safe zones, the protected characters
/// and the disguises.
pub const MOST_ENTRIES: usize = 16_384;
/// The most bytes of the id and of the title of a faction that a mod makes.
pub const MOST_FACTION_NAME_BYTES: usize = 128;

/// How one character stands to another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Regard {
    /// Both are the same character.
    Itself = 0,
    /// They do not fight.
    Friend = 1,
    /// They leave each other alone. An attack that somebody orders still does damage.
    Neutral = 2,
    /// They attack each other.
    Enemy = 3,
}

impl Regard {
    pub const fn of_number(number: i32) -> Option<Self> {
        match number {
            0 => Some(Self::Itself),
            1 => Some(Self::Friend),
            2 => Some(Self::Neutral),
            3 => Some(Self::Enemy),
            _ => None,
        }
    }
}

/// What two sides agreed on. A truce makes them friends. A bounty lets the first side attack the
/// second one. Each other kind makes them enemies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum AgreementKind {
    Duel = 0,
    War = 1,
    Boarding = 2,
    Hunt = 3,
    Truce = 4,
    /// The contract of a bounty hunter. The first side may attack the second one, which may fight
    /// back. It counts after the groups of players.
    Bounty = 5,
}

impl AgreementKind {
    pub const ALL: [Self; 6] = [
        Self::Duel,
        Self::War,
        Self::Boarding,
        Self::Hunt,
        Self::Truce,
        Self::Bounty,
    ];

    /// The words of the kinds, as events and scripts have them.
    pub const WORDS: [&'static str; 6] = ["duel", "war", "boarding", "hunt", "truce", "bounty"];

    pub fn of_number(number: u8) -> Option<Self> {
        Self::ALL.get(usize::from(number)).copied()
    }

    pub const fn word(self) -> &'static str {
        Self::WORDS[self as usize]
    }

    pub fn of_word(word: &str) -> Option<Self> {
        let at = Self::WORDS.iter().position(|of| *of == word)?;
        Some(Self::ALL[at])
    }
}

/// One faction that a character is a member of, as `list_actor_factions` writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(C)]
pub struct MemberRow {
    pub faction: u64,
    pub rank: i32,
    pub reserved: u32,
}

impl MemberRow {
    pub const BYTES: usize = size_of::<Self>();

    pub fn to_bytes(self) -> [u8; Self::BYTES] {
        let mut out = [0; Self::BYTES];
        out[..8].copy_from_slice(&self.faction.to_le_bytes());
        out[8..12].copy_from_slice(&self.rank.to_le_bytes());
        out
    }
}

/// An agreement, as `start_agreement` reads it and `list_agreements` writes it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[repr(C)]
pub struct AgreementRow {
    /// The two sides. Each is an owner (`crate::campaign::Owner::numbers`) that is no world.
    pub sides: [u64; 2],
    pub side_kinds: [u32; 2],
    /// The mod's own number for the agreement. `end_agreement` and the events have it.
    pub number: u32,
    /// An [`AgreementKind`].
    pub kind: u8,
    /// The agreement ends when a character who is a side has less than this part of its vitality,
    /// from 1 to 100. With 0 there is no such end.
    pub health_percent: u8,
    /// Not 0 when another mod made the agreement. `start_agreement` does not read it.
    pub is_foreign: u8,
    pub reserved: u8,
    /// The agreement ends after this time on the campaign's clock. With 0 there is no such end.
    pub seconds: u32,
    /// The agreement ends when two characters who are the sides are farther from each other. With
    /// 0 there is no such end.
    pub metres: f32,
}

impl AgreementRow {
    pub const BYTES: usize = size_of::<Self>();

    pub fn to_bytes(self) -> [u8; Self::BYTES] {
        let mut out = [0; Self::BYTES];
        out[..8].copy_from_slice(&self.sides[0].to_le_bytes());
        out[8..16].copy_from_slice(&self.sides[1].to_le_bytes());
        out[16..20].copy_from_slice(&self.side_kinds[0].to_le_bytes());
        out[20..24].copy_from_slice(&self.side_kinds[1].to_le_bytes());
        out[24..28].copy_from_slice(&self.number.to_le_bytes());
        out[28..32].copy_from_slice(&[self.kind, self.health_percent, self.is_foreign, 0]);
        out[32..36].copy_from_slice(&self.seconds.to_le_bytes());
        out[36..40].copy_from_slice(&self.metres.to_le_bytes());
        out
    }

    pub fn from_bytes(bytes: &[u8; Self::BYTES]) -> Self {
        let word = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|nth| bytes[at + nth]));
        let long = |at: usize| u64::from(word(at)) | u64::from(word(at + 4)) << 32;
        Self {
            sides: [long(0), long(8)],
            side_kinds: [word(16), word(20)],
            number: word(24),
            kind: bytes[28],
            health_percent: bytes[29],
            is_foreign: bytes[30],
            reserved: 0,
            seconds: word(32),
            metres: f32::from_bits(word(36)),
        }
    }

    /// The two sides as owners. `None` when one of them is no owner.
    pub fn owners(&self) -> Option<[Owner; 2]> {
        let of = |nth: usize| Owner::of_numbers(self.side_kinds[nth], self.sides[nth]);
        Some([of(0)?, of(1)?])
    }
}

/// The functions of `kjk.faction@1`, for a mod to call. An error is one of the `SIM_ERR_*`
/// numbers.
#[cfg(target_arch = "wasm32")]
pub mod faction {
    use super::{AgreementKind, AgreementRow, MemberRow, Regard};
    use crate::campaign::Owner;
    use crate::wasm::SIM_ERR_NOT_FOUND;

    #[link(wasm_import_module = "kjk_faction_v1")]
    unsafe extern "C" {
        fn faction_reputation(kind: u32, which: u64, faction: u64) -> i32;
        fn faction_relation(a: u64, b: u64, out: *mut i32) -> i32;
        fn faction_rank(who: u32, faction: u64, out: *mut i32) -> i32;
        fn list_actor_factions(who: u32, out: *mut MemberRow, rows: u32) -> i32;
        fn relation_of(a: u32, b: u32) -> i32;
        #[link_name = "may_hurt"]
        fn can_hurt(a: u32, b: u32) -> i32;
        fn list_agreements(
            kind: u32,
            which: u64,
            skip: u32,
            out: *mut AgreementRow,
            rows: u32,
        ) -> i32;
        fn read_wanted(kind: u32, which: u64, faction: u64) -> i32;
        fn read_group(who: u32) -> i32;
        fn add_reputation(kind: u32, which: u64, faction: u64, fame: i32, infamy: i32) -> i32;
        #[link_name = "pardon"]
        fn ask_pardon(kind: u32, which: u64, faction: u64) -> i32;
        fn set_faction_relation(a: u64, b: u64, relation: i32) -> i32;
        fn set_faction_rank(who: u32, faction: u64, rank: i32) -> i32;
        fn add_faction_membership(who: u32, faction: u64, rank: i32) -> i32;
        fn remove_faction_membership(who: u32, faction: u64) -> i32;
        fn start_agreement(agreement: *const AgreementRow) -> i32;
        fn end_agreement(number: u32) -> i32;
        #[link_name = "set_wanted"]
        fn ask_wanted(kind: u32, which: u64, faction: u64, bounty: i32) -> i32;
        #[link_name = "clear_wanted"]
        fn ask_unwanted(kind: u32, which: u64, faction: u64) -> i32;
        #[link_name = "set_group"]
        fn ask_group(who: u32, group: u32) -> i32;
        #[link_name = "set_safe_zone"]
        fn ask_safe_zone(who: u32, metres: u32) -> i32;
        #[link_name = "set_protected"]
        fn ask_protected(who: u32, on: u32) -> i32;
        #[link_name = "set_disguise"]
        fn ask_disguise(who: u32, faction: u64) -> i32;
        #[link_name = "clear_disguise"]
        fn ask_no_disguise(who: u32) -> i32;
        #[link_name = "create_faction"]
        fn ask_faction(
            id: *const u8,
            id_len: u32,
            title: *const u8,
            title_len: u32,
            like: u64,
        ) -> i32;
        #[link_name = "remove_faction"]
        fn ask_no_faction(faction: u64) -> i32;
    }

    fn asked(status: i32) -> Result<(), i32> {
        if status < 0 { Err(status) } else { Ok(()) }
    }

    fn maybe(status: i32) -> Result<Option<u32>, i32> {
        match status {
            SIM_ERR_NOT_FOUND => Ok(None),
            error if error < 0 => Err(error),
            value => Ok(Some(value as u32)),
        }
    }

    /// The fame and the infamy of somebody with a faction. The rules of the session decide
    /// whether the reputation of a character belongs to it, to its group or to everybody.
    pub fn reputation(owner: Owner, faction: u64) -> Result<(u16, u16), i32> {
        let (kind, which) = owner.numbers();
        // SAFETY: the host defines the import with this signature.
        let both = unsafe { faction_reputation(kind, which, faction) };
        asked(both)?;
        Ok((both as u16, (both >> 16) as u16))
    }

    /// What two factions think of each other, from -1000 to 1000. `None` when one of them does
    /// not exist.
    pub fn relation(a: u64, b: u64) -> Result<Option<i32>, i32> {
        let mut out = 0;
        // SAFETY: the host defines the import with this signature and writes 4 bytes.
        let found = maybe(unsafe { faction_relation(a, b, &raw mut out) })?;
        Ok(found.map(|_| out))
    }

    /// The rank of a member. `None` when the character is no member.
    pub fn rank(who: u32, faction: u64) -> Result<Option<i32>, i32> {
        let mut out = 0;
        // SAFETY: the host defines the import with this signature and writes 4 bytes.
        let found = maybe(unsafe { faction_rank(who, faction, &raw mut out) })?;
        Ok(found.map(|_| out))
    }

    /// Reads the factions that a character is a member of into `rows`. Gives how many rows it
    /// wrote.
    pub fn of_character(who: u32, rows: &mut [MemberRow]) -> Result<usize, i32> {
        // SAFETY: the host defines the import with this signature and writes at most
        // `rows.len()` rows.
        let status = unsafe { list_actor_factions(who, rows.as_mut_ptr(), rows.len() as u32) };
        asked(status)?;
        Ok(status as usize)
    }

    /// How a character or a vehicle stands to another one. `None` when one of them is not here.
    pub fn regard(a: u32, b: u32) -> Result<Option<Regard>, i32> {
        // SAFETY: the host defines the import with this signature.
        let found = maybe(unsafe { relation_of(a, b) })?;
        Ok(found.and_then(|number| Regard::of_number(number as i32)))
    }

    /// Whether an attack of `a` that is meant for `b` does damage. [`regard`] says who attacks on
    /// sight, which is another question. `None` when one of them is not here.
    pub fn may_hurt(a: u32, b: u32) -> Result<Option<bool>, i32> {
        // SAFETY: the host defines the import with this signature.
        let found = maybe(unsafe { can_hurt(a, b) })?;
        Ok(found.map(|number| number != 0))
    }

    /// Reads the agreements in which `owner` is a side into `rows`, without the first `skip`
    /// ones. Gives how many rows it wrote.
    pub fn agreements(owner: Owner, skip: u32, rows: &mut [AgreementRow]) -> Result<usize, i32> {
        let (kind, which) = owner.numbers();
        // SAFETY: the host defines the import with this signature and writes at most
        // `rows.len()` rows.
        let status =
            unsafe { list_agreements(kind, which, skip, rows.as_mut_ptr(), rows.len() as u32) };
        asked(status)?;
        Ok(status as usize)
    }

    /// The bounty that a faction offers for somebody. `None` when the faction does not look for
    /// them.
    pub fn wanted(owner: Owner, faction: u64) -> Result<Option<u32>, i32> {
        let (kind, which) = owner.numbers();
        // SAFETY: the host defines the import with this signature.
        maybe(unsafe { read_wanted(kind, which, faction) })
    }

    /// The group that a player's character belongs to. `None` for every other character.
    pub fn group(who: u32) -> Result<Option<u32>, i32> {
        // SAFETY: the host defines the import with this signature.
        maybe(unsafe { read_group(who) })
    }

    /// Asks that the fame and the infamy of somebody change by these amounts.
    pub fn add_reputation_of(
        owner: Owner,
        faction: u64,
        fame: i32,
        infamy: i32,
    ) -> Result<(), i32> {
        let (kind, which) = owner.numbers();
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { add_reputation(kind, which, faction, fame, infamy) })
    }

    /// Asks for more fame.
    pub fn add_fame(owner: Owner, faction: u64, amount: i32) -> Result<(), i32> {
        add_reputation_of(owner, faction, amount, 0)
    }

    /// Asks for more infamy.
    pub fn add_infamy(owner: Owner, faction: u64, amount: i32) -> Result<(), i32> {
        add_reputation_of(owner, faction, 0, amount)
    }

    /// Asks that a faction forgets the infamy of somebody. The record of the faction has to allow
    /// it (`can_pardon`).
    pub fn pardon(owner: Owner, faction: u64) -> Result<(), i32> {
        let (kind, which) = owner.numbers();
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { ask_pardon(kind, which, faction) })
    }

    /// Asks that two factions think this of each other, from -1000 to 1000.
    pub fn set_relation(a: u64, b: u64, relation: i32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { set_faction_relation(a, b, relation) })
    }

    /// Asks that a member gets this rank.
    pub fn set_rank(who: u32, faction: u64, rank: i32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { set_faction_rank(who, faction, rank) })
    }

    /// Asks that a character joins a faction with this rank.
    pub fn join(who: u32, faction: u64, rank: i32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { add_faction_membership(who, faction, rank) })
    }

    /// Asks that a character leaves a faction.
    pub fn leave(who: u32, faction: u64) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { remove_faction_membership(who, faction) })
    }

    /// Asks for an agreement of the two sides `a` and `b`. `number` is the mod's own number for
    /// it. `ends` can be `Ends::default()`, and then only [`end`] ends it.
    pub fn start(
        number: u32,
        kind: AgreementKind,
        (a, b): (Owner, Owner),
        ends: Ends,
    ) -> Result<(), i32> {
        let (a, b) = (a.numbers(), b.numbers());
        let row = AgreementRow {
            sides: [a.1, b.1],
            side_kinds: [a.0, b.0],
            number,
            kind: kind as u8,
            health_percent: ends.health_percent,
            seconds: ends.seconds,
            metres: ends.metres,
            ..AgreementRow::default()
        };
        // SAFETY: the host defines the import with this signature and reads one row.
        asked(unsafe { start_agreement(&raw const row) })
    }

    /// When an agreement ends by itself. A 0 stands for no such end.
    #[derive(Debug, Clone, Copy, PartialEq, Default)]
    pub struct Ends {
        /// After this time on the campaign's clock.
        pub seconds: u32,
        /// When the two characters are farther from each other.
        pub metres: f32,
        /// When one of the characters has less than this part of its vitality, from 1 to 100.
        pub health_percent: u8,
    }

    /// Asks that the mod's own agreement with this number ends.
    pub fn end(number: u32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { end_agreement(number) })
    }

    /// Asks that a faction looks for somebody. Its members attack them.
    pub fn set_wanted(owner: Owner, faction: u64, bounty: u32) -> Result<(), i32> {
        let (kind, which) = owner.numbers();
        let bounty = i32::try_from(bounty).unwrap_or(i32::MAX);
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { ask_wanted(kind, which, faction, bounty) })
    }

    /// Asks that a faction no longer looks for somebody.
    pub fn clear_wanted(owner: Owner, faction: u64) -> Result<(), i32> {
        let (kind, which) = owner.numbers();
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { ask_unwanted(kind, which, faction) })
    }

    /// Asks that a player's character belongs to this group. The group 0 is the whole party.
    pub fn set_group(who: u32, group: u32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { ask_group(who, group) })
    }

    /// Asks that nobody can hurt anybody within `metres` of a character, a thing or a craft. With
    /// 0 metres the safe zone ends.
    pub fn set_safe_zone(who: u32, metres: u32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { ask_safe_zone(who, metres) })
    }

    /// Asks that the story protects a character or a craft, or that it no longer does. Nobody can
    /// hurt them, and they can hurt nobody.
    pub fn set_protected(who: u32, on: bool) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { ask_protected(who, u32::from(on)) })
    }

    /// Asks that others take a character for a member of this faction.
    pub fn set_disguise(who: u32, faction: u64) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { ask_disguise(who, faction) })
    }

    /// Asks that the disguise of a character ends.
    pub fn clear_disguise(who: u32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { ask_no_disguise(who) })
    }

    /// Asks for a new faction with the id `my_mod:faction/<name>`. It gets the ranks and the
    /// rules of the faction `like`.
    pub fn create(id: &str, title: &str, like: u64) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature and only reads.
        asked(unsafe {
            ask_faction(
                id.as_ptr(),
                id.len() as u32,
                title.as_ptr(),
                title.len() as u32,
                like,
            )
        })
    }

    /// Asks that a faction that the mod made while the game runs disappears, with everything
    /// that is known about it.
    pub fn remove(faction: u64) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { ask_no_faction(faction) })
    }
}

const _: () = {
    assert!(size_of::<MemberRow>() == 16);
    assert!(size_of::<AgreementRow>() == 40);
};
