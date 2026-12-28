//! Synced and authority-only mod components attached to entities (Phase 2B.3).
//!
//! Each registered component is stored as one sparse table of `(SimId, Vec<u8>)`
//! rows sorted by ascending `SimId`. Entities without a row take no bytes.
//!
//! On the wire and in snapshots, non-empty tables are encoded as self-delimiting
//! `ComponentSection`s, each carrying its own 8-byte BLAKE3 digest over its row
//! payload so desync reports can name the exact mod and component.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use bevy_ecs::prelude::Resource;
use sim_core::SimId;
use sim_core::hooks::{
    CompRowRef, CompWrite, ComponentDescriptor, ComponentLifetime, ComponentRowMut, ComponentSize,
    ComponentSync, EntityKind, EntityKinds,
};

use sim_core::wire::Writer;

use crate::shared_sections::SharedSections;
use crate::step::NextId;

/// One component's rows in a snapshot or stashed module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentSection {
    pub mod_id: String,
    pub component_id: String,
    pub size: ComponentSize,
    /// Rows sorted in strictly ascending `SimId` order.
    pub rows: Vec<(SimId, Vec<u8>)>,
}

/// Arc-cached canonical encoding and 8-byte BLAKE3 row digest for one non-empty
/// component table (PR 4.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedSection {
    pub mod_id: String,
    pub component_id: String,
    pub size: ComponentSize,
    /// Encoded section bytes: `(mod_id, component_id, size, digest[8], row_count, rows)`.
    pub bytes: Arc<[u8]>,
    /// 8-byte BLAKE3 digest over `(row_count, rows)`.
    pub digest: [u8; 8],
}

impl EncodedSection {
    /// Encodes `rows` for `(mod_id, component_id, size)` once, computing its
    /// canonical bytes and 8-byte BLAKE3 row digest.
    pub fn encode_raw(
        mod_id: &str,
        component_id: &str,
        size: ComponentSize,
        rows: &[(SimId, Vec<u8>)],
    ) -> Self {
        let rows_bytes = encode_rows(size, rows);
        let full = blake3::hash(&rows_bytes);
        let mut digest = [0u8; 8];
        digest.copy_from_slice(&full.as_bytes()[..8]);
        let mut out = Writer::default();
        out.string(mod_id);
        out.string(component_id);
        encode_size(size, &mut out);
        out.bytes(&digest);
        out.bytes(&rows_bytes);
        Self {
            mod_id: mod_id.to_string(),
            component_id: component_id.to_string(),
            size,
            bytes: Arc::from(out.0),
            digest,
        }
    }

    /// Encodes a [`ComponentSection`] into an [`EncodedSection`].
    pub fn encode(section: &ComponentSection) -> Self {
        Self::encode_raw(
            &section.mod_id,
            &section.component_id,
            section.size,
            &section.rows,
        )
    }
}

pub fn encode_size(size: ComponentSize, out: &mut Writer) {
    match size {
        ComponentSize::Fixed(n) => {
            out.u8(0);
            out.u16(n);
        }
        ComponentSize::Variable(n) => {
            out.u8(1);
            out.u16(n);
        }
    }
}

pub fn encode_rows(size: ComponentSize, rows: &[(SimId, Vec<u8>)]) -> Vec<u8> {
    let mut buf = Writer::default();
    buf.u32(u32::try_from(rows.len()).expect("fewer than 2^32 component rows"));
    for (id, bytes) in rows {
        buf.u32(id.0);
        match size {
            ComponentSize::Fixed(n) => {
                debug_assert_eq!(bytes.len(), usize::from(n));
                buf.bytes(bytes);
            }
            ComponentSize::Variable(max) => {
                debug_assert!(bytes.len() <= usize::from(max));
                buf.u16(u16::try_from(bytes.len()).expect("component row fits u16"));
                buf.bytes(bytes);
            }
        }
    }
    buf.0
}

type CachedSectionSlot = Option<(u64, Arc<EncodedSection>)>;
type CachedSharedSlot = Option<(u64, SharedSections<ComponentSection>)>;

#[derive(Default, Debug)]
struct SectionCacheInner {
    per_table: Vec<CachedSectionSlot>,
    all_peers: CachedSharedSlot,
    authority: CachedSharedSlot,
}

/// Interior-mutable cache of per-table `Arc<EncodedSection>` entries and
/// combined `SharedSections<ComponentSection>` snapshots keyed by monotonic
/// generation counters (`ModComponentTables::generations`, `all_peers_gen`,
/// `authority_gen`).
#[derive(Default, Debug)]
struct SectionCache(Mutex<SectionCacheInner>);

impl Clone for SectionCache {
    fn clone(&self) -> Self {
        let guard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Self(Mutex::new(SectionCacheInner {
            per_table: guard.per_table.clone(),
            all_peers: guard.all_peers.clone(),
            authority: guard.authority.clone(),
        }))
    }
}

/// What the entities of the cell are. Only tables that do not take every kind of entity need it.
#[derive(Clone, Debug, Default)]
struct KnownEntities {
    /// Sorted by id.
    kinds: Vec<(SimId, EntityKind)>,
    /// The number that the next new entity had when the list was made.
    next: Option<NextId>,
}

