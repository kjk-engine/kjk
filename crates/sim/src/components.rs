//! Synced and authority-only mod components attached to entities (Phase 2B.3).
//!
//! Each registered component is stored as one sparse table of `(SimId, Vec<u8>)`
//! rows sorted by ascending `SimId`. Entities without a row take no bytes.
//!
//! On the wire and in snapshots, non-empty tables are encoded as self-delimiting
//! `ComponentSection`s, each carrying its own 8-byte BLAKE3 digest over its row
//! payload so desync reports can name the exact mod and component.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use bevy_ecs::prelude::Resource;
use sim_core::SimId;
use sim_core::hooks::{
    CompRowRef, CompWrite, ComponentDescriptor, ComponentRowMut, ComponentSize, ComponentSync,
    MAX_FIXED_COMPONENT_BYTES, MAX_VAR_COMPONENT_BYTES,
};

use crate::wire::{DecodeError, Reader, Writer};

/// One component's rows in a snapshot or stashed module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentSection {
    pub mod_id: String,
    pub component_id: String,
    pub size: ComponentSize,
    /// Rows sorted in strictly ascending `SimId` order.
    pub rows: Vec<(SimId, Vec<u8>)>,
}

/// A component section whose stored 8-byte BLAKE3 digest did not match its rows
/// (or whose row framing was damaged).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorruptSection {
    pub mod_id: String,
    pub component_id: String,
}

/// Canonical encoding of zero component sections (`0u16`). Shared via `Arc` so
/// unmodded ticks do zero allocation and hit the `Arc::ptr_eq` same-blob fast path.
pub fn empty_sections_bytes() -> Arc<[u8]> {
    static EMPTY: OnceLock<Arc<[u8]>> = OnceLock::new();
    EMPTY
        .get_or_init(|| Arc::from(0u16.to_le_bytes().as_slice()))
        .clone()
}

