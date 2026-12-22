//! A digest of the game data an install gives the runtime. Two machines with
//! the same fingerprint read the same bytes for every resource; the per-group
//! digests say where two installs differ.
//!
//! Covered: exactly the files the resolvers read (see `covered`), the
//! Steam Workshop items' with the game folder's (`covered_in_item`), and
//! the items' load order. Player data, configs and executables are not game
//! data here and are left out. So is a Jedi Academy archive that holds only
//! menus (`menus_archive`).
//! Every covered file is hashed whole with BLAKE3. The per-file hash is
//! cached by (path, size, modification time), so a second run reads only
//! what changed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::{DirIndex, Game};

/// Bump when the covered set or the canonical form changes: old cache files
/// and fingerprints then stop matching instead of silently agreeing.
pub const VERSION: &str = "kjk-fingerprint v1";

/// Header written at the top of the companion override additive-TXI cache file.
pub const ADDITIVE_CACHE_VERSION: &str = "kjk-additive-txi-cache v1";

/// Path of the companion override additive-TXI cache file beside `cache`.
///
/// Keeping additive flags in a sidecar file leaves the main fingerprint cache
/// in its 4-column `kjk-fingerprint v1` format so older `kjk` binaries that
/// share the store never skip override rows or re-hash override files.
pub fn additive_cache_path(cache: &Path) -> PathBuf {
    let mut os = cache.as_os_str().to_os_string();
    os.push(".additive");
    PathBuf::from(os)
}

const KOTOR_FILES: &[&str] = &["chitin.key", "dialog.tlk", "patch.erf"];
const KOTOR_FOLDERS: &[&str] = &[
    "data/",
    "modules/",
    "override/",
    "lips/",
    "rims/",
    "texturepacks/",
    "streammusic/",
    "streamsounds/",
    "streamwaves/",
    "streamvoice/",
    "movies/",
];

/// Whether a lowercased path relative to the data root is game data that the
/// runtime reads.
pub fn covered(game: Game, key: &str) -> bool {
    match game {
        Game::Kotor1 | Game::Kotor2 => {
            if let Some(rest) = key.strip_prefix("override/") {
                return crate::resolver::read_from_override(game, rest);
            }
            let name = key.rsplit('/').next().unwrap_or(key);
            (KOTOR_FILES.contains(&key) || KOTOR_FOLDERS.iter().any(|dir| key.starts_with(dir)))
                && !crate::system_file(name)
        }
        Game::JediAcademy => key.strip_prefix("base/").is_some_and(crate::ja::game_data),
    }
}

/// Whether the file at `key` is a Jedi Academy archive that holds only
/// menus (`ja::menus_only`). Such an archive is left out of the
/// fingerprint, so a Mac and a Windows install of the game match.
fn menus_archive(game: Game, key: &str, path: &Path) -> bool {
    game == Game::JediAcademy
        && key.strip_prefix("base/").is_some_and(crate::ja::root_pk3)
        && crate::ja::menus_only(path)
}

/// Whether a lowercased path inside a Workshop item's folder is game data
/// the game reads from it: its `override/` top level (as the resolver
/// takes it), `dialog.tlk`, and its modules, lips, movies and stream
/// folders (`GetOverridePath`'s callers).
pub fn covered_in_item(key: &str) -> bool {
    if let Some(rest) = key.strip_prefix("override/") {
        return crate::resolver::read_from_item_override(rest);
    }
    let name = key.rsplit('/').next().unwrap_or(key);
    (key == "dialog.tlk" || ITEM_FOLDERS.iter().any(|dir| key.starts_with(dir)))
        && !crate::system_file(name)
}

const ITEM_FOLDERS: &[&str] = &[
    "modules/",
    "lips/",
    "movies/",
    "streammusic/",
    "streamsounds/",
    "streamvoice/",
    "streamwaves/",
];

/// The most groups a world names (`WorldData::groups`), as many as a join
/// handshake carries per game.
pub const MAX_WORLD_GROUPS: usize = 8;

/// The world group of the Workshop items past the ones that fit in
/// `MAX_WORLD_GROUPS` with the game folder's groups.
pub const LATER_WORKSHOP_ITEMS: &str = "workshop/later";

/// The group a covered file is digested in: its first path component (the
/// file name, for files at the root); a Workshop item's file, its first
/// path component in the item, after the item's label
/// (`workshop/485537937/override`). JA's loaded PK3s are groups of their
/// own (`base/assets0.pk3`), the first `MAX_WORLD_GROUPS - 1` in name
/// order, so a refusal names the archive that differs; the rest of `base/`
/// is `base`.
fn group_of<'a>(game: Game, key: &'a str, own: &[&str]) -> &'a str {
    if game == Game::JediAcademy && own.contains(&key) {
        return key;
    }
    let first = |key: &'a str| key.split_once('/').map_or(key, |(first, _)| first);
    match key
        .strip_prefix("workshop/")
        .and_then(|rest| rest.split_once('/'))
    {
        Some((id, rest)) => &key[..("workshop/".len() + id.len() + 1 + first(rest).len())],
        None => first(key),
    }
}