/// Per-world ECS resource holding every registered mod component's sparse table.
#[derive(Resource, Default, Clone, Debug)]
pub struct ModComponentTables {
    descriptors: Vec<ComponentDescriptor>,
    /// Lifetime of each table (aligned 1:1 with `descriptors`; default `Entity`).
    lifetimes: Vec<ComponentLifetime>,
    /// The entities that each table takes (aligned 1:1 with `descriptors`).
    kinds: Vec<EntityKinds>,
    known: KnownEntities,
    /// One sorted `(SimId, Vec<u8>)` table per descriptor.
    tables: Vec<Vec<(SimId, Vec<u8>)>>,
    /// Per-table generation counter incremented only when row bytes actually change.
    generations: Vec<u64>,
    /// Monotonic generation bumped whenever any `AllPeers` table changes.
    all_peers_gen: u64,
    /// Monotonic generation bumped whenever any `AuthorityOnly` table changes.
    authority_gen: u64,
    /// Lazily populated per-table `EncodedSection` and combined `SharedSections` cache.
    cache: SectionCache,
    /// The rows of synced tables that changed since [`Self::take_changed`], each with its table.
    /// A row that changed twice is in it twice. `None` until somebody asks.
    changed: Option<Vec<(usize, SimId)>>,
}

impl ModComponentTables {
    pub fn new(descriptors: Vec<ComponentDescriptor>) -> Self {
        let len = descriptors.len();
        Self {
            descriptors,
            lifetimes: vec![ComponentLifetime::Entity; len],
            kinds: vec![EntityKinds::ALL; len],
            known: KnownEntities::default(),
            tables: vec![Vec::new(); len],
            generations: vec![0; len],
            all_peers_gen: 0,
            authority_gen: 0,
            cache: SectionCache(Mutex::new(SectionCacheInner {
                per_table: vec![None; len],
                all_peers: None,
                authority: None,
            })),
            changed: None,
        }
    }

    /// Fills `into` with the rows of synced tables that changed since the last call, each with
    /// its table. The tables note them only after the first call, so a world in which nobody
    /// asks keeps no list.
    pub fn take_changed(&mut self, into: &mut Vec<(usize, SimId)>) {
        into.clear();
        std::mem::swap(self.changed.get_or_insert_with(Vec::new), into);
    }

    fn note(&mut self, table_idx: usize, entity: SimId) {
        let Some(changed) = &mut self.changed else {
            return;
        };
        let of = self.descriptors.get(table_idx);
        if of.is_some_and(|of| of.sync == ComponentSync::AllPeers) {
            changed.push((table_idx, entity));
        }
    }

    #[inline]
    pub fn descriptors(&self) -> &[ComponentDescriptor] {
        &self.descriptors
    }

    /// Updates the per-table lifetimes from `(mod_index, local_index) -> lifetime`.
    pub fn set_lifetimes(&mut self, map: &BTreeMap<(u32, u16), ComponentLifetime>) {
        self.lifetimes = self
            .descriptors
            .iter()
            .map(|d| {
                map.get(&(d.mod_index, d.local_index))
                    .copied()
                    .unwrap_or(ComponentLifetime::Entity)
            })
            .collect();
    }

    /// Says which entities each table takes, from `(mod_index, local_index) -> kinds`.
    pub fn set_kinds(&mut self, map: &BTreeMap<(u32, u16), EntityKinds>) {
        let kinds_of = |table: &ComponentDescriptor| {
            let kinds = map.get(&(table.mod_index, table.local_index));
            kinds.copied().unwrap_or(EntityKinds::ALL)
        };
        self.kinds = self.descriptors.iter().map(kinds_of).collect();
        self.known = KnownEntities::default();
    }

    /// Whether a table takes only some kinds of entities.
    pub fn asks_for_kinds(&self) -> bool {
        self.kinds.iter().any(|kinds| !kinds.is_all())
    }

    /// Whether entities were made since [`Self::learn_kinds`], so that it has to be called again.
    pub fn knows_all_before(&self, next: NextId) -> bool {
        self.known.next == Some(next)
    }

    /// Takes the kinds of all entities of the cell, sorted by id. `next` is the number that the
    /// next new entity gets.
    pub fn learn_kinds(&mut self, next: NextId, kinds: Vec<(SimId, EntityKind)>) {
        self.known = KnownEntities {
            kinds,
            next: Some(next),
        };
    }

    fn kind_of(&self, entity: SimId) -> Option<EntityKind> {
        let known = &self.known.kinds;
        let at = known.binary_search_by_key(&entity, |(id, _)| *id).ok()?;
        Some(known[at].1)
    }

    /// Whether `entity` can have a row in table `table_idx`. An entity that was made in this step
    /// is not known yet. It can have one until the step ends.
    pub fn takes(&self, table_idx: usize, entity: SimId) -> bool {
        let Some(kinds) = self.kinds.get(table_idx) else {
            return false;
        };
        kinds.is_all() || self.kind_of(entity).is_none_or(|kind| kinds.has(kind))
    }

