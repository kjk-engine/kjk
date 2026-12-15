//! An area's remaster data: the file of each remaster system that belongs
//! to one area, read from the profile's mods.
//!
//! The systems are the flora (`flora/<area>.toml` and its sheet of plant
//! pictures), the look (`looks/<area>.toml` and the picture of the area's
//! surroundings, `env/<area>.png`), the light file (`lights/<area>.toml`)
//! the replacements of rooms and models (`rooms/<room>.glb` and
//! `models/<model>.glb`), and the rock walls with their baked shapes
//! (`surface/materials.toml`, `surface/shapes/<area>.bin`). For each file the latest mod in the load order
//! that has one wins. An area without any of them is drawn as kjk main
//! draws it.
//!
//! Callers use two calls. `AreaData::load` reads every system's files for
//! the area when the area loads. `AreaData::reload` reads them again while
//! kjk runs, keeps what changed and says which systems changed
//! (`Changed`). Each caller then applies the change: kjk Studio's agent
//! link, the perf server and, later, a file watcher in the game.
//!
//! Each system is one part of the module (`Part`). A part reads its own
//! files and gives a print of them, and a reload compares the prints. A
//! new system, such as the rocks, is a new part, and the two calls stay as
//! they are.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use record::ModSource;

use crate::level_data::{LevelData, ModFileRef};
use crate::look_file::Look;

/// A remaster system whose files the area data holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum System {
    Flora,
    Look,
    Lights,
    Replacements,
    Ground,
    Walls,
}

impl System {
    /// Its name, as the reload commands answer it.
    pub fn name(self) -> &'static str {
        match self {
            System::Flora => "flora",
            System::Look => "look",
            System::Lights => "lights",
            System::Replacements => "replacements",
            System::Ground => "ground",
            System::Walls => "walls",
        }
    }
}

/// The systems whose files changed in a reload (`AreaData::reload`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changed(Vec<System>);

impl Changed {
    /// Whether no system changed.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether `system` changed.
    pub fn has(&self, system: System) -> bool {
        self.0.contains(&system)
    }

    /// Whether the flora changed and no other system did.
    pub fn only_flora(&self) -> bool {
        self.0 == [System::Flora]
    }

    /// The systems that changed, in a fixed order.
    pub fn systems(&self) -> &[System] {
        &self.0
    }

    /// The names of the systems that changed, joined by commas, or
    /// "nothing".
    pub fn names(&self) -> String {
        if self.0.is_empty() {
            return "nothing".into();
        }
        let names: Vec<&str> = self.0.iter().map(|system| system.name()).collect();
        names.join(", ")
    }
}

/// An area's remaster data, read from the profile's mods.
#[derive(Clone, Default)]
pub struct AreaData {
    /// The area's name in lower case.
    area: String,
    /// The profile's mods, in load order.
    mods: Arc<[ModSource]>,
    flora: FloraPart,
    look: LookPart,
    lights: LightsPart,
    replacements: ReplacementsPart,
    ground: GroundPart,
    walls: WallsPart,
}

impl AreaData {
    /// Reads the files of every remaster system for area `area` from the
    /// mods of `level_data`'s profile.
    pub fn load(level_data: &LevelData, area: &str) -> AreaData {
        let area = area.trim().to_ascii_lowercase();
        let mods: Arc<[ModSource]> = level_data.mods.clone().into();
        let data = AreaData {
            flora: FloraPart::read(&mods, &area),
            look: LookPart::read(&mods, &area),
            lights: LightsPart::read(&mods, &area),
            replacements: ReplacementsPart::read(&mods, &area),
            ground: GroundPart::read(&mods, &area),
            walls: WallsPart::read(&mods, &area),
            area,
            mods,
        };
        bevy::log::info!(
            "area data: {} from {} mods: flora {}, look {}, lights {}, {} replacements, ground {}",
            data.area,
            data.mods.len(),
            data.flora.file.is_some(),
            data.look.look.is_some(),
            data.lights.text.is_some(),
            data.replacements.files.len(),
            data.ground.file.is_some()
        );
        data
    }

    /// Reads the files again, keeps the systems whose files changed, and
    /// says which they are.
    pub fn reload(&mut self) -> Changed {
        let mut changed = Vec::new();
        renew(&mut self.flora, &self.mods, &self.area, &mut changed);
        renew(&mut self.look, &self.mods, &self.area, &mut changed);
        renew(&mut self.lights, &self.mods, &self.area, &mut changed);
        renew(&mut self.replacements, &self.mods, &self.area, &mut changed);
        renew(&mut self.ground, &self.mods, &self.area, &mut changed);
        renew(&mut self.walls, &self.mods, &self.area, &mut changed);
        changed.sort();
        Changed(changed)
    }

    /// The area's name in lower case.
    pub fn area(&self) -> &str {
        &self.area
    }

