//! A kjk Studio project: a standard `engine_api = "0.4"` mod folder with
//! an editor-only `.kjk-studio/` directory (plan sections 5.2 and 5.3,
//! decisions D2, D13, D17, D19).
//!
//! Layout:
//! ```text
//! my-adventure/
//! ├── mod.toml                 # engine_api = "0.4", auto-computed [capabilities]
//! ├── override/                # <area>.git, <area>.are, templates, <dlg>.dlg, <script>.nss
//! ├── records/
//! │   └── quests.rec.toml      # project's own quests and edits of game quests
//! ├── areas/
//! │   └── <module>.toml        # project's own area additions + replacements + remove
//! ├── maps/
//! │   └── <module>.toml        # new map recipes
//! ├── lighting/
//! │   └── kinds.toml           # changed light fitting kinds
//! ├── bakes/
//! │   └── <module>/            # kept lightmap bakes
//! ├── ja/
//! │   └── cuts/<level>.toml    # Jedi Academy room cuts
//! └── .kjk-studio/             # editor-only metadata (ignored by vfs::editor_only)
//!     ├── project.toml         # open levels, test-play mode, base profile
//!     ├── bake-levels.toml     # room brightness targets per module
//!     ├── bakes/<module>.made-from
//!     └── debug/<script>.ndb
//! ```
//!
//! No process-wide global state exists here. Opening two projects in the
//! same process (sequentially or concurrently) shares nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffStruct};
use level_data::area::{AreaFile, EntryKind, EntryRef, Sun};
use level_data::cut::{self, CutFile};
use level_data::kinds::{KindsFile, LightKind};
use level_data::map::MapFile;
use level_data::merge::{merge_areas, merge_kinds};
use level_data::{Capability, LevelPath};
use record::{LEVEL_DATA_ENGINE_API, ModManifest, validate_mod_id};

use crate::git::{self, Kind, RESREF_LEN, TAG_LEN};
use crate::journal;
use crate::template::{self, Template};

/// Editor-only directory inside a Studio mod folder (decision D17).
pub const STUDIO_DIR: &str = ".kjk-studio";
/// Editor project metadata inside `.kjk-studio/`.
pub const STUDIO_PROJECT_FILE: &str = "project.toml";
/// Room brightness targets inside `.kjk-studio/`.
pub const BAKE_LEVELS_FILE: &str = "bake-levels.toml";
/// Mod manifest at the project root.
pub const MOD_MANIFEST_FILE: &str = "mod.toml";
/// Relative path to the quests record patch file.
pub const QUESTS_REC_REL: &str = "records/quests.rec.toml";

/// How Studio constructs the temporary `--profile` for test play, bake,
/// audit and trials (plan section 5.13, decision D8).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TestPlayMode {
    /// Clean install: install `override/` and Workshop off, required mods
    /// plus the project folder last. This is the default (D8).
    #[default]
    CleanInstall,
    /// On top of a named base profile (e.g. K1CP or TSLRCM), with the
    /// project folder added last.
    BaseProfile(String),
    /// With the install's `override/` and Workshop enabled, plus required
    /// mods and the project folder last.
    WithInstallOverrides,
}

/// A problem that blocks saving the project, with a plain message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub message: String,
}

impl Problem {
    pub fn new(message: impl Into<String>) -> Problem {
        Problem {
            message: message.into(),
        }
    }
}

/// Another area of the install whose GIT the project edits (for example,
/// linking an existing door into the project's new map).
#[derive(Debug, Clone, PartialEq)]
pub struct OtherArea {
    pub module: String,
    pub git: Gff,
}

/// A parked level of the project while another level is active.
#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    pub area: String,
    pub git: Gff,
    pub area_file: AreaFile,
    pub are: Option<Gff>,
    pub map: Option<MapFile>,
}

/// A kjk Studio project (mod folder + `.kjk-studio/` metadata).
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    /// Valid lowercase mod id (e.g. `my-adventure`). Also used as the
    /// `<id>.` prefix for new area entries (D19).
    pub id: String,
    /// Display name written to `[mod].name`.
    pub name: String,
    /// Version written to `[mod].version`.
    pub version: String,
    /// Authors written to `[mod].authors`.
    pub authors: Vec<String>,
    /// Optional description written to `[mod].description`.
    pub description: Option<String>,
    /// The short name of the licence, written to `[mod].license`.
    pub license: Option<String>,
    /// The address of the mod's repository, written to `[mod].repository`.
    pub repository: Option<String>,
    /// Whether co-op hosts may redistribute the packed `.kjkmod` archive.
    pub redistributable: bool,
    /// Required mod ids (`[requires].mods`).
    pub requires_mods: Vec<String>,
    /// Project root directory (a valid mod folder; may live anywhere, D13).
    pub folder: PathBuf,
    /// `"k1"` or `"tsl"`.
    pub game: String,
    /// Active module being edited, lowercase (e.g. `ebo_m12aa`).
    pub module: String,
    /// Active area resref, lowercase (e.g. `m12aa`).
    pub area: String,
    /// Active level's GIT.
    pub git: Gff,
    /// Active level's own `areas/<module>.toml` (ONLY the project's own
    /// entries, replacements of lower-mod entries, and `remove = [...]`).
    pub area_file: AreaFile,
    /// Read-only merged area entries from lower mods in the profile for the
    /// active module. Never saved into the project folder (D19).
    pub lower_area: Option<AreaFile>,
    /// Templates in `override/` (lowercase resref -> Template). Never
    /// includes `global.jrl` on disk; when a working journal is held in
    /// memory under key `"global"`, only quests in `own_quest_tags` are
    /// saved to `records/quests.rec.toml` (finding 68).
    pub templates: BTreeMap<String, Template>,
    /// Explicit set of quest tags owned or edited by this project
    /// (lowercase). Controls what is written to `records/quests.rec.toml`
    /// so third-party mods' inline quests are never exported (finding 68).
    pub own_quest_tags: BTreeSet<String>,
    /// New map recipe for the active level (`maps/<module>.toml`), or `None`
    /// for an installed level.
    pub map: Option<MapFile>,
    /// Jedi Academy room cuts (`ja/cuts/<stem>.toml`), keyed by file stem.
    pub cuts: BTreeMap<String, CutFile>,
    /// Project's own changed light fitting kinds (`lighting/kinds.toml`).
    pub kinds: Vec<LightKind>,
    /// Read-only merged light kinds from lower mods. Never written back to
    /// lower mods.
    pub lower_kinds: Vec<LightKind>,
    /// Active module's room brightness targets (`.kjk-studio/bake-levels.toml`).
    pub levels: BTreeMap<String, f32>,
    /// Room brightness targets for other modules in the project.
    pub parked_levels: BTreeMap<String, BTreeMap<String, f32>>,
    /// Other areas whose GIT the project modifies, by lowercase area resref.
    pub others: BTreeMap<String, OtherArea>,
    /// Active level's edited ARE (`override/<area>.are`), or `None` when
    /// using the install's ARE.
    pub are: Option<Gff>,
    /// Project conversations (`override/<name>.dlg`), keyed by lowercase resref.
    pub conversations: BTreeMap<String, Gff>,
    /// The project's home level `(module, area)`.
    pub home: (String, String),
    /// Other edited levels of this project, keyed by lowercase module name.
    pub parked: BTreeMap<String, Level>,
    /// Test-play profile mode (D8, section 5.13).
    pub test_play: TestPlayMode,
}

