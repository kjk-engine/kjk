//! Synced and authority-only mod components attached to entities (Phase 2B.3).
//!
//! Each registered component is stored as one sparse table of `(SimId, Vec<u8>)`
//! rows sorted by ascending `SimId`. Entities without a row take no bytes.
//!
//! On the wire and in snapshots, non-empty tables are encoded as self-delimiting
//! `ComponentSection`s, each carrying its own 8-byte BLAKE3 digest over its row
//! payload so desync reports can name the exact mod and component.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use bevy_ecs::prelude::Resource;
use sim_core::SimId;
use sim_core::hooks::{
    CompRowRef, CompWrite, ComponentDescriptor, ComponentLifetime, ComponentRowMut, ComponentSize,
    ComponentSync, MAX_FIXED_COMPONENT_BYTES, MAX_VAR_COMPONENT_BYTES,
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

/// Canonical empty per-entity mod component payload (`&[]`). Shared via `Arc` so
/// entities without mod components (and all unmodded worlds) do zero allocation.
pub fn empty_entity_mods() -> Arc<[u8]> {
    static EMPTY: OnceLock<Arc<[u8]>> = OnceLock::new();
    EMPTY.get_or_init(|| Arc::from(&[][..])).clone()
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

/// Compact metadata for one component section stored in `Parts::mod_components`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PartsSectionHeader {
    mod_id: String,
    component_id: String,
    size: ComponentSize,
    digest: [u8; 8],
}

fn encode_parts_headers(headers: &[PartsSectionHeader]) -> Arc<[u8]> {
    if headers.is_empty() {
        return empty_sections_bytes();
    }
    let mut out = Writer::default();
    out.u16(u16::try_from(headers.len()).expect("fewer than 2^16 component sections"));
    for h in headers {
        out.string(&h.mod_id);
        out.string(&h.component_id);
        encode_size(h.size, &mut out);
        out.bytes(&h.digest);
    }
    Arc::from(out.0)
}

fn decode_parts_headers(bytes: &[u8]) -> Result<Vec<PartsSectionHeader>, DecodeError> {
    let mut input = Reader::new("mod_components_headers", bytes);
    let count = usize::from(input.u16()?);
    let mut out = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        let mod_id = input.string()?;
        let component_id = input.string()?;
        let size = decode_size(&mut input)?;
        let digest = input.array::<8>()?;
        out.push(PartsSectionHeader {
            mod_id,
            component_id,
            size,
            digest,
        });
    }
    input.finish()?;
    Ok(out)
}

/// Returns true when a `Parts::mod_components` header blob declares at least one section.
pub fn has_mod_sections(headers_blob: &[u8]) -> bool {
    headers_blob.len() >= 2 && u16::from_le_bytes([headers_blob[0], headers_blob[1]]) > 0
}

/// Returns true when two `Parts::mod_components` header blobs declare the exact
/// same ordered list of `(mod_id, component_id, size)` (ignoring row digests).
pub fn same_section_layout(a: &[u8], b: &[u8]) -> bool {
    if a == b {
        return true;
    }
    let (Ok(ha), Ok(hb)) = (decode_parts_headers(a), decode_parts_headers(b)) else {
        return false;
    };
    ha.len() == hb.len()
        && ha.iter().zip(&hb).all(|(x, y)| {
            x.mod_id == y.mod_id && x.component_id == y.component_id && x.size == y.size
        })
}

/// Iterates `(section_idx, payload)` entries stored in one `EntityPart::mods` blob.
fn iter_entity_mods(bytes: &[u8]) -> Result<Vec<(u16, &[u8])>, ()> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if bytes.len() < 2 {
        return Err(());
    }
    let count = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
    let mut pos = 2usize;
    let mut out = Vec::with_capacity(count.min(16));
    let mut prev_sec: Option<u16> = None;
    for _ in 0..count {
        if pos + 4 > bytes.len() {
            return Err(());
        }
        let sec_idx = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
        let len = usize::from(u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]));
        pos += 4;
        if prev_sec.is_some_and(|p| p >= sec_idx) || pos + len > bytes.len() {
            return Err(());
        }
        prev_sec = Some(sec_idx);
        out.push((sec_idx, &bytes[pos..pos + len]));
        pos += len;
    }
    if pos != bytes.len() {
        return Err(());
    }
    Ok(out)
}

