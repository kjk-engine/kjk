//! Checks that kjk's own shaders never read past a list or run a loop away.
//!
//! Bevy compiles shaders without runtime checks. A shader that reads a list
//! at an index past its end, or a loop whose count is wrong, then does what
//! the GPU does. Metal forgives it. NVIDIA's driver under Vulkan may lose the
//! render device (issues 431, 432, 433, 435 and 473). So every index that a
//! shader reads from a buffer is clamped to its list's length in the shader
//! itself, and every loop whose count is read from a buffer is clamped too.
//! The probes here read the shaders' source and fail when one is not.
//!
//! Every kjk shader is also loaded through `wesl`, which can turn on wgpu's
//! runtime checks for it (`checked`). wgpu then clamps every index into an
//! array in the shader, and bounds every loop. Bevy's own shaders stay
//! unchecked.
//!
//! `KJK_SHADER_DIR` makes kjk read its shaders from a folder instead of the
//! copies built into the program, so that a change to a shader needs no
//! build. `KJK_SHADER_DIR=src` names this crate's source folder in the
//! checkout the program was built from. kjk then also checks those files
//! while it runs, and a shader that changes is compiled again at once,
//! with every pipeline that uses it. A build with the `disk-shaders`
//! feature watches the files. Other builds check them every 250 ms, so
//! that a player's program holds no file watcher.
//!
//! With the `disk-shaders` feature, no shader is built into the program.
//! Every shader is read when it is first needed, from `KJK_SHADER_DIR` if
//! that folder has it, otherwise from this crate's source folder, which then
//! counts as `KJK_SHADER_DIR`. A change to a shader then rebuilds nothing.

use bevy::prelude::*;
use bevy::shader::{Shader, ValidateShader};
use bevy::time::common_conditions::on_real_timer;
use std::path::{Path, PathBuf};
#[cfg(feature = "disk-shaders")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

/// The source of the shader file `$file` of this crate's source folder:
/// built into the program, or read from disk with `disk-shaders`
/// (`disk_source`).
#[cfg(not(feature = "disk-shaders"))]
macro_rules! shader_source {
    ($file:literal) => {
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/", $file))
    };
}
#[cfg(feature = "disk-shaders")]
macro_rules! shader_source {
    ($file:literal) => {
        $crate::shader_checks::disk_source($file)
    };
}
pub(crate) use shader_source;

/// Bevy's `load_internal_asset!` for a kjk shader, which takes its source
/// from `shader_source!`.
macro_rules! load_internal_asset {
    ($app:ident, $handle:expr, $file:literal, $loader:expr) => {{
        let mut assets = $app.world_mut().resource_mut::<bevy::asset::Assets<_>>();
        assets
            .insert(
                $handle.id(),
                ($loader)($crate::shader_checks::shader_source!($file), $file),
            )
            .expect("an internal asset's handle is never removed");
    }};
}
pub(crate) use load_internal_asset;

/// With `disk-shaders`, `include_str!` in this file gives an empty text.
/// `SHADERS` then names the same files without building them in, and
/// `sources` reads them with `disk_source`.
#[cfg(feature = "disk-shaders")]
macro_rules! include_str {
    ($file:literal) => {
        ""
    };
}

/// The source of the shader file `file`, read once from `disk_path` and
/// kept for the rest of the run. Panics when the file cannot be read, as
/// the program holds no copy of it.
#[cfg(feature = "disk-shaders")]
pub fn disk_source(file: &str) -> &'static str {
    static READ: Mutex<Vec<(String, &str)>> = Mutex::new(Vec::new());
    let mut read = lock(&READ);
    if let Some((_, source)) = read.iter().find(|(name, _)| name == file) {
        return source;
    }
    let path = disk_path(file);
    let source = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "kjk was built with the disk-shaders feature and reads its shaders from disk, \
             but {} cannot be read: {error}",
            path.display()
        )
    });
    let source: &'static str = Box::leak(source.into_boxed_str());
    read.push((file.to_owned(), source));
    source
}

/// Where a `disk-shaders` build reads the shader file `file`: from
/// `KJK_SHADER_DIR` when that folder has it, otherwise from this crate's
/// source folder. A folder that holds only some shaders is said once.
#[cfg(feature = "disk-shaders")]
fn disk_path(file: &str) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let Some(dir) = shader_dir() else {
        return src.join(file);
    };
    let path = dir.join(file);
    if path.is_file() || dir == src {
        return path;
    }
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        info!(
            "KJK_SHADER_DIR: {} lacks some shaders, so each of those is read from {} (the first is {file})",
            dir.display(),
            src.display()
        );
    });
    debug!("KJK_SHADER_DIR: {file} is read from {}", src.display());
    src.join(file)
}

/// The source of the shader `file` of `SHADERS`, or an empty text when
/// `SHADERS` does not list it, which the checks that read it then report.
pub fn listed_source(file: &str) -> &'static str {
    match SHADERS.iter().find(|&&(name, _)| name == file) {
        #[cfg(feature = "disk-shaders")]
        Some(&(name, _)) => disk_source(name),
        #[cfg(not(feature = "disk-shaders"))]
        Some(&(_, source)) => source,
        None => "",
    }
}

/// The modules of the main surface shader, `odyssey.wesl`, which imports
/// each as `kjk::<file name without .wesl>` (`main_shader::MODULES`). Each
/// is also in `SHADERS`.
pub fn odyssey_modules() -> impl Iterator<Item = &'static str> {
    main_shader::MODULES.iter().copied()
}

