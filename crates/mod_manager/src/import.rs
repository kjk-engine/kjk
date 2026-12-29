//! The importer (plan section 5.1, part 6). It inspects an archive or a
//! folder, works out what kind of mod it is and which game it is for, and
//! unpacks it into a staging folder. It never runs a program from a mod.
//!
//! It reads `.zip`, `.7z` and `.kjkmod` files and plain folders. It refuses
//! `.rar` files, because the only RAR reader for Rust bundles the UnRAR
//! library, whose licence is not open source.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use vfs::Game;

use crate::{Error, ErrorCode, Paths, Result, Words, fsio, own, text};

/// The size limits for unpacking an archive.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The most bytes all files together may unpack to.
    pub total_bytes: u64,
    /// The most bytes one file may unpack to.
    pub file_bytes: u64,
    /// The most files and folders that an archive or folder may have.
    pub files: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            total_bytes: 8 << 30,
            file_bytes: 4 << 30,
            files: 250_000,
        }
    }
}

/// What kind of mod is in an archive or folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModKind {
    /// A folder with a kjk `mod.toml`. It becomes a `mod_folder` layer.
    KjkMod,
    /// A packed `.kjkmod` archive. It becomes a `kjkmod` layer.
    Packed,
    /// A TSLPatcher or HoloPatcher folder (`tslpatchdata/`). It becomes a
    /// `tsl_patch` layer, which kjk applies virtually.
    TslPatch,
    /// Plain game files, usually in an `Override` folder. They become a
    /// `mod_folder` layer.
    PlainFiles,
}

impl ModKind {
    /// The profile layer kind for this kind of mod.
    pub fn layer_kind(self) -> vfs::profile::LayerKind {
        use vfs::profile::LayerKind;
        match self {
            ModKind::KjkMod | ModKind::PlainFiles => LayerKind::ModFolder,
            ModKind::Packed => LayerKind::KjkMod,
            ModKind::TslPatch => LayerKind::TslPatch,
        }
    }
}

/// One install option of a TSLPatcher mod (`namespaces.ini`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PatchOption {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// What [`inspect`] found. In JSON, the mod's name, its version, the name of
/// its archive and its install options go in `untrusted_metadata`, because
/// they come from the mod (plan section 9.5).
#[derive(Debug)]
pub struct Inspection {
    /// The archive or folder that was inspected.
    pub source: PathBuf,
    pub kind: ModKind,
    /// The mod's ID: its `mod.toml` ID, or a slug of its name.
    pub id: String,
    /// The mod's name, which is third-party text.
    pub name: String,
    pub version: Option<String>,
    /// The game the mod is for, when kjk can tell.
    pub game: Option<Game>,
    /// The install options of a TSLPatcher mod.
    pub options: Vec<PatchOption>,
    pub files: u64,
    pub bytes: u64,
    /// The folder or `.kjkmod` file that the library copies.
    pub root: PathBuf,
    /// Removes the staging folder when the inspection is dropped.
    _staging: Option<Staging>,
}

impl Serialize for Inspection {
    fn serialize<S: serde::Serializer>(&self, out: S) -> std::result::Result<S::Ok, S::Error> {
        serde_json::json!({
            "kind": self.kind,
            "id": self.id,
            "game": self.game.map(Game::key),
            "files": self.files,
            "bytes": self.bytes,
            "untrusted_metadata": crate::untrusted::metadata([
                ("name", self.name.clone().into()),
                ("version", self.version.clone().into()),
                ("source", self.source.display().to_string().into()),
                ("options", crate::untrusted::json(&self.options)),
            ]),
        })
        .serialize(out)
    }
}

/// A staging folder that is removed when it is dropped.
#[derive(Debug)]
struct Staging(PathBuf);

