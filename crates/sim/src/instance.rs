//! Templates and instances (docs/IMPORT.md, part 2, slice 5). Every object
//! in an area is an instance: a template's facts and what is its own (where
//! it stands, its tag, what its placement changes). Three sources make
//! them, into one table per area:
//! - the module's placements, when the module is first installed, in the
//!   GIT's order (an encounter's additions after), so a placement's number
//!   is also its entity in the level's collision;
//! - scripts, as they run (`CreateObject`, `SpawnAvailableNPC`), from the
//!   level's templates;
//! - the party: its companions, carried into the next module.
//!
//! In a universe of several cells there is a fourth source: characters who come
//! from another cell with their facts (`crate::visitors`).
//!
//! An object's number in the table is what `Kind::Object` names, and
//! numbers are never reused while the area lasts (its stay in the stash
//! included), except for the number of an object that left for another
//! cell. The table is not state of its own: the placements are the level's,
//! what play made is the snapshot's (`Snapshot::spawned`, by template), and
//! the world, a client, a save and a view all build the same table from the
//! two (`Instances::of`), at the cost of looking up what play made.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use crate::module::{ObjectData, ObjectKind};
use crate::snapshot::{EntityState, Kind, SimId, Snapshot, Spawned};
use crate::visitors::{MAX_VISITORS, Visitor, Visitors};
use crate::world::{Level, TemplateSources};

/// Every object of an area, by number (see the module documentation).
#[derive(Debug, Clone, Default)]
pub struct Instances {
    /// The module's placements' facts (the level's): the table's first.
    placed: Arc<[Arc<ObjectData>]>,
    /// What play made after them, in the order made, as a snapshot carries
    /// it, and each one's facts (none for one made from a template the
    /// level lacks: it stands and fights as a commoner, with no hooks, tag
    /// or name).
    /// Both lists are shared, so a copy of a table costs nothing until
    /// one of them makes an instance.
    made: Arc<Vec<Spawned>>,
    made_facts: Arc<Vec<Option<Arc<ObjectData>>>>,
    crossed: Arc<Crossed>,
    /// What `shown` made of `crossed`, until it changes.
    shown: OnceLock<Arc<Visitors>>,
}

/// Who came into the area from another cell, and which objects of its module
/// are in another cell. A world alone has neither.
#[derive(Debug, Clone, Default)]
struct Crossed {
    /// The visitor with each number. `None` stands for a number that is free,
    /// because its visitor has left.
    here: BTreeMap<u32, Option<SimId>>,
    /// The number that waits for each placement that left.
    away: BTreeMap<SimId, u32>,
}

/// How many tables of one level a thread keeps (`Instances::of`). Two cover
/// the snapshots of one frame on either side of an object being made. With
/// visitors each of them has a table without the visitors too.
const KEPT_TABLES: usize = 4;

/// Of how many levels a thread keeps tables. A client that sees other cells
/// through doorways asks for the tables of each of them in every frame.
const KEPT_LEVELS: usize = 3;

thread_local! {
    /// The tables this thread made last, each with the template sources it
    /// was made from (`Level::template_sources`).
    static TABLES: std::cell::RefCell<Vec<(TemplateSources, Instances)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(feature = "probes")]
