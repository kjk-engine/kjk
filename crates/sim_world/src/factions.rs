//! How characters stand to each other beside the factions of the game: groups of players,
//! agreements such as a duel, factions of mods, fame, infamy and marks.
//!
//! The simulation works [`Allegiances`] out of what the campaign knows
//! (`sim::script::factions`). It has only the characters and the crafts of one area that have more
//! than a faction of the game. `crate::object::relation` asks it. The clients get it as it is, so
//! that a client gives the same answers as the host. An area in which nobody has more than a
//! faction of the game has none.

use std::sync::Arc;

use sim_core::faction::Regard;

use crate::combat::damage::Relation;
use crate::combat::sheet::factions;
use crate::object::{Adjustments, Repute, Side, Standing, party_faction, relation};

/// A label that a character has, and that others can be against. The numbers up to 255 are the
/// factions of the game. Each number after them stands for a faction of a mod, for a group of
/// players or for one character. It has its meaning only inside of one [`Allegiances`].
pub type Label = u16;

/// The first label that is no faction of the game.
pub const FIRST_LABEL: Label = 256;

/// What a character or a craft has beside its faction of the game.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Allegiance {
    pub id: u32,
    /// The group, which counts only for characters of the players.
    pub group: u32,
    /// The agreements by their places in [`Allegiances::fights`], and whether it is on the second
    /// side.
    pub agreements: Vec<(u16, bool)>,
    /// Its own labels.
    pub is: Vec<Label>,
    /// It fights everybody with one of these labels.
    pub foes: Vec<Label>,
    /// It is a friend of everybody with one of these labels.
    pub friends: Vec<Label>,
}

impl Allegiance {
    /// Whether it has nothing that `relation` would not know without it.
    pub fn is_plain(&self) -> bool {
        self.group == 0
            && self.agreements.is_empty()
            && self.is.is_empty()
            && self.foes.is_empty()
            && self.friends.is_empty()
    }
}

/// See the module documentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allegiances {
    /// By rising number.
    pub people: Vec<Allegiance>,
    /// The agreements, the oldest one first: whether the two sides fight each other.
    pub fights: Vec<bool>,
    /// How two players in different groups stand to each other when nothing else says it.
    pub groups: Regard,
    /// The characters of the players who can do damage to others of them, by rising number, each
    /// with those others. It follows from the rest.
    pub rivals: Vec<(u32, Vec<u32>)>,
}

impl Default for Allegiances {
    fn default() -> Self {
        Self {
            people: Vec::new(),
            fights: Vec::new(),
            groups: Regard::Friend,
            rivals: Vec::new(),
        }
    }
}

/// Whether two short lists by rising number have something in common.
fn meets(a: &[Label], b: &[Label]) -> bool {
    let (mut a, mut b) = (a.iter().peekable(), b.iter().peekable());
    while let (Some(one), Some(other)) = (a.peek(), b.peek()) {
        match one.cmp(other) {
            std::cmp::Ordering::Less => drop(a.next()),
            std::cmp::Ordering::Greater => drop(b.next()),
            std::cmp::Ordering::Equal => return true,
        }
    }
    false
}

/// The newest agreement in which `a` and `b` are on different sides.
fn agreed(a: &[(u16, bool)], b: &[(u16, bool)]) -> Option<u16> {
    let (mut a, mut b) = (a.iter().rev().peekable(), b.iter().rev().peekable());
    while let (Some(one), Some(other)) = (a.peek(), b.peek()) {
        match one.0.cmp(&other.0) {
            std::cmp::Ordering::Greater => drop(a.next()),
            std::cmp::Ordering::Less => drop(b.next()),
            std::cmp::Ordering::Equal if one.1 != other.1 => return Some(one.0),
            // A character who is on both sides is an enemy of nobody by that.
            std::cmp::Ordering::Equal => {
                a.next();
                b.next();
            }
        }
    }
    None
}

impl Allegiances {
    fn of(&self, id: u32) -> Option<&Allegiance> {
        let at = self.people.binary_search_by_key(&id, |own| own.id).ok()?;
        Some(&self.people[at])
    }

    /// Whether the character or the craft `id` has more than a faction of the game.
    pub fn has(&self, id: u32) -> bool {
        self.of(id).is_some()
    }