impl Inspection {
    /// Whether kjk unpacked the mod into a staging folder of its own, which
    /// the library may move instead of copying.
    pub(crate) fn is_staged(&self) -> bool {
        self._staging.is_some()
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A progress report of a long task: `done` of `total` steps of `stage`.
/// `total` is 0 when kjk does not know it, as for a 7z archive.
#[derive(Clone, Debug, Serialize)]
pub struct Progress {
    pub stage: &'static str,
    pub done: u64,
    pub total: u64,
}

/// Inspects the archive or folder `source`. An archive is unpacked into a
/// staging folder under `paths`, which is removed when the answer is
/// dropped. `game` is the game to assume when the files do not tell.
pub fn inspect(
    paths: &Paths,
    source: &Path,
    limits: Limits,
    progress: &mut dyn FnMut(Progress),
) -> Result<Inspection> {
    let meta = fs::symlink_metadata(source).map_err(|error| {
        Error::new(
            ErrorCode::ArchiveInvalid,
            own!("{}: {error}", source.display()),
        )
    })?;
    // The service resolves every link before it checks a path, so a link
    // here appeared after the check.
    if meta.file_type().is_symlink() {
        return Err(Error::new(
            ErrorCode::ArchiveInvalid,
            own!(
                "{} turned into a link after kjk checked it, so kjk does not read it.",
                source.display()
            ),
        ));
    }
    let extension = source
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase());
    let (root, staging) = if meta.is_dir() {
        (source.to_path_buf(), None)
    } else {
        match extension.as_deref() {
            Some("kjkmod") => return inspect_packed(source),
            Some("zip") | Some("7z") => {
                let staging = Staging(paths.staging().join(fsio::unique_name("unpack-")));
                fs::create_dir_all(&staging.0)
                    .map_err(|error| Error::io(staging.0.display(), error))?;
                if extension.as_deref() == Some("zip") {
                    unzip(source, &staging.0, limits, progress)?;
                } else {
                    un7z(source, &staging.0, limits, progress)?;
                }
                (staging.0.clone(), Some(staging))
            }
            Some("rar") => {
                return Err(Error::new(
                    ErrorCode::ArchiveInvalid,
                    "kjk cannot read RAR archives. Unpack the archive with another program, and then add the unpacked folder.",
                ));
            }
            _ => {
                return Err(Error::new(
                    ErrorCode::ArchiveInvalid,
                    own!(
                        "{} is not a .zip, .7z or .kjkmod file or a folder",
                        source.display()
                    ),
                ));
            }
        }
    };
    let root = content_root(&root).map_err(|error| Error::io(root.display(), error))?;
    if staging.is_none() {
        check_folder(&root, limits)?;
    }
    let stem = source.file_stem().map_or_else(
        || "mod".to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    let (files, bytes) = tree_size(&root).map_err(|error| Error::io(root.display(), error))?;
    let mut found = Inspection {
        source: source.to_path_buf(),
        kind: ModKind::PlainFiles,
        id: plain_id(&stem),
        name: stem,
        version: None,
        game: None,
        options: Vec::new(),
        files,
        bytes,
        root: root.clone(),
        _staging: staging,
    };
    let manifest = root.join("mod.toml");
    if manifest.is_file() {
        let manifest = record::ModManifest::from_file(&manifest)
            .map_err(|error| Error::new(ErrorCode::ArchiveInvalid, own!("mod.toml: {error}")))?;
        found.kind = ModKind::KjkMod;
        found.id = folder_id(&manifest.id)?;
        found.name = manifest.name.clone();
        found.version = Some(manifest.version.clone());
        found.game = (!manifest.any_game).then_some(manifest.game);
    } else if child_ci(&root, "tslpatchdata").is_some() {
        found.kind = ModKind::TslPatch;
        let namespaces = patcher::discover_namespaces(&root)
            .map_err(|error| Error::new(ErrorCode::ArchiveInvalid, error.to_string()))?;
        found.options = namespaces
            .iter()
            .map(|namespace| PatchOption {
                name: namespace.name.clone(),
                description: namespace.description.clone(),
            })
            .collect();
        found.game = namespaces
            .iter()
            .find_map(|namespace| patcher_game(&namespace.resolved_ini_path));
    }
    if found.game.is_none() {
        found.game = game_of_files(&root);
    }
    Ok(found)
}

/// The names of the game's own parts in a profile (`install`, `override`,
/// `workshop` and `movie_duels`). A mod never takes one of them as its ID,
/// because a profile layer with that name would stand for the part.
const FOUNDATION_NAMES: [&str; 4] = ["install", "override", "workshop", "movie_duels"];

/// The ID of a mod without a manifest, made from the name of its archive or
/// folder. A name that a part of the game has, such as `Override.zip`, gets
/// `-mod` after it.
fn plain_id(stem: &str) -> String {
    let id = crate::slug::slug(stem, "mod");
    if FOUNDATION_NAMES.contains(&id.as_str()) {
        crate::slug::with_suffix(&id, "mod")
    } else {
        id
    }
}

/// The ID of a mod with a manifest, which also names its folder in the
/// library. kjk refuses an ID that cannot name a folder on every system,
/// such as `con`, and the names of the game's own parts.
fn folder_id(id: &str) -> Result<String> {
    if !crate::slug::is_slug(id) || FOUNDATION_NAMES.contains(&id) {
        return Err(Error::new(
            ErrorCode::ArchiveInvalid,
            own!(
                "The mod's ID \"{id}\" cannot name a folder on every system, or kjk uses it as the name of a part of the game."
            ),
        ));
    }
    Ok(id.to_string())
}

fn inspect_packed(source: &Path) -> Result<Inspection> {
    let invalid = |error: String| {
        Error::new(
            ErrorCode::ArchiveInvalid,
            own!("{}: {error}", source.display()),
        )
    };
    let opened = record::ModSource::open(source).map_err(|error| invalid(error.to_string()))?;
    let manifest = opened.manifest().map_err(invalid)?;
    let bytes = fs::metadata(source).map_or(0, |meta| meta.len());
    Ok(Inspection {
        source: source.to_path_buf(),
        kind: ModKind::Packed,
        id: folder_id(&manifest.id)?,
        name: manifest.name.clone(),
        version: Some(manifest.version.clone()),
        game: (!manifest.any_game).then_some(manifest.game),
        options: Vec::new(),
        files: 1,
        bytes,
        root: source.to_path_buf(),
        _staging: None,
    })
}

/// Whether Windows can keep `part` as a file or folder name. It refuses a
/// device name such as `con`, a name that ends with a dot or a space, and
/// the characters `< > : " | ? *` and control characters.
fn portable(part: &str) -> bool {
    !crate::slug::reserved(part)
        && !part.ends_with(['.', ' '])
        && !part
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
}

/// Checks the entries of an archive or a folder and counts them and their bytes.
/// It refuses the whole archive or folder when it passes `limits`, or when
/// an entry would unpack differently on another system.
pub(crate) struct Budget {
    limits: Limits,
    /// The files and folders so far.
    entries: u64,
    bytes: u64,
    /// Each path so far in lower case, and whether it is a folder.
    seen: BTreeMap<String, bool>,
}

fn denied(name: &str, why: &'static str) -> Error {
    Error::new(
        ErrorCode::PathDenied,
        own!("the entry {} {why}", crate::text::quote(name); why),
    )
}

impl Budget {
    pub(crate) fn new(limits: Limits) -> Budget {
        Budget {
            limits,
            entries: 0,
            bytes: 0,
            seen: BTreeMap::new(),
        }
    }

    /// The path of the entry `name` inside `dest`, after it is counted. kjk
    /// refuses a name that is absolute, has a drive or climbs out with `..`,
    /// a name with no part left, and, when `strict`, a part that Windows
    /// cannot keep ([`portable`]). It also refuses a second entry with the
    /// same path in any case, because a system that ignores case would
    /// unpack only one of them.
    pub(crate) fn place(
        &mut self,
        dest: &Path,
        name: &str,
        folder: bool,
        strict: bool,
    ) -> Result<PathBuf> {
        let name = name.replace('\\', "/");
        let mut out = dest.to_path_buf();
        let mut parts = Vec::new();
        for component in Path::new(&name).components() {
            match component {
                Component::Normal(part) => {
                    let part = part.to_string_lossy();
                    if strict && !portable(&part) {
                        return Err(denied(&name, "has a name that Windows cannot keep"));
                    }
                    parts.push(part.to_lowercase());
                    out.push(&*part);
                }
                Component::CurDir => {}
                _ => return Err(denied(&name, "leaves the mod's folder")),
            }
        }
        if parts.is_empty() {
            return Err(denied(&name, "has no name"));
        }
        let collision = || denied(&name, "has the same path as another entry in another case");
        for end in 1..parts.len() {
            if !*self.seen.entry(parts[..end].join("/")).or_insert(true) {
                return Err(collision());
            }
        }
        match self.seen.insert(parts.join("/"), folder) {
            Some(true) if folder => {}
            Some(_) => return Err(collision()),
            None => {}
        }
        self.entries += 1;
        if self.entries > self.limits.files {
            return Err(too_big(own!(
                "The archive or folder has more than {} files and folders.",
                self.limits.files
            )));
        }
        Ok(out)
    }

    /// Counts a file of `size` bytes against the limits.
    fn take(&mut self, size: u64) -> Result<()> {
        if size > self.limits.file_bytes || size > self.limits.total_bytes - self.bytes {
            return Err(self.past_bytes());
        }
        self.bytes += size;
        Ok(())
    }

    fn past_bytes(&self) -> Error {
        let (one, all) = (
            text::size(self.limits.file_bytes),
            text::size(self.limits.total_bytes),
        );
        too_big(own!(
            "The archive or folder is too large. One file can have at most {one}, and all files together can have at most {all}.";
            &one,
            &all
        ))
    }

    /// Copies one file from `reader` to `path`, counting its bytes. It stops
    /// as soon as the file passes a limit.
    pub(crate) fn write(&mut self, path: &Path, reader: &mut dyn Read) -> Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|error| Error::io(dir.display(), error))?;
        }
        let mut file = File::create(path).map_err(|error| Error::io(path.display(), error))?;
        let room = self
            .limits
            .file_bytes
            .min(self.limits.total_bytes - self.bytes);
        let copied = io::copy(&mut reader.take(room + 1), &mut file).map_err(|error| {
            Error::new(
                ErrorCode::ArchiveInvalid,
                own!("{}: {error}", path.display()),
            )
        })?;
        if copied > room {
            return Err(self.past_bytes());
        }
        self.bytes += copied;
        Ok(())
    }
}