    /// The area's flora at the Grass Density setting `density` (1 Normal, 2
    /// Dense, 4 Very Dense), or none when it has no flora file. A file that
    /// does not read is logged, and the area draws KOTOR's own grass.
    pub fn flora(&self, density: f32) -> Option<crate::flora::Flora> {
        let (root, file) = self.flora.file.as_ref()?;
        match crate::flora::Flora::read(root, file, density) {
            Ok(flora) => {
                bevy::log::info!(
                    "flora: {} from {} ({} kinds, {} layers)",
                    self.area,
                    flora.file.display(),
                    flora.kinds.len(),
                    flora.layers.len()
                );
                Some(flora)
            }
            Err(why) => {
                bevy::log::warn!("flora: {}: {why}", file.display());
                None
            }
        }
    }

    /// The area's look file (`look_file`), when it has one that parses.
    pub fn look(&self) -> Option<Arc<Look>> {
        self.look.look.clone()
    }

    /// The picture of the area's surroundings (`surroundings`), when a mod
    /// has one.
    pub fn surroundings_file(&self) -> Option<&ModFileRef> {
        self.look.surroundings.as_ref()
    }

    /// The text of the area's light file (`fitted_lights`), when a mod has
    /// one.
    pub fn light_file(&self) -> Option<&str> {
        self.lights.text.as_deref()
    }

    /// Whether a mod has a ground file for the area (`ground`).
    pub fn has_ground(&self) -> bool {
        self.ground.file.is_some()
    }

    /// The area's ground file (`ground`), or none when no mod has one. A
    /// file that does not read is logged, and the area's floors draw as
    /// before.
    pub fn ground(&self) -> Option<crate::ground::Ground> {
        let file = self.ground.file.as_ref()?;
        crate::ground::Ground::read(file)
            .inspect(|g| {
                bevy::log::info!(
                    "ground: {} from {} ({} layers)",
                    self.area,
                    file.display(),
                    g.layers.len()
                )
            })
            .inspect_err(|why| bevy::log::warn!("ground: {}: {why}", file.display()))
            .ok()
    }

    /// The rock walls (`surface_walls`): the first rock of the latest mod's
    /// material file, with its pictures, or none when no mod has one. A file
    /// that does not read is logged, and the walls draw as before.
    pub fn walls(&self) -> Option<Arc<crate::surface_walls::AreaWalls>> {
        let file = self.walls.file.as_ref()?;
        crate::surface_walls::Materials::read(file)
            .and_then(|m| crate::surface_walls::AreaWalls::load(&m))
            .inspect(|w| {
                if let Some(w) = w {
                    bevy::log::info!(
                        "walls: rock `{}` from {} on {:?}",
                        w.rock.name,
                        file.display(),
                        w.rock.textures
                    );
                }
            })
            .inspect_err(|why| bevy::log::warn!("walls: {}: {why}", file.display()))
            .ok()
            .flatten()
            .map(Arc::new)
    }

    /// The rock of the walls (`surface_walls`): the first rock of the latest
    /// mod's material file, without its pictures, or none when no mod has
    /// one.
    pub fn rock(&self) -> Result<Option<crate::surface_walls::Rock>, String> {
        let Some(file) = self.walls.file.as_ref() else {
            return Ok(None);
        };
        let materials = crate::surface_walls::Materials::read(file)
            .map_err(|why| format!("{}: {why}", file.display()))?;
        Ok(materials.rocks.first().cloned())
    }

    /// The area's bake of its rock walls' shapes (`wall_bake`), in the latest
    /// mod folder that has one.
    pub fn wall_bake_file(&self) -> Option<&Path> {
        self.walls.bake.as_deref()
    }

    /// The file that replaces room (`is_room`) or model `name`
    /// (`replacement`), when a mod has one.
    pub fn replacement_file(&self, name: &str, is_room: bool) -> Option<&ModFileRef> {
        let folder = if is_room { "rooms" } else { "models" };
        let key = format!("{folder}/{}.glb", name.trim().to_ascii_lowercase());
        self.replacements.files.get(&key)
    }
}

/// One system's files for an area: read from the mods, with a print of
/// what was read.
trait Part: Sized {
    const SYSTEM: System;
    fn read(mods: &[ModSource], area: &str) -> Self;
    fn print(&self) -> u64;
}

/// Reads `part` again into its place, and notes its system in `changed`
/// when its files changed.
fn renew<P: Part>(part: &mut P, mods: &[ModSource], area: &str, changed: &mut Vec<System>) {
    let fresh = P::read(mods, area);
    if fresh.print() != part.print() {
        *part = fresh;
        changed.push(P::SYSTEM);
    }
}

