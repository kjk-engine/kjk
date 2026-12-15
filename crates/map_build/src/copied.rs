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
use std::sync::Arc;

use fmt_odyssey::erf::Erf;
use fmt_odyssey::rim::Rim;
use fmt_odyssey::{ArchiveEntry, ResType};
use vfs::kjkm::KjkmArchive;
use vfs::resolver::{Layer, Resolver, StockTxiLookup, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

/// Maximum directory walk depth when scanning a mod folder.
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
    Copied(Box<CopiedStockRoom>),
    /// A `*.mod` / `*.erf` / `*.rim` archive or `.kjkmod` entry could not be
    /// parsed or read safely.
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
            Self::Copied(hit) => {
                let kind = room_file_extension(hit.restype).unwrap_or("room");
                write!(
                    f,
                    "Mod {:?} sets `redistributable = true`, but {} contains `{}.{kind}`, \
                     which matches stock game file `{}` from `{}`.",
                    hit.mod_id, hit.mod_path, hit.mod_resref, hit.stock_resref, hit.stock_layer,
                )
            }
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

/// Lowercase file extension for room-file resource types.
pub const fn room_file_extension(restype: ResType) -> Option<&'static str> {
    match restype {
        ResType::MDL => Some("mdl"),
        ResType::MDX => Some("mdx"),
        ResType::WOK => Some("wok"),
        ResType::TPC => Some("tpc"),
        ResType::TGA => Some("tga"),
        _ => None,
    }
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContainerKind {
    Mod,
    Erf,
    Rim,
}

fn container_kind(path: &str) -> Option<ContainerKind> {
    let file_name = path.rsplit(['/', '\\']).next()?;
    let (_, ext) = file_name.rsplit_once('.')?;
    match ext.to_ascii_lowercase().as_str() {
        "mod" => Some(ContainerKind::Mod),
        "erf" => Some(ContainerKind::Erf),
        "rim" => Some(ContainerKind::Rim),
        _ => None,
    }
}

type Candidate = ([u8; 32], String, String);

/// Reusable index of one stock KOTOR install's room-file layers (base
/// archives, all three texture quality packs `tpa`/`tpb`/`tpc`, and all stock
/// `modules/*.rim` archives even when shadowed by a classic `modules/*.mod`).
///
/// Opening this once per host sync-plan build avoids repeated `DirIndex` and
/// module-layer scans when a profile contains multiple mods.
pub struct StockRoomIndex {
    game: Game,
    layers: Vec<Arc<Layer>>,
    extra_erfs: Vec<(String, PathBuf)>,
    extra_rims: Vec<(String, PathBuf)>,
    stock_txi: StockTxiLookup,
}

impl StockRoomIndex {
    /// Opens the stock reference layers for `game` from `discovery`, excluding
    /// `override/` and Steam Workshop layers.
    pub fn open(game: Game, discovery: &Discovery) -> Result<Option<Self>, CopiedRoomError> {
        if !matches!(game, Game::Kotor1 | Game::Kotor2) {
            return Ok(None);
        }
        let Some(found) = discovery.get(game) else {
            return Ok(None);
        };
        let stock_index = DirIndex::of_install(found)
            .map_err(|err| CopiedRoomError::Io(err.to_string()))?
            .without_workshop();
        let stock_base = Resolver::stock(game, &stock_index, TextureQuality::High)
            .map_err(|err| CopiedRoomError::Io(err.to_string()))?;
        let stock_txi = StockTxiLookup::from_resolver(&stock_base);
        let layers = stock_base.every_layer(&stock_index);

        let seen_names: BTreeSet<String> = layers
            .iter()
            .map(|layer| layer.name.to_ascii_lowercase())
            .collect();

        // Include Medium (`swpc_tex_tpb.erf`) and Low (`swpc_tex_tpc.erf`)
        // texture packs so textures extracted from lower-quality packs cannot
        // bypass the check.
        let mut extra_erfs = Vec::new();
        for pack in [
            "texturepacks/swpc_tex_tpb.erf",
            "texturepacks/swpc_tex_tpc.erf",
        ] {
            if let Some(path) = stock_index.get(pack)
                && !seen_names.contains(pack)
            {
                extra_erfs.push((pack.to_string(), path.to_path_buf()));
            }
        }

        // Include stock `modules/*.rim` archives even if a classic mod placed
        // a `modules/<m>.mod` alongside them (which causes `Resolver::with_module`
        // to skip the `.rim` pair).
        let mut extra_rims = Vec::new();
        for (rel, path) in stock_index.iter() {
            let lower = rel.to_ascii_lowercase();
            if lower.starts_with("modules/")
                && lower.ends_with(".rim")
                && !seen_names.contains(&lower)
            {
                extra_rims.push((lower, path.to_path_buf()));
            }
        }
        extra_rims.sort_by(|a, b| a.0.cmp(&b.0));

        Ok(Some(Self {
            game,
            layers,
            extra_erfs,
            extra_rims,
            stock_txi,
        }))
    }

    /// The stock install's game.
    pub const fn game(&self) -> Game {
        self.game
    }

    /// Stock texture additive-flag lookup built from the same stock resolver
    /// (zero extra disk scan).
    pub fn stock_txi(&self) -> &StockTxiLookup {
        &self.stock_txi
    }

    /// Checks a packed `.kjkmod` archive against this already-opened stock
    /// index.
    pub fn check_archive(
        &self,
        mod_id: &str,
        game: Game,
        redistributable: bool,
        archive: &KjkmArchive,
    ) -> Result<(), CopiedRoomError> {
        if !redistributable || game != self.game {
            return Ok(());
        }
        let mut candidates: HashMap<(ResType, u64), Vec<Candidate>> = HashMap::new();
        collect_archive_candidates(archive, true, &mut candidates)?;
        if candidates.is_empty() {
            return Ok(());
        }
        self.check_candidates(mod_id, &candidates)
    }

    fn check_candidates(
        &self,
        mod_id: &str,
        candidates: &HashMap<(ResType, u64), Vec<Candidate>>,
    ) -> Result<(), CopiedRoomError> {
        if candidates.is_empty() {
            return Ok(());
        }
        for layer in &self.layers {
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
                    return Err(CopiedRoomError::Copied(Box::new(CopiedStockRoom {
                        mod_id: mod_id.to_string(),
                        mod_path: mod_path.clone(),
                        mod_resref: mod_resref.clone(),
                        restype: *stock_restype,
                        stock_resref: stock_resref.clone(),
                        stock_layer: layer.name.clone(),
                    })));
                }
            }
        }

        for (layer_name, path) in &self.extra_erfs {
            let Ok(bytes) = fs::read(path) else {
                continue;
            };
            let Ok(erf) = Erf::parse(&bytes) else {
                continue;
            };
            check_stock_archive_entries(mod_id, layer_name, &bytes, &erf.entries, candidates)?;
        }

        for (layer_name, path) in &self.extra_rims {
            let Ok(bytes) = fs::read(path) else {
                continue;
            };
            let Ok(rim) = Rim::parse(&bytes) else {
                continue;
            };
            check_stock_archive_entries(mod_id, layer_name, &bytes, &rim.entries, candidates)?;
        }

        Ok(())
    }
}