    /// Whether a table that takes only some kinds of entities has a row of an unknown entity.
    /// Rows that last the whole game can belong to somebody in another cell, so they do not count.
    pub fn has_unknown_rows(&self) -> bool {
        let mut tables = self.kinds.iter().zip(&self.lifetimes).zip(&self.tables);
        tables.any(|((kinds, lifetime), rows)| {
            !kinds.is_all()
                && *lifetime != ComponentLifetime::Game
                && rows.iter().any(|(id, _)| self.kind_of(*id).is_none())
        })
    }

    /// Removes the rows of entities that their tables do not take. It gives the table, the
    /// entity and its kind for each of them.
    pub fn drop_misplaced(&mut self) -> Vec<(usize, SimId, EntityKind)> {
        let mut dropped = Vec::new();
        for (table, kinds) in self.kinds.iter().enumerate() {
            if kinds.is_all() {
                continue;
            }
            let rows = self.tables[table].iter();
            dropped.extend(rows.filter_map(|(id, _)| {
                let kind = self.kind_of(*id).filter(|kind| !kinds.has(*kind))?;
                Some((table, *id, kind))
            }));
        }
        for (table, entity, _) in &dropped {
            self.remove(*table, *entity);
        }
        dropped
    }

    /// Lifetime of `table_idx` (`Entity` if out of bounds).
    pub fn lifetime(&self, table_idx: usize) -> ComponentLifetime {
        self.lifetimes
            .get(table_idx)
            .copied()
            .unwrap_or(ComponentLifetime::Entity)
    }

    /// Lifetime of `(mod_id, component_id)`, defaulting to `Entity`.
    pub fn lifetime_by_key(&self, mod_id: &str, component_id: &str) -> ComponentLifetime {
        self.descriptors
            .iter()
            .position(|d| d.mod_id == mod_id && d.component_id == component_id)
            .map_or(ComponentLifetime::Entity, |idx| self.lifetime(idx))
    }

    /// Drops every row of every component declared with `lifetime = "area"`
    /// (area change and `SimWorld::after_save_load`, Phase F).
    pub fn drop_area_rows(&mut self) {
        for idx in 0..self.tables.len() {
            if self.lifetime(idx) == ComponentLifetime::Area && !self.tables[idx].is_empty() {
                self.tables[idx].clear();
                self.bump_gen(idx);
            }
        }
    }

    /// Drops the rows of `who` that [`Self::drop_area_rows`] would drop.
    pub fn drop_area_rows_of(&mut self, who: &BTreeSet<SimId>) {
        for idx in 0..self.tables.len() {
            if self.lifetime(idx) == ComponentLifetime::Area {
                for entity in who {
                    self.remove(idx, *entity);
                }
            }
        }
    }

    /// Monotonic generation counter for `table_idx` (increments only on actual mutations).
    pub fn generation(&self, table_idx: usize) -> u64 {
        self.generations.get(table_idx).copied().unwrap_or(0)
    }

    /// Monotonic generation counter for all `AllPeers` tables combined.
    #[inline]
    pub fn all_peers_generation(&self) -> u64 {
        self.all_peers_gen
    }

    /// Monotonic generation counter for all `AuthorityOnly` tables combined.
    #[inline]
    pub fn authority_generation(&self) -> u64 {
        self.authority_gen
    }

    /// Test helper for verifying `u64` generation wrap-around cache invalidation (`M5`).
    #[doc(hidden)]
    pub fn set_generations_for_test(&mut self, table_idx: usize, table_gen: u64, sync_gen: u64) {
        if let Some(g) = self.generations.get_mut(table_idx) {
            *g = table_gen;
        }
        if let Some(desc) = self.descriptors.get(table_idx) {
            match desc.sync {
                ComponentSync::AllPeers => self.all_peers_gen = sync_gen,
                ComponentSync::AuthorityOnly => self.authority_gen = sync_gen,
            }
        }
        let mut cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = cache.per_table.get_mut(table_idx) {
            *slot = None;
        }
        cache.all_peers = None;
        cache.authority = None;
    }

    #[inline]
    fn bump_gen(&mut self, table_idx: usize) {
        let mut clear_table = false;
        if let Some(g) = self.generations.get_mut(table_idx) {
            *g = g.wrapping_add(1);
            clear_table = *g == 0;
        }
        let sync = self.descriptors.get(table_idx).map(|d| d.sync);
        let mut clear_all = false;
        let mut clear_auth = false;
        match sync {
            Some(ComponentSync::AllPeers) => {
                self.all_peers_gen = self.all_peers_gen.wrapping_add(1);
                clear_all = self.all_peers_gen == 0;
            }
            Some(ComponentSync::AuthorityOnly) => {
                self.authority_gen = self.authority_gen.wrapping_add(1);
                clear_auth = self.authority_gen == 0;
            }
            None => {}
        }
        if clear_table || clear_all || clear_auth {
            let mut cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
            if clear_table && let Some(slot) = cache.per_table.get_mut(table_idx) {
                *slot = None;
            }
            if clear_all {
                cache.all_peers = None;
            }
            if clear_auth {
                cache.authority = None;
            }
        }
    }

