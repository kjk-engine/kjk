//! Which file a KOTOR resource name resolves to: the install's sources as an
//! ordered stack of layers, lowest first, where the highest layer holding a
//! name wins.
//!
//! The order is the executables' (`CExoResMan::GetKeyEntry`, read from
//! TSL's Mac executable: journal 2026-11-05-override-precedence). A lookup
//! searches the sources by kind (`Rank`), highest first, and among sources
//! of one kind the one added last:
//!
//! 1. `chitin.key` BIFs
//! 2. ERFs of priority 2: `texturepacks/swpc_tex_gui.erf`, the texture
//!    pack for the chosen quality, `lips/global.mod`,
//!    `lips/localization.mod`, then a module's `lips/<module>_loc.mod` and
//!    its `.mod` (or, without one, its `_dlg.erf`)
//! 3. RIMs: the global ones in `rims/`, in the order below, then a
//!    module's `_s.rim` and its `.rim` (neither when it has a `.mod`)
//! 4. ERFs of priority 1: `patch.erf`
//! 5. `override/`: its top level, then (TSL only) its subfolders one level
//!    down, in name order; the first file of a name wins. Over it, each
//!    Steam Workshop item's `override/`, its top level alone
//!
//! So `override/` beats everything a module brings, which is how the games
//! take a mod's DLG, NCS or UTC for a module's own.
//!
//! Stream folders (`streammusic/`, `streamsounds/`, `streamwaves/` or
//! `streamvoice/`, `movies/`) are not in the stack. The games' executables
//! build paths into each of them by name, so each is its own namespace,
//! searched recursively, and asked for by folder.
//!
//! The Workshop items TSL loads (`DirIndex::workshop`) rank in their load
//! order, the last one winning, as TSL's executable has them
//! (`LoadSteamMods`, `GetOverridePath`): their `override/` over the game's;
//! every copy of a module's `.mod`, lips and `_dlg.erf`, the game folder's
//! lowest; its `.rim` the last item's, but its `_s.rim` the first item's
//! (`CExoResMan::AsyncLoad` searches those from the first); and per file,
//! `dialog.tlk`, movies and the stream folders' the last item's that has
//! it, the game folder's when none has.
//!
//! The install's sources are the same for every module. `Resolver::base`
//! opens them once; `with_module` ranks one module's archives among a
//! base's without reading the base's archives again (its layers are shared).
//!
//! Over them all, the rulebook's layer (`RULEBOOK`): each table the
//! rulebook changes (`rules::TABLE_CHANGES`, `data/rules/tables/`), as the
//! layers below resolve it, with its cells changed, so every reader of a
//! 2DA reads the game's tables as the rulebook has them.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use fmt_odyssey::ResType;
use fmt_odyssey::texture::{Texture, texture_txi};
use fmt_odyssey::tlk::{LENT_FLAG, Tlk, TlkEntry};
use fmt_odyssey::twoda::TwoDa;
use fmt_odyssey::txi::Txi;

use crate::archive::Archive;
use crate::chitin::Chitin;
use crate::lent::{LENT, LENT_FILES, Lent};
use crate::mod_layer::{FileRow, ModFile, ModLayer, dir_files};
use crate::profile::MountedMod;
use crate::provider::{ModuleManifest, MountedProvider, ResourceProvider};
use crate::rows::ROWS;
use crate::{DirIndex, FileCopy, Game};
use rules::rows::RowMaps;

const GLOBAL_RIMS: &[&str] = &[
    "mainmenu.rim",
    "mainmenudx.rim",
    "legal.rim",
    "legaldx.rim",
    "global.rim",
    "subglobaldx.rim",
    "miniglobaldx.rim",
    "globaldx.rim",
    "chargen.rim",
    "chargendx.rim",
];

const GLOBAL_LIPS: &[&str] = &["global.mod", "localization.mod"];

/// The types a stream folder's sound is: a WAV, or an MP3 (`.mp3`).
const SOUNDS: [ResType; 2] = [ResType::WAV, ResType::BMU];

/// The characters a resref holds (the archives' name fields).
const RESREF_LEN: usize = 16;

/// The keys `name` is looked up by: itself, lowercase, then, when it is
/// longer than a resref, its first 16 characters.
fn resrefs(name: &str) -> impl Iterator<Item = String> {
    let name = name.to_ascii_lowercase();
    let cut = (name.len() > RESREF_LEN)
        .then(|| name.get(..RESREF_LEN).map(str::to_string))
        .flatten();
    std::iter::once(name).chain(cut)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureQuality {
    High,
    Medium,
    Low,
}

impl TextureQuality {
    /// The archive in the install's `texturepacks/` folder that holds the
    /// game's textures at this quality.
    pub fn pack(self) -> &'static str {
        match self {
            TextureQuality::High => "swpc_tex_tpa.erf",
            TextureQuality::Medium => "swpc_tex_tpb.erf",
            TextureQuality::Low => "swpc_tex_tpc.erf",
        }
    }
}

/// Whether `rest`, a lowercase path inside `override/`, is a file the games
/// read as a resource: within the depth `game` reads (TSL one subfolder
/// down, K1 the top level), and named as a resource type other than TXT.
/// A TXT there is a document (a mod's readme, Aspyr's controller settings,
/// whose line endings differ by platform); kjk reads none.
/// `fingerprint::covered` covers these alone, so co-op compares exactly
/// what the resolver serves from `override/`.
pub fn read_from_override(game: Game, rest: &str) -> bool {
    let within = match game {
        Game::Kotor2 => rest.matches('/').count() <= 1,
        _ => !rest.contains('/'),
    };
    within && resource_file(rest.rsplit('/').next().unwrap_or(rest))
}

/// Whether `rest`, a lowercase path inside a Workshop item's `override/`,
/// is a file the game reads: its top level alone (only a folder named
/// `OVERRIDE:` reads subfolders, `AddDirectoryContents`), as
/// `read_from_override` takes a file.
pub fn read_from_item_override(rest: &str) -> bool {
    !rest.contains('/') && resource_file(rest)
}

/// Whether a lowercase file name in an override folder is a resource the
/// games read: not a file browser's, and of a resource type other than TXT.
pub(crate) fn resource_file(name: &str) -> bool {
    !crate::system_file(name)
        && name
            .rsplit_once('.')
            .and_then(|(_, extension)| ResType::from_extension(extension))
            .is_some_and(|restype| restype != ResType::TXT)
}

/// A layer's name without the label of its Workshop item or its mod
/// (`ModLayer::label`): `modules/m01.mod` for
/// `workshop/485537937/modules/m01.mod` and for `mod/k1cp/modules/m01.mod`.
pub fn in_folder(name: &str) -> &str {
    ["workshop/", "mod/"]
        .iter()
        .find_map(|label| name.strip_prefix(label))
        .and_then(|rest| rest.split_once('/'))
        .map_or(name, |(_, rest)| rest)
}

/// How deep a folder layer reads (`Resolver::folder`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Depth {
    Top,
    /// The top level, then its subfolders' files (not theirs).
    OneLevel,
    All,
}

/// The rulebook's layer: the tables it changes (`stack_rulebook`).
pub const RULEBOOK: &str = "rulebook";

/// Where a resource's bytes are: a whole loose file, or a span of an
/// archive; or, for the rulebook's layer, held (`path` then names it).
#[derive(Debug, Clone)]
pub struct Location {
    pub path: PathBuf,
    pub offset: u64,
    pub size: u64,
    pub held: Option<Arc<[u8]>>,
    /// Direct zero-extraction `KJKM` v1 archive entry reference (PR 4.4).
    pub kjkm: Option<(Arc<crate::kjkm::KjkmArchive>, String)>,
}

const ARCHIVE_FILES_KEPT: usize = 64;

static ARCHIVE_FILES: Mutex<Vec<(PathBuf, Arc<File>, u64)>> = Mutex::new(Vec::new());

/// The name of the module whose archive is at `rel` (a path in lower case
/// inside an install, a Workshop item or a mod), if it is one: a `.rim` or
/// a `.mod` directly under `modules/`, other than a `_s.rim` half.
fn module_name(rel: &str) -> Option<String> {
    let name = rel.strip_prefix("modules/")?;
    let stem = name
        .strip_suffix(".rim")
        .or_else(|| name.strip_suffix(".mod"))?;
    (!stem.contains('/') && !stem.ends_with("_s")).then(|| stem.to_string())
}

fn is_archive_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("bif")
                || ext.eq_ignore_ascii_case("erf")
                || ext.eq_ignore_ascii_case("rim")
                || ext.eq_ignore_ascii_case("mod")
                || ext.eq_ignore_ascii_case("sav")
        })
}

#[cfg(windows)]
fn open_bg_archive(path: &Path) -> io::Result<(Arc<File>, u64)> {
    const STREAM_ARCHIVE_FILES_KEPT: usize = 8;
    std::thread_local! {
        static STREAM_FILES: std::cell::RefCell<Vec<(PathBuf, Arc<File>, u64)>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    if let Some(found) = STREAM_FILES.with(|cell| {
        let mut files = cell.borrow_mut();
        let pos = files.iter().position(|(p, ..)| p == path)?;
        let last = files.len() - 1;
        if pos != last {
            let entry = files.remove(pos);
            files.push(entry);
        }
        let (_, file, len) = &files[last];
        Some((file.clone(), *len))
    }) {
        return Ok(found);
    }
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let file = Arc::new(file);
    STREAM_FILES.with(|cell| {
        let mut files = cell.borrow_mut();
        if files.len() >= STREAM_ARCHIVE_FILES_KEPT {
            files.remove(0);
        }
        files.push((path.to_path_buf(), file.clone(), len));
    });
    Ok((file, len))
}

fn open_archive(path: &Path) -> io::Result<(Arc<File>, u64)> {
    if let Ok(mut files) = ARCHIVE_FILES.lock()
        && let Some(pos) = files.iter().position(|(p, ..)| p == path)
    {
        let last = files.len() - 1;
        if pos != last {
            let entry = files.remove(pos);
            files.push(entry);
        }
        let (_, file, len) = &files[last];
        return Ok((file.clone(), *len));
    }
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let file = Arc::new(file);
    if let Ok(mut files) = ARCHIVE_FILES.lock() {
        if let Some(pos) = files.iter().position(|(p, ..)| p == path) {
            let (_, existing, existing_len) = &files[pos];
            return Ok((existing.clone(), *existing_len));
        }
        if files.len() >= ARCHIVE_FILES_KEPT {
            files.remove(0);
        }
        files.push((path.to_path_buf(), file.clone(), len));
    }
    Ok((file, len))
}

/// Physical cache key `(path, offset, size, modified_nanos)` for a disk-backed
/// resource. For archive spans (`offset > 0` or archive file), `modified_nanos`
/// is `None` (stock archives never change during a run); for loose files,
/// `modified_nanos` tracks the file's filesystem modification timestamp so
/// same-size overwrites invalidate process-wide caches immediately.
pub type LocationCacheKey = (PathBuf, u64, u64, Option<u128>);

fn loose_file_meta(path: &Path) -> Option<(u64, u128)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Some((meta.len(), modified))
}

fn is_transient_loose_io(err: &io::Error) -> bool {
    if matches!(
        err.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
    ) {
        return true;
    }
    #[cfg(windows)]
    {
        // ERROR_SHARING_VIOLATION (32) / ERROR_LOCK_VIOLATION (33)
        if matches!(err.raw_os_error(), Some(32 | 33)) {
            return true;
        }
    }
    false
}

impl Location {
    /// A span of a file on disk.
    pub fn on_disk(path: PathBuf, offset: u64, size: u64) -> Location {
        Location {
            path,
            offset,
            size,
            held: None,
            kjkm: None,
        }
    }

    /// A resource entry read lazily on demand from a mounted `KJKM` v1 archive
    /// with zero disk extraction (PR 4.4).
    pub fn from_kjkm(
        archive: Arc<crate::kjkm::KjkmArchive>,
        entry_path: String,
        size: u64,
    ) -> Location {
        Location {
            path: PathBuf::from(&entry_path),
            offset: 0,
            size,
            held: None,
            kjkm: Some((archive, entry_path)),
        }
    }

    /// Physical `(path, offset, size)` key when backed by disk, or `None` when
    /// backed by an in-memory buffer (`held`) or `KJKM` archive (`kjkm`).
    pub fn cache_key(&self) -> Option<(&Path, u64, u64)> {
        (self.held.is_none() && self.kjkm.is_none()).then_some((
            self.path.as_path(),
            self.offset,
            self.size,
        ))
    }

