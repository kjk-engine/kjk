//! `kjk detail-bake <module> --lights <file>`: an area's lightmaps baked
//! anew from the game's fitted lights, at `SCALE` times their stored size
//! (`docs/LIGHTING-PLAN.md`, steps 10 and 10b). It opens no window. The
//! file of lights is one that `KJK_FITTED_DUMP` wrote. The graphics card
//! bakes the lights with their shadows and their bounced light
//! (`gpu::bake_lights`). The bake writes set `a`, which mixes in the stored
//! lightmaps and is never shipped, and set `b`, the lamps alone, which the
//! lighting download ships. It writes one PNG for each lightmap into
//! `--out/<area>/a` and `--out/<area>/b`, and a text file. It stamps each
//! set with the fingerprint of the files it was made from
//! (`bake_fingerprint`). `tools/light-kinds/bake.sh` and
//! `tools/light-kinds/canon/canon.sh` run it.
//!
//! This file finds the texels and reads the lights on the CPU, and writes
//! the sets. A bake on the CPU alone and a detail bake without lights were
//! dropped on 24 November 2026 (`docs/LIGHTING-LOG.md`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use asset_odyssey::model::{MeshIr, multiply};
use asset_odyssey::module::{AreaIr, ModuleIr};
use asset_odyssey::texture::{Blending, Encoding, TextureFacts, TextureIr};
use bevy::math::{IVec3, Vec2, Vec3};
use fmt_odyssey::dxt;
use kjk_game::installs::{self, Install};
use kjk_game::level_data::LevelData;
use kjk_game::profile::LoadedProfile;
use vfs::resolver::Resolver;
use vfs::{Discovery, Game};

use crate::light_probes::Level;
use crate::modules::ResolverSource;
use crate::room_light_fit::{linear, parallel};
use crate::room_lights::{self, Owner, Placement, Reader};

mod gpu;
pub(crate) use gpu::{Day, GpuOptions, LevelKind, LevelsOf, Sun};

/// How many new texels lie along one stored texel's side.
const SCALE: usize = 4;
/// The most new texels to a stored texel's side, and the longest side of a
/// lightmap the bake writes, under `KJK_BAKE_TEXEL`.
const SCALE_MOST: usize = 32;
const SIDE_MOST: usize = 2048;

/// The new texels to a stored texel's side for a lightmap whose stored
/// texel covers `metres` of its surfaces, under `KJK_BAKE_TEXEL`: the
/// longest new texel it asks for, in metres. A coarse lightmap gets more,
/// so a lamp's pool keeps its shape. The floor of tar_m03aa has a stored
/// texel about 3 metres across, and a fire's pool showed as hard squares
/// (22 November 2026). Without the variable every lightmap takes `SCALE`.
fn scale_for(metres: f32, side: usize) -> usize {
    let Some(target) = std::env::var("KJK_BAKE_TEXEL").ok().and_then(|v| v.parse::<f32>().ok()) else {
        return SCALE;
    };
    let mut scale = SCALE;
    while scale < SCALE_MOST && metres / scale as f32 > target && side * scale * 2 <= SIDE_MOST {
        scale *= 2;
    }
    scale
}
/// The bytes of one new texel in the bake's buffers of light (`field_a` and
/// `field_b` in `gpu.rs`).
const FIELD_BYTES: usize = 16;
/// The bytes of one place in the bake's buffer of results, the largest
/// buffer it binds per place: four values of four floats. Each new texel
/// that a triangle claims is a place. Each triangle's middle, each probe's
/// six sides and each vertex of a lit placeable is a place too.
const PLACE_BYTES: usize = 64;

/// Lowers the scale of an area's largest lightmaps when its new texels do
/// not fit one buffer of the graphics card. `most` is the most bytes the
/// card binds of one buffer (`Gpu::binding_most`). `middles` is the number
/// of triangles, each of which adds a place at its middle. The scale of
/// every lightmap with the most new texels to a side is halved, again and
/// again, until the places fit one buffer. They fit when they would with a
/// place for each new texel. Else `claimed` counts the texels on a triangle,
/// which are the real places, and an eighth of the buffer stays free for the
/// grass, the probes and the placeables' vertices, which come later. On
/// danm14aa only 16.5 of 54.5 million texels lie on a triangle, so a card
/// that binds 2 GB keeps every scale. Lightmaps of one size
/// keep one scale, so the walls of a room are not sharper on one lightmap
/// than on the next. An area whose places fit keeps every scale, so no
/// other area's bake changes.
/// The K1 Community Patch gives room m44ad_01a 16 lightmaps, 15 of them
/// 1024 texels to a side. At `SCALE` they took 4.1 GB of new texels, and
/// the bake failed (23 November 2026). Halved once, they would still be 62
/// million texels, so they take one new texel to each stored texel.
fn fit_field(area: &str, maps: &mut [Stored], middles: usize, most: usize, mut claimed: impl FnMut(&[Stored]) -> usize) {
    let texels = |maps: &[Stored]| -> usize { (maps.iter()).map(|map| map.width * map.height * map.scale * map.scale).sum() };
    let mut fits = |maps: &[Stored]| {
        let bytes = |places: usize| (places + middles).saturating_mul(PLACE_BYTES);
        bytes(texels(maps)) <= most
            || (texels(maps).saturating_mul(FIELD_BYTES) <= most && bytes(claimed(maps)) <= most - most / 8)
    };
    let before = texels(maps);
    if fits(maps) {
        return;
    }
    let side = |map: &Stored| map.width.max(map.height) * map.scale;
    while !fits(maps) {
        let Some(longest) = maps.iter().filter(|map| map.scale > 1).map(side).max() else {
            break;
        };
        for map in maps.iter_mut().filter(|map| map.scale > 1 && side(map) == longest) {
            map.scale /= 2;
        }
    }
    eprintln!(
        "{area}: the lightmaps' {before} new texels do not fit one buffer of the graphics card, so the largest lightmaps take fewer, {} in all",
        texels(maps)
    );
}

/// How many lightmaps have their texels claimed at a time (`texels`).
const CLAIMED_AT_ONCE: usize = 3;
/// How far outside its triangle (in new texels) a texel still belongs to
/// it. The sampler reads the four texels around a point, so a point on a
/// triangle's edge reads texels whose centres lie up to one texel outside.
const FOOTPRINT: f32 = 1.45;
/// How far a texel is lifted off its surface before its rays leave, and
/// how far a texel on a triangle's edge is moved in (metres).
const LIFT: f32 = 0.02;
const INWARD: f32 = 0.01;
/// How many rings of texels inside a wall take their neighbours' light.
const FILL_RINGS: usize = 24;

pub fn run(
    discovery: &Discovery,
    module: &str,
    game: Option<&str>,
    profile: Option<&LoadedProfile>,
    lights: &Path,
    options: &GpuOptions,
    out: &Path,
) -> ExitCode {
    let module = module.to_ascii_lowercase();
    let (_game, install) = match install_with(discovery, &module, game, profile) {
        Ok(found) => found,
        Err(error) => {
            eprintln!("detail-bake: {error}");
            return ExitCode::FAILURE;
        }
    };
    match bake_module(&install, &module, lights, options, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("detail-bake: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The default folder: `target/detail-bake` under the current folder.
pub fn default_out() -> PathBuf {
    PathBuf::from("target").join("detail-bake")
}

fn bake_module(
    install: &Install,
    module: &str,
    lights: &Path,
    options: &GpuOptions,
    out: &Path,
) -> Result<(), String> {
    let resolver = install.resolver(Some(module))?;
    let built =
        ModuleIr::build(module, &ResolverSource(&resolver)).map_err(|error| format!("{error:?}"))?;
    let mut reader = Reader::new(&resolver, module);
    bake_areas(
        (install, &resolver, &built, &mut reader),
        lights,
        options,
        out,
        None,
    )
}

/// Runs `kjk detail-bake --bake-settings`: prints `module`'s bake settings
/// as kjk Studio reads them (`studio_core::levels::module_entry`), one
/// setting a line (`BakeEntry::script_lines`). They come from the `[bake]`
/// table of the area's light file in the profile's mods, or else from the
/// module's entry in `bake_toml`. `tools/light-kinds/bake.sh` reads them.
/// Without a profile no install is opened, as there is no mod to read. An
/// area with a sky file takes its suns and its soft light from that file.
pub fn print_bake_settings(
    discovery: &Discovery,
    module: &str,
    (game, profile): (Option<&str>, Option<&LoadedProfile>),
    bake_toml: &Path,
) -> ExitCode {
    let module = module.to_ascii_lowercase();
    let mut sky_suns = None;
    let light_file = match profile {
        None => None,
        Some(profile) => match install_with(discovery, &module, game, Some(profile)) {
            Ok((_, install)) => {
                let area_data = kjk_game::area_data::AreaData::load(install.level_data(), &module);
                if let Some(why) = area_data.light_problem() {
                    eprintln!("detail-bake: the bake settings of {module} were not read, because the {why}");
                    return ExitCode::FAILURE;
                }
                if let Some(why) = area_data.sky_conflict() {
                    eprintln!("detail-bake: {why}");
                }
                sky_suns = area_data.sky().map(|sky| sky.bake_args());
                area_data.light_file().map(str::to_string)
            }
            Err(error) => {
                eprintln!("detail-bake: {error}");
                return ExitCode::FAILURE;
            }
        },
    };
    let bake_toml_text = match std::fs::read_to_string(bake_toml) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("detail-bake: {}: {error}", bake_toml.display());
            return ExitCode::FAILURE;
        }
    };
    let mut entry = studio_core::levels::module_entry(light_file.as_deref(), &bake_toml_text, &module);
    // A sky file owns the area's suns and its soft light.
    if let Some(suns) = sky_suns {
        entry.sun_args = suns;
    }
    match entry.script_lines() {
        Ok(lines) => {
            let source = match light_file
                .as_deref()
                .and_then(studio_core::levels::light_file_entry)
            {
                Some(_) => "the light file",
                None => "bake.toml",
            };
            outln!("source\t{source}\n{}", lines.trim_end());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("detail-bake: the bake settings of {module}: {error}");
            ExitCode::FAILURE
        }
    }
}

/// A map by places in the area, which the bake only looks up: its hasher is
/// much faster than the standard one's, and the lookups are the same.
type FastMap<K, V> = bevy::platform::collections::HashMap<K, V>;

/// Runs `kjk detail-bake --serve`: a bake that stays open for its module,
/// so that each bake after the first reuses what did not change
/// (`gpu::Kept`). It reads one request a line on its input and answers each
/// with one line (`studio_core::bake_serve`). The options are those of the
/// command line. It writes that it is ready first, and ends at the end of
/// its input or at a request to quit.
///
/// Each request bakes what a bake of its own would bake. Before a request
/// the bake reads the print of what it was opened from (`OpenedFrom`): the
/// profile's file, `profile_path`, and every file of the profile's mods.
/// When the print changed, such as after kjk Studio saved a moved panel, it
/// opens the install, the module and its mods again (`open_settled`), and
/// keeps nothing. It keeps nothing after a request that failed either, so a
/// lost graphics card is opened again for the next request.
pub fn serve(
    discovery: &Discovery,
    module: &str,
    (game, profile_path): (Option<&str>, Option<&Path>),
    options: &GpuOptions,
) -> ExitCode {
    use std::io::{BufRead as _, Write as _};
    use studio_core::bake_serve::{Answer, Request, RequestLevels};
    let module = module.to_ascii_lowercase();
    let answer = |answer: Answer| {
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(answer.line().as_bytes());
        let _ = out.flush();
    };
    let mut lines = std::io::stdin().lock().lines();
    let mut print = OpenedFrom::default();
    let mut mods = None;
    // A request read before the bake found that it must open again.
    let mut pending: Option<Request> = None;
    let mut ready = false;
    // The numbers of the last `Request::Suns`, and the suns they give in
    // place of the options'.
    let mut suns: Option<(String, Option<gpu::Sun>)> = None;
    'open: loop {
        let opened = open_settled((&mut print, &mut mods), profile_path, || {
            let opened = open_module(discovery, &module, (game, profile_path))?;
            let mods = opened.0.level_data().mods.clone();
            Ok((opened, mods))
        });
        let ((install, resolver, built), seen) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                answer(Answer::Failed(error));
                return ExitCode::FAILURE;
            }
        };
        let mut reader = Reader::new(&resolver, &module);
        let mut kept: Vec<gpu::Kept> = built.areas.iter().map(|_| gpu::Kept::default()).collect();
        if !ready {
            answer(Answer::Ready);
            ready = true;
        }
        loop {
            let request = match pending.take() {
                Some(request) => request,
                None => {
                    let Some(Ok(line)) = lines.next() else {
                        return ExitCode::SUCCESS;
                    };
                    match Request::parse(&line) {
                        Ok(Request::Quit) => return ExitCode::SUCCESS,
                        Ok(Request::Suns(numbers)) => {
                            if (suns.as_ref()).is_none_or(|(held, _)| *held != numbers) {
                                let read = options.sun.and_then(|sun| sun.with_lights(&numbers));
                                suns = Some((numbers, read));
                                kept.iter_mut().for_each(gpu::Kept::drop_sun);
                            }
                            continue;
                        }
                        Ok(request) => {
                            let now = print.of(profile_path, &install.level_data().mods);
                            if let Some(changed) = first_changed(&seen, &now) {
                                outln!(
                                    "detail-bake: {} changed, so the module is opened again",
                                    changed.display()
                                );
                                pending = Some(request);
                                continue 'open;
                            }
                            request
                        }
                        Err(error) => {
                            answer(Answer::Failed(error));
                            continue;
                        }
                    }
                }
            };
            let (lights, out, levels) = match request {
                Request::Quit => return ExitCode::SUCCESS,
                Request::Suns(_) => continue,
                Request::Bake {
                    lights,
                    out,
                    levels,
                } => (lights, out, levels),
            };
            let started = std::time::Instant::now();
            let mut asked = options.clone();
            if let Some((numbers, read)) = &suns {
                let Some(read) = read else {
                    answer(Answer::Failed(format!(
                        "these are not the numbers of suns: {numbers}"
                    )));
                    continue;
                };
                asked.sun = Some(*read);
            }
            // The day's file may have changed since the last request.
            match asked.day.as_ref().map(Day::again).transpose() {
                Ok(day) => asked.day = day,
                Err(error) => {
                    answer(Answer::Failed(error));
                    continue;
                }
            }
            match levels {
                RequestLevels::FromOptions => {}
                RequestLevels::File(file) => asked.levels = Some(file),
                RequestLevels::WorkOutInto(file) => match asked.levels_of.as_mut() {
                    Some(levels_of) => levels_of.out = Some(file),
                    None => {
                        answer(Answer::Failed(
                            "the request asks for worked-out levels, and the bake was started without --levels-of".into(),
                        ));
                        continue;
                    }
                },
            }
            if asked.levels.is_some() && asked.levels_of.is_some() {
                answer(Answer::Failed(
                    "the request gives a levels file, and the bake was started with --levels-of"
                        .into(),
                ));
                continue;
            }
            let result = bake_areas(
                (&install, &resolver, &built, &mut reader),
                &lights,
                &asked,
                &out,
                Some(&mut kept),
            );
            match result {
                Ok(()) => answer(Answer::Baked(started.elapsed().as_secs_f64())),
                Err(error) => {
                    answer(Answer::Failed(error));
                    // A failed bake may leave its graphics card lost or its
                    // kept parts half made, so the next request starts
                    // afresh, as a bake of its own does.
                    kept = built.areas.iter().map(|_| gpu::Kept::default()).collect();
                }
            }
        }
    }
}

/// The digest of each file that a bake was opened from, by its path.
type Print = BTreeMap<PathBuf, blake3::Hash>;

/// How many times in a row `open_settled` opens a module whose files change
/// while it opens, before it gives up.
const OPENINGS_MOST: usize = 5;