impl Project {
    /// Creates a new Studio project in `folder` for an installed level.
    pub fn new(
        id: &str,
        name: &str,
        folder: PathBuf,
        game: &str,
        module: &str,
        area: &str,
        git: Gff,
    ) -> Result<Project, String> {
        let id = validate_mod_id(id)?;
        check_display_name(name)?;
        check_game(game)?;
        let module = module.to_ascii_lowercase();
        let area = area.to_ascii_lowercase();
        if let Some(problem) = crate::file_name_problem(&module) {
            return Err(problem);
        }
        if let Some(problem) = crate::file_name_problem(&area) {
            return Err(problem);
        }
        Ok(Project {
            id,
            name: name.trim().to_string(),
            version: "0.1.0".to_string(),
            authors: Vec::new(),
            description: None,
            license: None,
            repository: None,
            redistributable: true,
            requires_mods: Vec::new(),
            folder,
            game: game.to_ascii_lowercase(),
            module: module.clone(),
            area: area.clone(),
            git,
            area_file: AreaFile {
                module: module.clone(),
                ..AreaFile::default()
            },
            lower_area: None,
            templates: BTreeMap::new(),
            own_quest_tags: BTreeSet::new(),
            map: None,
            cuts: BTreeMap::new(),
            kinds: Vec::new(),
            lower_kinds: Vec::new(),
            levels: BTreeMap::new(),
            parked_levels: BTreeMap::new(),
            others: BTreeMap::new(),
            are: None,
            conversations: BTreeMap::new(),
            home: (module, area),
            parked: BTreeMap::new(),
            test_play: TestPlayMode::CleanInstall,
        })
    }

    /// Creates a new project in the default `studio/projects/<id>/` folder
    /// (D13).
    pub fn new_default(
        id: &str,
        name: &str,
        game: &str,
        module: &str,
        area: &str,
        git: Gff,
        var: impl Fn(&str) -> Option<String>,
    ) -> Result<Project, String> {
        let valid_id = validate_mod_id(id)?;
        let folder = crate::projects_folder(var)
            .ok_or_else(|| {
                "no folder for projects: set KJK_STUDIO_PROJECTS or KJK_HOME".to_string()
            })?
            .join(&valid_id);
        Project::new(&valid_id, name, folder, game, module, area, git)
    }

    /// Creates a new project whose home level is a new map recipe
    /// (`maps/<module>.toml`).
    pub fn new_map(
        id: &str,
        name: &str,
        folder: PathBuf,
        game: &str,
        map: MapFile,
        git: Gff,
        are: Option<Gff>,
    ) -> Result<Project, String> {
        map.check()?;
        let module = map.module.clone();
        let mut project = Project::new(id, name, folder, game, &module, &module, git)?;
        project.map = Some(map);
        project.are = are;
        Ok(project)
    }

    /// Prefixes a new area entry name with `<mod-id>.` (decision D19),
    /// unless it already starts with `<mod-id>.`.
    pub fn entry_name(&self, stem: &str) -> String {
        let prefix = format!("{}.", self.id);
        if stem.starts_with(&prefix) {
            stem.to_string()
        } else {
            format!("{prefix}{stem}")
        }
    }

    /// Generates a unique area entry name `<mod-id>.<stem>-N` that does not
    /// collide with any existing entry of `kind` in either the project or
    /// `lower_area`.
    pub fn fresh_entry_name(&self, kind: EntryKind, stem: &str) -> String {
        let taken = |candidate: &str| {
            has_entry(&self.area_file, kind, candidate)
                || self
                    .lower_area
                    .as_ref()
                    .is_some_and(|lower| has_entry(lower, kind, candidate))
        };
        let base = self.entry_name(stem);
        for n in 1usize.. {
            let candidate = format!("{base}-{n}");
            if !taken(&candidate) {
                return candidate;
            }
        }
        unreachable!("unbounded counter")
    }

    /// The merged effective `AreaFile` for the active module: read-only
    /// `lower_area` (if any) layered underneath `self.area_file` (D19).
    pub fn effective_area(&self) -> AreaFile {
        match &self.lower_area {
            Some(lower) => merge_areas([("__lower__", lower), (self.id.as_str(), &self.area_file)])
                .map(|merged| merged.value)
                .unwrap_or_else(|| self.area_file.clone()),
            None => self.area_file.clone(),
        }
    }

    /// The merged effective light kinds: `lower_kinds` underneath
    /// `self.kinds` (D19).
    pub fn effective_kinds(&self) -> Vec<LightKind> {
        if self.lower_kinds.is_empty() {
            return self.kinds.clone();
        }
        let lower = KindsFile {
            kinds: self.lower_kinds.clone(),
        };
        let own = KindsFile {
            kinds: self.kinds.clone(),
        };
        merge_kinds([("__lower__", &lower), (self.id.as_str(), &own)]).value
    }

    /// Whether `(kind, name)` comes from a lower mod and is not currently
    /// replaced or removed by this project.
    pub fn is_lower_entry(&self, kind: EntryKind, name: &str) -> bool {
        let Some(lower) = &self.lower_area else {
            return false;
        };
        let needle = EntryRef::Entry(kind, name.to_string());
        has_entry(lower, kind, name)
            && !has_entry(&self.area_file, kind, name)
            && !self.area_file.remove.contains(&needle)
    }

    /// Removes an entry of `(kind, name)` from the effective area. If the
    /// entry exists in `self.area_file`, it is removed. If it exists in
    /// `self.lower_area`, `EntryRef::Entry(kind, name)` is recorded in
    /// `self.area_file.remove` so the lower mod's file stays untouched (D19).
    pub fn remove_area_entry(&mut self, kind: EntryKind, name: &str) -> bool {
        let removed_own = remove_own_entry(&mut self.area_file, kind, name);
        let in_lower = self
            .lower_area
            .as_ref()
            .is_some_and(|lower| has_entry(lower, kind, name));
        if in_lower {
            let entry_ref = EntryRef::Entry(kind, name.to_string());
            if !self.area_file.remove.contains(&entry_ref) {
                self.area_file.remove.push(entry_ref);
            }
            return true;
        }
        removed_own
    }

    /// Replaces or adds a prop in `self.area_file` (D19 layered edit:
    /// editing a lower-mod prop writes a replacement of the same name into
    /// `self.area_file` and clears any matching `remove` entry). Returns the
    /// index of the updated or inserted entry.
    pub fn put_prop(&mut self, prop: level_data::area::Prop) -> usize {
        self.clear_remove(EntryKind::Prop, &prop.name);
        upsert_by_name(&mut self.area_file.props, prop, |p| &p.name)
    }

    /// Replaces or adds a panel in `self.area_file`. Returns its index.
    pub fn put_panel(&mut self, panel: level_data::area::Panel) -> usize {
        self.clear_remove(EntryKind::Panel, &panel.name);
        upsert_by_name(&mut self.area_file.panels, panel, |p| &p.name)
    }

    /// Replaces or adds a collision box in `self.area_file`. Returns its index.
    pub fn put_box(&mut self, shape: level_data::area::CollisionBox) -> usize {
        self.clear_remove(EntryKind::Box, &shape.name);
        upsert_by_name(&mut self.area_file.boxes, shape, |b| &b.name)
    }

    /// Replaces or adds a nav link in `self.area_file`. Returns its index.
    pub fn put_link(&mut self, link: level_data::area::NavLink) -> usize {
        self.clear_remove(EntryKind::Link, &link.name);
        upsert_by_name(&mut self.area_file.links, link, |l| &l.name)
    }

    /// Replaces or adds an ambient effect in `self.area_file`. Returns its index.
    pub fn put_effect(&mut self, effect: level_data::area::Effect) -> usize {
        self.clear_remove(EntryKind::Effect, &effect.name);
        upsert_by_name(&mut self.area_file.effects, effect, |e| &e.name)
    }

    /// Replaces or adds a placed light in `self.area_file`. Returns its index.
    pub fn put_light(&mut self, light: level_data::area::Light) -> usize {
        self.clear_remove(EntryKind::Light, &light.name);
        upsert_by_name(&mut self.area_file.lights, light, |l| &l.name)
    }

    /// Replaces or adds a placed lamp in `self.area_file`. Returns its index.
    pub fn put_lamp(&mut self, lamp: level_data::area::Lamp) -> usize {
        self.clear_remove(EntryKind::Lamp, &lamp.name);
        upsert_by_name(&mut self.area_file.lamps, lamp, |l| &l.name)
    }