    /// Like [`Self::cache_key`], also recording filesystem modification time
    /// (and current byte length) for loose files so same-size hot-reload
    /// overwrites never return stale cached assets.
    pub fn cache_key_with_mtime(&self) -> Option<LocationCacheKey> {
        if self.held.is_some() || self.kjkm.is_some() {
            return None;
        }
        if self.offset > 0 || is_archive_path(&self.path) {
            return Some((self.path.clone(), self.offset, self.size, None));
        }
        let (len, modified) = loose_file_meta(&self.path).unwrap_or((self.size, 0));
        Some((self.path.clone(), self.offset, len, Some(modified)))
    }

    /// The span `offset..offset + size` of `bytes` held in memory, such as a
    /// module read out of a packed mod. `path` names where the bytes came
    /// from.
    pub fn held_span(path: PathBuf, bytes: Arc<[u8]>, offset: u64, size: u64) -> Location {
        Location {
            path,
            offset,
            size,
            held: Some(bytes),
            kjkm: None,
        }
    }

    /// Fails without reading when the span runs past the file's end.
    pub fn read(&self) -> io::Result<Vec<u8>> {
        if let Some(held) = &self.held {
            let start = usize::try_from(self.offset).unwrap_or(usize::MAX);
            let end = start.saturating_add(usize::try_from(self.size).unwrap_or(usize::MAX));
            return held.get(start..end).map(<[u8]>::to_vec).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!(
                        "{}+{} runs past the {}-byte copy of {}",
                        self.offset,
                        self.size,
                        held.len(),
                        self.path.display()
                    ),
                )
            });
        }
        if let Some((archive, entry_path)) = &self.kjkm {
            return archive
                .read_entry_bounded(entry_path, crate::kjkm::MAX_ENTRY_UNCOMPRESSED as u64)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()));
        }
        if rules::task_budget::is_cancelled() {
            rules::task_budget::mark_tainted();
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        let delay_ms = rules::task_budget::vfs_read_delay_ms();
        if delay_ms > 0 {
            let mut left = delay_ms;
            while left > 0 {
                if rules::task_budget::is_cancelled() {
                    rules::task_budget::mark_tainted();
                    return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
                }
                let step = left.min(2);
                std::thread::sleep(std::time::Duration::from_millis(step));
                left -= step;
            }
        }
        if (self.offset > 0 || is_archive_path(&self.path)) && cfg!(any(unix, windows)) {
            let background = rules::task_budget::is_background();
            #[cfg(windows)]
            let (file, len) = if background {
                open_bg_archive(&self.path)?
            } else {
                open_archive(&self.path)?
            };
            #[cfg(not(windows))]
            let (file, len) = open_archive(&self.path)?;
            if self.offset.saturating_add(self.size) > len {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!(
                        "{}+{} runs past the {len}-byte file",
                        self.offset, self.size
                    ),
                ));
            }
            let mut bytes = vec![0; self.size as usize];
            const STREAM_READ_SLICE: usize = 256 * 1024;
            #[cfg(unix)]
            {
                use std::os::unix::fs::FileExt;
                if background && bytes.len() > STREAM_READ_SLICE {
                    let mut filled = 0usize;
                    while filled < bytes.len() {
                        if rules::task_budget::yield_for_audio_io() {
                            rules::task_budget::mark_tainted();
                            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
                        }
                        let end = (filled + STREAM_READ_SLICE).min(bytes.len());
                        file.read_exact_at(&mut bytes[filled..end], self.offset + filled as u64)?;
                        filled = end;
                    }
                } else {
                    if background && rules::task_budget::yield_for_audio_io() {
                        rules::task_budget::mark_tainted();
                        return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
                    }
                    file.read_exact_at(&mut bytes, self.offset)?;
                }
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::FileExt;
                let mut filled = 0usize;
                while filled < bytes.len() {
                    if background && rules::task_budget::yield_for_audio_io() {
                        rules::task_budget::mark_tainted();
                        return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
                    }
                    let end = if background {
                        (filled + STREAM_READ_SLICE).min(bytes.len())
                    } else {
                        bytes.len()
                    };
                    let read =
                        file.seek_read(&mut bytes[filled..end], self.offset + filled as u64)?;
                    if read == 0 {
                        return Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "unexpected end of file",
                        ));
                    }
                    filled += read;
                }
            }
            return Ok(bytes);
        }
        let read_loose = || -> io::Result<Vec<u8>> {
            if rules::task_budget::yield_for_audio_io() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
            }
            let mut file = File::open(&self.path)?;
            let len = file.metadata()?.len();
            if self.offset.saturating_add(self.size) > len {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!(
                        "{}+{} runs past the {len}-byte file",
                        self.offset, self.size
                    ),
                ));
            }
            file.seek(SeekFrom::Start(self.offset))?;
            let mut bytes = vec![0; self.size as usize];
            file.read_exact(&mut bytes)?;
            Ok(bytes)
        };
        let mut attempt = 0u8;
        loop {
            if rules::task_budget::is_cancelled() {
                rules::task_budget::mark_tainted();
                return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
            }
            match read_loose() {
                Ok(bytes) => return Ok(bytes),
                Err(err) if attempt < 5 && is_transient_loose_io(&err) => {
                    attempt += 1;
                    for _ in 0..8 {
                        if rules::task_budget::is_cancelled() {
                            rules::task_budget::mark_tainted();
                            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
                        }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
                Err(err) => return Err(err),
            }
        }
    }
}

pub type ResKey = (String, ResType);

#[derive(Debug)]
pub struct Layer {
    /// Relative path of the source, e.g. `chitin.key` or `modules/end_m01aa.rim`.
    pub name: String,
    pub rank: Rank,
    pub resources: BTreeMap<ResKey, Location>,
    /// Resource keys tombstoned by this layer, hiding any copies in lower layers.
    pub hidden: BTreeSet<ResKey>,
}

/// The kinds of source a lookup searches, lowest first: a higher rank
/// wins whatever was added when (`CExoResMan::GetKeyEntry`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    /// KOTOR 2's files that KOTOR 2's powers lent to KOTOR 1 name and KOTOR
    /// 1 lacks (`lent`): under everything of KOTOR 1's.
    LentFiles,
    /// `chitin.key`'s BIFs.
    Key,
    /// Texture packs, lips, a module's `.mod` and `_dlg.erf`.
    Erf2,
    /// The global RIMs, a module's `.rim` and `_s.rim`.
    Rim,
    /// `patch.erf`.
    Erf1,
    /// `override/`.
    Directory,
    /// The rulebook's tables, made from what everything below resolves.
    Rulebook,
    /// KOTOR 1's tables with KOTOR 2's lent powers added, and their impact
    /// scripts (`lent`), made from what everything below resolves.
    Lent,
    /// `spells.2da` and `feat.2da` in canonical order, and the cells of
    /// other tables that name their rows (`rows`), made from what
    /// everything below resolves.
    Rows,
}

impl Rank {
    /// How the games weigh a source when a texture is held as both a TPC
    /// and a TGA (`Resolver::find_any`), highest best. Both games' executables
    /// sort the sources into four kinds here. A folder (`override/`, its
    /// subfolders, a Workshop item's `override/`) comes first, then a RIM,
    /// then an ERF (`patch.erf`, a texture pack, lips, a module's `.mod`),
    /// then a BIF. Unlike a lookup of one type, `patch.erf` ranks with the
    /// other ERFs here, below the RIMs. kjk's own layers rank above them all.
    fn format_kind(self) -> u8 {
        match self {
            Rank::LentFiles => 0,
            Rank::Key => 1,
            Rank::Erf2 | Rank::Erf1 => 2,
            Rank::Rim => 3,
            Rank::Directory => 4,
            Rank::Rulebook | Rank::Lent | Rank::Rows => 5,
        }
    }
}

/// A source that exists but could not be read, or a loose file whose
/// extension is not a resource type. The layer is kept without it.
#[derive(Debug, Clone)]
pub struct LayerProblem {
    pub source: String,
    pub problem: String,
}

/// The files that no area names, but that mods can bring into every area.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModNames {
    /// The templates of creatures (`[encounters.<name>]` in `mod.toml`, and the records of the
    /// kind `mount`).
    pub creatures: Vec<String>,
    /// The scripts of vehicles (`scripts` in their records).
    pub scripts: Vec<String>,
    /// The animations that the mods add to characters.
    pub animations: Arc<kjk_anim::AnimCatalog>,
}

/// Cloning one is cheap: the layers are shared.
#[derive(Debug, Clone)]
pub struct Resolver {
    pub game: Game,
    pub layers: Vec<Arc<Layer>>,
    /// The stream folders, each its own namespace; never searched by `find`.
    pub streams: Vec<Arc<Layer>>,
    pub problems: Vec<LayerProblem>,
    /// The install's talk table (`dialog.tlk`), read when first asked for
    /// and shared by every resolver stacked on the same base.
    pub talk: TalkTable,
    /// KOTOR 2's Force powers lent to KOTOR 1's data (`lend`).
    pub lent: Option<Arc<Lent>>,
    /// The rows-by-label maps its tables are served by (`rows`); the
    /// identity without a mod's rows.
    pub rows: Arc<RowMaps>,
    /// Virtual overlay directories (staged `ModFolder`s and materialized
    /// `TslPatch` outputs), the folders among `mod_layers`, for the mods'
    /// UI files.
    pub overlay_dirs: Vec<(String, Arc<DirIndex>)>,
    /// Every mod layer of the profile in load order, folders and packed
    /// mods, kept so [`Self::with_module`] mounts their modules and lips.
    pub mod_layers: Vec<ModLayer>,
    /// The modules of the game folder and its Workshop items, which
    /// [`Self::all_modules`] lists with the mod layers' modules.
    pub install_modules: Arc<[String]>,
    /// The power shapes the profile's mods declare (`powers/*.toml`), in
    /// load order; none without a mod that declares any.
    pub power_shapes: Arc<[crate::profile::PowerShape]>,
    /// The lightsaber styles the profile's mods declare (`styles/*.toml`),
    /// in load order; none without a mod that declares any.
    pub saber_styles: Arc<[crate::profile::SaberStyle]>,
    /// What the profile's mods name in their manifests and records. Every area has these
    /// things ready.
    pub mod_names: Arc<ModNames>,
    /// Optional lazy resource provider (such as `map_build`) mounted by
    /// [`Self::with_module`] at the rank of a `.mod` file ([`Rank::Erf2`]).
    pub provider: Option<Arc<dyn ResourceProvider>>,
    /// Provided modules mounted by [`Self::with_module`], each at
    /// [`Rank::Erf2`].
    pub mounted_providers: Vec<Arc<MountedProvider>>,
}