/// Opens a module with `open`, which also returns the profile's mods, and
/// prints the files it was opened from (`OpenedFrom`). A file that is saved
/// while the module opens may have been read before the save or after it.
/// The files are therefore printed before and after the opening, and the
/// module is opened again until both prints are the same. `mods` are the
/// profile's mods at the last opening, or `None` before the first.
fn open_settled<T>(
    (print, mods): (&mut OpenedFrom, &mut Option<Vec<record::ModSource>>),
    profile_path: Option<&Path>,
    mut open: impl FnMut() -> Result<(T, Vec<record::ModSource>), String>,
) -> Result<(T, Print), String> {
    let mut known = match mods.take() {
        Some(mods) => mods,
        None => profile_mods(profile_path)?,
    };
    let mut changed = PathBuf::new();
    for _ in 0..OPENINGS_MOST {
        let before = print.of(profile_path, &known);
        let opened = open().map(|(opened, mods)| {
            known = mods;
            opened
        });
        let after = print.of(profile_path, &known);
        match first_changed(&before, &after) {
            Some(file) => changed = file.to_path_buf(),
            None => {
                *mods = Some(known);
                return opened.map(|opened| (opened, after));
            }
        }
    }
    Err(format!(
        "{} and the other files of the profile's mods changed each time the module was opened, {OPENINGS_MOST} times in a row",
        changed.display()
    ))
}

/// The profile at `path`, or `None` without a path.
fn read_profile(path: Option<&Path>) -> Result<Option<LoadedProfile>, String> {
    path.map(|path| {
        LoadedProfile::from_file(path)
            .map_err(|error| format!("the profile {}: {error}", path.display()))
    })
    .transpose()
}

/// The mods of the profile at `path`, in load order, as the install opened
/// with it lists them (`LevelData::mods`).
fn profile_mods(path: Option<&Path>) -> Result<Vec<record::ModSource>, String> {
    let Some(loaded) = read_profile(path)? else {
        return Ok(Vec::new());
    };
    (loaded.solved_mods.iter())
        .map(|solved| loaded.sources.get(&solved.root))
        .collect()
}

/// The install of `module`, its resolver and the module, as a bake of its
/// own opens them, with the profile read from `profile_path`.
fn open_module(
    discovery: &Discovery,
    module: &str,
    (game, profile_path): (Option<&str>, Option<&Path>),
) -> Result<(Arc<Install>, Resolver, ModuleIr), String> {
    let profile = read_profile(profile_path)?;
    let (_game, install) = install_with(discovery, module, game, profile.as_ref())?;
    let resolver = install.resolver(Some(module))?;
    let built = ModuleIr::build(module, &ResolverSource(&resolver))
        .map_err(|error| format!("{error:?}"))?;
    Ok((install, resolver, built))
}

/// The print of what a bake that stays open was opened from, besides the
/// game's own files: the profile's file and each file of the profile's
/// mods, by their bytes. kjk Studio writes every file of its project when it
/// saves, so a file's time alone would change at each bake. A file is read
/// again when its revision (`FileStamp`) changed, or when it was last read
/// within `SETTLED` of a change. An area file is printed without its placed
/// lights, which come with each request's dump of the lights. Files and
/// folders whose names start with a dot, such as kjk Studio's own
/// `.kjk-studio`, are left out. So are the kept bakes in a mod's `bakes/`,
/// which a bake never reads.
#[derive(Default)]
struct OpenedFrom {
    known: HashMap<PathBuf, KnownFile>,
}

/// A file as `OpenedFrom` last read it.
#[derive(Clone, Copy)]
struct KnownFile {
    stamp: FileStamp,
    /// Whether the file had not changed for `SETTLED` when it was read.
    settled: bool,
    digest: Option<blake3::Hash>,
}

/// How long a file must have been left alone before its digest is used again
/// for the same `FileStamp`. Some file systems store times in steps of two
/// seconds, so two saves in one step can have the same stamp.
const SETTLED: std::time::Duration = std::time::Duration::from_secs(3);

/// What tells that a file changed without reading it: its size, its time of
/// change, and on Unix its inode and the time its entry last changed. A tool
/// that writes a file and then sets its time of change back still changes
/// the entry's time.
#[derive(Clone, Copy, PartialEq)]
struct FileStamp {
    size: u64,
    modified: Option<std::time::SystemTime>,
    entry: (u64, i64, i64),
}

impl FileStamp {
    fn of(meta: Option<&std::fs::Metadata>) -> FileStamp {
        #[cfg(unix)]
        let entry = meta.map_or((0, 0, 0), |meta| {
            use std::os::unix::fs::MetadataExt as _;
            (meta.ino(), meta.ctime(), meta.ctime_nsec())
        });
        #[cfg(not(unix))]
        let entry = (0, 0, 0);
        FileStamp {
            size: meta.map_or(0, std::fs::Metadata::len),
            modified: meta.and_then(|meta| meta.modified().ok()),
            entry,
        }
    }

    /// Whether the file had not changed for `SETTLED` at `now`.
    fn settled(&self, now: std::time::SystemTime) -> bool {
        let (_, seconds, nanoseconds) = self.entry;
        let entry = std::time::UNIX_EPOCH
            + std::time::Duration::new(seconds.max(0) as u64, nanoseconds.max(0) as u32);
        (self.modified)
            .and_then(|modified| now.duration_since(modified.max(entry)).ok())
            .is_some_and(|age| age >= SETTLED)
    }
}

impl OpenedFrom {
    /// The digest of each file of the profile at `profile` and of the mods
    /// `mods` now, by its path. An area file that holds nothing the bake
    /// reads counts as no file. A mod's `mod.toml` is compared without its
    /// capabilities (`studio_core::bake_print::manifest_print`).
    fn of(&mut self, profile: Option<&Path>, mods: &[record::ModSource]) -> Print {
        let mut files: Vec<PathBuf> = profile.map(Path::to_path_buf).into_iter().collect();
        let mut manifests: Vec<PathBuf> = Vec::new();
        let mut area_folders: Vec<PathBuf> = Vec::new();
        for source in mods {
            match source {
                record::ModSource::Dir(root) => {
                    files_under(root, 0, &mut files);
                    manifests.push(root.join("mod.toml"));
                    area_folders.push(root.join("areas"));
                }
                record::ModSource::Archive(archive) => {
                    files.extend(archive.source_path().map(Path::to_path_buf));
                }
            }
        }
        let mut known = HashMap::new();
        let mut digests = BTreeMap::new();
        let is_area_file = |file: &Path| {
            file.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
                && file.parent().is_some_and(|folder| area_folders.iter().any(|areas| areas == folder))
        };
        // The sky files hold the suns, which come with each request
        // (`Request::Suns`), so a moved sun opens nothing again.
        files.retain(|file| {
            !file.parent().is_some_and(|folder| {
                folder.ends_with("sky") && area_folders.iter().any(|areas| areas.with_file_name("sky") == folder)
            })
        });
        for file in files {
            let now = std::time::SystemTime::now();
            let stamp = FileStamp::of(std::fs::metadata(&file).ok().as_ref());
            let known_file = (self.known.get(&file)).filter(|known| known.settled && known.stamp == stamp);
            let digest = match known_file {
                Some(known) => known.digest,
                None => match std::fs::read(&file) {
                    Ok(bytes) if manifests.contains(&file) => {
                        let text = String::from_utf8_lossy(&bytes);
                        match studio_core::bake_print::manifest_print(&text) {
                            Some(print) => Some(blake3::hash(print.as_bytes())),
                            None => Some(blake3::hash(&bytes)),
                        }
                    }
                    Ok(bytes) if is_area_file(&file) => {
                        let text = String::from_utf8_lossy(&bytes);
                        match studio_core::bake_print::area_file_print(&text) {
                            Some(print) if print.is_empty() => None,
                            Some(print) => Some(blake3::hash(print.as_bytes())),
                            None => Some(blake3::hash(&bytes)),
                        }
                    }
                    Ok(bytes) => Some(blake3::hash(&bytes)),
                    Err(_) => Some(blake3::hash(b"a file that does not read")),
                },
            };
            if let Some(digest) = digest {
                digests.insert(file.clone(), digest);
            }
            let settled = stamp.settled(now);
            known.insert(file, KnownFile { stamp, settled, digest });
        }
        self.known = known;
        digests
    }
}

/// The first file whose digest differs between `before` and `now`, or that
/// only one of them has (`OpenedFrom::of`).
fn first_changed<'a>(before: &'a Print, now: &'a Print) -> Option<&'a Path> {
    let gone = before.iter().find(|(file, digest)| now.get(*file) != Some(*digest));
    let new = now.keys().find(|file| !before.contains_key(*file));
    gone.map(|(file, _)| file.as_path()).or(new.map(PathBuf::as_path))
}

/// Every file under the folder `folder` of a mod, into `files`, but for those
/// whose names start with a dot and those in the `bakes` folder of the mod's
/// root, where `depth` is 0. It goes at most 16 folders deep.
fn files_under(folder: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let kept_bakes = depth == 0 && name.eq_ignore_ascii_case("bakes");
        if kept_bakes || name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            if depth < 16 {
                files_under(&path, depth + 1, files);
            }
        } else {
            files.push(path);
        }
    }
}

/// Bakes each area of the module `built` from the lights in `lights` into
/// `out`, reusing what `kept` holds for each area. Without `kept`, as in a
/// bake of its own, each area keeps nothing, and what it made is let go
/// before the next area is baked.
fn bake_areas(
    (install, resolver, built, reader): (&Install, &Resolver, &ModuleIr, &mut Reader),
    lights: &Path,
    options: &GpuOptions,
    out: &Path,
    mut kept: Option<&mut [gpu::Kept]>,
) -> Result<(), String> {
    // A light that reaches farther than `FAR_LIGHT` is no lamp of a room.
    let (far, fitted): (Vec<Fitted>, Vec<Fitted>) =
        read_fitted(lights)?.into_iter().partition(|light| light.radius > FAR_LIGHT);
    set_switched(read_switched(lights)?);
    // Each area adds its rooms' levels to the levels file (`gpu::bake_lights`).
    if let Some(path) = options
        .levels_of
        .as_ref()
        .and_then(|levels_of| levels_of.out.as_ref())
        && path.exists()
    {
        std::fs::remove_file(path).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    for (number, area) in built.areas.iter().enumerate() {
        let folder = out.join(&area.resref);
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("{}: {error}", folder.display()))?;
        let mut own = gpu::Kept::default();
        let kept = match kept.as_deref_mut().and_then(|kept| kept.get_mut(number)) {
            Some(kept) => kept,
            None => &mut own,
        };
        let report = gpu::bake_lights(
            (reader, resolver, install.level_data()),
            (&built.name, area),
            (&fitted, &far),
            options,
            &folder,
            kept,
        )?;
        let current = kept.current.clone();
        drop(own);
        outln!("{report}");
        std::fs::write(folder.join("detail-bake.txt"), &report)
            .map_err(|error| format!("{}: {error}", folder.display()))?;
        // Each set the bake wrote gets the fingerprint of the files it was
        // made from, so that the game shows it only over those files. Each
        // set's exact lines name the lightmaps of its own PNGs. A bake of
        // set `b` alone leaves an older set `a` in the same folder as it
        // was, with its own fingerprint (`--stamp` stamps it again).
        let current = current.as_deref().ok_or("the bake kept no fingerprint of its files")?;
        let written = match options.b_only {
            true => vec![folder.join("b")],
            false => vec![folder.clone(), folder.join("a"), folder.join("b")],
        };
        for set in written {
            if holds_lightmaps(&set) {
                stamp_set(&set, current)?;
            }
        }
        outln!("wrote into {}", folder.display());
    }
    // A module none of whose rooms has a level to work out fails, as the
    // measuring run of `tools/light-kinds/rebake.sh` does.
    if let Some(levels_of) = &options.levels_of
        && let Some(path) = &levels_of.out
    {
        let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
        if !text.lines().any(|line| !line.starts_with('#') && !line.trim().is_empty()) {
            return Err(format!(
                "no room of {} has a {} level, so the bake has no level to aim at",
                built.name, levels_of.of
            ));
        }
    }
    Ok(())
}

/// Writes into the set `set` its fingerprint over the files `current`,
/// with the exact lines of its own PNGs. Names the PNGs that no room mesh
/// draws, such as a lightmap baked only for the grass under a walkmesh.
fn stamp_set(set: &Path, current: &kjk_game::bake_fingerprint::Current) -> Result<(), String> {
    let pngs = kjk_game::bake_fingerprint::set_lightmaps(set);
    let (print, undrawn) = kjk_game::bake_fingerprint::stamp(current, &pngs);
    if !undrawn.is_empty() {
        outln!(
            "{}: no room mesh draws these lightmaps, so they are stamped as drawn by no triangles: {}",
            set.display(),
            undrawn.join(", ")
        );
    }
    kjk_game::bake_fingerprint::write(set, &print)
}

/// Whether folder `set` holds a PNG or `.klm` lightmap (excluding `.dir.png`
/// directional companion maps), as a baked set does.
fn holds_lightmaps(set: &Path) -> bool {
    std::fs::read_dir(set).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                return false;
            };
            let lower = name.to_ascii_lowercase();
            !lower.ends_with(".dir.png") && (lower.ends_with(".png") || lower.ends_with(".klm"))
        })
    })
}

/// The install of `game` (or of either KOTOR game) that has module
/// `module`, opened through `installs::open_with_profile` when `profile`
/// matches `game`.
pub(crate) fn install_with(
    discovery: &Discovery,
    module: &str,
    game: Option<&str>,
    profile: Option<&LoadedProfile>,
) -> Result<(Game, Arc<Install>), String> {
    let games = match game {
        None => match profile {
            Some(loaded) if loaded.profile.game != Game::JediAcademy => vec![loaded.profile.game],
            _ => vec![Game::Kotor1, Game::Kotor2],
        },
        Some(key) => match Game::from_key(key).filter(|game| *game != Game::JediAcademy) {
            Some(game) => vec![game],
            None => return Err("use k1 or tsl".to_string()),
        },
    };
    for game in games {
        if discovery.get(game).is_none() {
            continue;
        }
        let install = match profile.filter(|loaded| loaded.profile.game == game) {
            Some(loaded) => installs::open_with_profile(discovery, game, loaded, None)?,
            None => installs::open(discovery, game)?,
        };
        let modules = install.base()?.all_modules();
        if modules.iter().any(|name| name.eq_ignore_ascii_case(module)) {
            return Ok((game, install));
        }
    }
    Err(format!("no install found has module {module}"))
}

/// `kjk detail-bake <module> --fingerprint` and `--stamp <set>`: prints the
/// fingerprint of each of the module's areas in the files the game reads
/// now (`kjk_game::bake_fingerprint`). With `stamp` it also writes it into
/// that set of lightmaps baked earlier. The set is taken to be of the
/// module's only area, or of the area that its folder or the folder above
/// it is named after.
pub fn fingerprint(
    discovery: &Discovery,
    module: &str,
    game: Option<&str>,
    profile: Option<&LoadedProfile>,
    stamp: Option<&Path>,
) -> ExitCode {
    match print_or_stamp(discovery, &module.to_ascii_lowercase(), game, profile, stamp) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("detail-bake: {error}");
            ExitCode::FAILURE
        }
    }
}

fn print_or_stamp(
    discovery: &Discovery,
    module: &str,
    game: Option<&str>,
    profile: Option<&LoadedProfile>,
    stamp: Option<&Path>,
) -> Result<(), String> {
    let (_game, install) = install_with(discovery, module, game, profile)?;
    let resolver = install.resolver(Some(module))?;
    let built = ModuleIr::build(module, &ResolverSource(&resolver))
        .map_err(|error| format!("{error:?}"))?;
    let area_data = kjk_game::area_data::AreaData::load(install.level_data(), module);
    let prints: Vec<kjk_game::bake_fingerprint::Current> = (built.areas.iter())
        .map(|area| kjk_game::bake_fingerprint::current_drawn(&resolver, area, &area_data))
        .collect();
    for kjk_game::bake_fingerprint::Current { print, .. } in &prints {
        outln!(
            "area {} format {} rooms {} placeables {}",
            print.area,
            print.format,
            print.rooms,
            print.placeables
        );
    }
    let Some(set) = stamp else {
        return Ok(());
    };
    if !holds_lightmaps(set) {
        return Err(format!("{} holds no baked lightmaps", set.display()));
    }
    let named = |path: Option<&Path>| {
        let name = path?.file_name()?.to_str()?.to_ascii_lowercase();
        prints.iter().find(|current| current.print.area == name)
    };
    let print = match prints.as_slice() {
        [only] => only,
        _ => named(Some(set))
            .or_else(|| named(set.parent()))
            .ok_or_else(|| format!("{} is not named after one of the module's areas", set.display()))?,
    };
    stamp_set(set, print)?;
    outln!("wrote {}", set.join(kjk_game::bake_fingerprint::FILE).display());
    Ok(())
}

