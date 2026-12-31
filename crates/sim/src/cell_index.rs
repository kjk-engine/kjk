//! Which cell each entity and each seat is in.
//!
//! Observers in every cell note who comes in and who leaves, so the universe
//! does not have to look at every entity in every tick. A world that is no cell
//! of a universe with several cells has no observers.

use std::collections::BTreeMap;

use bevy_ecs::lifecycle::{Discard, Insert};
use bevy_ecs::observer::On;
use bevy_ecs::prelude::{Component, Entity, Has, Query, ResMut, Resource, World};
use bevy_ecs::query::Allow;
use sim_core::{CellId, SimId};
use sim_world::{Absent, Avatar, Away, Id, Object};

use crate::cell_world::CellWorld;
use crate::input::Seat;
use crate::kept::KeepsQueries as _;

type Cells = BTreeMap<CellId, CellWorld>;

/// The cell of every entity and of every seat in the active cells.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CellIndex {
    pub entities: BTreeMap<SimId, CellId>,
    pub seats: BTreeMap<Seat, CellId>,
}

impl CellIndex {
    /// The index that a look at everybody in `cells` makes.
    pub fn of(cells: &mut Cells) -> Self {
        let mut index = Self::default();
        for (cell, world) in worlds(cells) {
            index.count(cell, world);
        }
        index
    }

    /// Enters who came into the `cells` and who left them since the last call.
    pub fn follow(&mut self, cells: &mut Cells) {
        for (cell, world) in worlds(cells) {
            if let Some(mut noted) = world.get_resource_mut::<Noted>() {
                settle(&mut noted.entities, cell, &mut self.entities);
                settle(&mut noted.seats, cell, &mut self.seats);
            } else {
                watch(world);
                self.forget(cell);
                self.count(cell, world);
            }
        }
    }

    /// Takes out everybody in `cell`, which is no longer active.
    pub fn forget(&mut self, cell: CellId) {
        self.entities.retain(|_, home| *home != cell);
        self.seats.retain(|_, home| *home != cell);
    }

    /// Enters everybody in `cell`. What was noted before is not needed then.
    fn count(&mut self, cell: CellId, world: &mut World) {
        if let Some(mut noted) = world.get_resource_mut::<Noted>() {
            noted.entities.clear();
            noted.seats.clear();
        }
        let mut all = world
            .kept_filtered::<(&Id, Option<&Avatar>, Option<&Absent>, Has<Object>), Allow<Away>>();
        for (id, avatar, absent, object) in all.iter(world) {
            self.entities.insert(id.0, cell);
            let seat = avatar.map(|avatar| &avatar.0);
            let Some(seat) = seat.or(absent.map(|absent| &absent.seat)) else {
                continue;
            };
            // Right after a load, the own character of a player who plays a
            // creature in another cell has not stepped aside yet.
            if object || !self.seats.contains_key(seat) {
                self.seats.insert(*seat, cell);
            }
        }
    }
}

fn worlds(cells: &mut Cells) -> impl Iterator<Item = (CellId, &mut World)> {
    (cells.iter_mut()).map(|(id, cell)| (*id, cell.peek()))
}

/// Who came into a cell (+1) and who left it (-1) since the universe last
/// asked, and the observers that note it.
#[derive(Resource, Default)]
struct Noted {
    entities: Vec<(SimId, i32)>,
    seats: Vec<(Seat, i32)>,
    observers: Vec<Entity>,
}

/// A component by which the index knows an entity or a seat.
trait Known: Component {
    type Key: 'static;
    fn key(&self) -> Self::Key;
    fn notes(noted: &mut Noted) -> &mut Vec<(Self::Key, i32)>;
}

impl Known for Id {
    type Key = SimId;
    fn key(&self) -> SimId {
        self.0
    }
    fn notes(noted: &mut Noted) -> &mut Vec<(SimId, i32)> {
        &mut noted.entities
    }
}

impl Known for Avatar {
    type Key = Seat;
    fn key(&self) -> Seat {
        self.0
    }
    fn notes(noted: &mut Noted) -> &mut Vec<(Seat, i32)> {
        &mut noted.seats
    }
}

/// A player who is away is still where the character is, because the player comes back there.
impl Known for Absent {
    type Key = Seat;
    fn key(&self) -> Seat {
        self.seat
    }
    fn notes(noted: &mut Noted) -> &mut Vec<(Seat, i32)> {
        &mut noted.seats
    }
}

/// Lets observers note who comes into `world` and who leaves it.
fn watch(world: &mut World) {
    world.insert_resource(Noted::default());
    let observers = [
        observe::<Id>(world),
        observe::<Avatar>(world),
        observe::<Absent>(world),
    ]
    .concat();
    world.resource_mut::<Noted>().observers = observers;
}

/// Takes the observers out of `world` again.
pub(crate) fn stop_watching(world: &mut World) {
    let noted = world.remove_resource::<Noted>();
    for observer in noted.into_iter().flat_map(|noted| noted.observers) {
        world.despawn(observer);
    }
}

fn observe<C: Known>(world: &mut World) -> [Entity; 2] {
    fn note<C: Known>(noted: &mut Noted, component: Result<&C, impl Sized>, by: i32) {
        if let Ok(component) = component {
            C::notes(noted).push((component.key(), by));
        }
    }
    type All<'w, 's, C> = Query<'w, 's, &'static C, Allow<Away>>;
    let came = |new: On<Insert<C>>, all: All<C>, mut noted: ResMut<Noted>| {
        note(&mut noted, all.get(new.entity), 1);
    };
    let left = |old: On<Discard<C>>, all: All<C>, mut noted: ResMut<Noted>| {
        note(&mut noted, all.get(old.entity), -1);
    };
    [world.add_observer(came).id(), world.add_observer(left).id()]
}

/// Enters the `notes` of `cell` into `homes`. Only their sum counts, because a
/// seat can get its new body before it loses the old one. Whoever left for
/// another cell keeps that one.
fn settle<K: Ord + Copy>(notes: &mut Vec<(K, i32)>, cell: CellId, homes: &mut BTreeMap<K, CellId>) {
    let mut sums = BTreeMap::new();
    for (key, by) in notes.drain(..) {
        *sums.entry(key).or_insert(0) += by;
    }
    for (key, by) in sums {
        let here = homes.get(&key) == Some(&cell);
        if i32::from(here) + by > 0 {
            homes.insert(key, cell);
        } else if here {
            homes.remove(&key);
        }
    }
}