struct ModuleSources<'a> {
    module: String,
    rims: Vec<FileCopy<'a>>,
    mods: Vec<FileCopy<'a>>,
    overlay_mods: Vec<(String, ModFile<'a>)>,
    overlay_rims: Vec<(String, ModFile<'a>)>,
    provider_manifest: Option<ModuleManifest>,
}

/// `dialog.tlk`: where it is, and once read, its strings (`None` when it
/// is missing or does not read).
#[derive(Debug, Clone, Default)]
pub struct TalkTable {
    /// The file, on disk or in a packed mod.
    file: Option<Location>,
    read: Arc<OnceLock<Option<Arc<Tlk>>>>,
    /// Another game's talk table and the strrefs of the lines it lends
    /// this one (`Tlk::lent`).
    lent: Option<Arc<(TalkTable, Vec<u32>)>>,
    /// The lines the profile's mods add, appended in this order after the
    /// file's own lines (`Tlk::append`).
    added: Option<Arc<[TlkEntry]>>,
}

impl TalkTable {
    /// A talk table backed by `path` on disk.
    pub fn at(path: PathBuf) -> TalkTable {
        TalkTable::of(Some(Location::on_disk(path, 0, 0)))
    }

    /// A talk table read from `file`. A file on disk is read whole,
    /// whatever its span says.
    fn of(file: Option<Location>) -> TalkTable {
        TalkTable {
            file,
            read: Arc::default(),
            lent: None,
            added: None,
        }
    }

    /// This talk table with `lines` appended after the file's own lines.
    /// The first of them gets the strref that is the file's line count.
    /// When this table already read the file and has no lines added or
    /// lent, the new table starts from a copy of what it read, so the file
    /// is not read and parsed a second time. Otherwise it is read anew.
    pub fn adding(&self, lines: Arc<[TlkEntry]>) -> TalkTable {
        let read: Arc<OnceLock<Option<Arc<Tlk>>>> = Arc::default();
        if self.lent.is_none()
            && self.added.is_none()
            && let Some(Some(tlk)) = self.read.get()
        {
            let mut tlk = Tlk::clone(tlk);
            for line in lines.iter() {
                tlk.append(line.clone());
            }
            let _ = read.set(Some(Arc::new(tlk)));
        }
        TalkTable {
            file: self.file.clone(),
            read,
            lent: self.lent.clone(),
            added: Some(lines),
        }
    }

    /// The file it is read from: the file on disk, or the packed mod that
    /// holds it.
    pub fn path(&self) -> Option<&Path> {
        let file = self.file.as_ref()?;
        match &file.kjkm {
            Some((archive, _)) => archive.source_path(),
            None => Some(&file.path),
        }
    }

    pub fn get(&self) -> Option<Arc<Tlk>> {
        self.read
            .get_or_init(|| {
                let file = self.file.as_ref()?;
                let bytes = match file.kjkm {
                    Some(_) => file.read(),
                    None => std::fs::read(&file.path),
                }
                .ok()?;
                let mut tlk = Tlk::parse(&bytes).ok()?;
                for line in self.added.iter().flat_map(|added| added.iter()) {
                    tlk.append(line.clone());
                }
                if let Some((from, strrefs)) = self.lent.as_deref()
                    && let Some(from) = from.get()
                {
                    for &strref in strrefs {
                        if let Some(entry) = from.entries.get(strref as usize) {
                            tlk.lent.insert(strref | LENT_FLAG, entry.clone());
                        }
                    }
                }
                Some(Arc::new(tlk))
            })
            .clone()
    }

    /// This talk table (read anew) with `from`'s lines of `strrefs` lent
    /// to it.
    fn lending(&self, from: TalkTable, strrefs: Vec<u32>) -> TalkTable {
        TalkTable {
            file: self.file.clone(),
            read: Arc::default(),
            lent: Some(Arc::new((from, strrefs))),
            added: self.added.clone(),
        }
    }
}

#[derive(Debug)]
pub enum ResolveError {
    NotOdyssey(Game),
    Chitin(String),
    NoSuchModule(String),
    Profile(String),
}

/// The words of `ResolveError::NoSuchModule`'s message before the module's
/// name and after it. The message is written with them and read back with
/// them (`ResolveError::missing_module`), so the two cannot drift apart.
const NO_MODULE: &str = "no module ";
const NO_MODULE_FILES: &str = ": no modules/";

impl ResolveError {
    /// The module that an error's text says the game's folder lacks: the
    /// name in a `NoSuchModule` message, also with other text round it.
    /// The errors of a load are passed on as text, so the game finds the
    /// reason in the text, to say it for the player
    /// (`game::session_flow`).
    pub fn missing_module(text: &str) -> Option<&str> {
        let (_, rest) = text.split_once(NO_MODULE)?;
        let (module, _) = rest.split_once(NO_MODULE_FILES)?;
        Some(module.trim())
    }
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveError::NotOdyssey(game) => write!(f, "{} is not a KOTOR game", game.key()),
            ResolveError::Chitin(error) => write!(f, "chitin.key: {error}"),
            ResolveError::NoSuchModule(module) => {
                write!(
                    f,
                    "{NO_MODULE}{module}{NO_MODULE_FILES}{module}.rim or .mod"
                )
            }
            ResolveError::Profile(error) => write!(f, "profile: {error}"),
        }
    }
}

/// One resource after precedence: the winning layer and the layers it hides.
#[derive(Debug)]
pub struct Resolved<'a> {
    pub layer: &'a Layer,
    pub location: &'a Location,
    /// Lower layers holding the same name, highest first.
    pub shadowed: Vec<(&'a Layer, &'a Location)>,
}

impl Resolved<'_> {
    /// Whether the resource is a mod's. A mod's file is read from an
    /// override folder (the game's own or a Workshop item's), and it is
    /// not one of the files Aspyr's KOTOR 2 ships there itself
    /// (`STOCK_OVERRIDE`, and for its layouts their bytes too,
    /// `STOCK_LAYOUTS`). The screens place and colour a mod's layouts
    /// and art as KOTOR 2 does, and the game's own as kjk does.
    pub fn is_mod(&self) -> bool {
        if self.layer.rank != Rank::Directory {
            return false;
        }
        let name = self
            .location
            .path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        !stock_override(&name, self.location.size) || !stock_layout_bytes(&name, self.location)
    }
}

/// Aspyr's own layouts in its override folder, with the FNV-1a digest
/// (64 bits) of their bytes. A mod that only changes numbers in a layout
/// keeps its size (the Widescreen UI Fix's `equip_p` does), so a layout
/// of a stock name and size is Aspyr's only when its bytes are too.
const STOCK_LAYOUTS: &[(&str, u64)] = &[
    ("custpnl_p.gui", 0xae82_f2a8_fe2c_0339),
    ("equip_p.gui", 0x9d93_6c48_28d7_5cb5),
    ("mainmenu8x6_p.gui", 0x108a_5e6d_fceb_a244),
    ("optgraphics_p.gui", 0xab7a_be93_fdbd_559b),
    ("saveload_p.gui", 0x6540_bd44_9dfe_d654),
];

/// Whether a stock file named `name` holds Aspyr's bytes: always for a
/// file that is not one of Aspyr's layouts (`STOCK_LAYOUTS`) or cannot be
/// read, else when its digest is the stock one.
fn stock_layout_bytes(name: &str, location: &Location) -> bool {
    let name = name.to_ascii_lowercase();
    let Some(&(_, digest)) = STOCK_LAYOUTS.iter().find(|(stock, _)| *stock == name) else {
        return true;
    };
    location
        .read()
        .map_or(true, |bytes| fnv1a(&bytes) == digest)
}

/// The FNV-1a digest (64 bits) of `bytes`.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The files Aspyr's KOTOR 2 ships in its `override/` folder, by lower-case
/// name and byte size. They are the game's own files (its pad art, larger
/// font sheets, a few layouts and models), though they sit where mods go,
/// so they are not taken for a mod's. A file of one of these names but of
/// another size is a mod's copy.
const STOCK_OVERRIDE: &[(&[&str], u64)] = &[
    (
        &[
            "cntrl_ps3_eng.tga",
            "cntrl_ps3_fre.tga",
            "cntrl_ps3_ger.tga",
            "cntrl_ps3_ita.tga",
            "cntrl_ps3_spa.tga",
            "cntrl_xb360_eng.tga",
            "cntrl_xb360_fre.tga",
            "cntrl_xb360_ger.tga",
            "cntrl_xb360_ita.tga",
            "cntrl_xb360_spa.tga",
        ],
        6_566_444,
    ),
    (
        &[
            "cus_button_a.tga",
            "cus_button_aps.tga",
            "cus_button_b.tga",
            "cus_button_bps.tga",
            "cus_button_x.tga",
            "cus_button_xps.tga",
            "cus_button_y.tga",
            "cus_button_yps.tga",
        ],
        35_388,
    ),
    (&["cus_gpad_bg.tga"], 1_432_844),
    (
        &[
            "cus_gpad_fper.tga",
            "cus_gpad_fper2.tga",
            "cus_gpad_gen.tga",
            "cus_gpad_gen2.tga",
            "cus_gpad_hand.tga",
            "cus_gpad_hand2.tga",
            "cus_gpad_help.tga",
            "cus_gpad_help2.tga",
            "cus_gpad_map.tga",
            "cus_gpad_map2.tga",
            "cus_gpad_save.tga",
            "cus_gpad_save2.tga",
            "cus_gpad_solo.tga",
            "cus_gpad_solo2.tga",
            "cus_gpad_solox.tga",
            "cus_gpad_solox2.tga",
            "cus_gpad_ste.tga",
            "cus_gpad_ste2.tga",
            "cus_gpad_ste3.tga",
        ],
        21_848,
    ),
    (&["custom.txt"], 4_884),
    (&["custpnl_p.gui"], 16_367),
    (&["d2xfnt_d16x16b.tga"], 4_194_348),
    (&["d2xfont16x16b.tga", "d2xfont16x16b_ps.tga"], 1_048_620),
    (&["d3xfnt_d16x16b.tga"], 16_777_260),
    (&["d3xfont16x16b.tga", "d3xfont16x16b_ps.tga"], 4_194_348),
    (&["diafnt16x16b_ps.tga", "dialogfont16x16b.tga"], 262_188),
    (&["equip_p.gui"], 37_553),
    (&["fx_step_splash.mdl"], 3_677),
    (&["gamepad.txt"], 501),
    (&["gui_scroll.wav"], 1_964),
    (&["handmaiden.dlg"], 1_372_903),
    (
        &["lbl_miscroll_open_f.tga", "lbl_miscroll_open_f2.tga"],
        31_196,
    ),
    (&["mainmenu8x6_p.gui"], 14_367),
    (&["optgraphics_p.gui"], 14_985),
    (&["saveload_p.gui"], 15_538),
    (&["v_damagetat.mdl"], 3_751),
    (&["w_rockpoisn.mdl"], 26_999),
];

/// Whether a loose file named `name` (any case) of `size` bytes is one of
/// the files Aspyr's KOTOR 2 ships in its override folder
/// (`STOCK_OVERRIDE`).
pub fn stock_override(name: &str, size: u64) -> bool {
    let name = name.to_ascii_lowercase();
    STOCK_OVERRIDE
        .iter()
        .any(|(names, bytes)| *bytes == size && names.contains(&name.as_str()))
}

impl Resolver {
    /// The install's layers, with `module`'s archives on top when given.
    pub fn open(
        game: Game,
        index: &DirIndex,
        module: Option<&str>,
        quality: TextureQuality,
    ) -> Result<Resolver, ResolveError> {
        let base = Resolver::base(game, index, quality)?;
        match module {
            Some(module) => base.with_module(index, module),
            None => Ok(base),
        }
    }

    /// The install's layers staged with a scoped [`crate::profile::ProfileMount`],
    /// layering enabled virtual `ModFolder` layers in profile order over
    /// `override/` and Workshop without writing to the game install.
    pub fn open_with_profile(
        game: Game,
        index: &DirIndex,
        module: Option<&str>,
        quality: TextureQuality,
        mount: &crate::profile::ProfileMount,
    ) -> Result<Resolver, ResolveError> {
        let base = Resolver::base_with_profile(game, index, quality, mount)?;
        match module {
            Some(module) => base.with_module(index, module),
            None => Ok(base),
        }
    }

    /// The layers every module shares (1 to 7 above) and the stream
    /// folders.
    pub fn base(
        game: Game,
        index: &DirIndex,
        quality: TextureQuality,
    ) -> Result<Resolver, ResolveError> {
        Self::base_with_options(game, index, quality, true, true, Vec::new())
    }

    /// The stock install alone: `chitin.key` and its BIF files, the global RIM
    /// files, `texturepacks/`, global lips and `patch.erf`, with no
    /// `override/`, no Steam Workshop items and no mod layers (decision D1).
    pub fn stock(
        game: Game,
        index: &DirIndex,
        quality: TextureQuality,
    ) -> Result<Resolver, ResolveError> {
        let stock_index = index.without_workshop();
        Self::base_with_options(game, &stock_index, quality, false, false, Vec::new())
    }

    /// This resolver with `provider` attached as its lazy module resource
    /// provider. Constructing or attaching a provider builds no rooms.
    pub fn with_provider(&self, provider: Arc<dyn ResourceProvider>) -> Resolver {
        let mut resolver = self.clone();
        resolver.provider = Some(provider);
        resolver
    }

    /// Any build problems recorded by lazily mounted providers on this
    /// resolver.
    pub fn provider_problems(&self) -> Vec<LayerProblem> {
        self.mounted_providers
            .iter()
            .flat_map(|mounted| mounted.problems())
            .collect()
    }

    /// Like [`Resolver::base`], configured from a read-only [`crate::profile::ProfileMount`].
    pub fn base_with_profile(
        game: Game,
        index: &DirIndex,
        quality: TextureQuality,
        mount: &crate::profile::ProfileMount,
    ) -> Result<Resolver, ResolveError> {
        if mount.profile.game != game {
            return Err(ResolveError::Profile(format!(
                "profile {:?} targets {}, expected {}",
                mount.profile.name,
                mount.profile.game.key(),
                game.key()
            )));
        }
        let mut mod_layers = Vec::new();
        for (name, layer) in mount.mod_layers() {
            mod_layers.push(match layer {
                MountedMod::Folder(path) => ModLayer::Folder {
                    name: name.to_string(),
                    files: Arc::new(mount.folder_index(path).map_err(|err| {
                        ResolveError::Profile(format!(
                            "failed indexing virtual mod folder {name:?} ({}): {err}",
                            path.display()
                        ))
                    })?),
                },
                MountedMod::Archive(archive) => ModLayer::Archive {
                    name: name.to_string(),
                    archive: Arc::clone(archive),
                },
            });
        }
        Self::base_with_options(
            game,
            index,
            quality,
            mount.profile.uses_override(),
            mount.profile.uses_workshop(),
            mod_layers,
        )
    }

