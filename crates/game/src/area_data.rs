//! An area's remaster data: the file of each remaster system that belongs
//! to one area, read from the profile's mods.
//!
//! The systems are the light file (`lights/<area>.toml`) and the
//! replacements of rooms and models (`rooms/<room>.glb`, the rooms' parts
//! `rooms/<room>/<part>.glb` and `models/<model>.glb`). For each file the
//! latest mod in the load order that has one wins. An area without any of
//! them is drawn as kjk draws it without mods.
//!
//! Callers use two calls. `AreaData::load` reads every system's files for
//! the area when the area loads. `AreaData::reload` reads them again while
//! kjk runs, keeps what changed and says which systems changed
//! (`Changed`). Each caller then applies the change.
//!
//! Each system is one part of the module (`Part`). A part reads its own
//! files and gives a print of them, and a reload compares the prints. A
//! new system is a new part, and the two calls stay as they are.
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
use std::sync::Arc;

use record::ModSource;

use crate::level_data::{LevelData, ModFileRef};

/// A remaster system whose files the area data holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum System {
    Lights,
    Replacements,
}

impl System {
    /// Its name, for the log.
    pub fn name(self) -> &'static str {
        match self {
            System::Lights => "lights",
            System::Replacements => "replacements",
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
    lights: LightsPart,
    replacements: ReplacementsPart,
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
        let data = AreaData {
            lights: LightsPart::read(&mods, &area),
            replacements: ReplacementsPart::read(&mods, &area),
            area,
            mods,
            refused: BTreeMap::new(),
        };
        if let Some(why) = data.lights.problem() {
            bevy::log::warn!("area data: {} {}: {why}", data.area, System::Lights.name());
        }
        let light_file = match data.lights.text.is_some() {
            true => "a light file",
            false => "no light file",
        };
        bevy::log::info!(
            "area data: the mods give the area {} {light_file} and {} replacements of rooms and models. The profile has {} mods.",
            data.area,
            data.replacements.files.len(),
            data.mods.len(),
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
        renew(&mut self.lights, (mods, area), refused, &mut changed);
        renew(&mut self.replacements, (mods, area), refused, &mut changed);
        changed.systems.sort();
        for (system, why) in &changed.refused {
            bevy::log::warn!(
                "area data: {area} {}: {why}. Its last good state is kept",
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

    /// The text of the area's light file (`fitted_lights`), when a mod has
    /// one.
    pub fn light_file(&self) -> Option<&str> {
        self.lights.text.as_deref()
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

    /// Whether a mod has a file or a part for room `name` (`replacement`).
    pub fn replaces_room(&self, name: &str) -> bool {
        self.replacement_file(name, true).is_some() || !self.room_parts(name).is_empty()
    }

    /// The parts of room `name` (`rooms/<room>/<part>.glb`, `replacement`),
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
/// may stand in any area, so every replacement of the mods is held.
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
                        .and_then(|rest| rest.strip_suffix(".glb"))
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
