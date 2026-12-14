//! Synced and authority-only mod components, re-exported from [`sim_world::components`],
//! plus `EntityPart` delta helpers.

use std::collections::BTreeMap;
use std::sync::Arc;

use sim_core::SimId;
use sim_core::hooks::ComponentSize;
use sim_core::wire::{ByteReader as Reader, Writer};

pub use sim_world::components::*;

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