    /// Fast incremental mod-layer remount for live hot-reload: keeps all stock
    /// install layers (`chitin.key`, global RIMs, texture packs, `override/`,
    /// Workshop, streams, and any mounted module archives) untouched by sharing
    /// their `Arc<Layer>`s, re-indexes ONLY the active loose `ModFolder` layers
    /// on disk via [`DirIndex::of_mod_folder`], and optionally re-stacks
    /// `rulebook`/`rows`/`lend` when `.2da` tables changed.
    pub fn remount_mod_folders(
        &self,
        mount: &crate::profile::ProfileMount,
        restack_tables: bool,
    ) -> Result<Resolver, ResolveError> {
        let mut mod_layers = Vec::new();
        for (name, layer) in mount.mod_layers() {
            mod_layers.push(match layer {
                MountedMod::Folder(path) => ModLayer::Folder {
                    name: name.to_string(),
                    files: Arc::new(mount.folder_index(path).map_err(|err| {
                        ResolveError::Profile(format!(
                            "failed indexing virtual mod folder {name:?} ({}): {err}",
                            path.display()
                        ))
                    })?),
                },
                MountedMod::Archive(archive) => ModLayer::Archive {
                    name: name.to_string(),
                    archive: Arc::clone(archive),
                },
            });
        }
        let mut resolver = self.clone();
        resolver
            .layers
            .retain(|layer| !layer.name.starts_with("mod/"));
        resolver
            .problems
            .retain(|problem| !problem.source.starts_with("mod/"));
        resolver.overlay_dirs = mod_layers
            .iter()
            .filter_map(|layer| match layer {
                ModLayer::Folder { name, files } => Some((name.clone(), Arc::clone(files))),
                ModLayer::Archive { .. } => None,
            })
            .collect();
        let depth = if resolver.game == Game::Kotor2 {
            Depth::OneLevel
        } else {
            Depth::Top
        };
        for layer in &mod_layers {
            let label = layer.label();
            let files = layer.files();
            for lips in GLOBAL_LIPS {
                let rel = format!("lips/{lips}");
                if let Some((file, _)) = layer.get(&rel) {
                    resolver.open_mod_archive(format!("{label}{rel}"), file, Rank::Erf2);
                }
            }
            if let Some(dir_layer) = resolver.folder(&files, &label, "override", depth) {
                resolver.push(dir_layer);
            }
            if let Some(root_layer) = resolver.mod_root_folder(&files, &label) {
                resolver.push(root_layer);
            }
        }
        // Refresh mod `dialog.tlk` override if present.
        if let Some(talk_loc) = mod_layers.iter().rev().find_map(|layer| {
            let (file, size) = layer.get("dialog.tlk")?;
            Some(file.location(size))
        }) {
            resolver.talk = TalkTable::of(Some(talk_loc));
        }
        resolver.mod_layers = mod_layers;
        if restack_tables {
            resolver.stack_rulebook();
            resolver.stack_rows();
            resolver.stack_lent();
        }
        Ok(resolver)
    }

    /// Returns a copy of this resolver with only the mods' UI files (`ui/`),
    /// layouts (`.gui`), UI art (`.tga`, `.tpc`), and font/texture metadata
    /// (`.txi`) layered on top. `dialog.tlk`, 2DAs, templates, scripts,
    /// modules, lips, and stream audio are never mounted, so a KOTOR 1
    /// profile's non-UI files never replace KOTOR 2 skin data.
    pub fn with_ui_overlays(&self, overlays: &[(String, Arc<DirIndex>)]) -> Resolver {
        if overlays.is_empty() {
            return self.clone();
        }
        let mut resolver = self.clone();
        for (mod_name, mod_index) in overlays {
            resolver
                .overlay_dirs
                .push((mod_name.clone(), Arc::clone(mod_index)));
            resolver.mod_layers.push(ModLayer::Folder {
                name: mod_name.clone(),
                files: Arc::clone(mod_index),
            });
            let label = format!("mod/{mod_name}/");
            let files = dir_files(mod_index);
            if let Some(layer) = resolver
                .folder(&files, &label, "override", Depth::OneLevel)
                .and_then(filter_ui_skin_layer)
            {
                resolver.push(layer);
            }
            if let Some(layer) = resolver
                .mod_root_folder(&files, &label)
                .and_then(filter_ui_skin_layer)
            {
                resolver.push(layer);
            }
        }
        resolver
    }

    fn base_with_options(
        game: Game,
        index: &DirIndex,
        quality: TextureQuality,
        include_override: bool,
        include_workshop: bool,
        mod_layers: Vec<ModLayer>,
    ) -> Result<Resolver, ResolveError> {
        if game == Game::JediAcademy {
            return Err(ResolveError::NotOdyssey(game));
        }
        // The last mod layer's `dialog.tlk` replaces the game's.
        let talk = mod_layers
            .iter()
            .rev()
            .find_map(|layer| {
                let (file, size) = layer.get("dialog.tlk")?;
                Some(file.location(size))
            })
            .or_else(|| {
                let copies = index.copies("dialog.tlk");
                let copy = copies.last()?;
                Some(Location::on_disk(copy.path.to_path_buf(), 0, 0))
            });
        let overlay_dirs = mod_layers
            .iter()
            .filter_map(|layer| match layer {
                ModLayer::Folder { name, files } => Some((name.clone(), Arc::clone(files))),
                ModLayer::Archive { .. } => None,
            })
            .collect();

        let mut resolver = Resolver {
            game,
            layers: Vec::new(),
            streams: Vec::new(),
            problems: Vec::new(),
            talk: TalkTable::of(talk),
            lent: None,
            rows: Arc::default(),
            overlay_dirs,
            mod_layers: Vec::new(),
            install_modules: Resolver::modules_of_install(index).into(),
            power_shapes: Arc::default(),
            saber_styles: Arc::default(),
            mod_names: Arc::default(),
            provider: None,
            mounted_providers: Vec::new(),
        };

        let chitin =
            Chitin::load(index).map_err(|error| ResolveError::Chitin(error.to_string()))?;
        let mut resources = BTreeMap::new();
        for entry in &chitin.entries {
            let path = chitin.bifs[entry.bif]
                .path
                .clone()
                .expect("resolved entries have a BIF on disk");
            resources
                .entry((entry.resref.clone(), entry.restype))
                .or_insert(Location::on_disk(
                    path,
                    u64::from(entry.offset),
                    u64::from(entry.size),
                ));
        }
        for problem in &chitin.problems {
            resolver.problem("chitin.key", format!("{problem:?}"));
        }
        resolver.push(Layer {
            name: "chitin.key".into(),
            rank: Rank::Key,
            resources,
            hidden: BTreeSet::new(),
        });

        for rim in GLOBAL_RIMS {
            resolver.archive(index, &format!("rims/{rim}"), Rank::Rim);
        }
        resolver.archive(index, "texturepacks/swpc_tex_gui.erf", Rank::Erf2);
        // Voice is `streamwaves` in K1's install and `streamvoice` in TSL's
        // (reone and xoreos name it by game); each install has only its
        // own, so whichever is there is mounted.
        let streams = [
            "streammusic",
            "streamsounds",
            "streamwaves",
            "streamvoice",
            "movies",
        ];
        // The files of the game folder, of each Workshop item, and of each
        // mod layer in load order, each with the label of its layers.
        let install_files: Vec<(String, Vec<FileRow>)> =
            std::iter::once((String::new(), dir_files(index)))
                .chain(
                    index
                        .workshop()
                        .iter()
                        .map(|item| (format!("{}/", item.label()), dir_files(&item.files))),
                )
                .collect();
        let mod_files: Vec<(String, Vec<FileRow>)> = mod_layers
            .iter()
            .map(|layer| (layer.label(), layer.files()))
            .collect();
        for folder in streams {
            let mut copies = install_files
                .iter()
                .chain(&mod_files)
                .filter_map(|(label, files)| resolver.folder(files, label, folder, Depth::All));
            // Per file, the last item's copy, the game folder's lowest; a
            // sound is a `.wav` or an `.mp3` of its name, either replacing
            // the other below it.
            if let Some(mut layer) = copies.next() {
                for item in copies.collect::<Vec<_>>() {
                    for (resref, restype) in item.resources.keys() {
                        if SOUNDS.contains(restype) {
                            for sound in SOUNDS {
                                layer.resources.remove(&(resref.clone(), sound));
                            }
                        }
                    }
                    layer.resources.extend(item.resources);
                }
                layer.name = folder.to_string();
                resolver.streams.push(Arc::new(layer));
            }
        }
        resolver.archive(
            index,
            &format!("texturepacks/{}", quality.pack()),
            Rank::Erf2,
        );
        for lips in GLOBAL_LIPS {
            let rel = format!("lips/{lips}");
            resolver.archive(index, &rel, Rank::Erf2);
            for layer in &mod_layers {
                if let Some((file, _)) = layer.get(&rel) {
                    resolver.open_mod_archive(format!("{}{rel}", layer.label()), file, Rank::Erf2);
                }
            }
        }
        resolver.archive(index, "patch.erf", Rank::Erf1);
        // TSL reads `override/`'s subfolders one level down; K1 its top
        // level alone (`AddDirectoryContents`).
        let depth = if game == Game::Kotor2 {
            Depth::OneLevel
        } else {
            Depth::Top
        };
        let (game_folder, workshop) = install_files.split_first().expect("the game folder");
        if include_override
            && let Some(layer) = resolver.folder(&game_folder.1, "", "override", depth)
        {
            resolver.push(layer);
        }
        if include_workshop {
            for (label, files) in workshop {
                if let Some(layer) = resolver.folder(files, label, "override", Depth::Top) {
                    resolver.push(layer);
                }
            }
        }
        for (label, files) in &mod_files {
            if let Some(layer) = resolver.folder(files, label, "override", depth) {
                resolver.push(layer);
            }
            if let Some(layer) = resolver.mod_root_folder(files, label) {
                resolver.push(layer);
            }
        }
        resolver.mod_layers = mod_layers;
        resolver.stack_rulebook();
        resolver.stack_rows();
        Ok(resolver)
    }