    /// Sets or removes the area's sun. Removing a sun set by a lower mod
    /// writes `remove = ["sun"]` into `self.area_file` (D19).
    pub fn set_sun(&mut self, sun: Option<Sun>) {
        match sun {
            Some(sun) => {
                self.area_file.remove.retain(|r| *r != EntryRef::Sun);
                self.area_file.sun = Some(sun);
            }
            None => {
                self.area_file.sun = None;
                let lower_has_sun = self.lower_area.as_ref().is_some_and(|l| l.sun.is_some());
                if lower_has_sun && !self.area_file.remove.contains(&EntryRef::Sun) {
                    self.area_file.remove.push(EntryRef::Sun);
                }
            }
        }
    }

    fn clear_remove(&mut self, kind: EntryKind, name: &str) {
        let needle = EntryRef::Entry(kind, name.to_string());
        self.area_file.remove.retain(|entry| entry != &needle);
    }

    /// Marks `tag` as owned or edited by this project so `save()` writes it
    /// to `records/quests.rec.toml` (finding 68).
    pub fn mark_quest_owned(&mut self, tag: &str) {
        self.own_quest_tags.insert(tag.to_ascii_lowercase());
    }

    /// Removes `tag` from `own_quest_tags`.
    pub fn unmark_quest_owned(&mut self, tag: &str) {
        self.own_quest_tags.remove(&tag.to_ascii_lowercase());
    }

    /// Returns the quest categories owned or edited by this project, in the
    /// order they appear in the project's journal template (finding 68).
    /// Third-party inline quests not in `own_quest_tags` are never returned.
    pub fn own_quest_categories(&self) -> Vec<GffStruct> {
        let Some(jrl) = self.templates.get(journal::NAME) else {
            return Vec::new();
        };
        jrl.gff
            .root
            .list("Categories")
            .iter()
            .filter(|cat| {
                let tag = journal::category_tag(cat).to_ascii_lowercase();
                self.own_quest_tags.contains(&tag)
            })
            .cloned()
            .collect()
    }

    /// Every `(module, area)` level in this project, home first.
    pub fn level_list(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        out.push(self.home.clone());
        let mut rest: BTreeMap<String, String> = BTreeMap::new();
        if self.module != self.home.0 {
            rest.insert(self.module.clone(), self.area.clone());
        }
        for (module, level) in &self.parked {
            if *module != self.home.0 {
                rest.insert(module.clone(), level.area.clone());
            }
        }
        out.extend(rest);
        out
    }

    /// Whether `area` resref is already used by any level or `others` entry
    /// in this project (finding 26).
    pub fn has_area(&self, area: &str) -> bool {
        let area = area.to_ascii_lowercase();
        self.area == area
            || self.parked.values().any(|level| level.area == area)
            || self.others.contains_key(&area)
    }

    /// Adds a new map level to the project and makes it active. Refuses
    /// duplicate module names or duplicate area resrefs (finding 26).
    pub fn add_map(&mut self, map: MapFile, git: Gff, are: Option<Gff>) -> Result<(), String> {
        map.check()?;
        let module = map.module.clone();
        if self.level_list().iter().any(|(m, _)| m == &module) {
            return Err(format!("The project already has a level named {module:?}."));
        }
        if self.has_area(&module) {
            return Err(format!(
                "Another level in this project already uses area {module:?}."
            ));
        }
        self.park_active();
        self.module = module.clone();
        self.area = module.clone();
        self.git = git;
        self.area_file = AreaFile {
            module: module.clone(),
            ..AreaFile::default()
        };
        self.lower_area = None;
        self.are = are;
        self.map = Some(map);
        self.levels = self
            .parked_levels
            .remove(&module)
            .unwrap_or_else(BTreeMap::new);
        Ok(())
    }

    /// Switches the active level to `module`, opening it from `parked` or
    /// adding it as a new installed level via `load_install`. Refuses any
    /// new level whose `area` resref collides with an existing level in the
    /// project (finding 26).
    pub fn switch_to(
        &mut self,
        module: &str,
        load_install: impl FnOnce() -> Result<(String, Gff), String>,
    ) -> Result<(), String> {
        let module = module.to_ascii_lowercase();
        if let Some(problem) = crate::file_name_problem(&module) {
            return Err(problem);
        }
        if self.module == module {
            return Ok(());
        }
        if let Some(level) = self.parked.remove(&module) {
            self.park_active();
            self.module = module.clone();
            self.area = level.area;
            self.git = level.git;
            self.area_file = level.area_file;
            self.lower_area = None;
            self.are = level.are;
            self.map = level.map;
            self.levels = self
                .parked_levels
                .remove(&module)
                .unwrap_or_else(BTreeMap::new);
            return Ok(());
        }
        let (area, git) = load_install()?;
        let area = area.to_ascii_lowercase();
        if let Some(problem) = crate::file_name_problem(&area) {
            return Err(problem);
        }
        // Promote an `others` area if it matches this module, otherwise
        // refuse duplicate area resrefs (finding 26).
        let promoted = self
            .others
            .get(&area)
            .is_some_and(|other| other.module == module);
        if !promoted && self.has_area(&area) {
            return Err(format!(
                "Another level in this project already uses area {area:?}."
            ));
        }
        let git = if promoted {
            self.others
                .remove(&area)
                .map(|other| other.git)
                .unwrap_or(git)
        } else {
            git
        };
        self.park_active();
        self.module = module.clone();
        self.area = area;
        self.git = git;
        self.area_file = AreaFile {
            module: module.clone(),
            ..AreaFile::default()
        };
        self.lower_area = None;
        self.are = None;
        self.map = None;
        self.levels = self
            .parked_levels
            .remove(&module)
            .unwrap_or_else(BTreeMap::new);
        Ok(())
    }

    fn park_active(&mut self) {
        let old_module = self.module.clone();
        let old_levels = std::mem::take(&mut self.levels);
        if !old_levels.is_empty() {
            self.parked_levels.insert(old_module.clone(), old_levels);
        }
        let parked = Level {
            area: self.area.clone(),
            git: self.git.clone(),
            area_file: self.area_file.clone(),
            are: self.are.clone(),
            map: self.map.clone(),
        };
        self.parked.insert(old_module, parked);
    }

    /// Warns when editing `override/<area>.git` for an installed level whose
    /// area resref is shared by more than one module (plan section 5.3).
    pub fn shared_area_warning(
        &self,
        modules_for_area: impl Fn(&str) -> Vec<String>,
    ) -> Option<String> {
        if self.map.is_some() {
            return None;
        }
        let mut sharing: Vec<String> = modules_for_area(&self.area)
            .into_iter()
            .map(|m| m.to_ascii_lowercase())
            .filter(|m| m != &self.module)
            .collect();
        sharing.sort();
        sharing.dedup();
        if sharing.is_empty() {
            return None;
        }
        Some(format!(
            "Editing override/{}.git affects every module that uses area {}, including {}.",
            self.area,
            self.area,
            sharing.join(", ")
        ))
    }

    /// Path to the mod's `override/` folder (`<mod>/override`).
    pub fn override_dir(&self) -> PathBuf {
        self.folder.join("override")
    }

    /// Path to a script source file (`override/<name>.nss`).
    pub fn script_source_path(&self, name: &str) -> PathBuf {
        self.override_dir()
            .join(format!("{}.nss", name.to_ascii_lowercase()))
    }

    /// Path to a script's debug notes (`.kjk-studio/debug/<name>.ndb`).
    pub fn debug_notes_path(&self, name: &str) -> PathBuf {
        self.folder
            .join(STUDIO_DIR)
            .join("debug")
            .join(format!("{}.ndb", name.to_ascii_lowercase()))
    }

