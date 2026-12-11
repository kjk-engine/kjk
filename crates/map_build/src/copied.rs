//! Shared copied stock room file checker for redistributable mods (plan
//! section 5.10, decision D26).
//!
//! Used by both `kjk mod pack` (checking a mod folder before packing) and host
//! co-op lobby sync catalog registration (checking a `.kjkmod` archive before
//! offering it to joining players) so copied commercial room models,
//! walkmeshes, or lightmap textures are never packed as redistributable or
//! transferred over the wire.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use fmt_odyssey::ResType;
use fmt_odyssey::erf::Erf;
use vfs::kjkm::KjkmArchive;
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

/// Maximum directory walk depth when scanning loose room files in a mod folder.
const MAX_WALK_DEPTH: usize = 64;

/// A resource inside a mod that matches a stock game room file byte-for-byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiedStockRoom {
    pub mod_id: String,
    pub mod_path: String,
    pub mod_resref: String,
    pub restype: ResType,
    pub stock_resref: String,
    pub stock_layer: String,
}

/// Errors reported while checking a redistributable mod for copied stock room
/// files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopiedRoomError {
    /// The mod contains room-file candidates that require the stock game
    /// install to verify, but no install for `game` was found (decision D26).
    MissingInstall {
        mod_id: String,
        game: Game,
        sample_path: String,
    },
    /// One of the mod's files matches a stock game resource hash.
    Copied(CopiedStockRoom),
    /// A `modules/*.mod` ERF archive or `.kjkmod` entry could not be parsed or
    /// read safely.
    InvalidArchive { mod_path: String, reason: String },
    /// An I/O error occurred while reading the mod or stock install.
    Io(String),
}