    fn module_sources<'a>(
        &'a self,
        index: &'a DirIndex,
        module: &str,
    ) -> Result<ModuleSources<'a>, ResolveError> {
        // A copy of an area has the files of the area (`sim_core::campaign::files_of_area`).
        let module = module.split('@').next().unwrap_or(module);
        let module = module.to_ascii_lowercase();
        let rim_rel = format!("modules/{module}.rim");
        let mod_rel = format!("modules/{module}.mod");
        let rims = index.copies(&rim_rel);
        let mods = index.copies(&mod_rel);
        let overlay_mods = self.mod_copies(&mod_rel);
        let overlay_rims = self.mod_copies(&rim_rel);
        let provider_manifest = self
            .provider
            .as_ref()
            .and_then(|provider| provider.describe(&module));
        if rims.is_empty()
            && mods.is_empty()
            && overlay_rims.is_empty()
            && overlay_mods.is_empty()
            && provider_manifest.is_none()
        {
            return Err(ResolveError::NoSuchModule(module));
        }
        Ok(ModuleSources {
            module,
            rims,
            mods,
            overlay_mods,
            overlay_rims,
            provider_manifest,
        })
    }

    /// Each mod layer's copy of the file at `relative`, in load order, with
    /// the name of the resolver layer it becomes (`mod/<name>/<relative>`).
    fn mod_copies(&self, relative: &str) -> Vec<(String, ModFile<'_>)> {
        self.mod_layers
            .iter()
            .filter_map(|layer| {
                let (file, _) = layer.get(relative)?;
                Some((format!("{}{relative}", layer.label()), file))
            })
            .collect()
    }

    /// Returns whether `module` exists in the base install or any active virtual overlay.
    pub fn has_module(&self, index: &DirIndex, module: &str) -> bool {
        self.module_sources(index, module).is_ok()
    }

    /// This resolver with `module`'s archives ranked among its layers (below
    /// `override/` and `patch.erf`); its own layers are shared, not read
    /// again. Meant for a `base`: on another module's resolver, both
    /// modules' archives are in the stack.
    pub fn with_module(&self, index: &DirIndex, module: &str) -> Result<Resolver, ResolveError> {
        let ModuleSources {
            module,
            rims,
            mods,
            overlay_mods,
            overlay_rims,
            provider_manifest,
        } = self.module_sources(index, module)?;
        let mut resolver = self.clone();
        // The game folder's lips, then each item's, its module's and its
        // `localization.mod` (`CSWSModule::AddModuleResources`), followed by
        // any virtual overlays.
        let loc = format!("lips/{module}_loc.mod");
        resolver.archive(index, &loc, Rank::Erf2);
        for item in index.workshop() {
            for lips in [loc.as_str(), "lips/localization.mod"] {
                if let Some(path) = item.files.get(lips) {
                    let name = format!("{}/{lips}", item.label());
                    resolver.open_archive(name, path, Rank::Erf2);
                }
            }
        }
        for layer in &self.mod_layers {
            for lips in [loc.as_str(), "lips/localization.mod"] {
                if let Some((file, _)) = layer.get(lips) {
                    resolver.open_mod_archive(format!("{}{lips}", layer.label()), file, Rank::Erf2);
                }
            }
        }
        // A `.mod` is the whole module: the games then read none of its
        // RIMs or its `_dlg.erf` (`CExoResMan::AsyncLoad`). A provider's
        // module mounts at the same `.mod` rank (`Rank::Erf2`, decision D1).
        if !mods.is_empty() || !overlay_mods.is_empty() || provider_manifest.is_some() {
            for copy in mods {
                resolver.open_archive(copy.name, copy.path, Rank::Erf2);
            }
            for (name, file) in overlay_mods {
                resolver.open_mod_archive(name, file, Rank::Erf2);
            }
            if let (Some(provider), Some(manifest)) = (&self.provider, provider_manifest) {
                resolver
                    .mounted_providers
                    .retain(|mounted| mounted.module() != manifest.module);
                resolver
                    .mounted_providers
                    .push(Arc::new(MountedProvider::new(
                        Arc::clone(provider),
                        manifest,
                    )));
            }
        } else {
            let dlg_rel = format!("modules/{module}_dlg.erf");
            for copy in index.copies(&dlg_rel) {
                resolver.open_archive(copy.name, copy.path, Rank::Erf2);
            }
            for (name, file) in self.mod_copies(&dlg_rel) {
                resolver.open_mod_archive(name, file, Rank::Erf2);
            }
            // `AsyncLoad` searches the items from the first, then the game
            // folder (virtual overlays sit above them if they ship `_s.rim`).
            let s_rel = format!("modules/{module}_s.rim");
            if let Some((name, file)) = self.mod_copies(&s_rel).pop() {
                resolver.open_mod_archive(name, file, Rank::Rim);
            } else {
                let s_rims = index.copies(&s_rel);
                let s_rim = s_rims.iter().find(|copy| copy.item.is_some());
                if let Some(copy) = s_rim.or(s_rims.first()) {
                    resolver.open_archive(copy.name.clone(), copy.path, Rank::Rim);
                }
            }
            // `CServerExoAppInternal::LoadModule` searches from the last item;
            // virtual overlay RIMs override base/workshop RIMs.
            if let Some((name, file)) = overlay_rims.into_iter().last() {
                resolver.open_mod_archive(name, file, Rank::Rim);
            } else if let Some(copy) = rims.into_iter().last() {
                resolver.open_archive(copy.name, copy.path, Rank::Rim);
            }
        }
        resolver.stack_rulebook();
        resolver.stack_lent();
        resolver.stack_rows();
        Ok(resolver)
    }

    /// KOTOR 2's Force powers and feats lent to this KOTOR 1 resolver's
    /// data, from `tsl`'s (`lent`): what was lent, with the rows of each
    /// table (`Lent::rows`, `Lent::feat_rows`) and why a table got none
    /// (`Lent::refused`). Refused with the reasons when neither table gets
    /// any (a mod's rows in both, or a table that does not read); the
    /// resolver is then left as it was. Every resolver stacked on this one
    /// (`with_module`) has them too.
    pub fn lend(&mut self, tsl: &Resolver) -> Result<Arc<Lent>, String> {
        self.unstack_lent();
        let lent = Arc::new(Lent::new(self, tsl)?);
        self.talk = self.talk.lending(tsl.talk.clone(), lent.strrefs.clone());
        self.lent = Some(lent.clone());
        self.stack_lent();
        self.stack_rows();
        Ok(lent)
    }

    /// This resolver with `layer` among its layers by its rank (a probe's
    /// made-up override), and the rulebook's, the lent and the rows layers
    /// made again from what the layers below them now resolve.
    pub fn with_layer(&self, layer: Layer) -> Resolver {
        let mut resolver = self.clone();
        resolver.unstack_lent();
        resolver.push(layer);
        resolver.stack_rulebook();
        resolver.stack_lent();
        resolver.stack_rows();
        resolver
    }

    /// The digest of what KOTOR 2 lent this resolver's data (`lend`) and of
    /// the rows-by-label maps its tables are served by (`rows`). None when
    /// nothing was lent and both maps are the identity. Co-op compares it
    /// (`fingerprint::WorldData::with_lent`), so two machines whose maps
    /// differ do not play together.
    pub fn lent_digest(&self) -> Option<[u8; 32]> {
        if self.lent.is_none() && self.rows.is_identity() {
            return None;
        }
        let mut hasher = blake3::Hasher::new();
        if let Some(lent) = &self.lent {
            hasher.update(&lent.digest);
        }
        hasher.update(b"rows by label\n");
        hasher.update(&self.rows.bytes());
        Some(*hasher.finalize().as_bytes())
    }

    /// The power shapes its mods declare (`power_shapes`), each as a
    /// `spells.2da` row's label, the shape's name and the level.
    pub fn power_shape_rows(&self) -> Vec<(String, String, u8)> {
        let shapes = self.power_shapes.iter();
        shapes
            .map(|shape| (shape.row.clone(), shape.shape.clone(), shape.level))
            .collect()
    }

    /// The lightsaber styles its mods declare (`saber_styles`).
    pub fn saber_styles(&self) -> &[crate::profile::SaberStyle] {
        &self.saber_styles
    }

    /// Canonical-to-install `effecticon.2da` row remapping for lent KOTOR 2
    /// scripts when a KOTOR 1 mod already occupies row 76+.
    pub fn lent_icon_map(&self) -> BTreeMap<u16, u16> {
        self.lent
            .as_ref()
            .map(|lent| lent.icon_map())
            .unwrap_or_else(BTreeMap::new)
    }

    /// Takes off the lent layers and the rows layer above them.
    fn unstack_lent(&mut self) {
        self.layers
            .retain(|layer| ![LENT, LENT_FILES, ROWS].contains(&layer.name.as_str()));
        self.problems
            .retain(|problem| problem.source != LENT && problem.source != ROWS);
        self.rows = Arc::default();
    }

    /// The rows layer (`rows`) made again from what the layers below
    /// resolve, and stacked; none when both maps are the identity. A row
    /// that gets no number is a problem.
    fn stack_rows(&mut self) {
        self.layers.retain(|layer| layer.name != ROWS);
        self.problems.retain(|problem| problem.source != ROWS);
        let (maps, problems) = crate::rows::maps(self);
        for problem in problems {
            self.problem(ROWS, problem);
        }
        if let Some(layer) = crate::rows::layer(self, &maps) {
            self.push(layer);
        }
        self.rows = Arc::new(maps);
    }

    /// The lent layers (`lend`) made again from what the layers below
    /// resolve, and stacked; none without a loan, and a problem when a
    /// module's own `spells.2da` has other rows than the base's.
    fn stack_lent(&mut self) {
        self.unstack_lent();
        let Some(lent) = self.lent.clone() else {
            return;
        };
        match lent.layers(self) {
            Ok((tables, files)) => {
                self.push(tables);
                self.push_shared(files);
            }
            Err(problem) => self.problem(LENT, problem),
        }
    }

    /// The rulebook's layer on top, made again from what the layers below
    /// now resolve (a module's archives may hold a table of their own).
    /// A change naming a row or a column the table lacks is a problem.
    fn stack_rulebook(&mut self) {
        self.unstack_lent();
        self.layers.retain(|layer| layer.name != RULEBOOK);
        self.problems.retain(|problem| problem.source != RULEBOOK);
        let game = self.game.key();
        let mut resources = BTreeMap::new();
        for table in rules::changed_tables(game) {
            let Some(mut parsed) = self.two_da(table) else {
                self.problem(
                    RULEBOOK,
                    format!("{table}.2da: changed, but not in the install"),
                );
                continue;
            };
            let changes = rules::TABLE_CHANGES
                .iter()
                .filter(|change| change.game == game && change.table == table);
            for change in changes {
                if let Err(problem) = change_cell(&mut parsed, change) {
                    self.problem(RULEBOOK, format!("{table}.2da: {problem}"));
                }
            }
            let bytes: Arc<[u8]> = parsed.write().into();
            let location = Location {
                path: PathBuf::from(format!("{RULEBOOK}/{table}.2da")),
                offset: 0,
                size: bytes.len() as u64,
                held: Some(bytes),
                kjkm: None,
            };
            resources.insert((table.to_string(), ResType::TWO_DA), location);
        }
        if !resources.is_empty() {
            self.push(Layer {
                name: RULEBOOK.into(),
                rank: Rank::Rulebook,
                resources,
                hidden: BTreeSet::new(),
            });
        }
    }

    fn problem(&mut self, source: &str, problem: String) {
        self.problems.push(LayerProblem {
            source: source.to_string(),
            problem,
        });
    }

    /// `layer` above every layer of its rank or lower, below every higher
    /// one: of one kind, the source added last wins.
    fn push(&mut self, layer: Layer) {
        self.push_shared(Arc::new(layer));
    }

    /// `push` for a layer other resolvers share.
    fn push_shared(&mut self, layer: Arc<Layer>) {
        let at = self
            .layers
            .iter()
            .position(|other| other.rank > layer.rank)
            .unwrap_or(self.layers.len());
        self.layers.insert(at, layer);
    }

    /// Adds the game folder's archive at `relative` as a layer if the file
    /// exists; a missing one is no layer.
    fn archive(&mut self, index: &DirIndex, relative: &str, rank: Rank) {
        if let Some(path) = index.get(relative) {
            self.open_archive(relative.to_string(), path, rank);
        }
    }

    /// Adds a mod layer's archive `file` (a module, a `_dlg.erf` or a lips
    /// file) as the layer `relative`. An archive inside a packed mod is read
    /// into memory with the packed mod's limit for one entry, and its
    /// resources are read from that copy.
    fn open_mod_archive(&mut self, relative: String, file: ModFile<'_>, rank: Rank) {
        let bytes = match file {
            ModFile::Disk(path) => return self.open_archive(relative, path, rank),
            ModFile::Entry(..) => file.read(),
        };
        let read = bytes.map_err(|err| err.to_string()).and_then(|bytes| {
            let bytes: Arc<[u8]> = bytes.into();
            Archive::from_bytes(Path::new(&relative), &bytes).map(|archive| (bytes, archive))
        });
        match read {
            Ok((bytes, archive)) => {
                let mut resources = BTreeMap::new();
                for entry in archive.entries {
                    resources
                        .entry((entry.resref, entry.restype))
                        .or_insert(Location::held_span(
                            PathBuf::from(&relative),
                            Arc::clone(&bytes),
                            u64::from(entry.offset),
                            u64::from(entry.size),
                        ));
                }
                self.push(Layer {
                    name: relative,
                    rank,
                    resources,
                    hidden: BTreeSet::new(),
                });
            }
            Err(error) => self.problem(&relative, error),
        }
    }

    /// Adds the archive at `path` as the layer `relative`.
    fn open_archive(&mut self, relative: String, path: &Path, rank: Rank) {
        match Archive::open(path) {
            Ok(archive) => {
                let mut resources = BTreeMap::new();
                for entry in archive.entries {
                    resources
                        .entry((entry.resref, entry.restype))
                        .or_insert(Location::on_disk(
                            path.to_path_buf(),
                            u64::from(entry.offset),
                            u64::from(entry.size),
                        ));
                }
                self.push(Layer {
                    name: relative,
                    rank,
                    resources,
                    hidden: BTreeSet::new(),
                });
            }
            Err(error) => self.problem(&relative, error),
        }
    }

    /// A folder of loose files as a layer, if it has any, as deep as
    /// `depth` reads, named `label` and `relative` (`label` names a
    /// Workshop item, `workshop/<id>/`, or is empty). Names are
    /// `resref.ext`; of two files of one name the first is kept: in path
    /// order, and for `Depth::OneLevel` the top level's before its
    /// subfolders'.
    fn folder(
        &mut self,
        files: &[FileRow<'_>],
        label: &str,
        relative: &str,
        depth: Depth,
    ) -> Option<Layer> {
        let prefix = format!("{relative}/");
        let shown = format!("{label}{prefix}");
        let mut files: Vec<(&str, ModFile<'_>, u64)> = files
            .iter()
            .filter_map(|&(key, file, size)| Some((key.strip_prefix(&prefix)?, file, size)))
            .filter(|(rest, _, _)| match depth {
                Depth::Top => !rest.contains('/'),
                Depth::OneLevel => rest.matches('/').count() <= 1,
                Depth::All => true,
            })
            .collect();
        if depth == Depth::OneLevel {
            files.sort_by_key(|(rest, _, _)| rest.contains('/'));
        }
        if files.is_empty() {
            return None;
        }
        let mut resources = BTreeMap::new();
        for (rest, file, size) in files {
            let name = rest.rsplit('/').next().unwrap_or(rest);
            if crate::system_file(name) {
                continue;
            }
            let Some((resref, extension)) = name.rsplit_once('.') else {
                self.problem(&format!("{shown}{rest}"), "no extension".into());
                continue;
            };
            let Some(restype) = ResType::from_extension(extension) else {
                self.problem(
                    &format!("{shown}{rest}"),
                    format!("unknown type .{extension}"),
                );
                continue;
            };
            if relative == "override" && !read_from_override(self.game, rest) {
                continue;
            }
            let key = (resref.to_string(), restype);
            if let Some(kept) = resources.get(&key) {
                let kept: &Location = kept;
                self.problem(
                    &format!("{shown}{rest}"),
                    format!("same name as {}, which is kept", kept.path.display()),
                );
                continue;
            }
            resources.insert(key, file.location(size));
        }
        Some(Layer {
            name: format!("{label}{relative}"),
            rank: Rank::Directory,
            resources,
            hidden: BTreeSet::new(),
        })
    }

    /// Top-level resource files of a mod layer (outside `override/`),
    /// layered at `Rank::Directory` without mutating the base install.
    fn mod_root_folder(&mut self, files: &[FileRow<'_>], label: &str) -> Option<Layer> {
        let mut resources = BTreeMap::new();
        for &(rel, file, size) in files {
            if rel.contains('/') || rel == "dialog.tlk" {
                continue;
            }
            if !resource_file(rel) {
                continue;
            }
            let Some((resref, extension)) = rel.rsplit_once('.') else {
                continue;
            };
            let Some(restype) = ResType::from_extension(extension) else {
                continue;
            };
            let key = (resref.to_string(), restype);
            if let Some(kept) = resources.get(&key) {
                let kept: &Location = kept;
                self.problem(
                    &format!("{label}{rel}"),
                    format!("same name as {}, which is kept", kept.path.display()),
                );
                continue;
            }
            resources.insert(key, file.location(size));
        }
        if resources.is_empty() {
            return None;
        }
        Some(Layer {
            name: label.trim_end_matches('/').to_string(),
            rank: Rank::Directory,
            resources,
            hidden: BTreeSet::new(),
        })
    }

    /// Every module of the install `index` alone, sorted by name, from its
    /// files and its Workshop items' files. It needs no resolver, so it is
    /// the cheap way to ask whether an install has a module when no profile
    /// is open. With a profile open, [`Self::all_modules`] also lists the
    /// modules of the profile's mods.
    pub fn modules_of_install(index: &DirIndex) -> Vec<String> {
        let mut names: Vec<String> = std::iter::once(index)
            .chain(index.workshop().iter().map(|item| &item.files))
            .flat_map(DirIndex::iter)
            .filter_map(|(rel, _)| module_name(rel))
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// Every module this resolver can open with [`Self::with_module`], by
    /// its name (`end_m01aa`), sorted. That is each `.rim` or `.mod` under
    /// `modules/` of the game folder, of its Workshop items and of every mod
    /// layer, folders and packed mods alike. The `_s.rim` halves are folded
    /// in.
    pub fn all_modules(&self) -> Vec<String> {
        let mut names: Vec<String> = self.install_modules.to_vec();
        for layer in &self.mod_layers {
            names.extend(
                layer
                    .files()
                    .into_iter()
                    .filter_map(|(rel, ..)| module_name(rel)),
            );
        }
        if let Some(provider) = &self.provider {
            names.extend(
                provider
                    .modules()
                    .into_iter()
                    .map(|name| name.to_ascii_lowercase()),
            );
        }
        names.sort();
        names.dedup();
        names
    }

    /// The module whose own archives hold each resref of `restype` that
    /// they hold, the first by name where several do: where a template the
    /// shared data lacks is read once its module is left (an item carried
    /// out of the module that made it). Meant for a `base`.
    pub fn module_owners(
        &self,
        index: &DirIndex,
        restype: ResType,
    ) -> std::collections::BTreeMap<String, String> {
        let mut owners = std::collections::BTreeMap::new();
        for module in self.all_modules() {
            let Ok(resolver) = self.with_module(index, &module) else {
                continue;
            };
            for name in resolver.module_names(restype) {
                owners.entry(name).or_insert_with(|| module.clone());
            }
        }
        owners
    }

    /// Every layer once: this (shared) resolver's, then each module's own
    /// archives (`modules`). For walking every copy of every resource.
    pub fn every_layer(&self, index: &DirIndex) -> Vec<Arc<Layer>> {
        let mut layers = self.layers.clone();
        let mut seen: std::collections::BTreeSet<String> =
            layers.iter().map(|layer| layer.name.clone()).collect();
        for module in self.all_modules() {
            if let Ok(resolver) = self.with_module(index, &module) {
                for layer in resolver.layers {
                    if seen.insert(layer.name.clone()) {
                        layers.push(layer);
                    }
                }
                for mounted in &resolver.mounted_providers {
                    for layer in mounted.shared_meta_and_built() {
                        if seen.insert(layer.name.clone()) {
                            layers.push(layer);
                        }
                    }
                }
            }
        }
        layers
    }

    /// A name in one stream folder, e.g. `("streammusic", "mus_main", wav)`;
    /// a WAV asked for may be an `.mp3` (TSL streams either).
    pub fn stream(&self, folder: &str, resref: &str, restype: ResType) -> Option<&Location> {
        let resources = &self
            .streams
            .iter()
            .find(|layer| layer.name.eq_ignore_ascii_case(folder))?
            .resources;
        let resref = resref.to_ascii_lowercase();
        resources.get(&(resref.clone(), restype)).or_else(|| {
            (restype == ResType::WAV)
                .then(|| resources.get(&(resref, ResType::BMU)))
                .flatten()
        })
    }

    /// A sound by resref as the games look one up: `override/` (and mod
    /// overlays, WAV or MP3) first, then `streamsounds/` (WAV or MP3,
    /// where both games stream `c_`/`p_`/`n_` one-shots and creature sound
    /// sets), then the lower archive layers (`patch.erf`, RIMs, ERFs,
    /// `chitin.key`), and finally any other stream folder (`streammusic`,
    /// `streamwaves`/`streamvoice`). Keeping `streammusic` below the
    /// archives preserves TSL's `mus_s_lightshort` and `mus_s_darkshort`
    /// archive jingles (`music`).
    pub fn sound(&self, resref: &str) -> Option<&Location> {
        let wav = ResType::WAV;
        let found = self.find_any(resref, &SOUNDS).map(|(_, found)| found);
        if let Some(ref found) = found
            && found.layer.rank >= Rank::Directory
        {
            return Some(found.location);
        }
        if let Some(streamed) = self.stream("streamsounds", resref, wav) {
            return Some(streamed);
        }
        if let Some(found) = found {
            return Some(found.location);
        }
        self.streams
            .iter()
            .filter(|layer| !layer.name.eq_ignore_ascii_case("streamsounds"))
            .find_map(|layer| self.stream(&layer.name, resref, wav))
    }

    /// A music track by resref as the games stream one: from `streammusic`
    /// first (the area's music, the battle music, its stingers, the
    /// ambience and a conversation's track all play from there), else as
    /// any sound. Only two names differ between the two places, both in
    /// TSL. Its `mus_s_lightshort` and `mus_s_darkshort` in the archives
    /// are the jingles of an alignment shift, and in `streammusic` they
    /// are other pieces that conversations play (the prologue's
    /// `treatinj.dlg`).
    pub fn music(&self, resref: &str) -> Option<&Location> {
        self.stream("streammusic", resref, ResType::WAV)
            .or_else(|| self.sound(resref))
    }

    /// A voiced line's WAV: K1's `streamwaves`, TSL's `streamvoice`.
    pub fn voice(&self, resref: &str) -> Option<&Location> {
        let wav = ResType::WAV;
        ["streamwaves", "streamvoice"]
            .into_iter()
            .find_map(|folder| self.stream(folder, resref, wav))
    }

    /// The resource of a name and type after precedence. A name longer than
    /// a resref (a model's texture name holds 32 characters) that nothing
    /// holds whole is looked up cut to a resref's 16, as the games turn
    /// every name into one.
    pub fn find(&self, resref: &str, restype: ResType) -> Option<Resolved<'_>> {
        resrefs(resref).find_map(|resref| self.find_exact(&resref, restype))
    }

    fn find_exact<'a>(&'a self, resref: &str, restype: ResType) -> Option<Resolved<'a>> {
        let key = (resref.to_string(), restype);
        if self.mounted_providers.is_empty() {
            let mut winner: Option<(&'a Layer, &'a Location)> = None;
            let mut shadowed = Vec::new();
            for layer in self.layers.iter().rev() {
                if let Some(location) = layer.resources.get(&key) {
                    if winner.is_none() {
                        winner = Some((&**layer, location));
                    } else {
                        shadowed.push((&**layer, location));
                    }
                } else if layer.hidden.contains(&key) {
                    break;
                }
            }
            let (layer, location) = winner?;
            return Some(Resolved {
                layer,
                location,
                shadowed,
            });
        }
        let mut winner: Option<(&'a Layer, &'a Location)> = None;
        let mut shadowed = Vec::new();
        let mut hidden = false;
        let mut visit = |layer: &'a Layer, location: &'a Location| {
            if winner.is_none() {
                winner = Some((layer, location));
            } else {
                shadowed.push((layer, location));
            }
        };
        for layer in self.layers.iter().rev() {
            if layer.rank <= Rank::Erf2 {
                continue;
            }
            if let Some(location) = layer.resources.get(&key) {
                visit(layer, location);
            } else if layer.hidden.contains(&key) {
                hidden = true;
                break;
            }
        }
        if !hidden {
            for mounted in self.mounted_providers.iter().rev() {
                if let Some((layer, location)) = mounted.find(&key) {
                    visit(layer, location);
                }
            }
            for layer in self.layers.iter().rev() {
                if layer.rank > Rank::Erf2 {
                    continue;
                }
                if let Some(location) = layer.resources.get(&key) {
                    visit(layer, location);
                } else if layer.hidden.contains(&key) {
                    break;
                }
            }
        }
        let (layer, location) = winner?;
        Some(Resolved {
            layer,
            location,
            shadowed,
        })
    }

    /// The copy of a texture the games load when it is held in more than one
    /// of `restypes` (a TPC and a TGA, in that order), with its type. Both
    /// games' executables first find the copy of each type that a lookup of
    /// that type alone finds. They then take the type whose copy comes from
    /// the best kind of source (`Rank::format_kind`). When two copies come
    /// from sources of one kind, the type listed first wins, so a TPC beats
    /// a TGA. A TGA in `override/` therefore replaces a texture pack's TPC,
    /// but a TPC and a TGA both in `override/` load the TPC. A TGA in a
    /// Workshop item's `override/` also loses to a TPC in the game's own
    /// `override/`. A long name is looked up as `find` looks it up.
    pub fn find_any(&self, resref: &str, restypes: &[ResType]) -> Option<(ResType, Resolved<'_>)> {
        resrefs(resref).find_map(|resref| {
            restypes
                .iter()
                .filter_map(|&restype| Some((restype, self.find_exact(&resref, restype)?)))
                .reduce(|best, next| {
                    let kind = |found: &(ResType, Resolved)| found.1.layer.rank.format_kind();
                    if kind(&next) > kind(&best) {
                        next
                    } else {
                        best
                    }
                })
        })
    }

    /// The file at `relative`, a path inside a mod such as
    /// `looks/301nar.toml` compared without case, from the profile's mods.
    /// The latest mod in the load order that has the file wins, whether it
    /// is a mod folder or a packed mod. Gives that mod's name and the
    /// file's bytes, or the reason the file does not read. The game's own
    /// folders and the override folder are never read.
    pub fn mod_file(&self, relative: &str) -> Option<(&str, Result<Vec<u8>, String>)> {
        self.mod_layers.iter().rev().find_map(|layer| {
            let (file, size) = layer.get(relative)?;
            let bytes = file
                .location(size)
                .read()
                .map_err(|error| error.to_string());
            Some((layer.name(), bytes))
        })
    }

    /// Whether a mod's override folder holds a texture named exactly `name`
    /// (`Resolved::is_mod`), and no source of the game's own holds one of
    /// that name. This is how a texture pack's companion maps, such as a
    /// height map `<texture>_h`, are found. The name is not cut to a
    /// resref's 16 characters, so `n_admrlsaulkar01_e` is never found as
    /// `n_admrlsaulkar01` itself. A texture the games ship is never a
    /// companion map, even when a mod replaces it: Darth Bandon's head
    /// texture `n_darthband01_h` is not a height map for his body texture
    /// `n_darthband01`.
    pub fn mod_only_texture(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        let mut found = false;
        for restype in [ResType::TPC, ResType::TGA] {
            let Some(resolved) = self.find_exact(&name, restype) else {
                continue;
            };
            let shipped = resolved
                .shadowed
                .iter()
                .any(|(layer, _)| layer.rank < Rank::Directory);
            if !resolved.is_mod() || shipped {
                return false;
            }
            found = true;
        }
        found
    }

    /// A companion map that `mod_only_texture` finds, parsed, with the TXI
    /// it is decoded by. Every file is looked up by the whole name `name`,
    /// never cut to 16 characters, and only in a mod's override folder. The
    /// TXI is a loose `<name>.txi` there, else a TPC's own. A TGA without a
    /// TXI of its own has none: it never takes the TXI of the texture it
    /// belongs to, such as `tel_force_wall_1`'s `proceduretype cycle` for
    /// `tel_force_wall_1_e`. `None` when `mod_only_texture` refuses the
    /// name, the reason when the file does not read.
    pub fn read_mod_only_texture(
        &self,
        name: &str,
    ) -> Option<Result<(Texture, Option<Txi>), String>> {
        if !self.mod_only_texture(name) {
            return None;
        }
        let name = name.to_ascii_lowercase();
        let (restype, found) = [ResType::TPC, ResType::TGA]
            .into_iter()
            .find_map(|restype| Some((restype, self.find_exact(&name, restype)?)))?;
        let loose = self
            .find_exact(&name, ResType::TXI)
            .filter(Resolved::is_mod)
            .and_then(|txi| txi.location.read().ok());
        let read = || -> Result<(Texture, Option<Txi>), String> {
            let bytes = found.location.read().map_err(|error| error.to_string())?;
            if restype == ResType::TPC {
                let texture = Texture::parse_tpc_with_txi(&bytes, loose.as_deref())
                    .map_err(|error| error.to_string())?;
                let txi = match &loose {
                    Some(loose) => Some(Txi::parse(loose)),
                    None => fmt_odyssey::texture::parse_tpc_txi(&bytes).ok(),
                };
                return Ok((texture, txi));
            }
            let txi = loose.as_deref().map(Txi::parse);
            let cube =
                (txi.as_ref()).is_some_and(|txi| txi.number("cube").is_some_and(|on| on != 0.0));
            let texture = match txi.as_ref().and_then(Txi::cycle_frames).filter(|_| !cube) {
                Some((columns, rows)) => {
                    Texture::parse_tga_frames(&bytes, columns as usize, rows as usize)
                        .or_else(|_| Texture::parse_tga(&bytes))
                }
                None => Texture::parse_tga_layers(&bytes, if cube { 6 } else { 1 }),
            };
            Ok((texture.map_err(|error| error.to_string())?, txi))
        };
        Some(read())
    }

    /// The texture the games would pick for a name, parsed: its TPC or its
    /// TGA, as `find_any` chooses between them. `None` when there is neither, the
    /// reason when the one there does not read. A TPC's frames are laid out
    /// by its own TXI, else by a loose TXI from its layer or above it
    /// (`txi_beside`). A TGA's TXI is its loose
    /// one, else the one in the TPC it replaces (`texture_txi`). A TGA whose
    /// TXI says `cube`
    /// holds a cube map's six faces, stacked. One whose TXI makes it a
    /// flip-book (`proceduretype cycle`) holds a sheet of its frames
    /// (`Texture::parse_tga_frames`); a sheet that does not divide into
    /// them is read as the one image it is.
    /// Cache key for a mod-only companion texture (`_n`, `_rm`, `_h`, `_g`)
    /// and its optional loose `.txi`, including loose-file mtime.
    pub fn mod_only_texture_cache_key(
        &self,
        name: &str,
    ) -> Option<(LocationCacheKey, Option<LocationCacheKey>)> {
        if !self.mod_only_texture(name) {
            return None;
        }
        let name = name.to_ascii_lowercase();
        let found = [ResType::TPC, ResType::TGA]
            .into_iter()
            .find_map(|restype| self.find_exact(&name, restype))?;
        let key = found.location.cache_key_with_mtime()?;
        let txi = match self
            .find_exact(&name, ResType::TXI)
            .filter(Resolved::is_mod)
        {
            Some(txi) => Some(txi.location.cache_key_with_mtime()?),
            None => None,
        };
        Some((key, txi))
    }

    /// Cache key for the winning image (`TPC`/`TGA`) and optional `TXI` file of
    /// `name`, or `None` when missing or backed by an in-memory buffer.
    pub fn texture_cache_key(
        &self,
        name: &str,
    ) -> Option<(LocationCacheKey, Option<LocationCacheKey>)> {
        let (_, found) = self.find_any(name, &[ResType::TPC, ResType::TGA])?;
        let key = found.location.cache_key_with_mtime()?;
        let txi = match self.find(name, ResType::TXI) {
            Some(txi) => Some(txi.location.cache_key_with_mtime()?),
            None => None,
        };
        Some((key, txi))
    }

    pub fn read_texture(&self, name: &str) -> Option<Result<Texture, String>> {
        let (restype, found) = self.find_any(name, &[ResType::TPC, ResType::TGA])?;
        let bytes = found.location.read().map_err(|error| error.to_string());
        let parsed = bytes.and_then(|bytes| {
            let parsed = if restype == ResType::TPC {
                let loose = self.txi_beside(name, found.layer);
                Texture::parse_tpc_with_txi(&bytes, loose.as_deref())
            } else {
                let txi = texture_txi(None, |restype| self.read(name, restype));
                let cube = (txi.as_ref())
                    .is_some_and(|txi| txi.number("cube").is_some_and(|on| on != 0.0));
                match txi.as_ref().and_then(Txi::cycle_frames).filter(|_| !cube) {
                    Some((columns, rows)) => {
                        Texture::parse_tga_frames(&bytes, columns as usize, rows as usize)
                            .or_else(|_| Texture::parse_tga(&bytes))
                    }
                    None => Texture::parse_tga_layers(&bytes, if cube { 6 } else { 1 }),
                }
            };
            parsed.map_err(|error| error.to_string())
        });
        Some(parsed)
    }

    /// The rank and stack order of `target`, including lazily mounted
    /// provider layers at `Rank::Erf2` after the archive layers of that rank.
    fn layer_order(&self, target: &Layer) -> Option<(Rank, usize)> {
        if let Some(index) = self
            .layers
            .iter()
            .position(|own| std::ptr::eq(&**own, target))
        {
            return Some((self.layers[index].rank, index));
        }
        let mut base = self.layers.len();
        for mounted in &self.mounted_providers {
            if let Some(slot) = mounted.layer_slot(target) {
                return Some((Rank::Erf2, base + slot));
            }
            base += mounted.slot_count();
        }
        None
    }

    /// The loose TXI of `name` that may lay out the frames of a TPC found in
    /// `layer`: one from that layer or from a layer above it. A TXI from a
    /// layer below the TPC was shipped for the texture the TPC replaces,
    /// such as a stock TGA of the same name, so its frames describe another
    /// image. `Texture::parse_tpc_with_txi` says what the TXI changes.
    fn txi_beside(&self, name: &str, layer: &Layer) -> Option<Vec<u8>> {
        let txi = self.find(name, ResType::TXI)?;
        self.layer_order(txi.layer)
            .zip(self.layer_order(layer))
            .is_some_and(|(txi_at, layer_at)| txi_at >= layer_at)
            .then(|| txi.location.read().ok())
            .flatten()
    }

    /// `read_texture`, `None` as well when it does not read.
    pub fn texture(&self, name: &str) -> Option<Texture> {
        self.read_texture(name)?.ok()
    }

    /// The resource's bytes, after precedence; `None` when it is missing or
    /// does not read.
    pub fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
        self.find(resref, restype)?.location.read().ok()
    }

    /// Whether any copy of `(resref, restype)` in the stack comes from a mod
    /// directory layer (`Resolved::is_mod`).
    pub fn has_mod_copy(&self, resref: &str, restype: ResType) -> bool {
        let Some(found) = self.find(resref, restype) else {
            return false;
        };
        found.is_mod()
            || found.shadowed.iter().any(|&(layer, location)| {
                Resolved {
                    layer,
                    location,
                    shadowed: Vec::new(),
                }
                .is_mod()
            })
    }

    /// The resource's bytes from the base game archives alone (skipping
    /// `override/`, Workshop, virtual mod folders, and synthetic layers built
    /// on top of them); `None` when missing or unreadable.
    pub fn read_base(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
        resrefs(resref).find_map(|resref| {
            let key = (resref, restype);
            for layer in self.layers.iter().rev() {
                if layer.rank >= Rank::Directory || layer.rank <= Rank::Erf2 {
                    continue;
                }
                if let Some(location) = layer.resources.get(&key) {
                    return location.read().ok();
                }
                if layer.hidden.contains(&key) {
                    return None;
                }
            }
            for mounted in self.mounted_providers.iter().rev() {
                if let Some((_, location)) = mounted.find(&key) {
                    return location.read().ok();
                }
            }
            for layer in self.layers.iter().rev() {
                if layer.rank > Rank::Erf2 {
                    continue;
                }
                if let Some(location) = layer.resources.get(&key) {
                    return location.read().ok();
                }
                if layer.hidden.contains(&key) {
                    return None;
                }
            }
            None
        })
    }

    /// The 2DA `name`, read and parsed; `None` when it is missing or does
    /// not parse.
    pub fn two_da(&self, name: &str) -> Option<TwoDa> {
        TwoDa::parse(&self.read(name, ResType::TWO_DA)?).ok()
    }

    /// Every resref of `restype` in any layer, lowercase, once each.
    pub fn names(&self, restype: ResType) -> Vec<String> {
        self.names_in(restype, true, |_| true)
    }

    /// Every resref of `restype` in a module's own archives (`with_module`'s
    /// layers), lowercase, once each.
    pub fn module_names(&self, restype: ResType) -> Vec<String> {
        self.names_in(restype, true, |layer| {
            let name = in_folder(&layer.name);
            name.starts_with("modules/") || name.starts_with("lips/")
        })
    }

    /// Every resref of `restype` in an `override/` folder, the game's own or
    /// a Workshop item's, lowercase, once each: the files mods add.
    pub fn override_names(&self, restype: ResType) -> Vec<String> {
        self.names_in(restype, false, |layer| in_folder(&layer.name) == "override")
    }

    fn names_in(
        &self,
        restype: ResType,
        include_providers: bool,
        keep: impl Fn(&Layer) -> bool,
    ) -> Vec<String> {
        let mut names: Vec<String> = self
            .layers
            .iter()
            .filter(|layer| keep(layer))
            .flat_map(|layer| layer.resources.keys())
            .filter(|(_, kind)| *kind == restype)
            .map(|(name, _)| name.to_ascii_lowercase())
            .collect();
        if include_providers {
            for mounted in &self.mounted_providers {
                names.extend(mounted.names(restype));
            }
        }
        names.sort();
        names.dedup();
        names
    }

    /// Every name in every layer, resolved. For mounted resource providers,
    /// module metadata (`module.ifo`, `<module>.lyt`, `<module>.vis`) is
    /// materialized so listing a recipe map's module always sees it; lazily
    /// built room parts appear once accessed.
    pub fn all(&self) -> BTreeMap<&ResKey, Resolved<'_>> {
        let mut all = BTreeMap::new();
        let mut hidden = BTreeSet::new();
        let ordered = self
            .layers
            .iter()
            .rev()
            .filter(|layer| layer.rank > Rank::Erf2)
            .map(|layer| &**layer)
            .chain(
                self.mounted_providers
                    .iter()
                    .rev()
                    .flat_map(|mounted| mounted.meta_and_built_layers().into_iter().rev()),
            )
            .chain(
                self.layers
                    .iter()
                    .rev()
                    .filter(|layer| layer.rank <= Rank::Erf2)
                    .map(|layer| &**layer),
            );
        for layer in ordered {
            for (key, location) in &layer.resources {
                if hidden.contains(key) {
                    continue;
                }
                all.entry(key)
                    .and_modify(|resolved: &mut Resolved| resolved.shadowed.push((layer, location)))
                    .or_insert(Resolved {
                        layer,
                        location,
                        shadowed: Vec::new(),
                    });
            }
            for key in &layer.hidden {
                if !layer.resources.contains_key(key) {
                    hidden.insert(key);
                }
            }
        }
        all
    }
}