/// The groups a game's worlds are built from (its tables, modules,
/// overrides; JA's `base/` with the animations): two machines that differ
/// there may build different worlds. Sounds, voices, movies and texture
/// packs are not among them, nor `dialog.tlk`: its lines are what a player
/// reads, the host's scripts decide what they do, and the lines a level
/// reads are in its digest (`sim::script::Library::with_talk`). Aspyr's
/// Mac table differs from the Windows one in 47 lines. Levels read only
/// the 46 blank ones, and a blank line reads the same in both tables.
pub fn world_group(game: Game, group: &str) -> bool {
    match game {
        Game::Kotor1 | Game::Kotor2 => matches!(
            group,
            "chitin.key" | "data" | "modules" | "override" | "patch.erf" | "rims"
        ),
        Game::JediAcademy => group == "base" || group.starts_with("base/"),
    }
}

/// What a world file at `key` in a Workshop item vies for with another
/// item's copy, or `None` for a file outside the world groups. Which of two
/// items loads last decides only what they both hold: an override resource
/// (by its name, any type of it, as a texture's TGA and TPC stand for each
/// other) or a module (its `.mod`, `.rim`, `_s.rim` and `_dlg.erf` alike).
fn contest(game: Game, key: &str) -> Option<String> {
    let (part, rest) = key.split_once('/')?;
    if !world_group(game, part) {
        return None;
    }
    let stem = rest.rsplit_once('.').map_or(rest, |(stem, _)| stem);
    let stem = match part {
        "modules" => ["_s", "_dlg"]
            .iter()
            .find_map(|suffix| stem.strip_suffix(suffix))
            .unwrap_or(stem),
        _ => stem,
    };
    Some(format!("{part}/{stem}"))
}

/// For each Workshop item, the items loaded before it that hold some of
/// the same world data (`contest`), by id: the load order as far as it
/// changes what the resolver serves. Items holding nothing in common load
/// the same world in any order.
fn beneath(game: Game, index: &DirIndex) -> BTreeMap<u64, BTreeSet<u64>> {
    let claims: Vec<(u64, BTreeSet<String>)> = index
        .workshop()
        .iter()
        .map(|item| {
            let keys = item
                .files
                .iter()
                .filter(|(key, _)| covered_in_item(key))
                .filter_map(|(key, _)| contest(game, key))
                .collect();
            (item.id, keys)
        })
        .collect();
    claims
        .iter()
        .enumerate()
        .map(|(place, (id, mine))| {
            let under = claims[..place]
                .iter()
                .filter(|(_, theirs)| !mine.is_disjoint(theirs))
                .map(|(other, _)| *other)
                .collect();
            (*id, under)
        })
        .collect()
}

/// Whether a covered file at `key` (`workshop/<id>/...` for a Workshop item)
/// can affect simulation state. Non-override world groups (`chitin.key`,
/// `data/`, `modules/`, `patch.erf`, `rims/`, JA `base/`) always count; inside
/// `override/` only files whose resource type passes
/// `fmt_odyssey::is_sim_restype` (default-strict for unknown extensions) count.
pub fn is_sim_world_file(game: Game, key: &str) -> bool {
    let in_item = key
        .strip_prefix("workshop/")
        .and_then(|rest| rest.split_once('/'))
        .map(|(_, rest)| rest);
    let rel = in_item.unwrap_or(key);
    match game {
        Game::Kotor1 | Game::Kotor2 => {
            if let Some(rest) = rel.strip_prefix("override/") {
                let name = rest.rsplit('/').next().unwrap_or(rest);
                let Some((_, ext)) = name.rsplit_once('.') else {
                    return true;
                };
                match fmt_odyssey::ResType::from_extension(ext) {
                    Some(rt) => fmt_odyssey::is_sim_restype(rt),
                    None => true,
                }
            } else {
                true
            }
        }
        Game::JediAcademy => true,
    }
}

/// Like [`contest`], but skips presentation-only `override/` files so
/// texture/audio-only Workshop items do not alter `sim_world` when reordered.
fn sim_contest(game: Game, key: &str) -> Option<String> {
    if !is_sim_world_file(game, key) {
        return None;
    }
    contest(game, key)
}

/// Like [`beneath`], restricted to simulation-affecting Workshop files.
fn sim_beneath(game: Game, index: &DirIndex) -> BTreeMap<u64, BTreeSet<u64>> {
    let claims: Vec<(u64, BTreeSet<String>)> = index
        .workshop()
        .iter()
        .map(|item| {
            let keys = item
                .files
                .iter()
                .filter(|(key, _)| covered_in_item(key))
                .filter_map(|(key, _)| sim_contest(game, key))
                .collect();
            (item.id, keys)
        })
        .collect();
    claims
        .iter()
        .enumerate()
        .map(|(place, (id, mine))| {
            let under = claims[..place]
                .iter()
                .filter(|(_, theirs)| !mine.is_disjoint(theirs))
                .map(|(other, _)| *other)
                .collect();
            (*id, under)
        })
        .collect()
}