// ---------------------------------------------------------------------------
// The stored lightmaps.

/// A lightmap as stored: its colours and its alpha from 0 to 1, rows in
/// stored order.
#[derive(Clone)]
struct Stored {
    name: String,
    width: usize,
    height: usize,
    texels: Vec<[u8; 4]>,
    /// The colour of every texel of a lightmap that has no stored picture,
    /// whose `texels` is empty.
    flat: Option<[f32; 4]>,
    clamp: bool,
    /// How many new texels the bake writes to each side of a stored texel
    /// (`SCALE`, or more under `KJK_BAKE_TEXEL`).
    scale: usize,
    /// The lightmap of a mod prop or panel (`texels`): the room it stands in,
    /// whose level it takes, and its line of `props.txt`
    /// (`project_props::baked_line`). `None` for a room's.
    prop: Option<PropMap>,
    /// The room a new lightmap of a room's replacement belongs to
    /// (`new_lightmaps`), whose level it takes. Its name, such as
    /// `m18aa_01a_tr`, need not start with the room's. `None` for a
    /// lightmap of the game files, whose room its name gives
    /// (`room_of_name`).
    room: Option<String>,
    /// The manifest entry for a synthesized unlit room lightmap
    /// (`asset_odyssey::unlit_lightmap`). `None` for vanilla, replacement, and
    /// prop lightmaps.
    unlit_room: Option<UnlitMap>,
}

/// What the bake knows of a synthesized unlit room lightmap (`Stored::unlit_room`).
#[derive(Clone)]
struct UnlitMap {
    entry: asset_odyssey::unlit_lightmap::ManifestEntry,
}

impl Stored {
    /// Whether this lightmap has no vanilla stored lightmap in the game's
    /// files: a mod prop's lightmap or a synthesized unlit room lightmap.
    fn has_no_stored(&self) -> bool {
        self.prop.is_some() || self.unlit_room.is_some()
    }
}

/// What the bake knows of a prop's lightmap (`Stored::prop`).
#[derive(Clone)]
struct PropMap {
    /// The room the prop stands in, as `room_of_name` names it.
    room: String,
    line: String,
}

/// The room a room's lightmap named `name` belongs to: its name before `_lm`.
fn room_of_name(name: &str) -> String {
    match name.rfind("_lm") {
        Some(at) => name[..at].to_string(),
        None => name.to_string(),
    }
}

impl Stored {
    /// The value at `uv`, read between the four nearest texels as the GPU's
    /// sampler reads it.
    fn sample(&self, uv: Vec2) -> [f32; 4] {
        if let Some(flat) = self.flat {
            return flat;
        }
        let x = uv.x * self.width as f32 - 0.5;
        let y = uv.y * self.height as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let texel = |tx: i64, ty: i64| {
            let (w, h) = (self.width as i64, self.height as i64);
            let (tx, ty) = if self.clamp {
                (tx.clamp(0, w - 1), ty.clamp(0, h - 1))
            } else {
                (tx.rem_euclid(w), ty.rem_euclid(h))
            };
            self.texels[(ty * w + tx) as usize].map(|v| f32::from(v) / 255.0)
        };
        let (x0, y0) = (x0 as i64, y0 as i64);
        let (a, b, c, d) = (
            texel(x0, y0),
            texel(x0 + 1, y0),
            texel(x0, y0 + 1),
            texel(x0 + 1, y0 + 1),
        );
        std::array::from_fn(|k| {
            let top = a[k] + (b[k] - a[k]) * fx;
            let bottom = c[k] + (d[k] - c[k]) * fx;
            top + (bottom - top) * fy
        })
    }
}

fn read_stored(resolver: &Resolver, name: &str) -> Option<Stored> {
    let texture = TextureIr::from_texture(&resolver.texture(name)?, None)?;
    let (width, height) = (texture.width as usize, texture.height as usize);
    let data = texture.mips.first()?;
    let rgba = match texture.encoding {
        Encoding::Rgba8 => (data.len() >= width * height * 4).then(|| data.clone())?,
        Encoding::Rgba16Float => asset_odyssey::lightmap::decode_rgba16f(data, width, height)?,
        Encoding::Bc1 | Encoding::Bc1Holes => dxt::decode(data, width, height, false)?,
        Encoding::Bc3 => dxt::decode(data, width, height, true)?,
    };
    let texels: Vec<[u8; 4]> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .take(width * height)
        .copied()
        .collect();
    (texels.len() == width * height && width > 0 && height > 0).then_some(Stored {
        name: name.to_ascii_lowercase(),
        width,
        height,
        texels,
        flat: None,
        clamp: texture.facts.clamp,
        scale: SCALE,
        prop: None,
        room: None,
        unlit_room: None,
    })
}

/// The mean colour of a prop's texture in linear light, from a small mip level
/// (matching `albedo`), weighted by alpha so transparent pixels do not skew
/// bounce light, and its effective occlusion coverage (`effective_coverage`,
/// finding 12).
fn texture_mean(texture: &TextureIr) -> Option<(Vec3, f32)> {
    let size = |level: usize| {
        (
            (texture.width as usize >> level).max(1),
            (texture.height as usize >> level).max(1),
        )
    };
    let level = (0..texture.mips.len())
        .find(|&level| size(level).0.max(size(level).1) <= 16)
        .or(texture.mips.len().checked_sub(1))?;
    let (width, height) = size(level);
    let data = &texture.mips[level];
    let rgba = match texture.encoding {
        Encoding::Rgba8 => (data.len() >= width * height * 4).then(|| data.clone())?,
        Encoding::Rgba16Float => asset_odyssey::lightmap::decode_rgba16f(data, width, height)?,
        Encoding::Bc1 | Encoding::Bc1Holes => dxt::decode(data, width, height, false)?,
        Encoding::Bc3 => dxt::decode(data, width, height, true)?,
    };
    let texels: &[[u8; 4]] = &rgba.as_chunks::<4>().0[..(width * height).min(rgba.len() / 4)];
    if texels.is_empty() {
        return None;
    }
    let mut weighted = Vec3::ZERO;
    let mut plain = Vec3::ZERO;
    let mut alpha_sum = 0.0f32;
    for &[r, g, b, a] in texels {
        let colour = Vec3::new(
            linear(f32::from(r) / 255.0),
            linear(f32::from(g) / 255.0),
            linear(f32::from(b) / 255.0),
        );
        let alpha = f32::from(a) / 255.0;
        weighted += colour * alpha;
        plain += colour;
        alpha_sum += alpha;
    }
    let count = texels.len() as f32;
    let alpha_is_opacity =
        texture.facts.alpha && texture.facts.envmap.is_none() && texture.facts.bumpmap.is_none();
    let colour = if alpha_is_opacity && alpha_sum > 1e-6 {
        weighted / alpha_sum
    } else {
        plain / count
    };
    let coverage = effective_coverage(&texture.facts, alpha_sum / count);
    Some((colour, coverage))
}

/// The stored texels a new lightmap of a room's replacement stands on
/// (`kjk_game::replacement::new_lightmaps`), by name: the light its mesh
/// showed before, everywhere. That is the mean of the lightmap of the mesh
/// it takes the place of, when that mesh had one, such as a tree's trunk,
/// else the mesh's own glow. Its size gives one stored texel to about
/// `NEW_TEXEL_M` of its surfaces, as its meshes spread over it, or to
/// `TRUNK_TEXEL_M` when it holds a generated trunk
/// (`kjk_game::replacement::generated_trunks`).
fn new_lightmaps(
    resolver: &Resolver,
    objects: &[room_lights::Object],
    drawn: &[Option<std::sync::Arc<Vec<MeshIr>>>],
    trunks: &[Option<std::sync::Arc<Vec<Option<kjk_game::replacement::Trunk>>>>],
) -> HashMap<String, Stored> {
    let mut out = HashMap::new();
    for ((object, drawn), trunks) in objects.iter().zip(drawn).zip(trunks) {
        let Some(drawn) = drawn else {
            continue;
        };
        // The room, as the first lightmap it is drawn with names it, as
        // `texels` names it for the room's placeables.
        let room = (drawn.iter())
            .filter(|mesh| mesh.skin.is_none() && mesh.uv2.len() == mesh.positions.len())
            .find_map(|mesh| mesh.lightmap.as_deref())
            .map_or_else(
                || object.model.ir.name.to_ascii_lowercase(),
                |name| room_of_name(&name.to_ascii_lowercase()),
            );
        for new in kjk_game::replacement::new_lightmaps(&object.model.ir, drawn) {
            let (mut world, mut uv) = (0.0f32, 0.0f32);
            let mut holds_trunk = false;
            for (index, mesh) in (drawn.iter().enumerate())
                .filter(|(_, mesh)| mesh.lightmap.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(&new.name)))
            {
                holds_trunk |= trunks.as_deref().is_some_and(|trunks| trunks.get(index).is_some_and(Option::is_some));
                for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
                    let p = |i: u32| mesh.positions.get(i as usize).map(|p| Vec3::from_array(*p));
                    let t = |i: u32| mesh.uv2.get(i as usize).map(|t| Vec2::from_array(*t));
                    let (Some(pa), Some(pb), Some(pc), Some(ta), Some(tb), Some(tc)) = (p(a), p(b), p(c), t(a), t(b), t(c)) else {
                        continue;
                    };
                    world += (pb - pa).cross(pc - pa).length();
                    uv += ((tb - ta).perp_dot(tc - ta)).abs();
                }
            }
            let metres = if uv > 0.0 { (world / uv).sqrt() } else { 0.0 };
            let texel = if holds_trunk {
                TRUNK_TEXEL_M
            } else {
                NEW_TEXEL_M
            };
            let side = ((metres / texel).ceil() as usize)
                .next_power_of_two()
                .clamp(NEW_SIDE_LEAST, NEW_SIDE_MOST);
            let stood_for = (new.stands_for.as_deref())
                .and_then(|name| TextureIr::from_texture(&resolver.texture(name)?, None));
            let [r, g, b] = new.fallback(stood_for.as_ref());
            out.entry(new.name.clone()).or_insert(Stored {
                name: new.name,
                width: side,
                height: side,
                texels: Vec::new(),
                flat: Some([r, g, b, 1.0]),
                clamp: true,
                scale: SCALE,
                prop: None,
                room: Some(room.clone()),
                unlit_room: None,
            });
        }
    }
    out
}
const NEW_TEXEL_M: f32 = 1.0;
/// A stored texel of a lightmap that holds a generated trunk: 16 cm, so
/// that the bake's texels, `SCALE` to a side of it, are 4 cm and keep the
/// dark between the buttresses sharp.
const TRUNK_TEXEL_M: f32 = 0.16;

const NEW_SIDE_LEAST: usize = 32;
const NEW_SIDE_MOST: usize = 512;

/// Whether light passes a texture with `facts` everywhere, whatever its alpha
/// is. That is a texture the game adds to what lies behind it, and translucent
/// water (`wateralpha < 1.0`).
fn passes_light(facts: &TextureFacts) -> bool {
    facts.blending == Blending::Additive || facts.water_alpha.is_some_and(|a| a < 1.0)
}

/// Whether the alpha of a texture with `facts` says how much it covers. As in
/// `game_render::material`, a texture with an envmap or a bumpmap uses its
/// alpha as a reflectivity mask instead, so it is solid, and so is a texture
/// with no alpha.
fn alpha_covers(facts: &TextureFacts) -> bool {
    facts.alpha && facts.envmap.is_none() && facts.bumpmap.is_none()
}

/// How opaque a texture with `facts` is for lightmap occlusion, given the raw
/// mean alpha of its mip (`0.0..=1.0`). It is 0 for a texture that light
/// passes (`passes_light`) and for a decal, the mean alpha where the alpha
/// says how much the texture covers (`alpha_covers`), and 1 otherwise.
fn effective_coverage(facts: &TextureFacts, mean_alpha: f32) -> f32 {
    asset_odyssey::unlit_lightmap::effective_coverage(facts, mean_alpha)
}

/// Reads diffuse texture facts and effective opacity coverage with loose TXI
/// resolution, matching the runtime viewer.
fn diffuse_info_of(resolver: &Resolver, name: &str) -> Option<(TextureFacts, f32)> {
    let parsed = resolver.texture(name)?;
    let txi =
        fmt_odyssey::texture::texture_txi(Some(&parsed), |restype| resolver.read(name, restype));
    let texture = TextureIr::from_texture(&parsed, txi.as_ref())?;
    let coverage = asset_odyssey::unlit_lightmap::effective_coverage_of(&texture);
    Some((texture.facts, coverage))
}

/// Whether a pixel of alpha `alpha` stops light on a mesh with no lightmap
/// whose texture has `facts`. A decal is judged by its own alpha here. The
/// light panels of The Sith Lords are such meshes. Their textures are decals
/// with no alpha, the game draws them solid, and they stop light everywhere.
fn stops_light(facts: &TextureFacts, alpha: u8) -> bool {
    !passes_light(facts) && (!alpha_covers(facts) || alpha >= 128)
}

/// A texture's facts and the pixels of its largest level with at most
/// `side` pixels to a side: its width, its height and its RGBA bytes.
fn texture_level(resolver: &Resolver, name: &str, side: usize) -> Option<(TextureIr, usize, usize, Vec<u8>)> {
    let texture = TextureIr::from_texture(&resolver.texture(name)?, None)?;
    let size = |level: usize| {
        (
            (texture.width as usize >> level).max(1),
            (texture.height as usize >> level).max(1),
        )
    };
    let level = (0..texture.mips.len())
        .find(|&level| size(level).0.max(size(level).1) <= side)
        .or(texture.mips.len().checked_sub(1))?;
    let (width, height) = size(level);
    let data = &texture.mips[level];
    let rgba = match texture.encoding {
        Encoding::Rgba8 => (data.len() >= width * height * 4).then(|| data.clone())?,
        Encoding::Rgba16Float => asset_odyssey::lightmap::decode_rgba16f(data, width, height)?,
        Encoding::Bc1 | Encoding::Bc1Holes => dxt::decode(data, width, height, false)?,
        Encoding::Bc3 => dxt::decode(data, width, height, true)?,
    };
    Some((texture, width, height, rgba))
}

/// The mean colour of a texture in linear light, from a small level, and
/// its effective occlusion coverage (`effective_coverage`).
fn albedo(resolver: &Resolver, name: &str) -> Option<(Vec3, f32)> {
    let (texture, width, height, rgba) = texture_level(resolver, name, 16)?;
    let mut sum = Vec3::ZERO;
    let mut alpha = 0.0f32;
    let mut count = 0.0f32;
    for [r, g, b, a] in rgba.as_chunks::<4>().0.iter().take(width * height) {
        sum += Vec3::new(
            linear(f32::from(*r) / 255.0),
            linear(f32::from(*g) / 255.0),
            linear(f32::from(*b) / 255.0),
        );
        alpha += f32::from(*a) / 255.0;
        count += 1.0;
    }
    if count <= 0.0 {
        return None;
    }
    let coverage = effective_coverage(&texture.facts, alpha / count);
    Some((sum / count, coverage))
}

/// The cells along each side of a triangle's mask of solid places
/// (`Facts::solid`), `MASK_SIDE` squared in all. 121 cells fit the
/// mask's 128 bits.
const MASK_SIDE: usize = 11;
/// The most pixels to a side of the texture level a mask is made from.
const MASK_TEXTURE: usize = 128;

/// The pixels where a texture is solid (`stops_light`), which `solid_mask`
/// reads.
struct Solid {
    width: usize,
    height: usize,
    kept: Vec<bool>,
}

impl Solid {
    /// The solid pixels of texture `name`. `None` when every pixel is solid,
    /// so that its triangles need no mask, and when the texture does not
    /// read.
    fn read(resolver: &Resolver, name: &str) -> Option<Solid> {
        let (texture, width, height, rgba) = texture_level(resolver, name, MASK_TEXTURE)?;
        let kept: Vec<bool> = (rgba.as_chunks::<4>().0.iter().take(width * height))
            .map(|[.., a]| stops_light(&texture.facts, *a))
            .collect();
        (kept.contains(&false)).then_some(Solid { width, height, kept })
    }