/// `change` made in `table`: its row by its `label` cell (ignoring case),
/// else by number; its column by name.
pub fn change_cell(table: &mut TwoDa, change: &rules::TableChange) -> Result<(), String> {
    let row = table
        .find("label", change.row)
        .or_else(|| {
            change
                .row
                .parse::<usize>()
                .ok()
                .filter(|&row| row < table.cells.len())
        })
        .ok_or_else(|| format!("no row `{}`", change.row))?;
    let column = table
        .column(change.column)
        .ok_or_else(|| format!("no column `{}`", change.column))?;
    table.cells[row][column] = change.value.as_bytes().to_vec();
    Ok(())
}

/// Additive blending flags for one texture stem from the stock (non-override,
/// non-Workshop, non-mod) layers of an Odyssey install.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StockTextureTxi {
    /// Winning stock loose `.txi` additive flag, if a stock layer holds one.
    pub txi: Option<bool>,
    /// Winning stock `.tpc` embedded TXI additive flag, if a stock layer holds one.
    pub tpc: Option<bool>,
}

impl StockTextureTxi {
    /// Effective additive blending flag of the stock layers alone.
    pub fn effective_additive(self) -> bool {
        self.txi.or(self.tpc).unwrap_or(false)
    }

    /// Effective additive blending flag when override or mod layers supply
    /// `override_txi` and `override_tpc` on top of the stock layers.
    pub fn effective_with_override(
        self,
        override_txi: Option<bool>,
        override_tpc: Option<bool>,
    ) -> bool {
        override_txi
            .or(self.txi)
            .or(override_tpc)
            .or(self.tpc)
            .unwrap_or(false)
    }
}

