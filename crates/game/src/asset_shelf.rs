//! Where the spawner puts the images, meshes and materials that it makes. On the
//! main thread this is the world's own store (`Assets`). A spawner on another
//! thread puts them on a list ([`Kept`]). Their handles are already those of the
//! world's store, and the main thread moves the assets there later.

use std::collections::HashMap;

use bevy::asset::{Asset, AssetHandleProvider, AssetId, Assets, Handle};

/// A place for assets of one kind.
pub trait Shelf<A: Asset> {
    fn add(&mut self, asset: A) -> Handle<A>;
    /// A handle for an asset that is made later, with [`Shelf::put`].
    fn reserve(&mut self) -> Handle<A>;
    fn put(&mut self, handle: &Handle<A>, asset: A);
    fn get(&self, id: AssetId<A>) -> Option<&A>;
    fn has(&self, id: AssetId<A>) -> bool;
    /// Changes an asset that is here and not lent ([`Kept::lend`]).
    fn change(&mut self, id: AssetId<A>, work: &mut dyn FnMut(&mut A));
    /// Another handle of an asset that is here.
    fn handle_of(&mut self, id: AssetId<A>) -> Option<Handle<A>>;
    /// The bytes on the graphics card of an asset for which [`Shelf::has`] is
    /// true and [`Shelf::get`] finds nothing ([`Kept::lend`]).
    fn lent_bytes(&self, _id: AssetId<A>) -> Option<usize> {
        None
    }
}

impl<A: Asset> Shelf<A> for Assets<A> {
    fn add(&mut self, asset: A) -> Handle<A> {
        Assets::add(self, asset)
    }

    fn reserve(&mut self) -> Handle<A> {
        self.reserve_handle()
    }

    fn put(&mut self, handle: &Handle<A>, asset: A) {
        let _ = self.insert(handle.id(), asset);
    }

    fn get(&self, id: AssetId<A>) -> Option<&A> {
        Assets::get(self, id)
    }

    fn has(&self, id: AssetId<A>) -> bool {
        self.contains(id)
    }

    fn change(&mut self, id: AssetId<A>, work: &mut dyn FnMut(&mut A)) {
        if let Some(mut asset) = self.get_mut(id) {
            work(&mut asset);
        }
    }

    fn handle_of(&mut self, id: AssetId<A>) -> Option<Handle<A>> {
        self.get_strong_handle(id)
    }
}

/// Assets that are not in the world's store yet, in the order in which they were
/// put here.
pub struct Kept<A: Asset> {
    provider: AssetHandleProvider,
    assets: Group<A>,
    places: HashMap<AssetId<A>, usize>,
    /// Handles of assets that the world's store has, and their bytes on the
    /// graphics card.
    lent: HashMap<AssetId<A>, (Handle<A>, usize)>,
    /// Where each group of assets ends ([`Kept::end_group`]).
    ends: Vec<usize>,
}

/// Assets with their handles.
pub type Group<A> = Vec<(Handle<A>, A)>;

impl<A: Asset> Kept<A> {
    /// A list whose handles belong to `store`.
    pub fn of(store: &Assets<A>) -> Kept<A> {
        Kept {
            provider: store.get_handle_provider(),
            assets: Vec::new(),
            places: HashMap::new(),
            lent: HashMap::new(),
            ends: Vec::new(),
        }
    }

    /// Makes an asset of the world's store known here. It takes `bytes` on the
    /// graphics card. [`Shelf::has`], [`Shelf::handle_of`] and
    /// [`Shelf::lent_bytes`] find it, and [`Shelf::get`] does not.
    pub fn lend(&mut self, handle: Handle<A>, bytes: usize) {
        self.lent.insert(handle.id(), (handle, bytes));
    }

    /// Makes one group of the assets that were put here since the last call.
    pub fn end_group(&mut self) {
        self.ends.push(self.assets.len());
    }

    /// The groups of assets, in order.
    pub fn into_groups(self) -> impl Iterator<Item = Group<A>> {
        let mut assets = self.assets.into_iter();
        let mut from = 0;
        self.ends.into_iter().map(move |end| {
            let count = end - std::mem::replace(&mut from, end);
            assets.by_ref().take(count).collect()
        })
    }

    pub fn into_assets(self) -> Group<A> {
        self.assets
    }
}

impl<A: Asset> Shelf<A> for Kept<A> {
    fn add(&mut self, asset: A) -> Handle<A> {
        let handle = self.reserve();
        self.put(&handle, asset);
        handle
    }

    fn reserve(&mut self) -> Handle<A> {
        self.provider.reserve_handle().typed()
    }

    fn put(&mut self, handle: &Handle<A>, asset: A) {
        self.places.insert(handle.id(), self.assets.len());
        self.assets.push((handle.clone(), asset));
    }

    fn get(&self, id: AssetId<A>) -> Option<&A> {
        let place = *self.places.get(&id)?;
        Some(&self.assets[place].1)
    }

    fn has(&self, id: AssetId<A>) -> bool {
        self.places.contains_key(&id) || self.lent.contains_key(&id)
    }

    fn change(&mut self, id: AssetId<A>, work: &mut dyn FnMut(&mut A)) {
        if let Some(&place) = self.places.get(&id) {
            work(&mut self.assets[place].1);
        }
    }

    fn handle_of(&mut self, id: AssetId<A>) -> Option<Handle<A>> {
        match self.places.get(&id) {
            Some(&place) => Some(self.assets[place].0.clone()),
            None => self.lent.get(&id).map(|(handle, _)| handle.clone()),
        }
    }

    fn lent_bytes(&self, id: AssetId<A>) -> Option<usize> {
        self.lent.get(&id).map(|&(_, bytes)| bytes)
    }
}
