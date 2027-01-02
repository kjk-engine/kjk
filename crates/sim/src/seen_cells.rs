//! The people of other cells in a snapshot that is drawn.
//!
//! A view draws the snapshots of one cell. While it also sees a part of another cell, such as the
//! room behind an open doorway, the people there are put into these snapshots
//! ([`SeenPeople::with`]). Every part of the view then treats them like the people of the cell
//! that is shown. Only a view does this. The snapshots of the sim, of a save and of the network
//! never have them.
//!
//! An object has another number in each cell, so somebody of another cell needs a number here. A
//! view finds the models of a body by this number. So whoever is seen keeps the number for as
//! long as possible ([`SeenPeople`]), also when the cell makes new objects of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use script_ncs::vm::ObjectId;
use sim_core::{Rebase, RigidXform, SimId};
use sim_world::object::{ObjectData, ObjectKind};

use crate::instance::Instances;
use crate::script::dialogue::Conversation;
use crate::snapshot::{EntityState, Kind, Snapshot, Spawned};
use crate::visitors::Visitors;
use crate::world::Level;

/// So many numbers stay free for the objects that the cell itself makes, before those of other
/// cells get theirs.
const FREE: u32 = 64;

/// The number of a conversation of another cell has this bit, because each cell counts its own.
const TALK_ELSEWHERE: u32 = 1 << 31;

/// Another cell of which a part is seen.
#[derive(Clone, Copy)]
pub struct SeenCell<'a> {
    pub level: &'a Level,
    pub snapshot: &'a Arc<Snapshot>,
    /// The way from the places of that cell to those of the one that is shown.
    pub way: RigidXform,
}

/// Somebody of another cell with a number among the objects of the cell that is shown.
#[derive(Clone)]
pub(crate) struct Numbered {
    pub id: SimId,
    pub number: u32,
    pub made: Spawned,
    pub facts: Option<Arc<ObjectData>>,
}

/// The objects of the shown cell with those of other cells, and what they were made from.
struct Table {
    own: (Arc<Vec<Spawned>>, Arc<Visitors>),
    theirs: Vec<(Arc<Vec<Spawned>>, Arc<Visitors>)>,
    /// Each creature of another cell, with that cell and its number there.
    who: Vec<(SimId, usize, u32)>,
    shown: (Arc<Vec<Spawned>>, Arc<Visitors>),
}

impl Table {
    fn is_of(&self, own: &Snapshot, others: &[SeenCell<'_>], who: &[(SimId, usize, u32)]) -> bool {
        let is = |table: &(Arc<Vec<Spawned>>, Arc<Visitors>), snapshot: &Snapshot| {
            Arc::ptr_eq(&table.0, &snapshot.spawned) && Arc::ptr_eq(&table.1, &snapshot.visitors)
        };
        is(&self.own, own)
            && self.who == who
            && self.theirs.len() == others.len()
            && self
                .theirs
                .iter()
                .zip(others)
                .all(|(table, other)| is(table, other.snapshot))
    }
}

/// The people of other cells in the snapshots of one cell, and the numbers that they have there.
#[derive(Default)]
pub struct SeenPeople {
    numbers: BTreeMap<SimId, u32>,
    table: Option<Table>,
    /// The last snapshot of the cell, without those of other cells.
    before: Option<Arc<Snapshot>>,
}

/// Whether `entity` is drawn when it is in another cell. Doors and containers belong to the scene
/// of their cell, which has the models for them.
fn is_shown(entity: &EntityState) -> bool {
    match entity.kind {
        Kind::Avatar(_) | Kind::Wanderer | Kind::Missile => true,
        Kind::Object(kind, _) => kind == ObjectKind::Creature,
        Kind::Craft => false,
    }
}

fn object_number(entity: &EntityState) -> Option<u32> {
    match entity.kind {
        Kind::Object(_, number) => Some(number),
        _ => None,
    }
}

/// Those of `all` that are `wanted`, moved along `way`.
fn moved<'a, T: Clone + Rebase>(
    all: &'a [T],
    way: RigidXform,
    mut wanted: impl FnMut(&T) -> bool + 'a,
) -> impl Iterator<Item = T> + 'a {
    all.iter().filter(move |one| wanted(one)).map(move |one| {
        let mut one = one.clone();
        one.rebase(way);
        one
    })
}

/// The bits of such a number that say which of the seen cells it is.
const TALK_CELL: std::ops::Range<u32> = 24..31;

/// The conversation `talk` of the other cell with the place `at` among those that are seen, as it
/// is heard here. It stops nobody here, and it asks nobody here.
fn heard(mut talk: Conversation, at: usize) -> Conversation {
    talk.id |= TALK_ELSEWHERE | (at as u32) << TALK_CELL.start;
    talk.party = false;
    talk.runs_on = true;
    talk.asking = ObjectId::INVALID;
    talk
}

impl Conversation {
    /// The place of the cell in which it goes on, among those that are seen from the shown one.
    /// None for a conversation of the shown cell.
    pub fn elsewhere(&self) -> Option<usize> {
        let cell = (self.id & !TALK_ELSEWHERE) >> TALK_CELL.start;
        (self.id & TALK_ELSEWHERE != 0).then_some(cell as usize)
    }
}