    /// All problems that prevent saving this project.
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        if let Err(err) = validate_mod_id(&self.id) {
            out.push(Problem::new(err));
        }
        if let Err(err) = check_display_name(&self.name) {
            out.push(Problem::new(err));
        }
        if let Err(err) = check_version(&self.version) {
            out.push(Problem::new(err));
        }
        if let Err(err) = check_game(&self.game) {
            out.push(Problem::new(err));
        }
        if let Some(err) = crate::file_name_problem(&self.module) {
            out.push(Problem::new(err));
        }
        if let Some(err) = crate::file_name_problem(&self.area) {
            out.push(Problem::new(err));
        }
        // Finding 26: check for duplicate area resrefs across active,
        // parked, and others.
        let mut seen_areas: BTreeMap<String, String> = BTreeMap::new();
        seen_areas.insert(self.area.clone(), self.module.clone());
        for (module, level) in &self.parked {
            if let Some(err) = crate::file_name_problem(module) {
                out.push(Problem::new(err));
            }
            if let Some(err) = crate::file_name_problem(&level.area) {
                out.push(Problem::new(err));
            }
            if let Some(other_mod) = seen_areas.insert(level.area.clone(), module.clone()) {
                out.push(Problem::new(format!(
                    "Duplicate area resref {:?} used by both module {:?} and module {:?}.",
                    level.area, other_mod, module
                )));
            }
        }
        for (area, other) in &self.others {
            if let Some(err) = crate::file_name_problem(area) {
                out.push(Problem::new(err));
            }
            if let Some(other_mod) = seen_areas.insert(area.clone(), other.module.clone()) {
                out.push(Problem::new(format!(
                    "Duplicate area resref {:?} used by both module {:?} and other area {:?}.",
                    area, other_mod, other.module
                )));
            }
        }
        // Validate active and parked GITs, AreaFiles, and MapFiles.
        check_level_contents(
            &self.module,
            &self.git,
            &self.area_file,
            self.map.as_ref(),
            &mut out,
        );
        for (module, level) in &self.parked {
            check_level_contents(
                module,
                &level.git,
                &level.area_file,
                level.map.as_ref(),
                &mut out,
            );
        }
        for (area, other) in &self.others {
            check_git_entries(area, &other.git, &mut out);
        }
        // Validate templates and conversations (finding 66 & 69 & 84).
        for (name, made) in &self.templates {
            if name == journal::NAME && made.restype == ResType::JRL {
                continue;
            }
            if !crate::one_file(name) || !crate::resource_name(name) {
                out.push(Problem::new(format!(
                    "Template name {name:?} is not a valid resource name."
                )));
            }
            if name != &name.to_ascii_lowercase() {
                out.push(Problem::new(format!(
                    "Template name {name:?} must be lowercase."
                )));
            }
        }
        for name in self.conversations.keys() {
            if !crate::one_file(name) || !crate::resource_name(name) {
                out.push(Problem::new(format!(
                    "Conversation name {name:?} is not a valid resource name."
                )));
            }
            if name != &name.to_ascii_lowercase() {
                out.push(Problem::new(format!(
                    "Conversation name {name:?} must be lowercase."
                )));
            }
        }
        if !self.kinds.is_empty()
            && let Err(err) = (KindsFile {
                kinds: self.kinds.clone(),
            })
            .check()
        {
            out.push(Problem::new(err));
        }
        for (stem, cut_file) in &self.cuts {
            if let Err(err) = cut_file.check() {
                out.push(Problem::new(format!("ja/cuts/{stem}.toml: {err}")));
            }
        }
        out
    }

    /// Computes the `[capabilities]` set required for this project (D2).
    pub fn computed_capabilities(&self) -> ComputedCapabilities {
        let mut caps = ComputedCapabilities {
            assets: true,
            ..ComputedCapabilities::default()
        };
        if !self.own_quest_categories().is_empty() {
            caps.records = true;
        }
        let mut inspect_area = |area: &AreaFile| {
            if !area_is_empty(area) {
                for cap in area.capabilities() {
                    caps.add_level(cap);
                }
            }
        };
        inspect_area(&self.area_file);
        for level in self.parked.values() {
            inspect_area(&level.area_file);
        }
        let mut inspect_map = |map: Option<&MapFile>| {
            if let Some(map) = map {
                for cap in map.capabilities() {
                    caps.add_level(cap);
                }
            }
        };
        inspect_map(self.map.as_ref());
        for level in self.parked.values() {
            inspect_map(level.map.as_ref());
        }
        if !self.kinds.is_empty() || has_kept_bakes(&self.folder) {
            caps.lighting = true;
        }
        if !self.cuts.is_empty() {
            caps.ja_assets = true;
        }
        caps
    }

    /// Renders `mod.toml` (`engine_api = "0.4"`) for this project.
    pub fn mod_toml(&self) -> String {
        let caps = self.computed_capabilities();
        let mut out = String::new();
        out.push_str("[mod]\n");
        out.push_str(&format!("id = {}\n", crate::quoted(&self.id)));
        out.push_str(&format!("name = {}\n", crate::quoted(&self.name)));
        out.push_str(&format!("version = {}\n", crate::quoted(&self.version)));
        out.push_str(&format!("game = {}\n", crate::quoted(&self.game)));
        out.push_str(&format!(
            "engine_api = {}\n",
            crate::quoted(LEVEL_DATA_ENGINE_API)
        ));
        out.push_str(&format!("redistributable = {}\n", self.redistributable));
        if !self.authors.is_empty() {
            let list: Vec<String> = self.authors.iter().map(|a| crate::quoted(a)).collect();
            out.push_str(&format!("authors = [{}]\n", list.join(", ")));
        }
        let described = [
            ("description", &self.description),
            ("license", &self.license),
            ("repository", &self.repository),
        ];
        for (key, text) in described {
            if let Some(text) = text.as_ref().filter(|text| !text.trim().is_empty()) {
                out.push_str(&format!("{key} = {}\n", crate::quoted(text)));
            }
        }
        if !self.requires_mods.is_empty() {
            let list: Vec<String> = self
                .requires_mods
                .iter()
                .map(|m| crate::quoted(m))
                .collect();
            out.push_str(&format!("\n[requires]\nmods = [{}]\n", list.join(", ")));
        }
        out.push_str("\n[capabilities]\n");
        if caps.records {
            out.push_str("records = true\n");
        }
        if caps.assets {
            out.push_str("assets = true\n");
        }
        if caps.areas {
            out.push_str("areas = true\n");
        }
        if caps.lighting {
            out.push_str("lighting = true\n");
        }
        if caps.maps {
            out.push_str("maps = true\n");
        }
        if caps.ja_assets {
            out.push_str("ja_assets = true\n");
        }
        out
    }

    /// Renders `.kjk-studio/project.toml`.
    fn studio_project_toml(&self) -> String {
        let mut out = String::new();
        out.push_str("schema_version = 1\n");
        out.push_str(&format!("home_module = {}\n", crate::quoted(&self.home.0)));
        out.push_str(&format!("home_area = {}\n", crate::quoted(&self.home.1)));
        out.push_str(&format!(
            "active_module = {}\n",
            crate::quoted(&self.module)
        ));
        match &self.test_play {
            TestPlayMode::CleanInstall => {
                out.push_str("test_play = \"clean\"\n");
            }
            TestPlayMode::BaseProfile(name) => {
                out.push_str("test_play = \"base_profile\"\n");
                out.push_str(&format!("base_profile = {}\n", crate::quoted(name)));
            }
            TestPlayMode::WithInstallOverrides => {
                out.push_str("test_play = \"with_install_overrides\"\n");
            }
        }
        for (module, area) in self.level_list() {
            out.push_str(&format!(
                "\n[[level]]\nmodule = {}\narea = {}\n",
                crate::quoted(&module),
                crate::quoted(&area)
            ));
        }
        for (area, other) in &self.others {
            out.push_str(&format!(
                "\n[[other]]\nmodule = {}\narea = {}\n",
                crate::quoted(&other.module),
                crate::quoted(area)
            ));
        }
        out
    }

    /// Renders `.kjk-studio/bake-levels.toml`.
    fn bake_levels_toml(&self) -> Option<String> {
        let mut all: BTreeMap<&str, &BTreeMap<String, f32>> = BTreeMap::new();
        if !self.levels.is_empty() {
            all.insert(&self.module, &self.levels);
        }
        for (module, rooms) in &self.parked_levels {
            if !rooms.is_empty() {
                all.insert(module, rooms);
            }
        }
        if all.is_empty() {
            return None;
        }
        let mut out = String::from("schema_version = 1\n");
        for (module, rooms) in all {
            out.push_str(&format!("\n[levels.{}]\n", crate::quoted(module)));
            for (room, level) in rooms {
                out.push_str(&format!("{} = {level:?}\n", crate::quoted(room)));
            }
        }
        Some(out)
    }

    /// Saves the project to `self.folder` as a valid `engine_api = "0.4"`
    /// mod folder.
    ///
    /// Ordering (finding 65):
    /// 1. Validate `problems()`.
    /// 2. Write every new/updated data file to a sibling `.new` temp file
    ///    and atomically rename it into place.
    /// 3. Write `.kjk-studio/project.toml` and `mod.toml` atomically as the
    ///    commit step.
    /// 4. ONLY after all writes succeed, delete obsolete `.git`, `.are`
    ///    (finding 27), `.dlg`, template (finding 66 exact-case match),
    ///    `areas/*.toml`, `maps/*.toml`, `lighting/kinds.toml`,
    ///    `records/quests.rec.toml`, and `ja/cuts/*.toml` files.
    pub fn save(&self) -> Result<(), String> {
        let problems = self.problems();
        if let Some(first) = problems.first() {
            return Err(first.message.clone());
        }

        let override_dir = self.folder.join("override");
        let areas_dir = self.folder.join("areas");
        let maps_dir = self.folder.join("maps");
        let lighting_dir = self.folder.join("lighting");
        let records_dir = self.folder.join("records");
        let cuts_dir = self.folder.join("ja").join("cuts");
        let studio_dir = self.folder.join(STUDIO_DIR);

        // Stage 1: build the full list of files to write and track every
        // target filename that must stay alive after the commit.
        let mut writes: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        let mut kept_override: BTreeSet<String> = BTreeSet::new();
        let mut kept_areas: BTreeSet<String> = BTreeSet::new();
        let mut kept_maps: BTreeSet<String> = BTreeSet::new();
        let mut kept_cuts: BTreeSet<String> = BTreeSet::new();

        // Active + parked levels
        let mut push_level = |module: &str,
                              area: &str,
                              git: &Gff,
                              area_file: &AreaFile,
                              are: Option<&Gff>,
                              map: Option<&MapFile>| {
            let git_name = format!("{area}.git");
            kept_override.insert(git_name.clone());
            writes.push((override_dir.join(&git_name), git.write()));

            if let Some(are) = are {
                let are_name = format!("{area}.are");
                kept_override.insert(are_name.clone());
                writes.push((override_dir.join(&are_name), are.write()));
            }
            if !area_is_empty(area_file) {
                let mut stamped = area_file.clone();
                stamped.module = module.to_string();
                let area_name = format!("{module}.toml");
                kept_areas.insert(area_name.clone());
                writes.push((areas_dir.join(&area_name), stamped.write().into_bytes()));
            }
            if let Some(map) = map {
                let map_name = format!("{module}.toml");
                kept_maps.insert(map_name.clone());
                writes.push((maps_dir.join(&map_name), map.write().into_bytes()));
            }
        };

        push_level(
            &self.module,
            &self.area,
            &self.git,
            &self.area_file,
            self.are.as_ref(),
            self.map.as_ref(),
        );
        for (module, level) in &self.parked {
            push_level(
                module,
                &level.area,
                &level.git,
                &level.area_file,
                level.are.as_ref(),
                level.map.as_ref(),
            );
        }
        for (area, other) in &self.others {
            let git_name = format!("{area}.git");
            kept_override.insert(git_name.clone());
            writes.push((override_dir.join(&git_name), other.git.write()));
        }

        // Templates (never write global.jrl into override/)
        for (name, made) in &self.templates {
            if name == journal::NAME && made.restype == ResType::JRL {
                continue;
            }
            let file_name = format!("{name}.{}", template::extension(made.restype));
            kept_override.insert(file_name.clone());
            writes.push((override_dir.join(&file_name), made.gff.write()));
        }

        // Conversations
        for (name, dlg) in &self.conversations {
            let file_name = format!("{name}.dlg");
            kept_override.insert(file_name.clone());
            writes.push((override_dir.join(&file_name), dlg.write()));
        }

        // Quests -> records/quests.rec.toml (finding 68)
        let own_quests = self.own_quest_categories();
        let has_quests = !own_quests.is_empty();
        if has_quests {
            let rec_text = journal::write_quests_rec(&self.game, &own_quests);
            writes.push((records_dir.join("quests.rec.toml"), rec_text.into_bytes()));
        }

        // Light kinds -> lighting/kinds.toml
        let has_kinds = !self.kinds.is_empty();
        if has_kinds {
            let text = (KindsFile {
                kinds: self.kinds.clone(),
            })
            .write();
            writes.push((lighting_dir.join("kinds.toml"), text.into_bytes()));
        }

        // Jedi Academy cuts -> ja/cuts/<stem>.toml
        for (stem, cut_file) in &self.cuts {
            let file_name = format!("{stem}.toml");
            kept_cuts.insert(file_name.clone());
            writes.push((cuts_dir.join(&file_name), cut_file.write().into_bytes()));
        }

        // Bake levels -> .kjk-studio/bake-levels.toml
        let bake_levels = self.bake_levels_toml();
        if let Some(ref text) = bake_levels {
            writes.push((studio_dir.join(BAKE_LEVELS_FILE), text.as_bytes().to_vec()));
        }

        // Stage 2: write and atomically replace all data files first.
        for (path, bytes) in &writes {
            write_atomic(path, bytes)?;
        }

        // Stage 3: commit manifests atomically last.
        let mod_toml = self.mod_toml();
        // Verify our generated mod.toml parses cleanly through ModManifest.
        ModManifest::from_toml(&mod_toml).map_err(|err| {
            format!("internal error: generated mod.toml failed validation: {err}")
        })?;
        write_atomic(
            &studio_dir.join(STUDIO_PROJECT_FILE),
            self.studio_project_toml().as_bytes(),
        )?;
        write_atomic(&self.folder.join(MOD_MANIFEST_FILE), mod_toml.as_bytes())?;

        // Stage 4: clean up obsolete files ONLY after commit succeeded
        // (findings 27, 65, 66).
        clean_override(&override_dir, &kept_override)?;
        clean_toml_dir(&areas_dir, &kept_areas)?;
        clean_toml_dir(&maps_dir, &kept_maps)?;
        clean_toml_dir(&cuts_dir, &kept_cuts)?;
        if !has_quests {
            remove_if_exists(&records_dir.join("quests.rec.toml"))?;
        }
        if !has_kinds {
            remove_if_exists(&lighting_dir.join("kinds.toml"))?;
        }
        if bake_levels.is_none() {
            remove_if_exists(&studio_dir.join(BAKE_LEVELS_FILE))?;
        }
        Ok(())
    }

    /// Opens a Studio project from `folder` on its saved active level (or
    /// home level if no active level is recorded).
    pub fn open(folder: &Path) -> Result<Project, String> {
        Project::open_on(folder, None)
    }

    /// Opens a Studio project from `folder`, optionally selecting `module`
    /// as the active level.
    pub fn open_on(folder: &Path, target_module: Option<&str>) -> Result<Project, String> {
        let manifest_path = folder.join(MOD_MANIFEST_FILE);
        let manifest_text = std::fs::read_to_string(&manifest_path)
            .map_err(|err| format!("{}: {err}", manifest_path.display()))?;
        let manifest = ModManifest::from_toml(&manifest_text)
            .map_err(|err| format!("{}: {err}", manifest_path.display()))?;

        let studio_dir = folder.join(STUDIO_DIR);
        let studio_path = studio_dir.join(STUDIO_PROJECT_FILE);
        let studio_text = std::fs::read_to_string(&studio_path)
            .map_err(|err| format!("{}: {err}", studio_path.display()))?;
        let meta = parse_studio_project(&studio_text)
            .map_err(|err| format!("{}: {err}", studio_path.display()))?;

        let override_dir = folder.join("override");
        let areas_dir = folder.join("areas");
        let maps_dir = folder.join("maps");
        let lighting_path = folder.join("lighting").join("kinds.toml");
        let quests_path = folder.join(QUESTS_REC_REL);
        let cuts_dir = folder.join("ja").join("cuts");

        // Reject duplicate area resrefs across listed levels and others
        // (finding 26).
        let mut seen_areas: BTreeSet<String> = BTreeSet::new();
        for (module, area) in &meta.levels {
            if let Some(err) = crate::file_name_problem(module) {
                return Err(err);
            }
            if let Some(err) = crate::file_name_problem(area) {
                return Err(err);
            }
            if !seen_areas.insert(area.clone()) {
                return Err(format!(
                    "Duplicate area resref {area:?} in {}",
                    studio_path.display()
                ));
            }
        }
        for (module, area) in &meta.others {
            if let Some(err) = crate::file_name_problem(module) {
                return Err(err);
            }
            if let Some(err) = crate::file_name_problem(area) {
                return Err(err);
            }
            if !seen_areas.insert(area.clone()) {
                return Err(format!(
                    "Duplicate area resref {area:?} in {}",
                    studio_path.display()
                ));
            }
        }

        let active_module = target_module
            .map(str::to_ascii_lowercase)
            .or(meta.active_module)
            .unwrap_or_else(|| meta.home.0.clone());

        let mut loaded_levels: BTreeMap<String, Level> = BTreeMap::new();
        for (module, area) in &meta.levels {
            let git = read_gff_ci(&override_dir, area, "git")?;
            let are = read_opt_gff_ci(&override_dir, area, "are")?;
            let area_file = read_opt_area(&areas_dir, module)?;
            let map = read_opt_map(&maps_dir, module)?;
            loaded_levels.insert(
                module.clone(),
                Level {
                    area: area.clone(),
                    git,
                    area_file,
                    are,
                    map,
                },
            );
        }

        let active = loaded_levels.remove(&active_module).ok_or_else(|| {
            format!(
                "Project {:?} has no level named {active_module:?}.",
                manifest.id
            )
        })?;

        let mut others = BTreeMap::new();
        for (module, area) in meta.others {
            let git = read_gff_ci(&override_dir, &area, "git")?;
            others.insert(area, OtherArea { module, git });
        }

        // Templates and conversations (finding 66: detect case collisions
        // on BOTH templates and .dlg files).
        let mut templates = read_templates(&override_dir)?;
        let conversations = read_conversations(&override_dir)?;

        // Quests from records/quests.rec.toml (finding 68).
        let mut own_quest_tags = BTreeSet::new();
        if quests_path.exists() {
            let rec_text = std::fs::read_to_string(&quests_path)
                .map_err(|err| format!("{}: {err}", quests_path.display()))?;
            let cats = journal::read_quests_rec(&rec_text, QUESTS_REC_REL)?;
            let mut jrl = journal::empty();
            for cat in cats {
                let tag = journal::category_tag(&cat).to_ascii_lowercase();
                own_quest_tags.insert(tag);
                journal::upsert_category(&mut jrl, cat);
            }
            templates.insert(
                journal::NAME.to_string(),
                Template {
                    restype: ResType::JRL,
                    from: journal::NAME.to_string(),
                    gff: jrl,
                },
            );
        }

        // Light kinds
        let kinds = if lighting_path.exists() {
            let text = std::fs::read_to_string(&lighting_path)
                .map_err(|err| format!("{}: {err}", lighting_path.display()))?;
            KindsFile::parse(&text)
                .map_err(|err| format!("{}: {err}", lighting_path.display()))?
                .kinds
        } else {
            Vec::new()
        };

        // Jedi Academy cuts
        let cuts = read_cuts(&cuts_dir)?;

        // Bake room levels
        let mut all_bake_levels = read_bake_levels(&studio_dir.join(BAKE_LEVELS_FILE))?;
        let levels = all_bake_levels
            .remove(&active_module)
            .unwrap_or_else(BTreeMap::new);

        Ok(Project {
            id: manifest.id,
            name: manifest.name,
            version: manifest.version,
            authors: manifest.authors,
            description: manifest.description,
            license: manifest.license,
            repository: manifest.repository,
            redistributable: manifest.redistributable,
            requires_mods: manifest.requires_mods,
            folder: folder.to_path_buf(),
            game: manifest.game.key().to_string(),
            module: active_module,
            area: active.area,
            git: active.git,
            area_file: active.area_file,
            lower_area: None,
            templates,
            own_quest_tags,
            map: active.map,
            cuts,
            kinds,
            lower_kinds: Vec::new(),
            levels,
            parked_levels: all_bake_levels,
            others,
            are: active.are,
            conversations,
            home: meta.home,
            parked: loaded_levels,
            test_play: meta.test_play,
        })
    }
}