/// The main surface shader and its modules, one after the other, for the
/// checks that look for a declaration in whichever file holds it.
pub fn odyssey_source() -> &'static str {
    static SOURCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SOURCE.get_or_init(|| {
        std::iter::once("odyssey.wesl")
            .chain(odyssey_modules())
            .map(listed_source)
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Registers every module of the main surface shader (`odyssey_modules`),
/// each under a handle made from its file name.
pub fn load_odyssey_modules(app: &mut App) {
    let mut assets = app.world_mut().resource_mut::<Assets<Shader>>();
    for file in odyssey_modules() {
        let id = bevy::asset::AssetId::Uuid {
            uuid: module_uuid(file),
        };
        assets
            .insert(id, wesl(listed_source(file), file))
            .expect("an internal asset's handle is never removed");
    }
}

/// A fixed id for the module `file`: two FNV-1a hashes of its name.
fn module_uuid(file: &str) -> bevy::asset::uuid::Uuid {
    let fnv = |seed: u64| {
        file.bytes().fold(seed, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        })
    };
    let high = fnv(0xcbf2_9ce4_8422_2325);
    let low = fnv(0x6c62_272e_07bb_0142);
    bevy::asset::uuid::Uuid::from_u128((u128::from(high) << 64) | u128::from(low))
}

/// `SHADERS` with the source of each shader.
#[cfg(not(feature = "disk-shaders"))]
fn sources() -> impl Iterator<Item = (&'static str, &'static str)> {
    SHADERS.iter().copied()
}

/// `SHADERS` with the source of each shader, read from disk.
#[cfg(feature = "disk-shaders")]
fn sources() -> impl Iterator<Item = (&'static str, &'static str)> {
    SHADERS.iter().map(|&(name, _)| (name, disk_source(name)))
}

/// Whether kjk's shaders are compiled with wgpu's runtime checks.
/// `KJK_CHECKED_SHADERS=1` (or `on`) turns them on and `0` (or `off`)
/// turns them off. Without it they are `CHECKED_BY_DEFAULT`.
pub fn checked() -> bool {
    static CHECKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CHECKED.get_or_init(|| match std::env::var("KJK_CHECKED_SHADERS").as_deref() {
        Ok("1" | "on") => true,
        Ok("0" | "off") => false,
        _ => CHECKED_BY_DEFAULT,
    })
}

/// Whether kjk's shaders are checked when `KJK_CHECKED_SHADERS` is not set.
pub const CHECKED_BY_DEFAULT: bool = false;

/// A kjk shader from its WESL source, checked when `checked` says so. It
/// takes the place of `Shader::from_wesl` in `load_internal_asset!`.
///
/// The shader is registered as `embedded://kjk/<file name>`, whatever
/// folder `path` names. Another kjk shader then imports it as
/// `kjk::<file name without .wesl>`.
pub fn wesl(source: impl Into<std::borrow::Cow<'static, str>>, path: impl AsRef<str>) -> Shader {
    let path = path.as_ref();
    let name = std::path::Path::new(path)
        .file_name()
        .map_or_else(|| path.into(), |name| name.to_string_lossy());
    wesl_from(source, &name, &name)
}

/// A kjk shader registered as `name` whose source is the file `file`, for a
/// source registered a second time under another name.
pub fn wesl_from(
    source: impl Into<std::borrow::Cow<'static, str>>,
    file: &str,
    name: &str,
) -> Shader {
    let source = source.into();
    seed(file, &source);
    #[cfg(not(feature = "disk-shaders"))]
    let source = from_disk(file, name).map_or(source, std::borrow::Cow::Owned);
    #[cfg(feature = "disk-shaders")]
    track(name, disk_path(file), &source);
    shader(source, name)
}

/// Re-exported for `system_shader!`, whose callers cannot name
/// `main_shader`.
pub use main_shader::names_spare_slot;

/// A shader of a rendering system in a crate of its own (`systems`), made
/// by `system_shader!` in that crate.
#[derive(Clone, Copy, Debug)]
pub struct SystemShader {
    /// Its file name, which is also its name among kjk's shaders
    /// (`embedded://kjk/<file>`).
    pub file: &'static str,
    /// Its text as built into the program. Empty in a build with
    /// `disk-shaders`, which reads the file instead (`text`).
    pub source: &'static str,
    /// The file in the system's source folder, on the machine that built
    /// the program. Empty in a players' build (without `disk-shaders` or
    /// `probes`), which never reads a path of the machine that built it.
    pub path: &'static str,
    /// The buffers whose reads must clamp their index with `min(`, as
    /// `CLAMPED` lists them for the game's shaders (`"zones["`).
    pub clamped: &'static [&'static str],
}

/// The shader `src/<file>` of the crate that names this macro, as a
/// `SystemShader`, with the buffers whose reads it clamps:
/// `system_shader!("rain_fall.wesl", clamped = ["drops["])`.
///
/// A build without the system's `disk-shaders` feature builds the file into
/// the program, and fails to compile when the file names a spare slot of
/// the look-dev build (`main_shader::names_spare_slot`, docs/MAIN-SHADER.md). A build
/// with that feature does not build the file in, so an edit to it compiles
/// nothing, and the file is read while kjk runs. Only a build with
/// `disk-shaders` or `probes` keeps the file's path.
#[macro_export]
macro_rules! system_shader {
    ($file:literal) => {
        $crate::system_shader!($file, clamped = [])
    };
    ($file:literal, clamped = [$($list:literal),* $(,)?]) => {
        $crate::shader_checks::SystemShader {
            file: $file,
            #[cfg(not(feature = "disk-shaders"))]
            source: {
                const SOURCE: &str = ::core::include_str!(::core::concat!(
                    ::core::env!("CARGO_MANIFEST_DIR"),
                    "/src/",
                    $file
                ));
                const _: () = ::core::assert!(
                    !$crate::shader_checks::names_spare_slot(SOURCE),
                    ::core::concat!(
                        $file,
                        " names a spare slot of the look-dev build (kjk::lookdev, LOOKDEV_ or a \
                         lookdev binding), which a players' build may not ship: move it into a \
                         real field, binding or switch first (docs/MAIN-SHADER.md)"
                    )
                );
                SOURCE
            },
            #[cfg(feature = "disk-shaders")]
            source: "",
            #[cfg(any(feature = "disk-shaders", feature = "probes"))]
            path: ::core::concat!(::core::env!("CARGO_MANIFEST_DIR"), "/src/", $file),
            #[cfg(not(any(feature = "disk-shaders", feature = "probes")))]
            path: "",
            clamped: &[$($list),*],
        }
    };
}

impl SystemShader {
    /// The shader, registered as `embedded://kjk/<file>` like the game's
    /// own, so that another kjk shader imports it the same way. Its text
    /// comes from the first of these that holds it: the folder
    /// `KJK_SHADER_DIR` names, when it is set; in a build with
    /// `disk-shaders`, the file in the system's own folder; in any other
    /// build, the copy built into the program. A text read from a file is
    /// compiled again when the file changes, while kjk runs.
    ///
    /// Panics in a build with the system's `disk-shaders` feature when no
    /// file can be read, as the program then holds no copy of the shader.
    pub fn shader(&self) -> Shader {
        let asked = std::env::var_os("KJK_SHADER_DIR").is_some();
        let dir = shader_dir().filter(|_| asked);
        let seeds = crate::perf_server::folder().is_some();
        let (source, read) = self.source_in(dir, seeds);
        if let Some((file, stamped)) = read {
            lock(&ON_DISK).push((self.file.to_owned(), file, stamped));
            lock(&IN_USE).insert(self.file.to_owned(), source.clone());
        }
        shader(source, self.file)
    }