    /// Returns the Arc-cached [`EncodedSection`] for `table_idx` (or `None` when
    /// the table is empty). Re-encodes and re-hashes only when `generations[table_idx]`
    /// has advanced since the last call.
    pub fn cached_section(&self, table_idx: usize) -> Option<Arc<EncodedSection>> {
        let desc = self.descriptors.get(table_idx)?;
        let rows = self.tables.get(table_idx)?;
        if rows.is_empty() {
            return None;
        }
        let generation = self.generations[table_idx];
        let mut cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
        if cache.per_table.len() < self.tables.len() {
            cache.per_table.resize(self.tables.len(), None);
        }
        if let Some((cached_gen, ref sec)) = cache.per_table[table_idx]
            && cached_gen == generation
        {
            return Some(Arc::clone(sec));
        }
        let encoded = Arc::new(EncodedSection::encode_raw(
            &desc.mod_id,
            &desc.component_id,
            desc.size,
            rows,
        ));
        cache.per_table[table_idx] = Some((generation, Arc::clone(&encoded)));
        Some(encoded)
    }

    /// Replaces the descriptor list, preserving rows for any component whose
    /// `(mod_id, component_id, size, sync)` still matches.
    pub fn set_descriptors(&mut self, descriptors: Vec<ComponentDescriptor>) {
        if self.descriptors == descriptors {
            return;
        }
        let len = descriptors.len();
        let mut new_tables = vec![Vec::new(); len];
        let mut new_gens = vec![0u64; len];
        for (old_desc, old_rows) in self.descriptors.drain(..).zip(self.tables.drain(..)) {
            if old_rows.is_empty() {
                continue;
            }
            if let Some(idx) = descriptors.iter().position(|d| {
                d.mod_id == old_desc.mod_id
                    && d.component_id == old_desc.component_id
                    && d.size == old_desc.size
                    && d.sync == old_desc.sync
            }) {
                new_tables[idx] = old_rows;
                new_gens[idx] = 1;
            }
        }
        self.descriptors = descriptors;
        self.changed = None;
        self.lifetimes = vec![ComponentLifetime::Entity; len];
        self.kinds = vec![EntityKinds::ALL; len];
        self.tables = new_tables;
        self.generations = new_gens;
        self.all_peers_gen = self.all_peers_gen.wrapping_add(1);
        self.authority_gen = self.authority_gen.wrapping_add(1);
        let mut cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
        cache.per_table = vec![None; len];
        cache.all_peers = None;
        cache.authority = None;
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.tables.iter().all(Vec::is_empty)
    }

    #[inline]
    pub fn table_len(&self, table_idx: usize) -> usize {
        self.tables.get(table_idx).map_or(0, Vec::len)
    }

    #[inline]
    pub fn table_rows(&self, table_idx: usize) -> Option<&[(SimId, Vec<u8>)]> {
        self.tables.get(table_idx).map(Vec::as_slice)
    }

    #[inline]
    pub fn index_of(&self, mod_index: u32, local_index: u16) -> Option<usize> {
        self.descriptors
            .iter()
            .position(|d| d.mod_index == mod_index && d.local_index == local_index)
    }

    pub fn find_by_key(
        &self,
        mod_id: &str,
        component_id: &str,
        size: ComponentSize,
        sync: ComponentSync,
    ) -> Option<usize> {
        self.descriptors.iter().position(|d| {
            d.mod_id == mod_id && d.component_id == component_id && d.size == size && d.sync == sync
        })
    }

    #[inline]
    pub fn get(&self, table_idx: usize, entity: SimId) -> Option<&[u8]> {
        let table = self.tables.get(table_idx)?;
        let pos = table.binary_search_by_key(&entity, |(id, _)| *id).ok()?;
        Some(table[pos].1.as_slice())
    }

    #[inline]
    pub fn set(&mut self, table_idx: usize, entity: SimId, bytes: Vec<u8>) {
        let Some(desc) = self.descriptors.get(table_idx) else {
            return;
        };
        if !desc.size.matches_len(bytes.len()) || !self.takes(table_idx, entity) {
            return;
        }
        let table = &mut self.tables[table_idx];
        match table.binary_search_by_key(&entity, |(id, _)| *id) {
            Ok(pos) => {
                if table[pos].1 == bytes {
                    return;
                }
                table[pos].1 = bytes;
            }
            Err(pos) => table.insert(pos, (entity, bytes)),
        }
        self.bump_gen(table_idx);
        self.note(table_idx, entity);
    }

    /// Overwrites an existing row in place (reusing its `Vec<u8>` buffer) or
    /// inserts a new row when `entity` does not yet have one.
    #[inline]
    pub fn set_slice(&mut self, table_idx: usize, entity: SimId, bytes: &[u8]) {
        let Some(desc) = self.descriptors.get(table_idx) else {
            return;
        };
        if !desc.size.matches_len(bytes.len()) || !self.takes(table_idx, entity) {
            return;
        }
        let table = &mut self.tables[table_idx];
        match table.binary_search_by_key(&entity, |(id, _)| *id) {
            Ok(pos) => {
                let slot = &mut table[pos].1;
                if slot.as_slice() == bytes {
                    return;
                }
                slot.clear();
                slot.extend_from_slice(bytes);
            }
            Err(pos) => table.insert(pos, (entity, bytes.to_vec())),
        }
        self.bump_gen(table_idx);
        self.note(table_idx, entity);
    }