/// Capabilities automatically computed for a Studio project's `mod.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComputedCapabilities {
    pub records: bool,
    pub assets: bool,
    pub areas: bool,
    pub lighting: bool,
    pub maps: bool,
    pub ja_assets: bool,
}

impl ComputedCapabilities {
    fn add_level(&mut self, cap: Capability) {
        match cap {
            Capability::Areas => self.areas = true,
            Capability::Lighting => self.lighting = true,
            Capability::Maps => self.maps = true,
            Capability::JaAssets => self.ja_assets = true,
        }
    }
}

fn check_display_name(name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Project name cannot be empty.".to_string());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("Project name cannot contain control characters or newlines.".to_string());
    }
    Ok(())
}

fn check_version(version: &str) -> Result<(), String> {
    let trimmed = version.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err("Project version must be non-empty plain text.".to_string());
    }
    Ok(())
}

fn check_game(game: &str) -> Result<(), String> {
    match game.to_ascii_lowercase().as_str() {
        "k1" | "tsl" => Ok(()),
        other => Err(format!(
            "Unknown game {other:?}: expected \"k1\" or \"tsl\"."
        )),
    }
}

/// Whether an `AreaFile` carries no additions, removals, sun or `own_lights`.
pub fn area_is_empty(area: &AreaFile) -> bool {
    area.own_lights.is_none()
        && area.remove.is_empty()
        && area.props.is_empty()
        && area.panels.is_empty()
        && area.boxes.is_empty()
        && area.links.is_empty()
        && area.effects.is_empty()
        && area.lights.is_empty()
        && area.lamps.is_empty()
        && area.sun.is_none()
}