impl SeenPeople {
    /// The snapshot `own` of `level` with the people of `others`, their weapons and their shots,
    /// all in the places of this cell. Whoever is in two of them is taken from the first one.
    ///
    /// A creature that was placed with this level and has just gone into another cell keeps the
    /// number that it had here.
    pub fn with(
        &mut self,
        (own, level): (&Arc<Snapshot>, &Level),
        others: &[SeenCell<'_>],
    ) -> Snapshot {
        let mut there: BTreeSet<SimId> = own.entities.iter().map(|entity| entity.id).collect();
        there.extend(own.departing.iter().map(|going| going.entity.id));
        let (mut people, mut departing) = (Vec::new(), Vec::new());
        let mut who = Vec::new();
        let mut all = Snapshot::clone(own);
        for (at, other) in others.iter().enumerate() {
            let SeenCell {
                level,
                snapshot,
                way,
            } = other;
            let mut is_new = |entity: &EntityState| {
                let is_new = is_shown(entity) && there.insert(entity.id);
                if is_new && let Some(number) = object_number(entity) {
                    who.push((entity.id, at, number));
                }
                is_new
            };
            people.extend(moved(&snapshot.entities, *way, &mut is_new));
            departing.extend(moved(&snapshot.departing, *way, |going| {
                is_new(&going.entity)
            }));
            let has_own = |seat| own.remotes.iter().any(|remote| remote.seat == seat);
            all.remotes.extend(moved(&snapshot.remotes, *way, |remote| {
                !has_own(remote.seat)
            }));
            all.force_leaps
                .extend(moved(&snapshot.force_leaps, *way, |_| true));
            all.combat_exchanges
                .extend(snapshot.combat_exchanges.iter().cloned());
            let is_own = |id: ObjectId| own.get(SimId(id.0)).is_some();
            let talks = snapshot.talk.conversations.iter();
            let talks = talks.filter(|talk| !is_own(talk.speaker));
            (all.talk.conversations).extend(talks.map(|talk| heard(talk.clone(), at)));
            all.talk.elsewhere.0.push(level.scripts().cloned());
            let barks = snapshot.talk.barks.iter();
            (all.talk.barks).extend(barks.filter(|bark| !is_own(bark.who)).cloned());
        }
        all.remotes.sort_by_key(|remote| remote.seat);
        who.sort_unstable();
        if !who.is_empty() {
            let is_known = |table: &Table| table.is_of(own, others, &who);
            if !self.table.as_ref().is_some_and(is_known) {
                self.table = Some(self.number((own, level), others, who));
            }
            if let Some(table) = &self.table {
                (all.spawned, all.visitors) = table.shown.clone();
            }
            let going = departing.iter_mut().map(|going| &mut going.entity);
            for entity in people.iter_mut().chain(going) {
                if let Kind::Object(kind, _) = entity.kind
                    && let Some(number) = self.numbers.get(&entity.id)
                {
                    entity.kind = Kind::Object(kind, *number);
                }
            }
        }
        all.entities.extend(people);
        all.entities.sort_by_key(|entity| entity.id);
        all.departing.extend(departing);
        all.departing.sort_by_key(|going| going.entity.id);
        let is_later = |before: &Arc<Snapshot>| own.tick > before.tick;
        if self.before.as_ref().is_none_or(is_later) {
            self.before = Some(Arc::clone(own));
        }
        all
    }

    /// Finds a number for everybody in `who` and makes the table.
    fn number(
        &mut self,
        (own, level): (&Snapshot, &Level),
        others: &[SeenCell<'_>],
        who: Vec<(SimId, usize, u32)>,
    ) -> Table {
        let ours = Instances::in_snapshot(level, own);
        let placed = level.placed().len() as u32;
        let count = placed + ours.made().len() as u32;
        let is_free = |number: &u32| *number < placed || *number >= count;
        self.numbers.retain(|_, number| is_free(number));
        // Those who left the view keep their number until the list is long.
        if self.numbers.len() > who.len() + FREE as usize {
            let seen = |id: &SimId| who.binary_search_by_key(id, |(id, ..)| *id).is_ok();
            self.numbers.retain(|id, _| seen(id));
        }
        let mut taken: BTreeSet<u32> = self.numbers.values().copied().collect();
        let mut next = count + FREE;
        for (id, ..) in &who {
            if self.numbers.contains_key(id) {
                continue;
            }
            let was = (self.before.as_ref()).and_then(|before| object_number(before.get(*id)?));
            let number = match was.filter(|number| *number < placed) {
                Some(number) => number,
                None => {
                    while taken.contains(&next) {
                        next += 1;
                    }
                    next
                }
            };
            taken.insert(number);
            self.numbers.insert(*id, number);
        }
        let mut guests: Vec<Numbered> = Vec::with_capacity(who.len());
        for (at, other) in others.iter().enumerate() {
            let theirs = Instances::in_snapshot(other.level, other.snapshot);
            guests.extend(who.iter().filter(|(_, cell, _)| *cell == at).filter_map(
                |(id, _, number)| {
                    let (made, facts) = theirs.source(*number)?;
                    Some(Numbered {
                        id: *id,
                        number: *self.numbers.get(id)?,
                        made,
                        facts,
                    })
                },
            ));
        }
        guests.sort_by_key(|guest| guest.number);
        Table {
            own: (own.spawned.clone(), own.visitors.clone()),
            theirs: (others.iter())
                .map(|other| {
                    (
                        other.snapshot.spawned.clone(),
                        other.snapshot.visitors.clone(),
                    )
                })
                .collect(),
            who,
            shown: ours.seeing(guests),
        }
    }

    /// The number that `id` has while it is seen from another cell.
    pub fn number_of(&self, id: SimId) -> Option<u32> {
        self.numbers.get(&id).copied()
    }
}
