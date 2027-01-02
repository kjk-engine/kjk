//! How characters stand to each other beside the factions of the game: groups of players,
//! agreements such as a duel, factions of mods, fame, infamy and marks.
//!
//! The simulation works [`Allegiances`] out of what the campaign knows
//! (`sim::script::factions`). It has only the characters and the crafts of one area that have more
//! than a faction of the game. `crate::object::relation` asks it. The clients get it as it is, so
//! that a client gives the same answers as the host. An area in which nobody has more than a
//! faction of the game has none.

use std::sync::Arc;

use sim_core::SimId;
use sim_core::campaign::Owner;
use sim_core::faction::{AgreementKind, Regard};

use crate::combat::damage::{Relation, strike_relation};
use crate::combat::sheet::factions;
use crate::object::{Adjustments, Repute, Side, Standing, party_faction, relation};

/// A label that a character has, and that others can be against. The numbers up to 255 are the
/// factions of the game. Each number after them stands for a faction of a mod, for a group of
/// players or for one character. It has its meaning only inside of one [`Allegiances`].
pub type Label = u16;

/// The first label that is no faction of the game.
pub const FIRST_LABEL: Label = 256;

/// The agreements in which somebody is on a side, by their places in [`Allegiances::fights`].
/// Somebody can be on both sides of one. Each agreement is a bit, so two of these sets are compared
/// 64 agreements at a time.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OnSides {
    /// For each 64 agreements those with it on the first and on the second side. The last pair
    /// always has a bit.
    words: Vec<[u64; 2]>,
}

impl OnSides {
    pub fn insert(&mut self, nth: u16, is_second: bool) {
        let at = usize::from(nth / 64);
        if self.words.len() <= at {
            self.words.resize(at + 1, [0; 2]);
        }
        self.words[at][usize::from(is_second)] |= 1 << (nth % 64);
    }

    /// Adds the agreements of `other`.
    pub fn join(&mut self, other: &Self) {
        if self.words.len() < other.words.len() {
            self.words.resize(other.words.len(), [0; 2]);
        }
        for (own, more) in self.words.iter_mut().zip(&other.words) {
            own[0] |= more[0];
            own[1] |= more[1];
        }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// How many there are. One with both sides counts twice.
    pub fn count(&self) -> u32 {
        let words = self.words.iter().flatten();
        words.map(|word| word.count_ones()).sum()
    }

    fn has(&self, nth: u16, is_second: bool) -> bool {
        let word = self.words.get(usize::from(nth / 64));
        word.is_some_and(|word| word[usize::from(is_second)] >> (nth % 64) & 1 != 0)
    }

    /// The agreements by rising number, each with whether it is on the second side. The first side
    /// comes first.
    pub fn iter(&self) -> impl Iterator<Item = (u16, bool)> {
        (0..).zip(&self.words).flat_map(|(at, word)| {
            let mut left = word[0] | word[1];
            std::iter::from_fn(move || {
                let bit = left.trailing_zeros() as u16;
                left &= left.checked_sub(1)?;
                Some(bit)
            })
            .flat_map(move |bit| {
                let sides = [false, true].into_iter();
                let on = sides.filter(move |second| word[usize::from(*second)] >> bit & 1 != 0);
                on.map(move |second| (at * 64 + bit, second))
            })
        })
    }

    /// The agreements in which this one and `other` are on different sides, the newest one first.
    /// With each comes whether this one is on the second side. Somebody on both sides counts for
    /// the second one here.
    fn against(&self, other: &Self) -> impl Iterator<Item = (u16, bool)> {
        let both = self.words.iter().zip(&other.words).enumerate().rev();
        both.flat_map(|(at, (own, other))| {
            let mut left = (own[0] | own[1]) & (other[0] | other[1]) & (own[1] ^ other[1]);
            std::iter::from_fn(move || {
                let bit = left.checked_ilog2()? as u16;
                left ^= 1 << bit;
                Some((at as u16 * 64 + bit, own[1] >> bit & 1 != 0))
            })
        })
    }
}

/// What a character or a craft has beside its faction of the game.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Allegiance {
    pub id: u32,
    /// The group, which counts only for characters of the players.
    pub group: u32,
    pub agreements: OnSides,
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

/// What an agreement makes of its two sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Terms {
    /// They are friends.
    Peace = 0,
    /// They are enemies.
    Fight = 1,
    /// The first side hunts the second one, which may fight back. It counts after the groups.
    Bounty = 2,
    /// They are enemies, and nobody else can help one of them.
    Closed = 3,
}

impl Terms {
    pub const fn of_number(number: u8) -> Option<Self> {
        match number {
            0 => Some(Self::Peace),
            1 => Some(Self::Fight),
            2 => Some(Self::Bounty),
            3 => Some(Self::Closed),
            _ => None,
        }
    }
}

/// A duel or a war that waits until the players of both sides accept it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// The number that the answer has (`Action::AnswerAgreement`).
    pub number: u64,
    pub kind: AgreementKind,
    pub sides: [Owner; 2],
    /// The characters of the players who have not answered yet, by rising number.
    pub waits_for: Vec<u32>,
}