fn encode_size(size: ComponentSize, out: &mut Writer) {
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

fn decode_size(input: &mut Reader) -> Result<ComponentSize, DecodeError> {
    let at = input.at();
    let tag = input.u8()?;
    let n = input.u16()?;
    let n_usize = usize::from(n);
    match tag {
        0 if (1..=MAX_FIXED_COMPONENT_BYTES).contains(&n_usize) => Ok(ComponentSize::Fixed(n)),
        1 if (1..=MAX_VAR_COMPONENT_BYTES).contains(&n_usize) => Ok(ComponentSize::Variable(n)),
        _ => Err(input.invalid("component size", at)),
    }
}

fn encode_rows(size: ComponentSize, rows: &[(SimId, Vec<u8>)]) -> Vec<u8> {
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

/// Encodes `sections` into `out`: `u16` section count, then each section's
/// `(mod_id, component_id, size, digest[8], row_count, rows)`.
pub(crate) fn encode_sections(sections: &[ComponentSection], out: &mut Writer) {
    out.u16(u16::try_from(sections.len()).expect("fewer than 2^16 component sections"));
    for section in sections {
        out.string(&section.mod_id);
        out.string(&section.component_id);
        encode_size(section.size, out);
        let rows_bytes = encode_rows(section.size, &section.rows);
        let digest = blake3::hash(&rows_bytes);
        out.bytes(&digest.as_bytes()[..8]);
        out.bytes(&rows_bytes);
    }
}

/// Encodes `sections` into a shared `Arc<[u8]>`, returning the static `[0, 0]`
/// buffer without allocating when `sections` is empty.
pub fn encode_sections_arc(sections: &[ComponentSection]) -> Arc<[u8]> {
    if sections.is_empty() {
        return empty_sections_bytes();
    }
    let mut out = Writer::default();
    encode_sections(sections, &mut out);
    Arc::from(out.0)
}

fn decode_section_rows(
    input: &mut Reader,
    size: ComponentSize,
) -> Result<Vec<(SimId, Vec<u8>)>, DecodeError> {
    let row_count = usize::try_from(input.u32()?).expect("u32 fits usize");
    let mut rows = Vec::with_capacity(row_count.min(256));
    let mut prev: Option<SimId> = None;
    for _ in 0..row_count {
        let at = input.at();
        let id = SimId(input.u32()?);
        if prev.is_some_and(|last| last >= id) {
            return Err(input.invalid("component row order", at));
        }
        prev = Some(id);
        let len = match size {
            ComponentSize::Fixed(n) => usize::from(n),
            ComponentSize::Variable(max) => {
                let len = usize::from(input.u16()?);
                if len > usize::from(max) {
                    return Err(input.invalid("component row length", at));
                }
                len
            }
        };
        let bytes = input.take(len)?.to_vec();
        rows.push((id, bytes));
    }
    Ok(rows)
}

/// Decodes a self-delimiting list of `ComponentSection`s, validating size,
/// ascending `SimId` order, and each section's 8-byte BLAKE3 digest.
pub(crate) fn decode_sections(input: &mut Reader) -> Result<Vec<ComponentSection>, DecodeError> {
    let count = usize::from(input.u16()?);
    let mut sections = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        let mod_id = input.string()?;
        let component_id = input.string()?;
        let size = decode_size(input)?;
        let digest_at = input.at();
        let stored_digest = input.array::<8>()?;
        let rows = decode_section_rows(input, size)?;
        if section_digest(size, &rows) != stored_digest {
            return Err(input.invalid("component section digest", digest_at));
        }
        sections.push(ComponentSection {
            mod_id,
            component_id,
            size,
            rows,
        });
    }
    Ok(sections)
}

/// Decodes a standalone encoded sections blob (such as `Parts::mod_components`).
pub fn decode_sections_blob(bytes: &[u8]) -> Result<Vec<ComponentSection>, DecodeError> {
    let mut input = Reader::new("mod_components", bytes);
    let sections = decode_sections(&mut input)?;
    input.finish()?;
    Ok(sections)
}

/// Checks every section's 8-byte BLAKE3 digest in a raw `mod_components` blob
/// and returns every section whose rows do not match its digest (or whose row
/// encoding was damaged).
pub fn verify_sections_blob(bytes: &[u8]) -> Vec<CorruptSection> {
    let mut bad = Vec::new();
    let mut input = Reader::new("mod_components", bytes);
    let Ok(count) = input.u16() else {
        return bad;
    };
    for _ in 0..usize::from(count) {
        let Ok(mod_id) = input.string() else {
            break;
        };
        let Ok(component_id) = input.string() else {
            break;
        };
        let Ok(size) = decode_size(&mut input) else {
            bad.push(CorruptSection {
                mod_id,
                component_id,
            });
            break;
        };
        let Ok(stored_digest) = input.array::<8>() else {
            bad.push(CorruptSection {
                mod_id,
                component_id,
            });
            break;
        };
        let rows_start = input.at();
        if decode_section_rows(&mut input, size).is_err() {
            bad.push(CorruptSection {
                mod_id,
                component_id,
            });
            break;
        }
        let rows_end = input.at();
        let actual = blake3::hash(&bytes[rows_start..rows_end]);
        if actual.as_bytes()[..8] != stored_digest {
            bad.push(CorruptSection {
                mod_id,
                component_id,
            });
        }
    }
    bad
}

/// Returns each mod's total encoded byte length inside a raw `mod_components`
/// blob (used for per-mod bandwidth reporting and server frame-size warnings).
pub fn mod_section_byte_sizes(bytes: &[u8]) -> BTreeMap<String, usize> {
    let mut sizes = BTreeMap::new();
    let mut input = Reader::new("mod_components", bytes);
    let Ok(count) = input.u16() else {
        return sizes;
    };
    for _ in 0..usize::from(count) {
        let start = input.at();
        let Ok(mod_id) = input.string() else {
            break;
        };
        if input.string().is_err() {
            break;
        }
        let Ok(size) = decode_size(&mut input) else {
            break;
        };
        if input.array::<8>().is_err() {
            break;
        }
        if decode_section_rows(&mut input, size).is_err() {
            break;
        }
        let end = input.at();
        *sizes.entry(mod_id).or_insert(0) += end.saturating_sub(start);
    }
    sizes
}

/// Estimates changed component bytes per mod between two encoded `mod_components`
/// blobs (`base` and `now`). Sections whose 8-byte BLAKE3 digest did not change
/// contribute zero bytes; changed sections count only added, modified, or removed
/// rows so unchanged mods never trigger frame-budget warnings.
pub fn mod_changed_section_bytes(base: &[u8], now: &[u8]) -> BTreeMap<String, usize> {
    if base == now {
        return BTreeMap::new();
    }
    let Ok(base_sections) = decode_sections_blob(base) else {
        return mod_section_byte_sizes(now);
    };
    let Ok(now_sections) = decode_sections_blob(now) else {
        return BTreeMap::new();
    };
    let mut base_by_key: BTreeMap<(&str, &str), &ComponentSection> = BTreeMap::new();
    for s in &base_sections {
        base_by_key.insert((s.mod_id.as_str(), s.component_id.as_str()), s);
    }
    let row_wire_bytes = |size: ComponentSize, len: usize| -> usize {
        4 + match size {
            ComponentSize::Fixed(_) => len,
            ComponentSize::Variable(_) => 2 + len,
        }
    };
    let mut changed: BTreeMap<String, usize> = BTreeMap::new();
    let mut seen_keys = std::collections::BTreeSet::new();
    for ns in &now_sections {
        let key = (ns.mod_id.as_str(), ns.component_id.as_str());
        seen_keys.insert(key);
        let Some(bs) = base_by_key.get(&key) else {
            let mut w = Writer::default();
            encode_sections(std::slice::from_ref(ns), &mut w);
            // Subtract the 2-byte outer section count header.
            let bytes = w.0.len().saturating_sub(2);
            if bytes > 0 {
                *changed.entry(ns.mod_id.clone()).or_insert(0) += bytes;
            }
            continue;
        };
        if ns.size == bs.size && ns.rows == bs.rows {
            continue;
        }
        let mut bi = 0usize;
        let mut ni = 0usize;
        let mut diff_bytes = 0usize;
        while bi < bs.rows.len() && ni < ns.rows.len() {
            let (bid, bbytes) = &bs.rows[bi];
            let (nid, nbytes) = &ns.rows[ni];
            match bid.cmp(nid) {
                std::cmp::Ordering::Equal => {
                    if bbytes != nbytes {
                        diff_bytes += row_wire_bytes(ns.size, nbytes.len());
                    }
                    bi += 1;
                    ni += 1;
                }
                std::cmp::Ordering::Less => {
                    diff_bytes += 4;
                    bi += 1;
                }
                std::cmp::Ordering::Greater => {
                    diff_bytes += row_wire_bytes(ns.size, nbytes.len());
                    ni += 1;
                }
            }
        }
        while bi < bs.rows.len() {
            diff_bytes += 4;
            bi += 1;
        }
        while ni < ns.rows.len() {
            diff_bytes += row_wire_bytes(ns.size, ns.rows[ni].1.len());
            ni += 1;
        }
        if diff_bytes > 0 {
            *changed.entry(ns.mod_id.clone()).or_insert(0) += diff_bytes;
        }
    }
    for bs in &base_sections {
        let key = (bs.mod_id.as_str(), bs.component_id.as_str());
        if !seen_keys.contains(&key) && !bs.rows.is_empty() {
            *changed.entry(bs.mod_id.clone()).or_insert(0) += bs.rows.len() * 4;
        }
    }
    changed
}

/// Removes sections from `sections` that no longer match `descriptors` (missing
/// mod/component, changed size, or changed sync rule) and appends human-readable
/// warnings naming the mod and component to `gone`.
pub fn fit_sections(
    sections: &mut Vec<ComponentSection>,
    sync: ComponentSync,
    descriptors: &[ComponentDescriptor],
    gone: &mut Vec<String>,
) {
    sections.retain(|section| {
        let matched = descriptors.iter().find(|d| {
            d.mod_id == section.mod_id && d.component_id == section.component_id
        });
        match matched {
            Some(d) if d.size == section.size && d.sync == sync => true,
            Some(d) if d.size != section.size => {
                let msg = format!(
                    "mod {:?} component {:?} changed size and was cleared from the save",
                    section.mod_id, section.component_id
                );
                if !gone.contains(&msg) {
                    gone.push(msg);
                }
                false
            }
            Some(_) => {
                let msg = format!(
                    "mod {:?} component {:?} changed sync mode and was cleared from the save",
                    section.mod_id, section.component_id
                );
                if !gone.contains(&msg) {
                    gone.push(msg);
                }
                false
            }
            None => {
                let msg = format!(
                    "mod {:?} component {:?} is absent from the current profile and was cleared from the save",
                    section.mod_id, section.component_id
                );
                if !gone.contains(&msg) {
                    gone.push(msg);
                }
                false
            }
        }
    });
}

/// Extracts rows matching `take` out of `sections`, removing them in place and
/// dropping sections that become empty.
pub fn take_from_sections(
    sections: &mut Vec<ComponentSection>,
    take: impl Fn(SimId) -> bool,
) -> Vec<ComponentSection> {
    let mut extracted = Vec::new();
    for section in sections.iter_mut() {
        let mut taken_rows = Vec::new();
        let mut kept_rows = Vec::with_capacity(section.rows.len());
        for (id, bytes) in section.rows.drain(..) {
            if take(id) {
                taken_rows.push((id, bytes));
            } else {
                kept_rows.push((id, bytes));
            }
        }
        section.rows = kept_rows;
        if !taken_rows.is_empty() {
            extracted.push(ComponentSection {
                mod_id: section.mod_id.clone(),
                component_id: section.component_id.clone(),
                size: section.size,
                rows: taken_rows,
            });
        }
    }
    sections.retain(|s| !s.rows.is_empty());
    extracted
}

/// Merges `more` sections into `into`, combining sections with the same
/// `(mod_id, component_id, size)` while maintaining strictly ascending `SimId`
/// row order.
pub fn merge_sections(into: &mut Vec<ComponentSection>, more: Vec<ComponentSection>) {
    for section in more {
        if section.rows.is_empty() {
            continue;
        }
        if let Some(existing) = into.iter_mut().find(|s| {
            s.mod_id == section.mod_id
                && s.component_id == section.component_id
                && s.size == section.size
        }) {
            for (id, bytes) in section.rows {
                match existing.rows.binary_search_by_key(&id, |(eid, _)| *eid) {
                    Ok(pos) => existing.rows[pos].1 = bytes,
                    Err(pos) => existing.rows.insert(pos, (id, bytes)),
                }
            }
        } else {
            into.push(section);
        }
    }
}

/// Keeps only rows whose entity satisfies `keep` and drops empty sections.
pub fn retain_section_entities(sections: &mut Vec<ComponentSection>, keep: impl Fn(SimId) -> bool) {
    for section in sections.iter_mut() {
        section.rows.retain(|(id, _)| keep(*id));
    }
    sections.retain(|s| !s.rows.is_empty());
}

/// Per-world ECS resource holding every registered mod component's sparse table.
#[derive(Resource, Default, Clone, Debug)]
pub struct ModComponentTables {
    descriptors: Vec<ComponentDescriptor>,
    /// One sorted `(SimId, Vec<u8>)` table per descriptor.
    tables: Vec<Vec<(SimId, Vec<u8>)>>,
}

impl ModComponentTables {
    pub fn new(descriptors: Vec<ComponentDescriptor>) -> Self {
        let tables = vec![Vec::new(); descriptors.len()];
        Self {
            descriptors,
            tables,
        }
    }

    pub fn descriptors(&self) -> &[ComponentDescriptor] {
        &self.descriptors
    }

    /// Replaces the descriptor list, preserving rows for any component whose
    /// `(mod_id, component_id, size, sync)` still matches.
    pub fn set_descriptors(&mut self, descriptors: Vec<ComponentDescriptor>) {
        if self.descriptors == descriptors {
            return;
        }
        let mut new_tables = vec![Vec::new(); descriptors.len()];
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
            }
        }
        self.descriptors = descriptors;
        self.tables = new_tables;
    }

    pub fn is_empty(&self) -> bool {
        self.tables.iter().all(Vec::is_empty)
    }

    pub fn table_len(&self, table_idx: usize) -> usize {
        self.tables.get(table_idx).map_or(0, Vec::len)
    }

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

    pub fn get(&self, table_idx: usize, entity: SimId) -> Option<&[u8]> {
        let table = self.tables.get(table_idx)?;
        let pos = table.binary_search_by_key(&entity, |(id, _)| *id).ok()?;
        Some(table[pos].1.as_slice())
    }

    pub fn set(&mut self, table_idx: usize, entity: SimId, bytes: Vec<u8>) {
        let Some(desc) = self.descriptors.get(table_idx) else {
            return;
        };
        if !desc.size.matches_len(bytes.len()) {
            return;
        }
        let table = &mut self.tables[table_idx];
        match table.binary_search_by_key(&entity, |(id, _)| *id) {
            Ok(pos) => table[pos].1 = bytes,
            Err(pos) => table.insert(pos, (entity, bytes)),
        }
    }

    /// Overwrites an existing row in place (reusing its `Vec<u8>` buffer) or
    /// inserts a new row when `entity` does not yet have one.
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
                slot.clear();
                slot.extend_from_slice(bytes);
            }
            Err(pos) => table.insert(pos, (entity, bytes.to_vec())),
        }
    }

    pub fn remove(&mut self, table_idx: usize, entity: SimId) {
        let Some(table) = self.tables.get_mut(table_idx) else {
            return;
        };
        if let Ok(pos) = table.binary_search_by_key(&entity, |(id, _)| *id) {
            table.remove(pos);
        }
    }

    /// Removes every component row belonging to `entity`.
    pub fn remove_entity(&mut self, entity: SimId) {
        for table in &mut self.tables {
            if let Ok(pos) = table.binary_search_by_key(&entity, |(id, _)| *id) {
                table.remove(pos);
            }
        }
    }

    /// Keeps only rows whose entity satisfies `keep`.
    pub fn retain_entities(&mut self, keep: impl Fn(SimId) -> bool) {
        for table in &mut self.tables {
            table.retain(|(id, _)| keep(*id));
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
        for (desc, table) in self.descriptors.iter().zip(self.tables.iter_mut()) {
            if table.is_empty() {
                continue;
            }
            let mut taken = Vec::new();
            let mut kept = Vec::with_capacity(table.len());
            for (id, bytes) in table.drain(..) {
                if take(id) {
                    taken.push((id, bytes));
                } else {
                    kept.push((id, bytes));
                }
            }
            *table = kept;
            if !taken.is_empty() {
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
                self.set(idx, *id, bytes.clone());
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
        for table in &mut self.tables {
            table.clear();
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
    /// rows belonging to any mod in `mod_ids`. Matches [`hash_entity_sections`]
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

    /// Copies rows of `table_idx` into mutable buffers for `ComponentTick`.
    pub fn copy_rows_for_tick(&self, table_idx: usize) -> Vec<ComponentRowMut> {
        let Some(table) = self.tables.get(table_idx) else {
            return Vec::new();
        };
        table
            .iter()
            .map(|(id, bytes)| ComponentRowMut {
                entity: id.0,
                bytes: bytes.clone(),
                remove: false,
            })
            .collect()
    }

    /// Writes back modified/removed rows after `ComponentTick` finishes.
    ///
    /// For fixed-size components whose declared size is not a multiple of 4, a
    /// guest writing back the full 4-byte-aligned slot (`size.stride()`) is
    /// truncated to the declared size. Any other wrong length keeps the
    /// previous row and logs a warning instead of silently deleting data.
    pub fn commit_tick_rows(&mut self, table_idx: usize, rows: Vec<ComponentRowMut>) {
        let Some(desc) = self.descriptors.get(table_idx) else {
            return;
        };
        let size = desc.size;
        let mod_id = &desc.mod_id;
        let component_id = &desc.component_id;
        let before = std::mem::take(&mut self.tables[table_idx]);
        let table = &mut self.tables[table_idx];
        for (mut row, old) in rows.into_iter().zip(before) {
            if row.remove {
                continue;
            }
            if let ComponentSize::Fixed(n) = size
                && row.bytes.len() == usize::from(size.stride())
            {
                row.bytes.truncate(usize::from(n));
            }
            if size.matches_len(row.bytes.len()) {
                table.push((SimId(row.entity), row.bytes));
            } else {
                eprintln!(
                    "mod component {mod_id}/{component_id}: tick returned {} bytes for entity {} \
                     (expected {size:?}); keeping previous row",
                    row.bytes.len(),
                    row.entity,
                );
                table.push(old);
            }
        }
    }
}

/// Computes a canonical 64-bit BLAKE3 digest over `entity`'s rows in `sections`
/// belonging to any mod in `mod_ids`. Matches
/// [`ModComponentTables::hash_entity_all_peers`] byte-for-byte.
pub fn hash_entity_sections(
    sections: &[ComponentSection],
    entity: SimId,
    mod_ids: &[String],
) -> u64 {
    if mod_ids.is_empty() || sections.is_empty() {
        return 0;
    }
    let mut rows: Vec<(&str, &str, &[u8])> = Vec::new();
    for section in sections {
        if !mod_ids.iter().any(|id| id == &section.mod_id) {
            continue;
        }
        if let Ok(pos) = section.rows.binary_search_by_key(&entity, |(id, _)| *id) {
            rows.push((
                section.mod_id.as_str(),
                section.component_id.as_str(),
                section.rows[pos].1.as_slice(),
            ));
        }
    }
    hash_canonical_entity_rows(&mut rows)
}

fn hash_canonical_entity_rows(rows: &mut [(&str, &str, &[u8])]) -> u64 {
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
