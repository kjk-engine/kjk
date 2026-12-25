//! A mod's own models and pictures.
//!
//! A mod folder can have `models/<name>.glb`, with `models/<name>.kjkmdl.toml`
//! beside it, and `textures/<name>.png`, with `textures/<name>.txi` beside it.
//! A `.kjkmdl.toml` without a `.glb` can describe a whole model with
//! `[[shapes]]`.
//! The game uses them as `override/<name>.mdl`, `.mdx` and `.tpc`. This crate
//! converts them ([`convert_folder`]). It writes nothing into the mod's folder.
//! The converted files are kept in the store under the hash of what they were
//! made from, so each source is converted once.
//!
//! A `.glb` without a sidecar that names meshes of one of the game's models
//! (`kjk export-model`) is not a model of its own. The game draws it in place
//! of those meshes, and this crate leaves it alone.

use std::any::Any;
use std::collections::BTreeMap;
use std::io;
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use fmt_odyssey::ResType;
use fmt_odyssey::mdl_write::GameTarget;
use fmt_odyssey::texture::file_sets_additive_blending;
pub use odyssey_mdl::mod_source::is_whole_model;
use odyssey_mdl::mod_source::{self, Made, ModelFiles, Refusal};
use store::{Key, Store};
use vfs::check_time::CheckTime;
use vfs::{DirIndex, Game};

pub mod memory;

/// The store's folder of converted models and pictures. Its number is
/// [`mod_source::VERSION`], so `Store::gc` removes the files of older
/// versions.
pub const STORE_KIND: &str = "mod-assets-v3";
const _: () = assert!(mod_source::VERSION == 3, "STORE_KIND names the version");
/// How much disk space the converted files take, in bytes. When a new file
/// goes over it, kjk removes the files that were not used for the longest
/// time.
const STORE_BYTES: u64 = 4 << 30;
/// A file that was used within this time stays, because a game that still runs
/// can have it open.
const STORE_IN_USE: Duration = Duration::from_secs(24 * 60 * 60);

/// The most models and pictures that one mod may have.
pub const MAX_SOURCES: usize = 4_096;
/// The most files that are converted at the same time.
const MAX_WORKERS: usize = 4;

/// What a source file is converted to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Model,
    Picture,
}

/// The names of one kind of source file, and of the files made from it.
struct Names {
    kind: Kind,
    folder: &'static str,
    /// The ending of the source file.
    main: &'static str,
    /// The ending of the text file that can lie beside it.
    side: &'static str,
    /// Endings that players also try, which kjk does not convert.
    others: &'static [&'static str],
    /// What to do with a file with one of those endings.
    advice: &'static str,
    /// The endings of a ready-made file that takes the place of the source.
    ready: &'static [&'static str],
}

/// The ending of the text file that says what a `.glb` does not.
pub const SIDECAR: &str = ".kjkmdl.toml";

const NAMES: [Names; 2] = [
    Names {
        kind: Kind::Model,
        folder: "models/",
        main: ".glb",
        side: SIDECAR,
        others: &[".gltf", ".fbx", ".obj"],
        advice: "kjk reads only .glb files here. Export the model as glTF Binary (.glb)",
        ready: &[".mdl", ".mdx"],
    },
    Names {
        kind: Kind::Picture,
        folder: "textures/",
        main: ".png",
        side: ".txi",
        others: &[".jpg", ".jpeg", ".tga", ".bmp", ".webp", ".dds"],
        advice: "kjk reads only .png files here. Save the picture as .png",
        ready: &[".tpc", ".tga"],
    },
];

/// One model or picture of a mod.
#[derive(Clone, Debug)]
pub struct Source {
    pub kind: Kind,
    /// The name of the model or the texture in the game.
    pub name: String,
    /// The source file's path in the mod, in lower case. A model without a
    /// `.glb` has its sidecar here.
    pub file: String,
    /// Where the `.glb` or the `.png` is.
    main: Option<PathBuf>,
    /// The path in the mod of the text file beside it, and where it is.
    side: Option<(String, PathBuf)>,
}

