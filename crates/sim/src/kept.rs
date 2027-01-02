//! Queries that a world keeps from one tick to the next.
//!
//! [`World::query`] makes a query from nothing each time, and that takes much longer than to read
//! the few entities of a quiet cell. More than half of the time of such a cell went into it. A
//! universe can have hundreds of cells, so the systems that have the whole world ask for a kept
//! query. It finds the same entities as a new one.
//!
//! No query promises an order, neither a new one nor a kept one. The order also changes when a
//! world is loaded from a snapshot. A system whose result depends on the order has to sort by the
//! numbers of the entities (`SimId`).

use std::any::{Any, TypeId};
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, PoisonError};

use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};

// Nobody goes through this map, so its order has no effect on the game.
#[allow(clippy::disallowed_types)]
type Queries = std::collections::HashMap<
    TypeId,
    Option<Box<dyn Any + Send + Sync>>,
    BuildHasherDefault<AsItIs>,
>;
type Shelf = Arc<Mutex<Queries>>;

/// The number of a type is a hash already.
#[derive(Default)]
struct AsItIs(u64);

impl Hasher for AsItIs {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = self.0.rotate_left(8) ^ u64::from(*byte);
        }
    }

    fn write_u64(&mut self, number: u64) {
        self.0 = number;
    }
}

/// The queries that nobody uses at the moment, by their types. They follow from the world and are
/// in no snapshot.
#[derive(Resource, Default)]
pub(crate) struct KeptQueries(Shelf);

/// A query that goes back to its world when it is dropped.
pub(crate) struct Kept<D: QueryData + 'static, F: QueryFilter + 'static> {
    /// It is there until the end.
    query: Option<Box<QueryState<D, F>>>,
    shelf: Shelf,
}

impl<D: QueryData + 'static, F: QueryFilter + 'static> Deref for Kept<D, F> {
    type Target = QueryState<D, F>;

    fn deref(&self) -> &Self::Target {
        self.query.as_deref().expect("it is there until the end")
    }
}

impl<D: QueryData + 'static, F: QueryFilter + 'static> DerefMut for Kept<D, F> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        (self.query.as_deref_mut()).expect("it is there until the end")
    }
}

impl<D: QueryData + 'static, F: QueryFilter + 'static> Drop for Kept<D, F> {
    fn drop(&mut self) {
        let Some(query) = self.query.take() else {
            return;
        };
        let mut shelf = self.shelf.lock().unwrap_or_else(PoisonError::into_inner);
        shelf.insert(TypeId::of::<QueryState<D, F>>(), Some(query));
    }
}

/// [`World::query`] and [`World::query_filtered`] for queries that are kept.
pub(crate) trait KeepsQueries {
    fn kept<D: QueryData + 'static>(&mut self) -> Kept<D, ()> {
        self.kept_filtered()
    }

    /// While somebody uses the same query, this makes another one.
    fn kept_filtered<D: QueryData + 'static, F: QueryFilter + 'static>(&mut self) -> Kept<D, F>;
}

impl KeepsQueries for World {
    fn kept_filtered<D: QueryData + 'static, F: QueryFilter + 'static>(&mut self) -> Kept<D, F> {
        let kept = self.get_resource::<KeptQueries>();
        let kept = kept.map(|kept| Arc::clone(&kept.0));
        let shelf =
            kept.unwrap_or_else(|| Arc::clone(&self.get_resource_or_init::<KeptQueries>().0));
        let had = {
            let mut shelf = shelf.lock().unwrap_or_else(PoisonError::into_inner);
            let place = shelf.get_mut(&TypeId::of::<QueryState<D, F>>());
            place.and_then(Option::take)
        };
        let had = had.and_then(|had| had.downcast::<QueryState<D, F>>().ok());
        let query = had.unwrap_or_else(|| Box::new(self.query_filtered::<D, F>()));
        Kept {
            query: Some(query),
            shelf,
        }
    }
}