    /// How `a` stands to `b`. `None` when only the factions of the game decide it. `is_enemy`
    /// says whether these factions make them enemies, and `is_friend` whether they make them
    /// friends.
    pub fn relation(
        &self,
        (a, b): (Side, Side),
        is_enemy: impl FnOnce() -> bool,
        is_friend: impl FnOnce() -> bool,
    ) -> Option<Relation> {
        let (own, other) = (self.of(a.id), self.of(b.id));
        if own.is_none() && other.is_none() {
            return None;
        }
        let none = &Allegiance::default();
        let (own, other) = (own.unwrap_or(none), other.unwrap_or(none));
        if let Some(agreed) = agreed(&own.agreements, &other.agreements) {
            return Some(match self.fights.get(usize::from(agreed)) {
                Some(true) => Relation::Hostile,
                _ => Relation::Party,
            });
        }
        let are_players = a.party && b.party;
        if are_players && own.group == other.group {
            return Some(Relation::Party);
        }
        let has = |list: &[Label], who: &Allegiance, side: Side| {
            list.binary_search(&Label::from(party_faction(side)))
                .is_ok()
                || meets(list, &who.is)
        };
        let are_foes = has(&own.foes, other, b) || has(&other.foes, own, a);
        if are_foes || !are_players && is_enemy() {
            return Some(Relation::Hostile);
        }
        let are_friends =
            meets(&own.is, &other.is) || has(&own.friends, other, b) || has(&other.friends, own, a);
        if are_friends || !are_players && is_friend() {
            return Some(Relation::Party);
        }
        Some(match self.groups {
            Regard::Enemy if are_players => Relation::Hostile,
            Regard::Friend | Regard::Itself if are_players => Relation::Party,
            _ => Relation::Outsider { aimed: false },
        })
    }

    /// Works out who of the `party` can do damage to whom of it.
    pub fn find_rivals(&mut self, standing: impl Fn(Side, Side) -> Relation, party: &[Side]) {
        let is_known = |side: &&Side| self.has(side.id);
        if !party.iter().any(|side| is_known(&side)) {
            self.rivals.clear();
            return;
        }
        let rivals = party.iter().map(|own| {
            let hurts = |other: &&Side| {
                let relation = standing(*own, **other);
                !matches!(relation, Relation::Itself | Relation::Party)
            };
            let mut hurt: Vec<u32> = party.iter().filter(hurts).map(|side| side.id).collect();
            hurt.sort_unstable();
            (own.id, hurt)
        });
        let mut rivals: Vec<_> = rivals.filter(|(_, hurt)| !hurt.is_empty()).collect();
        rivals.sort_unstable();
        self.rivals = rivals;
    }
}

impl Adjustments {
    /// Whether members of the party can do damage to each other.
    pub fn splits_party(&self) -> bool {
        let has_rivals = |own: &Arc<Allegiances>| !own.rivals.is_empty();
        !self.boardings.is_empty() || self.allegiances.as_ref().is_some_and(has_rivals)
    }

    /// Whether the members `a` and `b` of the party can do damage to each other.
    pub fn parts(&self, a: u32, b: u32) -> bool {
        let is_rival = |own: &Arc<Allegiances>| {
            let at = own.rivals.binary_search_by_key(&a, |(id, _)| *id);
            at.is_ok_and(|at| own.rivals[at].1.binary_search(&b).is_ok())
        };
        self.boardings.iter().any(|boarding| boarding.parts(a, b))
            || self.allegiances.as_ref().is_some_and(is_rival)
    }

    /// The members of the party who can do damage to others of it, by rising number.
    pub fn parted(&self) -> Vec<u32> {
        let crews = self.boardings.iter().flat_map(|boarding| &boarding.crews);
        let rivals = self.allegiances.iter().flat_map(|own| &own.rivals);
        let mut all: Vec<u32> = crews.flatten().copied().collect();
        all.extend(rivals.map(|(id, _)| *id));
        all.sort_unstable();
        all.dedup();
        all
    }
}

/// How `a` stands to `b`, as a mod reads it.
pub fn regard(standing: Option<Standing<'_>>, a: Side, b: Side) -> Regard {
    match relation(standing, a, b) {
        Relation::Itself => Regard::Itself,
        Relation::Party => Regard::Friend,
        Relation::Outsider { .. } => Regard::Neutral,
        Relation::Hostile => Regard::Enemy,
    }
}

/// Whether the side `a` attacks the side `b`, by the table of factions of the level and what the
/// campaign changed about it. A level without this table knows only that the hostile factions of
/// the game and the party attack each other.
pub fn attacks(repute: Option<&Repute>, changed: &Adjustments, a: Side, b: Side) -> bool {
    let Some(repute) = repute.filter(|repute| !repute.rows.is_empty()) else {
        let hostile = |side: Side| {
            !side.party && [factions::HOSTILE_1, factions::HOSTILE_2].contains(&side.faction)
        };
        let are_enemies = hostile(a) && b.party || a.party && hostile(b);
        let own = changed.allegiances.as_ref();
        let own = own.and_then(|own| own.relation((a, b), || are_enemies, || false));
        return own.map_or(are_enemies, |own| own == Relation::Hostile);
    };
    relation(Some(repute.with(changed)), a, b) == Relation::Hostile
}
