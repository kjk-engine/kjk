//! Large parts of the campaign that the cells share until one of them changes something.
//!
//! Every cell has the whole campaign, and a change in one cell goes to all others. A game with 64
//! players can have more than a hundred cells, and the campaign of a long game has thousands of
//! variables. With [`Shared`] all cells read the same map, and only a cell that writes into it
//! makes a copy of its own.

use std::collections::{BTreeMap, BTreeSet, btree_map, btree_set};
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// A list that has a form without anything in it.
pub trait Empty: Clone + Default + 'static {
    const EMPTY: &'static Self;
}

impl<K: Clone + Ord + 'static, V: Clone + 'static> Empty for BTreeMap<K, V> {
    const EMPTY: &'static Self = &BTreeMap::new();
}

impl<V: Clone + Ord + 'static> Empty for BTreeSet<V> {
    const EMPTY: &'static Self = &BTreeSet::new();
}

/// A list that is copied when somebody writes into it while others have it too. It reads and
/// writes like the list itself. A new one needs no memory, because a tick makes many of them.
pub struct Shared<T>(Option<Arc<T>>);

impl<T: Empty + fmt::Debug> fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

impl<T> Default for Shared<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> From<T> for Shared<T> {
    fn from(value: T) -> Self {
        Self(Some(Arc::new(value)))
    }
}

impl<T: Empty> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.as_deref().unwrap_or(T::EMPTY)
    }
}

impl<T: Empty> DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut T {
        Arc::make_mut(self.0.get_or_insert_default())
    }
}

impl<T: Empty + PartialEq> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq::<T>(&**self, &**other) || **self == **other
    }
}

impl<T: Empty + Eq> Eq for Shared<T> {}

impl<A, T: FromIterator<A>> FromIterator<A> for Shared<T> {
    fn from_iter<I: IntoIterator<Item = A>>(all: I) -> Self {
        T::from_iter(all).into()
    }
}

impl<'a, K, V> IntoIterator for &'a Shared<BTreeMap<K, V>>
where
    BTreeMap<K, V>: Empty,
{
    type Item = (&'a K, &'a V);
    type IntoIter = btree_map::Iter<'a, K, V>;

    fn into_iter(self) -> Self::IntoIter {
        (**self).iter()
    }
}

impl<'a, V> IntoIterator for &'a Shared<BTreeSet<V>>
where
    BTreeSet<V>: Empty,
{
    type Item = &'a V;
    type IntoIter = btree_set::Iter<'a, V>;

    fn into_iter(self) -> Self::IntoIter {
        (**self).iter()
    }
}