/// Splits snapshot `all_peers` `sections` into:
/// - a compact `Parts::mod_components` header+digest blob (no row bytes), and
/// - one per-entity `EntityPart::mods` blob aligned 1:1 with `entity_ids`
///   (entities without rows share `empty_entity_mods()` with zero allocation).
pub fn split_sections_for_parts(
    sections: &[ComponentSection],
    entity_ids: &[SimId],
) -> (Arc<[u8]>, Vec<Arc<[u8]>>) {
    if sections.is_empty() {
        return (
            empty_sections_bytes(),
            vec![empty_entity_mods(); entity_ids.len()],
        );
    }
    let headers: Vec<PartsSectionHeader> = sections
        .iter()
        .map(|s| PartsSectionHeader {
            mod_id: s.mod_id.clone(),
            component_id: s.component_id.clone(),
            size: s.size,
            digest: section_digest(s.size, &s.rows),
        })
        .collect();
    let headers_blob = encode_parts_headers(&headers);

    let mut cursors = vec![0usize; sections.len()];
    let mut per_entity = Vec::with_capacity(entity_ids.len());
    let mut scratch: Vec<(u16, &[u8])> = Vec::with_capacity(sections.len().min(8));
    let mut buf = Vec::new();
    for &eid in entity_ids {
        scratch.clear();
        for (s_idx, section) in sections.iter().enumerate() {
            let c = &mut cursors[s_idx];
            while *c < section.rows.len() && section.rows[*c].0 < eid {
                *c += 1;
            }
            if *c < section.rows.len() && section.rows[*c].0 == eid {
                scratch.push((s_idx as u16, section.rows[*c].1.as_slice()));
                *c += 1;
            }
        }
        if scratch.is_empty() {
            per_entity.push(empty_entity_mods());
        } else {
            buf.clear();
            buf.extend_from_slice(&(scratch.len() as u16).to_le_bytes());
            for &(s_idx, payload) in &scratch {
                buf.extend_from_slice(&s_idx.to_le_bytes());
                buf.extend_from_slice(&(payload.len() as u16).to_le_bytes());
                buf.extend_from_slice(payload);
            }
            per_entity.push(Arc::from(buf.as_slice()));
        }
    }
    (headers_blob, per_entity)
}

type SectionRowTable<'a> = Vec<Vec<(SimId, &'a [u8])>>;

/// Collects per-section `(SimId, &[u8])` row slices from `entities[..].mods`.
/// Returns `Err(section_idx)` (or `Err(usize::MAX)` on malformed framing) if any
/// row references an invalid section or mismatches its declared size.
fn collect_section_rows<'a>(
    headers: &[PartsSectionHeader],
    entities: &'a [crate::EntityPart],
) -> Result<SectionRowTable<'a>, Option<usize>> {
    let mut tables: Vec<Vec<(SimId, &'a [u8])>> = vec![Vec::new(); headers.len()];
    for entity in entities {
        if entity.mods.is_empty() {
            continue;
        }
        let entries = iter_entity_mods(&entity.mods).map_err(|()| None)?;
        for (sec_idx, payload) in entries {
            let idx = usize::from(sec_idx);
            let Some(hdr) = headers.get(idx) else {
                return Err(None);
            };
            if !hdr.size.matches_len(payload.len()) {
                return Err(Some(idx));
            }
            tables[idx].push((entity.id, payload));
        }
    }
    Ok(tables)
}

fn encode_rows_refs(size: ComponentSize, rows: &[(SimId, &[u8])], out: &mut Writer) {
    out.u32(u32::try_from(rows.len()).expect("fewer than 2^32 component rows"));
    for &(id, bytes) in rows {
        out.u32(id.0);
        match size {
            ComponentSize::Fixed(n) => {
                debug_assert_eq!(bytes.len(), usize::from(n));
                out.bytes(bytes);
            }
            ComponentSize::Variable(max) => {
                debug_assert!(bytes.len() <= usize::from(max));
                out.u16(u16::try_from(bytes.len()).expect("component row fits u16"));
                out.bytes(bytes);
            }
        }
    }
}

