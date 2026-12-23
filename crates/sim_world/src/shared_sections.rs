//! Copy-on-write shared section list with mutation-invalidated wire caches (`Seam 7+`).
//!
//! `SharedSections<T>` wraps `Arc<SharedSectionsInner<T>>` so unchanged
//! component and KV sections are shared across ticks with an O(1) `Arc::clone`
//! instead of deep-cloning hundreds of kilobytes on every `SimWorld::snapshot()`.
//!
//! Any mutation through `DerefMut` (or explicit mutators) calls `Arc::make_mut`
//! and clears the cached canonical wire bytes and per-section digests, making
//! stale cache reads structurally impossible.

use std::fmt;
use std::ops::{Deref, DerefMut, Index, IndexMut};
use std::slice::SliceIndex;
use std::sync::{Arc, Mutex, PoisonError};

struct SharedSectionsInner<T> {
    items: Vec<T>,
    encoded: Mutex<Option<Arc<[u8]>>>,
    digests: Mutex<Option<Arc<[[u8; 8]]>>>,
}

impl<T: Clone> Clone for SharedSectionsInner<T> {
    fn clone(&self) -> Self {
        // `Clone` on `SharedSectionsInner` is only invoked by `Arc::make_mut`
        // right before mutating `items`, so always drop cached wire blobs.
        Self {
            items: self.items.clone(),
            encoded: Mutex::new(None),
            digests: Mutex::new(None),
        }
    }
}

/// Copy-on-write shared list of snapshot sections (`ComponentSection` / `KvSection`)
/// carrying optional lazily-populated canonical wire bytes and per-section digests.
pub struct SharedSections<T>(Arc<SharedSectionsInner<T>>);

impl<T> Clone for SharedSections<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Default for SharedSections<T> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<T> SharedSections<T> {
    #[inline]
    pub fn new() -> Self {
        Self(Arc::new(SharedSectionsInner {
            items: Vec::new(),
            encoded: Mutex::new(None),
            digests: Mutex::new(None),
        }))
    }

    #[inline]
    pub fn from_vec(items: Vec<T>) -> Self {
        Self(Arc::new(SharedSectionsInner {
            items,
            encoded: Mutex::new(None),
            digests: Mutex::new(None),
        }))
    }

    /// Constructs a `SharedSections` with pre-populated canonical wire bytes
    /// and/or per-section digests (e.g. assembled from `ModComponentTables::cached_section`).
    #[inline]
    pub fn from_parts(
        items: Vec<T>,
        encoded: Option<Arc<[u8]>>,
        digests: Option<Arc<[[u8; 8]]>>,
    ) -> Self {
        Self(Arc::new(SharedSectionsInner {
            items,
            encoded: Mutex::new(encoded),
            digests: Mutex::new(digests),
        }))
    }

    #[inline]
    pub fn as_slice(&self) -> &[T] {
        self.0.items.as_slice()
    }

    /// Returns the cached canonical wire encoding, computing and caching it on
    /// first demand.
    pub fn encoded_or_init(&self, encode: impl FnOnce(&[T]) -> Arc<[u8]>) -> Arc<[u8]> {
        {
            let guard = self
                .0
                .encoded
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(ref bytes) = *guard {
                return Arc::clone(bytes);
            }
        }
        let bytes = encode(&self.0.items);
        let mut guard = self
            .0
            .encoded
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(ref existing) = *guard {
            return Arc::clone(existing);
        }
        *guard = Some(Arc::clone(&bytes));
        bytes
    }

    /// Returns cached per-section 8-byte digests, computing and caching them on
    /// first demand.
    pub fn digests_or_init(&self, compute: impl FnOnce(&[T]) -> Arc<[[u8; 8]]>) -> Arc<[[u8; 8]]> {
        {
            let guard = self
                .0
                .digests
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(ref d) = *guard {
                return Arc::clone(d);
            }
        }
        let digests = compute(&self.0.items);
        let mut guard = self
            .0
            .digests
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(ref existing) = *guard {
            return Arc::clone(existing);
        }
        *guard = Some(Arc::clone(&digests));
        digests
    }

