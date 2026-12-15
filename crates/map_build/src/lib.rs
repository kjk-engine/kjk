//! Lazy builder and resolver provider for new KOTOR maps and Jedi Academy
//! rooms (plan sections 5.4, 5.9 and 5.10, decision D16).
//!
//! New maps are stored as recipes (`maps/<module>.toml`) and Jedi Academy room
//! cuts (`ja/cuts/<level>.toml`). [`MapProvider`] implements
//! [`vfs::provider::ResourceProvider`] so a [`vfs::resolver::Resolver`] lists
//! those maps alongside install and mod modules, mounts them at `.mod` rank,
//! reads source KOTOR rooms strictly from the stock install (decision D1),
//! builds rooms lazily on first access (finding 25) and caches built rooms in
//! kjk's content-addressed [`store::Store`] keyed by recipe, game, Jedi
//! Academy level digest and [`BUILDER_VERSION`] (finding 79).

pub mod cache;
pub mod copied;
pub mod ja;
pub mod ja_files;
pub mod kotor;
pub mod provider;

use std::collections::{BTreeMap, BTreeSet};

use level_data::cut::CutFile;
use level_data::map::{MapFile, RoomSource};

pub use ja::{BuiltJaLevel, BuiltJaRoom, BuiltSky, SKY_REACH, encode_tga, whole_lightmap};
pub use provider::{BuildStats, JaInstall, MapProvider, StockKotorSource};

/// Version of the map builder's output. Raising this constant invalidates
/// every cached room in `store` so fixes to the builder always take effect.
pub const BUILDER_VERSION: u32 = 1;

/// Domain tag for the `maps_sim` section of `sim_profile_digest`.
pub const MAPS_SIM_DOMAIN: &str = "kjk-maps-sim-v1";

/// Every normalized Jedi Academy level path (such as `maps/t1_sour.bsp`)
/// named by any room across `maps`, sorted.
pub fn referenced_ja_levels(maps: &BTreeMap<String, MapFile>) -> BTreeSet<String> {
    let mut levels = BTreeSet::new();
    for map in maps.values() {
        for room in &map.rooms {
            if let RoomSource::Ja { level, .. } = &room.source {
                levels.insert(ja_files::level_path(level));
            }
        }
    }
    levels
}

/// Computes the lowercase 64-character BLAKE3 hex digest of the installed
/// Jedi Academy level `level` from `files`.
pub fn ja_level_digest(files: &ja_files::Files<'_>, level: &str) -> Result<String, String> {
    let path = ja_files::level_path(level);
    let bytes = files
        .read(&path)
        .ok_or_else(|| format!("{path}: not in Jedi Academy's archives"))?;
    Ok(ja::level_digest(&bytes))
}

/// Verifies that the installed Jedi Academy level named by `cut` has the
/// BLAKE3 digest `cut.digest`. Returns the verified digest on match, or an
/// error naming the level when missing or mismatched (decision D25).
pub fn check_ja_cut_digest(files: &ja_files::Files<'_>, cut: &CutFile) -> Result<String, String> {
    let path = ja_files::level_path(&cut.level);
    let actual = ja_level_digest(files, &path)?;
    if !cut.digest.eq_ignore_ascii_case(&actual) {
        return Err(format!(
            "The installed {path} is not the file its rooms were cut from (installed digest {actual}, cut expects {}).",
            cut.digest
        ));
    }
    Ok(actual)
}

/// Computes and verifies the installed Jedi Academy level digest for every
/// level referenced by `maps` against `cuts` (indexed by normalized level path
/// or file stem). Returns a map from normalized level path to 64-char hex
/// BLAKE3 digest suitable for [`maps_sim_digest`].
pub fn collect_ja_level_digests(
    files: &ja_files::Files<'_>,
    maps: &BTreeMap<String, MapFile>,
    cuts: &BTreeMap<String, CutFile>,
) -> Result<BTreeMap<String, String>, String> {
    let cuts_by_path: BTreeMap<String, &CutFile> = cuts
        .values()
        .map(|cut| (ja_files::level_path(&cut.level), cut))
        .collect();
    let mut digests = BTreeMap::new();
    for level in referenced_ja_levels(maps) {
        let cut = cuts_by_path
            .get(&level)
            .ok_or_else(|| format!("{level}: no cut file found in ja/cuts/ for this level"))?;
        let digest = check_ja_cut_digest(files, cut)?;
        digests.insert(level, digest);
    }
    Ok(digests)
}

/// Computes the `maps_sim` simulation digest for `sim_profile_digest`
/// (plan section 5.7).
///
/// Hashes every map recipe without its sky (`MapFile::sim_digest`), every
/// Jedi Academy cut those recipes reference (`CutFile::sim_digest`), and the
/// digest of each installed Jedi Academy level those cuts come from. Returns
/// `None` when `maps` is empty so profiles without new maps write no section
/// and keep their baseline digests unchanged.
pub fn maps_sim_digest(
    maps: &BTreeMap<String, MapFile>,
    cuts: &BTreeMap<String, CutFile>,
    ja_level_digests: &BTreeMap<String, String>,
) -> Option<[u8; 32]> {
    if maps.is_empty() {
        return None;
    }
    let normalized_maps: BTreeMap<String, &MapFile> = maps
        .iter()
        .map(|(module, map)| (module.to_ascii_lowercase(), map))
        .collect();
    let cuts_by_path: BTreeMap<String, &CutFile> = cuts
        .values()
        .map(|cut| (ja_files::level_path(&cut.level), cut))
        .collect();
    let digests_by_path: BTreeMap<String, String> = ja_level_digests
        .iter()
        .map(|(level, digest)| (ja_files::level_path(level), digest.to_ascii_lowercase()))
        .collect();

    let mut hasher = blake3::Hasher::new();
    hasher.update(MAPS_SIM_DOMAIN.as_bytes());
    hasher.update(&[0]);
    hasher.update(&(normalized_maps.len() as u64).to_le_bytes());
    for (module, map) in &normalized_maps {
        hasher.update(&(module.len() as u64).to_le_bytes());
        hasher.update(module.as_bytes());
        hasher.update(&map.sim_digest());
    }

    let referenced = referenced_ja_levels(maps);
    hasher.update(&(referenced.len() as u64).to_le_bytes());
    for level in referenced {
        hasher.update(&(level.len() as u64).to_le_bytes());
        hasher.update(level.as_bytes());
        match cuts_by_path.get(&level) {
            Some(cut) => {
                hasher.update(&[1]);
                hasher.update(&cut.sim_digest());
            }
            None => {
                hasher.update(&[0]);
            }
        }
        match digests_by_path.get(&level) {
            Some(digest) => {
                hasher.update(&[1]);
                hasher.update(&(digest.len() as u64).to_le_bytes());
                hasher.update(digest.as_bytes());
            }
            None => {
                hasher.update(&[0]);
            }
        }
    }
    Some(*hasher.finalize().as_bytes())
}
