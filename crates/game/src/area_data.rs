//! An area's remaster data: the file of each remaster system that belongs
//! to one area, read from the profile's mods.
//!
//! The systems are the flora (`flora/<area>.toml` and its sheet of plant
//! pictures), the look (`looks/<area>.toml` and the picture of the area's
//! surroundings, `env/<area>.png`), the sky (`sky/<area>.toml` and its mod's
//! `sky/presets.toml`), the light file (`lights/<area>.toml`)
//! the replacements of rooms and models (`rooms/<room>.glb`, the rooms'
//! parts `rooms/<room>/<part>.glb` and `models/<model>.glb`), and the rock
//! walls with their baked shapes (`surface/materials.toml`, `surface/shapes/<area>.bin`), and the water
//! (`water/materials.toml` and `water/<area>.toml`). The walls and the hanging
//! plants also take numbers from `shading/` (`shading_file`). It also holds the
//! model and texture files of the mods' `override/` folders, which a
//! character's remaster replaces (`model_files`). For each file the latest
//! mod in the load order that has one wins. An area without any of them is
//! drawn as kjk main draws it.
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
//!
//! A reload keeps the last good state of a system whose fresh files do
//! not parse (`Part::problem`), so a light file saved half-written or with
//! a typo leaves the area as it was. The refusal is reported once for each
//! version of the broken file (`Changed::refused`), and it stays listed
//! (`AreaData::refused`) until the file parses again. The replacements'
//! part reads only which files there are and their revisions. A broken
//! replacement file is found when a room or a model is drawn with it
//! (`replacement`). That file is then left out, and a room or a model that
//! no file fits is drawn as it is without mods.

use std::collections::{BTreeMap, BTreeSet};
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
    Sky,
    Lights,
    Replacements,
    Ground,
    Walls,
    Water,
    ModelFiles,
}

impl System {
    /// Its name, for the log.
    pub fn name(self) -> &'static str {
        match self {
            System::Flora => "flora",
            System::Look => "look",
            System::Sky => "sky",
            System::Lights => "lights",
            System::Replacements => "replacements",
            System::Ground => "ground",
            System::Walls => "walls",
            System::Water => "water",
            System::ModelFiles => "model files",
        }
    }
}

/// The systems whose files changed in a reload (`AreaData::reload`), and
/// the systems whose fresh files were refused.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    systems: Vec<System>,
    refused: Vec<(System, String)>,
}

impl Changed {
    /// Whether no system changed.
    pub fn is_empty(&self) -> bool {
        self.systems.is_empty()
    }

    /// Whether `system` changed.
    pub fn has(&self, system: System) -> bool {
        self.systems.contains(&system)
    }

    /// Whether the flora changed and no other system did.
    pub fn only_flora(&self) -> bool {
        self.systems == [System::Flora]
    }

    /// The systems that changed, in a fixed order.
    pub fn systems(&self) -> &[System] {
        &self.systems
    }

    /// The names of the systems that changed, joined by commas, or
    /// "nothing".
    pub fn names(&self) -> String {
        if self.systems.is_empty() {
            return "nothing".into();
        }
        let names: Vec<&str> = self.systems.iter().map(|system| system.name()).collect();
        names.join(", ")
    }

    /// The systems whose fresh files were refused by this reload, each with
    /// why. A version of a file is refused once: a later reload that finds
    /// the same broken file says nothing more of it.
    pub fn refused(&self) -> &[(System, String)] {
        &self.refused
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
    sky: SkyPart,
    lights: LightsPart,
    replacements: ReplacementsPart,
    ground: GroundPart,
    walls: WallsPart,
    water: WaterPart,
    model_files: ModelFilesPart,
    /// Why the sky file and the light file disagree (`sky_conflict`).
    sky_conflict: Option<String>,
    /// The systems whose fresh files a reload refused, by system: the print
    /// of the refused files and why. The last good state of each is kept.
    refused: BTreeMap<System, (u64, String)>,
}

impl AreaData {
    /// Reads the files of every remaster system for area `area` from the
    /// mods of `level_data`'s profile.
    pub fn load(level_data: &LevelData, area: &str) -> AreaData {
        let area = area.trim().to_ascii_lowercase();
        // With no mod there is nothing to read, and the area is drawn as
        // kjk draws it without mods.
        if level_data.mods.is_empty() {
            return AreaData {
                area,
                ..AreaData::default()
            };
        }
        let mods: Arc<[ModSource]> = level_data.mods.clone().into();
        let mut data = AreaData {
            flora: FloraPart::read(&mods, &area),
            look: LookPart::read(&mods, &area),
            sky: SkyPart::read(&mods, &area),
            lights: LightsPart::read(&mods, &area),
            replacements: ReplacementsPart::read(&mods, &area),
            ground: GroundPart::read(&mods, &area),
            walls: WallsPart::read(&mods, &area),
            water: WaterPart::read(&mods, &area),
            model_files: ModelFilesPart::read(&mods, &area),
            area,
            mods,
            sky_conflict: None,
            refused: BTreeMap::new(),
        };
        data.sky_conflict = data.find_sky_conflict();
        // The flora's, the ground's and the walls' users say their own
        // problems when they read the files.
        for (system, why) in [
            (System::Look, data.look.problem()),
            (System::Sky, data.sky.problem()),
            (System::Lights, data.lights.problem()),
            (System::Water, data.water.problem()),
        ] {
            if let Some(why) = why {
                bevy::log::warn!("area data: {} {}: {why}", data.area, system.name());
            }
        }
        if let Some(why) = data.sky_conflict() {
            bevy::log::error!("area data: {}: {why}", data.area);
        }
        bevy::log::info!(
            "area data: {} from {} mods: flora {}, look {}, sky {}, lights {}, {} replacements, ground {}, water {}",
            data.area,
            data.mods.len(),
            data.flora.file.is_some(),
            data.look.look.is_some(),
            data.sky.sky.is_some(),
            data.lights.text.is_some(),
            data.replacements.files.len(),
            data.ground.file.is_some(),
            data.water.files.is_some()
        );
        data
    }