    /// The shader's text, with the file it was read from and that file's
    /// stamp when it was read from one. `dir` is the folder that a person
    /// named with `KJK_SHADER_DIR`. With `seeds`, as under the perf server,
    /// the shader is written into `dir` before it is read, as `wesl` does,
    /// so that it is read back from there. A variant's folder can then
    /// stand in for it (`use_folder`).
    fn source_in(&self, dir: Option<&Path>, seeds: bool) -> (String, Option<(PathBuf, Stamp)>) {
        let seed_dir = dir.filter(|_| seeds);
        if let Some(dir) = seed_dir
            && !self.source.is_empty()
        {
            seed_in(dir, self.file, self.source);
        }
        let read = self.read(dir);
        let source = read.as_ref().map_or_else(
            || {
                assert!(
                    !self.source.is_empty(),
                    "{} was built with the disk-shaders feature and reads its shaders from \
                     disk, but {} cannot be read",
                    self.file,
                    self.path
                );
                self.source.to_owned()
            },
            |(source, ..)| source.clone(),
        );
        // A development build holds no copy, so the folder gets the file
        // read from the system's own folder.
        if let Some(dir) = seed_dir {
            seed_in(dir, self.file, &source);
        }
        (source, read.map(|(_, file, stamped)| (file, stamped)))
    }

    /// The shader's text, for the checks: the copy built into the program,
    /// or the file in the system's folder in a build with `disk-shaders`.
    pub fn text(&self) -> std::borrow::Cow<'static, str> {
        if self.source.is_empty() {
            std::fs::read_to_string(self.path)
                .map_or(std::borrow::Cow::Borrowed(""), std::borrow::Cow::Owned)
        } else {
            std::borrow::Cow::Borrowed(self.source)
        }
    }

    /// The shader's handle, fixed by its file name. A material of the
    /// system names its shader with it (`ShaderRef::Handle`).
    pub fn handle(&self) -> Handle<Shader> {
        Handle::Uuid(module_uuid(self.file), std::marker::PhantomData)
    }

    /// Puts the shader (`shader`) in `app`'s shaders under its handle
    /// (`systems::add` does, for every installed system).
    pub fn load(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<Assets<Shader>>()
            .insert(self.handle().id(), self.shader())
            .expect("an internal asset's handle is never removed");
    }

    /// The text of the shader's file, the file and its stamp, or `None`
    /// when no file is to be read: kjk reads no shaders from disk, or the
    /// files cannot be read. `dir` is the folder that a person named with
    /// `KJK_SHADER_DIR`. A development build's own default folder is the
    /// game's, which holds no system's shader.
    fn read(&self, dir: Option<&Path>) -> Option<(String, PathBuf, Stamp)> {
        let own = Path::new(self.path);
        let asked = dir.is_some();
        let from_dir = dir
            .map(|dir| dir.join(self.file))
            .filter(|file| file.is_file());
        // The system's own folder in a development build, which holds no
        // copy of the shader. Any other build uses its copy instead.
        let from_own = self
            .source
            .is_empty()
            .then(|| own.to_owned())
            .filter(|file| file.is_file());
        let Some(file) = from_dir.or(from_own) else {
            if asked {
                info!(
                    "KJK_SHADER_DIR: it has no {}, so {} is used",
                    self.file,
                    if self.source.is_empty() {
                        "no copy"
                    } else {
                        "the copy built into the program"
                    }
                );
            }
            return None;
        };
        let read = std::fs::read_to_string(&file).and_then(|source| Ok((source, stamp(&file)?)));
        match read {
            Ok((source, stamped)) => Some((source, file, stamped)),
            Err(error) => {
                warn!(
                    "{} not read, the copy built into the program is used: {error}",
                    file.display()
                );
                None
            }
        }
    }
}

/// Records that the shader registered as `name` was read from `file`, so
/// that it is compiled again when the file changes.
#[cfg(feature = "disk-shaders")]
fn track(name: &str, file: PathBuf, source: &str) {
    let written = stamp(&file).unwrap_or(Stamp {
        written: SystemTime::UNIX_EPOCH,
        len: 0,
    });
    lock(&ON_DISK).push((name.to_owned(), file, written));
    lock(&IN_USE).insert(name.to_owned(), source.to_owned());
}

/// The perf server's shader folder starts empty, and each shader the game
/// loads is written there from the copy built into the program. The folder
/// then holds the shaders of the binary that runs, on every machine.
fn seed(file: &str, source: &str) {
    if crate::perf_server::folder().is_none() {
        return;
    }
    if let Some(dir) = shader_dir() {
        seed_in(dir, file, source);
    }
}

/// Writes `source` into `dir` as `file`, unless `dir` holds that file.
fn seed_in(dir: &Path, file: &str, source: &str) {
    let file = dir.join(file);
    if file.is_file() {
        return;
    }
    let written = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&file, source));
    if let Err(error) = written {
        warn!("perf server: {} not written: {error}", file.display());
    }
}

fn shader(source: impl Into<std::borrow::Cow<'static, str>>, name: &str) -> Shader {
    let mut shader = Shader::from_wesl(source, format!("embedded://kjk/{name}"));
    if checked() {
        shader.validate_shader = ValidateShader::Enabled;
    }
    shader
}

/// Replaces the shader `name` with its last source and the switches
/// `defs`, which every variant of it has on, so that every variant of it is
/// compiled again.
#[cfg(feature = "disk-shaders")]
pub(crate) fn compile_again(
    shaders: &mut Assets<Shader>,
    name: &str,
    defs: Vec<bevy::shader::ShaderDefVal>,
) {
    let source = lock(&IN_USE)
        .get(name)
        .cloned()
        .unwrap_or_else(|| listed_source(name).to_owned());
    replace_with(shaders, name, &source, Some(defs));
}

/// What a shader edit tells the app's look-dev state, so that an armed
/// function takes its new numbers (`lookdev::Lookdev::shader_edited`).
#[cfg(feature = "disk-shaders")]
pub(crate) type Edits<'w> = Option<Res<'w, crate::lookdev::Lookdev>>;

/// A build without look-dev has nothing to tell.
#[cfg(not(feature = "disk-shaders"))]
pub(crate) type Edits<'w> = Option<Res<'w, NoLookdev>>;

/// The look-dev state that a build without look-dev never has.
#[cfg(not(feature = "disk-shaders"))]
#[derive(Resource)]
pub(crate) struct NoLookdev;

/// The folder that `KJK_SHADER_DIR` names, if it is set.
pub fn shader_dir() -> Option<&'static Path> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let Some(dir) = std::env::var_os("KJK_SHADER_DIR") else {
            return cfg!(feature = "disk-shaders")
                .then(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
        };
        let dir = if dir == "src" {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
        } else {
            PathBuf::from(dir)
        };
        // The perf server names an empty folder, which `seed` fills as the
        // shaders load.
        #[cfg(feature = "disk-shaders")]
        if crate::perf_server::folder().is_some() {
            let _ = std::fs::create_dir_all(&dir);
        }
        #[cfg(feature = "disk-shaders")]
        assert!(
            dir.is_dir(),
            "KJK_SHADER_DIR names {}, which is not a folder. kjk was built with the \
             disk-shaders feature, so it holds no shaders of its own to use instead.",
            dir.display()
        );
        Some(dir)
    })
    .as_deref()
}