fn too_big(what: Words) -> Error {
    Error::new(ErrorCode::ArchiveInvalid, what)
}

/// How often a long unpack reports its progress, at most.
const PROGRESS_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

/// Reports `done` of `total` entries unpacked, at most every
/// [`PROGRESS_EVERY`], and always for the last entry.
struct Reporter<'a> {
    progress: &'a mut dyn FnMut(Progress),
    last: Option<std::time::Instant>,
}

impl Reporter<'_> {
    fn report(&mut self, done: u64, total: u64) {
        let due = self
            .last
            .is_none_or(|last| last.elapsed() >= PROGRESS_EVERY);
        if due || done == total {
            self.last = Some(std::time::Instant::now());
            (self.progress)(Progress {
                stage: "unpack",
                done,
                total,
            });
        }
    }
}

fn unzip(
    source: &Path,
    dest: &Path,
    limits: Limits,
    progress: &mut dyn FnMut(Progress),
) -> Result<()> {
    let invalid = |error: &dyn std::fmt::Display| {
        Error::new(
            ErrorCode::ArchiveInvalid,
            own!("{}: {error}", source.display()),
        )
    };
    let file = File::open(source).map_err(|error| invalid(&error))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| invalid(&error))?;
    let total = archive.len() as u64;
    let mut budget = Budget::new(limits);
    let mut reporter = Reporter {
        progress,
        last: None,
    };
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| invalid(&error))?;
        let name = entry.name().map_err(|error| invalid(&error))?.into_owned();
        if entry.is_symlink() {
            return Err(denied(&name, "is a link, which kjk does not unpack"));
        }
        let folder = entry.is_dir();
        let path = budget.place(dest, &name, folder, true)?;
        if folder {
            fs::create_dir_all(&path).map_err(|error| Error::io(path.display(), error))?;
        } else {
            budget.write(&path, &mut entry)?;
        }
        reporter.report(index as u64 + 1, total);
    }
    Ok(())
}