    fn at(&self, uv: Vec2) -> bool {
        let x = ((uv.x * self.width as f32).floor() as i64).rem_euclid(self.width as i64);
        let y = ((uv.y * self.height as f32).floor() as i64).rem_euclid(self.height as i64);
        self.kept[y as usize * self.width + x as usize]
    }
}

/// The cells of a triangle where its texture is solid, one bit for each
/// cell of a grid of `MASK_SIDE` by `MASK_SIDE` over the weights of its
/// second and third corners (`solid_at` in `gpu.wgsl`). `uv` is the
/// texture's place at each corner. A cell takes the share of 16 places in
/// it that are solid. It is set where that share is over a fixed threshold
/// of its own, spread between 0 and 1, so a region of cells keeps its
/// share of solid places.
fn solid_mask(solid: &Solid, uv: [Vec2; 3]) -> [u32; 4] {
    let mut mask = [0u32; 4];
    for i in 0..MASK_SIDE {
        for j in 0..MASK_SIDE {
            let (mut inside, mut kept) = (0u32, 0u32);
            for k in 0..16 {
                let u = (i as f32 + (k % 4) as f32 / 4.0 + 0.125) / MASK_SIDE as f32;
                let v = (j as f32 + (k / 4) as f32 / 4.0 + 0.125) / MASK_SIDE as f32;
                if u + v > 1.0 {
                    continue;
                }
                inside += 1;
                kept += u32::from(solid.at(uv[0] * (1.0 - u - v) + uv[1] * u + uv[2] * v));
            }
            let cell = i * MASK_SIDE + j;
            let threshold = ((cell as u32).wrapping_mul(2_654_435_761) >> 8) as f32 / 16_777_216.0;
            if inside > 0 && kept as f32 / inside as f32 > threshold {
                mask[cell / 32] |= 1 << (cell % 32);
            }
        }
    }
    mask
}

/// A mesh with a lightmap whose effective coverage is under this is a layer
/// the game draws over another by its alpha: wet sand, foam or a shore's
/// water. It casts no shadow and walls no texel in. As a solid sheet the sand
/// layers of unk_m41ac walled in the shore's bottom, and the bake left hard
/// black shapes there (22 November 2026). A mesh with no lightmap, such as
/// leaves, still casts its shadow, where its texture is solid
/// (`Facts::solid`). Surfaces whose alpha is an envmap/bumpmap
/// reflectivity mask have `effective_coverage == 1.0` so solid panels never
/// leave holes in baked shadows.
const LAYER_ALPHA: f32 = 0.9;

// ---------------------------------------------------------------------------
// The texels.

/// What a ray met, beside its corners in the `Level`.
struct Facts {
    normal: Vec3,
    albedo: Vec3,
    map: Option<u16>,
    uv: [Vec2; 3],
    /// The light the surface gives off by itself, in linear light: its
    /// texture's mean colour times its own glow.
    glow: Vec3,
    /// The mesh it belongs to, by its number in `Texels::names`.
    mesh: u32,
    /// The prop it belongs to, by its number among `Texels::props`.
    /// `None` for a room's or a placeable's.
    prop: Option<u16>,
    /// Whether it is a placeable's that blocks rays (`occluders`).
    placeable: bool,
    /// The cells where its texture is solid (`solid_mask`), for a room
    /// mesh with no lightmap whose texture has see-through pixels and an
    /// effective coverage under `LAYER_ALPHA`, such as a shrub's leaves. A
    /// ray toward a light, the sun or the sky passes it elsewhere. `None`
    /// for a triangle that is solid all over.
    solid: Option<Box<[u32; 4]>>,
}

/// A placeable with a mesh the bake may light
/// (`kjk_game::placeable_light::bends`), as placed in the area.
pub(crate) struct Still {
    /// Its number among the area's instances.
    pub(crate) object: usize,
    /// Whether the bake may light each of its meshes. A mesh that a clip
    /// moves is lit where it rests.
    pub(crate) lit: Vec<bool>,
    /// Its model's name, in lower case.
    pub(crate) name: String,
    pub(crate) model: std::rc::Rc<room_lights::Loaded>,
    pub(crate) frame: asset_odyssey::model::Matrix,
    /// Where it stands (area space).
    pub(crate) at: Vec3,
}

impl Still {
    /// The corners of `mesh` in the area.
    pub(crate) fn corners(&self, mesh: &asset_odyssey::model::MeshIr) -> Vec<Vec3> {
        let node = multiply(&self.frame, &self.model.ir.nodes[mesh.node].world);
        (mesh.positions.iter())
            .map(|p| Vec3::from_array(room_lights::apply(&node, *p)))
            .collect()
    }

    /// The normals of `mesh` in the area, one for each corner. A mesh that
    /// stores none takes the mean of its triangles' normals at each corner.
    pub(crate) fn normals(&self, mesh: &asset_odyssey::model::MeshIr) -> Vec<Vec3> {
        let node = multiply(&self.frame, &self.model.ir.nodes[mesh.node].world);
        if mesh.normals.len() == mesh.positions.len() {
            return (mesh.positions.iter().zip(&mesh.normals))
                .map(|(p, n)| {
                    let tip = [p[0] + n[0], p[1] + n[1], p[2] + n[2]];
                    (Vec3::from_array(room_lights::apply(&node, tip))
                        - Vec3::from_array(room_lights::apply(&node, *p)))
                    .normalize_or_zero()
                })
                .collect();
        }
        let corners = self.corners(mesh);
        let mut sums = vec![Vec3::ZERO; corners.len()];
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            let corner = |i: u32| corners.get(i as usize).copied();
            if let (Some(pa), Some(pb), Some(pc)) = (corner(a), corner(b), corner(c)) {
                let front = (pb - pa).cross(pc - pa);
                for i in [a, b, c] {
                    sums[i as usize] += front;
                }
            }
        }
        sums.into_iter().map(Vec3::normalize_or_zero).collect()
    }
}

/// The placeables of `area` with a mesh the bake may light, as the game
/// finds them (`kjk_game::placeable_light`). Each model's report says how
/// many of its meshes keep still, and why each other one moves.
///
/// A model that a mod replaces (`models/<model>.glb`,
/// `kjk_game::replacement`) is lit and casts its shadow as the mod's meshes,
/// which are what the game draws. The meshes that the mod hides are left out.
/// The bake's fingerprint is that of KOTOR's own model, as it is for a
/// replaced room. When the mod's model changes after the bake, the game gives
/// a mesh its baked light only while its number of vertices stays the same.
pub(crate) fn still_placeables(
    reader: &mut Reader,
    (resolver, level_data): (&Resolver, &LevelData),
    area: &AreaIr,
) -> Vec<Still> {
    let area_data = kjk_game::area_data::AreaData::load(level_data, &area.resref);
    let mut drawn_of: HashMap<String, std::rc::Rc<room_lights::Loaded>> = HashMap::new();
    let mut cache: BTreeMap<String, Option<asset_odyssey::model::ModelIr>> = BTreeMap::new();
    let mut lit_of: HashMap<String, Vec<bool>> = HashMap::new();
    let mut found = Vec::new();
    for (object, instance) in area.instances.iter().enumerate() {
        if instance.kind != asset_odyssey::module::Kind::Placeable {
            continue;
        }
        let Some(name) = instance.model.as_deref().map(str::to_ascii_lowercase) else {
            continue;
        };
        let Some(model) = reader.model(&name) else {
            continue;
        };
        let model = (drawn_of.entry(name.clone()))
            .or_insert_with(|| {
                let Some(meshes) = kjk_game::replacement::draw_meshes(&area_data, &model.ir, false) else {
                    return model;
                };
                std::rc::Rc::new(room_lights::Loaded {
                    ir: asset_odyssey::model::ModelIr { meshes: meshes.to_vec(), ..model.ir.clone() },
                    extra: model.extra.clone(),
                    bounds: model.bounds,
                })
            })
            .clone();
        let lit = lit_of.entry(name.clone()).or_insert_with(|| {
            let clips = kjk_game::placeable_light::clips(&mut cache, resolver, &model.ir);
            let motions = kjk_game::placeable_light::motions(&model.ir, &clips);
            let lit = kjk_game::placeable_light::lit_meshes(&model.ir);
            let why: std::collections::BTreeSet<&str> = motions.iter().flatten().map(String::as_str).collect();
            outln!(
                "  placeable {name}: {} of {} meshes keep still, and the bake lights {}{}",
                motions.iter().filter(|motion| motion.is_none()).count(),
                motions.len(),
                lit.iter().filter(|lit| **lit).count(),
                if why.is_empty() { String::new() } else { format!(": {}", why.into_iter().collect::<Vec<_>>().join("; ")) }
            );
            lit
        });
        if lit.iter().any(|lit| *lit) {
            found.push(Still {
                object,
                lit: lit.clone(),
                name,
                model,
                frame: room_lights::frame(instance.position, instance.facing),
                at: Vec3::from_array(instance.position),
            });
        }
    }
    found
}
/// The corners of a triangle that blocks rays.
type Corners = [Vec3; 3];

/// The triangle a new texel belongs to, while the triangles are read.
#[derive(Clone, Copy)]
struct Claim {
    /// How far outside the triangle the texel's centre lies (new texels).
    /// Zero inside.
    outside: f32,
    /// The texel's place on the triangle's plane.
    at: Vec3,
    /// The nearest place on the triangle itself.
    anchor: Vec3,
    normal: Vec3,
    /// The side of a stored texel on this triangle (metres).
    size: f32,
    /// The mesh's own normal at the texel, as the shader reads it between
    /// the corners. A mesh that stores no normals has none.
    shading: Option<Vec3>,
}

/// A new texel on a room's surface. A large level has tens of millions, so
/// each is 48 bytes.
struct Point {
    /// Its place, lifted off the surface.
    at: Vec3,
    normal: Vec3,
    of_map: u16,
    /// Whether its centre lies on its triangle.
    inside: bool,
    of_texel: u32,
    size: f32,
    /// The mesh's own normal there, or zero where it has none.
    shaded: Vec3,
}

impl Point {
    /// The number of its lightmap.
    fn map(&self) -> usize {
        usize::from(self.of_map)
    }

    /// Its place in the lightmap.
    fn texel(&self) -> usize {
        self.of_texel as usize
    }

    /// The mesh's own normal there.
    fn shading(&self) -> Option<Vec3> {
        Some(self.shaded).filter(|normal| *normal != Vec3::ZERO)
    }
}

/// The nearest place to `p` on the triangle `[a, b, c]` (Ericson).
fn closest([a, b, c]: [Vec3; 3], p: Vec3) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// Two directions across `normal`. Triangles that face the same way get
/// the same two, so their texels cast the same rays and no seam shows
/// between them.
fn across(normal: Vec3) -> (Vec3, Vec3) {
    let axis = if normal.z.abs() < 0.9 {
        Vec3::Z
    } else {
        Vec3::X
    };
    let side = normal.cross(axis).normalize();
    (side, normal.cross(side))
}

/// `rays × rays` directions over the half of space around +Z, more of
/// them near +Z (weighted by the cosine), one in each cell of a grid.
fn directions(rays: usize) -> Vec<Vec3> {
    let mut all = Vec::with_capacity(rays * rays);
    for i in 0..rays {
        for j in 0..rays {
            let u1 = (i as f32 + 0.5) / rays as f32;
            let u2 = (j as f32 + 0.5) / rays as f32;
            let r = u1.sqrt();
            let phi = std::f32::consts::TAU * u2;
            all.push(Vec3::new(r * phi.cos(), r * phi.sin(), (1.0 - u1).sqrt()));
        }
    }
    all
}

fn smooth(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The room surfaces of an area and the new texels on them, as the bake
/// reads them.
struct Texels {
    /// The stored lightmaps of the rooms with a walkable face.
    maps: Vec<Stored>,
    /// The opaque triangles of those rooms, which block rays, and what
    /// each one is.
    surfaces: Vec<Corners>,
    facts: Vec<Facts>,
    claims: Claims,
    /// The lightmaps of rooms with no walkable face (a sky, a backdrop).
    /// They are not baked.
    unwalked: Vec<String>,
    /// The meshes' names (its node, then its texture), for the probe of the
    /// bake on the graphics card.
    names: Vec<String>,
    /// How many new texels lie under the area's grass and on no drawn mesh
    /// (`grass_texels`).
    grass: usize,
    /// The props and panels placed in the area by active mods, by name, each
    /// with the box round its triangles (lowest and highest corner).
    props: Vec<(String, Vec3, Vec3)>,
}

/// The box around every corner of `surfaces`.
fn bounds(surfaces: &[Corners]) -> (Vec3, Vec3) {
    surfaces.iter().flatten().copied().fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(low, high), p| (low.min(p), high.max(p)),
    )
}