/// Fast, seek-based lookup of stock `.txi` and `.tpc` additive blending flags
/// across an install's base layers (`chitin.key`, texture packs, global lips,
/// global RIMs, and `patch.erf`).
pub struct StockTxiLookup {
    layers: Vec<Arc<Layer>>,
    cache: Mutex<BTreeMap<String, StockTextureTxi>>,
    open_files: Mutex<BTreeMap<PathBuf, File>>,
}

impl StockTxiLookup {
    /// Builds a lookup reusing the stock layers of an already-opened [`Resolver`].
    pub fn from_resolver(resolver: &Resolver) -> Self {
        let layers = resolver
            .layers
            .iter()
            .filter(|layer| {
                layer.rank >= Rank::Key
                    && layer.rank < Rank::Directory
                    && !layer.name.starts_with("mod/")
                    && !layer.name.starts_with("workshop/")
            })
            .cloned()
            .collect();
        Self {
            layers,
            cache: Mutex::new(BTreeMap::new()),
            open_files: Mutex::new(BTreeMap::new()),
        }
    }

    /// Builds a lookup directly from an install's [`DirIndex`], indexing only
    /// `.txi` and `.tpc` entries from the stock archives. Missing or invalid
    /// archives are skipped so synthetic test installs without full stock data
    /// still work cleanly.
    pub fn from_index(game: Game, index: &DirIndex) -> Self {
        if game == Game::JediAcademy {
            return Self {
                layers: Vec::new(),
                cache: Mutex::new(BTreeMap::new()),
                open_files: Mutex::new(BTreeMap::new()),
            };
        }
        let mut layers: Vec<Arc<Layer>> = Vec::new();
        let push_layer = |layers: &mut Vec<Arc<Layer>>, layer: Layer| {
            let at = layers
                .iter()
                .position(|other| other.rank > layer.rank)
                .unwrap_or(layers.len());
            layers.insert(at, Arc::new(layer));
        };
        let push_archive = |layers: &mut Vec<Arc<Layer>>, relative: &str, rank: Rank| {
            let Some(path) = index.get(relative) else {
                return;
            };
            let Ok(archive) = Archive::open(path) else {
                return;
            };
            let mut resources = BTreeMap::new();
            for entry in archive.entries {
                if !matches!(entry.restype, ResType::TXI | ResType::TPC) {
                    continue;
                }
                resources
                    .entry((entry.resref, entry.restype))
                    .or_insert(Location::on_disk(
                        path.to_path_buf(),
                        u64::from(entry.offset),
                        u64::from(entry.size),
                    ));
            }
            if !resources.is_empty() {
                push_layer(
                    layers,
                    Layer {
                        name: relative.to_string(),
                        rank,
                        resources,
                        hidden: BTreeSet::new(),
                    },
                );
            }
        };

        if let Ok(chitin) = Chitin::load(index) {
            let mut resources = BTreeMap::new();
            for entry in &chitin.entries {
                if !matches!(entry.restype, ResType::TXI | ResType::TPC) {
                    continue;
                }
                if let Some(path) = chitin.bifs[entry.bif].path.as_ref() {
                    resources
                        .entry((entry.resref.clone(), entry.restype))
                        .or_insert(Location::on_disk(
                            path.clone(),
                            u64::from(entry.offset),
                            u64::from(entry.size),
                        ));
                }
            }
            if !resources.is_empty() {
                push_layer(
                    &mut layers,
                    Layer {
                        name: "chitin.key".into(),
                        rank: Rank::Key,
                        resources,
                        hidden: BTreeSet::new(),
                    },
                );
            }
        }
        for rim in GLOBAL_RIMS {
            push_archive(&mut layers, &format!("rims/{rim}"), Rank::Rim);
        }
        push_archive(&mut layers, "texturepacks/swpc_tex_gui.erf", Rank::Erf2);
        push_archive(
            &mut layers,
            &format!("texturepacks/{}", TextureQuality::High.pack()),
            Rank::Erf2,
        );
        for lips in GLOBAL_LIPS {
            push_archive(&mut layers, &format!("lips/{lips}"), Rank::Erf2);
        }
        push_archive(&mut layers, "patch.erf", Rank::Erf1);

        Self {
            layers,
            cache: Mutex::new(BTreeMap::new()),
            open_files: Mutex::new(BTreeMap::new()),
        }
    }