/// The shaders read from `shader_dir`: the name each is registered under,
/// its file, and the file's stamp when it was read.
static ON_DISK: Mutex<Vec<(String, PathBuf, Stamp)>> = Mutex::new(Vec::new());

/// When a file was last written, and its length. A file written twice
/// within one tick of the file system's clock, such as one that an editor
/// empties and then fills, keeps its time but changes its length.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    written: SystemTime,
    len: u64,
}

fn stamp(file: &Path) -> std::io::Result<Stamp> {
    let meta = std::fs::metadata(file)?;
    Ok(Stamp {
        written: meta.modified()?,
        len: meta.len(),
    })
}

/// Locks a mutex of this module. A thread that panicked while holding it
/// left only whole entries, so the lock is taken all the same.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The source of the file `file` of `shader_dir`, for the shader registered
/// as `name`, or `None` when the folder is not set or has no such file.
#[cfg(not(feature = "disk-shaders"))]
fn from_disk(file: &str, name: &str) -> Option<String> {
    let dir = shader_dir()?;
    let file = dir.join(file);
    let read = std::fs::read_to_string(&file).and_then(|source| Ok((source, stamp(&file)?)));
    match read {
        Ok((source, stamped)) => {
            lock(&ON_DISK).push((name.to_owned(), file, stamped));
            lock(&IN_USE).insert(name.to_owned(), source.clone());
            Some(source)
        }
        Err(err) => {
            warn!(
                "KJK_SHADER_DIR: {} not read, the built-in copy is used: {err}",
                file.display()
            );
            None
        }
    }
}

/// Compiles a shader read from `shader_dir` again when its file changes.
pub struct ShaderDiskPlugin;

impl Plugin for ShaderDiskPlugin {
    fn build(&self, app: &mut App) {
        if let Some(dir) = shader_dir() {
            info!("KJK_SHADER_DIR: shaders are read from {}", dir.display());
            // A faulty edit leaves its pipelines without a new version
            // instead of quitting the program.
            bevy::render::render_resource::catch_refused_pipelines(true);
            // The perf server switches shader folders itself (`use_folder`).
            // Watching the files would cost its main thread a few tenths of
            // a millisecond a frame that a player does not pay.
            if crate::perf_server::folder().is_some() {
                return;
            }
            // A reloaded shader's pipelines keep drawing their last version
            // while the new one is created, on a worker thread on macOS too.
            // KJK_RELOAD_ON_RENDER_THREAD=1 creates them on the render thread
            // as before, which stops the frames until they are ready.
            let on_render_thread =
                std::env::var("KJK_RELOAD_ON_RENDER_THREAD").is_ok_and(|value| value == "1");
            bevy::render::render_resource::compile_reloads_off_thread(!on_render_thread);
            #[cfg(feature = "disk-shaders")]
            match Watch::start() {
                Ok(watch) => {
                    app.insert_resource(watch);
                    app.add_systems(
                        Update,
                        (watch_folders, reload_changed.run_if(touched)).chain(),
                    );
                    return;
                }
                Err(why) => warn!(
                    "KJK_SHADER_DIR: the shader files are polled, as their changes cannot be watched: {why}"
                ),
            }
            // A build without `disk-shaders` has no file watcher.
            app.add_systems(
                Update,
                reload_changed.run_if(on_real_timer(Duration::from_millis(250))),
            );
        }
    }
}

#[cfg(feature = "disk-shaders")]
/// Set by the file watcher when a file of a watched folder changed, and
/// cleared when the shader files are checked again.
static TOUCHED: AtomicBool = AtomicBool::new(false);

#[cfg(feature = "disk-shaders")]
/// The file watcher of the folders the shaders were read from. Each change
/// in them sets `TOUCHED`, and the next frame checks the shader files.
#[derive(Resource)]
struct Watch {
    watcher: notify::RecommendedWatcher,
    folders: std::collections::HashSet<PathBuf>,
    files: usize,
}

#[cfg(feature = "disk-shaders")]
impl Watch {
    fn start() -> notify::Result<Watch> {
        // An error, such as a queue of events that overflowed, may hide a
        // change, and so may an event that names no file. Other events count
        // only for a shader file.
        let watcher = notify::recommended_watcher(|event: notify::Result<notify::Event>| {
            let touched = match event {
                Err(_) => true,
                Ok(event) => {
                    !event.kind.is_access()
                        && (event.paths.is_empty()
                            || event.paths.iter().any(|path| {
                                path.extension().is_some_and(|extension| {
                                    extension == "wesl" || extension == "wgsl"
                                })
                            }))
                }
            };
            if touched {
                TOUCHED.store(true, Ordering::Release);
            }
        })?;
        Ok(Watch {
            watcher,
            folders: std::collections::HashSet::new(),
            files: 0,
        })
    }
}

#[cfg(feature = "disk-shaders")]
/// Watches the folder of every shader file read since the last frame. A
/// shader is read when it is first needed, so new files come in while the
/// program runs.
fn watch_folders(mut watch: ResMut<Watch>) {
    let on_disk = lock(&ON_DISK);
    if on_disk.len() == watch.files {
        return;
    }
    let watch = &mut *watch;
    watch.files = on_disk.len();
    for (_, file, _) in on_disk.iter() {
        let Some(folder) = file.parent() else {
            continue;
        };
        if watch.folders.contains(folder) {
            continue;
        }
        use notify::Watcher as _;
        match watch
            .watcher
            .watch(folder, notify::RecursiveMode::NonRecursive)
        {
            Ok(()) => {
                watch.folders.insert(folder.to_owned());
            }
            Err(why) => warn!(
                "KJK_SHADER_DIR: {} cannot be watched, so its shaders are not compiled again when they change: {why}",
                folder.display()
            ),
        }
    }
    // A file read just now may have changed before its folder was watched.
    TOUCHED.store(true, Ordering::Release);
}

#[cfg(feature = "disk-shaders")]
fn touched() -> bool {
    TOUCHED.swap(false, Ordering::AcqRel)
}