/// Reads an area's rooms into `Texels`.
///
/// With `every_room`, a room with no walkable face is read too where one of
/// its meshes has a lightmap. Each house of Anchorhead is such a room, and so
/// is much of its ground. Left out, a house cast no shadow, and the game
/// showed its stored lightmap beside the baked ground. The owner said of
/// that on 19 November 2026: "this area is very strange and seems to have
/// large squares of ground in different light/colors". A bake with a sun
/// reads every room. A bake without one leaves them out as before: there
/// such a room is a backdrop outside a window.
///
/// The rooms of `sky_rooms` are left out, walkable or not: they are the
/// area's sky.
///
/// The placeables of `occluders` block rays as well. Their triangles have no
/// lightmap, so a bounce ray that meets one takes the light at the
/// triangle's middle, as it does from a room's mesh with no lightmap.
#[allow(clippy::too_many_arguments)]
fn texels(
    reader: &mut Reader,
    resolver: &Resolver,
    level_data: &LevelData,
    area: &AreaIr,
    every_room: bool,
    sky_rooms: &[String],
    occluders: &[&Still],
    draft: bool,
    binding_most: usize,
) -> Result<Texels, String> {
    let placement = room_lights::place(reader, area);
    let Placement {
        objects, walkable, ..
    } = &placement;

    let mut unwalked: Vec<String> = Vec::new();
    let mut albedos: HashMap<String, (Vec3, f32)> = HashMap::new();
    let mut solids: HashMap<String, Option<Solid>> = HashMap::new();
    let mut maps: Vec<Stored> = Vec::new();
    let mut map_of: BTreeMap<String, Option<usize>> = BTreeMap::new();
    let mut claims: Claims = Vec::new();
    // Each lightmap's surface in square metres and in stored texels, and the
    // triangles to give texels once its scale is known.
    let mut densities: Vec<(f32, f32)> = Vec::new();
    let mut pending: Vec<Waiting> = Vec::new();
    let mut surfaces: Vec<Corners> = Vec::new();
    let mut facts: Vec<Facts> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    // The room each room of the layout is, by its first lightmap's name
    // (`room_of_name`).
    let mut room_names: Vec<Option<String>> = vec![None; walkable.len()];
    // A room is baked as the game draws it: with its replacement from the
    // profile's mods, when it has one (`kjk_game::replacement`).
    let area_data = kjk_game::area_data::AreaData::load(level_data, reader.module());
    let drawn: Vec<Option<std::sync::Arc<Vec<MeshIr>>>> = (objects.iter())
        .map(|object| match object.owner {
            Owner::Room(_) => kjk_game::replacement::draw_meshes(&area_data, &object.model.ir, true),
            _ => None,
        })
        .collect();
    let meshes_of = |number: usize| -> &[MeshIr] {
        drawn[number].as_deref().map_or(&objects[number].model.ir.meshes[..], |meshes| &meshes[..])
    };
    let trunks: Vec<_> = (objects.iter())
        .map(|object| match object.owner {
            Owner::Room(_) => kjk_game::replacement::generated_trunks(&area_data, &object.model.ir),
            _ => None,
        })
        .collect();
    let new_maps = new_lightmaps(resolver, objects, &drawn, &trunks);
    let mut used_lm_names: BTreeSet<String> = new_maps.keys().cloned().collect();
    for (number, object) in objects.iter().enumerate() {
        if matches!(object.owner, Owner::Room(_)) {
            used_lm_names.extend(
                meshes_of(number)
                    .iter()
                    .filter_map(|mesh| mesh.lightmap.as_deref())
                    .map(str::to_ascii_lowercase),
            );
        }
    }
    let mut diffuse_infos: HashMap<String, Option<(TextureFacts, f32)>> = HashMap::new();
    let mut seen_unlit_rooms: BTreeSet<String> = BTreeSet::new();
    let walkable_boxes: Vec<(Vec3, Vec3)> = objects
        .iter()
        .enumerate()
        .filter_map(|(number, object)| {
            let Owner::Room(room) = object.owner else {
                return None;
            };
            if !walkable[room] {
                return None;
            }
            let ir = &object.model.ir;
            let mut low = Vec3::splat(f32::MAX);
            let mut high = Vec3::splat(f32::MIN);
            let mut any = false;
            for mesh in meshes_of(number).iter().filter(|mesh| mesh.skin.is_none()) {
                let node = multiply(&object.frame, &ir.nodes[mesh.node].world);
                for p in &mesh.positions {
                    let wp = Vec3::from_array(room_lights::apply(&node, *p));
                    low = low.min(wp);
                    high = high.max(wp);
                    any = true;
                }
            }
            any.then_some((low - Vec3::splat(1.0), high + Vec3::splat(1.0)))
        })
        .collect();
    let boxes_overlap = |a: (Vec3, Vec3), b: (Vec3, Vec3)| {
        a.0.cmple(b.1).all() && a.1.cmpge(b.0).all()
    };
    for (number, object) in objects.iter().enumerate() {
        let Owner::Room(room) = object.owner else {
            continue;
        };
        let lightmapped = || meshes_of(number).iter().any(|mesh| mesh.lightmap.is_some());
        let overlaps_walkable = || {
            let ir = &object.model.ir;
            let mut low = Vec3::splat(f32::MAX);
            let mut high = Vec3::splat(f32::MIN);
            let mut any = false;
            for mesh in meshes_of(number)
                .iter()
                .filter(|mesh| mesh.skin.is_none() && mesh.lightmap.is_some())
            {
                let node = multiply(&object.frame, &ir.nodes[mesh.node].world);
                for p in &mesh.positions {
                    let wp = Vec3::from_array(room_lights::apply(&node, *p));
                    low = low.min(wp);
                    high = high.max(wp);
                    any = true;
                }
            }
            any && walkable_boxes
                .iter()
                .any(|&wbox| boxes_overlap((low, high), wbox))
        };
        let is_sky = sky_rooms.iter().any(|name| name.eq_ignore_ascii_case(&object.model.ir.name));
        if is_sky || (!walkable[room] && !((every_room || overlaps_walkable()) && lightmapped())) {
            unwalked.extend(
                (meshes_of(number).iter())
                    .filter_map(|mesh| mesh.lightmap.as_deref())
                    .map(str::to_ascii_lowercase),
            );
            continue;
        }
        let ir = &object.model.ir;
        let mut unlit_parts: HashMap<usize, MeshIr> = HashMap::new();
        if walkable[room] {
            let room_lower = area.rooms[room].model.to_ascii_lowercase();
            if seen_unlit_rooms.insert(room_lower.clone()) {
                let room_meshes = meshes_of(number);
                let switched_guard = SWITCHED
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let switched_map = switched_guard.as_ref();
                let mut eligible_parts = Vec::new();
                for (index, mesh) in room_meshes.iter().enumerate() {
                    let switched = switched_map
                        .and_then(|s| s.get(&(ir.name.to_ascii_lowercase(), index)).copied())
                        .is_some_and(|share| share > 0.0);
                    let diffuse_entry = mesh.texture.as_deref().and_then(|name| {
                        diffuse_infos
                            .entry(name.to_ascii_lowercase())
                            .or_insert_with(|| diffuse_info_of(resolver, name))
                            .as_ref()
                    });
                    let diffuse = match diffuse_entry {
                        Some((facts, coverage)) => asset_odyssey::unlit_lightmap::DiffuseInfo {
                            facts: Some(facts),
                            coverage: Some(*coverage),
                        },
                        None => asset_odyssey::unlit_lightmap::DiffuseInfo::default(),
                    };
                    if asset_odyssey::unlit_lightmap::eligible_mesh(ir, mesh, diffuse, switched) {
                        eligible_parts.push(index);
                    }
                }
                drop(switched_guard);
                if !eligible_parts.is_empty()
                    && let Some(layout) = asset_odyssey::unlit_lightmap::lay_out_room(
                        &room_lower,
                        ir,
                        room_meshes,
                        &eligible_parts,
                        &used_lm_names,
                    )
                {
                    let room_level_name = room_meshes
                        .iter()
                        .filter(|mesh| mesh.skin.is_none() && mesh.uv2.len() == mesh.positions.len())
                        .find_map(|mesh| mesh.lightmap.as_deref())
                        .map_or_else(
                            || room_lower.clone(),
                            |name| room_of_name(&name.to_ascii_lowercase()),
                        );
                    if room_names[room].is_none() {
                        room_names[room] = Some(room_level_name.clone());
                    }
                    let lm_name = layout.manifest.lightmap.clone();
                    used_lm_names.insert(lm_name.clone());
                    let (w, h) = (
                        layout.manifest.width as usize,
                        layout.manifest.height as usize,
                    );
                    let idx = maps.len();
                    maps.push(Stored {
                        name: lm_name.clone(),
                        width: w,
                        height: h,
                        texels: Vec::new(),
                        flat: Some([0.0; 4]),
                        clamp: true,
                        scale: 1,
                        prop: None,
                        room: Some(room_level_name),
                        unlit_room: Some(UnlitMap {
                            entry: layout.manifest.clone(),
                        }),
                    });
                    claims.push(Vec::new());
                    densities.push((0.0, 0.0));
                    map_of.insert(lm_name, Some(idx));
                    for part in &layout.parts {
                        unlit_parts.insert(
                            part.part_index,
                            layout.build_mesh(part, &room_meshes[part.part_index]),
                        );
                    }
                }
            }
        }
        for (index, mesh) in meshes_of(number).iter().enumerate() {
            let synth_mesh = unlit_parts.get(&index);
            let mesh = synth_mesh.unwrap_or(mesh);
            if mesh.skin.is_some() {
                continue;
            }
            // Of a room with no walkable face only the meshes with a
            // lightmap are read. Its other meshes are the sky and the far
            // land, which must not shade the area.
            if !walkable[room] && mesh.lightmap.is_none() {
                continue;
            }
            let node = multiply(&object.frame, &ir.nodes[mesh.node].world);
            let world: Vec<Vec3> = (mesh.positions.iter())
                .map(|p| Vec3::from_array(room_lights::apply(&node, *p)))
                .collect();
            // The mesh's normals in the area, where it stores one for each
            // corner.
            let normals: Option<Vec<Vec3>> = (mesh.normals.len() == mesh.positions.len())
                .then(|| {
                    (mesh.positions.iter().zip(&mesh.normals))
                        .map(|(p, n)| {
                            let tip = [p[0] + n[0], p[1] + n[1], p[2] + n[2]];
                            (Vec3::from_array(room_lights::apply(&node, tip))
                                - Vec3::from_array(room_lights::apply(&node, *p)))
                            .normalize_or_zero()
                        })
                        .collect()
                });
            // A lamp that the game switches on glows too, on its tubes
            // alone (`SWITCHED_TUBES`).
            let switched = (SWITCHED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref())
                .and_then(|switched| switched.get(&(ir.name.to_ascii_lowercase(), index)).copied())
                .map_or(0.0, |share| share * SWITCHED_TUBES);
            let glow = (Vec3::from_array(mesh.self_illum).max(Vec3::ZERO))
                .max(Vec3::splat(switched))
                .powf(2.2);
            names.push(format!(
                "{} ({})",
                ir.nodes[mesh.node].name,
                mesh.texture.as_deref().unwrap_or("no texture")
            ));
            let mesh_number = (names.len() - 1) as u32;
            let map = match mesh.lightmap.as_deref() {
                Some(name) if mesh.uv2.len() == mesh.positions.len() => {
                    if room_names[room].is_none() {
                        room_names[room] = Some(room_of_name(&name.to_ascii_lowercase()));
                    }
                    *map_of.entry(name.to_ascii_lowercase()).or_insert_with(|| {
                        let stored = match new_maps.get(&name.to_ascii_lowercase()) {
                            Some(new) => new.clone(),
                            None => read_stored(resolver, name)?,
                        };
                        claims.push(Vec::new());
                        densities.push((0.0, 0.0));
                        maps.push(stored);
                        Some(maps.len() - 1)
                    })
                }
                _ => None,
            };
            let (colour, coverage) = mesh.texture.as_deref().map_or((Vec3::splat(0.5), 1.0), |name| {
                *albedos
                    .entry(name.to_ascii_lowercase())
                    .or_insert_with(|| albedo(resolver, name).unwrap_or((Vec3::splat(0.5), 1.0)))
            });
            let layer = mesh.lightmap.is_some() && coverage < LAYER_ALPHA;
            let opaque = mesh.transparency_hint == 0
                && mesh.alpha >= 0.99
                && !layer
                && (mesh.texture.is_some() || mesh.lightmap.is_some());
            let solid = (mesh.texture.as_deref())
                .filter(|_| opaque && mesh.lightmap.is_none() && coverage < LAYER_ALPHA)
                .filter(|_| mesh.uv1.len() == mesh.positions.len())
                .and_then(|name| {
                    (solids.entry(name.to_ascii_lowercase()))
                        .or_insert_with(|| Solid::read(resolver, name))
                        .as_ref()
                });
            for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
                let corner = |i: u32| world.get(i as usize).copied();
                let (Some(pa), Some(pb), Some(pc)) = (corner(a), corner(b), corner(c)) else {
                    continue;
                };
                let front = (pb - pa).cross(pc - pa);
                if front.length() < 1e-8 {
                    continue;
                }
                let normal = front.normalize();
                let uv2 = |i: u32| mesh.uv2.get(i as usize).map(|uv| Vec2::from_array(*uv));
                if opaque {
                    surfaces.push([pa, pb, pc]);
                    facts.push(Facts {
                        normal,
                        albedo: colour,
                        map: map.map(|map| map as u16),
                        uv: [a, b, c].map(|i| uv2(i).unwrap_or(Vec2::ZERO)),
                        glow: colour * glow,
                        mesh: mesh_number,
                        prop: None,
                        placeable: false,
                        solid: solid
                            .map(|solid| Box::new(solid_mask(solid, [a, b, c].map(|i| Vec2::from_array(mesh.uv1[i as usize]))))),
                    });
                }
                let Some(map) = map else {
                    continue;
                };
                let stored = &maps[map];
                let corner_normals = normals
                    .as_ref()
                    .map(|normals| [a, b, c].map(|i| normals[i as usize]));
                let uv: [[f32; 2]; 3] = [a, b, c].map(|i| mesh.uv2[i as usize]);
                let twice = (uv[1][0] - uv[0][0]) * (uv[2][1] - uv[0][1])
                    - (uv[2][0] - uv[0][0]) * (uv[1][1] - uv[0][1]);
                let density = &mut densities[map];
                density.0 += (pb - pa).cross(pc - pa).length();
                density.1 += twice.abs() * (stored.width * stored.height) as f32;
                pending.push((map, [pa, pb, pc], uv, corner_normals));
            }
        }
    }
    for still in occluders {
        let ir = &still.model.ir;
        // A mesh that moves blocks rays at rest, unless a skin or its
        // dangles move it, since its place is then not known.
        for mesh in ir.meshes.iter().filter(|mesh| mesh.skin.is_none() && mesh.dangly.is_none()) {
            let (colour, coverage) = mesh.texture.as_deref().map_or((Vec3::splat(0.5), 1.0), |name| {
                *albedos
                    .entry(name.to_ascii_lowercase())
                    .or_insert_with(|| albedo(resolver, name).unwrap_or((Vec3::splat(0.5), 1.0)))
            });
            let opaque = mesh.transparency_hint == 0
                && mesh.alpha >= 0.99
                && coverage >= LAYER_ALPHA
                && mesh.texture.is_some();
            if !opaque {
                continue;
            }
            names.push(format!(
                "{} ({})",
                ir.nodes[mesh.node].name,
                mesh.texture.as_deref().unwrap_or("no texture")
            ));
            let mesh_number = (names.len() - 1) as u32;
            let glow = Vec3::from_array(mesh.self_illum).max(Vec3::ZERO).powf(2.2);
            let world = still.corners(mesh);
            for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
                let corner = |i: u32| world.get(i as usize).copied();
                let (Some(pa), Some(pb), Some(pc)) = (corner(a), corner(b), corner(c)) else {
                    continue;
                };
                let front = (pb - pa).cross(pc - pa);
                if front.length() < 1e-8 {
                    continue;
                }
                surfaces.push([pa, pb, pc]);
                facts.push(Facts {
                    normal: front.normalize(),
                    albedo: colour,
                    map: None,
                    uv: [Vec2::ZERO; 3],
                    glow: colour * glow,
                    mesh: mesh_number,
                    prop: None,
                    placeable: true,
                    solid: None,
                });
            }
        }
    }
    let props = prop_texels(
        resolver,
        level_data,
        reader.module(),
        (&placement, &room_names),
        (&mut maps, &mut claims, &mut densities),
        (&mut surfaces, &mut facts, &mut names),
        &mut pending,
    );
    // Each lightmap's scale, from how many metres its stored texel covers
    // (`scale_for`), and then its triangles' texels. Prop and synthesized
    // unlit room lightmaps already pack texels at `scale = 1` and must not be
    // upscaled (finding 51).
    for (map, stored) in maps.iter_mut().enumerate() {
        if stored.has_no_stored() {
            stored.scale = 1;
            continue;
        }
        let (world, texels) = densities.get(map).copied().unwrap_or((0.0, 0.0));
        let metres = if texels > 0.0 { (world / texels).sqrt() } else { 0.0 };
        stored.scale = scale_for(metres, stored.width.max(stored.height));
    }
    // The triangles of each lightmap, in the order they were read. A few
    // lightmaps at a time have a place for every texel, and only the texels
    // on a triangle are kept.
    let mut waiting: Vec<Vec<u32>> = vec![Vec::new(); maps.len()];
    for (number, (map, ..)) in pending.iter().enumerate() {
        waiting[*map].push(number as u32);
    }
    let claim_all = |maps: &[Stored]| -> Claims {
        crate::room_light_fit::parallel_on((CLAIMED_AT_ONCE, 1), maps.len(), |map| {
            let stored = &maps[map];
            let (w, h) = (stored.width * stored.scale, stored.height * stored.scale);
            let mut claims = vec![None; if waiting[map].is_empty() { 0 } else { w * h }];
            for &number in &waiting[map] {
                let (_, corners, uv, normals) = pending[number as usize];
                claim_triangle(&mut claims, (w, h), stored.scale, corners, uv, normals);
            }
            claimed(claims)
        })
    };
    let scales = |maps: &[Stored]| -> Vec<usize> { maps.iter().map(|map| map.scale).collect() };
    let mut counted: Option<(Vec<usize>, Claims)> = None;
    if draft {
        maps.iter_mut().for_each(|map| map.scale = (map.scale / 2).max(1));
    }
    fit_field(&area.resref, &mut maps, surfaces.len(), binding_most, |maps| {
        let claims = claim_all(maps);
        let places = claims.iter().map(Vec::len).sum();
        counted = Some((scales(maps), claims));
        places
    });
    claims = match counted {
        Some((of_scales, claims)) if of_scales == scales(&maps) => claims,
        _ => claim_all(&maps),
    };
    drop((pending, waiting));
    let grass = grass_texels(
        resolver,
        area,
        (objects, walkable, sky_rooms),
        &mut maps,
        &mut map_of,
        &mut claims,
    );
    if maps.is_empty() {
        return Err(format!("{}: no lightmap on a room", area.resref));
    }
    if maps.len() > usize::from(u16::MAX) {
        return Err(format!("{}: {} lightmaps are more than the bake can number", area.resref, maps.len()));
    }
    surfaces.shrink_to_fit();
    facts.shrink_to_fit();
    unwalked.sort();
    unwalked.dedup();
    unwalked.retain(|name| !map_of.contains_key(name));
    Ok(Texels {
        maps,
        surfaces,
        facts,
        claims,
        unwalked,
        names,
        grass,
        props,
    })
}

/// For each lightmap, its new texels that belong to a triangle, in their
/// order. On danm14aa they are three in ten.
type Claims = Vec<Vec<(u32, Claim)>>;

/// One entry of `texels`'s list of triangles to give texels: the lightmap,
/// the corners, their places on the lightmap and their normals.
type Waiting = (usize, [Vec3; 3], [[f32; 2]; 3], Option<[Vec3; 3]>);