thread_local! {
    /// How many tables `Instances::of` made on this thread rather than
    /// took from the kept ones, for the probes.
    pub static MADE_TABLES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What stands at a number that nobody has.
fn nobody() -> Spawned {
    Spawned {
        kind: ObjectKind::Creature,
        template: String::new(),
        yaw: 0.0,
        holds: Vec::new(),
    }
}

impl Snapshot {
    /// This snapshot of `level` with `guests` in it, for a view that shows people of another cell
    /// here. `from` is the level and the snapshot that they are in. Their places and directions
    /// have to be those of this cell already. Whoever is here already stays as it is.
    ///
    /// The numbers of objects are different in each cell, so a guest gets a number of this one, as
    /// a character does that comes here.
    pub fn with_guests(
        &self,
        level: &Level,
        from: (&Level, &Snapshot),
        guests: impl IntoIterator<Item = EntityState>,
    ) -> Snapshot {
        let (theirs, mut ours) = (
            Instances::in_snapshot(from.0, from.1),
            Instances::in_snapshot(level, self),
        );
        let mut all = self.clone();
        for mut guest in guests {
            let place = (all.entities).binary_search_by_key(&guest.id, |entity| entity.id);
            let Err(at) = place else {
                continue;
            };
            if let Kind::Object(kind, number) = guest.kind {
                let Some((made, facts)) = theirs.source(number) else {
                    continue;
                };
                guest.kind = Kind::Object(kind, ours.arrive(guest.id, made, facts));
            }
            all.entities.insert(at, guest);
        }
        (all.spawned, all.visitors) = (ours.made.clone(), ours.shown());
        all
    }
}

impl Instances {
    /// `level`'s placements, then `made` (the snapshot's list) from the
    /// level's templates.
    ///
    /// The list grows by every object play makes in the area and never
    /// shrinks, so a visited area's table can hold hundreds (the Ebon
    /// Hawk's scripts make the party and its gizka again on each visit).
    /// The views ask for the table many times a frame. So the thread keeps
    /// the last tables it made, and a table asked for again from the same
    /// level's templates and an equal list is that one, shared.
    pub fn of(level: &Level, made: &[Spawned]) -> Instances {
        let sources = level.template_sources();
        let kept = Instances::kept(|from, table| {
            *from == sources && table.made.as_slice() == made && !table.has_visitors()
        });
        if let Some(table) = kept {
            return table;
        }
        #[cfg(feature = "probes")]
        MADE_TABLES.with(|count| count.set(count.get() + 1));
        let mut instances = Instances {
            placed: level.placed().clone(),
            made: Arc::new(Vec::with_capacity(made.len())),
            made_facts: Arc::new(Vec::with_capacity(made.len())),
            ..Instances::default()
        };
        for spawned in made {
            instances.make(level, spawned.clone());
        }
        instances.keep(sources);
        instances
    }

    /// The table that this thread keeps and `is_it` accepts.
    fn kept(is_it: impl Fn(&TemplateSources, &Instances) -> bool) -> Option<Instances> {
        TABLES.with_borrow(|tables| {
            let found = tables.iter().find(|(from, table)| is_it(from, table));
            found.map(|(_, table)| table.clone())
        })
    }

    /// Keeps this table, which was made from `sources`, for this thread.
    fn keep(&self, sources: TemplateSources) {
        TABLES.with_borrow_mut(|tables| {
            let is_of_level = |(from, _): &(TemplateSources, Instances)| *from == sources;
            if tables.iter().filter(|kept| is_of_level(kept)).count() >= KEPT_TABLES
                && let Some(oldest) = tables.iter().position(is_of_level)
            {
                tables.remove(oldest);
            }
            // The levels for which a table was made last keep theirs.
            let mut levels = vec![sources.clone()];
            for (from, _) in tables.iter().rev() {
                if !levels.contains(from) {
                    levels.push(from.clone());
                }
            }
            levels.truncate(KEPT_LEVELS);
            tables.retain(|(from, _)| levels.contains(from));
            tables.push((sources, self.clone()));
        });
    }

    /// The table of the area `snapshot` is in, made in `level`. It has the facts
    /// of those who came from another cell (`Snapshot::visitors`), because
    /// `level` lacks the templates of another module. Visitors who do not fit
    /// the snapshot are left out.
    pub fn in_snapshot(level: &Level, snapshot: &Snapshot) -> Instances {
        let (list, visitors) = (&snapshot.spawned, &snapshot.visitors);
        if visitors.is_empty() {
            return Instances::without_visitors(level, list);
        }
        let has = |table: &Instances| {
            let shown = table.shown.get();
            shown.is_some_and(|shown| Arc::ptr_eq(shown, visitors))
        };
        let kept = Instances::kept(|from, table| {
            Arc::ptr_eq(&table.made, list) && has(table) && from.are_of(level)
        });
        if let Some(table) = kept {
            return table;
        }
        let Some(mut table) = Instances::with_visitors(level, snapshot, visitors) else {
            return Instances::without_visitors(level, list);
        };
        table.shown = OnceLock::from(visitors.clone());
        table.keep(level.template_sources());
        table
    }

    /// The table of what play made (`Snapshot::spawned`), as if nobody came from
    /// another cell.
    ///
    /// A kept table that holds the snapshot's own list is the table
    /// wanted. The list cannot have changed while both hold it, because a
    /// shared list is copied before anything is added to it. Otherwise the
    /// table is found as `of` finds it. That table then holds the
    /// snapshot's list, so the next snapshot with the same list finds it
    /// at once.
    fn without_visitors(level: &Level, list: &Arc<Vec<Spawned>>) -> Instances {
        let is_of =
            |table: &Instances, list| Arc::ptr_eq(&table.made, list) && !table.has_visitors();
        let kept = Instances::kept(|from, table| is_of(table, list) && from.are_of(level));
        if let Some(table) = kept {
            return table;
        }
        let mut table = Instances::of(level, list);
        let made = std::mem::replace(&mut table.made, list.clone());
        TABLES.with_borrow_mut(|tables| {
            if let Some((_, kept)) = (tables.iter_mut()).find(|(_, kept)| is_of(kept, &made)) {
                kept.made = list.clone();
            }
        });
        table
    }

    /// [`Self::in_snapshot`] with `visitors`, for what keeps them beside the
    /// snapshot. `None` when they are not those of this snapshot.
    pub fn with_visitors(
        level: &Level,
        snapshot: &Snapshot,
        visitors: &Visitors,
    ) -> Option<Instances> {
        let mut table = Instances::without_visitors(level, &snapshot.spawned);
        if visitors.is_empty() {
            return Some(table);
        }
        let mut facts = (*table.made_facts).clone();
        let mut crossed = Crossed::default();
        for visitor in &visitors.here {
            let at = table.made_at(visitor.number)?;
            let kind = table.made[at].kind;
            if (visitor.facts.as_ref()).is_some_and(|facts| facts.kind != kind) {
                return None;
            }
            facts[at] = visitor.facts.clone();
            crossed.here.insert(visitor.number, visitor.who);
        }
        for &(id, number) in &visitors.away {
            table.placed.get(number as usize)?;
            crossed.away.insert(id, number);
        }
        (table.made_facts, table.crossed) = (Arc::new(facts), Arc::new(crossed));
        table.shown = OnceLock::new();
        table.fits(snapshot).then_some(table)
    }

    /// Whether every visitor is in this table once, and every object of
    /// `snapshot` has the number that it has in this table.
    fn fits(&self, snapshot: &Snapshot) -> bool {
        let Crossed { here, away } = &*self.crossed;
        let ids: BTreeSet<SimId> = here.values().flatten().copied().collect();
        let left: BTreeSet<u32> = away.values().copied().collect();
        ids.len() == here.values().flatten().count()
            && left.len() == away.len()
            && snapshot.entities.iter().all(|entity| match entity.kind {
                Kind::Object(_, number) => {
                    let who = here.get(&number);
                    who.is_none_or(|who| *who == Some(entity.id)) && !left.contains(&number)
                }
                _ => true,
            })
    }

    /// Who came from another cell and who left for one.
    pub fn visitors(&self) -> Visitors {
        let Crossed { here, away } = &*self.crossed;
        Visitors {
            here: (here.iter())
                .map(|(&number, &who)| Visitor {
                    number,
                    who,
                    facts: self.facts(number).cloned(),
                })
                .collect(),
            away: away.iter().map(|(&id, &number)| (id, number)).collect(),
        }
    }

    /// `Snapshot::visitors` of the cell with this table. It is the same in
    /// memory until a visitor comes, leaves or is turned.
    pub(crate) fn shown(&self) -> Arc<Visitors> {
        let make = || {
            let mut all = self.visitors();
            all.here.retain(|visitor| visitor.who.is_some());
            all.away.clear();
            Arc::new(all)
        };
        self.shown.get_or_init(make).clone()
    }

    /// Whether somebody came from another cell and has not left yet.
    pub(crate) fn has_visitors(&self) -> bool {
        self.crossed.here.values().any(Option::is_some)
    }

    /// Whether all of these can come in from another cell.
    pub(crate) fn has_room_for(&self, all: &[SimId]) -> bool {
        let Crossed { here, away } = &*self.crossed;
        let free = here.values().filter(|kept| kept.is_none()).count();
        let new = all.iter().filter(|id| !away.contains_key(id)).count();
        here.len() + new <= MAX_VISITORS + free
    }

    /// The object `id`, which has `number`, leaves for another cell. The result
    /// is what it was made from and its facts. The number of a placement waits
    /// for it. Any other number is free from now on.
    pub(crate) fn leave(
        &mut self,
        id: SimId,
        number: u32,
    ) -> Option<(Spawned, Option<Arc<ObjectData>>)> {
        let source = self.source(number)?;
        match self.made_at(number) {
            Some(at) => self.free(at),
            None => {
                Arc::make_mut(&mut self.crossed).away.insert(id, number);
            }
        }
        Some(source)
    }

    /// What the object `number` was made from and its facts.
    pub(crate) fn source(&self, number: u32) -> Option<(Spawned, Option<Arc<ObjectData>>)> {
        if let Some(facts) = self.placed.get(number as usize) {
            let made = Spawned {
                kind: facts.kind,
                template: facts.template.clone(),
                yaw: facts.yaw,
                holds: Vec::new(),
            };
            return Some((made, Some(Arc::clone(facts))));
        }
        let at = self.made_at(number)?;
        Some((self.made[at].clone(), self.made_facts[at].clone()))
    }

    /// The object `id` comes in from another cell. The result is its number
    /// here: the one that waits for it, else the lowest free one, else a new one.
    pub(crate) fn arrive(
        &mut self,
        id: SimId,
        made: Spawned,
        facts: Option<Arc<ObjectData>>,
    ) -> u32 {
        self.shown = OnceLock::new();
        let crossed = Arc::make_mut(&mut self.crossed);
        if let Some(number) = crossed.away.remove(&id) {
            return number;
        }
        let free = crossed.here.iter().find(|(_, who)| who.is_none());
        let next = (self.placed.len() + self.made.len()) as u32;
        let number = free.map_or(next, |(number, _)| *number);
        crossed.here.insert(number, Some(id));
        let all_made = Arc::make_mut(&mut self.made);
        let all_facts = Arc::make_mut(&mut self.made_facts);
        if number == next {
            all_made.push(made);
            all_facts.push(facts);
        } else {
            let at = number as usize - self.placed.len();
            (all_made[at], all_facts[at]) = (made, facts);
        }
        number
    }

    /// The lists of a snapshot (`Snapshot::spawned` and `Snapshot::visitors`) with `guests` of other
    /// cells, by rising number. The numbers between those of the cell and those of the guests are
    /// free.
    pub(crate) fn seeing(
        mut self,
        guests: Vec<crate::seen_cells::Numbered>,
    ) -> (Arc<Vec<Spawned>>, Arc<Visitors>) {
        self.shown = OnceLock::new();
        let made = Arc::make_mut(&mut self.made);
        let facts = Arc::make_mut(&mut self.made_facts);
        let here = &mut Arc::make_mut(&mut self.crossed).here;
        for guest in guests {
            // Somebody who was placed with this level has the facts of the placement.
            let Some(at) = (guest.number as usize).checked_sub(self.placed.len()) else {
                continue;
            };
            if at < made.len() {
                continue;
            }
            made.resize(at, nobody());
            facts.resize(at, None);
            made.push(guest.made);
            facts.push(guest.facts);
            here.insert(guest.number, Some(guest.id));
        }
        (self.made.clone(), self.shown())
    }

    /// Frees the numbers of the visitors who are not among `living`.
    pub(crate) fn free_others(&mut self, living: &BTreeSet<SimId>) {
        let gone = |who: &Option<SimId>| who.is_some_and(|id| !living.contains(&id));
        let all: Vec<usize> = (self.crossed.here.iter())
            .filter(|(_, who)| gone(who))
            .filter_map(|(&number, _)| self.made_at(number))
            .collect();
        for at in all {
            self.free(at);
        }
    }

    /// Nobody has the number at `at` of `made` any more. The free numbers at the
    /// end of the list are cut off.
    fn free(&mut self, at: usize) {
        self.shown = OnceLock::new();
        let made = Arc::make_mut(&mut self.made);
        let facts = Arc::make_mut(&mut self.made_facts);
        let here = &mut Arc::make_mut(&mut self.crossed).here;
        let first = self.placed.len();
        made[at] = nobody();
        facts[at] = None;
        here.insert((first + at) as u32, None);
        while let Some(last) = here.last_entry()
            && last.get().is_none()
            && *last.key() as usize + 1 == first + made.len()
        {
            last.remove();
            made.pop();
            facts.pop();
        }
    }

    /// An instance `made` in play, from `level`'s templates: its number. A
    /// placeable's facts face its way (a creature's turns with its body)
    /// and hold what it was made holding, where that is its own.
    pub fn make(&mut self, level: &Level, made: Spawned) -> u32 {
        let number = (self.placed.len() + self.made.len()) as u32;
        let facts = level
            .template(made.kind, &made.template)
            .map(|facts| match made.kind {
                ObjectKind::Creature => facts,
                _ => Arc::new(ObjectData {
                    yaw: made.yaw,
                    inventory: if made.holds.is_empty() {
                        facts.inventory.clone()
                    } else {
                        crate::world::remains::held(&made.holds)
                    },
                    ..(*facts).clone()
                }),
            });
        Arc::make_mut(&mut self.made).push(made);
        Arc::make_mut(&mut self.made_facts).push(facts);
        number
    }

    /// Updates the bearing (`yaw`, degrees) of a made instance `number`
    /// when a script turns it (`SetFacing`, `SetFacingPoint`).
    pub fn set_yaw(&mut self, number: u32, yaw: f32) {
        let Some(at) = self.made_at(number) else {
            return;
        };
        self.shown = OnceLock::new();
        Arc::make_mut(&mut self.made)[at].yaw = yaw;
        if let Some(facts) = &mut Arc::make_mut(&mut self.made_facts)[at] {
            Arc::make_mut(facts).yaw = yaw;
        }
    }

    /// Instance `number`: its kind and facts.
    fn entry(&self, number: u32) -> Option<(ObjectKind, Option<&Arc<ObjectData>>)> {
        match self.placed.get(number as usize) {
            Some(facts) => Some((facts.kind, Some(facts))),
            None => {
                let at = self.made_at(number)?;
                Some((self.made[at].kind, self.made_facts[at].as_ref()))
            }
        }
    }

    /// Where instance `number` is in `made`, if play made it.
    fn made_at(&self, number: u32) -> Option<usize> {
        let at = (number as usize).checked_sub(self.placed.len())?;
        (at < self.made.len()).then_some(at)
    }

    /// What instance `number` was made from, if play made it: a view loads
    /// these as they come, where the module's own came with its scene.
    pub fn made_from(&self, number: u32) -> Option<&Spawned> {
        Some(&self.made[self.made_at(number)?])
    }

    /// Instance `number`'s facts.
    pub fn get(&self, number: u32) -> Option<&ObjectData> {
        self.facts(number).map(Arc::as_ref)
    }

    /// Instance `number`'s facts, shared (an entity keeps them at hand).
    pub fn facts(&self, number: u32) -> Option<&Arc<ObjectData>> {
        self.entry(number)?.1
    }

    /// Instance `number`'s tag: its facts', else, for one play made from a
    /// template this level lacks (a companion followed in from another
    /// module), the template it was made from, which names it as its tag
    /// does.
    pub fn tag(&self, number: u32) -> Option<&str> {
        match self.get(number) {
            Some(facts) => Some(facts.tag.as_str()),
            None => self.made_from(number).map(|made| made.template.as_str()),
        }
    }

    /// What instance `number` is, if the table has it.
    pub fn kind(&self, number: u32) -> Option<ObjectKind> {
        Some(self.entry(number)?.0)
    }

    /// The facts of the object `entity` is, if it is one.
    pub fn of_entity(&self, entity: &EntityState) -> Option<&ObjectData> {
        match entity.kind {
            Kind::Object(_, number) => self.get(number),
            _ => None,
        }
    }

    /// Every instance with facts, by number.
    pub fn iter(&self) -> impl Iterator<Item = (u32, &ObjectData)> {
        let made = self.made_facts.iter().map(Option::as_ref);
        self.placed
            .iter()
            .map(Some)
            .chain(made)
            .enumerate()
            .filter_map(|(number, facts)| Some((number as u32, facts?.as_ref())))
    }

    /// The module's placements, by number: what comes alive on the module's
    /// first visit (its items, its creatures' spawn scripts).
    pub fn placements(&self) -> impl Iterator<Item = (u32, &ObjectData)> {
        (0..).zip(self.placed.iter().map(Arc::as_ref))
    }

    /// What play made, in the order made (`Snapshot::spawned`).
    pub fn made(&self) -> &[Spawned] {
        &self.made
    }

    pub fn made_shared(&self) -> &Arc<Vec<Spawned>> {
        &self.made
    }

    /// Builds a lightweight template lookup view for extracted combat stages.
    pub(crate) fn to_instance_names(&self) -> sim_world::InstanceNames {
        sim_world::InstanceNames {
            placed_len: self.placed.len(),
            made_templates: self.made.iter().map(|s| s.template.clone()).collect(),
        }
    }
}