fn section_digest_refs(size: ComponentSize, rows: &[(SimId, &[u8])]) -> [u8; 8] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(
        &u32::try_from(rows.len())
            .expect("fewer than 2^32 rows")
            .to_le_bytes(),
    );
    for &(id, bytes) in rows {
        hasher.update(&id.0.to_le_bytes());
        if let ComponentSize::Variable(_) = size {
            hasher.update(&(bytes.len() as u16).to_le_bytes());
        }
        hasher.update(bytes);
    }
    let full = hasher.finalize();
    let mut out = [0u8; 8];
    out.copy_from_slice(&full.as_bytes()[..8]);
    out
}

/// Recomputes compact `Parts::mod_components` section digests over `entities`
/// using the section layout in `template_headers` (used by interest culling).
pub fn recompute_parts_headers(
    template_headers: &[u8],
    entities: &[crate::EntityPart],
) -> Arc<[u8]> {
    if !has_mod_sections(template_headers) {
        return empty_sections_bytes();
    }
    let Ok(mut headers) = decode_parts_headers(template_headers) else {
        return Arc::from(template_headers);
    };
    let Ok(tables) = collect_section_rows(&headers, entities) else {
        return Arc::from(template_headers);
    };
    for (hdr, rows) in headers.iter_mut().zip(&tables) {
        hdr.digest = section_digest_refs(hdr.size, rows);
    }
    encode_parts_headers(&headers)
}

/// Appends the canonical full `encode_sections` byte stream reconstructed from
/// `(headers_blob, entities[..].mods)` into `out` (matching `Snapshot::encode_state`).
pub fn materialize_sections_from_parts(
    headers_blob: &[u8],
    entities: &[crate::EntityPart],
    out: &mut Vec<u8>,
) {
    if !has_mod_sections(headers_blob) {
        out.extend_from_slice(&0u16.to_le_bytes());
        return;
    }
    let Ok(headers) = decode_parts_headers(headers_blob) else {
        out.extend_from_slice(headers_blob);
        return;
    };
    let Ok(tables) = collect_section_rows(&headers, entities) else {
        out.extend_from_slice(headers_blob);
        return;
    };
    let mut w = Writer::default();
    w.u16(u16::try_from(headers.len()).expect("fewer than 2^16 component sections"));
    for (hdr, rows) in headers.iter().zip(&tables) {
        w.string(&hdr.mod_id);
        w.string(&hdr.component_id);
        encode_size(hdr.size, &mut w);
        w.bytes(&hdr.digest);
        encode_rows_refs(hdr.size, rows, &mut w);
    }
    out.extend_from_slice(&w.0);
}

/// Feeds the exact canonical `encode_sections` bytes reconstructed from
/// `(headers_blob, entities[..].mods)` into `hasher` so `Parts::hash()` equals
/// `Snapshot::hash()` bit-for-bit without allocating a full sections blob.
pub fn hash_sections_from_parts(
    headers_blob: &[u8],
    entities: &[crate::EntityPart],
    hasher: &mut blake3::Hasher,
) {
    if !has_mod_sections(headers_blob) {
        hasher.update(&0u16.to_le_bytes());
        return;
    }
    let Ok(headers) = decode_parts_headers(headers_blob) else {
        hasher.update(headers_blob);
        for e in entities {
            hasher.update(&e.mods);
        }
        return;
    };
    let Ok(tables) = collect_section_rows(&headers, entities) else {
        hasher.update(headers_blob);
        for e in entities {
            hasher.update(&e.mods);
        }
        return;
    };
    let mut hdr_buf = Writer::default();
    hasher.update(
        &u16::try_from(headers.len())
            .expect("fewer than 2^16 sections")
            .to_le_bytes(),
    );
    for (hdr, rows) in headers.iter().zip(&tables) {
        hdr_buf.0.clear();
        hdr_buf.string(&hdr.mod_id);
        hdr_buf.string(&hdr.component_id);
        encode_size(hdr.size, &mut hdr_buf);
        hdr_buf.bytes(&hdr.digest);
        hasher.update(&hdr_buf.0);
        hasher.update(
            &u32::try_from(rows.len())
                .expect("fewer than 2^32 rows")
                .to_le_bytes(),
        );
        for &(id, bytes) in rows {
            hasher.update(&id.0.to_le_bytes());
            if let ComponentSize::Variable(_) = hdr.size {
                hasher.update(&(bytes.len() as u16).to_le_bytes());
            }
            hasher.update(bytes);
        }
    }
}