/// Adds the props and panels of `module` from `level_data` to the bake: Jedi
/// Academy props, KOTOR props and panels. Each one's triangles block rays, as
/// a room's do, so it shades the rooms and the other props. Each gets a
/// lightmap of its own, laid out as the game lays it out
/// (`project_props::lay_out`), so the bake lights it as it lights a room.
/// Its lightmap takes the level of the room it stands in: the room whose box
/// with a walkable face holds it, else the room whose box is nearest.
fn prop_texels(
    resolver: &Resolver,
    level_data: &LevelData,
    module: &str,
    (placement, room_names): (&Placement, &[Option<String>]),
    (maps, claims, densities): (&mut Vec<Stored>, &mut Claims, &mut Vec<(f32, f32)>),
    (surfaces, facts, names): (&mut Vec<Corners>, &mut Vec<Facts>, &mut Vec<String>),
    pending: &mut Vec<Waiting>,
) -> Vec<(String, Vec3, Vec3)> {
    use kjk_game::project_props::{self, SceneProp};
    let Some(area) = level_data.area(module) else {
        return Vec::new();
    };
    let props: Vec<SceneProp<'_>> = area
        .props
        .iter()
        .map(SceneProp::Prop)
        .chain(area.panels.iter().map(SceneProp::Panel))
        .collect();
    if props.is_empty() {
        return Vec::new();
    }
    let stack = if props.iter().any(|prop| prop.is_ja()) {
        match level_data.ja_stack() {
            Ok(stack) => Some(stack),
            Err(why) => {
                outln!("  the level's Jedi Academy props are not baked: {why}");
                None
            }
        }
    } else {
        None
    };
    let files = stack.as_deref().map(kjk_game::viewer_ja::Files::base);
    let sources = project_props::Sources {
        ja: files.as_ref(),
        game: Some(resolver),
    };
    let mut models: BTreeMap<String, Result<project_props::PropModel, String>> = BTreeMap::new();
    let mut means: HashMap<String, (Vec3, f32)> = HashMap::new();
    let room_at = |at: [f32; 3]| -> Option<String> {
        let inside = |b: &[f32; 6]| (0..3).all(|axis| at[axis] >= b[axis] && at[axis] <= b[axis + 3]);
        let holding = (placement.walk_boxes.iter().enumerate())
            .find(|(room, b)| b.is_some_and(|b| inside(&b)) && room_names[*room].is_some())
            .map(|(room, _)| room);
        let nearest = || {
            (placement.boxes.iter().enumerate())
                .filter(|(room, b)| b.is_some() && room_names[*room].is_some())
                .min_by(|(_, a), (_, b)| {
                    let away = |b: &Option<[f32; 6]>| {
                        let b = b.unwrap_or([0.0; 6]);
                        (0..3)
                            .map(|axis| (at[axis] - (b[axis] + b[axis + 3]) / 2.0).powi(2))
                            .sum::<f32>()
                    };
                    away(a).total_cmp(&away(b))
                })
                .map(|(room, _)| room)
        };
        holding.or_else(nearest).and_then(|room| room_names[room].clone())
    };
    let mut baked = Vec::new();
    for prop in props {
        let model = models
            .entry(prop.key())
            .or_insert_with(|| project_props::read_prop(sources, prop));
        let model = match model {
            Ok(model) => model,
            Err(why) => {
                outln!("  prop {} is not baked: {why}", prop.name());
                continue;
            }
        };
        let Some(room) = room_at(prop.position()) else {
            outln!("  prop {} is not baked: it stands in no room", prop.name());
            continue;
        };
        let mut made = project_props::placed(model, prop);
        let name = project_props::baked_name(prop);
        let side = project_props::lay_out(&mut made, &name);
        let frame = kjk_game::scene::placement(&made);
        maps.push(Stored {
            name: name.clone(),
            width: side,
            height: side,
            texels: Vec::new(),
            flat: Some([0.0; 4]),
            clamp: true,
            scale: 1,
            prop: Some(PropMap {
                room,
                line: project_props::baked_line(prop, &name),
            }),
            room: None,
            unlit_room: None,
        });
        claims.push(Vec::new());
        densities.push((0.0, 0.0));
        let map = maps.len() - 1;
        let number = baked.len() as u32;
        let (mut low, mut high) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for mesh in &made.ir.meshes {
            names.push(format!(
                "{} ({})",
                prop.name(),
                mesh.texture.as_deref().unwrap_or("no texture")
            ));
            let mesh_number = (names.len() - 1) as u32;
            let (colour, coverage) = mesh.texture.as_deref().map_or((Vec3::splat(0.5), 1.0), |texture| {
                *means.entry(texture.to_ascii_lowercase()).or_insert_with(|| {
                    (model.textures.get(texture))
                        .and_then(texture_mean)
                        .unwrap_or((Vec3::splat(0.5), 1.0))
                })
            });
            let opaque = coverage >= LAYER_ALPHA;
            let corners = mesh.positions.as_chunks::<3>().0;
            let normals = mesh.normals.as_chunks::<3>().0;
            let places = mesh.uv2.as_chunks::<3>().0;
            for ((corners, normals), uv) in corners.iter().zip(normals).zip(places) {
                let [pa, pb, pc] = corners.map(|p| frame.transform_point3(Vec3::from_array(p)));
                low = low.min(pa.min(pb).min(pc));
                high = high.max(pa.max(pb).max(pc));
                let front = (pb - pa).cross(pc - pa);
                if front.length() < 1e-8 {
                    continue;
                }
                let normal = front.normalize();
                if opaque {
                    surfaces.push([pa, pb, pc]);
                    facts.push(Facts {
                        normal,
                        albedo: colour,
                        map: Some(map as u16),
                        uv: uv.map(Vec2::from_array),
                        glow: Vec3::ZERO,
                        mesh: mesh_number,
                        prop: Some(number as u16),
                        placeable: false,
                        solid: None,
                    });
                }
                let stored = &maps[map];
                let twice = (uv[1][0] - uv[0][0]) * (uv[2][1] - uv[0][1])
                    - (uv[2][0] - uv[0][0]) * (uv[1][1] - uv[0][1]);
                let density = &mut densities[map];
                density.0 += front.length();
                density.1 += twice.abs() * (stored.width * stored.height) as f32;
                let shading = normals.map(|n| frame.transform_vector3(Vec3::from_array(n)).normalize_or_zero());
                pending.push((map, [pa, pb, pc], *uv, Some(shading)));
            }
        }
        baked.push((prop.name().to_string(), low, high));
    }
    if !baked.is_empty() {
        outln!("  {} of the mod's props are baked", baked.len());
    }
    baked
}

/// Gives the new texels that the triangle `corners` covers on its lightmap
/// to that triangle. `claims` holds the lightmap's new texels, `w` by `h`
/// of them. `uv2` is each corner's place on the lightmap, from 0 to 1.
/// `normals` is the mesh's own normal at each corner, where it stores them.
/// A texel that a triangle nearer to its centre has claimed is left alone.
fn claim_triangle(
    claims: &mut [Option<Claim>],
    (w, h): (usize, usize),
    scale: usize,
    corners: [Vec3; 3],
    uv2: [[f32; 2]; 3],
    normals: Option<[Vec3; 3]>,
) {
    let [pa, pb, pc] = corners;
    let front = (pb - pa).cross(pc - pa);
    if front.length() < 1e-8 {
        return;
    }
    let normal = front.normalize();
    // The corners in new texels.
    let uv = uv2.map(|uv| [uv[0] * w as f32, uv[1] * h as f32]);
    let twice =
        (uv[1][0] - uv[0][0]) * (uv[2][1] - uv[0][1]) - (uv[2][0] - uv[0][0]) * (uv[1][1] - uv[0][1]);
    if twice.abs() < 1e-6 {
        return;
    }
    let sign = twice.signum();
    let low = |axis: usize| uv.iter().map(|p| p[axis]).fold(f32::MAX, f32::min);
    let high = |axis: usize| uv.iter().map(|p| p[axis]).fold(f32::MIN, f32::max);
    if (high(0) - low(0)) * (high(1) - low(1)) > 4.0 * (w * h) as f32 {
        return;
    }
    let middle = (pa + pb + pc) / 3.0;
    // A stored texel's side on this triangle: the triangle's area in the
    // room over its area on the stored lightmap.
    let size = (front.length() / (twice.abs() / (scale * scale) as f32)).sqrt();
    let rows = (low(1) - 0.5 - FOOTPRINT).ceil() as i64..=(high(1) - 0.5 + FOOTPRINT).floor() as i64;
    for y in rows {
        let columns =
            (low(0) - 0.5 - FOOTPRINT).ceil() as i64..=(high(0) - 0.5 + FOOTPRINT).floor() as i64;
        for x in columns {
            let centre = [x as f32 + 0.5, y as f32 + 0.5];
            let edges: [f32; 3] =
                std::array::from_fn(|k| sign * room_lights::edge(uv[k], uv[(k + 1) % 3], centre));
            let outside = edges.iter().fold(0.0f32, |most, e| most.max(-e));
            if outside > FOOTPRINT {
                continue;
            }
            let texel = (y.rem_euclid(h as i64) as usize) * w + x.rem_euclid(w as i64) as usize;
            if claims[texel].is_some_and(|claim| claim.outside <= outside) {
                continue;
            }
            // The weights of the three corners at the centre. They add up
            // to 1, and one is below 0 outside.
            let weights: [f32; 3] = std::array::from_fn(|k| {
                let (p, q) = (uv[(k + 1) % 3], uv[(k + 2) % 3]);
                ((q[0] - p[0]) * (centre[1] - p[1]) - (q[1] - p[1]) * (centre[0] - p[0])) / twice
            });
            let at: Vec3 = (0..3).map(|k| corners[k] * weights[k]).sum();
            let anchor = if outside > 0.0 {
                let edge = closest(corners, at);
                let inward = middle - edge;
                edge + inward * (INWARD / inward.length().max(INWARD))
            } else {
                at
            };
            // The mesh's normal between the corners, with the weights kept
            // on the triangle.
            let shading = normals.and_then(|normals| {
                let kept = weights.map(|w| w.max(0.0));
                let total: f32 = kept.iter().sum();
                let sum: Vec3 = (0..3).map(|k| normals[k] * kept[k]).sum();
                (total > 0.0).then(|| sum.normalize_or_zero())
            });
            claims[texel] = Some(Claim {
                outside,
                at,
                anchor,
                normal,
                size,
                shading: shading.filter(|n| *n != Vec3::ZERO),
            });
        }
    }
}

/// How far over its walkmesh face a grass texel gathers its light (metres).
/// A walkmesh lies on the drawn ground or a little under it, and a texel
/// under the ground would gather nothing.
const GRASS_LIFT: f32 = 0.1;

/// Gives the texels under the area's grass to the walkmesh faces the grass
/// grows on, and says how many they are.
///
/// The game lights each tuft of grass by the lightmap of its room's
/// walkmesh, at the walkmesh's own place on it (`asset_odyssey::grass`).
/// The walkmesh is not drawn. Where no drawn mesh covers those texels, a
/// bake that fills only the drawn meshes' texels leaves them black, and the
/// grass is then black on lit ground. The owner reported it in the
/// Dantooine enclave's first courtyard on 19 November 2026: "grass is black
/// here".
///
/// A texel that a drawn mesh covers stays that mesh's. The walkmesh blocks
/// no ray.
fn grass_texels(
    resolver: &Resolver,
    area: &AreaIr,
    (objects, walkable, sky_rooms): (&[room_lights::Object], &[bool], &[String]),
    maps: &mut Vec<Stored>,
    map_of: &mut BTreeMap<String, Option<usize>>,
    claims: &mut Claims,
) -> usize {
    if area.grass.is_none() {
        return 0;
    }
    let grassy = collision_odyssey::Surfaces::read(&ResolverSource(resolver))
        .map_or_else(Vec::new, |surfaces| surfaces.grass());
    if grassy.is_empty() {
        return 0;
    }
    let mut under: BTreeMap<usize, Vec<Option<Claim>>> = BTreeMap::new();
    for object in objects {
        let Owner::Room(room) = object.owner else {
            continue;
        };
        // A sky room is not baked (`texels`), and neither is the grass on it.
        let is_sky =
            (sky_rooms.iter()).any(|name| name.eq_ignore_ascii_case(&object.model.ir.name));
        if !walkable[room] || is_sky {
            continue;
        }
        let Ok(Some(model)) = crate::viewer::parsed(resolver, &area.rooms[room].model) else {
            continue;
        };
        let faces = asset_odyssey::grass::faces(&model, &grassy);
        let Some(name) = faces.lightmap.as_deref().filter(|_| !faces.faces.is_empty()) else {
            continue;
        };
        let Some(map) = *map_of.entry(name.to_ascii_lowercase()).or_insert_with(|| {
            let stored = read_stored(resolver, name)?;
            claims.push(Vec::new());
            maps.push(stored);
            Some(maps.len() - 1)
        }) else {
            continue;
        };
        let size = (maps[map].width * maps[map].scale, maps[map].height * maps[map].scale);
        let theirs = under.entry(map).or_insert_with(|| vec![None; size.0 * size.1]);
        for face in &faces.faces {
            let mut corners = face
                .corners
                .map(|corner| Vec3::from_array(room_lights::apply(&object.frame, corner)));
            let mut uv2 = face.lightmap;
            // A face that looks down is turned over, so its texels gather
            // the light from above.
            if (corners[1] - corners[0]).cross(corners[2] - corners[0]).z < 0.0 {
                corners.swap(1, 2);
                uv2.swap(1, 2);
            }
            let up = (corners[1] - corners[0]).cross(corners[2] - corners[0]).normalize_or_zero();
            claim_triangle(theirs, size, maps[map].scale, corners.map(|corner| corner + up * GRASS_LIFT), uv2, None);
        }
    }
    let mut taken = 0;
    for (map, theirs) in under {
        let mine = &mut claims[map];
        let mut theirs = claimed(theirs);
        theirs.retain(|(texel, _)| mine.binary_search_by_key(texel, |(texel, _)| *texel).is_err());
        taken += theirs.len();
        mine.extend(theirs);
        mine.sort_unstable_by_key(|(texel, _)| *texel);
    }
    taken
}

/// The new texels on the surfaces, from the triangles they belong to.
fn points(claims: Claims, level: &Level<Corners>) -> Vec<Point> {
    // The texels' places. A texel outside its triangle keeps its place on
    // the triangle's plane when nothing lies between the triangle and that
    // place. That is so where the next triangle carries the surface on.
    // Where a wall stands there, the texel moves back onto its triangle.
    let mut points = Vec::with_capacity(claims.iter().map(Vec::len).sum());
    // Each lightmap's claims go as soon as its points are made.
    for (map, claims) in claims.into_iter().enumerate() {
        points.extend(parallel(claims.len(), |index| {
            let (texel, claim) = claims[index];
            let lift = claim.normal * LIFT;
            let mut at = claim.at;
            if claim.outside > 0.0 {
                let way = claim.at - claim.anchor;
                let far = way.length();
                if far < 1e-4
                    || level
                        .first_hit(claim.anchor + lift, way / far, far + LIFT)
                        .is_some()
                {
                    at = claim.anchor;
                }
            }
            Point {
                at: at + lift,
                normal: claim.normal,
                of_map: map as u16,
                of_texel: texel,
                inside: claim.outside <= 0.0,
                size: claim.size,
                shaded: claim.shading.unwrap_or(Vec3::ZERO),
            }
        }));
    }
    points
}

/// The texels of one lightmap that belong to a triangle.
fn claimed(claims: Vec<Option<Claim>>) -> Vec<(u32, Claim)> {
    let mut kept = Vec::with_capacity(claims.iter().flatten().count());
    kept.extend((0..).zip(claims).filter_map(|(texel, claim)| claim.map(|claim| (texel, claim))));
    kept
}

fn to_byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

// ---------------------------------------------------------------------------
// The game's fitted lights (`--lights`).
//
// The game writes its fitted lights to a file when `KJK_FITTED_DUMP` names
// one (`fitted_lights::dump`). The bake reads the lines of that file that
// start with `fitted` and `switched`. The live trial shows a room's surface
// at `((stored / 2)^2.2 + (0.8 × S)^2.2)^(1/2.2)`, where `S` is the fitted
// lights' sum (`odyssey.wgsl`, `fitted_lights`). Set `a` keeps that formula
// with shadows and bounced light, and set `b` leaves the stored lightmap
// out (`gpu.rs`).
//
// Both sets are stored at 1 / `GAIN` of their level, so a level above 1 beside a
// lamp fits in the PNG. The game multiplies them back under
// `KJK_FITTED_LIGHTS=baked` (`BAKED_GAIN` in `odyssey.wgsl`).