impl fmt::Display for CopiedRoomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingInstall {
                mod_id,
                game,
                sample_path,
            } => write!(
                f,
                "Mod {:?} sets `redistributable = true` and contains {sample_path}, \
                 but no {} install was found. Checking for copied stock room files \
                 requires the {} game installed (set {}).",
                mod_id,
                game.key(),
                game.key(),
                game.env_var(),
            ),
            Self::Copied(hit) => write!(
                f,
                "Mod {:?} sets `redistributable = true`, but {} contains `{}` \
                 (type 0x{:04x}), which matches stock game file `{}` from `{}`.",
                hit.mod_id,
                hit.mod_path,
                hit.mod_resref,
                hit.restype.0,
                hit.stock_resref,
                hit.stock_layer,
            ),
            Self::InvalidArchive { mod_path, reason } => {
                write!(f, "{mod_path}: {reason}")
            }
            Self::Io(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for CopiedRoomError {}

/// Returns `true` if `restype` is a room-file resource type checked against
/// stock game installs (models, walkmeshes, and lightmap textures).
pub const fn is_room_file_type(restype: ResType) -> bool {
    matches!(
        restype,
        ResType::MDL | ResType::MDX | ResType::WOK | ResType::TPC | ResType::TGA
    )
}

/// Maps a loose file path (such as `override/m12aa_01a.wok`) to its lowercase
/// stem and room [`ResType`], if its extension is one of the room-file types.
fn loose_room_restype(path: &str) -> Option<(String, ResType)> {
    let file_name = path.rsplit(['/', '\\']).next()?;
    let (stem, ext) = file_name.rsplit_once('.')?;
    if stem.is_empty() {
        return None;
    }
    let restype = match ext.to_ascii_lowercase().as_str() {
        "mdl" => ResType::MDL,
        "mdx" => ResType::MDX,
        "wok" => ResType::WOK,
        "tpc" => ResType::TPC,
        "tga" => ResType::TGA,
        _ => return None,
    };
    Some((stem.to_ascii_lowercase(), restype))
}

type Candidate = ([u8; 32], String, String);

/// Parses an ERF/MOD payload and inserts every non-empty room-file entry into
/// `candidates`, keyed by `(restype, byte_len)`.
fn collect_erf_candidates(
    rel: &str,
    bytes: &[u8],
    candidates: &mut HashMap<(ResType, u64), Vec<Candidate>>,
) -> Result<(), CopiedRoomError> {
    let erf = Erf::parse(bytes).map_err(|err| CopiedRoomError::InvalidArchive {
        mod_path: rel.to_string(),
        reason: format!("failed to parse ERF/MOD archive: {err}"),
    })?;
    for entry in &erf.entries {
        if !is_room_file_type(entry.restype) || entry.size == 0 {
            continue;
        }
        let start = entry.offset as usize;
        let Some(end) = start.checked_add(entry.size as usize) else {
            return Err(CopiedRoomError::InvalidArchive {
                mod_path: rel.to_string(),
                reason: format!("entry `{}` has out-of-bounds offset/size", entry.resref),
            });
        };
        let Some(payload) = bytes.get(start..end) else {
            return Err(CopiedRoomError::InvalidArchive {
                mod_path: rel.to_string(),
                reason: format!("entry `{}` has out-of-bounds offset/size", entry.resref),
            });
        };
        let hash = *blake3::hash(payload).as_bytes();
        candidates
            .entry((entry.restype, payload.len() as u64))
            .or_default()
            .push((hash, rel.to_string(), entry.resref.to_ascii_lowercase()));
    }
    Ok(())
}

/// Checks a mod folder on disk (before `kjk mod pack`) for copied stock room
/// files.
///
/// Enforces decision D26: if `redistributable` is `true` and the mod contains
/// any `modules/*.mod` archive, a missing stock install for `game` is refused.
/// When a stock install is present, both `modules/*.mod` entries and loose
/// room-file assets (`.mdl`, `.mdx`, `.wok`, `.tpc`, `.tga`) in the folder are
/// checked against `Resolver::stock`.
pub fn check_dir_copied_stock_rooms(
    mod_id: &str,
    game: Game,
    redistributable: bool,
    dir: &Path,
    discovery: &Discovery,
) -> Result<(), CopiedRoomError> {
    if !redistributable || !matches!(game, Game::Kotor1 | Game::Kotor2) {
        return Ok(());
    }
    let mod_archives = collect_module_mod_files(dir)?;
    let has_install = discovery.get(game).is_some();
    if !mod_archives.is_empty() && !has_install {
        return Err(CopiedRoomError::MissingInstall {
            mod_id: mod_id.to_string(),
            game,
            sample_path: mod_archives[0].0.clone(),
        });
    }

    let mut candidates: HashMap<(ResType, u64), Vec<Candidate>> = HashMap::new();
    for (rel, full_path) in &mod_archives {
        let bytes = fs::read(full_path)
            .map_err(|err| CopiedRoomError::Io(format!("reading {rel}: {err}")))?;
        collect_erf_candidates(rel, &bytes, &mut candidates)?;
    }

    if has_install {
        collect_loose_dir_candidates(dir, &mut candidates)?;
    }

    if candidates.is_empty() {
        return Ok(());
    }
    check_candidates_against_stock(mod_id, game, &candidates, discovery)
}

/// Checks a packed `.kjkmod` archive (when a co-op host registers a mod in the
/// sync catalog) for copied stock room files.
///
/// Checks both any `*.mod` ERF entries and every loose room-file entry
/// (`.mdl`, `.mdx`, `.wok`, `.tpc`, `.tga`) in the archive against
/// `Resolver::stock`. Fail-closed (decision D26): if the archive contains any
/// `*.mod` or loose room-file candidate and no stock install for `game` is
/// available in `discovery`, returns [`CopiedRoomError::MissingInstall`].
pub fn check_archive_copied_stock_rooms(
    mod_id: &str,
    game: Game,
    redistributable: bool,
    archive: &KjkmArchive,
    discovery: &Discovery,
) -> Result<(), CopiedRoomError> {
    if !redistributable || !matches!(game, Game::Kotor1 | Game::Kotor2) {
        return Ok(());
    }

    let mut candidates: HashMap<(ResType, u64), Vec<Candidate>> = HashMap::new();
    let mut sample_path: Option<String> = None;

    for entry in archive.entries() {
        let lower = entry.path.to_ascii_lowercase();
        if lower.ends_with(".mod") {
            if sample_path.is_none() {
                sample_path = Some(entry.path.clone());
            }
            if discovery.get(game).is_none() {
                continue;
            }
            let bytes =
                archive
                    .read_entry(&entry.path)
                    .map_err(|err| CopiedRoomError::InvalidArchive {
                        mod_path: entry.path.clone(),
                        reason: format!("reading archive entry: {err}"),
                    })?;
            collect_erf_candidates(&entry.path, &bytes, &mut candidates)?;
        } else if entry.uncompressed_len > 0
            && let Some((stem, restype)) = loose_room_restype(&entry.path)
        {
            if sample_path.is_none() {
                sample_path = Some(entry.path.clone());
            }
            if discovery.get(game).is_none() {
                continue;
            }
            let bytes =
                archive
                    .read_entry(&entry.path)
                    .map_err(|err| CopiedRoomError::InvalidArchive {
                        mod_path: entry.path.clone(),
                        reason: format!("reading archive entry: {err}"),
                    })?;
            let hash = *blake3::hash(&bytes).as_bytes();
            candidates
                .entry((restype, bytes.len() as u64))
                .or_default()
                .push((hash, entry.path.clone(), stem));
        }
    }

    if let Some(sample_path) = sample_path
        && discovery.get(game).is_none()
    {
        return Err(CopiedRoomError::MissingInstall {
            mod_id: mod_id.to_string(),
            game,
            sample_path,
        });
    }

    if candidates.is_empty() {
        return Ok(());
    }
    check_candidates_against_stock(mod_id, game, &candidates, discovery)
}

fn check_candidates_against_stock(
    mod_id: &str,
    game: Game,
    candidates: &HashMap<(ResType, u64), Vec<Candidate>>,
    discovery: &Discovery,
) -> Result<(), CopiedRoomError> {
    let Some(found) = discovery.get(game) else {
        let sample_path = candidates
            .values()
            .flatten()
            .next()
            .map(|(_, path, _)| path.clone())
            .unwrap_or_else(|| "room file".to_string());
        return Err(CopiedRoomError::MissingInstall {
            mod_id: mod_id.to_string(),
            game,
            sample_path,
        });
    };

    let stock_index = DirIndex::of_install(found)
        .map_err(|err| CopiedRoomError::Io(err.to_string()))?
        .without_workshop();
    let stock_base = Resolver::stock(game, &stock_index, TextureQuality::High)
        .map_err(|err| CopiedRoomError::Io(err.to_string()))?;

    for layer in stock_base.every_layer(&stock_index) {
        for ((stock_resref, stock_restype), location) in &layer.resources {
            let Some(entries) = candidates.get(&(*stock_restype, location.size)) else {
                continue;
            };
            let Ok(stock_bytes) = location.read() else {
                continue;
            };
            let stock_hash = *blake3::hash(&stock_bytes).as_bytes();
            if let Some((_, mod_path, mod_resref)) =
                entries.iter().find(|(hash, _, _)| *hash == stock_hash)
            {
                return Err(CopiedRoomError::Copied(CopiedStockRoom {
                    mod_id: mod_id.to_string(),
                    mod_path: mod_path.clone(),
                    mod_resref: mod_resref.clone(),
                    restype: *stock_restype,
                    stock_resref: stock_resref.clone(),
                    stock_layer: layer.name.clone(),
                }));
            }
        }
    }
    Ok(())
}

fn collect_module_mod_files(dir: &Path) -> Result<Vec<(String, PathBuf)>, CopiedRoomError> {
    let mut out = Vec::new();
    let entries = fs::read_dir(dir)
        .map_err(|err| CopiedRoomError::Io(format!("reading {}: {err}", dir.display())))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.eq_ignore_ascii_case("modules") {
            continue;
        }
        let sub = fs::read_dir(&path)
            .map_err(|err| CopiedRoomError::Io(format!("reading {}: {err}", path.display())))?;
        for file_entry in sub.flatten() {
            let file_path = file_entry.path();
            if !file_path.is_file() {
                continue;
            }
            let Some(file_name) = file_path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let rel = format!("modules/{file_name}");
            if vfs::not_part_of_mod(&rel) {
                continue;
            }
            if file_name.to_ascii_lowercase().ends_with(".mod") {
                out.push((rel.to_ascii_lowercase(), file_path));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn collect_loose_dir_candidates(
    root: &Path,
    candidates: &mut HashMap<(ResType, u64), Vec<Candidate>>,
) -> Result<(), CopiedRoomError> {
    let root_canon = root
        .canonicalize()
        .map_err(|err| CopiedRoomError::Io(format!("canonicalizing {}: {err}", root.display())))?;
    let mut visited = BTreeSet::new();
    visited.insert(root_canon.clone());
    walk_loose_room_files(root, &root_canon, "", 0, &mut visited, candidates)
}

fn walk_loose_room_files(
    dir: &Path,
    root_canon: &Path,
    prefix: &str,
    depth: usize,
    visited: &mut BTreeSet<PathBuf>,
    candidates: &mut HashMap<(ResType, u64), Vec<Candidate>>,
) -> Result<(), CopiedRoomError> {
    if depth > MAX_WALK_DEPTH {
        return Ok(());
    }
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|err| CopiedRoomError::Io(format!("reading {}: {err}", dir.display())))?
        .flatten()
        .collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        let rel = if prefix.is_empty() {
            name_str.to_string()
        } else {
            format!("{prefix}/{name_str}")
        };
        if vfs::not_part_of_mod(&rel) {
            continue;
        }
        let path = entry.path();
        let Ok(canon) = path.canonicalize() else {
            continue;
        };
        if !canon.starts_with(root_canon) {
            continue;
        }
        if canon.is_dir() {
            if visited.insert(canon) {
                walk_loose_room_files(&path, root_canon, &rel, depth + 1, visited, candidates)?;
            }
            continue;
        }
        if !canon.is_file() {
            continue;
        }
        let Some((stem, restype)) = loose_room_restype(&rel) else {
            continue;
        };
        let bytes =
            fs::read(&path).map_err(|err| CopiedRoomError::Io(format!("reading {rel}: {err}")))?;
        if bytes.is_empty() {
            continue;
        }
        let hash = *blake3::hash(&bytes).as_bytes();
        candidates
            .entry((restype, bytes.len() as u64))
            .or_default()
            .push((hash, rel.to_ascii_lowercase(), stem));
    }
    Ok(())
}