fn check_stock_archive_entries(
    mod_id: &str,
    layer_name: &str,
    bytes: &[u8],
    entries: &[ArchiveEntry],
    candidates: &HashMap<(ResType, u64), Vec<Candidate>>,
) -> Result<(), CopiedRoomError> {
    for entry in entries {
        if !is_room_file_type(entry.restype) || entry.size == 0 {
            continue;
        }
        let Some(matched) = candidates.get(&(entry.restype, u64::from(entry.size))) else {
            continue;
        };
        let start = entry.offset as usize;
        let Some(end) = start.checked_add(entry.size as usize) else {
            continue;
        };
        let Some(stock_bytes) = bytes.get(start..end) else {
            continue;
        };
        let stock_hash = *blake3::hash(stock_bytes).as_bytes();
        if let Some((_, mod_path, mod_resref)) =
            matched.iter().find(|(hash, _, _)| *hash == stock_hash)
        {
            return Err(CopiedRoomError::Copied(Box::new(CopiedStockRoom {
                mod_id: mod_id.to_string(),
                mod_path: mod_path.clone(),
                mod_resref: mod_resref.clone(),
                restype: entry.restype,
                stock_resref: entry.resref.to_ascii_lowercase(),
                stock_layer: layer_name.to_string(),
            })));
        }
    }
    Ok(())
}