/// Reads every shader that came from `shader_dir` from the folder `dir`
/// instead, or from where it was first read again when `dir` is `None`. A
/// file that `dir` lacks is read from where it was first read, so a folder
/// may hold only the shaders it changes. Only a shader whose source differs
/// from the one in use is compiled again. Gives the names compiled again.
/// Fails when a
/// shader cannot be read, or when `dir` is given but kjk runs without
/// `shader_dir`, so a variant never measures the shaders of another.
pub(crate) fn use_folder(
    dir: Option<&Path>,
    shaders: &mut Assets<Shader>,
    edits: &Edits,
) -> Result<Vec<String>, String> {
    #[cfg(not(feature = "disk-shaders"))]
    let _ = edits;
    if shader_dir().is_none() {
        return match dir {
            Some(dir) => Err(no_shader_dir(dir)),
            None => Ok(Vec::new()),
        };
    }
    let on_disk = lock(&ON_DISK);
    let mut in_use = lock(&IN_USE);
    let mut changed = Vec::new();
    for (name, file, _) in on_disk.iter() {
        let Some(file_name) = file.file_name() else {
            continue;
        };
        let from = dir
            .map(|dir| dir.join(file_name))
            .filter(|file| file.is_file())
            .unwrap_or_else(|| file.clone());
        let source = std::fs::read_to_string(&from)
            .map_err(|error| format!("{}: {error}", from.display()))?;
        if in_use.get(name) == Some(&source) {
            continue;
        }
        // As for an edit: the armed functions take the folder's numbers.
        #[cfg(feature = "disk-shaders")]
        if let (Some(old), Some(lookdev)) = (in_use.get(name), edits) {
            lookdev.shader_edited(name, old, &source);
        }
        replace(shaders, name, &source);
        in_use.insert(name.clone(), source);
        changed.push(name.clone());
    }
    Ok(changed)
}

/// Whether a shader folder can stand in for the shaders in use: only when
/// they are read from `shader_dir`.
pub(crate) fn folders_usable(dir: &Path) -> Result<(), String> {
    match shader_dir() {
        Some(_) => Ok(()),
        None => Err(no_shader_dir(dir)),
    }
}

fn no_shader_dir(dir: &Path) -> String {
    format!(
        "{}: kjk reads its shaders from inside itself, so another folder cannot replace them; start the server with KJK_SHADER_DIR set",
        dir.display()
    )
}

/// The source each shader from `shader_dir` was last compiled from.
static IN_USE: std::sync::LazyLock<Mutex<std::collections::HashMap<String, String>>> =
    std::sync::LazyLock::new(Mutex::default);

fn replace(shaders: &mut Assets<Shader>, name: &str, source: &str) {
    replace_with(shaders, name, source, None);
}

/// Replaces the shader `name` with `source`, with the switches `defs` that
/// every variant of it has on, or with those it had.
fn replace_with(
    shaders: &mut Assets<Shader>,
    name: &str,
    source: &str,
    defs: Option<Vec<bevy::shader::ShaderDefVal>>,
) {
    let path = format!("embedded://kjk/{name}");
    let ids: Vec<_> = shaders
        .iter()
        .filter(|(_, shader)| shader.path == path)
        .map(|(id, _)| id)
        .collect();
    for id in ids {
        if let Some(mut slot) = shaders.get_mut(id) {
            // The switches that every variant has on stay, unless new ones
            // are given (`lookdev::set_root_defs`).
            let kept = std::mem::take(&mut slot.shader_defs);
            *slot = shader(source.to_owned(), name);
            slot.shader_defs = defs.clone().unwrap_or(kept);
        }
    }
}

fn reload_changed(mut shaders: ResMut<Assets<Shader>>, edits: Edits) {
    #[cfg(not(feature = "disk-shaders"))]
    let _ = edits;
    let mut on_disk = lock(&ON_DISK);
    for (name, file, seen) in on_disk.iter_mut() {
        let Ok(now) = stamp(file) else {
            continue;
        };
        if now == *seen {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&*file) else {
            continue;
        };
        *seen = now;
        // A file saved with the text it had is not compiled again.
        if lock(&IN_USE).get(name.as_str()) == Some(&source) {
            continue;
        }
        bevy::render::render_resource::note_shader_file(name, now.written);
        #[cfg(feature = "disk-shaders")]
        if let (Some(old), Some(lookdev)) = (lock(&IN_USE).get(name.as_str()), &edits) {
            lookdev.shader_edited(name, old, &source);
        }
        replace(&mut shaders, name, &source);
        lock(&IN_USE).insert(name.clone(), source);
        info!("KJK_SHADER_DIR: {name} changed and is compiled again");
    }
}