    /// Reads the files again, keeps the systems whose files changed and
    /// parse, and says which they are. A system whose fresh files do not
    /// parse keeps its last good state, and the reload that first finds
    /// that version of its files says why (`Changed::refused`).
    pub fn reload(&mut self) -> Changed {
        let mut changed = Changed::default();
        let (mods, area) = (&self.mods, self.area.as_str());
        let refused = &mut self.refused;
        renew(&mut self.flora, (mods, area), refused, &mut changed);
        renew(&mut self.look, (mods, area), refused, &mut changed);
        renew(&mut self.sky, (mods, area), refused, &mut changed);
        renew(&mut self.lights, (mods, area), refused, &mut changed);
        renew(&mut self.replacements, (mods, area), refused, &mut changed);
        renew(&mut self.ground, (mods, area), refused, &mut changed);
        renew(&mut self.walls, (mods, area), refused, &mut changed);
        renew(&mut self.water, (mods, area), refused, &mut changed);
        renew(&mut self.model_files, (mods, area), refused, &mut changed);
        changed.systems.sort();
        if changed.has(System::Sky) || changed.has(System::Lights) {
            self.sky_conflict = self.find_sky_conflict();
            if let Some(why) = &self.sky_conflict {
                bevy::log::error!("area data: {}: {why}", self.area);
            }
        }
        for (system, why) in &changed.refused {
            bevy::log::warn!(
                "area data: {} {}: {why}. Its last good state is kept",
                self.area,
                system.name()
            );
        }
        changed
    }

    /// The systems whose files do not parse now, each with why. Each keeps
    /// the last state that parsed.
    pub fn refused(&self) -> Vec<(System, &str)> {
        (self.refused.iter())
            .map(|(system, (_, why))| (*system, why.as_str()))
            .collect()
    }

    /// The area's name in lower case.
    pub fn area(&self) -> &str {
        &self.area
    }

    /// The profile's mods, folders and packed ones, in load order.
    pub fn mods(&self) -> &[ModSource] {
        &self.mods
    }

    /// The folders of the profile's mods, in load order.
    pub fn mod_dirs(&self) -> impl Iterator<Item = &std::path::Path> {
        self.mods.iter().filter_map(|source| match source {
            ModSource::Dir(root) => Some(root.as_path()),
            _ => None,
        })
    }

