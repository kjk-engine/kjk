//! Synced and authority-only mod components attached to entities (Phase 2B.3).
//!
//! Each registered component is stored as one sparse table of `(SimId, Vec<u8>)`
//! rows sorted by ascending `SimId`. Entities without a row take no bytes.
//!
//! On the wire and in snapshots, non-empty tables are encoded as self-delimiting
//! `ComponentSection`s, each carrying its own 8-byte BLAKE3 digest over its row
//! payload so desync reports can name the exact mod and component.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use bevy_ecs::prelude::Resource;
use sim_core::SimId;
use sim_core::hooks::{
    CompRowRef, CompWrite, ComponentDescriptor, ComponentLifetime, ComponentRowMut, ComponentSize,
    ComponentSync,
};

use sim_core::wire::Writer;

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

/// 8-byte BLAKE3 digest over a section's encoded row count and rows.
pub fn section_digest(size: ComponentSize, rows: &[(SimId, Vec<u8>)]) -> [u8; 8] {
    let raw = encode_rows(size, rows);
    let full = blake3::hash(&raw);
    let mut out = [0u8; 8];
    out.copy_from_slice(&full.as_bytes()[..8]);
    out
}

type CachedSectionSlot = Option<(u64, Arc<EncodedSection>)>;

/// Interior-mutable cache of per-table `Arc<EncodedSection>` entries keyed by
/// each table's monotonic generation counter (`ModComponentTables::generations`).
#[derive(Default, Debug)]
struct SectionCache(Mutex<Vec<CachedSectionSlot>>);

impl Clone for SectionCache {
    fn clone(&self) -> Self {
        let guard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Self(Mutex::new(guard.clone()))
    }
}

/// Per-world ECS resource holding every registered mod component's sparse table.
#[derive(Resource, Default, Clone, Debug)]
pub struct ModComponentTables {
    descriptors: Vec<ComponentDescriptor>,
    /// Lifetime of each table (aligned 1:1 with `descriptors`; default `Entity`).
    lifetimes: Vec<ComponentLifetime>,
    /// One sorted `(SimId, Vec<u8>)` table per descriptor.
    tables: Vec<Vec<(SimId, Vec<u8>)>>,
    /// Per-table generation counter incremented only when row bytes actually change.
    generations: Vec<u64>,
    /// Lazily populated `Arc<EncodedSection>` cache indexed by table.
    cache: SectionCache,
}

impl ModComponentTables {
    pub fn new(descriptors: Vec<ComponentDescriptor>) -> Self {
        let len = descriptors.len();
        Self {
            descriptors,
            lifetimes: vec![ComponentLifetime::Entity; len],
            tables: vec![Vec::new(); len],
            generations: vec![0; len],
            cache: SectionCache(Mutex::new(vec![None; len])),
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

    /// Monotonic generation counter for `table_idx` (increments only on actual mutations).
    pub fn generation(&self, table_idx: usize) -> u64 {
        self.generations.get(table_idx).copied().unwrap_or(0)
    }

    #[inline]
    fn bump_gen(&mut self, table_idx: usize) {
        if let Some(g) = self.generations.get_mut(table_idx) {
            *g = g.wrapping_add(1);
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
        if cache.len() < self.tables.len() {
            cache.resize(self.tables.len(), None);
        }
        if let Some((cached_gen, ref sec)) = cache[table_idx]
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
        cache[table_idx] = Some((generation, Arc::clone(&encoded)));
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
        self.lifetimes = vec![ComponentLifetime::Entity; len];
        self.tables = new_tables;
        self.generations = new_gens;
        *self.cache.0.lock().unwrap_or_else(PoisonError::into_inner) = vec![None; len];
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
        if !desc.size.matches_len(bytes.len()) {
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
    }

    /// Overwrites an existing row in place (reusing its `Vec<u8>` buffer) or
    /// inserts a new row when `entity` does not yet have one.
    #[inline]
    pub fn set_slice(&mut self, table_idx: usize, entity: SimId, bytes: &[u8]) {
        let Some(desc) = self.descriptors.get(table_idx) else {
            return;
        };
        if !desc.size.matches_len(bytes.len()) {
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
        self.insert_sections(mod_components, ComponentSync::AllPeers);
        self.insert_sections(authority_components, ComponentSync::AuthorityOnly);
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

    /// Computes a canonical 64-bit BLAKE3 digest over `entity`'s `AllPeers`
    /// rows belonging to any mod in `mod_ids`. Matches `hash_entity_sections`
    /// identically so prediction history and authority snapshots can be compared
    /// in O(1) without allocating a full `Snapshot`.
    pub fn hash_entity_all_peers(&self, entity: SimId, mod_ids: &[String]) -> u64 {
        if mod_ids.is_empty() {
            return 0;
        }
        let mut rows: Vec<(&str, &str, &[u8])> = Vec::new();
        for (desc, table) in self.descriptors.iter().zip(&self.tables) {
            if desc.sync != ComponentSync::AllPeers
                || table.is_empty()
                || !mod_ids.iter().any(|id| id == &desc.mod_id)
            {
                continue;
            }
            if let Ok(pos) = table.binary_search_by_key(&entity, |(id, _)| *id) {
                rows.push((
                    desc.mod_id.as_str(),
                    desc.component_id.as_str(),
                    table[pos].1.as_slice(),
                ));
            }
        }
        hash_canonical_entity_rows(&mut rows)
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

pub fn hash_canonical_entity_rows(rows: &mut [(&str, &str, &[u8])]) -> u64 {
    if rows.is_empty() {
        return 0;
    }
    rows.sort_unstable_by(|a, b| a.0.cmp(b.0).then_with(|| a.1.cmp(b.1)));
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-pred-comp-v1\0");
    for &(mod_id, comp_id, bytes) in rows.iter() {
        hasher.update(mod_id.as_bytes());
        hasher.update(b"\0");
        hasher.update(comp_id.as_bytes());
        hasher.update(b"\0");
        hasher.update(&(bytes.len() as u32).to_le_bytes());
        hasher.update(bytes);
    }
    let digest = hasher.finalize();
    let mut out = [0u8; 8];
    out.copy_from_slice(&digest.as_bytes()[..8]);
    u64::from_le_bytes(out)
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