/// See the module documentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allegiances {
    /// By rising number.
    pub people: Vec<Allegiance>,
    /// The agreements, the oldest one first.
    pub fights: Vec<Terms>,
    /// How two players in different groups stand to each other when nothing else says it.
    pub groups: Regard,
    /// The characters of the players who can do damage to others of them, by rising number, each
    /// with those others. It follows from the rest.
    pub rivals: Vec<(u32, Vec<u32>)>,
    /// Those whom nobody can hurt and who can hurt nobody, by rising number. They are in a safe
    /// zone or in a scene, or the story protects them.
    pub safe: Vec<u32>,
    /// Those whom everybody may attack here, by rising number. A faction looks for them, and this
    /// is its territory.
    pub outlaws: Vec<u32>,
    /// The characters who are disguised as a member of a faction of the game, by rising number,
    /// each with that faction.
    pub disguised: Vec<(u32, u8)>,
    /// What native code of the project says about two players in different groups, where it is
    /// something else than `groups`. The smaller number comes first in each pair, and the pairs
    /// are in rising order.
    pub players: Vec<((u32, u32), Regard)>,
    /// The duels and wars that wait for an answer of somebody here, by rising number.
    pub asked: Vec<Question>,
}

impl Default for Allegiances {
    fn default() -> Self {
        Self {
            people: Vec::new(),
            fights: Vec::new(),
            groups: Regard::Friend,
            rivals: Vec::new(),
            safe: Vec::new(),
            outlaws: Vec::new(),
            disguised: Vec::new(),
            players: Vec::new(),
            asked: Vec::new(),
        }
    }
}

/// Whether two short lists by rising number have something in common.
fn meets(mut a: &[Label], mut b: &[Label]) -> bool {
    while let ([one, rest_a @ ..], [other, rest_b @ ..]) = (a, b) {
        match one.cmp(other) {
            std::cmp::Ordering::Less => a = rest_a,
            std::cmp::Ordering::Greater => b = rest_b,
            std::cmp::Ordering::Equal => return true,
        }
    }
    false
}

impl Allegiances {
    fn of(&self, id: u32) -> Option<&Allegiance> {
        let at = self.people.binary_search_by_key(&id, |own| own.id).ok()?;
        Some(&self.people[at])
    }

    /// The group of a character of a player.
    pub fn group(&self, id: u32) -> u32 {
        self.of(id).map_or(0, |own| own.group)
    }

    /// Whether the character or the craft `id` has more than a faction of the game.
    pub fn has(&self, id: u32) -> bool {
        self.of(id).is_some()
    }

    /// The faction of the game that others take `side` for.
    pub fn row(&self, side: Side) -> u8 {
        let known = self.disguised.binary_search_by_key(&side.id, |(id, _)| *id);
        known.map_or_else(|_| party_faction(side), |at| self.disguised[at].1)
    }

    fn terms(&self, nth: u16) -> Option<Terms> {
        self.fights.get(usize::from(nth)).copied()
    }

    /// The bounty of the rule 4 between `own` and `other`: whether `own` is the one who is hunted.
    fn bounty(&self, own: &Allegiance, other: &Allegiance) -> Option<bool> {
        let mut all = own.agreements.against(&other.agreements);
        all.find(|(nth, _)| self.terms(*nth) == Some(Terms::Bounty))
            .map(|(_, is_hunted)| is_hunted)
    }

    /// Whether a rule lets `attacker` attack `victim` although the two are no enemies. The attack
    /// is then no reason to be an enemy of the side of the victim.
    pub fn is_fair(&self, attacker: u32, victim: u32) -> bool {
        self.outlaws.binary_search(&victim).is_ok()
            || (self.of(attacker).zip(self.of(victim)))
                .is_some_and(|(own, other)| self.bounty(own, other).is_some())
    }

    /// Whether the rules of a duel or a war keep `helper` from helping `other`, who is on a side
    /// of it.
    pub fn refuses_help(&self, helper: u32, other: u32) -> bool {
        let none = &Allegiance::default();
        let Some(other) = self.of(other) else {
            return false;
        };
        self.is_outside(self.of(helper).unwrap_or(none), other)
    }

    /// Whether `other` fights in a closed duel or war in which `own` is not on the same side.
    fn is_outside(&self, own: &Allegiance, other: &Allegiance) -> bool {
        (other.agreements.iter()).any(|(nth, is_second)| {
            self.terms(nth) == Some(Terms::Closed) && !own.agreements.has(nth, is_second)
        })
    }