fn has_entry(area: &AreaFile, kind: EntryKind, name: &str) -> bool {
    match kind {
        EntryKind::Prop => area.props.iter().any(|e| e.name == name),
        EntryKind::Panel => area.panels.iter().any(|e| e.name == name),
        EntryKind::Box => area.boxes.iter().any(|e| e.name == name),
        EntryKind::Link => area.links.iter().any(|e| e.name == name),
        EntryKind::Effect => area.effects.iter().any(|e| e.name == name),
        EntryKind::Light => area.lights.iter().any(|e| e.name == name),
        EntryKind::Lamp => area.lamps.iter().any(|e| e.name == name),
    }
}

fn remove_own_entry(area: &mut AreaFile, kind: EntryKind, name: &str) -> bool {
    let remove = |before: usize, after: usize| after < before;
    match kind {
        EntryKind::Prop => {
            let n = area.props.len();
            area.props.retain(|e| e.name != name);
            remove(n, area.props.len())
        }
        EntryKind::Panel => {
            let n = area.panels.len();
            area.panels.retain(|e| e.name != name);
            remove(n, area.panels.len())
        }
        EntryKind::Box => {
            let n = area.boxes.len();
            area.boxes.retain(|e| e.name != name);
            remove(n, area.boxes.len())
        }
        EntryKind::Link => {
            let n = area.links.len();
            area.links.retain(|e| e.name != name);
            remove(n, area.links.len())
        }
        EntryKind::Effect => {
            let n = area.effects.len();
            area.effects.retain(|e| e.name != name);
            remove(n, area.effects.len())
        }
        EntryKind::Light => {
            let n = area.lights.len();
            area.lights.retain(|e| e.name != name);
            remove(n, area.lights.len())
        }
        EntryKind::Lamp => {
            let n = area.lamps.len();
            area.lamps.retain(|e| e.name != name);
            remove(n, area.lamps.len())
        }
    }
}