impl Source {
    /// The paths in the mod of the files that kjk makes from this one.
    pub fn outputs(&self) -> Vec<String> {
        let endings: &[&str] = match self.kind {
            Kind::Model => &["mdl", "mdx"],
            Kind::Picture => &["tpc"],
        };
        let named = |ending| format!("override/{}.{ending}", self.name);
        endings.iter().map(named).collect()
    }

    /// The size of the source file and the text file beside it.
    fn bytes(&self) -> Result<u64, Failure> {
        let limit = |path| Some((path, mod_source::MAX_SOURCE_BYTES));
        let main = self.main.as_ref().and_then(limit);
        let side = self.side.as_ref().and_then(|(_, path)| limit(path));
        (main.into_iter().chain(side))
            .map(|(path, most)| match std::fs::metadata(path) {
                // `read` refuses a file that is larger than its limit.
                Ok(meta) => Ok(meta.len().min(most + 1)),
                Err(why) => Err(self.failure(format!("kjk cannot read the file: {why}").into())),
            })
            .sum()
    }

    /// What `refusal` says about this source, with the file that has the
    /// mistake.
    fn failure(&self, refusal: Refusal) -> Failure {
        Failure {
            file: match &self.side {
                Some((side, _)) if refusal.in_side_file => side.clone(),
                _ => self.file.clone(),
            },
            line: refusal.line,
            why: refusal.why,
        }
    }

    /// The paths in the mod of the source file and the text file beside it.
    pub fn files(&self) -> Vec<String> {
        let side = self.side.iter().map(|(rel, _)| rel.clone());
        let main = self.main.is_some().then(|| self.file.clone());
        main.into_iter().chain(side).collect()
    }
}

/// A file that kjk cannot use, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// The file's path in the mod.
    pub file: String,
    /// The line of a text file with the mistake.
    pub line: Option<usize>,
    pub why: String,
}

impl Failure {
    fn new(file: &str, why: impl Into<String>) -> Failure {
        Failure {
            file: file.to_string(),
            line: None,
            why: why.into(),
        }
    }

    /// What is wrong, with the line.
    pub fn reason(&self) -> String {
        match self.line {
            Some(line) => format!("line {line}: {}", self.why),
            None => self.why.clone(),
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.file, self.reason())
    }
}

/// The models and pictures that a mod folder has.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    /// The files to convert, sorted by their path.
    pub convert: Vec<Source>,
    /// Each source that a ready-made file of the mod takes the place of, with
    /// that file.
    pub replaced: Vec<(Source, String)>,
    /// Files in the two folders that kjk does not use, such as a `.txi`
    /// without a picture.
    pub unused: Vec<Failure>,
}

impl Sources {
    /// Finds the models and pictures among the files of a mod.
    pub fn of(index: &DirIndex) -> Sources {
        let mut found = Sources::default();
        for names in &NAMES {
            let inside = |stem: &str, ending: &str| format!("{}{stem}{ending}", names.folder);
            for (rel, path) in index.iter() {
                let Some(file) = rel.strip_prefix(names.folder) else {
                    continue;
                };
                if file.contains('/') {
                    continue;
                }
                let mut source = |name: &str, main, side| {
                    let source = Source {
                        kind: names.kind,
                        name: name.to_string(),
                        file: rel.to_string(),
                        main,
                        side,
                    };
                    match ready_made(index, name, names.ready) {
                        Some(ready) => found.replaced.push((source, ready)),
                        None => found.convert.push(source),
                    }
                };
                if let Some(name) = file.strip_suffix(names.main) {
                    let side = inside(name, names.side);
                    let side = index.get(&side).map(|path| (side.clone(), path.into()));
                    source(name, Some(path.to_path_buf()), side);
                } else if let Some(name) = file.strip_suffix(names.side) {
                    let main = inside(name, names.main);
                    if index.get(&main).is_some() {
                        continue;
                    }
                    if names.kind == Kind::Model {
                        source(name, None, Some((rel.to_string(), path.to_path_buf())));
                    } else {
                        let why =
                            format!("the file {main} is missing, so kjk does not use this one");
                        found.unused.push(Failure::new(rel, why));
                    }
                } else if names.others.iter().any(|ending| file.ends_with(ending)) {
                    found.unused.push(Failure::new(rel, names.advice));
                }
            }
        }
        found
    }