    /// How `a` stands to `b`. `None` when only the factions of the game decide it. `is_enemy`
    /// says whether these factions make them enemies, and `is_friend` whether they make them
    /// friends. The rule 1 is not in it ([`Adjustments::protects`]).
    pub fn relation(
        &self,
        (a, b): (Side, Side),
        is_enemy: impl FnOnce() -> bool,
        is_friend: impl FnOnce() -> bool,
    ) -> Option<Relation> {
        let is_outlaw = |id: u32| self.outlaws.binary_search(&id).is_ok();
        let is_disguised = |id: u32| {
            let known = self.disguised.binary_search_by_key(&id, |(id, _)| *id);
            known.is_ok()
        };
        let is_open = is_outlaw(a.id) || is_outlaw(b.id);
        let (own, other) = (self.of(a.id), self.of(b.id));
        let is_plain = own.is_none() && other.is_none();
        if is_plain && !is_open && !is_disguised(a.id) && !is_disguised(b.id) {
            return None;
        }
        let none = &Allegiance::default();
        let (own, other) = (own.unwrap_or(none), other.unwrap_or(none));
        // The newest agreement that is no bounty decides it.
        let mut bounty = None;
        for (nth, is_hunted) in own.agreements.against(&other.agreements) {
            match self.terms(nth) {
                Some(Terms::Bounty) => bounty = bounty.or(Some(is_hunted)),
                Some(Terms::Fight | Terms::Closed) => return Some(Relation::Hostile),
                Some(Terms::Peace) | None => return Some(Relation::Party),
            }
        }
        let are_players = a.party && b.party;
        if are_players && own.group == other.group {
            return Some(Relation::Party);
        }
        let has = |list: &[Label], who: &Allegiance, side: Side| {
            list.binary_search(&Label::from(self.row(side))).is_ok() || meets(list, &who.is)
        };
        let are_foes = has(&own.foes, other, b) || has(&other.foes, own, a);
        if are_foes || bounty == Some(false) || !are_players && is_enemy() {
            return Some(Relation::Hostile);
        }
        // An attack that the project allows is also a kind of help, for whoever fights the victim.
        let open = || match self.is_outside(own, other) || self.is_outside(other, own) {
            true => Relation::Protected,
            false => Relation::Open,
        };
        if bounty.is_some() || is_open {
            return Some(open());
        }
        let are_friends =
            meets(&own.is, &other.is) || has(&own.friends, other, b) || has(&other.friends, own, a);
        if are_friends || !are_players && is_friend() {
            return Some(Relation::Party);
        }
        if !are_players {
            return Some(Relation::Outsider { aimed: false });
        }
        let pair = (a.id.min(b.id), a.id.max(b.id));
        let known = self.players.binary_search_by_key(&pair, |(pair, _)| *pair);
        Some(match known.map_or(self.groups, |at| self.players[at].1) {
            Regard::Enemy => Relation::Hostile,
            Regard::Friend | Regard::Itself => Relation::Party,
            Regard::Neutral => open(),
        })
    }

    /// Works out who of the `party` can do damage to whom of it.
    pub fn find_rivals(&mut self, standing: impl Fn(Side, Side) -> Relation, party: &[Side]) {
        let is_known = |side: &&Side| self.has(side.id) || !self.outlaws.is_empty();
        if !party.iter().any(|side| is_known(&side)) {
            self.rivals.clear();
            return;
        }
        let rivals = party.iter().map(|own| {
            let hurts = |other: &&Side| {
                let relation = standing(*own, **other);
                matches!(relation, Relation::Hostile | Relation::Open)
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
    /// Whether a safe zone or the story keeps `a` and `b` from hurting each other. A character can
    /// also not hurt itself there.
    #[inline]
    pub fn protects(&self, a: u32, b: u32) -> bool {
        self.allegiances.as_ref().is_some_and(|own| {
            let is_safe = |id: u32| own.safe.binary_search(&id).is_ok();
            is_safe(a) || is_safe(b)
        })
    }

    /// Whether `helper` can heal `other`. The rules of a duel or a war can forbid it.
    #[inline]
    pub fn lets_help(&self, helper: u32, other: u32) -> bool {
        let own = self.allegiances.as_ref();
        helper == other || !own.is_some_and(|own| own.refuses_help(helper, other))
    }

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
        Relation::Outsider { .. } | Relation::Open | Relation::Protected => Regard::Neutral,
        Relation::Hostile => Regard::Enemy,
    }
}

/// Whether an attack of `a` that is meant for `b` does damage without friendly fire. An NPC who
/// is ordered to attack somebody neutral does damage, as in the games. A character of a player
/// does not.
pub fn may_hurt(standing: Option<Standing<'_>>, a: Side, b: Side) -> bool {
    match strike_relation(standing, a, Some(SimId(b.id)), b) {
        Relation::Hostile | Relation::Open => true,
        Relation::Outsider { aimed } => aimed,
        Relation::Itself | Relation::Party | Relation::Protected => false,
    }
}

/// Whether the side `a` attacks the side `b`, by the table of factions of the level and what the
/// campaign changed about it. A level without this table knows only that the hostile factions of
/// the game and the party attack each other.
pub fn attacks(repute: Option<&Repute>, changed: &Adjustments, a: Side, b: Side) -> bool {
    if changed.protects(a.id, b.id) {
        return false;
    }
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