    /// The area's flora at the Grass Density setting `density` (1 Normal, 2
    /// Dense, 4 Very Dense), or none when it has no flora file. A file that
    /// does not read is logged, and the area draws KOTOR's own grass.
    pub fn flora(&self, density: f32) -> Option<crate::flora::Flora> {
        let (root, file) = self.flora.file.as_ref()?;
        match crate::flora::Flora::read(root, file, density) {
            Ok(mut flora) => {
                if flora.reads_green {
                    flora.green = self
                        .ground
                        .file
                        .as_ref()
                        .and_then(|g| {
                            crate::ground::Ground::read_with(g, self.ground.materials.as_deref())
                                .ok()
                        })
                        .and_then(|g| g.green);
                    if flora.green.is_none() {
                        bevy::log::warn!(
                            "flora: {} reads `green`, but the area has no ground file that defines it, so it reads 0",
                            flora.file.display()
                        );
                    }
                }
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

    /// The area's hanging rules file (`flora/<area>.hanging.toml`), with its
    /// mod root, when a mod has one.
    pub fn hanging_file(&self) -> Option<(&Path, &Path)> {
        self.flora
            .hanging
            .as_ref()
            .map(|(root, file)| (root.as_path(), file.as_path()))
    }

    /// The same area with a hanging rules file, which need not exist.
    #[cfg(feature = "probes")]
    pub fn with_hanging_file(mut self, root: PathBuf, file: PathBuf) -> AreaData {
        self.flora.hanging = Some((root, file));
        self
    }

    /// Parses the area's hanging rules file (`hanging`), or none when no mod
    /// has one.
    pub fn hanging_rules(&self) -> Option<crate::hanging::HangingRules> {
        let (root, file) = self.hanging_file()?;
        crate::hanging::HangingRules::read(root, file)
            .inspect_err(|why| bevy::log::warn!("hanging: {why}"))
            .ok()
    }

    /// The area's numbers for a shader's table (`shading_file`), as the mods'
    /// shading files say now, and what is wrong with those left out.
    pub fn shading<T: crate::shading_file::Shading>(&self) -> (T, Vec<String>) {
        crate::shading_file::read(&crate::shading_file::texts(&self.mods, &self.area))
    }

    /// `shading`, with what is wrong said in the log.
    pub fn shading_logged<T: crate::shading_file::Shading>(&self) -> T {
        let (look, wrong) = self.shading();
        for why in wrong {
            bevy::log::warn!("shading: {why}");
        }
        look
    }

    /// The area's hanging field cache (`flora/<area>.hanging.field.bin`), in
    /// the latest mod folder that has one.
    pub fn hanging_field_file(&self) -> Option<&Path> {
        self.flora.hanging_field.as_deref()
    }

    /// The area's hanging bake (`flora/<area>.hanging.bin`), in the latest mod
    /// folder that has one.
    pub fn hanging_bake_file(&self) -> Option<&Path> {
        self.flora.hanging_bake.as_deref()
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

    /// The probe file of the area's surroundings (`env/<area>.toml`,
    /// `surroundings`), when a mod has one.
    pub fn probes_file(&self) -> Option<&ModFileRef> {
        self.look.probes.as_ref()
    }

    /// The area's sky file (`sky_file`), when it has one that parses.
    pub fn sky(&self) -> Option<Arc<crate::sky_file::Sky>> {
        self.sky.sky.clone()
    }

    /// The mods' own ships that the sky file's lanes name
    /// (`ships/<name>.glb`, `sky_file::ship_model`), by name.
    pub fn ships(&self) -> &BTreeMap<String, crate::sky_file::ship_model::ShipModel> {
        &self.sky.ships
    }

    /// The area's sky file on disk or in its packed mod, and its text.
    pub fn sky_file(&self) -> Option<&ModFileRef> {
        self.sky.file.as_ref()
    }

    /// The area's sky file with its preset filled in (`sky_file::document`).
    pub fn sky_document(&self) -> Option<Result<toml_edit::DocumentMut, String>> {
        let file = self.sky.file.as_ref()?;
        let presets = latest_file(std::slice::from_ref(&file.source), "sky", "presets", "toml");
        let read = || {
            let presets = presets.map(|file| text_of(&file)).transpose()?;
            crate::sky_file::document(&text_of(file)?, presets.as_deref())
        };
        Some(read())
    }

    /// Why the area's sky file and its light file disagree: both name suns.
    /// The sky's are used.
    pub fn sky_conflict(&self) -> Option<&str> {
        self.sky_conflict.as_deref()
    }

    fn find_sky_conflict(&self) -> Option<String> {
        let file = self.sky.file.as_ref().filter(|_| self.sky.sky.is_some())?;
        crate::sky_file::light_file_names_suns(self.light_file()?).then(|| {
            format!(
                "the light file lights/{}.toml still names suns in [bake.sun], and the sky file {} owns them. The sky file's suns are used. Remove `toward`, `colour`, `sky`, `toward2`, `colour2` and `width` from [bake.sun]",
                self.area,
                file.label()
            )
        })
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
        crate::ground::Ground::read_with(file, self.ground.materials.as_deref())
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
            .map(|mut ground| {
                ground.sand_look = self.shading_logged();
                ground.flying_sand = self.shading_logged();
                ground
            })
    }

    /// The area's stamps file (`ground_stamps`), or none when no mod has one
    /// or the area has no ground file. A file that does not read is logged,
    /// and the ground draws without stamps.
    pub fn ground_stamps(&self) -> Option<crate::ground_stamps::Stamps> {
        let file = self.ground.stamps.as_ref()?;
        crate::ground_stamps::Stamps::read(file)
            .inspect_err(|why| bevy::log::warn!("ground stamps: {}: {why}", file.display()))
            .ok()
    }

    /// The area's roots' and stones' rules (`floor_pieces`), or none when no
    /// mod has them. A file that does not read is logged.
    pub fn ground_pieces(&self) -> Option<crate::floor_pieces::PieceRules> {
        let file = self.ground.pieces.as_ref()?;
        crate::floor_pieces::PieceRules::read(file)
            .inspect_err(|why| bevy::log::warn!("floor pieces: {why}"))
            .ok()
    }

    /// The text of the area's roots' and stones' rules, which the floor
    /// bake's key holds, or none when no mod has them.
    pub fn ground_pieces_text(&self) -> Option<String> {
        std::fs::read_to_string(self.ground.pieces.as_ref()?).ok()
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
            .map(|mut walls| {
                walls.look = self.shading_logged();
                Arc::new(walls)
            })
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

    /// The bark of the trunks (`surface_bark`): the first bark of the latest
    /// mod's material file, without its pictures, or none when it has none.
    pub fn bark(&self) -> Result<Option<crate::surface_bark::Bark>, String> {
        let Some(file) = self.walls.file.as_ref() else {
            return Ok(None);
        };
        let materials = crate::surface_walls::Materials::read(file)
            .map_err(|why| format!("{}: {why}", file.display()))?;
        Ok(materials.barks.first().cloned())
    }

    /// The built materials of the area (`surface_built`), those of every
    /// mod's surface file in load order, without their pictures.
    pub fn built(&self) -> Result<Vec<crate::surface_built::Built>, String> {
        let mut built = Vec::new();
        for file in &self.walls.built {
            let read = crate::surface_walls::Materials::read(file)
                .map_err(|why| format!("{}: {why}", file.display()))?;
            built.extend(read.built);
        }
        Ok(built)
    }

    /// The water map and the area's water file (`water_files`), when a mod
    /// has either and they parse.
    pub fn water(&self) -> Option<Arc<crate::water_files::WaterFiles>> {
        self.water.files.clone()
    }

    /// The files of the area's bake of its rock walls' shapes
    /// (`wall_bake::files_in`), in the latest mod folder that has one: its
    /// single file or its room files. Empty when no mod has a bake.
    pub fn wall_bake_files(&self) -> &[PathBuf] {
        &self.walls.bake
    }

    /// The area's floor shape bake (`floor_bake`), in the latest mod folder
    /// that has one.
    pub fn floor_bake_file(&self) -> Option<&Path> {
        self.walls.floor_bake.as_deref()
    }

    /// Why the area's light file cannot be used, when it does not read or
    /// parse: as the area loaded, or as it was read again (`reload`) while
    /// its last good text is kept.
    pub fn light_problem(&self) -> Option<&str> {
        (self
            .refused
            .get(&System::Lights)
            .map(|(_, why)| why.as_str()))
        .or(self.lights.problem.as_deref())
    }

    /// Whether any mod replaces a room or a model.
    pub fn has_replacements(&self) -> bool {
        !self.replacements.files.is_empty()
    }

    /// The file that replaces room (`is_room`) or model `name`
    /// (`replacement`), when a mod has one.
    pub fn replacement_file(&self, name: &str, is_room: bool) -> Option<&ModFileRef> {
        if !self.has_replacements() {
            return None;
        }
        let folder = if is_room { "rooms" } else { "models" };
        let key = format!("{folder}/{}.glb", name.trim().to_ascii_lowercase());
        self.replacements.files.get(&key)
    }

    /// The file of room `name` that places shared models in it
    /// (`rooms/<room>.toml`, `shared_model`), when a mod has one.
    pub fn room_placements(&self, name: &str) -> Option<&ModFileRef> {
        self.replacements.files.get(&format!("rooms/{}.toml", name.trim().to_ascii_lowercase()))
    }

    /// The model `name` that rooms share (`shared/<name>.glb`), when a mod
    /// has it.
    pub fn shared_model(&self, name: &str) -> Option<&ModFileRef> {
        self.replacements.files.get(&format!("shared/{}.glb", name.trim().to_ascii_lowercase()))
    }

    /// The file that says how parts of the shared model `name` move
    /// (`shared/<name>.toml`, `moving_parts`), when the mod that holds the
    /// model has one. Another mod's file would name another model's meshes.
    pub fn shared_moves(&self, name: &str) -> Option<&ModFileRef> {
        let model = self.shared_model(name)?;
        let moves = self.replacements.files.get(&format!("shared/{}.toml", name.trim().to_ascii_lowercase()))?;
        (moves.source == model.source).then_some(moves)
    }

    /// Every model that rooms share and every file of how their parts move,
    /// in the order of their names.
    pub fn shared_models(&self) -> impl Iterator<Item = &ModFileRef> {
        (self.replacements.files.range("shared/".to_string()..))
            .take_while(|(key, _)| key.starts_with("shared/"))
            .map(|(_, file)| file)
    }

    /// The mods that hold light pictures of rooms on their own, in
    /// `rooms/light/`, in load order.
    pub fn room_lights(&self) -> &[ModSource] {
        &self.replacements.lights
    }

    /// The model and texture files of the mods' `override/` folders whose
    /// file differs between `before` and this data: added, removed, or
    /// changed in size or time. Every place either side had is given.
    pub fn model_files_changed(&self, before: Option<&AreaData>) -> BTreeSet<PathBuf> {
        let empty = BTreeMap::new();
        let old = before.map_or(&empty, |before| &before.model_files.files);
        let new = &self.model_files.files;
        let mut paths = BTreeSet::new();
        for (name, file) in new {
            if old.get(name) != Some(file) {
                paths.insert(file.path.clone());
            }
        }
        for (name, file) in old {
            if new.get(name) != Some(file) {
                paths.insert(file.path.clone());
            }
        }
        paths
    }

    /// This data with the mods' model and texture files listed as they are
    /// on disk now.
    pub(crate) fn with_files_now(&self) -> AreaData {
        AreaData {
            model_files: ModelFilesPart::read(&self.mods, &self.area),
            ..self.clone()
        }
    }

    /// The files of the texture `name` (in lower case) in the mods'
    /// `override/` folders, with the TXI that goes with it, each with its
    /// size and time. Empty when no mod folder has one.
    pub(crate) fn texture_files(&self, name: &str) -> Vec<crate::surface_walls::PictureStamp> {
        (["tga", "tpc", "txi"].iter())
            .filter_map(|kind| self.model_files.files.get(&format!("{name}.{kind}")))
            .map(|file| {
                let stamp = file.modified.map(|modified| (file.size, modified));
                (file.path.clone(), stamp)
            })
            .collect()
    }

    /// `resolver` with a layer that serves the mods' model and texture files
    /// as they are now (`model_files`), above the mods' own `override/`
    /// layers. Those layers hold each file as it was when the resolver was
    /// made: a file saved since has another size, and one added since is
    /// not in them. An earlier such layer is taken out first. A file removed
    /// from its mod since stays served by the mod's own layer.
    pub fn with_model_files(&self, resolver: &vfs::resolver::Resolver) -> vfs::resolver::Resolver {
        let mut resources = BTreeMap::new();
        for file in self.model_files.files.values() {
            let name = file.path.file_name().and_then(|name| name.to_str());
            let Some((resref, extension)) = name.and_then(|name| name.rsplit_once('.')) else {
                continue;
            };
            let Some(restype) = fmt_odyssey::ResType::from_extension(extension) else {
                continue;
            };
            resources.insert(
                (resref.to_ascii_lowercase(), restype),
                vfs::resolver::Location::on_disk(file.path.clone(), 0, file.size),
            );
        }
        let mut base = resolver.clone();
        base.layers.retain(|layer| layer.name != MODEL_FILES_LAYER);
        base.with_layer(vfs::resolver::Layer {
            name: MODEL_FILES_LAYER.into(),
            rank: vfs::resolver::Rank::Directory,
            resources,
            hidden: std::collections::BTreeSet::new(),
        })
    }

    /// Whether a mod has a file or a part for room `name` (`replacement`).
    pub fn replaces_room(&self, name: &str) -> bool {
        self.replacement_file(name, true).is_some()
            || self.room_placements(name).is_some()
            || !self.room_parts(name).is_empty()
    }

    /// The parts of room `name` (`rooms/<room>/<part>.glb`, or `.toml` for
    /// one that places shared models, `replacement`),
    /// in the order of their names. For each part name the latest mod that
    /// has one wins.
    pub fn room_parts(&self, name: &str) -> Vec<&ModFileRef> {
        if !self.has_replacements() {
            return Vec::new();
        }
        let prefix = format!("rooms/{}/", name.trim().to_ascii_lowercase());
        (self.replacements.files.range(prefix.clone()..))
            .take_while(|(key, _)| key.starts_with(&prefix))
            .map(|(_, file)| file)
            .collect()
    }
}

/// One system's files for an area: read from the mods, with a print of
/// what was read.
trait Part: Sized {
    const SYSTEM: System;
    fn read(mods: &[ModSource], area: &str) -> Self;
    fn print(&self) -> u64;
    /// Why the files read cannot be used, when a file does not read or
    /// parse.
    fn problem(&self) -> Option<&str> {
        None
    }
}

/// Reads `part` again into its place when its files changed and parse, and
/// notes its system in `changed`. Fresh files that do not parse leave
/// `part` as it is, and are noted in `changed` the first time this version
/// of them is read.
fn renew<P: Part>(
    part: &mut P,
    (mods, area): (&[ModSource], &str),
    refused: &mut BTreeMap<System, (u64, String)>,
    changed: &mut Changed,
) {
    let fresh = P::read(mods, area);
    if fresh.print() == part.print() {
        refused.remove(&P::SYSTEM);
        return;
    }
    match fresh.problem() {
        None => {
            refused.remove(&P::SYSTEM);
            *part = fresh;
            changed.systems.push(P::SYSTEM);
        }
        Some(why) => {
            let seen = refused.get(&P::SYSTEM).map(|(print, _)| *print);
            if seen != Some(fresh.print()) {
                refused.insert(P::SYSTEM, (fresh.print(), why.to_string()));
                changed.refused.push((P::SYSTEM, why.to_string()));
            }
        }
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

/// A print of a file by its place and its revision (`ModFileRef::revision`):
/// for pictures and models, which are too big to read for a print.
fn stamp(file: &ModFileRef, hasher: &mut DefaultHasher) {
    file.label().hash(hasher);
    file.revision().hash(hasher);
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
    /// The mod folder and `flora/<area>.hanging.toml`, when present.
    hanging: Option<(PathBuf, PathBuf)>,
    /// The latest `flora/<area>.hanging.field.bin`, when present.
    hanging_field: Option<PathBuf>,
    /// The latest `flora/<area>.hanging.bin`, when present.
    hanging_bake: Option<PathBuf>,
    print: u64,
    problem: Option<String>,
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
        let hanging = mods.iter().rev().find_map(|source| {
            let ModSource::Dir(root) = source else {
                return None;
            };
            crate::hanging::file_of(root, area).map(|file| (root.clone(), file))
        });
        let hanging_field = mods.iter().rev().find_map(|source| {
            let ModSource::Dir(root) = source else {
                return None;
            };
            let path = crate::hanging::field_file_in(root, area);
            path.is_file().then_some(path)
        });
        let hanging_bake = mods.iter().rev().find_map(|source| {
            let ModSource::Dir(root) = source else {
                return None;
            };
            let path = crate::hanging::bake_file_in(root, area);
            path.is_file().then_some(path)
        });
        let mut hasher = DefaultHasher::new();
        let mut problem = None;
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
            match crate::flora::Flora::read(root, file, 1.0) {
                Ok(flora) => stamp_path(&flora.sheet, &mut hasher),
                Err(why) => problem = Some(format!("{}: {why}", file.display())),
            }
        }
        if let Some((root, hfile)) = &hanging {
            hfile.hash(&mut hasher);
            std::fs::read(hfile).ok().hash(&mut hasher);
            if problem.is_none()
                && let Err(why) = crate::hanging::HangingRules::read(root, hfile)
            {
                problem = Some(why);
            }
        }
        if hanging.is_some() {
            crate::shading_file::texts(mods, area).hash(&mut hasher);
        }
        if let Some(f) = &hanging_field {
            stamp_path(f, &mut hasher);
        }
        if let Some(f) = &hanging_bake {
            stamp_path(f, &mut hasher);
        }
        FloraPart {
            file,
            hanging,
            hanging_field,
            hanging_bake,
            print: hasher.finish(),
            problem,
        }
    }

    fn print(&self) -> u64 {
        self.print
    }

    fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// The ground file (`ground`): `ground/<area>.toml` in the latest mod
/// folder that has one. Its layers name pictures inside their mod, so only a
/// mod folder on disk is read. The floor material table
/// (`surface/ground.toml`, `surface_ground`) comes whole from the latest mod
/// folder that has one.
#[derive(Clone, Default)]
struct GroundPart {
    file: Option<PathBuf>,
    /// The floor material table, read only with a ground file.
    materials: Option<PathBuf>,
    /// The stamps file (`ground_stamps`), read only with a ground file.
    stamps: Option<PathBuf>,
    /// The roots' and stones' rules (`floor_pieces`), read only with a
    /// ground file.
    pieces: Option<PathBuf>,
    print: u64,
    problem: Option<String>,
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
        let stamps = file.as_ref().and_then(|_| {
            mods.iter().rev().find_map(|source| {
                let ModSource::Dir(root) = source else {
                    return None;
                };
                crate::ground_stamps::file_of(root, area)
            })
        });
        let pieces = file.as_ref().and_then(|_| {
            mods.iter().rev().find_map(|source| {
                let ModSource::Dir(root) = source else {
                    return None;
                };
                crate::floor_pieces::file_of(root, area)
            })
        });
        let materials = file.as_ref().and_then(|_| {
            mods.iter().rev().find_map(|source| {
                let ModSource::Dir(root) = source else {
                    return None;
                };
                crate::surface_ground::file_of(root)
            })
        });
        let mut hasher = DefaultHasher::new();
        if file.is_some() {
            crate::shading_file::texts(mods, area).hash(&mut hasher);
        }
        for file in file.iter().chain(&stamps).chain(&pieces).chain(&materials) {
            file.hash(&mut hasher);
            std::fs::read(file).ok().hash(&mut hasher);
        }
        let problem = file.as_ref().and_then(|file| {
            crate::ground::Ground::read_with(file, materials.as_deref())
                .err()
                .map(|why| format!("{}: {why}", file.display()))
        });
        GroundPart {
            file,
            materials,
            stamps,
            pieces,
            print: hasher.finish(),
            problem,
        }
    }

    fn print(&self) -> u64 {
        self.print
    }

    fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// The material file of the rock walls (`surface/materials.toml`,
/// `surface_walls`), game-wide, with the pictures it names, and the area's
/// bake of the walls' shapes (`surface/shapes/<area>.bin`, or one file per
/// room in `surface/shapes/<area>/`, `wall_bake`).
#[derive(Clone, Default)]
struct WallsPart {
    file: Option<PathBuf>,
    /// The surface files with built materials (`surface_built`), one a mod at
    /// most, in load order.
    built: Vec<PathBuf>,
    bake: Vec<PathBuf>,
    /// The area's floor shape bake (`floor_bake`).
    floor_bake: Option<PathBuf>,
    print: u64,
    problem: Option<String>,
}

impl Part for WallsPart {
    const SYSTEM: System = System::Walls;

    fn read(mods: &[ModSource], area: &str) -> WallsPart {
        let files: Vec<(PathBuf, String)> = mods
            .iter()
            .filter_map(|source| {
                let ModSource::Dir(root) = source else {
                    return None;
                };
                // An authored rock atlas can be local to one area's replacement meshes.
                let local = root.join("surface").join(format!("{area}.materials.toml"));
                let file = if local.is_file() {
                    local
                } else {
                    crate::surface_walls::file_of(root)?
                };
                // Whoever reads its entries says why it does not read.
                let text = std::fs::read_to_string(&file).unwrap_or(String::new());
                Some((file, text))
            })
            .collect();
        // A file of built materials alone leaves the rock to the mods before it.
        let file = (files.iter().rev())
            .find(|(_, text)| !crate::surface_built::built_alone(text))
            .map(|(file, _)| file.clone());
        let built: Vec<PathBuf> = (files.iter())
            .filter(|(_, text)| crate::surface_built::holds_built(text))
            .map(|(file, _)| file.clone())
            .collect();
        let bake = mods
            .iter()
            .rev()
            .find_map(|source| {
                let ModSource::Dir(root) = source else {
                    return None;
                };
                Some(crate::wall_bake::files_in(root, area)).filter(|files| !files.is_empty())
            })
            .unwrap_or_else(Vec::new);
        let floor_bake = mods.iter().rev().find_map(|source| {
            let ModSource::Dir(root) = source else {
                return None;
            };
            Some(crate::floor_bake::file_in(root, area)).filter(|path| path.is_file())
        });
        let mut hasher = DefaultHasher::new();
        for file in &bake {
            stamp_path(file, &mut hasher);
        }
        if let Some(bake) = &floor_bake {
            stamp_path(bake, &mut hasher);
            let (picture, place) = crate::floor_bake::water_files(bake);
            stamp_path(&picture, &mut hasher);
            stamp_path(&place, &mut hasher);
        }
        let mut problem = None;
        if let Some(file) = &file {
            crate::shading_file::texts(mods, area).hash(&mut hasher);
            file.hash(&mut hasher);
            std::fs::read(file).ok().hash(&mut hasher);
            let read = crate::surface_walls::Materials::read(file)
                .inspect_err(|why| problem = Some(format!("{}: {why}", file.display())));
            if let Ok(m) = read {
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
        for file in &built {
            file.hash(&mut hasher);
            std::fs::read(file).ok().hash(&mut hasher);
            match crate::surface_walls::Materials::read(file) {
                Ok(read) => {
                    for path in read.built.iter().flat_map(|built| built.pictures()) {
                        stamp_path(path, &mut hasher);
                    }
                }
                Err(why) => problem = Some(format!("{}: {why}", file.display())),
            }
        }
        WallsPart {
            file,
            built,
            bake,
            floor_bake,
            print: hasher.finish(),
            problem,
        }
    }

    fn print(&self) -> u64 {
        self.print
    }

    fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// The look file (`looks/<area>.toml`, `look_file`), the picture of the
/// area's surroundings (`env/<area>.png`, `surroundings`), which the look
/// file tunes, and the probe file of pictures shot along the area
/// (`env/<area>.toml`).
#[derive(Clone, Default)]
struct LookPart {
    look: Option<Arc<Look>>,
    surroundings: Option<ModFileRef>,
    probes: Option<ModFileRef>,
    print: u64,
    problem: Option<String>,
}

impl Part for LookPart {
    const SYSTEM: System = System::Look;

    fn read(mods: &[ModSource], area: &str) -> LookPart {
        let mut hasher = DefaultHasher::new();
        let mut problem = None;
        let look = latest_file(mods, "looks", area, "toml").and_then(|file| {
            let parsed = text_of(&file).and_then(|text| {
                text.hash(&mut hasher);
                Look::parse(&text)
            });
            parsed
                .inspect_err(|why| problem = Some(format!("look file {}: {why}", file.label())))
                .ok()
                .map(Arc::new)
        });
        let surroundings = latest_file(mods, "env", area, "png");
        if let Some(file) = &surroundings {
            stamp(file, &mut hasher);
        }
        let probes = latest_file(mods, "env", area, "toml");
        if let Some(file) = &probes {
            file.read().ok().hash(&mut hasher);
            let folder = format!("env/{area}");
            for name in file.source.list_subdir(&folder, "png").unwrap_or(Vec::new()) {
                stamp(
                    &ModFileRef {
                        source: file.source.clone(),
                        path: name,
                    },
                    &mut hasher,
                );
            }
        }
        LookPart {
            look,
            surroundings,
            probes,
            print: hasher.finish(),
            problem,
        }
    }

    fn print(&self) -> u64 {
        self.print
    }

    fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// The sky file (`sky/<area>.toml`, `sky_file`), with the presets of the
/// mod that has it (`sky/presets.toml`).
#[derive(Clone, Default)]
struct SkyPart {
    file: Option<ModFileRef>,
    sky: Option<Arc<crate::sky_file::Sky>>,
    ships: Arc<BTreeMap<String, crate::sky_file::ship_model::ShipModel>>,
    print: u64,
    problem: Option<String>,
}

impl Part for SkyPart {
    const SYSTEM: System = System::Sky;

    fn read(mods: &[ModSource], area: &str) -> SkyPart {
        let mut hasher = DefaultHasher::new();
        let Some(file) = latest_file(mods, "sky", area, "toml") else {
            return SkyPart {
                print: hasher.finish(),
                ..Default::default()
            };
        };
        let presets = latest_file(std::slice::from_ref(&file.source), "sky", "presets", "toml")
            .map(|file| text_of(&file));
        let text = text_of(&file);
        (file.label(), &text, &presets).hash(&mut hasher);
        let read = text.and_then(|text| {
            let presets = presets.transpose()?;
            crate::sky_file::Sky::parse(&text, presets.as_deref())
        });
        let (sky, problem) = match read {
            Ok(sky) => (Some(Arc::new(sky)), None),
            Err(why) => (None, Some(format!("sky file {}: {why}", file.label()))),
        };
        let mut problem = problem;
        let mut ships = BTreeMap::new();
        let kinds = sky.iter().flat_map(|sky: &Arc<crate::sky_file::Sky>| &sky.traffic.kinds);
        for name in kinds.filter_map(|kind| kind.model.as_ref()) {
            if name.contains('/') || ships.contains_key(name) {
                continue;
            }
            let Some(file) = latest_file(mods, "ships", name, "glb") else {
                problem = Some(format!("no mod has the ship ships/{name}.glb"));
                continue;
            };
            let read = file.read_up_to(64 << 20).and_then(|bytes| {
                bytes.hash(&mut hasher);
                crate::sky_file::ship_model::ShipModel::read(&bytes)
            });
            match read {
                Ok(ship) => {
                    ships.insert(name.clone(), ship);
                }
                Err(why) => problem = Some(format!("the ship {}: {why}", file.label())),
            }
        }
        SkyPart {
            file: Some(file),
            sky,
            ships: Arc::new(ships),
            print: hasher.finish(),
            problem,
        }
    }

    fn print(&self) -> u64 {
        self.print
    }

    fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// The light file (`lights/<area>.toml`, `fitted_lights`).
#[derive(Clone, Default)]
struct LightsPart {
    text: Option<String>,
    print: u64,
    problem: Option<String>,
}

impl Part for LightsPart {
    const SYSTEM: System = System::Lights;

    fn read(mods: &[ModSource], area: &str) -> LightsPart {
        let mut problem = None;
        let text = latest_file(mods, "lights", area, "toml").and_then(|file| {
            let text = text_of(&file)
                .inspect_err(|why| problem = Some(format!("light file {}: {why}", file.label())))
                .ok()?;
            // Parsed for the problem alone. A broken file read as the area
            // loads is still held, as its users skip what does not parse.
            if let Err(why) = toml_edit::Document::parse(text.as_str()) {
                problem = Some(format!("light file {}: {why}", file.label()));
            }
            Some(text)
        });
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        LightsPart {
            text,
            print: hasher.finish(),
            problem,
        }
    }

    fn print(&self) -> u64 {
        self.print
    }

    fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// The replacements of rooms and models (`rooms/<room>.glb` and
/// `models/<model>.glb`, `replacement`) and the rooms' parts
/// (`rooms/<room>/<part>.glb`), keyed by that path in lower case. A model
/// may stand in any area, so every replacement of the mods is held. The
/// shared models (`shared/<name>.glb`), how their parts move
/// (`shared/<name>.toml`), the files that place them in rooms
/// (the same paths as a room's, with `.toml`) and the light pictures in
/// `rooms/light/` belong to it too (`shared_model`).
#[derive(Clone, Default)]
struct ReplacementsPart {
    files: BTreeMap<String, ModFileRef>,
    lights: Vec<ModSource>,
    print: u64,
}

impl Part for ReplacementsPart {
    const SYSTEM: System = System::Replacements;

    fn read(mods: &[ModSource], _area: &str) -> ReplacementsPart {
        let mut files: BTreeMap<String, ModFileRef> = BTreeMap::new();
        let mut lights = Vec::new();
        let mut hasher = DefaultHasher::new();
        for source in mods {
            let pictures = source.names("rooms/light", "", false).unwrap_or_else(|_| Vec::new());
            for path in &pictures {
                stamp(&ModFileRef { source: source.clone(), path: path.clone() }, &mut hasher);
            }
            if !pictures.is_empty() {
                lights.push(source.clone());
            }
            for (folder, ext) in [("rooms", "glb"), ("rooms", "toml"), ("models", "glb"), ("shared", "glb"), ("shared", "toml")] {
                let Ok(names) = source.list_subdir(folder, ext) else {
                    continue;
                };
                let texts = source
                    .list_subdir(folder, "toml")
                    .unwrap_or_else(|_| Vec::new());
                // A `.glb` with a sidecar is a model of its own, which kjk
                // converts to a `.mdl` (`mod_assets`).
                let whole: BTreeSet<String> = (texts.iter())
                    .map(|rel| rel.to_ascii_lowercase())
                    .filter_map(|rel| {
                        Some(format!("{}.glb", rel.strip_suffix(mod_assets::SIDECAR)?))
                    })
                    .collect();
                for rel in names {
                    let key = rel.to_ascii_lowercase();
                    if whole.contains(&key) {
                        continue;
                    }
                    let Some(name) = key
                        .strip_prefix(folder)
                        .and_then(|rest| rest.strip_prefix('/'))
                        .and_then(|rest| rest.strip_suffix(ext)?.strip_suffix('.'))
                    else {
                        continue;
                    };
                    // A room's parts sit one folder down, `rooms/<room>/<part>.glb`.
                    let deep = if folder == "rooms" { 1 } else { 0 };
                    if name.is_empty()
                        || name.matches('/').count() > deep
                        || name.split('/').any(str::is_empty)
                    {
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
        for (key, file) in &files {
            key.hash(&mut hasher);
            stamp(file, &mut hasher);
        }
        ReplacementsPart {
            files,
            lights,
            print: hasher.finish(),
        }
    }

    fn print(&self) -> u64 {
        self.print
    }
}

/// The name of the resolver layer that serves the mods' model and texture
/// files as they are now (`AreaData::with_model_files`).
const MODEL_FILES_LAYER: &str = "mods' model files, read again";

/// The kinds of file `ModelFilesPart` holds: a model, its vertex data, and
/// a texture with its TXI. A texture's companion maps (`_n`, `_rm`, `_e`,
/// `_h`) are textures of their own names.
const MODEL_FILE_KINDS: [&str; 6] = ["mdl", "mdx", "tga", "tpc", "dds", "txi"];

/// One file of `ModelFilesPart`: where it is, its size and its time.
#[derive(Clone, PartialEq, Eq)]
struct ModelFile {
    path: PathBuf,
    size: u64,
    modified: Option<std::time::SystemTime>,
}

/// The model and texture files at the top of the mods' `override/`
/// folders (`MODEL_FILE_KINDS`), by name in lower case. For each name the
/// latest mod that has one wins. Only a mod folder on disk is read, since a
/// packed mod does not change while kjk runs. The resolver reads these
/// files itself. This part only notices that one changed, so that kjk
/// Studio can read the character again (`with_model_files`).
#[derive(Clone, Default)]
struct ModelFilesPart {
    files: BTreeMap<String, ModelFile>,
    print: u64,
}

impl Part for ModelFilesPart {
    const SYSTEM: System = System::ModelFiles;

    fn read(mods: &[ModSource], _area: &str) -> ModelFilesPart {
        let mut files = BTreeMap::new();
        for source in mods {
            let ModSource::Dir(root) = source else {
                continue;
            };
            let Ok(entries) = std::fs::read_dir(root.join("override")) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                let kind = name.rsplit_once('.').map(|(_, kind)| kind);
                if !kind.is_some_and(|kind| MODEL_FILE_KINDS.contains(&kind)) {
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                let file = ModelFile {
                    path: entry.path(),
                    size: meta.len(),
                    modified: meta.modified().ok(),
                };
                files.insert(name, file);
            }
        }
        let mut hasher = DefaultHasher::new();
        for (name, file) in &files {
            name.hash(&mut hasher);
            file.path.hash(&mut hasher);
            file.size.hash(&mut hasher);
            file.modified.hash(&mut hasher);
        }
        ModelFilesPart {
            files,
            print: hasher.finish(),
        }
    }

    fn print(&self) -> u64 {
        self.print
    }
}

/// The water map (`water/materials.toml`, game-wide) and the area's water
/// file (`water/<area>.toml`), `water_files`. Each comes from the latest mod
/// that has it.
#[derive(Clone, Default)]
struct WaterPart {
    files: Option<Arc<crate::water_files::WaterFiles>>,
    print: u64,
    problem: Option<String>,
}

impl Part for WaterPart {
    const SYSTEM: System = System::Water;

    fn read(mods: &[ModSource], area: &str) -> WaterPart {
        let mut hasher = DefaultHasher::new();
        let mut problem = None;
        let mut text = |file: Option<ModFileRef>| -> Option<String> {
            let file = file?;
            let text = text_of(&file)
                .inspect_err(|why| problem = Some(format!("water file {}: {why}", file.label())))
                .ok()?;
            file.label().hash(&mut hasher);
            text.hash(&mut hasher);
            Some(text)
        };
        let map = text(latest_file(mods, "water", "materials", "toml"));
        let own = text(latest_file(mods, "water", area, "toml"));
        let files = if problem.is_none() && (map.is_some() || own.is_some()) {
            crate::water_files::WaterFiles::parse(map.as_deref(), own.as_deref())
                .inspect_err(|why| problem = Some(why.clone()))
                .ok()
                .map(Arc::new)
        } else {
            None
        };
        WaterPart {
            files,
            print: hasher.finish(),
            problem,
        }
    }

    fn print(&self) -> u64 {
        self.print
    }

    fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}