    /// The name of each texture that kjk makes from the mod's pictures, and
    /// whether its `.txi` sets `blending additive`. The simulation depends on
    /// that setting. The pictures themselves are not read.
    pub fn textures(&self) -> BTreeMap<String, bool> {
        let additive = |side: &Option<(String, PathBuf)>| match side {
            None => Some(false),
            // kjk makes no texture when it cannot read the settings.
            Some((_, path)) => side_text(path, mod_source::MAX_TXI_BYTES)
                .ok()
                .map(|text| file_sets_additive_blending(ResType::TXI, text.as_bytes())),
        };
        (self.convert.iter())
            .filter(|source| source.kind == Kind::Picture)
            .filter_map(|source| Some((source.name.clone(), additive(&source.side)?)))
            .collect()
    }

    /// Whether one of the mod's pictures has a `.txi`.
    pub fn has_texture_settings(&self) -> bool {
        (self.convert.iter()).any(|source| source.kind == Kind::Picture && source.side.is_some())
    }

    /// Whether the mod has a model of its own that kjk converts. A `.glb`
    /// that replaces meshes of one of the game's models does not count.
    pub fn has_models(&self) -> bool {
        let whole = |source: &Source, main: &Path| {
            let found = with_memory(source, |memory| {
                let bytes = read(main, mod_source::MAX_SOURCE_BYTES)
                    .map_err(|why| source.failure(why.into()))?;
                let needed = mod_source::reading_memory(&ModelFiles::Glb(&bytes, None));
                if needed > memory {
                    return Ok(Made::Needs(needed));
                }
                Ok(Made::Done(mod_source::is_whole_model(&bytes)))
            });
            found.unwrap_or(false)
        };
        self.convert.iter().any(|source| {
            source.kind == Kind::Model
                && (source.side.is_some()
                    || source.main.as_ref().is_some_and(|main| whole(source, main)))
        })
    }
}

/// The ready-made game file of the mod with the name `name` and one of
/// `endings`, in `override/` or in the mod's top folder.
fn ready_made(index: &DirIndex, name: &str, endings: &[&str]) -> Option<String> {
    let found = index.iter().map(|(rel, _)| rel).find(|rel| {
        let file = match rel.strip_prefix("override/") {
            Some(inside) => inside.rsplit('/').next().unwrap_or(inside),
            None if rel.contains('/') => return false,
            None => rel,
        };
        let ending = file.strip_prefix(name);
        ending.is_some_and(|ending| endings.contains(&ending))
    });
    found.map(str::to_string)
}

/// The game files that kjk made from the models and pictures of a mod.
#[derive(Clone, Debug, Default)]
pub struct Converted {
    /// Each file's path in the mod, such as `override/bench.mdl`, and where
    /// its bytes are.
    pub files: Vec<(String, PathBuf)>,
    /// The files of the mod that `files` was made from. They include the
    /// sidecars and the `.txi` files.
    pub sources: Vec<String>,
    /// The files that kjk could not convert. The game goes on without them.
    pub failures: Vec<Failure>,
    /// How many models and pictures were converted now. The others were in
    /// the store.
    pub made: usize,
}

/// Whether the mod folder `root` has a `mod.toml` and one of the two folders
/// that can hold sources. It reads only the names in that one folder, so that
/// a mod without models and pictures loads as fast as before.
pub fn may_have_sources(root: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(root) else {
        return false;
    };
    let (mut manifest, mut folder) = (false, false);
    for entry in entries.flatten() {
        let name = entry.file_name();
        let named = |wanted: &str| name.eq_ignore_ascii_case(wanted);
        manifest |= named("mod.toml");
        folder |= NAMES
            .iter()
            .any(|names| named(names.folder.trim_end_matches('/')));
    }
    manifest && folder
}

/// Converts the models and pictures of the mod folder `root`, which is a mod
/// for `game`. A folder without a `mod.toml` is not converted.
pub fn convert_folder(root: &Path, game: Game, store: &Store) -> io::Result<Converted> {
    if !may_have_sources(root) {
        return Ok(Converted::default());
    }
    let sources = Sources::of(&DirIndex::of_mod_folder(root)?);
    Ok(convert(&sources, game, store))
}