    /// Returns true if two `SharedSections` point to the exact same backing `Arc`.
    #[inline]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Returns `true` if the canonical encoded wire blob is already populated in cache.
    pub fn has_cached_encoded(&self) -> bool {
        self.0
            .encoded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }
}

impl<T: Clone> SharedSections<T> {
    #[inline]
    fn make_mut_items(&mut self) -> &mut Vec<T> {
        let inner = Arc::make_mut(&mut self.0);
        *inner
            .encoded
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner) = None;
        *inner
            .digests
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner) = None;
        &mut inner.items
    }

    #[inline]
    pub fn as_mut_vec(&mut self) -> &mut Vec<T> {
        self.make_mut_items()
    }

    #[inline]
    pub fn push(&mut self, value: T) {
        self.make_mut_items().push(value);
    }

    #[inline]
    pub fn retain<F: FnMut(&T) -> bool>(&mut self, f: F) {
        self.make_mut_items().retain(f);
    }

    #[inline]
    pub fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        self.make_mut_items().extend(iter);
    }

    #[inline]
    pub fn clear(&mut self) {
        if !self.0.items.is_empty() {
            self.make_mut_items().clear();
        }
    }

    #[inline]
    pub fn to_vec(&self) -> Vec<T> {
        self.0.items.clone()
    }

    #[inline]
    pub fn into_vec(self) -> Vec<T> {
        match Arc::try_unwrap(self.0) {
            Ok(inner) => inner.items,
            Err(arc) => arc.items.clone(),
        }
    }
}

impl<T> Deref for SharedSections<T> {
    type Target = [T];

    #[inline]
    fn deref(&self) -> &[T] {
        self.0.items.as_slice()
    }
}

impl<T: Clone> DerefMut for SharedSections<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [T] {
        self.make_mut_items().as_mut_slice()
    }
}

impl<T, I: SliceIndex<[T]>> Index<I> for SharedSections<T> {
    type Output = I::Output;

    #[inline]
    fn index(&self, index: I) -> &Self::Output {
        &self.0.items[index]
    }
}

impl<T: Clone, I: SliceIndex<[T]>> IndexMut<I> for SharedSections<T> {
    #[inline]
    fn index_mut(&mut self, index: I) -> &mut Self::Output {
        &mut self.make_mut_items()[index]
    }
}

impl<T: PartialEq> PartialEq for SharedSections<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.items == other.0.items
    }
}

impl<T: Eq> Eq for SharedSections<T> {}

impl<T: PartialEq> PartialEq<Vec<T>> for SharedSections<T> {
    #[inline]
    fn eq(&self, other: &Vec<T>) -> bool {
        self.0.items == *other
    }
}

impl<T: PartialEq> PartialEq<[T]> for SharedSections<T> {
    #[inline]
    fn eq(&self, other: &[T]) -> bool {
        self.0.items.as_slice() == other
    }
}

impl<T: fmt::Debug> fmt::Debug for SharedSections<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.items.fmt(f)
    }
}

impl<T> From<Vec<T>> for SharedSections<T> {
    #[inline]
    fn from(items: Vec<T>) -> Self {
        Self::from_vec(items)
    }
}

impl<T> FromIterator<T> for SharedSections<T> {
    #[inline]
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self::from_vec(iter.into_iter().collect())
    }
}

impl<'a, T> IntoIterator for &'a SharedSections<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.0.items.iter()
    }
}

impl<T: Clone> IntoIterator for SharedSections<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.into_vec().into_iter()
    }
}

impl<T> AsRef<[T]> for SharedSections<T> {
    #[inline]
    fn as_ref(&self) -> &[T] {
        self.0.items.as_slice()
    }
}