/// Whether a 7z entry's attributes mark a link: a Unix symbolic link in the
/// high 16 bits, or a Windows reparse point.
fn sevenz_link(entry: &sevenz_rust2::ArchiveEntry) -> bool {
    const UNIX_EXTENSION: u32 = 0x8000;
    const REPARSE_POINT: u32 = 0x400;
    const UNIX_TYPE: u32 = 0o170_000;
    const UNIX_LINK: u32 = 0o120_000;
    let attributes = entry.windows_attributes;
    entry.has_windows_attributes
        && (attributes & REPARSE_POINT != 0
            || (attributes & UNIX_EXTENSION != 0 && (attributes >> 16) & UNIX_TYPE == UNIX_LINK))
}

fn un7z(
    source: &Path,
    dest: &Path,
    limits: Limits,
    progress: &mut dyn FnMut(Progress),
) -> Result<()> {
    let file = File::open(source).map_err(|error| Error::io(source.display(), error))?;
    let mut budget = Budget::new(limits);
    let mut refused: Option<Error> = None;
    let mut done = 0;
    let mut reporter = Reporter {
        progress,
        last: None,
    };
    let unpacked = sevenz_rust2::decompress_with_extract_fn(file, dest, |entry, reader, _| {
        let written = if sevenz_link(entry) {
            Err(denied(entry.name(), "is a link, which kjk does not unpack"))
        } else {
            budget
                .place(dest, entry.name(), entry.is_directory(), true)
                .and_then(|path| {
                    if entry.is_directory() {
                        fs::create_dir_all(&path).map_err(|error| Error::io(path.display(), error))
                    } else {
                        budget.write(&path, reader)
                    }
                })
        };
        done += 1;
        // The number of entries is not known before the end.
        reporter.report(done, 0);
        match written {
            Ok(()) => Ok(true),
            // A refusal stops the unpack at once, so an archive that
            // unpacks to far more than the limit is never read to its end.
            Err(error) => {
                refused = Some(error);
                Err(io::Error::other("kjk refused the archive").into())
            }
        }
    });
    match (refused, unpacked) {
        (Some(error), _) => Err(error),
        (None, Err(error)) => Err(Error::new(
            ErrorCode::ArchiveInvalid,
            own!("{}: {error}", source.display()),
        )),
        (None, Ok(())) => Ok(()),
    }
}