/// The files of the mod folder `root` with the files made from its models
/// and pictures.
pub fn index_folder(root: &Path, game: Game, store: &Store) -> io::Result<DirIndex> {
    let converted = convert_folder(root, game, store)?;
    let files = converted.files.iter();
    DirIndex::of_mod_folder(root)?
        .with_files(files.map(|(rel, path)| (rel.as_str(), path.as_path())))
}

/// Converts `sources`, the models and pictures of a mod for `game`.
pub fn convert(sources: &Sources, game: Game, store: &Store) -> Converted {
    let target = match game {
        Game::Kotor1 => GameTarget::Kotor1,
        Game::Kotor2 => GameTarget::Kotor2,
        Game::JediAcademy => return Converted::default(),
    };
    let (sources, rest) = sources
        .convert
        .split_at(sources.convert.len().min(MAX_SOURCES));
    let mut out = Converted::default();
    // A source without a result is one that the check has no time for.
    let results = convert_all(sources, target, store);
    for (source, result) in
        (sources.iter().zip(results)).filter_map(|(source, result)| Some((source, result?)))
    {
        match result {
            Ok(None) => {}
            Ok(Some(done)) => {
                out.made += usize::from(done.made);
                out.files.extend(done.files);
                out.sources.extend(source.files());
            }
            Err(failure) => out.failures.push(failure),
        }
    }
    if let Some(first) = rest.first() {
        let why = format!("the mod has more than {MAX_SOURCES} models and pictures");
        out.failures.push(Failure::new(&first.file, why));
    }
    if out.made > 0 {
        let _ = store.cap_unused(STORE_KIND, STORE_BYTES, STORE_IN_USE);
    }
    out
}

/// The files made from one source.
struct Done {
    files: Vec<(String, PathBuf)>,
    /// Whether they were made now.
    made: bool,
}

type Outcome = Result<Option<Done>, Failure>;

/// Converts each of `sources`, several at the same time. The results are in
/// the order of the sources. A check whose time is over ([`CheckTime`]) leaves
/// the other sources out, and they have no result.
fn convert_all(sources: &[Source], game: GameTarget, store: &Store) -> Vec<Option<Outcome>> {
    let time = CheckTime::now();
    let done = AtomicUsize::new(0);
    let guarded = |source: &Source| {
        if time.leaves_out(&source.file) {
            return None;
        }
        let work = || with_memory(source, |memory| convert_with(source, game, store, memory));
        let outcome = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|payload| {
            let why = panic_message(&*payload);
            let why = format!("kjk stopped with an internal error: {why}");
            Err(Failure::new(&source.file, why))
        });
        let so_far = done.fetch_add(1, Ordering::Relaxed) + 1;
        time.done(so_far, sources.len(), "models and pictures");
        Some(outcome)
    };
    let cores = std::thread::available_parallelism().map_or(1, |count| count.get());
    let workers = sources.len().min(cores).min(MAX_WORKERS);
    if workers < 2 {
        return sources.iter().map(guarded).collect();
    }
    let next = AtomicUsize::new(0);
    let work = || {
        let places = std::iter::repeat_with(|| next.fetch_add(1, Ordering::Relaxed));
        places
            .map_while(|at| Some((at, guarded(sources.get(at)?))))
            .collect::<Vec<_>>()
    };
    let by_place: BTreeMap<usize, Option<Outcome>> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        (threads.into_iter())
            .flat_map(|thread| thread.join().expect("each source is guarded"))
            .collect()
    });
    by_place.into_values().collect()
}

/// Does `work` on `source` with the memory that it needs. The work starts
/// with the memory for the source's files. When a step needs more, `work`
/// says so and drops what it has, and it starts again with that much.
fn with_memory<T>(
    source: &Source,
    work: impl Fn(u64) -> Result<Made<T>, Failure>,
) -> Result<T, Failure> {
    let mut memory = source.bytes()?;
    loop {
        let _held = (memory::CONVERSIONS.hold(memory)).map_err(|why| source.failure(why.into()))?;
        match work(memory)? {
            Made::Done(result) => return Ok(result),
            Made::Needs(more) => memory = more,
        }
    }
}

