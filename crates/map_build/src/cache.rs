//! Content-addressed store caching for built map rooms (plan sections 5.9
//! and 5.10, finding 79).
//!
//! Every cache entry is keyed by:
//! - `builder_version` (defaults to [`crate::BUILDER_VERSION`]),
//! - the target game (`k1` or `tsl`, preventing K1/TSL collisions),
//! - the module name, room index, `own_light` flag and [`MapRoom`] recipe,
//! - the source identity (stock KOTOR room files' identity, or the Jedi
//!   Academy [`CutFile::sim_digest`] and installed level BLAKE3 digest).

use std::sync::Arc;

use fmt_odyssey::ResType;
use level_data::cut::CutFile;
use level_data::map::{MapRoom, RoomSource};
use store::{Key, Store};
use vfs::Game;
use vfs::provider::ProvidedResource;

const MAGIC: &[u8; 8] = b"KJKMAPR1";

/// The store kind folder for cached rooms of `game` built by `builder_version`.
pub fn store_kind(game: Game, builder_version: u32) -> String {
    format!("map-build/{}/rooms-v{builder_version}", game.key())
}

/// Computes the content-addressed store key for one built room.
#[allow(clippy::too_many_arguments)]
pub fn room_key(
    builder_version: u32,
    game: Game,
    module: &str,
    room_index: usize,
    own_light: bool,
    room: &MapRoom,
    cut: Option<&CutFile>,
    source_identity: &[u8],
) -> Key {
    let mut recipe = Vec::new();
    recipe.extend_from_slice(&builder_version.to_le_bytes());
    recipe.extend_from_slice(game.key().as_bytes());
    recipe.push(0);
    recipe.extend_from_slice(module.to_ascii_lowercase().as_bytes());
    recipe.push(0);
    recipe.extend_from_slice(&(room_index as u64).to_le_bytes());
    recipe.push(u8::from(own_light));
    match &room.source {
        RoomSource::Kotor { model } => {
            recipe.push(1);
            recipe.extend_from_slice(model.to_ascii_lowercase().as_bytes());
        }
        RoomSource::Ja { level, room: name } => {
            recipe.push(2);
            recipe.extend_from_slice(level.to_ascii_lowercase().as_bytes());
            recipe.push(0);
            recipe.extend_from_slice(name.as_bytes());
        }
    }
    recipe.push(0);
    for value in room
        .from
        .iter()
        .chain(&room.position)
        .chain(std::iter::once(&room.yaw))
    {
        // Canonicalize -0.0 to 0.0 so identical placements share keys.
        let bits = if *value == 0.0 {
            0.0f32.to_bits()
        } else {
            value.to_bits()
        };
        recipe.extend_from_slice(&bits.to_le_bytes());
    }
    recipe.push(u8::from(room.dry));
    let cut_digest = cut.map(CutFile::sim_digest);
    let cut_slice: &[u8] = match &cut_digest {
        Some(digest) => digest,
        None => &[],
    };
    Key::of(
        &format!("map-build-room-v{builder_version}"),
        &[game.key().as_bytes(), &recipe, cut_slice, source_identity],
    )
}

/// Encodes a room's resources into a binary bundle for the store.
/// Returns `None` if any resource name exceeds `u16::MAX` bytes, any
/// payload exceeds `u32::MAX` bytes, or the entry count exceeds `u32::MAX`.
pub fn encode_bundle(resources: &[ProvidedResource]) -> Option<Vec<u8>> {
    let count = u32::try_from(resources.len()).ok()?;
    let total_data: usize = resources
        .iter()
        .map(|item| 2 + item.resref.len() + 4 + 4 + item.bytes.len())
        .sum();
    let mut out = Vec::with_capacity(MAGIC.len() + 4 + total_data);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&count.to_le_bytes());
    for item in resources {
        let name = item.resref.as_bytes();
        let name_len = u16::try_from(name.len()).ok()?;
        let data_len = u32::try_from(item.bytes.len()).ok()?;
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&item.restype.0.to_le_bytes());
        out.extend_from_slice(&data_len.to_le_bytes());
        out.extend_from_slice(&item.bytes);
    }
    Some(out)
}

/// Decodes a binary bundle from the store. Returns `None` on any format or
/// truncation error so callers rebuild cleanly on cache corruption.
pub fn decode_bundle(bytes: &[u8]) -> Option<Vec<ProvidedResource>> {
    if bytes.len() < MAGIC.len() + 4 || &bytes[..MAGIC.len()] != MAGIC {
        return None;
    }
    let mut cursor = MAGIC.len();
    let count = u32::from_le_bytes(bytes[cursor..cursor + 4].try_into().ok()?) as usize;
    cursor += 4;
    let mut out = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        let name_len = u16::from_le_bytes(bytes.get(cursor..cursor + 2)?.try_into().ok()?) as usize;
        cursor += 2;
        let name_bytes = bytes.get(cursor..cursor + name_len)?;
        let resref = std::str::from_utf8(name_bytes).ok()?.to_string();
        cursor += name_len;
        let restype = ResType(u32::from_le_bytes(
            bytes.get(cursor..cursor + 4)?.try_into().ok()?,
        ));
        cursor += 4;
        let data_len = u32::from_le_bytes(bytes.get(cursor..cursor + 4)?.try_into().ok()?) as usize;
        cursor += 4;
        let data = bytes.get(cursor..cursor + data_len)?;
        cursor += data_len;
        out.push(ProvidedResource {
            resref,
            restype,
            bytes: Arc::from(data),
        });
    }
    (cursor == bytes.len()).then_some(out)
}

/// Looks up a cached room bundle in `store`.
pub fn get_bundle(store: &Store, kind: &str, key: &Key) -> Option<Vec<ProvidedResource>> {
    let bytes = store.get(kind, key)?;
    decode_bundle(&bytes)
}

/// Writes a room bundle into `store`, ignoring store I/O errors so a read-only
/// cache never blocks playing a map.
pub fn put_bundle(store: &Store, kind: &str, key: &Key, resources: &[ProvidedResource]) {
    if let Some(encoded) = encode_bundle(resources) {
        let _ = store.put(kind, key, &encoded);
    }
}