    #[inline]
    pub fn remove(&mut self, table_idx: usize, entity: SimId) {
        let Some(table) = self.tables.get_mut(table_idx) else {
            return;
        };
        if let Ok(pos) = table.binary_search_by_key(&entity, |(id, _)| *id) {
            table.remove(pos);
            self.bump_gen(table_idx);
        }
    }

    /// Removes every component row belonging to `entity` (except `game`-lifetime
    /// components, which outlive individual entities).
    pub fn remove_entity(&mut self, entity: SimId) {
        for idx in 0..self.tables.len() {
            if self.lifetime(idx) == ComponentLifetime::Game {
                continue;
            }
            if let Ok(pos) = self.tables[idx].binary_search_by_key(&entity, |(id, _)| *id) {
                self.tables[idx].remove(pos);
                self.bump_gen(idx);
            }
        }
    }

    /// Removes every component row across all entities owned by `mod_index`
    /// (`modes::transition`, step 11).
    pub fn clear_mod(&mut self, mod_index: u32) {
        for idx in 0..self.descriptors.len() {
            if self.descriptors[idx].mod_index == mod_index && !self.tables[idx].is_empty() {
                self.tables[idx].clear();
                self.bump_gen(idx);
            }
        }
    }

    /// Keeps only rows whose entity satisfies `keep` (leaving `game`-lifetime
    /// tables untouched so game-wide rows survive even when attached to an entity
    /// outside the current area).
    pub fn retain_entities(&mut self, keep: impl Fn(SimId) -> bool) {
        for idx in 0..self.tables.len() {
            if self.lifetime(idx) == ComponentLifetime::Game {
                continue;
            }
            let before = self.tables[idx].len();
            self.tables[idx].retain(|(id, _)| keep(*id));
            if self.tables[idx].len() != before {
                self.bump_gen(idx);
            }
        }
    }

    /// Removes and returns `(all_peers, authority_only)` sections for entities
    /// satisfying `take`.
    pub fn take_entities(
        &mut self,
        take: impl Fn(SimId) -> bool,
    ) -> (Vec<ComponentSection>, Vec<ComponentSection>) {
        let mut all_peers = Vec::new();
        let mut authority = Vec::new();
        for idx in 0..self.descriptors.len() {
            if self.tables[idx].is_empty() {
                continue;
            }
            let mut taken = Vec::new();
            let mut kept = Vec::with_capacity(self.tables[idx].len());
            for (id, bytes) in self.tables[idx].drain(..) {
                if take(id) {
                    taken.push((id, bytes));
                } else {
                    kept.push((id, bytes));
                }
            }
            self.tables[idx] = kept;
            if !taken.is_empty() {
                self.bump_gen(idx);
                let desc = &self.descriptors[idx];
                let section = ComponentSection {
                    mod_id: desc.mod_id.clone(),
                    component_id: desc.component_id.clone(),
                    size: desc.size,
                    rows: taken,
                };
                match desc.sync {
                    ComponentSync::AllPeers => all_peers.push(section),
                    ComponentSync::AuthorityOnly => authority.push(section),
                }
            }
        }
        (all_peers, authority)
    }

    /// Merges sections into the matching tables (used when restoring a stashed
    /// module or pulling a companion out of stash).
    pub fn insert_sections(&mut self, sections: &[ComponentSection], sync: ComponentSync) {
        // No mod changed these rows.
        let changed = self.changed.take();
        for section in sections {
            let Some(idx) =
                self.find_by_key(&section.mod_id, &section.component_id, section.size, sync)
            else {
                continue;
            };
            for (id, bytes) in &section.rows {
                self.set_slice(idx, *id, bytes);
            }
        }
        self.changed = changed;
    }

    /// Replaces every table from a snapshot's sections. Clears all existing rows
    /// first so a rewind (`SimWorld::restore_from`) never keeps stale rows.
    pub fn replace_from_snapshot(
        &mut self,
        mod_components: &[ComponentSection],
        authority_components: &[ComponentSection],
    ) {
        for idx in 0..self.tables.len() {
            if !self.tables[idx].is_empty() {
                self.tables[idx].clear();
                self.bump_gen(idx);
            }
        }
        self.known = KnownEntities::default();
        self.insert_sections(mod_components, ComponentSync::AllPeers);
        self.insert_sections(authority_components, ComponentSync::AuthorityOnly);
        self.all_peers_gen = self.all_peers_gen.wrapping_add(1);
        self.authority_gen = self.authority_gen.wrapping_add(1);
        let mut cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
        cache.all_peers = None;
        cache.authority = None;
    }

    /// Serializes all non-empty tables into `(all_peers, authority_only)` sections.
    pub fn to_sections(&self) -> (Vec<ComponentSection>, Vec<ComponentSection>) {
        let mut all_peers = Vec::new();
        let mut authority = Vec::new();
        for (desc, table) in self.descriptors.iter().zip(&self.tables) {
            if table.is_empty() {
                continue;
            }
            let section = ComponentSection {
                mod_id: desc.mod_id.clone(),
                component_id: desc.component_id.clone(),
                size: desc.size,
                rows: table.clone(),
            };
            match desc.sync {
                ComponentSync::AllPeers => all_peers.push(section),
                ComponentSync::AuthorityOnly => authority.push(section),
            }
        }
        (all_peers, authority)
    }