/// Scans `override/` and Workshop `override/` for loose `.txi` and `.tpc`
/// textures, reading cached additive flags from `additive_rows` when available
/// and falling back to seek-based TXI inspection on a cache miss. Returns
/// `(override_txi_flags, override_tpc_flags, additive_txi_diffs)` where
/// `additive_txi_diffs` contains only stems whose effective additive flag
/// differs from the stock layers of `index`.
fn scan_override_additive_txi(
    game: Game,
    index: &DirIndex,
    additive_rows: &mut BTreeMap<String, AdditiveCacheRow>,
    additive_dirty: &mut bool,
    scope: Scope,
) -> (
    BTreeMap<String, bool>,
    BTreeMap<String, bool>,
    BTreeMap<String, bool>,
) {
    if game == Game::JediAcademy {
        return (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
    }
    let mut txi_flags: BTreeMap<String, bool> = BTreeMap::new();
    let mut tpc_flags: BTreeMap<String, bool> = BTreeMap::new();
    let mut seen_keys: BTreeSet<String> = BTreeSet::new();

    let mut read_flag = |cache_key: &str,
                         rt: fmt_odyssey::ResType,
                         path: &Path,
                         size: u64,
                         modified: Option<u128>|
     -> Option<bool> {
        let (size, modified) = resolve_meta(path, size, modified).ok()?;
        seen_keys.insert(cache_key.to_string());
        if let Some(row) = additive_rows
            .get(cache_key)
            .filter(|row| row.size == size && row.modified == modified)
        {
            return Some(row.additive);
        }
        if scope == Scope::Cached {
            return None;
        }
        let flag =
            crate::resolver::cached_path_sets_additive_blending(rt, path, size, Some(modified))
                .ok()?;
        additive_rows.insert(
            cache_key.to_string(),
            AdditiveCacheRow {
                size,
                modified,
                additive: flag,
            },
        );
        *additive_dirty = true;
        Some(flag)
    };

    // Game `override/`: top-level files beat subfolders, and alphabetical first
    // wins within the same level, matching `Resolver::folder`.
    let mut base_entries: Vec<(&str, &str, &Path, u64, Option<u128>)> = index
        .iter_with_meta()
        .filter(|(key, _, _, _)| covered(game, key))
        .filter_map(|(key, path, size, modified)| {
            let rest = key.strip_prefix("override/")?;
            Some((rest, key, path, size, modified))
        })
        .collect();
    base_entries.sort_by_key(|(rest, _, _, _, _)| (rest.contains('/'), *rest));
    for (rest, cache_key, path, size, modified) in base_entries {
        let name = rest.rsplit('/').next().unwrap_or(rest);
        let Some((stem, ext)) = name.rsplit_once('.') else {
            continue;
        };
        let Some(rt) = fmt_odyssey::ResType::from_extension(ext) else {
            continue;
        };
        if !matches!(rt, fmt_odyssey::ResType::TXI | fmt_odyssey::ResType::TPC) {
            continue;
        }
        let stem_lower = stem.to_ascii_lowercase();
        let target = match rt {
            fmt_odyssey::ResType::TXI => &mut txi_flags,
            fmt_odyssey::ResType::TPC => &mut tpc_flags,
            _ => continue,
        };
        if target.contains_key(&stem_lower) {
            continue;
        }
        if let Some(flag) = read_flag(cache_key, rt, path, size, modified) {
            target.insert(stem_lower, flag);
        }
    }

    // Workshop `override/` layers overwrite lower layers in ascending order.
    for item in index.workshop() {
        let label = item.label();
        let mut item_txi: BTreeMap<String, bool> = BTreeMap::new();
        let mut item_tpc: BTreeMap<String, bool> = BTreeMap::new();
        for (key, path, size, modified) in item.files.iter_with_meta() {
            if !covered_in_item(key) {
                continue;
            }
            let Some(rest) = key.strip_prefix("override/") else {
                continue;
            };
            let name = rest.rsplit('/').next().unwrap_or(rest);
            let Some((stem, ext)) = name.rsplit_once('.') else {
                continue;
            };
            let Some(rt) = fmt_odyssey::ResType::from_extension(ext) else {
                continue;
            };
            if !matches!(rt, fmt_odyssey::ResType::TXI | fmt_odyssey::ResType::TPC) {
                continue;
            }
            let stem_lower = stem.to_ascii_lowercase();
            let target = match rt {
                fmt_odyssey::ResType::TXI => &mut item_txi,
                fmt_odyssey::ResType::TPC => &mut item_tpc,
                _ => continue,
            };
            if target.contains_key(&stem_lower) {
                continue;
            }
            let cache_key = format!("{label}/{key}");
            if let Some(flag) = read_flag(&cache_key, rt, path, size, modified) {
                target.insert(stem_lower, flag);
            }
        }
        txi_flags.extend(item_txi);
        tpc_flags.extend(item_tpc);
    }

    if scope != Scope::Cached {
        let before = additive_rows.len();
        additive_rows.retain(|key, _| seen_keys.contains(key));
        if additive_rows.len() != before {
            *additive_dirty = true;
        }
    }

    if txi_flags.is_empty() && tpc_flags.is_empty() {
        return (txi_flags, tpc_flags, BTreeMap::new());
    }
    let stock = crate::resolver::StockTxiLookup::from_index(game, index);
    let diffs = crate::resolver::diff_additive_txi(&txi_flags, &tpc_flags, Some(&stock));
    (txi_flags, tpc_flags, diffs)
}

#[derive(Debug)]
pub struct Fingerprint {
    pub game: Game,
    /// The Workshop items covered, in load order (`DirIndex::workshop`).
    pub workshop: Vec<u64>,
    /// Each Workshop item's items loaded before it that hold some of the
    /// same world data (`beneath`).
    pub beneath: BTreeMap<u64, BTreeSet<u64>>,
    /// Like `beneath`, restricted to simulation-affecting files (`sim_beneath`).
    pub sim_beneath: BTreeMap<u64, BTreeSet<u64>>,
    /// BLAKE3, hex.
    pub digest: String,
    pub files: usize,
    pub bytes: u64,
    /// First path component (or the file name, for files at the root) to
    /// (digest, file count).
    pub groups: BTreeMap<String, (String, usize)>,
    /// Like `groups`, filtering `override/` and Workshop `override/` files to
    /// simulation-affecting resource types (`is_sim_world_file`).
    pub sim_groups: BTreeMap<String, (String, usize)>,
    /// Winning loose `.txi` additive flags from `override/` and Workshop `override/`.
    pub override_txi_flags: BTreeMap<String, bool>,
    /// Winning `.tpc` embedded TXI additive flags from `override/` and Workshop `override/`.
    pub override_tpc_flags: BTreeMap<String, bool>,
    /// Sorted lowercased texture stems in `override/` or Workshop `override/`
    /// whose effective additive blending flag differs from the stock layers,
    /// mapped to their effective additive flag.
    pub additive_txi_diffs: BTreeMap<String, bool>,
    pub hashed: usize,
    pub cached: usize,
}

/// What two machines compare before they share a world: the digest of
/// the world's groups (`world_group`) and each one's digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldData {
    pub digest: [u8; 32],
    pub groups: Vec<(String, [u8; 32])>,
}