/// The level a baked PNG lightmap is stored at is its level over this.
const GAIN: f32 = 2.0;
/// Full linear lamp contribution (`LIVE_GAIN = 1.0`, no empirical 0.8 attenuation).
const LIVE_GAIN: f32 = 1.0;
/// The curve the live trial's formula adds light on.
const GAMMA: f32 = 2.2;
/// A ray toward a light stops this far short of it (metres), so the
/// light's own fitting, which stands 0.25 metres behind it, casts no
/// shadow on it.
const SHORT: f32 = 0.35;
/// The side of a cell of the grid that finds the lights near a place
/// (metres).
const LIGHT_CELL: f32 = 2.0;
/// How many rays test whether a texel is inside a wall, squared.
const WALL_RAYS: usize = 4;

/// A light that reaches farther than this, in metres, is left out of the
/// bake's lamps. Anchorhead's rooms hold three hidden lights a kilometre
/// off that reach 5,000 and 18,000 metres: the games' own suns, which light
/// the characters. The grid that finds the lights near a place has a cell
/// for every 2 metres of a light's reach, and those three filled 21 GB
/// before the bake had lit a texel. An area's sun comes from its `sun` in
/// `data/lights/bake.toml`, and the report prints the way to each such
/// light to help write it.
const FAR_LIGHT: f32 = 500.0;

/// A fitted light as the game's shader reads it (`fitted_lights::Light`).
struct Fitted {
    at: Vec3,
    colour: Vec3,
    radius: f32,
    way: Vec3,
    half: f32,
    aim: Vec3,
    cone: f32,
}

/// The rooms' lamps that the game switches on although the files do not set
/// them to glow (`fitted_lights::switched_on`), from the `switched` lines of
/// the file that `--lights` names: how much each shines, by its model's
/// name in lower case and the number of its mesh.
/// A bake that stays open sets them again for each bake.
static SWITCHED: std::sync::Mutex<Option<HashMap<(String, usize), f32>>> = std::sync::Mutex::new(None);

fn set_switched(switched: HashMap<(String, usize), f32>) {
    *SWITCHED.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(switched);
}

/// The switched lamps as they are set now, in a fixed order, so that two
/// bakes can tell whether they are the same.
fn switched_now() -> Vec<((String, usize), u32)> {
    let mut switched: Vec<((String, usize), u32)> = (SWITCHED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter())
        .flatten()
        .map(|(key, share)| (key.clone(), share.to_bits()))
        .collect();
    switched.sort();
    switched
}
/// How much of a switched lamp's mesh glows: its tubes do, and its housing
/// does not. The game shows the glow on the mesh's bright texels alone.
const SWITCHED_TUBES: f32 = 0.5;

/// The `switched` lines of a file that `KJK_FITTED_DUMP` wrote.
fn read_switched(path: &Path) -> Result<HashMap<(String, usize), f32>, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut switched = HashMap::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("switched ") else {
            continue;
        };
        let bad = || format!("{}: {line}: not a model, a mesh and a share", path.display());
        let mut words = rest.split_whitespace();
        let (Some(model), Some(mesh), Some(share)) = (words.next(), words.next(), words.next())
        else {
            return Err(bad());
        };
        let mesh: usize = mesh.parse().map_err(|_| bad())?;
        let share: f32 = share.parse().map_err(|_| bad())?;
        switched.insert((model.to_ascii_lowercase(), mesh), share);
    }
    Ok(switched)
}

/// The `fitted` lines of a file that `KJK_FITTED_DUMP` wrote.
fn read_fitted(path: &Path) -> Result<Vec<Fitted>, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut lights = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("fitted ") else {
            continue;
        };
        let v: Vec<f32> = rest
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|error| format!("{}: {line}: {error}", path.display()))?;
        if v.len() != 15 {
            return Err(format!("{}: {line}: not 15 numbers", path.display()));
        }
        lights.push(Fitted {
            at: Vec3::new(v[0], v[1], v[2]),
            colour: Vec3::new(v[3], v[4], v[5]),
            radius: v[6],
            way: Vec3::new(v[7], v[8], v[9]).normalize_or_zero(),
            half: v[10],
            aim: Vec3::new(v[11], v[12], v[13]).normalize_or_zero(),
            cone: v[14],
        });
    }
    if lights.is_empty() {
        return Err(format!("{}: no line starts with fitted", path.display()));
    }
    Ok(lights)
}

impl Fitted {
    /// The nearest place of the light to `at`: on a strip, the nearest of
    /// its line.
    fn nearest(&self, at: Vec3) -> Vec3 {
        let away = self.at - at;
        at + away + self.way * (-away.dot(self.way)).clamp(-self.half, self.half)
    }

    /// What the light gives a surface at `at` whose normal is `normal`
    /// (none for a mesh without normals), as `odyssey.wgsl`'s
    /// `fitted_lights` works it out for one light.
    fn gives(&self, at: Vec3, normal: Option<Vec3>) -> Vec3 {
        let to = self.nearest(at) - at;
        let distance = to.length();
        if distance >= self.radius {
            return Vec3::ZERO;
        }
        let toward = to / distance.max(1e-4);
        let facing = normal.map_or(1.0, |normal| normal.dot(toward).max(0.0));
        let cone = if self.cone > 0.0 {
            0.33 + 0.67 * smooth(self.cone - 0.5, self.cone + 0.1, -self.aim.dot(toward))
        } else {
            1.0
        };
        self.colour * (room_lights_falloff(distance, self.radius) * facing * cone)
    }
}

/// How much of a light is left at a distance (`fitted_lights::falloff`).
fn room_lights_falloff(distance: f32, radius: f32) -> f32 {
    if distance >= radius {
        return 0.0;
    }
    let edge = (1.0 - (distance / radius).powi(4)).max(0.0);
    edge * edge / (1.0 + (distance / (0.45 * radius)).powi(2))
}

/// The lights near each cell of `LIGHT_CELL` metres.
struct LightGrid<'l> {
    lights: &'l [Fitted],
    cells: FastMap<IVec3, Vec<u32>>,
}

impl<'l> LightGrid<'l> {
    fn new(lights: &'l [Fitted]) -> LightGrid<'l> {
        let mut cells: FastMap<IVec3, Vec<u32>> = FastMap::default();
        for (index, light) in lights.iter().enumerate() {
            let reach = Vec3::splat(light.radius + light.half);
            let low = ((light.at - reach) / LIGHT_CELL).floor().as_ivec3();
            let high = ((light.at + reach) / LIGHT_CELL).floor().as_ivec3();
            for x in low.x..=high.x {
                for y in low.y..=high.y {
                    for z in low.z..=high.z {
                        cells
                            .entry(IVec3::new(x, y, z))
                            .or_default()
                            .push(index as u32);
                    }
                }
            }
        }
        LightGrid { lights, cells }
    }
}

/// Linear radiance directly from the lights' sum (no gamma ^2.2 distortion).
fn direct(sum: Vec3) -> Vec3 {
    (sum * LIVE_GAIN).max(Vec3::ZERO)
}

/// A light on the curve as a stored level.
fn stored_level(light: Vec3) -> Vec3 {
    light.max(Vec3::ZERO).powf(1.0 / GAMMA)
}

/// A value for each new texel of each lightmap, where it has one.
type Field = Vec<Vec<Option<Vec3>>>;

/// Runs `work` for each of `count` items on all cores, an item to a thread
/// at a time, and gives the first error.
fn each_parallel(count: usize, work: impl Fn(usize) -> Result<(), String> + Sync) -> Result<(), String> {
    let threads = std::thread::available_parallelism().map_or(4, usize::from).clamp(1, count.max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failed: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let item = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if item >= count {
                        return;
                    }
                    if let Err(error) = work(item) {
                        failed
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .get_or_insert(error);
                    }
                }
            });
        }
    });
    match failed.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner) {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// `each_parallel` over items of the given `sizes`, of which at most `most`
/// is worked on at a time. A thread takes the first item that still fits, and
/// an item larger than `most` runs alone.
fn each_parallel_within(most: usize, sizes: &[usize], work: impl Fn(usize) -> Result<(), String> + Sync) -> Result<(), String> {
    let left = std::sync::Mutex::new(((0..sizes.len()).collect::<Vec<usize>>(), 0usize));
    let freed = std::sync::Condvar::new();
    each_parallel(sizes.len(), |_| {
        let mut held = left.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let item = loop {
            let (items, used) = &mut *held;
            if let Some(at) = items.iter().position(|&item| *used == 0 || *used + sizes[item] <= most) {
                let item = items.remove(at);
                *used += sizes[item];
                break item;
            }
            held = freed.wait(held).unwrap_or_else(std::sync::PoisonError::into_inner);
        };
        drop(held);
        let done = work(item);
        left.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1 -= sizes[item];
        freed.notify_all();
        done
    })
}

/// Gives each texel without a value the mean of its neighbours that have
/// one, a ring at a time, `FILL_RINGS` times at most. Each round reads the
/// field as the last round left it, so its rows are filled on all cores at
/// once, with the same result as one row after the other.
fn fill(field: &mut [Option<Vec3>], w: usize, h: usize) {
    let threads = std::thread::available_parallelism().map_or(4, usize::from).max(1);
    let rows = h.div_ceil(threads).max(1);
    let mut next = field.to_vec();
    let mut before: &mut [Option<Vec3>] = field;
    let mut after: &mut [Option<Vec3>] = &mut next;
    let mut rounds = 0;
    for _ in 0..FILL_RINGS {
        let any = std::sync::atomic::AtomicBool::new(false);
        let read: &[Option<Vec3>] = before;
        std::thread::scope(|scope| {
            for (block, out) in after.chunks_mut(rows * w).enumerate() {
                let any = &any;
                scope.spawn(move || {
                    let first = block * rows;
                    for (row, out) in out.chunks_mut(w).enumerate() {
                        let y = first + row;
                        for (x, slot) in out.iter_mut().enumerate() {
                            *slot = read[y * w + x];
                            if slot.is_some() {
                                continue;
                            }
                            let (mut sum, mut count) = (Vec3::ZERO, 0.0f32);
                            for dy in -1i64..=1 {
                                for dx in -1i64..=1 {
                                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                                    if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                                        continue;
                                    }
                                    if let Some(value) = read[ny as usize * w + nx as usize] {
                                        sum += value;
                                        count += 1.0;
                                    }
                                }
                            }
                            if count > 0.0 {
                                *slot = Some(sum / count);
                                any.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                        }
                    }
                });
            }
        });
        if !any.into_inner() {
            break;
        }
        std::mem::swap(&mut before, &mut after);
        rounds += 1;
    }
    if rounds % 2 == 1 {
        // The last round's field is the copy: bring it back.
        let (filled, field): (&[Option<Vec3>], &mut [Option<Vec3>]) = (before, after);
        field.copy_from_slice(filled);
    }
}

/// The raw uncovered field of `values` at counted texels (before gutter dilation).
fn raw_field_of(maps: &[Stored], points: &[Point], counts: &[bool], values: &[Vec3]) -> Field {
    let mut field: Field = (maps.iter())
        .map(|map| vec![None; map.width * map.height * map.scale * map.scale])
        .collect();
    for (index, point) in points.iter().enumerate() {
        if counts[index] {
            field[point.map()][point.texel()] = Some(values[index]);
        }
    }
    field
}

/// The field of `values`, one for each texel, kept where the texel counts
/// and filled in around.
fn field_of(maps: &[Stored], points: &[Point], counts: &[bool], values: &[Vec3]) -> Field {
    let mut field = raw_field_of(maps, points, counts, values);
    for (map, values) in maps.iter().zip(&mut field) {
        fill(values, map.width * map.scale, map.height * map.scale);
    }
    field
}

/// The counted texels of each of `maps` lightmaps, by their numbers.
fn counted_by_map(maps: usize, points: &[Point], counts: &[bool]) -> Vec<Vec<usize>> {
    let mut by_map: Vec<Vec<usize>> = vec![Vec::new(); maps];
    for (index, point) in points.iter().enumerate().filter(|(index, _)| counts[*index]) {
        by_map[point.map()].push(index);
    }
    by_map
}

/// A set of linear lightmaps, one value for each texel: its light, the share
/// of the suns that reaches the texel (1 when left out), and the main way of
/// its light with how much of the light comes that way.
struct LinearSet<'a> {
    light: &'a [Vec3],
    sunlit: Option<&'a [f32]>,
    ways: Option<(&'a [Vec3], &'a [f32])>,
}

/// How hard a set's files are compressed: its `.klm` and its `.png`. A bake
/// read once in the editor is written the fastest way (`fast`). The files
/// hold the same texels.
fn file_levels(fast: bool) -> (u8, image::codecs::png::CompressionType) {
    match fast {
        true => (asset_odyssey::lightmap::KLM_DEFLATE_FAST, image::codecs::png::CompressionType::Fast),
        false => (asset_odyssey::lightmap::KLM_DEFLATE, image::codecs::png::CompressionType::Best),
    }
}

/// How many rings of texels round its surfaces a linear lightmap fills.
const LINEAR_RINGS: usize = 8;

/// Writes lightmap `map`, number `number`, of `set` into the folder `out` as
/// a `.klm` and a `.dir.png`, from its counted texels `texels`.
fn write_linear(
    out: &Path,
    (map, number, texels): (&Stored, usize, &[usize]),
    points: &[Point],
    rings: &gpu::Rings,
    set: &LinearSet,
    (klm_level, png_level): (u8, image::codecs::png::CompressionType),
) -> Result<(), String> {
    let (w, h) = (map.width * map.scale, map.height * map.scale);
    let mut pixels = vec![[0.0f32, 0.0, 0.0, 1.0]; w * h];
    let mut valid = vec![false; w * h];
    if let Some(sunlit) = set.sunlit {
        let mut shares = vec![[1.0f32]; w * h];
        for &index in texels {
            shares[points[index].texel()] = [sunlit[index]];
            valid[points[index].texel()] = true;
        }
        rings.fill(number, w, &mut shares, &mut valid, FILL_RINGS);
        pixels.iter_mut().zip(&shares).for_each(|(pixel, [share])| pixel[3] = *share);
        valid.fill(false);
    }
    for &index in texels {
        let texel = points[index].texel();
        let light = set.light[index].max(Vec3::ZERO);
        pixels[texel] = [light.x, light.y, light.z, pixels[texel][3]];
        valid[texel] = true;
    }
    rings.fill(number, w, &mut pixels, &mut valid, LINEAR_RINGS);
    let encoded = asset_odyssey::lightmap::encode_klm_at(w as u32, h as u32, &pixels, None, klm_level)
        .map_err(|error| format!("{}: {error}", map.name))?;
    drop((pixels, valid));
    let path = out.join(format!("{}.klm", map.name));
    std::fs::write(&path, encoded).map_err(|error| format!("{}: {error}", path.display()))?;
    let _ = std::fs::remove_file(out.join(format!("{}.png", map.name)));
    let Some((dir_vecs, dir_strengths)) = set.ways else {
        return Ok(());
    };
    let mut dir_px = vec![[0.0f32; 4]; w * h];
    let mut dir_valid = vec![false; w * h];
    for &index in texels {
        let (texel, d) = (points[index].texel(), dir_vecs[index]);
        dir_px[texel] = [d.x, d.y, d.z, dir_strengths[index]];
        dir_valid[texel] = true;
    }
    rings.fill(number, w, &mut dir_px, &mut dir_valid, LINEAR_RINGS);
    // Directional lightmaps encode smooth low-frequency incident direction;
    // half-resolution (e.g. 128x128) is visually identical under bilinear
    // filtering and cuts `.dir.png` storage by ~63%.
    let dw = (w / 2).max(1);
    let dh = (h / 2).max(1);
    let mut picture = image::RgbaImage::new(dw as u32, dh as u32);
    for y in 0..dh {
        let sy0 = (y * 2).min(h - 1);
        let sy1 = (y * 2 + 1).min(h - 1);
        for x in 0..dw {
            let sx0 = (x * 2).min(w - 1);
            let sx1 = (x * 2 + 1).min(w - 1);
            let mut sum = [0.0f32; 4];
            let mut n = 0.0f32;
            for &(sx, sy) in &[(sx0, sy0), (sx1, sy0), (sx0, sy1), (sx1, sy1)] {
                let idx = sy * w + sx;
                if dir_valid[idx] {
                    let p = dir_px[idx];
                    sum[0] += p[0];
                    sum[1] += p[1];
                    sum[2] += p[2];
                    sum[3] += p[3];
                    n += 1.0;
                }
            }
            let rgba = if n > 0.0 {
                asset_odyssey::lightmap::encode_dir_pixel([sum[0] / n, sum[1] / n, sum[2] / n], sum[3] / n)
            } else {
                [128, 255, 128, 0]
            };
            picture.put_pixel(x as u32, y as u32, image::Rgba(rgba));
        }
    }
    let dir_path = out.join(format!("{}.dir.png", map.name));
    let file = std::fs::File::create(&dir_path).map_err(|error| format!("{}: {error}", dir_path.display()))?;
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        std::io::BufWriter::new(file),
        png_level,
        image::codecs::png::FilterType::Adaptive,
    );
    image::ImageEncoder::write_image(encoder, picture.as_raw(), dw as u32, dh as u32, image::ExtendedColorType::Rgba8)
        .map_err(|error| format!("{}: {error}", dir_path.display()))
}