fn upsert_by_name<T>(list: &mut Vec<T>, item: T, name: impl Fn(&T) -> &str) -> usize {
    let target = name(&item).to_string();
    if let Some(pos) = list.iter().position(|existing| name(existing) == target) {
        list[pos] = item;
        pos
    } else {
        list.push(item);
        list.len() - 1
    }
}

fn check_level_contents(
    module: &str,
    git: &Gff,
    area_file: &AreaFile,
    map: Option<&MapFile>,
    out: &mut Vec<Problem>,
) {
    check_git_entries(module, git, out);
    if !area_is_empty(area_file) {
        let mut checked = area_file.clone();
        checked.module = module.to_string();
        if let Err(err) = checked.check() {
            out.push(Problem::new(format!("areas/{module}.toml: {err}")));
        }
    }
    if let Some(map) = map
        && let Err(err) = map.check()
    {
        out.push(Problem::new(format!("maps/{module}.toml: {err}")));
    }
}

fn check_git_entries(owner: &str, git: &Gff, out: &mut Vec<Problem>) {
    for entry in git::entries(git) {
        if crate::game_bytes(&entry.tag).len() > TAG_LEN {
            out.push(Problem::new(format!(
                "{owner}: {:?} #{} has a tag longer than {TAG_LEN} characters.",
                entry.kind, entry.index
            )));
        }
        if entry.template.len() > RESREF_LEN {
            out.push(Problem::new(format!(
                "{owner}: {:?} #{} has a template resref longer than {RESREF_LEN} characters.",
                entry.kind, entry.index
            )));
        }
        if !entry.position.iter().all(|v| v.is_finite()) || !entry.facing.is_finite() {
            out.push(Problem::new(format!(
                "{owner}: {:?} #{} has a non-finite position or facing.",
                entry.kind, entry.index
            )));
        }
    }
}

/// The folder of the bake that the project in `folder` keeps of `module`:
/// `bakes/<module>/`.
pub fn kept_bake_path(folder: &Path, module: &str) -> PathBuf {
    folder.join("bakes").join(module.to_ascii_lowercase())
}

/// Copies the bake in `shown` into the project in `folder`, in place of the
/// bake that the project kept of `module` before. Returns the folder of the
/// kept bake (`kept_bake_path`) and how many baked lightmaps it holds.
///
/// Only the files that the game reads are copied (`level_data::is_bake_file`),
/// because `kjk mod check` refuses a mod with any other file there. The copy
/// is made in the editor's own folder first, so a file that cannot be copied
/// leaves the bake kept before as it was.
pub fn keep_bake(shown: &Path, folder: &Path, module: &str) -> Result<(PathBuf, usize), String> {
    let kept = kept_bake_path(folder, module);
    if shown == kept {
        return Err("Active bake is already saved in this project.".into());
    }
    let new = kept_bake_path(&folder.join(STUDIO_DIR), &format!("{module}.new"));
    let result = copy_bake(shown, &new).and_then(|lightmaps| {
        remove_dir_if_exists(&kept)?;
        let into = kept.parent().unwrap_or(folder);
        std::fs::create_dir_all(into).map_err(|err| format!("{}: {err}", into.display()))?;
        std::fs::rename(&new, &kept).map_err(|err| format!("{}: {err}", kept.display()))?;
        Ok((kept, lightmaps))
    });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&new);
    }
    result
}

/// Copies the files of the bake in `from` that the game reads into the new
/// folder `to`. Returns how many of them are baked lightmaps. A bake with no
/// lightmap is refused.
fn copy_bake(from: &Path, to: &Path) -> Result<usize, String> {
    remove_dir_if_exists(to)?;
    std::fs::create_dir_all(to).map_err(|err| format!("{}: {err}", to.display()))?;
    let reading = |err| format!("reading {}: {err}", from.display());
    let mut lightmaps = 0;
    for entry in std::fs::read_dir(from).map_err(reading)? {
        let path = entry.map_err(reading)?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !path.is_file() || !level_data::is_bake_file(name) {
            continue;
        }
        std::fs::copy(&path, to.join(name))
            .map_err(|err| format!("copying {}: {err}", path.display()))?;
        lightmaps += usize::from(level_data::is_baked_lightmap(name));
    }
    if lightmaps == 0 {
        return Err(format!("{} has no baked lightmaps.", from.display()));
    }
    Ok(lightmaps)
}

fn has_kept_bakes(folder: &Path) -> bool {
    let bakes = folder.join("bakes");
    let Ok(entries) = std::fs::read_dir(bakes) else {
        return false;
    };
    for entry in entries.flatten() {
        if entry.path().is_dir()
            && let Ok(files) = std::fs::read_dir(entry.path())
        {
            for file in files.flatten() {
                let rel = format!(
                    "bakes/{}/{}",
                    entry.file_name().to_string_lossy(),
                    file.file_name().to_string_lossy()
                );
                if matches!(LevelPath::of(&rel), Some(Ok(LevelPath::Bake { .. }))) {
                    return true;
                }
            }
        }
    }
    false
}

/// Writes `bytes` to `path` via a sibling `.new` temporary file and atomic
/// rename, creating parent directories if needed.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    }
    let mut temp_name = path
        .file_name()
        .map_or_else(std::ffi::OsString::new, |name| name.to_os_string());
    temp_name.push(".new");
    let temp = path.with_file_name(temp_name);
    std::fs::write(&temp, bytes).map_err(|err| format!("{}: {err}", temp.display()))?;
    std::fs::rename(&temp, path).map_err(|err| {
        let _ = std::fs::remove_file(&temp);
        format!("{}: {err}", path.display())
    })
}

fn remove_if_exists(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

fn remove_dir_if_exists(path: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("removing {}: {err}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Cleans obsolete managed files in `dir` after Stage 3 commit.
///
/// On case-sensitive filesystems, a stale mixed-case copy beside the freshly
/// written lowercase file is removed. On case-insensitive, case-preserving
/// filesystems (APFS, NTFS), Stage 2 overwrote the existing mixed-case entry
/// in place without changing its directory name, so it is normalized to
/// lowercase via a two-step rename instead of being deleted (findings 27, 65,
/// 66).
fn clean_dir_entries(
    dir: &Path,
    kept: &BTreeSet<String>,
    is_managed: impl Fn(&Path) -> bool,
) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    let mut present: BTreeSet<String> = BTreeSet::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let owned = file_name.to_string();
        present.insert(owned.clone());
        files.push((owned, path));
    }
    for (file_name, path) in files {
        if !is_managed(&path) || kept.contains(&file_name) {
            continue;
        }
        let lower = file_name.to_ascii_lowercase();
        if kept.contains(&lower) && !present.contains(&lower) {
            let target = dir.join(&lower);
            let temp = dir.join(format!("{lower}.casefix"));
            remove_if_exists(&temp)?;
            std::fs::rename(&path, &temp).map_err(|err| format!("{}: {err}", path.display()))?;
            std::fs::rename(&temp, &target).map_err(|err| {
                let _ = std::fs::rename(&temp, &path);
                format!("{}: {err}", target.display())
            })?;
            present.insert(lower);
        } else {
            remove_if_exists(&path)?;
        }
    }
    Ok(())
}

/// Removes obsolete `.git`, `.are`, `.dlg`, and template files from
/// `override/`, preserving `.nss` scripts and any unrelated mod assets.
fn clean_override(override_dir: &Path, kept: &BTreeSet<String>) -> Result<(), String> {
    clean_dir_entries(override_dir, kept, |path| {
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return false;
        };
        let ext_lower = ext.to_ascii_lowercase();
        matches!(ext_lower.as_str(), "git" | "are" | "dlg")
            || template::TYPES.iter().any(|&(_, e)| e == ext_lower)
    })
}

fn clean_toml_dir(dir: &Path, kept: &BTreeSet<String>) -> Result<(), String> {
    clean_dir_entries(dir, kept, |path| {
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
    })
}

struct StudioMeta {
    home: (String, String),
    active_module: Option<String>,
    levels: Vec<(String, String)>,
    others: Vec<(String, String)>,
    test_play: TestPlayMode,
}