fn collect_archive_entries(
    rel: &str,
    bytes: &[u8],
    entries: &[ArchiveEntry],
    candidates: &mut HashMap<(ResType, u64), Vec<Candidate>>,
) -> Result<(), CopiedRoomError> {
    for entry in entries {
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

/// Parses an ERF/MOD/RIM container and inserts every non-empty room-file entry
/// into `candidates`. When `strict_parse` is `false` (used only for `.erf` and
/// `.rim` during `kjk mod pack` where tiny test stubs may be packed and co-op
/// sync denies `.erf`/`.rim` outright), unparseable headers are skipped rather
/// than failing the pack; `.mod` containers and archive-level host sync checks
/// always enforce `strict_parse = true`.
fn collect_container_candidates(
    rel: &str,
    kind: ContainerKind,
    bytes: &[u8],
    strict_parse: bool,
    candidates: &mut HashMap<(ResType, u64), Vec<Candidate>>,
) -> Result<(), CopiedRoomError> {
    match kind {
        ContainerKind::Mod | ContainerKind::Erf => match Erf::parse(bytes) {
            Ok(erf) => collect_archive_entries(rel, bytes, &erf.entries, candidates),
            Err(err) if strict_parse || kind == ContainerKind::Mod => {
                Err(CopiedRoomError::InvalidArchive {
                    mod_path: rel.to_string(),
                    reason: format!("failed to parse ERF/MOD archive: {err}"),
                })
            }
            Err(_) => Ok(()),
        },
        ContainerKind::Rim => match Rim::parse(bytes) {
            Ok(rim) => collect_archive_entries(rel, bytes, &rim.entries, candidates),
            Err(err) if strict_parse => Err(CopiedRoomError::InvalidArchive {
                mod_path: rel.to_string(),
                reason: format!("failed to parse RIM archive: {err}"),
            }),
            Err(_) => Ok(()),
        },
    }
}

/// Checks a mod folder on disk (before `kjk mod pack`) for copied stock room
/// files.
///
/// Enforces decision D26: if `redistributable` is `true` and the mod contains
/// any `*.mod` archive (in `modules/`, `lips/`, or nested folders), a missing
/// stock install for `game` is refused. When a stock install is present, all
/// `*.mod`, `*.erf`, and `*.rim` archives as well as loose room-file assets
/// (`.mdl`, `.mdx`, `.wok`, `.tpc`, `.tga`) in the folder are checked against
/// all stock layers (including High/Medium/Low texture packs and stock
/// `modules/*.rim` archives).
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
    let walked = walk_mod_dir(dir)?;
    let has_install = discovery.get(game).is_some();
    if let Some((sample_mod, _, _)) = walked
        .containers
        .iter()
        .find(|(_, kind, _)| *kind == ContainerKind::Mod)
        && !has_install
    {
        return Err(CopiedRoomError::MissingInstall {
            mod_id: mod_id.to_string(),
            game,
            sample_path: sample_mod.clone(),
        });
    }

    let mut candidates: HashMap<(ResType, u64), Vec<Candidate>> = HashMap::new();
    for (rel, kind, full_path) in &walked.containers {
        if *kind != ContainerKind::Mod && !has_install {
            continue;
        }
        let bytes = fs::read(full_path)
            .map_err(|err| CopiedRoomError::Io(format!("reading {rel}: {err}")))?;
        collect_container_candidates(
            rel,
            *kind,
            &bytes,
            *kind == ContainerKind::Mod,
            &mut candidates,
        )?;
    }

    if has_install {
        for (rel, stem, restype, full_path) in &walked.loose_rooms {
            let bytes = fs::read(full_path)
                .map_err(|err| CopiedRoomError::Io(format!("reading {rel}: {err}")))?;
            if bytes.is_empty() {
                continue;
            }
            let hash = *blake3::hash(&bytes).as_bytes();
            candidates
                .entry((*restype, bytes.len() as u64))
                .or_default()
                .push((hash, rel.clone(), stem.clone()));
        }
    }

    if candidates.is_empty() {
        return Ok(());
    }
    let Some(stock) = StockRoomIndex::open(game, discovery)? else {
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
    stock.check_candidates(mod_id, &candidates)
}

/// Checks a packed `.kjkmod` archive (when a co-op host registers a mod in the
/// sync catalog) for copied stock room files.
///
/// Checks `*.mod`, `*.erf`, and `*.rim` container entries as well as every
/// loose room-file entry (`.mdl`, `.mdx`, `.wok`, `.tpc`, `.tga`) in the
/// archive against [`StockRoomIndex`]. Fail-closed (decision D26): if the
/// archive contains any container or loose room-file candidate and no stock
/// install for `game` is available in `discovery`, returns
/// [`CopiedRoomError::MissingInstall`].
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
    if let Some(sample_path) = first_archive_room_sample(archive)
        && discovery.get(game).is_none()
    {
        return Err(CopiedRoomError::MissingInstall {
            mod_id: mod_id.to_string(),
            game,
            sample_path,
        });
    }
    let mut candidates: HashMap<(ResType, u64), Vec<Candidate>> = HashMap::new();
    collect_archive_candidates(archive, true, &mut candidates)?;
    if candidates.is_empty() {
        return Ok(());
    }
    let Some(stock) = StockRoomIndex::open(game, discovery)? else {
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
    stock.check_candidates(mod_id, &candidates)
}

/// Returns the first archive path that requires a stock install to verify
/// (`*.mod`, `*.erf`, `*.rim`, or non-empty loose room file).
pub(crate) fn first_archive_room_sample(archive: &KjkmArchive) -> Option<String> {
    for entry in archive.entries() {
        if container_kind(&entry.path).is_some()
            || (entry.uncompressed_len > 0 && loose_room_restype(&entry.path).is_some())
        {
            return Some(entry.path.clone());
        }
    }
    None
}

fn collect_archive_candidates(
    archive: &KjkmArchive,
    strict_parse: bool,
    candidates: &mut HashMap<(ResType, u64), Vec<Candidate>>,
) -> Result<(), CopiedRoomError> {
    for entry in archive.entries() {
        if let Some(kind) = container_kind(&entry.path) {
            let bytes =
                archive
                    .read_entry(&entry.path)
                    .map_err(|err| CopiedRoomError::InvalidArchive {
                        mod_path: entry.path.clone(),
                        reason: format!("reading archive entry: {err}"),
                    })?;
            collect_container_candidates(&entry.path, kind, &bytes, strict_parse, candidates)?;
        } else if entry.uncompressed_len > 0
            && let Some((stem, restype)) = loose_room_restype(&entry.path)
        {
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
    Ok(())
}

struct WalkedModDir {
    containers: Vec<(String, ContainerKind, PathBuf)>,
    loose_rooms: Vec<(String, String, ResType, PathBuf)>,
}

fn walk_mod_dir(root: &Path) -> Result<WalkedModDir, CopiedRoomError> {
    let root_canon = root
        .canonicalize()
        .map_err(|err| CopiedRoomError::Io(format!("canonicalizing {}: {err}", root.display())))?;
    let mut visited = BTreeSet::new();
    visited.insert(root_canon.clone());
    let mut out = WalkedModDir {
        containers: Vec::new(),
        loose_rooms: Vec::new(),
    };
    walk_mod_dir_rec(root, &root_canon, "", 0, &mut visited, &mut out)?;
    out.containers.sort_by(|a, b| a.0.cmp(&b.0));
    out.loose_rooms.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn walk_mod_dir_rec(
    dir: &Path,
    root_canon: &Path,
    prefix: &str,
    depth: usize,
    visited: &mut BTreeSet<PathBuf>,
    out: &mut WalkedModDir,
) -> Result<(), CopiedRoomError> {
    if depth > MAX_WALK_DEPTH {
        return Ok(());
    }
    let has_cargo_toml = dir.join("Cargo.toml").is_file();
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
        let path = entry.path();
        let Ok(canon) = path.canonicalize() else {
            continue;
        };
        if !canon.starts_with(root_canon) {
            continue;
        }
        if canon.is_dir() {
            let dir_rel = format!("{rel}/");
            if vfs::not_part_of_mod(&dir_rel)
                || (has_cargo_toml && name_str.eq_ignore_ascii_case("target"))
            {
                continue;
            }
            if visited.insert(canon) {
                walk_mod_dir_rec(&path, root_canon, &rel, depth + 1, visited, out)?;
            }
            continue;
        }
        if !canon.is_file() || vfs::not_part_of_mod(&rel) {
            continue;
        }
        if let Some(kind) = container_kind(&rel) {
            out.containers.push((rel.to_ascii_lowercase(), kind, path));
        } else if let Some((stem, restype)) = loose_room_restype(&rel) {
            out.loose_rooms
                .push((rel.to_ascii_lowercase(), stem, restype, path));
        }
    }
    Ok(())
}