/// Verifies every section's stored 8-byte BLAKE3 digest in `headers_blob` against
/// the rows carried in `entities[..].mods`, returning any corrupted sections for
/// `CodecError::Check` attribution.
pub fn verify_parts_components(
    headers_blob: &[u8],
    entities: &[crate::EntityPart],
) -> Vec<CorruptSection> {
    if !has_mod_sections(headers_blob) {
        return Vec::new();
    }
    let mut bad = Vec::new();
    let mut input = Reader::new("mod_components_headers", headers_blob);
    let Ok(count) = input.u16() else {
        return bad;
    };
    let mut headers = Vec::with_capacity(usize::from(count).min(64));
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
            return bad;
        };
        let Ok(digest) = input.array::<8>() else {
            bad.push(CorruptSection {
                mod_id,
                component_id,
            });
            return bad;
        };
        headers.push(PartsSectionHeader {
            mod_id,
            component_id,
            size,
            digest,
        });
    }
    let tables = match collect_section_rows(&headers, entities) {
        Ok(t) => t,
        Err(Some(idx)) => {
            if let Some(h) = headers.get(idx) {
                bad.push(CorruptSection {
                    mod_id: h.mod_id.clone(),
                    component_id: h.component_id.clone(),
                });
            }
            return bad;
        }
        Err(None) => {
            for h in &headers {
                bad.push(CorruptSection {
                    mod_id: h.mod_id.clone(),
                    component_id: h.component_id.clone(),
                });
            }
            return bad;
        }
    };
    for (hdr, rows) in headers.iter().zip(&tables) {
        if section_digest_refs(hdr.size, rows) != hdr.digest {
            bad.push(CorruptSection {
                mod_id: hdr.mod_id.clone(),
                component_id: hdr.component_id.clone(),
            });
        }
    }
    bad
}