/// Checks a folder before kjk reads it. It refuses a folder with a link that
/// leaves it, and one that passes `limits` or has two paths that differ
/// only in case. A link to a folder inside it is allowed, but kjk does not
/// follow it ([`walk`]). What is not part of a kjk mod does not count.
fn check_folder(root: &Path, limits: Limits) -> Result<()> {
    let left_out = left_out_of(root);
    let canonical = root
        .canonicalize()
        .map_err(|error| Error::io(root.display(), error))?;
    let mut budget = Budget::new(limits);
    let mut stack = vec![(String::new(), root.to_path_buf())];
    while let Some((prefix, dir)) = stack.pop() {
        for entry in fs::read_dir(&dir).map_err(|error| Error::io(dir.display(), error))? {
            let entry = entry.map_err(|error| Error::io(dir.display(), error))?;
            let path = entry.path();
            let rel = format!("{prefix}{}", entry.file_name().to_string_lossy());
            let kind = entry
                .file_type()
                .map_err(|error| Error::io(path.display(), error))?;
            if left_out(&path, &with_slash(&rel, path.is_dir())) {
                continue;
            }
            if kind.is_symlink() {
                let target = path
                    .canonicalize()
                    .map_err(|error| Error::io(path.display(), error))?;
                if !target.starts_with(&canonical) {
                    return Err(Error::new(
                        ErrorCode::PathDenied,
                        own!("{} links outside the mod's folder", path.display()),
                    ));
                }
                if target.is_dir() {
                    continue;
                }
            }
            budget.place(root, &rel, kind.is_dir(), false)?;
            if kind.is_dir() {
                stack.push((format!("{rel}/"), path));
            } else {
                let size = fs::metadata(&path)
                    .map_err(|error| Error::io(path.display(), error))?
                    .len();
                budget.take(size)?;
            }
        }
    }
    Ok(())
}

/// The folder with the mod's files: `root`, or the one folder inside it when
/// it has only that folder and system files. kjk never descends into a
/// folder whose name means something to the game or to a kjk mod, such as
/// `Override` or `rules`.
fn content_root(root: &Path) -> io::Result<PathBuf> {
    let mut root = root.to_path_buf();
    loop {
        let mut dirs = Vec::new();
        let mut files = 0;
        for entry in fs::read_dir(&root)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if vfs::system_file(&name) || name == "__macosx" {
                continue;
            }
            if entry.file_type()?.is_dir() {
                dirs.push(entry.path());
            } else {
                files += 1;
            }
        }
        let only_dir = dirs.len() == 1 && files == 0;
        let named_for_game = dirs.first().is_some_and(|dir| {
            dir.file_name()
                .map(|name| name.to_string_lossy().to_ascii_lowercase())
                .is_some_and(|name| {
                    matches!(
                        name.as_str(),
                        "override"
                            | "tslpatchdata"
                            | "modules"
                            | "lips"
                            | "streamwaves"
                            | "streamvoice"
                            | "streammusic"
                            | "movies"
                            | "rules"
                            | "records"
                            | "scripts"
                    )
                })
        });
        if !only_dir || named_for_game {
            return Ok(root);
        }
        root = dirs.remove(0);
    }
}