fn parse_studio_project(text: &str) -> Result<StudioMeta, String> {
    let doc: toml_edit::DocumentMut = text.parse().map_err(|err| format!("{err}"))?;
    let home_module = doc
        .get("home_module")
        .and_then(toml_edit::Item::as_str)
        .ok_or("missing `home_module`")?
        .to_ascii_lowercase();
    let home_area = doc
        .get("home_area")
        .and_then(toml_edit::Item::as_str)
        .ok_or("missing `home_area`")?
        .to_ascii_lowercase();
    let active_module = doc
        .get("active_module")
        .and_then(toml_edit::Item::as_str)
        .map(str::to_ascii_lowercase);
    let test_play = match doc.get("test_play").and_then(toml_edit::Item::as_str) {
        None | Some("clean") => TestPlayMode::CleanInstall,
        Some("base_profile") => {
            let profile = doc
                .get("base_profile")
                .and_then(toml_edit::Item::as_str)
                .filter(|s| !s.trim().is_empty())
                .ok_or("`test_play = \"base_profile\"` requires non-empty `base_profile`")?;
            TestPlayMode::BaseProfile(profile.to_string())
        }
        Some("with_install_overrides") => TestPlayMode::WithInstallOverrides,
        Some(other) => return Err(format!("unknown `test_play` mode {other:?}")),
    };
    let mut levels = Vec::new();
    if let Some(arr) = doc
        .get("level")
        .and_then(toml_edit::Item::as_array_of_tables)
    {
        for tbl in arr.iter() {
            let module = tbl
                .get("module")
                .and_then(toml_edit::Item::as_str)
                .ok_or("[[level]] missing `module`")?
                .to_ascii_lowercase();
            let area = tbl
                .get("area")
                .and_then(toml_edit::Item::as_str)
                .ok_or("[[level]] missing `area`")?
                .to_ascii_lowercase();
            levels.push((module, area));
        }
    }
    if levels.is_empty() {
        levels.push((home_module.clone(), home_area.clone()));
    }
    let mut others = Vec::new();
    if let Some(arr) = doc
        .get("other")
        .and_then(toml_edit::Item::as_array_of_tables)
    {
        for tbl in arr.iter() {
            let module = tbl
                .get("module")
                .and_then(toml_edit::Item::as_str)
                .ok_or("[[other]] missing `module`")?
                .to_ascii_lowercase();
            let area = tbl
                .get("area")
                .and_then(toml_edit::Item::as_str)
                .ok_or("[[other]] missing `area`")?
                .to_ascii_lowercase();
            others.push((module, area));
        }
    }
    Ok(StudioMeta {
        home: (home_module, home_area),
        active_module,
        levels,
        others,
        test_play,
    })
}

fn find_file_unique_ci(dir: &Path, stem: &str, ext: &str) -> Result<Option<PathBuf>, String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(None);
    };
    let mut found: Option<PathBuf> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let s = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let e = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if s.eq_ignore_ascii_case(stem) && e.eq_ignore_ascii_case(ext) {
            if let Some(first) = found {
                return Err(format!(
                    "Case collision in {}: both {} and {} exist.",
                    dir.display(),
                    first.display(),
                    path.display()
                ));
            }
            found = Some(path);
        }
    }
    Ok(found)
}

fn read_gff_ci(dir: &Path, stem: &str, ext: &str) -> Result<Gff, String> {
    let path = find_file_unique_ci(dir, stem, ext)?
        .ok_or_else(|| format!("Missing required file {}/{stem}.{ext}", dir.display()))?;
    let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    Gff::parse(&bytes).map_err(|err| format!("{}: {err}", path.display()))
}

fn read_opt_gff_ci(dir: &Path, stem: &str, ext: &str) -> Result<Option<Gff>, String> {
    let Some(path) = find_file_unique_ci(dir, stem, ext)? else {
        return Ok(None);
    };
    let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    Gff::parse(&bytes)
        .map(Some)
        .map_err(|err| format!("{}: {err}", path.display()))
}

fn read_opt_area(areas_dir: &Path, module: &str) -> Result<AreaFile, String> {
    let Some(path) = find_file_unique_ci(areas_dir, module, "toml")? else {
        return Ok(AreaFile {
            module: module.to_string(),
            ..AreaFile::default()
        });
    };
    let text =
        std::fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    let area = AreaFile::parse(&text).map_err(|err| format!("{}: {err}", path.display()))?;
    if area.module != module {
        return Err(format!(
            "{}: area file names module {:?}, expected {module:?}",
            path.display(),
            area.module
        ));
    }
    Ok(area)
}

fn read_opt_map(maps_dir: &Path, module: &str) -> Result<Option<MapFile>, String> {
    let Some(path) = find_file_unique_ci(maps_dir, module, "toml")? else {
        return Ok(None);
    };
    let text =
        std::fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    let map = MapFile::parse(&text).map_err(|err| format!("{}: {err}", path.display()))?;
    if map.module != module {
        return Err(format!(
            "{}: map file names module {:?}, expected {module:?}",
            path.display(),
            map.module
        ));
    }
    Ok(Some(map))
}

fn read_templates(override_dir: &Path) -> Result<BTreeMap<String, Template>, String> {
    let mut out = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(override_dir) else {
        return Ok(out);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let Some(&(restype, _)) = template::TYPES
            .iter()
            .find(|&&(_, e)| e.eq_ignore_ascii_case(ext))
        else {
            continue;
        };
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = stem.to_ascii_lowercase();
        if out.contains_key(&lower) {
            return Err(format!(
                "Duplicate template {lower:?} (case collision) in {}",
                override_dir.display()
            ));
        }
        let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        let gff = Gff::parse(&bytes).map_err(|err| format!("{}: {err}", path.display()))?;
        out.insert(
            lower.clone(),
            Template {
                restype,
                from: lower,
                gff,
            },
        );
    }
    Ok(out)
}

fn read_conversations(override_dir: &Path) -> Result<BTreeMap<String, Gff>, String> {
    let mut out = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(override_dir) else {
        return Ok(out);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("dlg"))
        {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = stem.to_ascii_lowercase();
        if out.contains_key(&lower) {
            return Err(format!(
                "Duplicate conversation {lower:?} (case collision) in {}",
                override_dir.display()
            ));
        }
        let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        let gff = Gff::parse(&bytes).map_err(|err| format!("{}: {err}", path.display()))?;
        out.insert(lower, gff);
    }
    Ok(out)
}

fn read_cuts(cuts_dir: &Path) -> Result<BTreeMap<String, CutFile>, String> {
    let mut out = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(cuts_dir) else {
        return Ok(out);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
        {
            continue;
        }
        let text =
            std::fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        let cut_file = CutFile::parse(&text).map_err(|err| format!("{}: {err}", path.display()))?;
        let stem = cut::file_stem(&cut_file.level);
        out.insert(stem, cut_file);
    }
    Ok(out)
}

fn read_bake_levels(path: &Path) -> Result<BTreeMap<String, BTreeMap<String, f32>>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(err) => return Err(format!("{}: {err}", path.display())),
    };
    let doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|err| format!("{}: {err}", path.display()))?;
    let mut out = BTreeMap::new();
    let Some(levels) = doc.get("levels").and_then(toml_edit::Item::as_table) else {
        return Ok(out);
    };
    for (module, item) in levels.iter() {
        let rooms_tbl = item
            .as_table()
            .ok_or_else(|| format!("{}: levels.{module} must be a table", path.display()))?;
        let mut rooms = BTreeMap::new();
        for (room, val) in rooms_tbl.iter() {
            let number = val
                .as_float()
                .or_else(|| val.as_integer().map(|v| v as f64))
                .map(|v| v as f32)
                .filter(|v| v.is_finite())
                .ok_or_else(|| {
                    format!(
                        "{}: levels.{module}.{room} must be a finite number",
                        path.display()
                    )
                })?;
            rooms.insert(room.to_ascii_lowercase(), number);
        }
        out.insert(module.to_ascii_lowercase(), rooms);
    }
    Ok(out)
}

/// Checks whether `name` is a valid kind of GIT object for `Project`
/// helpers.
pub fn is_valid_kind(kind: Kind) -> bool {
    Kind::ALL.contains(&kind)
}