impl Fingerprint {
    /// The part of the data a shared world is built from: the game
    /// folder's world groups, and each Workshop item's world groups as one
    /// group named by the item (`workshop/485537937`), in id order, whose
    /// digest has the items loaded before it that hold some of the same
    /// world data (`beneath`), so a refusal names an item that differs or
    /// moved past another it vies with. Two players who subscribed to the
    /// same items in another order (Steam's list is per account, the newest
    /// first) share a world unless that order changes what is served.
    /// Past `MAX_WORLD_GROUPS`, the later items share one group
    /// (`LATER_WORKSHOP_ITEMS`).
    pub fn world(&self) -> WorldData {
        let bytes =
            |digest: &str| blake3::Hash::from_hex(digest).map_or([0; 32], |hash| *hash.as_bytes());
        let mut groups: Vec<(String, [u8; 32])> = self
            .groups
            .iter()
            .filter(|(group, _)| !group.starts_with("workshop/") && world_group(self.game, group))
            .map(|(group, (digest, _))| (group.clone(), bytes(digest)))
            .collect();
        // Each item with world data: its label, and a digest of its world
        // groups and the items beneath it.
        let mut ids = self.workshop.clone();
        ids.sort_unstable();
        let items: Vec<(String, [u8; 32])> = ids
            .iter()
            .filter_map(|id| {
                let label = format!("workshop/{id}");
                let prefix = format!("{label}/");
                let parts: Vec<(&str, [u8; 32])> = self
                    .groups
                    .iter()
                    .filter_map(|(group, (digest, _))| {
                        let part = group.strip_prefix(&prefix)?;
                        world_group(self.game, part).then(|| (part, bytes(digest)))
                    })
                    .collect();
                (!parts.is_empty()).then_some((*id, label, parts))
            })
            .map(|(id, label, parts)| {
                let mut hasher = blake3::Hasher::new();
                hasher.update(format!("{VERSION}\n{label}\n").as_bytes());
                for under in self.beneath.get(&id).into_iter().flatten() {
                    hasher.update(format!("over {under}\n").as_bytes());
                }
                for (part, digest) in parts {
                    hasher.update(part.as_bytes());
                    hasher.update(b"\n");
                    hasher.update(&digest);
                }
                (label, *hasher.finalize().as_bytes())
            })
            .collect();
        let room = MAX_WORLD_GROUPS.saturating_sub(groups.len());
        let own = if items.len() > room {
            room.saturating_sub(1)
        } else {
            items.len()
        };
        let mut later = blake3::Hasher::new();
        for (place, (label, digest)) in items.iter().enumerate() {
            if place < own {
                groups.push((label.clone(), *digest));
            } else {
                later.update(digest);
            }
        }
        if items.len() > own {
            groups.push((
                LATER_WORKSHOP_ITEMS.to_string(),
                *later.finalize().as_bytes(),
            ));
        }
        let mut whole = blake3::Hasher::new();
        whole.update(format!("{VERSION}\nworld {}\n", self.game.key()).as_bytes());
        for (group, digest) in &groups {
            whole.update(group.as_bytes());
            whole.update(b"\n");
            whole.update(digest);
        }
        WorldData {
            digest: *whole.finalize().as_bytes(),
            groups,
        }
    }

    /// Simulation-only world data for multiplayer join handshakes
    /// (`Credentials::games`). Uses a distinct domain tag (`kjk-sim-world-v1`),
    /// excludes presentation-only files in `override/` and Workshop `override/`,
    /// omits Workshop items that contribute zero sim files, and includes sorted
    /// texture stems whose TXI sets `blending additive`.
    ///
    /// Local caches (`Bakes::world`, `import_verbs`, `patcher/src/cache.rs`)
    /// continue using [`Self::world`] unchanged.
    pub fn sim_world(&self) -> WorldData {
        self.sim_world_with_additive_diffs(&self.additive_txi_diffs)
    }