    /// Returns the stock `.txi` and `.tpc` additive flags for texture `stem`.
    pub fn lookup(&self, stem: &str) -> StockTextureTxi {
        let lower = stem.to_ascii_lowercase();
        if let Ok(guard) = self.cache.lock()
            && let Some(&cached) = guard.get(&lower)
        {
            return cached;
        }
        let result = StockTextureTxi {
            txi: self
                .find_location(&lower, ResType::TXI)
                .map(|loc| self.read_txi_additive(loc)),
            tpc: self
                .find_location(&lower, ResType::TPC)
                .map(|loc| self.read_tpc_additive(loc)),
        };
        if let Ok(mut guard) = self.cache.lock() {
            guard.insert(lower, result);
        }
        result
    }

    fn find_location(&self, stem_lower: &str, restype: ResType) -> Option<&Location> {
        for candidate in resrefs(stem_lower) {
            let key = (candidate, restype);
            for layer in self.layers.iter().rev() {
                if let Some(loc) = layer.resources.get(&key) {
                    return Some(loc);
                }
                if layer.hidden.contains(&key) {
                    break;
                }
            }
        }
        None
    }

    fn read_txi_additive(&self, loc: &Location) -> bool {
        if let Some(held) = loc.held.as_deref() {
            return Txi::parse(held).is_additive();
        }
        let Ok(mut files) = self.open_files.lock() else {
            return false;
        };
        let file = match files.entry(loc.path.clone()) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let Ok(opened) = File::open(&loc.path) else {
                    return false;
                };
                e.insert(opened)
            }
        };
        if file.seek(SeekFrom::Start(loc.offset)).is_err() {
            return false;
        }
        let mut buf = vec![0u8; loc.size as usize];
        if file.read_exact(&mut buf).is_err() {
            return false;
        }
        Txi::parse(&buf).is_additive()
    }

    fn read_tpc_additive(&self, loc: &Location) -> bool {
        if let Some(held) = loc.held.as_deref() {
            return fmt_odyssey::texture::parse_tpc_txi(held).is_ok_and(|txi| txi.is_additive());
        }
        let Ok(mut files) = self.open_files.lock() else {
            return false;
        };
        let file = match files.entry(loc.path.clone()) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let Ok(opened) = File::open(&loc.path) else {
                    return false;
                };
                e.insert(opened)
            }
        };
        fmt_odyssey::texture::read_tpc_txi_at(file, loc.offset, loc.size)
            .ok()
            .flatten()
            .is_some_and(|txi| txi.is_additive())
    }
}

/// Computes `(stem -> effective_additive)` entries for every texture stem in
/// `txi_flags` or `tpc_flags` whose effective additive blending flag differs
/// from `stock`. When `stock` is `None` (no install available), stays
/// conservative by recording every stem whose effective flag is `true`.
pub fn diff_additive_txi(
    txi_flags: &BTreeMap<String, bool>,
    tpc_flags: &BTreeMap<String, bool>,
    stock: Option<&StockTxiLookup>,
) -> BTreeMap<String, bool> {
    let mut diffs = BTreeMap::new();
    let stems: BTreeSet<&str> = txi_flags
        .keys()
        .chain(tpc_flags.keys())
        .map(String::as_str)
        .collect();
    for stem in stems {
        let ov_txi = txi_flags.get(stem).copied();
        let ov_tpc = tpc_flags.get(stem).copied();
        match stock {
            Some(stock) => {
                let base = stock.lookup(stem);
                let effective = base.effective_with_override(ov_txi, ov_tpc);
                if effective != base.effective_additive() {
                    diffs.insert(stem.to_string(), effective);
                }
            }
            None => {
                let effective = ov_txi.or(ov_tpc).unwrap_or(false);
                if effective {
                    diffs.insert(stem.to_string(), true);
                }
            }
        }
    }
    diffs
}

const MAX_ADDITIVE_CACHE_ENTRIES: usize = 65_536;

type AdditiveFileCache = BTreeMap<(PathBuf, u64, u128), bool>;

static ADDITIVE_FILE_CACHE: std::sync::LazyLock<Mutex<AdditiveFileCache>> =
    std::sync::LazyLock::new(|| Mutex::new(BTreeMap::new()));

/// Reads whether `path` sets `blending additive` (using seek-based TXI reads
/// for `.tpc` files) with a bounded process-wide cache keyed by `(path, size,
/// mtime)`.
pub fn cached_path_sets_additive_blending(
    restype: ResType,
    path: &Path,
    size: u64,
    modified: Option<u128>,
) -> io::Result<bool> {
    if !matches!(restype, ResType::TXI | ResType::TPC) {
        return Ok(false);
    }
    let (size, modified) = match modified {
        Some(m) => (size, m),
        None => {
            let meta = std::fs::metadata(path)?;
            let m = meta
                .modified()?
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos());
            (meta.len(), m)
        }
    };
    let key = (path.to_path_buf(), size, modified);
    if let Ok(cache) = ADDITIVE_FILE_CACHE.lock()
        && let Some(&flag) = cache.get(&key)
    {
        return Ok(flag);
    }
    let flag = fmt_odyssey::texture::path_sets_additive_blending(restype, path)?;
    if let Ok(mut cache) = ADDITIVE_FILE_CACHE.lock() {
        if cache.len() >= MAX_ADDITIVE_CACHE_ENTRIES {
            cache.clear();
        }
        cache.insert(key, flag);
    }
    Ok(flag)
}

/// Resource types a KOTOR 1 mod may contribute to KOTOR 2's skin resolver:
/// layouts, UI textures, and bitmap font sheets/metadata only.
fn is_ui_skin_restype(restype: ResType) -> bool {
    matches!(
        restype,
        ResType::GUI | ResType::TGA | ResType::TPC | ResType::TXI
    )
}

fn filter_ui_skin_layer(mut layer: Layer) -> Option<Layer> {
    layer
        .resources
        .retain(|(_, restype), _| is_ui_skin_restype(*restype));
    (!layer.resources.is_empty()).then_some(layer)
}