/// Every kjk shader, by its file name.
pub const SHADERS: &[(&str, &str)] = &[
    ("air_light.wesl", include_str!("air_light.wesl")),
    (
        "ambient_occlusion.wesl",
        include_str!("ambient_occlusion.wesl"),
    ),
    ("cloth.wesl", include_str!("cloth.wesl")),
    ("dangly.wesl", include_str!("dangly.wesl")),
    ("effects_quality.wesl", include_str!("effects_quality.wesl")),
    ("exposure.wesl", include_str!("exposure.wesl")),
    ("fog_grid.wesl", include_str!("fog_grid.wesl")),
    ("glow_shell.wesl", include_str!("glow_shell.wesl")),
    ("heat_haze.wesl", include_str!("heat_haze.wesl")),
    ("legacy_blend.wesl", include_str!("legacy_blend.wesl")),
    ("lighting.wesl", include_str!("lighting.wesl")),
    ("motion_debug.wesl", include_str!("motion_debug.wesl")),
    ("nowhere.wesl", include_str!("nowhere.wesl")),
    (
        "nowhere_fragment.wesl",
        include_str!("nowhere_fragment.wesl"),
    ),
    ("odyssey.wesl", include_str!("odyssey.wesl")),
    ("odyssey_ambient.wesl", include_str!("odyssey_ambient.wesl")),
    (
        "odyssey_bindings.wesl",
        include_str!("odyssey_bindings.wesl"),
    ),
    ("odyssey_brdf.wesl", include_str!("odyssey_brdf.wesl")),
    ("odyssey_casters.wesl", include_str!("odyssey_casters.wesl")),
    (
        "odyssey_contact_shadow.wesl",
        include_str!("odyssey_contact_shadow.wesl"),
    ),
    (
        "odyssey_fight_lights.wesl",
        include_str!("odyssey_fight_lights.wesl"),
    ),
    (
        "odyssey_fitted_lights.wesl",
        include_str!("odyssey_fitted_lights.wesl"),
    ),
    ("odyssey_helpers.wesl", include_str!("odyssey_helpers.wesl")),
    (
        "odyssey_light_list.wesl",
        include_str!("odyssey_light_list.wesl"),
    ),
    (
        "odyssey_lightmap.wesl",
        include_str!("odyssey_lightmap.wesl"),
    ),
    (
        "odyssey_material_maps.wesl",
        include_str!("odyssey_material_maps.wesl"),
    ),
    (
        "odyssey_overdraw.wesl",
        include_str!("odyssey_overdraw.wesl"),
    ),
    (
        "odyssey_parallax.wesl",
        include_str!("odyssey_parallax.wesl"),
    ),
    ("odyssey_prepass.wesl", include_str!("odyssey_prepass.wesl")),
    ("odyssey_probes.wesl", include_str!("odyssey_probes.wesl")),
    ("odyssey_ray_gi.wesl", include_str!("odyssey_ray_gi.wesl")),
    (
        "odyssey_ray_shadows.wesl",
        include_str!("odyssey_ray_shadows.wesl"),
    ),
    (
        "odyssey_room_shadow.wesl",
        include_str!("odyssey_room_shadow.wesl"),
    ),
    ("odyssey_shadows.wesl", include_str!("odyssey_shadows.wesl")),
    ("odyssey_water.wesl", include_str!("odyssey_water.wesl")),
    ("odyssey_weather.wesl", include_str!("odyssey_weather.wesl")),
    ("odyssey_wound.wesl", include_str!("odyssey_wound.wesl")),
    ("particles.wesl", include_str!("particles.wesl")),
    ("rain_fall.wesl", include_str!("rain_fall.wesl")),
    ("rain_map.wesl", include_str!("rain_map.wesl")),
    ("rain_ripples.wesl", include_str!("rain_ripples.wesl")),
    ("rain_runoff.wesl", include_str!("rain_runoff.wesl")),
    ("rain_splashes.wesl", include_str!("rain_splashes.wesl")),
    ("refraction.wesl", include_str!("refraction.wesl")),
    ("reshade_depth.wesl", include_str!("reshade_depth.wesl")),
    (
        "reshade_depth_debug.wesl",
        include_str!("reshade_depth_debug.wesl"),
    ),
    ("ring_distort.wesl", include_str!("ring_distort.wesl")),
    ("rolloff.wesl", include_str!("rolloff.wesl")),
    ("rt_direct.wesl", include_str!("rt_direct.wesl")),
    ("rt_gi.wesl", include_str!("rt_gi.wesl")),
    ("saber_capsule.wesl", include_str!("saber_capsule.wesl")),
    ("screen_copy.wesl", include_str!("screen_copy.wesl")),
    ("shadow_tiles.wesl", include_str!("shadow_tiles.wesl")),
    ("shell.wesl", include_str!("shell.wesl")),
    ("sky_haze.wesl", include_str!("sky_haze.wesl")),
    ("skin_once.wesl", include_str!("skin_once.wesl")),
    ("speed_blur.wesl", include_str!("speed_blur.wesl")),
    ("ssr.wesl", include_str!("ssr.wesl")),
    ("sway.wesl", include_str!("sway.wesl")),
    ("ui.wesl", include_str!("ui.wesl")),
    ("ui_composite.wesl", include_str!("ui_composite.wesl")),
    ("ui_over.wesl", include_str!("ui_over.wesl")),
    ("upscale.wesl", include_str!("upscale.wesl")),
    ("sharpen.wesl", include_str!("sharpen.wesl")),
    ("video_effect.wesl", include_str!("video_effect.wesl")),
    ("volumetrics.wesl", include_str!("volumetrics.wesl")),
];

/// The lists in buffers that a shader reads at an index it got from a
/// buffer or from the draw. Each read must clamp its index with `min(`.
const CLAMPED: &[(&str, &[&str])] = &[
    (
        "odyssey.wesl",
        &[
            "shadows.casters[",
            "shadows.capsules[",
            "shadows.tiles[",
            "shadows.near_boxes[",
            "boxes.boxes[",
            "boxes.tiles[",
            "lights.lights[",
            "lights.tile_masks[",
            "animated[",
            "ray_numbers[",
            "probe_list.entries[",
            "probe_list.room_lights[",
            "ddgi.probes[",
            "rt_direct.texels[",
        ],
    ),
    ("odyssey_prepass.wesl", &["animated["]),
    ("shadow_tiles.wesl", &["joints[", "draws[", "sway["]),
    ("particles.wesl", &["particles["]),
    ("dangly.wesl", &["sway["]),
    ("shell.wesl", &["sway["]),
    ("glow_shell.wesl", &["sway["]),
    ("volumetrics.wesl", &["vol.lights["]),
    ("ssr.wesl", &["ddgi.probes[", "lights.lights["]),
    (
        "rt_gi.wesl",
        &[
            "ddgi.probes[",
            "lights.lights[",
            "fitted[",
            "ray_geoms[",
            "ray_tris[",
        ],
    ),
    (
        "rt_direct.wesl",
        &[
            "res_prev[",
            "res_temp[",
            "res_next[",
            "irrad_prev[",
            "irrad_next[",
            "out_grid.texels[",
            "fitted[",
        ],
    ),
    ("skin_once.wesl", &["sway["]),
    ("cloth.wesl", &["sway["]),
    (
        "fog_grid.wesl",
        &[
            "cull_lights[",
            "lights[",
            "fog.pockets[",
            "beams.faces[",
            "beams.slots[",
        ],
    ),
    (
        "rain_fall.wesl",
        &[
            "lights.lights[",
            "rain.cones[",
            "rain.zone_min[",
            "rain.zone_max[",
        ],
    ),
    (
        "rain_runoff.wesl",
        &["lights.lights[", "runoff.cones[", "points["],
    ),
    (
        "rain_splashes.wesl",
        &["splashes[", "extra[", "params.zones["],
    ),
];

/// The reads of `CLAMPED` whose index does not start with `min(`, as
/// "file:line: text". The lists of `odyssey.wesl` are looked for in its
/// modules too.
pub fn unclamped_reads() -> Vec<String> {
    let mut found = Vec::new();
    for &(listed, lists) in CLAMPED {
        let modules = (listed == "odyssey.wesl")
            .then(odyssey_modules)
            .into_iter()
            .flatten();
        for file in std::iter::once(listed).chain(modules) {
            let Some((_, source)) = sources().find(|&(name, _)| name == file) else {
                found.push(format!("{file}: not among the shaders"));
                continue;
            };
            unclamped_in(file, source, lists, &mut found);
        }
    }
    found
}

/// The reads of `lists` in `source` whose index does not start with `min(`.
fn unclamped_in(file: &str, source: &str, lists: &[&str], found: &mut Vec<String>) {
    for (number, line) in source.lines().enumerate() {
        let code = line.split("//").next().unwrap_or("");
        for list in lists {
            let mut rest = code;
            while let Some(at) = rest.find(list) {
                // A longer name that ends in this one (`near_boxes[` in
                // `shadows.near_boxes[`) is its own entry.
                let before = rest[..at].chars().last();
                let after = &rest[at + list.len()..];
                let whole = before.is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '.'));
                if whole && !after.starts_with("min(") {
                    found.push(format!("{file}:{}: {}", number + 1, line.trim()));
                }
                rest = after;
            }
        }
    }
}