    /// Like [`Self::sim_world`], folding in an explicit map of `(stem,
    /// effective_additive)` diffs against the stock layers (for profiles that
    /// add mod overlays on top of `override/` and Workshop).
    pub fn sim_world_with_additive_diffs(&self, diffs: &BTreeMap<String, bool>) -> WorldData {
        let bytes =
            |digest: &str| blake3::Hash::from_hex(digest).map_or([0; 32], |hash| *hash.as_bytes());
        let mut groups: Vec<(String, [u8; 32])> = self
            .sim_groups
            .iter()
            .filter(|(group, _)| !group.starts_with("workshop/") && world_group(self.game, group))
            .map(|(group, (digest, _))| (group.clone(), bytes(digest)))
            .collect();
        let mut ids = self.workshop.clone();
        ids.sort_unstable();
        let items: Vec<(String, [u8; 32])> = ids
            .iter()
            .filter_map(|id| {
                let label = format!("workshop/{id}");
                let prefix = format!("{label}/");
                let parts: Vec<(&str, [u8; 32])> = self
                    .sim_groups
                    .iter()
                    .filter_map(|(group, (digest, _))| {
                        let part = group.strip_prefix(&prefix)?;
                        world_group(self.game, part).then(|| (part, bytes(digest)))
                    })
                    .collect();
                (!parts.is_empty()).then_some((*id, label, parts))
            })
            .map(|(id, label, parts)| {
                let mut hasher = blake3::Hasher::new();
                hasher.update(format!("kjk-sim-world-v1\n{label}\n").as_bytes());
                for under in self.sim_beneath.get(&id).into_iter().flatten() {
                    hasher.update(format!("over {under}\n").as_bytes());
                }
                for (part, digest) in parts {
                    hasher.update(part.as_bytes());
                    hasher.update(b"\n");
                    hasher.update(&digest);
                }
                (label, *hasher.finalize().as_bytes())
            })
            .collect();
        let room = MAX_WORLD_GROUPS.saturating_sub(groups.len());
        let own = if items.len() > room {
            room.saturating_sub(1)
        } else {
            items.len()
        };
        let mut later = blake3::Hasher::new();
        for (place, (label, digest)) in items.iter().enumerate() {
            if place < own {
                groups.push((label.clone(), *digest));
            } else {
                later.update(digest);
            }
        }
        if items.len() > own {
            groups.push((
                LATER_WORKSHOP_ITEMS.to_string(),
                *later.finalize().as_bytes(),
            ));
        }
        let mut whole = blake3::Hasher::new();
        whole.update(format!("kjk-sim-world-v1\nworld {}\n", self.game.key()).as_bytes());
        for (group, digest) in &groups {
            whole.update(group.as_bytes());
            whole.update(b"\n");
            whole.update(digest);
        }
        WorldData {
            digest: *whole.finalize().as_bytes(),
            groups,
        }
        .with_additive_txi(diffs)
    }
}

/// The world group of what KOTOR 2 lends KOTOR 1's data (`crate::lent`).
pub const LENT_GROUP: &str = crate::lent::LENT;
/// The world group of active virtual profile mod overlays (`crate::profile`).
pub const PROFILE_GROUP: &str = "profile";
/// The world group of the WASM modules of all the profile's mods.
pub const WASM_GROUP: &str = "wasm";
/// The world group of texture stems whose TXI sets `blending additive`.
pub const ADDITIVE_TXI_GROUP: &str = "additive_txi";
/// The world group that takes in game folders and files when the groups
/// are full (`WorldData::make_room`). Its label is no folder's name, so a
/// refusal that names it never names one folder for another.
pub const MORE_GROUPS: &str = "more/data";

/// The groups that `WorldData::with_group` adds, which `make_room` never
/// takes in.
const OWN_GROUPS: [&str; 5] = [
    LENT_GROUP,
    PROFILE_GROUP,
    WASM_GROUP,
    ADDITIVE_TXI_GROUP,
    MORE_GROUPS,
];

impl WorldData {
    /// This world with the group `group`, whose digest is `extra`, mixed
    /// into `digest` and named on its own. When the groups are full,
    /// `make_room` takes in game folders first, so the new group is never
    /// counted under another group's name.
    fn with_group(mut self, group: &str, extra: Option<[u8; 32]>) -> WorldData {
        let Some(extra) = extra else {
            return self;
        };
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(group.as_bytes());
        hasher.update(&extra);
        self.digest = *hasher.finalize().as_bytes();
        self.make_room();
        self.groups.push((group.to_string(), extra));
        self
    }

    /// Frees one place in a full list of groups. The last game folder or
    /// file is taken into the group `MORE_GROUPS`, which is made from the
    /// last two when it is not there yet. The groups of `OWN_GROUPS` are
    /// never taken in. At most 4 of the 8 groups are such groups, so there
    /// is always a folder to take in.
    fn make_room(&mut self) {
        let fold = |more: &[u8; 32], (name, digest): &(String, [u8; 32])| {
            let mut hasher = blake3::Hasher::new();
            hasher.update(more);
            hasher.update(name.as_bytes());
            hasher.update(b"\n");
            hasher.update(digest);
            *hasher.finalize().as_bytes()
        };
        while self.groups.len() >= MAX_WORLD_GROUPS {
            let folder = |groups: &[(String, [u8; 32])]| {
                groups
                    .iter()
                    .rposition(|(name, _)| !OWN_GROUPS.contains(&name.as_str()))
            };
            let Some(at) = folder(&self.groups) else {
                return;
            };
            let taken = self.groups.remove(at);
            match self.groups.iter_mut().find(|(name, _)| name == MORE_GROUPS) {
                Some((_, more)) => *more = fold(more, &taken),
                None => {
                    let Some(before) = folder(&self.groups) else {
                        self.groups.insert(at, taken);
                        return;
                    };
                    let other = self.groups.remove(before);
                    let more = fold(&fold(&[0; 32], &other), &taken);
                    self.groups.insert(before, (MORE_GROUPS.to_string(), more));
                }
            }
        }
    }