    /// Serializes all non-empty `ComponentLifetime::Game` tables into
    /// `(all_peers, authority_only)` sections for universe-global [`CampaignState`].
    pub fn to_game_sections(&self) -> (Vec<ComponentSection>, Vec<ComponentSection>) {
        let mut all_peers = Vec::new();
        let mut authority = Vec::new();
        for (idx, (desc, table)) in self.descriptors.iter().zip(&self.tables).enumerate() {
            if table.is_empty() || self.lifetime(idx) != ComponentLifetime::Game {
                continue;
            }
            let section = ComponentSection {
                mod_id: desc.mod_id.clone(),
                component_id: desc.component_id.clone(),
                size: desc.size,
                rows: table.clone(),
            };
            match desc.sync {
                ComponentSync::AllPeers => all_peers.push(section),
                ComponentSync::AuthorityOnly => authority.push(section),
            }
        }
        (all_peers, authority)
    }

    /// Replaces only `ComponentLifetime::Game` tables from campaign-global sections,
    /// leaving `Entity` and `Area` rows in this cell untouched. A table that
    /// already has these rows stays as it is, so its cached encoding stays too.
    pub fn replace_game_sections(
        &mut self,
        all_peers: &[ComponentSection],
        authority: &[ComponentSection],
    ) {
        for idx in 0..self.tables.len() {
            if self.lifetime(idx) != ComponentLifetime::Game {
                continue;
            }
            let desc = &self.descriptors[idx];
            let sections = match desc.sync {
                ComponentSync::AllPeers => all_peers,
                ComponentSync::AuthorityOnly => authority,
            };
            let rows: BTreeMap<SimId, &[u8]> = sections
                .iter()
                .filter(|section| {
                    section.mod_id == desc.mod_id
                        && section.component_id == desc.component_id
                        && section.size == desc.size
                })
                .flat_map(|section| &section.rows)
                .filter(|(_, bytes)| desc.size.matches_len(bytes.len()))
                .map(|(id, bytes)| (*id, bytes.as_slice()))
                .collect();
            self.set_rows(idx, &rows);
        }
    }