/// The `for` loops whose bound reads a value from a buffer or a struct (a
/// name with a field, such as `near.count`) without clamping it with
/// `min(`, as "file:line: text". A bound that is a constant, a local or a
/// call to a function that clamps (`light_count()`) passes.
pub fn unclamped_loops() -> Vec<String> {
    unclamped_loops_in(sources())
}

/// `unclamped_loops` in the shaders `sources`, by file name: a rendering
/// system outside this crate checks its own shaders with it.
pub fn unclamped_loops_in<'a>(sources: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<String> {
    let mut found = Vec::new();
    for (file, source) in sources {
        for (number, line) in source.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("").trim();
            let Some(head) = code.strip_prefix("for (") else {
                continue;
            };
            let condition = head.split(';').nth(1).unwrap_or("").trim();
            let bound = condition
                .split_once("<=")
                .or_else(|| condition.split_once('<'))
                .map_or("", |(_, bound)| bound.trim());
            if bound.contains('.') && !bound.starts_with("min(") {
                found.push(format!("{file}:{}: {code}", number + 1));
            }
        }
    }
    found
}

/// The value of `const NAME: u32 = N;` (or `Nu`) in `source`.
fn wgsl_const(source: &str, name: &str) -> Option<usize> {
    let wanted = format!("const {name}: u32 = ");
    source.lines().find_map(|line| {
        let value = line.trim().strip_prefix(&wanted)?;
        value
            .trim_end_matches(';')
            .trim_end_matches('u')
            .parse()
            .ok()
    })
}

/// The length of the field `field: array<_, N>` in `source`.
fn wgsl_array(source: &str, field: &str) -> Option<usize> {
    let wanted = format!("{field}: array<");
    let declared = format!(" {wanted}");
    source.lines().find_map(|line| {
        let line = line.trim();
        let rest = (line.strip_prefix(&wanted))
            .or_else(|| line.split_once(&declared).map(|(_, rest)| rest))?;
        let (_, length) = rest.rsplit_once(", ")?;
        length
            .trim_end_matches(';')
            .trim_end_matches(">,")
            .trim_end_matches('>')
            .parse()
            .ok()
    })
}

/// The lengths in `odyssey.wesl` (with its modules) and `odyssey_prepass.wesl` that differ
/// from the CPU's, as "name: shader N, CPU M". A shader that clamps to a
/// longer length than the CPU wrote would still read past what the CPU
/// meant.
pub fn mismatched_lengths() -> Vec<String> {
    use crate::shadows;
    let source = odyssey_source();
    let prepass = listed_source("odyssey_prepass.wesl");
    let wanted: [(&str, Option<usize>, usize); 22] = [
        ("CASTERS", wgsl_const(source, "CASTERS"), shadows::CASTERS),
        (
            "NEAR_BOXES",
            wgsl_const(source, "NEAR_BOXES"),
            shadows::NEAR_BOXES,
        ),
        (
            "CAPSULES",
            wgsl_const(source, "CAPSULES"),
            shadows::CAPSULES,
        ),
        ("TILES", wgsl_const(source, "TILES"), shadows::TILES),
        ("BOXES", wgsl_const(source, "BOXES"), shadows::BOXES),
        (
            "KEPT_TILES",
            wgsl_const(source, "KEPT_TILES"),
            shadows::KEPT_TILES,
        ),
        (
            "KEPT_LIGHTS",
            wgsl_const(source, "KEPT_LIGHTS"),
            shadows::KEPT_LIGHTS,
        ),
        (
            "MAX_LIGHTS",
            wgsl_const(source, "MAX_LIGHTS"),
            crate::lights::MAX_LIGHTS,
        ),
        (
            "TILE_MASK_WORDS",
            wgsl_const(source, "TILE_MASK_WORDS"),
            crate::lights::TILE_MASK_WORDS,
        ),
        (
            "ANIMATED_SLOTS",
            wgsl_const(source, "ANIMATED_SLOTS"),
            crate::lights::ANIMATED_SLOTS,
        ),
        (
            "prepass ANIMATED_SLOTS",
            wgsl_const(prepass, "ANIMATED_SLOTS"),
            crate::lights::ANIMATED_SLOTS,
        ),
        (
            "animated",
            wgsl_array(source, "animated"),
            crate::lights::ANIMATED_SLOTS,
        ),
        (
            "prepass animated",
            wgsl_array(prepass, "animated"),
            crate::lights::ANIMATED_SLOTS,
        ),
        (
            "PROBE_SLOTS",
            wgsl_const(source, "PROBE_SLOTS"),
            crate::light_probes::PROBE_SLOTS,
        ),
        ("casters", wgsl_array(source, "casters"), shadows::CASTERS),
        (
            "capsules",
            wgsl_array(source, "capsules"),
            shadows::CAPSULES,
        ),
        (
            "near_boxes",
            wgsl_array(source, "near_boxes"),
            shadows::NEAR_BOXES,
        ),
        ("boxes", wgsl_array(source, "boxes"), shadows::BOXES),
        (
            "lights",
            wgsl_array(source, "lights"),
            crate::lights::MAX_LIGHTS,
        ),
        (
            "tile_masks",
            wgsl_array(source, "tile_masks"),
            crate::lights::TILE_MASK_WORDS,
        ),
        (
            "entries",
            wgsl_array(source, "entries"),
            crate::light_probes::PROBE_SLOTS,
        ),
        (
            "room_lights",
            wgsl_array(source, "room_lights"),
            crate::light_probes::PROBE_SLOTS,
        ),
    ];
    wanted
        .into_iter()
        .filter(|(_, shader, cpu)| *shader != Some(*cpu))
        .map(|(name, shader, cpu)| format!("{name}: shader {shader:?}, CPU {cpu}"))
        .collect()
}

/// The shader files in the game's source folder that are not WESL, and the
/// WESL files missing from `SHADERS`. Bevy 0.20 ignores shader definitions
/// on a plain WGSL shader, so every kjk shader must be a `.wesl` file.
pub fn unconverted_shaders() -> Vec<String> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    let Ok(entries) = std::fs::read_dir(folder) else {
        return vec![format!("{folder}: not readable")];
    };
    let mut found: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|name| {
            if name.ends_with(".wgsl") {
                Some(format!("{name}: still WGSL"))
            } else if name.ends_with(".wesl") && SHADERS.iter().all(|(listed, _)| *listed != name) {
                Some(format!("{name}: not in SHADERS"))
            } else {
                None
            }
        })
        .collect();
    found.sort();
    found
}