/// The child of `dir` named `name` in any case.
pub(crate) fn child_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(name)
            .then(|| entry.path())
    })
}

/// Whether kjk leaves a file or a folder of a mod out: its path on the disk,
/// and its path in the mod, which ends with `/` for a folder.
type LeftOut = fn(&Path, &str) -> bool;

/// What kjk leaves out of the mod in `root`. A folder with a `mod.toml` is a kjk
/// mod, and its git repository, its packages and the other files that
/// [`vfs::left_out_of_mod`] names are not part of it. So a clone, a folder, and
/// a `.zip` file of either one have the same files. kjk keeps every file of
/// any other mod.
fn left_out_of(root: &Path) -> LeftOut {
    match root.join("mod.toml").is_file() {
        true => vfs::left_out_of_mod,
        false => |_, _| false,
    }
}

/// `rel` with a `/` at its end when it is the path of a folder.
fn with_slash(rel: &str, folder: bool) -> String {
    format!("{rel}{}", if folder { "/" } else { "" })
}

/// Every file of the mod in `root` as its relative path with `/` and its path
/// on disk, sorted by the relative path. A link to a file counts as that file.
/// A link to a folder is never followed, so a link that points at a folder
/// above it cannot make the walk go round forever.
pub fn walk(root: &Path) -> io::Result<Vec<(String, PathBuf)>> {
    let left_out = left_out_of(root);
    let mut out = Vec::new();
    let mut stack = vec![(String::new(), root.to_path_buf())];
    while let Some((prefix, dir)) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let rel = format!("{prefix}{}", entry.file_name().to_string_lossy());
            let path = entry.path();
            if left_out(&path, &with_slash(&rel, kind.is_dir())) {
                continue;
            }
            if kind.is_dir() {
                stack.push((format!("{rel}/"), path));
            } else if kind.is_file() || (kind.is_symlink() && path.is_file()) {
                out.push((rel, path));
            }
        }
    }
    out.sort();
    Ok(out)
}

fn tree_size(root: &Path) -> io::Result<(u64, u64)> {
    let files = walk(root)?;
    let bytes = files
        .iter()
        .map(|(_, path)| fs::metadata(path).map_or(0, |meta| meta.len()))
        .sum();
    Ok((files.len() as u64, bytes))
}

/// The game that a TSLPatcher `changes.ini` names with `LookupGameNumber`
/// (`1` for KOTOR, `2` for KOTOR II).
fn patcher_game(ini: &Path) -> Option<Game> {
    let text = fs::read(ini).ok()?;
    let text = String::from_utf8_lossy(&text);
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        if !key.trim().eq_ignore_ascii_case("LookupGameNumber") {
            return None;
        }
        match value.trim() {
            "1" => Some(Game::Kotor1),
            "2" => Some(Game::Kotor2),
            _ => None,
        }
    })
}

/// The game whose module names the mod's files use, when they use only one
/// game's. KOTOR II's modules are named like `101per`, and KOTOR's like
/// `tar_m02aa` or `danm13`.
fn game_of_files(root: &Path) -> Option<Game> {
    let files = walk(root).ok()?;
    let (mut k1, mut tsl) = (0, 0);
    for (rel, _) in &files {
        let stem = rel
            .rsplit('/')
            .next()?
            .split('.')
            .next()?
            .to_ascii_lowercase();
        let bytes = stem.as_bytes();
        let tsl_name = bytes.len() >= 6
            && bytes[..3].iter().all(u8::is_ascii_digit)
            && bytes[3..6].iter().all(u8::is_ascii_alphabetic);
        let k1_name = [
            "end_", "tar_", "kas_", "manm", "tat_", "lev_", "ebo_", "liv_", "unk_", "sta_",
            "korr_", "danm",
        ]
        .iter()
        .any(|prefix| stem.starts_with(prefix));
        tsl += usize::from(tsl_name);
        k1 += usize::from(k1_name);
    }
    match (k1, tsl) {
        (0, 0) => None,
        (k1, 0) if k1 > 0 => Some(Game::Kotor1),
        (0, _) => Some(Game::Kotor2),
        _ => None,
    }
}