/// The latest of `mods` that holds `folder/<area>.<ext>`, with that file.
fn latest_file(mods: &[ModSource], folder: &str, area: &str, ext: &str) -> Option<ModFileRef> {
    let wanted = format!("{folder}/{area}.{ext}");
    mods.iter().rev().find_map(|source| {
        let names = source.list_subdir(folder, ext).ok()?;
        let path = names
            .into_iter()
            .find(|name| name.eq_ignore_ascii_case(&wanted))?;
        Some(ModFileRef {
            source: source.clone(),
            path,
        })
    })
}

/// The text of `file`, or why it does not read.
fn text_of(file: &ModFileRef) -> Result<String, String> {
    file.read()
        .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".into()))
}

/// A print of a file by its place, size and time: for pictures and models,
/// which are too big to read for a print.
fn stamp(file: &ModFileRef, hasher: &mut DefaultHasher) {
    file.label().hash(hasher);
    file.modified().hash(hasher);
    if let ModSource::Dir(root) = &file.source {
        std::fs::metadata(root.join(&file.path))
            .map(|meta| meta.len())
            .ok()
            .hash(hasher);
    }
}

/// A print of a file on disk by its place, size and time.
fn stamp_path(path: &Path, hasher: &mut DefaultHasher) {
    path.hash(hasher);
    let meta = std::fs::metadata(path).ok();
    meta.as_ref().map(std::fs::Metadata::len).hash(hasher);
    meta.and_then(|meta| meta.modified().ok()).hash(hasher);
}

/// The flora file (`flora`): `flora/<area>.toml`, or its test variant
/// `flora/<area>.<variant>.toml` when `KJK_FLORA_VARIANT` names one, in the
/// latest mod folder that has one. A flora file names its sheet of plant
/// pictures by a path inside its mod, so only a mod folder on disk is
/// read. A packed mod's flora is not read yet.
#[derive(Clone, Default)]
struct FloraPart {
    /// The mod folder and the file.
    file: Option<(PathBuf, PathBuf)>,
    print: u64,
}

impl Part for FloraPart {
    const SYSTEM: System = System::Flora;

    fn read(mods: &[ModSource], area: &str) -> FloraPart {
        // Through `live_env`, so the perf server can switch it.
        let variant = crate::live_env::var("KJK_FLORA_VARIANT").filter(|v| !v.is_empty());
        let file = mods.iter().rev().find_map(|source| {
            let ModSource::Dir(root) = source else {
                return None;
            };
            crate::flora::file_of(root, area, variant.as_deref()).map(|file| (root.clone(), file))
        });
        let mut hasher = DefaultHasher::new();
        if let Some((root, file)) = &file {
            file.hash(&mut hasher);
            // Every flora file of the folder, as one may name another
            // (`same_as`), and the sheet the chosen one draws from.
            if let Ok(names) = ModSource::Dir(root.clone()).list_subdir("flora", "toml") {
                for name in names {
                    name.hash(&mut hasher);
                    std::fs::read(root.join(&name)).ok().hash(&mut hasher);
                }
            }
            if let Ok(flora) = crate::flora::Flora::read(root, file, 1.0) {
                stamp_path(&flora.sheet, &mut hasher);
            }
        }
        FloraPart {
            file,
            print: hasher.finish(),
        }
    }

    fn print(&self) -> u64 {
        self.print
    }
}

/// The ground file (`ground`): `ground/<area>.toml` in the latest mod
/// folder that has one. Its layers name pictures inside their mod, so only a
/// mod folder on disk is read.
#[derive(Clone, Default)]
struct GroundPart {
    file: Option<PathBuf>,
    print: u64,
}

impl Part for GroundPart {
    const SYSTEM: System = System::Ground;

    fn read(mods: &[ModSource], area: &str) -> GroundPart {
        let file = mods.iter().rev().find_map(|source| {
            let ModSource::Dir(root) = source else {
                return None;
            };
            crate::ground::file_of(root, area)
        });
        let mut hasher = DefaultHasher::new();
        if let Some(file) = &file {
            file.hash(&mut hasher);
            std::fs::read(file).ok().hash(&mut hasher);
        }
        GroundPart {
            file,
            print: hasher.finish(),
        }
    }

    fn print(&self) -> u64 {
        self.print
    }
}

/// The material file of the rock walls (`surface/materials.toml`,
/// `surface_walls`), game-wide, with the pictures it names, and the area's
/// bake of the walls' shapes (`surface/shapes/<area>.bin`, `wall_bake`).
#[derive(Clone, Default)]
struct WallsPart {
    file: Option<PathBuf>,
    bake: Option<PathBuf>,
    print: u64,
}

impl Part for WallsPart {
    const SYSTEM: System = System::Walls;