    /// This world with what another game lent its data (`lent_digest`):
    /// its digest takes it in, and it is a group of its own, so a refusal
    /// names it. Where the groups are full, game folders make room for it
    /// (`make_room`).
    pub fn with_lent(self, lent: Option<[u8; 32]>) -> WorldData {
        self.with_group(LENT_GROUP, lent)
    }

    /// This world with the active virtual mod profile overlay digest
    /// (`ProfileMount::content_digest`): mixed into `digest` and tracked in
    /// the `"profile"` group so mismatched virtual mod layers fail handshake.
    pub fn with_profile(self, profile: Option<[u8; 32]>) -> WorldData {
        self.with_group(PROFILE_GROUP, profile)
    }

    /// This world with the WASM modules of a profile's mods, each a mod's ID
    /// and the digest of its module's bytes, in load order. All of them are
    /// one group, `WASM_GROUP`, whose digest takes in every ID and digest. A
    /// refusal then says that the WASM modules differ without naming a
    /// mod, so it never blames the wrong one, and any number of WASM mods
    /// takes one of the 8 places.
    pub fn with_wasm_mods(self, mods: &[(String, [u8; 32])]) -> WorldData {
        let digest = (!mods.is_empty()).then(|| {
            let mut hasher = blake3::Hasher::new();
            hasher.update(format!("{VERSION}\nwasm {}\n", mods.len()).as_bytes());
            for (id, digest) in mods {
                hasher.update(id.as_bytes());
                hasher.update(b"\n");
                hasher.update(digest);
            }
            *hasher.finalize().as_bytes()
        });
        self.with_group(WASM_GROUP, digest)
    }

    /// This world with the sorted `(stem, effective_additive)` texture entries
    /// whose effective TXI differs from the stock layers (which
    /// `collision_odyssey` checks when building solid room collision).
    pub fn with_additive_txi(self, diffs: &BTreeMap<String, bool>) -> WorldData {
        let digest = (!diffs.is_empty()).then(|| {
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"kjk-additive-txi-v2\n");
            for (stem, &effective) in diffs {
                hasher.update(stem.as_bytes());
                hasher.update(&[u8::from(effective)]);
                hasher.update(b"\n");
            }
            *hasher.finalize().as_bytes()
        });
        self.with_group(ADDITIVE_TXI_GROUP, digest)
    }
}

struct CacheRow {
    size: u64,
    modified: u128,
    hash: String,
}

struct AdditiveCacheRow {
    size: u64,
    modified: u128,
    additive: bool,
}

fn load_cache(path: &Path) -> BTreeMap<String, CacheRow> {
    let Ok(file) = File::open(path) else {
        return BTreeMap::new();
    };
    let mut rows = BTreeMap::new();
    let mut lines = BufReader::new(file).lines().map_while(Result::ok);
    if lines.next().as_deref() != Some(VERSION) {
        return rows;
    }
    for line in lines {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields[..] {
            [key, size, modified, hash] | [key, size, modified, hash, _] => {
                if let (Ok(size), Ok(modified)) = (size.parse(), modified.parse()) {
                    rows.insert(
                        key.to_string(),
                        CacheRow {
                            size,
                            modified,
                            hash: hash.to_string(),
                        },
                    );
                }
            }
            _ => {}
        }
    }
    rows
}

fn save_cache(path: &Path, rows: &BTreeMap<String, CacheRow>) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let partial = path.with_extension("partial");
    let mut out = io::BufWriter::new(File::create(&partial)?);
    writeln!(out, "{VERSION}")?;
    for (key, row) in rows {
        writeln!(out, "{key}\t{}\t{}\t{}", row.size, row.modified, row.hash)?;
    }
    out.into_inner().map_err(|error| error.into_error())?;
    std::fs::rename(partial, path)
}

fn load_additive_cache(path: &Path) -> BTreeMap<String, AdditiveCacheRow> {
    let Ok(file) = File::open(path) else {
        return BTreeMap::new();
    };
    let mut rows = BTreeMap::new();
    let mut lines = BufReader::new(file).lines().map_while(Result::ok);
    if lines.next().as_deref() != Some(ADDITIVE_CACHE_VERSION) {
        return rows;
    }
    for line in lines {
        let fields: Vec<&str> = line.split('\t').collect();
        if let [key, size, modified, flag] = fields[..]
            && let (Ok(size), Ok(modified)) = (size.parse(), modified.parse())
        {
            let additive = match flag {
                "1" => true,
                "0" => false,
                _ => continue,
            };
            rows.insert(
                key.to_string(),
                AdditiveCacheRow {
                    size,
                    modified,
                    additive,
                },
            );
        }
    }
    rows
}