/// The shaders that name a spare slot of the look-dev build
/// (`main_shader::spare_slots_in`), each with the names. A players' build refuses them
/// too (`build.rs`).
pub fn spare_slots_named() -> Vec<String> {
    sources()
        .filter_map(|(file, source)| {
            let found = main_shader::spare_slots_in(file, source);
            (!found.is_empty()).then(|| format!("{file} names {}", found.join(", ")))
        })
        .collect()
}

/// The shader files in the source folders of the installed rendering
/// systems (`SystemCrate::shaders`) that are not WESL, or that their
/// system does not list.
#[cfg(feature = "probes")]
fn unlisted_system_shaders() -> Vec<String> {
    let mut found = Vec::new();
    for system in crate::systems::installed() {
        let folders: std::collections::BTreeSet<&Path> = system
            .shaders
            .iter()
            .filter_map(|shader| Path::new(shader.path).parent())
            .collect();
        for folder in folders {
            let Ok(entries) = std::fs::read_dir(folder) else {
                continue;
            };
            for name in entries
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok())
            {
                if name.ends_with(".wgsl") {
                    found.push(format!("{}: {name} still WGSL", system.name));
                } else if name.ends_with(".wesl")
                    && system.shaders.iter().all(|shader| shader.file != name)
                {
                    found.push(format!("{}: {name} not in its shaders", system.name));
                }
            }
        }
    }
    found.sort();
    found
}

/// Whether a system's shader, loaded as under the perf server with an empty
/// shader folder, is read back from that folder when the program holds a
/// copy of it, and is written into that folder from the system's own folder
/// when it holds none, as in a build with `disk-shaders`. Only a shader read
/// from a file is in `ON_DISK`, and only those can be switched by a
/// variant's folder (`use_folder`).
#[cfg(feature = "probes")]
fn perf_server_reads_back() -> Result<String, String> {
    let root = std::env::temp_dir().join(format!("kjk-seed-probe-{}", std::process::id()));
    let (dir, own) = (root.join("perf"), root.join("own"));
    let text = "fn seed_probe() -> f32 { return 1.0; }\n";
    let _ = std::fs::remove_dir_all(&root);
    let made = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::create_dir_all(&own))
        .and_then(|()| std::fs::write(own.join("seed_probe.wesl"), text));
    if let Err(error) = made {
        return sim::probe::check(false, format!("{} not made: {error}", root.display()));
    }
    let own_file = own.join("seed_probe.wesl");
    let own_path: &'static str = own_file.to_string_lossy().into_owned().leak();
    let built_in = SystemShader {
        file: "seed_probe.wesl",
        source: text,
        path: "",
        clamped: &[],
    };
    let (source, read) = built_in.source_in(Some(&dir), true);
    let built_in_read = read.map(|(file, _)| file);
    let built_in_ok = built_in_read.as_deref() == Some(&*dir.join(built_in.file)) && source == text;
    let _ = std::fs::remove_file(dir.join(built_in.file));
    let from_own = SystemShader {
        file: "seed_probe.wesl",
        source: "",
        path: own_path,
        clamped: &[],
    };
    let (source, read) = from_own.source_in(Some(&dir), true);
    let own_read = read.map(|(file, _)| file);
    let seeded = std::fs::read_to_string(dir.join(from_own.file)).ok();
    let own_ok = own_read.as_deref() == Some(&*own_file)
        && source == text
        && seeded.as_deref() == Some(text);
    let _ = std::fs::remove_dir_all(&root);
    sim::probe::check(
        built_in_ok && own_ok,
        format!(
            "with a copy: read from the folder {}; without one: read from its own folder {}, \
             written into the folder {}",
            built_in_ok,
            own_read.as_deref() == Some(&*own_file),
            seeded.as_deref() == Some(text)
        ),
    )
}

/// The probes of the shaders of the installed rendering systems in crates
/// of their own (`kjk sim probes`, group "system shaders"): the checks of
/// "shader bounds" that apply to a shader outside this crate.
#[cfg(feature = "probes")]
pub fn system_probes() -> sim::probe::Checks {
    use sim::probe::check;
    let installed: Vec<(SystemShader, std::borrow::Cow<'static, str>)> =
        crate::systems::installed()
            .iter()
            .flat_map(|system| system.shaders)
            .map(|shader| (*shader, shader.text()))
            .collect();
    let shaders: Vec<(&str, &str)> = installed
        .iter()
        .map(|(shader, text)| (shader.file, &**text))
        .collect();
    let mut unclamped = Vec::new();
    for (shader, text) in &installed {
        unclamped_in(shader.file, text, shader.clamped, &mut unclamped);
    }
    let listed = |found: Vec<String>| {
        let detail = if found.is_empty() {
            format!("none in {} shaders", shaders.len())
        } else {
            found.join("; ")
        };
        check(found.is_empty(), detail)
    };
    let spare: Vec<String> = shaders
        .iter()
        .filter_map(|&(file, source)| {
            let found = main_shader::spare_slots_in(file, source);
            (!found.is_empty()).then(|| format!("{file} names {}", found.join(", ")))
        })
        .collect();
    vec![
        (
            "every index read from a buffer is clamped to its list",
            listed(unclamped),
        ),
        (
            "every loop whose count is read from a buffer is clamped",
            listed(unclamped_loops_in(shaders.iter().copied())),
        ),
        (
            "every shader is a listed WESL file",
            listed(unlisted_system_shaders()),
        ),
        (
            "no shader names a spare slot of the look-dev build",
            listed(spare),
        ),
        (
            "the perf server reads a built-in shader back from its folder",
            perf_server_reads_back(),
        ),
        (
            "the check at compile time finds a spare slot, and only there",
            check(
                names_spare_slot("import kjk::lookdev;")
                    && names_spare_slot("@if(LOOKDEV_WET)")
                    && names_spare_slot("lookdev_values.x")
                    && !names_spare_slot("let wet = params.wet;")
                    && !names_spare_slot(""),
                "kjk::lookdev, LOOKDEV_ and lookdev_values found, a plain text and an empty one not".into(),
            ),
        ),
    ]
}

/// The probes of the shaders' source (`kjk sim probes`, group "shader
/// bounds").
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;
    let listed = |found: Vec<String>| {
        let detail = if found.is_empty() {
            "none".to_string()
        } else {
            found.join("; ")
        };
        check(found.is_empty(), detail)
    };
    vec![
        (
            "every index read from a buffer is clamped to its list",
            listed(unclamped_reads()),
        ),
        (
            "every loop whose count is read from a buffer is clamped",
            listed(unclamped_loops()),
        ),
        (
            "the shaders' list lengths are the CPU's",
            listed(mismatched_lengths()),
        ),
        (
            "every shader is a listed WESL file",
            listed(unconverted_shaders()),
        ),
        (
            "no shader names a spare slot of the look-dev build",
            listed(spare_slots_named()),
        ),
    ]
}