/// Writes each set into `folder/<name>`. Sets keeping stored texels (`a/`)
/// write PNGs at `1 / GAIN`; linear sets (`b/`) write `KJK2` `.klm`
/// (`Rgba16Float`, mip-0 byte-shuffled delta + deflate, island-padded) holding
/// unclamped linear HDR RGB and sunlit share alpha, plus optional
/// `<name>.dir.png` half-resolution dominant incident light direction companion
/// maps.
#[allow(clippy::type_complexity)]
fn write_sets(
    resolver: &Resolver,
    (maps, points, counts, rings): (&[Stored], &[Point], &[bool], &gpu::Rings),
    unwalked: &[String],
    folder: &Path,
    sets: &[(&str, &[Vec3], bool)],
    (sunlit, dir_maps): (Option<&[f32]>, Option<(&[Vec3], &[f32])>),
    (stored_backdrop, fast): (bool, bool),
) -> Result<(), String> {
    let (klm_level, png_level) = file_levels(fast);
    let laps = std::env::var_os("KJK_BAKE_LAPS").is_some();
    let by_map = counted_by_map(maps.len(), points, counts);
    for &(name, shown, keep_stored) in sets {
        let started = std::time::Instant::now();
        let out = folder.join(name);
        std::fs::create_dir_all(&out).map_err(|error| format!("{}: {error}", out.display()))?;
        if !keep_stored {
            let set = LinearSet { light: shown, sunlit, ways: dir_maps };
            each_parallel(maps.len(), |number| {
                write_linear(&out, (&maps[number], number, &by_map[number]), points, rings, &set, (klm_level, png_level))
            })?;
        } else {
            let field = field_of(maps, points, counts, shown);
            each_parallel(maps.len(), |number| {
                let (map, values) = (&maps[number], &field[number]);
                let (w, h) = (map.width * map.scale, map.height * map.scale);
                let mut picture = image::RgbaImage::new(w as u32, h as u32);
                for y in 0..h {
                    for x in 0..w {
                        let uv = Vec2::new((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                        let [r, g, b, a] = map.sample(uv);
                        let value = values[y * w + x].unwrap_or(Vec3::new(r, g, b) / 2.0);
                        let [r, g, b] = (value / GAIN).to_array().map(to_byte);
                        picture.put_pixel(x as u32, y as u32, image::Rgba([r, g, b, to_byte(a)]));
                    }
                }
                let path = out.join(format!("{}.png", map.name));
                picture
                    .save(&path)
                    .map_err(|error| format!("{}: {error}", path.display()))?;
                Ok(())
            })?;
        }
        if !keep_stored {
            let stored_file = out.join(kjk_game::stored_fill::STORED_FILE);
            let _ = std::fs::remove_file(&stored_file);
            if stored_backdrop {
                let named: Vec<&str> = (unwalked.iter())
                    .filter(|name| read_stored(resolver, name).is_some())
                    .map(String::as_str)
                    .collect();
                for name in &named {
                    let _ = std::fs::remove_file(out.join(format!("{name}.png")));
                    let _ = std::fs::remove_file(out.join(format!("{name}.klm")));
                    let _ = std::fs::remove_file(out.join(format!("{name}.dir.png")));
                }
                std::fs::write(&stored_file, kjk_game::stored_fill::stored_text(named))
                    .map_err(|error| format!("{}: {error}", stored_file.display()))?;
            }
            if laps {
                eprintln!("  set {name}: {:.3} seconds", started.elapsed().as_secs_f64());
            }
            continue;
        }
        for name in unwalked {
            let Some(stored) = read_stored(resolver, name) else {
                continue;
            };
            let mut picture = image::RgbaImage::new(stored.width as u32, stored.height as u32);
            for (i, [r, g, b, a]) in stored.texels.iter().enumerate() {
                let [r, g, b, a] = [r, g, b, a].map(|v| f32::from(*v) / 255.0);
                let [r, g, b] = [r, g, b].map(|v| to_byte(v / 2.0 / GAIN));
                picture.put_pixel(
                    (i % stored.width) as u32,
                    (i / stored.width) as u32,
                    image::Rgba([r, g, b, to_byte(a)]),
                );
            }
            let path = out.join(format!("{name}.png"));
            picture
                .save(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
        if laps {
            eprintln!("  set {name}: {:.3} seconds", started.elapsed().as_secs_f64());
        }
    }
    Ok(())
}

/// Whether each case, given as its name, what it got and what it must get,
/// got what it must.
#[cfg(feature = "probes")]
fn all_as_wanted<T: PartialEq + std::fmt::Debug>(cases: &[(&str, T, T)]) -> Result<String, String> {
    sim::probe::check(
        cases.iter().all(|(_, got, want)| got == want),
        (cases.iter())
            .map(|(name, got, want)| format!("{name}: {got:?} (expected {want:?})"))
            .collect::<Vec<_>>()
            .join("; "),
    )
}

/// A mod's folder made for a probe, removed when dropped.
#[cfg(feature = "probes")]
struct ProbeMod(PathBuf);

#[cfg(feature = "probes")]
impl ProbeMod {
    /// The folder of the probe `name`, with one file `override/a.txt`.
    fn new(name: &str) -> Result<ProbeMod, String> {
        let folder = std::env::temp_dir().join(format!("kjk-open-bake-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let made = ProbeMod(folder);
        made.save("override/a.txt", "one")?;
        Ok(made)
    }

    fn save(&self, file: &str, text: &str) -> Result<(), String> {
        let path = self.0.join(file);
        (path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or(Ok(()), std::fs::create_dir_all))
        .and_then(|()| std::fs::write(&path, text))
        .map_err(|error| format!("{}: {error}", path.display()))
    }

    fn mods(&self) -> Vec<record::ModSource> {
        vec![record::ModSource::Dir(self.0.clone())]
    }
}

#[cfg(feature = "probes")]
impl Drop for ProbeMod {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The print of a mod's files (`OpenedFrom`) changes when a file that a bake
/// reads changes, also when its size stays the same right after it was
/// read. It stays the same when a file is saved again with the same bytes,
/// and for the kept bakes and kjk Studio's own files.
#[cfg(feature = "probes")]
fn an_open_bake_sees_each_file_it_reads_change() -> Result<String, String> {
    let folder = ProbeMod::new("print")?;
    let mods = folder.mods();
    let mut print = OpenedFrom::default();
    let mut before = print.of(None, &mods);
    let mut cases = Vec::new();
    for (name, file, text, must_change) in [
        ("the same bytes again", "override/a.txt", "one", false),
        ("other bytes of the same size", "override/a.txt", "two", true),
        ("a new file", "override/b.txt", "new", true),
        ("a kept bake", "Bakes/danm13/lm0.klm", "new", false),
        ("a folder named bakes deeper in the mod", "override/bakes/a.txt", "new", true),
        ("a file of kjk Studio's own", ".kjk-studio/project.toml", "new", false),
    ] {
        folder.save(file, text)?;
        let now = print.of(None, &mods);
        cases.push((name, first_changed(&before, &now).is_some(), must_change));
        before = now;
    }
    all_as_wanted(&cases)
}

/// A module whose files change while it opens is opened again
/// (`open_settled`), until they stay the same or it was opened
/// `OPENINGS_MOST` times. Each case is whether it opened, and how often.
#[cfg(feature = "probes")]
fn a_module_is_opened_again_until_its_files_are_settled() -> Result<String, String> {
    let folder = ProbeMod::new("settled")?;
    // Opens the module while a file is saved in each of its first `saves`
    // openings.
    let opened = |saves: usize| {
        let mut openings = 0;
        let result = open_settled((&mut OpenedFrom::default(), &mut Some(folder.mods())), None, || {
            openings += 1;
            if openings <= saves {
                folder.save("override/a.txt", &format!("save {openings} of {saves}"))?;
            }
            Ok(((), folder.mods()))
        });
        (result.is_ok(), openings)
    };
    all_as_wanted(&[
        ("no file saved", opened(0), (true, 1)),
        ("a file saved during the first opening", opened(1), (true, 2)),
        ("a file saved during every opening", opened(usize::MAX), (false, OPENINGS_MOST)),
    ])
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use asset_odyssey::texture::{Blending, TextureFacts};
    use sim::probe::check;

    let envmap = TextureFacts {
        alpha: true,
        envmap: Some("cm_manaan".into()),
        ..Default::default()
    };
    let bumpmap = TextureFacts {
        alpha: true,
        bumpmap: Some("lma_bump".into()),
        ..Default::default()
    };
    let non_alpha = TextureFacts {
        alpha: false,
        ..Default::default()
    };
    let layer = TextureFacts {
        alpha: true,
        ..Default::default()
    };
    let water = TextureFacts {
        alpha: true,
        envmap: Some("cm_mfount".into()),
        bumpmap: Some("lma_water".into()),
        water_alpha: Some(0.5),
        ..Default::default()
    };
    let ocean = TextureFacts {
        alpha: true,
        envmap: Some("cm_manaan".into()),
        water_alpha: Some(1.0),
        ..Default::default()
    };
    let decal = TextureFacts {
        alpha: true,
        decal: true,
        ..Default::default()
    };
    let additive = TextureFacts {
        alpha: true,
        blending: Blending::Additive,
        ..Default::default()
    };
    let light_panel = TextureFacts {
        decal: true,
        ..Default::default()
    };

    let c1 = effective_coverage(&envmap, 0.25);
    let c2 = effective_coverage(&bumpmap, 0.30);
    let c3 = effective_coverage(&non_alpha, 0.5);
    let c4 = effective_coverage(&layer, 0.4);
    let c5 = effective_coverage(&water, 0.9);
    let c6 = effective_coverage(&ocean, 0.4);
    let c7 = effective_coverage(&decal, 0.95);
    let c8 = effective_coverage(&additive, 0.95);

    // Each case's name, whether the pixel stops light, and whether it must.
    let stopped = [
        ("a light panel, a decal with no alpha", stops_light(&light_panel, 0), true),
        ("a solid pixel of a decal with alpha", stops_light(&decal, 255), true),
        ("a clear pixel of a decal with alpha", stops_light(&decal, 0), false),
        ("a solid pixel of a layer", stops_light(&layer, 255), true),
        ("a clear pixel of a layer", stops_light(&layer, 0), false),
        ("a dull pixel of an envmapped wall", stops_light(&envmap, 0), true),
        ("an added glow", stops_light(&additive, 255), false),
        ("translucent water", stops_light(&water, 255), false),
        ("an opaque ocean", stops_light(&ocean, 0), true),
    ];

    // The scales `fit_field` leaves to square lightmaps given as (side,
    // scale), with `middles` triangles, on a card that binds at most `most`
    // bytes of one buffer.
    const MIB: usize = 1 << 20;
    let fit_claimed = |sides: &[(usize, usize)], middles: usize, most: usize, part: usize| -> Vec<usize> {
        let mut maps: Vec<Stored> = (sides.iter())
            .map(|&(side, scale)| Stored {
                name: format!("map{side}"),
                width: side,
                height: side,
                texels: Vec::new(),
                flat: None,
                clamp: false,
                scale,
                prop: None,
                room: None,
                unlit_room: None,
            })
            .collect();
        fit_field("probe", &mut maps, middles, most, |maps| {
            maps.iter().map(|map| map.width * map.height * map.scale * map.scale).sum::<usize>() / part
        });
        maps.iter().map(|map| map.scale).collect()
    };
    let fit = |sides: &[(usize, usize)], middles: usize, most: usize| fit_claimed(sides, middles, most, 1);
    // Each case's name, the scales it got, and the scales it must get.
    // 65,536 new texels take 1 MiB of light at 16 bytes each, but 4 MiB of
    // results at 64 bytes each.
    let fitted = [
        ("an area that fits keeps its scale", fit(&[(64, 4)], 0, 4 * MIB), vec![4]),
        ("a place takes 64 bytes, not 16", fit(&[(64, 4)], 0, 2 * MIB), vec![2]),
        ("the triangles' middles are places too", fit(&[(64, 4)], 32_768, 4 * MIB), vec![2]),
        ("texels on no triangle take no place", fit_claimed(&[(64, 4)], 0, 2 * MIB, 4), vec![4]),
        ("only the longest lightmaps lose texels", fit(&[(64, 4), (32, 4)], 0, 3 * MIB), vec![2, 4]),
    ];

    let rgba = vec![
        255, 0, 0, 0, // matte red
        255, 0, 0, 0, // matte red
        255, 0, 0, 0, // matte red
        0, 0, 255, 255, // metallic blue trim
    ];
    let envmap_tex = TextureIr {
        width: 2,
        height: 2,
        encoding: Encoding::Rgba8,
        mips: vec![rgba.clone()],
        cube: false,
        frames: 1,
        facts: TextureFacts {
            alpha: true,
            envmap: Some("cm_baremetal".into()),
            ..TextureFacts::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    let opacity_tex = TextureIr {
        width: 2,
        height: 2,
        encoding: Encoding::Rgba8,
        mips: vec![rgba],
        cube: false,
        frames: 1,
        facts: TextureFacts {
            alpha: true,
            ..TextureFacts::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    let env_mean = texture_mean(&envmap_tex);
    let op_mean = texture_mean(&opacity_tex);
    let mean_ok = matches!(
        (env_mean, op_mean),
        (Some((env_c, env_cov)), Some((op_c, op_cov)))
            if env_cov == 1.0
                && env_c.x > 0.7
                && env_c.z < 0.3
                && (op_cov - 0.25).abs() < 1e-6
                && op_c.x < 1e-5
                && op_c.z > 0.99
    );

    vec![
        (
            "envmap_and_bumpmap_alpha_masks_stay_solid_occluders",
            check(
                c1 == 1.0 && c2 == 1.0,
                format!("envmap={c1:.2}, bumpmap={c2:.2} (expected 1.0)"),
            ),
        ),
        (
            "non_alpha_and_opaque_ocean_stay_solid_while_layers_do_not",
            check(
                c3 == 1.0
                    && (c4 - 0.4).abs() < 1e-6
                    && c5 == 0.0
                    && c6 == 1.0
                    && c7 == 0.0
                    && c8 == 0.0,
                format!(
                    "non_alpha={c3:.2}, layer={c4:.2}, water={c5:.2}, ocean={c6:.2}, decal={c7:.2}, additive={c8:.2}"
                ),
            ),
        ),
        (
            "fit_field_counts_every_place_against_the_cards_limit",
            all_as_wanted(&fitted),
        ),
        (
            "light_stops_at_the_pixels_the_game_draws_solid",
            all_as_wanted(&stopped),
        ),
        (
            "an_open_bake_sees_each_file_it_reads_change",
            an_open_bake_sees_each_file_it_reads_change(),
        ),
        (
            "a_module_is_opened_again_until_its_files_are_settled",
            a_module_is_opened_again_until_its_files_are_settled(),
        ),
        (
            "texture_mean_only_weights_diffuse_by_opacity_alpha",
            check(
                mean_ok,
                format!("env_mean={env_mean:?}, op_mean={op_mean:?}"),
            ),
        ),
    ]
}