/// Estimates changed component bytes per mod between two split `Parts` snapshots
/// (used by server `ModComponentBudget` warnings when rows live in `EntityPart::mods`).
pub fn parts_changed_mod_bytes(
    base_headers: &[u8],
    base_entities: &[crate::EntityPart],
    now_headers: &[u8],
    now_entities: &[crate::EntityPart],
) -> BTreeMap<String, usize> {
    if base_headers == now_headers {
        return BTreeMap::new();
    }
    let Ok(now_hdrs) = decode_parts_headers(now_headers) else {
        return BTreeMap::new();
    };
    let Ok(now_tables) = collect_section_rows(&now_hdrs, now_entities) else {
        return BTreeMap::new();
    };
    let base_parsed = decode_parts_headers(base_headers)
        .ok()
        .and_then(|h| collect_section_rows(&h, base_entities).ok().map(|t| (h, t)));

    let row_wire_bytes = |size: ComponentSize, len: usize| -> usize {
        4 + match size {
            ComponentSize::Fixed(_) => len,
            ComponentSize::Variable(_) => 2 + len,
        }
    };

    let mut changed: BTreeMap<String, usize> = BTreeMap::new();
    let mut base_by_key: BTreeMap<(&str, &str), (usize, &PartsSectionHeader)> = BTreeMap::new();
    if let Some((ref bh, _)) = base_parsed {
        for (idx, h) in bh.iter().enumerate() {
            base_by_key.insert((h.mod_id.as_str(), h.component_id.as_str()), (idx, h));
        }
    }

    let mut seen_keys = std::collections::BTreeSet::new();
    for (n_idx, nh) in now_hdrs.iter().enumerate() {
        let key = (nh.mod_id.as_str(), nh.component_id.as_str());
        seen_keys.insert(key);
        let now_rows = &now_tables[n_idx];
        let Some(&(b_idx, bh)) = base_by_key.get(&key) else {
            let bytes: usize = now_rows
                .iter()
                .map(|&(_, b)| row_wire_bytes(nh.size, b.len()))
                .sum();
            if bytes > 0 {
                *changed.entry(nh.mod_id.clone()).or_insert(0) += bytes;
            }
            continue;
        };
        if bh.size == nh.size && bh.digest == nh.digest {
            continue;
        }
        let base_rows = &base_parsed.as_ref().expect("base_parsed present").1[b_idx];
        let mut bi = 0usize;
        let mut ni = 0usize;
        let mut diff_bytes = 0usize;
        while bi < base_rows.len() && ni < now_rows.len() {
            let (bid, bbytes) = base_rows[bi];
            let (nid, nbytes) = now_rows[ni];
            match bid.cmp(&nid) {
                std::cmp::Ordering::Equal => {
                    if bbytes != nbytes {
                        diff_bytes += row_wire_bytes(nh.size, nbytes.len());
                    }
                    bi += 1;
                    ni += 1;
                }
                std::cmp::Ordering::Less => {
                    diff_bytes += 4;
                    bi += 1;
                }
                std::cmp::Ordering::Greater => {
                    diff_bytes += row_wire_bytes(nh.size, nbytes.len());
                    ni += 1;
                }
            }
        }
        while bi < base_rows.len() {
            diff_bytes += 4;
            bi += 1;
        }
        while ni < now_rows.len() {
            diff_bytes += row_wire_bytes(nh.size, now_rows[ni].1.len());
            ni += 1;
        }
        if diff_bytes > 0 {
            *changed.entry(nh.mod_id.clone()).or_insert(0) += diff_bytes;
        }
    }
    if let Some((ref bh, ref bt)) = base_parsed {
        for (idx, h) in bh.iter().enumerate() {
            let key = (h.mod_id.as_str(), h.component_id.as_str());
            if !seen_keys.contains(&key) && !bt[idx].is_empty() {
                *changed.entry(h.mod_id.clone()).or_insert(0) += bt[idx].len() * 4;
            }
        }
    }
    changed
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
    pub fn fill_move_components(&self, mod_indices: &[u32], out: &mut sim_world::MoveComponents) {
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

    /// Mirrors rows from `from_table` (`AuthorityOnly`) into `to_table`
    /// (`AllPeers`) for entities whose deterministic staggered phase lands on
    /// `tick` (`(tick + phase) % period_ticks == 0`). Used by `Stage::ModMirror`.
    pub fn mirror_staggered(
        &mut self,
        from_table: usize,
        to_table: usize,
        mod_index: u32,
        to_local: u16,
        tick: u64,
        period_ticks: u64,
    ) {
        if from_table == to_table
            || from_table >= self.tables.len()
            || to_table >= self.tables.len()
        {
            return;
        }
        let k = period_ticks.max(1);
        let phase_of = |entity: SimId| -> u64 {
            let mut x =
                (u64::from(mod_index) << 32) ^ (u64::from(to_local) << 16) ^ u64::from(entity.0);
            x ^= x >> 30;
            x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x ^= x >> 27;
            x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
            x ^= x >> 31;
            x % k
        };
        let due =
            |entity: SimId| -> bool { k == 1 || (tick.wrapping_add(phase_of(entity))) % k == 0 };

        // Collect updates/removals without aliasing two mutable slices of `self.tables`.
        let mut updates: Vec<(SimId, Vec<u8>)> = Vec::new();
        let mut removals: Vec<SimId> = Vec::new();
        {
            let src = &self.tables[from_table];
            let dst = &self.tables[to_table];
            let (mut si, mut di) = (0usize, 0usize);
            while si < src.len() || di < dst.len() {
                match (src.get(si), dst.get(di)) {
                    (Some((sid, sbytes)), Some((did, dbytes))) if sid == did => {
                        if due(*sid) && sbytes != dbytes {
                            updates.push((*sid, sbytes.clone()));
                        }
                        si += 1;
                        di += 1;
                    }
                    (Some((sid, sbytes)), Some((did, _))) if sid < did => {
                        if due(*sid) {
                            updates.push((*sid, sbytes.clone()));
                        }
                        si += 1;
                    }
                    (Some((sid, sbytes)), None) => {
                        if due(*sid) {
                            updates.push((*sid, sbytes.clone()));
                        }
                        si += 1;
                    }
                    (Some(_), Some((did, _))) | (None, Some((did, _))) => {
                        if due(*did) {
                            removals.push(*did);
                        }
                        di += 1;
                    }
                    (None, None) => break,
                }
            }
        }
        for (id, bytes) in updates {
            self.set_slice(to_table, id, &bytes);
        }
        for id in removals {
            self.remove(to_table, id);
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