/// Converts `source` when that takes at most `memory` bytes, or finds what was
/// made from it before.
fn convert_with(
    source: &Source,
    game: GameTarget,
    store: &Store,
    memory: u64,
) -> Result<Made<Option<Done>>, Failure> {
    let in_main = |why: String| source.failure(why.into());
    let main = (source.main.as_ref())
        .map(|path| read(path, mod_source::MAX_SOURCE_BYTES))
        .transpose()
        .map_err(in_main)?;
    let side_limit = match source.kind {
        Kind::Model => mod_source::MAX_SIDECAR_BYTES,
        Kind::Picture => mod_source::MAX_TXI_BYTES,
    };
    let side = (source.side.as_ref())
        .map(|(rel, path)| side_text(path, side_limit).map_err(|why| Failure::new(rel, why)))
        .transpose()?;
    let side = side.as_deref();
    let game_mark: &[u8] = match game {
        GameTarget::Kotor1 => b"k1",
        GameTarget::Kotor2 => b"k2",
    };
    let there: &[u8] = match (&main, side) {
        (Some(_), Some(_)) => b"both",
        (Some(_), None) => b"main",
        (None, _) => b"side",
    };
    let main_bytes = main.as_deref().unwrap_or(&[]);
    let inputs = [game_mark, there, main_bytes, side.unwrap_or("").as_bytes()];
    let rels = source.outputs();
    let keys: Vec<Key> = rels.iter().map(|rel| Key::of(rel, &inputs)).collect();
    let done = |paths: Vec<PathBuf>, made| {
        let files = rels.iter().cloned().zip(paths).collect();
        Ok(Made::Done(Some(Done { files, made })))
    };
    let kept: Option<Vec<PathBuf>> = keys.iter().map(|key| store.find(STORE_KIND, key)).collect();
    if let Some(paths) = kept {
        return done(paths, false);
    }
    let converted = match source.kind {
        Kind::Model => {
            let files = match (&main, side) {
                (Some(glb), side) => ModelFiles::Glb(glb, side),
                (None, side) => ModelFiles::Shapes(side.unwrap_or("")),
            };
            mod_source::model(&source.name, files, game, memory).map(|made| match made {
                Made::Done(model) => Made::Done(model.map(|model| vec![model.mdl, model.mdx])),
                Made::Needs(more) => Made::Needs(more),
            })
        }
        Kind::Picture => {
            mod_source::picture(&source.name, main_bytes, side, memory).map(|made| match made {
                Made::Done(tpc) => Made::Done(Some(vec![tpc])),
                Made::Needs(more) => Made::Needs(more),
            })
        }
    };
    let outputs = match converted.map_err(|refusal| source.failure(refusal))? {
        Made::Done(Some(outputs)) => outputs,
        Made::Done(None) => return Ok(Made::Done(None)),
        Made::Needs(more) => return Ok(Made::Needs(more)),
    };
    let paths = keys
        .iter()
        .zip(&outputs)
        .map(|(key, bytes)| {
            store
                .put(STORE_KIND, key, bytes)
                .map_err(|why| in_main(format!("kjk could not save the converted file: {why}")))
        })
        .collect::<Result<_, _>>()?;
    done(paths, true)
}

/// The text file `path`, which has at most `most` bytes. A text editor on
/// Windows can put a mark at the start of the file, which is left out.
fn side_text(path: &Path, most: u64) -> Result<String, String> {
    let text = String::from_utf8(read(path, most)?).map_err(|_| "it is not a UTF-8 text file")?;
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

/// The bytes of the file `path`, which must be a plain file of at most
/// `most` bytes. The file can grow while it is read, so the limit is on what
/// is read.
fn read(path: &Path, most: u64) -> Result<Vec<u8>, String> {
    let unreadable = |why: io::Error| format!("kjk cannot read the file: {why}");
    if !std::fs::metadata(path).map_err(unreadable)?.is_file() {
        return Err("it is not a plain file".into());
    }
    let file = std::fs::File::open(path).map_err(unreadable)?;
    let mut bytes = Vec::new();
    file.take(most + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() as u64 > most {
        return Err(format!(
            "the file is too large. kjk reads at most {} KB of it",
            most >> 10
        ));
    }
    Ok(bytes)
}

/// The text of a caught panic.
pub fn panic_message(payload: &(dyn Any + Send)) -> String {
    (payload.downcast_ref::<&str>().map(|text| text.to_string()))
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "it gave no reason".to_string())
}