fn save_additive_cache(path: &Path, rows: &BTreeMap<String, AdditiveCacheRow>) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut partial_os = path.as_os_str().to_os_string();
    partial_os.push(".partial");
    let partial = PathBuf::from(partial_os);
    let mut out = io::BufWriter::new(File::create(&partial)?);
    writeln!(out, "{ADDITIVE_CACHE_VERSION}")?;
    for (key, row) in rows {
        writeln!(
            out,
            "{key}\t{}\t{}\t{}",
            row.size,
            row.modified,
            u8::from(row.additive)
        )?;
    }
    out.into_inner().map_err(|error| error.into_error())?;
    std::fs::rename(partial, path)
}

fn hash_file(path: &Path) -> io::Result<String> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(File::open(path)?)?;
    Ok(hasher.finalize().to_hex().to_string())
}

/// Fingerprints one install. `cache` is the cache file to read and rewrite,
/// or `None` to hash every file.
pub fn fingerprint(game: Game, index: &DirIndex, cache: Option<&Path>) -> io::Result<Fingerprint> {
    compute(game, index, cache, Scope::All, &mut |_, _| {})
        .map(|print| print.expect("hashing never gives up"))
}

/// The fingerprint of the world groups alone (`world_group`), all a join
/// compares (`Fingerprint::world` gives the same as from `fingerprint`):
/// a few hundred files where the whole install has tens of thousands (the
/// voices, sounds and movies), so a player's first join does not hash
/// gigabytes it never compares. `progress` hears the bytes hashed so far
/// and the bytes to hash, as they go; the cache is kept as it goes too, so
/// a join given up half way picks up where it stopped.
pub fn world_fingerprint(
    game: Game,
    index: &DirIndex,
    cache: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Fingerprint> {
    compute(game, index, Some(cache), Scope::World, progress)
        .map(|print| print.expect("hashing never gives up"))
}

/// The fingerprint from the cache alone, or `None` when any covered file is
/// missing from it or has changed. Reads no file contents, except the file
/// lists of Jedi Academy's archives (`menus_archive`).
pub fn fingerprint_cached(
    game: Game,
    index: &DirIndex,
    cache: &Path,
) -> io::Result<Option<Fingerprint>> {
    compute(game, index, Some(cache), Scope::Cached, &mut |_, _| {})
}

fn resolve_meta(path: &Path, size: u64, modified: Option<u128>) -> io::Result<(u64, u128)> {
    if let Some(modified) = modified {
        return Ok((size, modified));
    }
    let meta = std::fs::metadata(path)?;
    let modified = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    Ok((meta.len(), modified))
}

/// Fast metadata-only digest of an install's world files (`path`, `size`,
/// `mtime`), reading no file contents and skipping voice/movie/music folders.
/// Used as a local disk-cache key when the full content-hashed fingerprint
/// cache is cold or incomplete.
pub fn fast_world_digest(game: Game, index: &DirIndex) -> io::Result<[u8; 32]> {
    let items = index.workshop().iter().flat_map(|item| {
        let label = item.label();
        item.files
            .iter_with_meta()
            .filter(|(key, _, _, _)| covered_in_item(key))
            .map(move |(key, path, size, modified)| {
                (format!("{label}/{key}"), path, size, modified)
            })
    });
    let mut entries: Vec<(String, u64, u128)> = Vec::new();
    for (key, path, size, modified) in index
        .iter_with_meta()
        .filter(|(key, _, _, _)| covered(game, key))
        .map(|(key, path, size, modified)| (key.to_string(), path, size, modified))
        .chain(items)
        .filter(|(key, _, _, _)| in_world(game, key))
    {
        let (size, modified) = resolve_meta(path, size, modified)?;
        entries.push((key, size, modified));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-fast-world-v1");
    hasher.update(game.key().as_bytes());
    hasher.update(&(entries.len() as u64).to_le_bytes());
    for (key, size, modified) in entries {
        hasher.update(&(key.len() as u64).to_le_bytes());
        hasher.update(key.as_bytes());
        hasher.update(&size.to_le_bytes());
        hasher.update(&modified.to_le_bytes());
    }
    Ok(*hasher.finalize().as_bytes())
}

/// Which files a fingerprint reads, and whether it hashes the ones the
/// cache does not hold.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// Every covered file, hashed when the cache lacks it.
    All,
    /// Every covered file, from the cache alone.
    Cached,
    /// The world groups' files, hashed when the cache lacks them.
    World,
}

/// Bytes hashed between two writes of the cache.
const CACHE_EVERY: u64 = 256 << 20;

/// Whether the file at `key` (`workshop/<id>/…` for an item's) is in one of
/// the world groups.
fn in_world(game: Game, key: &str) -> bool {
    let in_item = key
        .strip_prefix("workshop/")
        .and_then(|rest| rest.split_once('/'))
        .map(|(_, rest)| rest);
    let key = in_item.unwrap_or(key);
    world_group(game, key.split_once('/').map_or(key, |(first, _)| first))
}

fn compute(
    game: Game,
    index: &DirIndex,
    cache: Option<&Path>,
    scope: Scope,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Option<Fingerprint>> {
    let old = match cache {
        Some(path) => load_cache(path),
        None => BTreeMap::new(),
    };
    let additive_cache = cache.map(additive_cache_path);
    let mut additive_rows = match &additive_cache {
        Some(path) => load_additive_cache(path),
        None => BTreeMap::new(),
    };
    let items = index.workshop().iter().flat_map(|item| {
        let label = item.label();
        item.files
            .iter_with_meta()
            .filter(|(key, _, _, _)| covered_in_item(key))
            .map(move |(key, path, size, modified)| {
                (format!("{label}/{key}"), path, size, modified)
            })
    });
    let mut files = Vec::new();
    for (key, path, size, modified) in index
        .iter_with_meta()
        .filter(|(key, _, _, _)| covered(game, key))
        .map(|(key, path, size, modified)| (key.to_string(), path, size, modified))
        .chain(items)
        .filter(|(key, _, _, _)| scope != Scope::World || in_world(game, key))
        .filter(|(key, path, _, _)| !menus_archive(game, key, path))
    {
        let (size, modified) = resolve_meta(path, size, modified)?;
        let hash = old
            .get(&key)
            .filter(|row| row.size == size && row.modified == modified)
            .map(|row| row.hash.clone());
        if hash.is_none() && scope == Scope::Cached {
            return Ok(None);
        }
        files.push((key, path, size, modified, hash));
    }
    let to_hash: u64 = files
        .iter()
        .filter(|file| file.4.is_none())
        .map(|file| file.2)
        .sum();
    // The cache keeps the rows of the files not read (yet); a whole
    // fingerprint, once done, drops those of files gone.
    let mut rows = old;
    let (mut hashed, mut cached, mut bytes) = (0, 0, 0);
    let (mut done, mut unsaved) = (0, 0);
    let mut lines = Vec::new();
    for (key, path, size, modified, hash) in files {
        let hash = match hash {
            Some(hash) => {
                cached += 1;
                hash
            }
            None => {
                hashed += 1;
                let hash = hash_file(path)?;
                done += size;
                unsaved += size;
                progress(done, to_hash);
                hash
            }
        };
        bytes += size;
        lines.push((key.clone(), format!("{key}\t{size}\t{hash}\n")));
        rows.insert(
            key,
            CacheRow {
                size,
                modified,
                hash,
            },
        );
        if let Some(cache) = cache
            && unsaved >= CACHE_EVERY
        {
            unsaved = 0;
            save_cache(cache, &rows)?;
        }
    }
    if scope == Scope::All {
        let read: BTreeSet<&str> = lines.iter().map(|(key, _)| key.as_str()).collect();
        rows.retain(|key, _| read.contains(key.as_str()));
    }
    if let Some(cache) = cache
        && hashed > 0
    {
        save_cache(cache, &rows)?;
    }
    let mut additive_dirty = false;
    let (override_txi_flags, override_tpc_flags, additive_txi_diffs) =
        scan_override_additive_txi(game, index, &mut additive_rows, &mut additive_dirty, scope);
    if let Some(path) = &additive_cache
        && additive_dirty
    {
        save_additive_cache(path, &additive_rows)?;
    }

    let header = format!("{VERSION}\ngame {}\n", game.key());
    let mut whole = blake3::Hasher::new();
    whole.update(header.as_bytes());
    // The items' order is the whole digest's; a group's is its files'.
    let workshop: Vec<u64> = index.workshop().iter().map(|item| item.id).collect();
    if !workshop.is_empty() {
        let ids: Vec<String> = workshop.iter().map(u64::to_string).collect();
        whole.update(format!("workshop {}\n", ids.join(" ")).as_bytes());
    }
    let own: Vec<&str> = lines
        .iter()
        .map(|(key, _)| key.as_str())
        .filter(|key| key.strip_prefix("base/").is_some_and(crate::ja::root_pk3))
        .take(MAX_WORLD_GROUPS - 1)
        .collect();
    let mut groups: BTreeMap<String, (blake3::Hasher, usize)> = BTreeMap::new();
    let mut sim_groups: BTreeMap<String, (blake3::Hasher, usize)> = BTreeMap::new();
    for (key, line) in &lines {
        whole.update(line.as_bytes());
        let group = group_of(game, key, &own);
        let slot = groups.entry(group.to_string()).or_insert_with(|| {
            let mut hasher = blake3::Hasher::new();
            hasher.update(header.as_bytes());
            (hasher, 0)
        });
        slot.0.update(line.as_bytes());
        slot.1 += 1;
        if is_sim_world_file(game, key) {
            let sim_slot = sim_groups.entry(group.to_string()).or_insert_with(|| {
                let mut hasher = blake3::Hasher::new();
                hasher.update(header.as_bytes());
                (hasher, 0)
            });
            sim_slot.0.update(line.as_bytes());
            sim_slot.1 += 1;
        }
    }
    Ok(Some(Fingerprint {
        game,
        workshop,
        beneath: beneath(game, index),
        sim_beneath: sim_beneath(game, index),
        digest: whole.finalize().to_hex().to_string(),
        files: lines.len(),
        bytes,
        groups: groups
            .into_iter()
            .map(|(group, (hasher, count))| {
                (group, (hasher.finalize().to_hex().to_string(), count))
            })
            .collect(),
        sim_groups: sim_groups
            .into_iter()
            .map(|(group, (hasher, count))| {
                (group, (hasher.finalize().to_hex().to_string(), count))
            })
            .collect(),
        override_txi_flags,
        override_tpc_flags,
        additive_txi_diffs,
        hashed,
        cached,
    }))
}