    fn read(mods: &[ModSource], area: &str) -> WallsPart {
        let file = mods.iter().rev().find_map(|source| {
            let ModSource::Dir(root) = source else {
                return None;
            };
            crate::surface_walls::file_of(root)
        });
        let bake = mods.iter().rev().find_map(|source| {
            let ModSource::Dir(root) = source else {
                return None;
            };
            Some(crate::wall_bake::file_in(root, area)).filter(|path| path.is_file())
        });
        let mut hasher = DefaultHasher::new();
        if let Some(bake) = &bake {
            stamp_path(bake, &mut hasher);
        }
        if let Some(file) = &file {
            file.hash(&mut hasher);
            std::fs::read(file).ok().hash(&mut hasher);
            if let Ok(m) = crate::surface_walls::Materials::read(file) {
                for rock in &m.rocks {
                    let optional = [
                        &rock.macro_picture,
                        &rock.macro_pbr,
                        &rock.moss_picture,
                        &rock.moss_pbr,
                    ];
                    for path in [&rock.picture, &rock.pbr]
                        .into_iter()
                        .chain(optional.into_iter().flatten())
                    {
                        stamp_path(path, &mut hasher);
                    }
                }
            }
        }
        WallsPart {
            file,
            bake,
            print: hasher.finish(),
        }
    }

    fn print(&self) -> u64 {
        self.print
    }
}

/// The look file (`looks/<area>.toml`, `look_file`) and the picture of the
/// area's surroundings (`env/<area>.png`, `surroundings`), which the look
/// file tunes.
#[derive(Clone, Default)]
struct LookPart {
    look: Option<Arc<Look>>,
    surroundings: Option<ModFileRef>,
    print: u64,
}

impl Part for LookPart {
    const SYSTEM: System = System::Look;

    fn read(mods: &[ModSource], area: &str) -> LookPart {
        let mut hasher = DefaultHasher::new();
        let look = latest_file(mods, "looks", area, "toml").and_then(|file| {
            let text = text_of(&file)
                .inspect_err(|why| bevy::log::warn!("look file {}: {why}", file.label()))
                .ok()?;
            text.hash(&mut hasher);
            Look::parse(&text)
                .inspect(|_| bevy::log::info!("look file: {}", file.label()))
                .inspect_err(|why| bevy::log::warn!("look file {}: {why}", file.label()))
                .ok()
                .map(Arc::new)
        });
        let surroundings = latest_file(mods, "env", area, "png");
        if let Some(file) = &surroundings {
            stamp(file, &mut hasher);
        }
        LookPart {
            look,
            surroundings,
            print: hasher.finish(),
        }
    }

    fn print(&self) -> u64 {
        self.print
    }
}

/// The light file (`lights/<area>.toml`, `fitted_lights`).
#[derive(Clone, Default)]
struct LightsPart {
    text: Option<String>,
    print: u64,
}

impl Part for LightsPart {
    const SYSTEM: System = System::Lights;

    fn read(mods: &[ModSource], area: &str) -> LightsPart {
        let text = latest_file(mods, "lights", area, "toml").and_then(|file| {
            text_of(&file)
                .inspect_err(|why| bevy::log::warn!("light file {}: {why}", file.label()))
                .ok()
        });
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        LightsPart {
            text,
            print: hasher.finish(),
        }
    }

    fn print(&self) -> u64 {
        self.print
    }
}

/// The replacements of rooms and models (`rooms/<room>.glb` and
/// `models/<model>.glb`, `replacement`), keyed by that path in lower case.
/// A model may stand in any area, so every replacement of the mods is held.
#[derive(Clone, Default)]
struct ReplacementsPart {
    files: BTreeMap<String, ModFileRef>,
    print: u64,
}

impl Part for ReplacementsPart {
    const SYSTEM: System = System::Replacements;

    fn read(mods: &[ModSource], _area: &str) -> ReplacementsPart {
        let mut files: BTreeMap<String, ModFileRef> = BTreeMap::new();
        for source in mods {
            for folder in ["rooms", "models"] {
                let Ok(names) = source.list_subdir(folder, "glb") else {
                    continue;
                };
                for rel in names {
                    let key = rel.to_ascii_lowercase();
                    let Some(name) = key
                        .strip_prefix(folder)
                        .and_then(|rest| rest.strip_prefix('/'))
                        .and_then(|rest| rest.strip_suffix(".glb"))
                    else {
                        continue;
                    };
                    if name.is_empty() || name.contains('/') {
                        continue;
                    }
                    files.insert(
                        key.clone(),
                        ModFileRef {
                            source: source.clone(),
                            path: rel,
                        },
                    );
                }
            }
        }
        let mut hasher = DefaultHasher::new();
        for (key, file) in &files {
            key.hash(&mut hasher);
            stamp(file, &mut hasher);
        }
        ReplacementsPart {
            files,
            print: hasher.finish(),
        }
    }

    fn print(&self) -> u64 {
        self.print
    }
}