    /// Makes `rows` the whole of table `table_idx`. Rows that are already the
    /// same are left alone.
    pub fn set_rows(&mut self, table_idx: usize, rows: &BTreeMap<SimId, &[u8]>) {
        let Some(table) = self.tables.get(table_idx) else {
            return;
        };
        let gone: Vec<SimId> = table
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| !rows.contains_key(id))
            .collect();
        for id in gone {
            self.remove(table_idx, id);
        }
        for (id, bytes) in rows {
            self.set_slice(table_idx, *id, bytes);
        }
    }

    /// Removes and returns `(all_peers, authority_only)` sections for non-`Game`
    /// lifetime rows matching `take` (used during cross-cell entity migration so
    /// universe-global `Game` tables are never stripped from a cell).
    pub fn take_non_game_entities(
        &mut self,
        take: impl Fn(SimId) -> bool,
    ) -> (Vec<ComponentSection>, Vec<ComponentSection>) {
        let mut all_peers = Vec::new();
        let mut authority = Vec::new();
        for idx in 0..self.descriptors.len() {
            if self.tables[idx].is_empty() || self.lifetime(idx) == ComponentLifetime::Game {
                continue;
            }
            let mut taken = Vec::new();
            let mut kept = Vec::with_capacity(self.tables[idx].len());
            for (id, bytes) in self.tables[idx].drain(..) {
                if take(id) {
                    taken.push((id, bytes));
                } else {
                    kept.push((id, bytes));
                }
            }
            self.tables[idx] = kept;
            if !taken.is_empty() {
                self.bump_gen(idx);
                let desc = &self.descriptors[idx];
                let section = ComponentSection {
                    mod_id: desc.mod_id.clone(),
                    component_id: desc.component_id.clone(),
                    size: desc.size,
                    rows: taken,
                };
                match desc.sync {
                    ComponentSync::AllPeers => all_peers.push(section),
                    ComponentSync::AuthorityOnly => authority.push(section),
                }
            }
        }
        (all_peers, authority)
    }

    /// Returns Arc-shared `(all_peers, authority_only)` sections (`Seam 7+`).
    ///
    /// - Clean ticks return cached `SharedSections` in O(1) (`Arc::clone`),
    ///   with zero deep-cloning or re-encoding.
    /// - Dirty `AllPeers` ticks assemble canonical wire bytes and per-section
    ///   digests using per-table [`Self::cached_section`], re-encoding only
    ///   tables whose generation advanced.
    /// - Dirty `AuthorityOnly` ticks leave canonical encoding lazy so normal
    ///   ticks that never call `encode()`/`authority_hash()`/`split()` pay zero
    ///   encoding or BLAKE3 cost.
    pub fn to_shared_sections(
        &self,
    ) -> (
        SharedSections<ComponentSection>,
        SharedSections<ComponentSection>,
    ) {
        let cached_all = {
            let cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
            cache
                .all_peers
                .as_ref()
                .filter(|(g, _)| *g == self.all_peers_gen)
                .map(|(_, s)| s.clone())
        };
        let all_peers = match cached_all {
            Some(s) => s,
            None => {
                let mut sections = Vec::new();
                let mut encoded_parts: Vec<Arc<EncodedSection>> = Vec::new();
                for (idx, (desc, table)) in self.descriptors.iter().zip(&self.tables).enumerate() {
                    if desc.sync != ComponentSync::AllPeers || table.is_empty() {
                        continue;
                    }
                    sections.push(ComponentSection {
                        mod_id: desc.mod_id.clone(),
                        component_id: desc.component_id.clone(),
                        size: desc.size,
                        rows: table.clone(),
                    });
                    if let Some(enc) = self.cached_section(idx) {
                        encoded_parts.push(enc);
                    }
                }
                let shared = if sections.is_empty() {
                    SharedSections::new()
                } else {
                    let mut wire = Writer::default();
                    wire.u16(
                        u16::try_from(encoded_parts.len())
                            .expect("fewer than 2^16 component sections"),
                    );
                    let mut digests = Vec::with_capacity(encoded_parts.len());
                    for enc in &encoded_parts {
                        wire.bytes(&enc.bytes);
                        digests.push(enc.digest);
                    }
                    SharedSections::from_parts(
                        sections,
                        Some(Arc::from(wire.0)),
                        Some(Arc::from(digests)),
                    )
                };
                let mut cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
                cache.all_peers = Some((self.all_peers_gen, shared.clone()));
                shared
            }
        };

        let cached_auth = {
            let cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
            cache
                .authority
                .as_ref()
                .filter(|(g, _)| *g == self.authority_gen)
                .map(|(_, s)| s.clone())
        };
        let authority = match cached_auth {
            Some(s) => s,
            None => {
                let mut sections = Vec::new();
                for (desc, table) in self.descriptors.iter().zip(&self.tables) {
                    if desc.sync != ComponentSync::AuthorityOnly || table.is_empty() {
                        continue;
                    }
                    sections.push(ComponentSection {
                        mod_id: desc.mod_id.clone(),
                        component_id: desc.component_id.clone(),
                        size: desc.size,
                        rows: table.clone(),
                    });
                }
                let shared = if sections.is_empty() {
                    SharedSections::new()
                } else {
                    SharedSections::from_vec(sections)
                };
                let mut cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
                cache.authority = Some((self.authority_gen, shared.clone()));
                shared
            }
        };

        (all_peers, authority)
    }

    /// Collects read-only rows for `mod_index` on `entities`. When
    /// `all_peers_only` is true (client-side prediction hooks such as
    /// `SaberMove`), `authority_only` tables are skipped.
    pub fn collect_rows_for_mod<'a>(
        &'a self,
        mod_index: u32,
        entities: &[SimId],
        all_peers_only: bool,
        out: &mut Vec<CompRowRef<'a>>,
    ) {
        out.clear();
        for (desc, table) in self.descriptors.iter().zip(&self.tables) {
            if desc.mod_index != mod_index || table.is_empty() {
                continue;
            }
            if all_peers_only && desc.sync != ComponentSync::AllPeers {
                continue;
            }
            for &entity in entities {
                if let Ok(pos) = table.binary_search_by_key(&entity, |(id, _)| *id) {
                    out.push(CompRowRef {
                        entity: entity.0,
                        comp_index: desc.local_index,
                        bytes: table[pos].1.as_slice(),
                    });
                }
            }
        }
    }

    /// Copies all `AllPeers` rows belonging to sorted `mod_indices` into `out`
    /// for extracted combat stages that run lightsaber move hooks.
    pub fn fill_move_components(&self, mod_indices: &[u32], out: &mut crate::MoveComponents) {
        out.clear();
        if mod_indices.is_empty() {
            return;
        }
        for (desc, table) in self.descriptors.iter().zip(&self.tables) {
            if desc.sync != ComponentSync::AllPeers
                || table.is_empty()
                || mod_indices.binary_search(&desc.mod_index).is_err()
            {
                continue;
            }
            out.push_table(
                desc.mod_index,
                desc.local_index,
                table
                    .iter()
                    .map(|(entity, bytes)| (*entity, bytes.as_slice())),
            );
        }
        out.finish();
    }

    /// Returns true if `entity` holds any row in an `AllPeers` component table
    /// belonging to `mod_index`.
    pub fn has_all_peers_row_for_mod(&self, mod_index: u32, entity: SimId) -> bool {
        self.descriptors
            .iter()
            .zip(&self.tables)
            .any(|(desc, table)| {
                desc.mod_index == mod_index
                    && desc.sync == ComponentSync::AllPeers
                    && !table.is_empty()
                    && table.binary_search_by_key(&entity, |(id, _)| *id).is_ok()
            })
    }

    /// Applies component writes emitted by a predicted hook (`kjk_move_tick`),
    /// permitting only `AllPeers` tables so authority and client prediction stay
    /// identical.
    pub fn apply_all_peers_writes(&mut self, mod_index: u32, target: SimId, writes: &[CompWrite]) {
        for write in writes {
            let comp_index = match write {
                CompWrite::Set { comp_index, .. } | CompWrite::Remove { comp_index } => *comp_index,
            };
            let Some(table_idx) = self.index_of(mod_index, comp_index) else {
                continue;
            };
            if self.descriptors[table_idx].sync != ComponentSync::AllPeers {
                continue;
            }
            match write {
                CompWrite::Set { bytes, .. } => self.set_slice(table_idx, target, bytes),
                CompWrite::Remove { .. } => self.remove(table_idx, target),
            }
        }
    }

    /// Applies target component writes emitted by a mod's damage hook.
    pub fn apply_writes(&mut self, mod_index: u32, target: SimId, writes: &[CompWrite]) {
        for write in writes {
            match write {
                CompWrite::Set { comp_index, bytes } => {
                    if let Some(table_idx) = self.index_of(mod_index, *comp_index) {
                        self.set_slice(table_idx, target, bytes);
                    }
                }
                CompWrite::Remove { comp_index } => {
                    if let Some(table_idx) = self.index_of(mod_index, *comp_index) {
                        self.remove(table_idx, target);
                    }
                }
            }
        }
    }

    /// Copies rows of `table_idx` into a reusable `out` scratch buffer for
    /// `ComponentTick`, reusing inner `Vec<u8>` allocations across ticks.
    pub fn copy_rows_for_tick_into(&self, table_idx: usize, out: &mut Vec<ComponentRowMut>) {
        let Some(table) = self.tables.get(table_idx) else {
            out.clear();
            return;
        };
        for (i, (id, bytes)) in table.iter().enumerate() {
            if let Some(slot) = out.get_mut(i) {
                slot.entity = id.0;
                slot.bytes.clear();
                slot.bytes.extend_from_slice(bytes);
                slot.remove = false;
            } else {
                out.push(ComponentRowMut {
                    entity: id.0,
                    bytes: bytes.clone(),
                    remove: false,
                });
            }
        }
        out.truncate(table.len());
    }

    /// Copies rows of `table_idx` into mutable buffers for `ComponentTick`.
    pub fn copy_rows_for_tick(&self, table_idx: usize) -> Vec<ComponentRowMut> {
        let mut out = Vec::new();
        self.copy_rows_for_tick_into(table_idx, &mut out);
        out
    }

    /// Writes back modified/removed rows in place from `rows` after
    /// `ComponentTick` finishes, incrementing `generations[table_idx]` ONLY when
    /// at least one row actually changed or was removed.
    ///
    /// For fixed-size components whose declared size is not a multiple of 4, a
    /// guest writing back the full 4-byte-aligned slot (`size.stride()`) is
    /// truncated to the declared size. Any other wrong length keeps the
    /// previous row and logs a warning instead of silently deleting data.
    pub fn commit_tick_rows_slice(&mut self, table_idx: usize, rows: &mut [ComponentRowMut]) {
        let Some(desc) = self.descriptors.get(table_idx) else {
            return;
        };
        let size = desc.size;
        let mod_id = desc.mod_id.clone();
        let component_id = desc.component_id.clone();
        let is_synced = desc.sync == ComponentSync::AllPeers;
        let mut noted = self.changed.as_mut().filter(|_| is_synced);
        let table = &mut self.tables[table_idx];
        let mut changed = false;
        let mut write_idx = 0usize;
        let len = table.len().min(rows.len());
        for i in 0..len {
            let row = &mut rows[i];
            if row.remove {
                changed = true;
                continue;
            }
            if let ComponentSize::Fixed(n) = size
                && row.bytes.len() == usize::from(size.stride())
            {
                row.bytes.truncate(usize::from(n));
            }
            if size.matches_len(row.bytes.len()) {
                if table[i].1.as_slice() != row.bytes.as_slice() {
                    changed = true;
                    table[i].1.clear();
                    table[i].1.extend_from_slice(&row.bytes);
                    if let Some(noted) = &mut noted {
                        noted.push((table_idx, table[i].0));
                    }
                }
                if write_idx != i {
                    table.swap(write_idx, i);
                }
                write_idx += 1;
            } else {
                eprintln!(
                    "mod component {mod_id}/{component_id}: tick returned {} bytes for entity {} \
                     (expected {size:?}); keeping previous row",
                    row.bytes.len(),
                    row.entity,
                );
                if write_idx != i {
                    table.swap(write_idx, i);
                }
                write_idx += 1;
            }
        }
        if write_idx != table.len() {
            table.truncate(write_idx);
            changed = true;
        }
        if changed {
            self.bump_gen(table_idx);
        }
    }

    /// Owned wrapper around [`Self::commit_tick_rows_slice`].
    pub fn commit_tick_rows(&mut self, table_idx: usize, mut rows: Vec<ComponentRowMut>) {
        self.commit_tick_rows_slice(table_idx, &mut rows);
    }
}

impl crate::hooks::ComponentRowReader for ModComponentTables {
    fn collect_all_peers_rows<'a>(
        &'a self,
        mod_index: u32,
        entity: SimId,
        out: &mut Vec<CompRowRef<'a>>,
    ) {
        self.collect_rows_for_mod(mod_index, &[entity], true, out);
    }
}
