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
use std::sync::Arc;

use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffStruct};
use level_data::area::{AreaFile, EntryKind, EntryRef, Sun};
use level_data::cut::{self, CutFile};
use level_data::kinds::{KindsFile, LightKind};
use level_data::map::MapFile;
use level_data::merge::{merge_areas, merge_kinds};
use level_data::{Capability, LevelPath};
use record::shown::Shown;
use record::{EngineApi, LEVEL_DATA_ENGINE_API, ModManifest, ModSource, validate_mod_id};
use vfs::kjkm::MAX_ENTRY_UNCOMPRESSED;

use crate::editor::Target;
use crate::git::{self, Kind, RESREF_LEN, TAG_LEN};
use crate::journal;
use crate::keep::{Known, Quests, Save, Text, on_disk};
use crate::mod_files::{self, To, subfolder};
use crate::template::{self, Template};
use crate::toml_merge::merged;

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

/// The mods that Studio starts the game with beside the project (plan section
/// 5.13, decision D8, and section 11.3 of the mod manager's plan).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TestPlayMode {
    /// The mods of the profile that the player plays the project's game with.
    #[default]
    ActiveProfile,
    /// Only the game: install `override/` and Workshop off, required mods
    /// plus the project folder last.
    CleanInstall,
    /// The mods of the profile with this file name in `<kjk>/profiles/`.
    BaseProfile(String),
    /// With the install's `override/` and Workshop enabled, plus required
    /// mods and the project folder last.
    WithInstallOverrides,
}

/// The keys of `.kjk-studio/project.toml` that say the [`TestPlayMode`].
const TEST_PLAY_KEYS: [&str; 2] = ["test_play", "base_profile"];

impl TestPlayMode {
    /// The mode as keys and values of `.kjk-studio/project.toml`. The default
    /// needs none.
    fn fields(&self) -> Vec<(&'static str, &str)> {
        let [mode, profile] = TEST_PLAY_KEYS;
        match self {
            TestPlayMode::ActiveProfile => Vec::new(),
            TestPlayMode::CleanInstall => vec![(mode, "clean")],
            TestPlayMode::BaseProfile(name) => vec![(mode, "base_profile"), (profile, name)],
            TestPlayMode::WithInstallOverrides => vec![(mode, "with_install_overrides")],
        }
    }
}

/// A problem that blocks saving the project, with a plain message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub message: String,
    /// The object that the problem is about, and the module that has it.
    pub object: Option<(String, Target)>,
}

impl Problem {
    pub fn new(message: impl Into<String>) -> Problem {
        Problem {
            message: message.into(),
            object: None,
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

/// What the game itself has of the levels that a mod changes. Studio needs it
/// for a mod that has no copy of a level's objects.
pub trait Stock {
    /// The first area of `module` and the objects in it (its GIT).
    fn level(&self, module: &str) -> Result<(String, Gff), String>;
    /// The module that the area `area` belongs to.
    fn module_of(&self, area: &str) -> Option<String>;
    /// The module that Studio shows when a mod belongs to no level.
    fn first(&self) -> String;
}

/// The [`Stock`] of a computer without the game.
struct NoGame;

impl Stock for NoGame {
    fn level(&self, module: &str) -> Result<(String, Gff), String> {
        Err(format!(
            "the mod has no copy of the objects in {module}, and the game is not here"
        ))
    }

    fn module_of(&self, _: &str) -> Option<String> {
        None
    }

    fn first(&self) -> String {
        "the first level".to_string()
    }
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
    /// Project root directory (a valid mod folder; may live anywhere, D13),
    /// from the root of the disk ([`whole_path`]).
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
    /// The mods that test play has beside the project. [`Self::set_test_play`]
    /// changes and keeps it.
    pub test_play: TestPlayMode,
    /// The game's own GIT of each area that the mod has no copy of, by
    /// lowercase area resref. A save writes `override/<area>.git` only when
    /// the project's GIT differs from it.
    pub stock: BTreeMap<String, Gff>,
    /// The compiled scripts that came along with an object from another level
    /// of the game, by lowercase name. They wait here until a save writes
    /// `override/<name>.ncs`.
    pub brought: Arc<BTreeMap<String, Vec<u8>>>,
    /// What Studio could not show when it opened the mod, as sentences.
    pub notes: Vec<String>,
    /// The files of the mod that Studio read or wrote.
    pub known: Known,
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
            folder: whole_path(&folder)?,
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
            test_play: TestPlayMode::default(),
            stock: BTreeMap::new(),
            brought: Arc::default(),
            notes: Vec::new(),
            known: Known::of(&folder),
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
        let parked = self.active_level();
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

    /// The file of the script `name` with the ending `extension` in the mod's
    /// `override/`, as it is now. A name that no script can have is no file
    /// ([`crate::scripts::file`]).
    fn script_file(&self, name: &str, extension: &str) -> Option<Vec<u8>> {
        let file = crate::scripts::file(&self.override_dir(), name, extension)?;
        mod_files::read(&self.folder, &file).ok()
    }

    /// The source of the script `name` in the mod's folder, as it is now.
    pub fn source_now(&self, name: &str) -> Option<Vec<u8>> {
        self.script_file(name, "nss")
    }

    /// The compiled script `name` of the project, from the mod's folder or
    /// from those that wait for a save.
    pub fn compiled_script(&self, name: &str) -> Option<Vec<u8>> {
        self.script_file(name, "ncs")
            .or_else(|| self.brought.get(&name.to_ascii_lowercase()).cloned())
    }

    /// Whether the mod has no script `name` after the next save. Studio wrote
    /// the compiled script for an object from another level, and an undo took
    /// that object back.
    pub fn script_goes(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        let source = Path::new("override").join(format!("{name}.nss"));
        let file = self.override_dir().join(format!("{name}.ncs"));
        !self.brought.contains_key(&name)
            && self.known.content(&file).is_some()
            && on_disk(&self.folder, &source).is_none()
    }

    /// Path to the mod's `override/` folder (`<mod>/override`).
    pub fn override_dir(&self) -> PathBuf {
        subfolder(&self.folder, "override")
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
        (self.about()).toml(&self.computed_capabilities(), LEVEL_DATA_ENGINE_API)
    }

    fn about(&self) -> About {
        About {
            id: self.id.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            game: self.game.clone(),
            redistributable: self.redistributable,
            authors: self.authors.clone(),
            description: self.description.clone(),
            license: self.license.clone(),
            repository: self.repository.clone(),
            requires_mods: self.requires_mods.clone(),
        }
    }

    /// What `.kjk-studio/project.toml` says of this project.
    fn meta(&self) -> StudioMeta {
        StudioMeta {
            home: Some(self.home.clone()),
            active_module: Some(self.module.clone()),
            levels: self.level_list(),
            others: (self.others.iter())
                .map(|(area, other)| (other.module.clone(), area.clone()))
                .collect(),
            test_play: self.test_play.clone(),
        }
    }

    /// Chooses the mods that test play has beside the project. A project with a
    /// `.kjk-studio/project.toml` keeps the choice there at once. A mod that
    /// Studio never saved keeps it from the first save on.
    pub fn set_test_play(&mut self, mode: TestPlayMode) -> Result<(), String> {
        let path = self.folder.join(STUDIO_DIR).join(STUDIO_PROJECT_FILE);
        if let Some(had) = self.known.content(&path) {
            let mut meta = StudioMeta::parse(&String::from_utf8_lossy(&had))?;
            meta.test_play = mode.clone();
            let mut save = Save::new(&self.folder, &self.known);
            save.toml(&path, &meta);
            save.write()?;
            let left = save.finish()?;
            if !left.is_empty() {
                return Err(left.join(" "));
            }
        }
        self.test_play = mode;
        Ok(())
    }

    /// The room brightness targets of every level
    /// (`.kjk-studio/bake-levels.toml`).
    fn bake_levels(&self) -> BakeLevels {
        let own = std::iter::once((&self.module, &self.levels));
        BakeLevels(
            (self.parked_levels.iter().chain(own))
                .filter(|(_, rooms)| !rooms.is_empty())
                .map(|(module, rooms)| (module.clone(), rooms.clone()))
                .collect(),
        )
    }

    /// Saves the project to `self.folder` as a valid mod folder. Returns why
    /// each file that the save left alone was left alone (see `keep`).
    ///
    /// The order protects the project when the save stops in the middle:
    /// 1. The problems of the project are looked for before anything is
    ///    written.
    /// 2. Every file with data is written to a sibling `.new` file and renamed
    ///    into place, and `.kjk-studio/project.toml` is written the same way.
    /// 3. The files that the project no longer has are deleted.
    /// 4. `mod.toml` is written last. It declares the capabilities that the
    ///    files on the disk need after the save.
    pub fn save(&self) -> Result<Vec<String>, String> {
        self.save_with(&BTreeMap::new())
    }

    /// Saves the project as [`Self::save`] does, and `scripts` with it, each by
    /// its name and its bytes. `mod.toml` is written once, after the scripts.
    pub fn save_with(&self, scripts: &BTreeMap<String, Vec<u8>>) -> Result<Vec<String>, String> {
        let problems = self.problems();
        if let Some(first) = problems.first() {
            return Err(first.message.clone());
        }

        let override_dir = self.override_dir();
        let areas_dir = subfolder(&self.folder, "areas");
        let maps_dir = subfolder(&self.folder, "maps");
        let studio_dir = self.folder.join(STUDIO_DIR);
        let mut save = Save::new(&self.folder, &self.known);

        let active = self.active_level();
        for (module, level) in std::iter::once((&self.module, &active)).chain(&self.parked) {
            let area = &level.area;
            if self.stock.get(area) != Some(&level.git) {
                save.gff(&override_dir.join(format!("{area}.git")), &level.git);
            }
            if let Some(are) = &level.are {
                save.gff(&override_dir.join(format!("{area}.are")), are);
            }
            let mut area_file = level.area_file.clone();
            area_file.module = module.clone();
            save.toml(&areas_dir.join(format!("{module}.toml")), &area_file);
            if let Some(map) = &level.map {
                save.toml(&maps_dir.join(format!("{module}.toml")), map);
            }
        }
        for (area, other) in &self.others {
            save.gff(&override_dir.join(format!("{area}.git")), &other.git);
        }

        // Templates. The journal is written as records instead.
        for (name, made) in &self.templates {
            if name == journal::NAME && made.restype == ResType::JRL {
                continue;
            }
            let file_name = format!("{name}.{}", template::extension(made.restype));
            save.gff(&override_dir.join(file_name), &made.gff);
        }
        for (name, conversation) in &self.conversations {
            save.gff(&override_dir.join(format!("{name}.dlg")), conversation);
        }
        for (name, bytes) in &*self.brought {
            save.new_bytes(&override_dir.join(format!("{name}.ncs")), bytes);
        }

        let quests = Quests {
            game: self.game.clone(),
            categories: self.own_quest_categories(),
        };
        save.toml(&quests_path(&self.folder), &quests);
        let kinds = KindsFile {
            kinds: self.kinds.clone(),
        };
        save.toml(&kinds_path(&self.folder), &kinds);
        for (stem, cut_file) in &self.cuts {
            let path = cuts_dir(&self.folder).join(format!("{stem}.toml"));
            save.toml(&self.known.named(&path), cut_file);
        }
        save.toml(&studio_dir.join(BAKE_LEVELS_FILE), &self.bake_levels());
        save.toml(&studio_dir.join(STUDIO_PROJECT_FILE), &self.meta());
        self.plan_scripts(&mut save, scripts)?;
        save.write()?;
        save.keep(&self.folder.join(MOD_MANIFEST_FILE));
        save.remove()?;
        plan_mod_toml(
            &mut save,
            Some(&self.about()),
            &self.computed_capabilities(),
        );
        save.write()?;
        save.finish()
    }

    /// Writes `scripts` into `override/`, each by its name and its bytes, by
    /// the same rules as [`Self::save`]. Returns why each file that this left
    /// alone was left alone. [`Self::script`] then has what was written.
    pub fn save_scripts(&self, scripts: &BTreeMap<String, Vec<u8>>) -> Result<Vec<String>, String> {
        let mut save = Save::new(&self.folder, &self.known);
        self.plan_scripts(&mut save, scripts)?;
        save.write()?;
        // A project that was never saved has no mod.toml yet.
        if self
            .known
            .content(&self.folder.join(MOD_MANIFEST_FILE))
            .is_some()
        {
            plan_mod_toml(&mut save, None, &self.computed_capabilities());
            save.write()?;
        }
        save.finish()
    }

    fn plan_scripts(
        &self,
        save: &mut Save,
        scripts: &BTreeMap<String, Vec<u8>>,
    ) -> Result<(), String> {
        let folder = self.override_dir();
        for (name, bytes) in scripts {
            if let Some(problem) = crate::checks::script_problem(name) {
                return Err(problem);
            }
            save.bytes(&folder.join(format!("{name}.nss")), bytes);
        }
        Ok(())
    }

    /// What the script `name` of the project had when Studio last read or wrote
    /// it. Studio reads it now when it did not read it before.
    pub fn script(&self, name: &str) -> Option<Vec<u8>> {
        let path = self.override_dir().join(format!("{name}.nss"));
        (self.known.content(&path)).or_else(|| self.read_script(name))
    }

    /// Reads the script `name` of the project.
    pub fn read_script(&self, name: &str) -> Option<Vec<u8>> {
        let sources = crate::scripts::sources(&self.override_dir());
        let (_, path) = sources.into_iter().find(|(found, _)| found == name)?;
        self.known.read(&path).ok()
    }

    /// The version in the `mod.toml` that Studio last read or wrote.
    pub fn saved_version(&self) -> Option<String> {
        let had = self.known.content(&self.folder.join(MOD_MANIFEST_FILE))?;
        let manifest = ModManifest::from_toml(std::str::from_utf8(&had).ok()?);
        Some(manifest.ok()?.version)
    }

    /// The level that is being edited, in the form of the parked ones.
    fn active_level(&self) -> Level {
        Level {
            area: self.area.clone(),
            git: self.git.clone(),
            area_file: self.area_file.clone(),
            are: self.are.clone(),
            map: self.map.clone(),
        }
    }

    /// Opens a Studio project from `folder` on its saved active level (or
    /// home level if no active level is recorded). The mod must have its own
    /// copy of the objects of each level, as [`Self::open_with`] says.
    pub fn open(folder: &Path) -> Result<Project, String> {
        Project::open_on(folder, None)
    }

    /// Opens a Studio project from `folder`, optionally selecting `module`
    /// as the active level.
    pub fn open_on(folder: &Path, target_module: Option<&str>) -> Result<Project, String> {
        Project::open_with(folder, target_module, &NoGame)
    }

    /// Opens the mod in `folder`, whoever made it. `.kjk-studio/project.toml`
    /// names the levels of a mod that Studio saved before. Studio finds the
    /// levels of another mod in its files. Where the mod has no copy of the
    /// objects of a level, `stock` gives those of the game.
    ///
    /// Opening writes nothing.
    pub fn open_with(
        folder: &Path,
        target_module: Option<&str>,
        stock: &dyn Stock,
    ) -> Result<Project, String> {
        let folder = &whole_path(folder)?;
        let known = Known::of(folder);
        let manifest_path = folder.join(MOD_MANIFEST_FILE);
        // The same limits as those of `kjk mod check`, before Studio reads
        // anything.
        if manifest_path.is_file() {
            record::limits::check_files(folder)?;
        }
        let manifest_text = known.read_text(&manifest_path)?;
        let manifest = ModManifest::from_toml(&manifest_text)
            .map_err(|err| format!("{}: {err}", manifest_path.display()))?;
        if manifest.other_game.is_some() {
            return Err(format!(
                "{}: this mod is for both games, and kjk Studio can only edit a mod for one game",
                manifest_path.display()
            ));
        }
        check_game(manifest.game.key())?;

        let studio_dir = folder.join(STUDIO_DIR);
        let studio_path = studio_dir.join(STUDIO_PROJECT_FILE);
        let meta = StudioMeta::read_at(&studio_path, &known)?.unwrap_or_else(StudioMeta::default);

        // Reject duplicate area resrefs across listed levels and others
        // (finding 26).
        let mut seen_areas: BTreeSet<&str> = BTreeSet::new();
        for (module, area) in meta.levels.iter().chain(&meta.others) {
            for name in [module, area] {
                if let Some(err) = crate::file_name_problem(name) {
                    return Err(err);
                }
            }
            if !seen_areas.insert(area) {
                return Err(format!(
                    "Duplicate area resref {area:?} in {}",
                    studio_path.display()
                ));
            }
        }

        let files = Files {
            folder,
            known: &known,
            stock,
        };
        let target_module = target_module.map(str::to_ascii_lowercase);
        let mut found = files.levels(&meta, target_module.as_deref())?;
        let home = match meta.home {
            Some(home) => home,
            None => found
                .home
                .ok_or("The mod has no level that kjk Studio can show.")?,
        };
        let active_module = target_module
            .or(meta.active_module)
            .unwrap_or_else(|| home.0.clone());
        let active = found.levels.remove(&active_module).ok_or_else(|| {
            format!(
                "Project {:?} has no level named {active_module:?}.",
                manifest.id
            )
        })?;

        let override_dir = subfolder(folder, "override");
        let mut others = BTreeMap::new();
        for (module, area) in meta.others {
            let git = read_opt_gff_ci(&known, &override_dir, &area, "git")?.ok_or_else(|| {
                format!(
                    "Missing required file {}/{area}.git",
                    override_dir.display()
                )
            })?;
            others.insert(area, OtherArea { module, git });
        }

        // Templates and conversations (finding 66: detect case collisions
        // on BOTH templates and .dlg files).
        let mut templates = read_templates(&known, &override_dir, &mut found.notes)?;
        let conversations = read_conversations(&known, &override_dir)?;

        // Quests from records/quests.rec.toml (finding 68).
        let mut own_quest_tags = BTreeSet::new();
        if let Some(rec_text) = known.read_if_any(&quests_path(folder))? {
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
        let kinds_path = kinds_path(folder);
        let kinds = match known.read_if_any(&kinds_path)? {
            Some(text) => {
                (KindsFile::parse(&text))
                    .map_err(|err| format!("{}: {err}", kinds_path.display()))?
                    .kinds
            }
            None => Vec::new(),
        };

        // Jedi Academy cuts
        let cuts = read_cuts(&known, folder, &mut found.notes)?;

        // Bake room levels
        let bake_levels_path = studio_dir.join(BAKE_LEVELS_FILE);
        let mut all_bake_levels = match known.read_if_any(&bake_levels_path)? {
            Some(text) => {
                BakeLevels::parse(&text)
                    .map_err(|err| format!("{}: {err}", bake_levels_path.display()))?
                    .0
            }
            None => BTreeMap::new(),
        };
        let levels = (all_bake_levels.remove(&active_module)).unwrap_or_else(BTreeMap::new);

        if let Ok(needs) = ComputedCapabilities::of_files(folder) {
            known.set_needs(needs);
        }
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
            folder: folder.clone(),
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
            home,
            parked: found.levels,
            test_play: meta.test_play,
            stock: found.stock,
            brought: Arc::default(),
            notes: found.notes,
            known,
        })
    }
}

/// The levels of a mod as Studio found them.
#[derive(Default)]
struct Found {
    /// The module and the area of the level that Studio shows first.
    home: Option<(String, String)>,
    levels: BTreeMap<String, Level>,
    stock: BTreeMap<String, Gff>,
    notes: Vec<String>,
}

/// The files of the mod that is being opened.
struct Files<'a> {
    folder: &'a Path,
    known: &'a Known,
    stock: &'a dyn Stock,
}

impl Files<'_> {
    /// The levels that `meta` names, and those that the mod has files for. A
    /// mod without any of them shows the level `wanted`, or else the level that
    /// its records change.
    fn levels(&self, meta: &StudioMeta, wanted: Option<&str>) -> Result<Found, String> {
        let mut found = Found::default();
        for (module, area) in &meta.levels {
            self.add(&mut found, module, Some(area))?;
        }
        let shown = Shown::of(&ModSource::open(self.folder)?);
        for module in &shown.levels {
            self.look(&mut found, module);
        }
        for area in &shown.areas {
            let listed = found.levels.values().any(|level| level.area == *area)
                || meta.others.iter().any(|(_, other)| other == area);
            if listed {
                continue;
            }
            match self.stock.module_of(area) {
                Some(module) => self.look(&mut found, &module),
                None => found.notes.push(format!(
                    "kjk Studio does not show override/{area}.git, because it found no level with the area {area}."
                )),
            }
        }
        if found.levels.is_empty() {
            let module = (wanted.map(str::to_string))
                .or(shown.changed)
                .or(shown.near)
                .unwrap_or_else(|| self.stock.first());
            self.add(&mut found, &module, None)?;
        }
        Ok(found)
    }

    /// Adds a level that `meta` does not name. A level that cannot be shown
    /// does not stop the others, and its files stay as they are.
    fn look(&self, found: &mut Found, module: &str) {
        if found.levels.contains_key(module) {
            return;
        }
        let before = self.known.contents();
        if let Err(why) = self.add(found, module, None) {
            self.known.skip_after(&before, &why);
            found.notes.push(format!(
                "kjk Studio does not show the level {module}: {why}"
            ));
        }
    }

    fn add(&self, found: &mut Found, module: &str, area: Option<&str>) -> Result<(), String> {
        let override_dir = subfolder(self.folder, "override");
        let map = read_opt_level(self.known, &subfolder(self.folder, "maps"), module)?;
        let own = |area: &str| read_opt_gff_ci(self.known, &override_dir, area, "git");
        // A new map has one area with the name of its module.
        let mut area = area
            .map(str::to_string)
            .or(map.as_ref().map(|_| module.to_string()));
        let mut git = match &area {
            Some(area) => own(area)?,
            None => None,
        };
        if git.is_none() {
            let (of_game, stock) = match &map {
                Some(_) => (module.to_string(), git::empty()),
                None => self.stock.level(module).map_err(|why| match &area {
                    Some(area) => format!(
                        "Missing required file {}/{area}.git: {why}",
                        override_dir.display()
                    ),
                    None => why,
                })?,
            };
            let area = area.get_or_insert(of_game.to_ascii_lowercase());
            git = own(area)?;
            if git.is_none() {
                found.stock.insert(area.clone(), stock.clone());
                git = Some(stock);
            }
        }
        let (Some(area), Some(git)) = (area, git) else {
            return Err(format!("{module}: no area"));
        };
        if found.levels.values().any(|level| level.area == area) {
            return Err(format!("another level of the mod has the area {area} too"));
        }
        let level = Level {
            are: read_opt_gff_ci(self.known, &override_dir, &area, "are")?,
            area_file: read_opt_level(self.known, &subfolder(self.folder, "areas"), module)?
                .unwrap_or_else(|| AreaFile {
                    module: module.to_string(),
                    ..AreaFile::default()
                }),
            area: area.clone(),
            git,
            map,
        };
        found.home.get_or_insert((module.to_string(), area));
        found.levels.insert(module.to_string(), level);
        Ok(())
    }
}

/// `folder` from the root of the disk. The profile of a test play names the
/// project's folder, and the game reads a relative path there from the folder
/// of the profile.
fn whole_path(folder: &Path) -> Result<PathBuf, String> {
    std::path::absolute(folder).map_err(|err| format!("{}: {err}", folder.display()))
}

fn quests_path(folder: &Path) -> PathBuf {
    subfolder(folder, "records").join("quests.rec.toml")
}

fn kinds_path(folder: &Path) -> PathBuf {
    subfolder(folder, "lighting").join("kinds.toml")
}

fn cuts_dir(folder: &Path) -> PathBuf {
    subfolder(&subfolder(folder, "ja"), "cuts")
}

/// `why` with the name of the file `path` before it.
fn named(path: &Path, why: &str) -> String {
    format!("{}: {why}", path.display())
}

/// The files of cuts of the mod in `folder`, in the order of their names. Each
/// has its cuts, or what is wrong with it.
pub fn cut_files(folder: &Path) -> Vec<(PathBuf, Result<CutFile, String>)> {
    (files_in(folder, &cuts_dir(folder)).into_iter())
        .filter(|(_, _, ending)| ending == "toml")
        .map(|(path, _, _)| {
            let cuts = mod_files::read_text(folder, &path)
                .and_then(|text| CutFile::parse(&text).map_err(|why| named(&path, &why)));
            (path, cuts)
        })
        .collect()
}

/// The file with the cuts of the Jedi Academy level `level` in the mod in
/// `folder`, whatever its name is, or else the name for a new one.
pub fn cut_path(folder: &Path, level: &str) -> PathBuf {
    let stem = cut::file_stem(level);
    let of_level = |cuts: &CutFile| cut::file_stem(&cuts.level) == stem;
    (cut_files(folder).into_iter())
        .find(|(_, cuts)| cuts.as_ref().is_ok_and(of_level))
        .map_or_else(
            || cuts_dir(folder).join(format!("{stem}.toml")),
            |(path, _)| path,
        )
}

/// The file with the cuts of one Jedi Academy level, for a window that shows
/// nothing else of the mod.
pub struct LevelCuts {
    folder: PathBuf,
    path: PathBuf,
    known: Known,
}

impl LevelCuts {
    /// The file of the level `level` in the mod in `folder`, and the cuts in it
    /// if the mod has any.
    pub fn open(folder: &Path, level: &str) -> Result<(LevelCuts, Option<CutFile>), String> {
        let (path, known) = (cut_path(folder, level), Known::of(folder));
        let cuts = match known.read_if_any(&path)? {
            Some(text) => Some(CutFile::parse(&text).map_err(|why| named(&path, &why))?),
            None => None,
        };
        known.read_if_any(&folder.join(MOD_MANIFEST_FILE))?;
        if let Ok(needs) = ComputedCapabilities::of_files(folder) {
            known.set_needs(needs);
        }
        let folder = folder.to_path_buf();
        Ok((
            LevelCuts {
                folder,
                path,
                known,
            },
            cuts,
        ))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes `cuts` by the same rules as [`Project::save`].
    pub fn save(&self, cuts: &CutFile) -> Result<(), String> {
        let mut save = Save::new(&self.folder, &self.known);
        save.toml(&self.path, cuts);
        save.write()?;
        if self
            .known
            .content(&self.folder.join(MOD_MANIFEST_FILE))
            .is_some()
        {
            let needs = ComputedCapabilities {
                ja_assets: true,
                ..ComputedCapabilities::default()
            };
            plan_mod_toml(&mut save, None, &needs);
            save.write()?;
        }
        let left = save.finish()?;
        match left.is_empty() {
            true => Ok(()),
            false => Err(left.join(" ")),
        }
    }
}

/// The text `had` of a `mod.toml` with `about` and with the capabilities that
/// `caps` makes of the old ones.
fn changed_mod_toml(
    had: &[u8],
    about: Option<&About>,
    caps: impl Fn(&ComputedCapabilities) -> ComputedCapabilities,
) -> Result<Vec<u8>, String> {
    let had = std::str::from_utf8(had).map_err(|_| "The file is not valid UTF-8")?;
    let old =
        ModManifest::from_toml(had).map_err(|error| format!("The file has a mistake: {error}"))?;
    let old_caps = ComputedCapabilities::of(&old);
    let caps = caps(&old_caps);
    let new_levels = caps.areas || caps.lighting || caps.maps || caps.ja_assets;
    let api = match EngineApi::parse(LEVEL_DATA_ENGINE_API) {
        Some(needed) if new_levels && old.engine_api_version() < needed => LEVEL_DATA_ENGINE_API,
        _ => &old.engine_api,
    };
    let old_about = About::of(&old);
    let new = merged(
        had,
        &old_about.toml(&old_caps, &old.engine_api),
        &about.unwrap_or(&old_about).toml(&caps, api),
        None,
    )?;
    ModManifest::from_toml(&new).map_err(|error| format!("The change has a mistake: {error}"))?;
    Ok(new.into_bytes())
}

/// Plans `mod.toml` with the capabilities that the files on the disk need, and
/// with `about` when Studio can have changed it. `save` has written the other
/// files. `computed` is what the mod needs as far as Studio knows. A save uses
/// it for a new mod, and when a damaged file does not say what it needs.
fn plan_mod_toml(save: &mut Save, about: Option<&About>, computed: &ComputedCapabilities) {
    let (folder, known) = (save.folder, save.known);
    let before = known.needs();
    let needs = ComputedCapabilities::of_files(folder);
    let caps = |old: &ComputedCapabilities| {
        let mut caps = match &needs {
            Ok(needs) => needs.or(old, |old, before| old && !before, &before),
            Err(_) => computed.or(old, |old, _| old, &before),
        };
        caps.assets = old.assets || known.wrote_assets();
        caps
    };
    let new = |had: &[u8]| changed_mod_toml(had, about, caps);
    let written = save.file(
        &folder.join(MOD_MANIFEST_FILE),
        |had| new(had).is_ok_and(|new| new == had),
        |had| match (had, about) {
            (Some(had), _) => new(had),
            (None, Some(about)) => Ok(about.toml(computed, LEVEL_DATA_ENGINE_API).into_bytes()),
            (None, None) => Err("The mod has no mod.toml".into()),
        },
    );
    if let (true, Ok(needs)) = (written, needs) {
        known.set_needs(needs);
    }
}

/// What Studio keeps in `mod.toml` besides the capabilities and the engine's
/// version.
#[derive(Debug, Clone)]
pub(crate) struct About {
    id: String,
    name: String,
    version: String,
    game: String,
    redistributable: bool,
    authors: Vec<String>,
    description: Option<String>,
    license: Option<String>,
    repository: Option<String>,
    requires_mods: Vec<String>,
}

impl About {
    fn of(manifest: &ModManifest) -> About {
        About {
            id: manifest.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            game: manifest.game.key().to_string(),
            redistributable: manifest.redistributable,
            authors: manifest.authors.clone(),
            description: manifest.description.clone(),
            license: manifest.license.clone(),
            repository: manifest.repository.clone(),
            requires_mods: manifest.requires_mods.clone(),
        }
    }

    fn toml(&self, caps: &ComputedCapabilities, engine_api: &str) -> String {
        let quoted_list = |list: &[String]| {
            let list: Vec<String> = list.iter().map(|text| crate::quoted(text)).collect();
            format!("[{}]", list.join(", "))
        };
        let mut out = format!(
            "[mod]
id = {}
name = {}
version = {}
game = {}
engine_api = {}
redistributable = {}
",
            crate::quoted(&self.id),
            crate::quoted(&self.name),
            crate::quoted(&self.version),
            crate::quoted(&self.game),
            crate::quoted(engine_api),
            self.redistributable,
        );
        let text = |text: &Option<String>| {
            let text = text.as_ref().filter(|text| !text.trim().is_empty());
            text.map(|text| crate::quoted(text))
        };
        let authors = (!self.authors.is_empty()).then(|| quoted_list(&self.authors));
        // The second text shows a maker what to write when the field is missing.
        let described = [
            (
                "description",
                text(&self.description),
                "# What the mod does, in one or two sentences.\n# description = \"\"\n",
            ),
            (
                "authors",
                authors,
                "# Your name as other players see it.\n# authors = [\"Your name\"]\n",
            ),
            (
                "license",
                text(&self.license),
                "# The short name of the licence that you choose. It says what others may do with\n# the mod. Put the text of the licence into a file with the name LICENSE.\n# license = \"MIT\"\n",
            ),
            ("repository", text(&self.repository), ""),
        ];
        for (key, text, missing) in described {
            match text {
                Some(text) => out.push_str(&format!("{key} = {text}\n")),
                None => out.push_str(missing),
            }
        }
        if !self.requires_mods.is_empty() {
            let mods = quoted_list(&self.requires_mods);
            out.push_str(&format!(
                "
[requires]
mods = {mods}
"
            ));
        }
        out.push_str(
            "
[capabilities]
",
        );
        for (name, needed) in [
            ("records", caps.records),
            ("assets", caps.assets),
            ("areas", caps.areas),
            ("lighting", caps.lighting),
            ("maps", caps.maps),
            ("ja_assets", caps.ja_assets),
        ] {
            if needed {
                out.push_str(&format!(
                    "{name} = true
"
                ));
            }
        }
        out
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
    /// Those that the manifest declares.
    fn of(manifest: &ModManifest) -> ComputedCapabilities {
        let declared = &manifest.capabilities;
        ComputedCapabilities {
            records: declared.records,
            assets: declared.assets,
            areas: declared.areas,
            lighting: declared.lighting,
            maps: declared.maps,
            ja_assets: declared.ja_assets,
        }
    }

    /// Those that the files of the mod in `folder` need. An error when a level
    /// file is damaged, because only its content says what it needs.
    fn of_files(folder: &Path) -> Result<ComputedCapabilities, String> {
        let source = ModSource::open(folder)?;
        let mut needs = ComputedCapabilities::default();
        for name in ["records", "areas", "maps", "lighting", "bakes", "ja"] {
            let found = subfolder(folder, name);
            let Some(name) = found.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            for rel in source.list_subdir(name, "")? {
                needs.records |= rel.to_ascii_lowercase().ends_with(".rec.toml");
                let Some(Ok(path)) = LevelPath::of(&rel) else {
                    continue;
                };
                let bytes = match path.is_read() {
                    true => source.read_file(&rel, MAX_ENTRY_UNCOMPRESSED as u64)?,
                    false => Vec::new(),
                };
                for cap in level_data::LevelFile::read(&path, &bytes)?.capabilities(&path) {
                    needs.add_level(cap);
                }
            }
        }
        Ok(needs)
    }

    /// These capabilities, and each of `old` that `stays` with what `before`
    /// has of it. The capability for `override/` is that of `self`.
    fn or(
        &self,
        old: &ComputedCapabilities,
        stays: impl Fn(bool, bool) -> bool,
        before: &ComputedCapabilities,
    ) -> ComputedCapabilities {
        ComputedCapabilities {
            records: self.records || stays(old.records, before.records),
            assets: self.assets,
            areas: self.areas || stays(old.areas, before.areas),
            lighting: self.lighting || stays(old.lighting, before.lighting),
            maps: self.maps || stays(old.maps, before.maps),
            ja_assets: self.ja_assets || stays(old.ja_assets, before.ja_assets),
        }
    }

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
        let placed = entry.position.iter().all(|v| v.is_finite()) && entry.facing.is_finite();
        for (wrong, what) in [
            (
                crate::game_bytes(&entry.tag).len() > TAG_LEN,
                format!("a tag longer than {TAG_LEN} characters"),
            ),
            (
                entry.template.len() > RESREF_LEN,
                format!("a template resref longer than {RESREF_LEN} characters"),
            ),
            (!placed, "a non-finite position or facing".to_string()),
        ] {
            if wrong {
                let (kind, index) = (entry.kind, entry.index);
                out.push(Problem {
                    message: format!("{owner}: {kind:?} #{index} has {what}."),
                    object: Some((owner.to_string(), Target::Object(kind, index))),
                });
            }
        }
    }
}

/// The folder of the bake that the project in `folder` keeps of `module`:
/// `bakes/<module>/`.
pub fn kept_bake_path(folder: &Path, module: &str) -> PathBuf {
    subfolder(&subfolder(folder, "bakes"), &module.to_ascii_lowercase())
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
    mod_files::check(folder, &kept, To::Change)?;
    let new = kept_bake_path(&folder.join(STUDIO_DIR), &format!("{module}.new"));
    let result = copy_bake(shown, folder, &new).and_then(|lightmaps| {
        mod_files::remove_dir(folder, &kept)?;
        mod_files::make_dir(folder, kept.parent().unwrap_or(folder))?;
        mod_files::rename(folder, &new, &kept)?;
        Ok((kept, lightmaps))
    });
    if result.is_err() {
        let _ = mod_files::remove_dir(folder, &new);
    }
    result
}

/// Copies the files of the bake in `from` that the game reads into the new
/// folder `to` of the mod in `folder`. Returns how many of them are baked
/// lightmaps. A bake with no lightmap is refused, and so is a bake with a link
/// to a place outside of it.
fn copy_bake(from: &Path, folder: &Path, to: &Path) -> Result<usize, String> {
    mod_files::remove_dir(folder, to)?;
    let mut lightmaps = copy_bake_files((from, from), folder, to)?;
    // A split bake holds its sets of files in folders of their own.
    let parts = from.join(level_data::PARTS_FOLDER);
    let index = parts.join(level_data::PARTS_INDEX);
    if index.is_file() {
        let new = to.join(level_data::PARTS_FOLDER);
        mod_files::make_dir(folder, &new)?;
        let text = mod_files::read(from, &index)?;
        mod_files::write(folder, &new.join(level_data::PARTS_INDEX), &text)?;
        for set in mod_files::list(from, &parts) {
            if let Some(name) = set.file_name().filter(|_| set.is_dir()) {
                lightmaps += copy_bake_files((from, &set), folder, &new.join(name))?;
            }
        }
    }
    if lightmaps == 0 {
        return Err(format!("{} has no baked lightmaps.", from.display()));
    }
    Ok(lightmaps)
}

/// Copies the files that lie in the folder `from` itself, which is the bake
/// `bake` or a folder in it.
fn copy_bake_files((bake, from): (&Path, &Path), folder: &Path, to: &Path) -> Result<usize, String> {
    mod_files::make_dir(folder, to)?;
    let mut lightmaps = 0;
    for path in mod_files::list(bake, from) {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !path.is_file() || !level_data::is_bake_file(name) {
            continue;
        }
        mod_files::write(folder, &to.join(name), &mod_files::read(bake, &path)?)?;
        lightmaps += usize::from(level_data::is_baked_lightmap(name));
    }
    Ok(lightmaps)
}

fn has_kept_bakes(folder: &Path) -> bool {
    let bakes = subfolder(folder, "bakes");
    (mod_files::list(folder, &bakes).into_iter())
        .flat_map(|bake| mod_files::list(folder, &bake))
        .any(|file| {
            let name = file.strip_prefix(&bakes).unwrap_or(&file);
            let rel = format!("bakes/{}", name.display()).replace('\\', "/");
            matches!(LevelPath::of(&rel), Some(Ok(LevelPath::Bake { .. })))
        })
}

#[derive(Default)]
pub(crate) struct StudioMeta {
    home: Option<(String, String)>,
    active_module: Option<String>,
    levels: Vec<(String, String)>,
    others: Vec<(String, String)>,
    test_play: TestPlayMode,
}

impl StudioMeta {
    /// What `.kjk-studio/project.toml` of the mod in `folder` says, or `None`
    /// for a mod that Studio has not saved yet.
    pub(crate) fn of(folder: &Path) -> Result<Option<StudioMeta>, String> {
        let path = folder.join(STUDIO_DIR).join(STUDIO_PROJECT_FILE);
        StudioMeta::read_at(&path, &Known::of(folder))
    }

    fn read_at(path: &Path, known: &Known) -> Result<Option<StudioMeta>, String> {
        (known.read_if_any(path)?)
            .map(|text| StudioMeta::parse(&text))
            .transpose()
            .map_err(|why| named(path, &why))
    }

    /// The module of the level that Studio shows first.
    pub(crate) fn first(self) -> Option<String> {
        self.active_module.or(self.home.map(|(module, _)| module))
    }
}

/// The rows `[[kind]]` of `.kjk-studio/project.toml`, each a module and an area.
fn module_rows(doc: &toml_edit::DocumentMut, kind: &str) -> Result<Vec<(String, String)>, String> {
    let rows = doc.get(kind).and_then(toml_edit::Item::as_array_of_tables);
    (rows.into_iter().flatten())
        .map(|row| {
            let field = |key: &str| {
                let value = row.get(key).and_then(toml_edit::Item::as_str);
                let value = value.ok_or_else(|| format!("[[{kind}]] missing `{key}`"))?;
                Ok::<_, String>(value.to_ascii_lowercase())
            };
            Ok((field("module")?, field("area")?))
        })
        .collect()
}

impl StudioMeta {
    fn parse(text: &str) -> Result<StudioMeta, String> {
        let doc: toml_edit::DocumentMut = text.parse().map_err(|err| format!("{err}"))?;
        let word = |key: &str| doc.get(key).and_then(toml_edit::Item::as_str);
        let lower = |key: &str| word(key).map(str::to_ascii_lowercase);
        let home = (
            lower("home_module").ok_or("missing `home_module`")?,
            lower("home_area").ok_or("missing `home_area`")?,
        );
        let test_play = match word("test_play") {
            None => TestPlayMode::ActiveProfile,
            Some("clean") => TestPlayMode::CleanInstall,
            Some("base_profile") => {
                let profile = word("base_profile")
                    .filter(|name| !name.trim().is_empty())
                    .ok_or("`test_play = \"base_profile\"` requires non-empty `base_profile`")?;
                TestPlayMode::BaseProfile(profile.to_string())
            }
            Some("with_install_overrides") => TestPlayMode::WithInstallOverrides,
            Some(other) => return Err(format!("unknown `test_play` mode {other:?}")),
        };
        let mut levels = module_rows(&doc, "level")?;
        if levels.is_empty() {
            levels.push(home.clone());
        }
        Ok(StudioMeta {
            home: Some(home),
            active_module: lower("active_module"),
            levels,
            others: module_rows(&doc, "other")?,
            test_play,
        })
    }
}

impl Text for StudioMeta {
    fn read(&self, text: &str) -> Result<StudioMeta, String> {
        StudioMeta::parse(text)
    }

    fn text(&self) -> String {
        let mut out = String::from("schema_version = 1\n");
        let home = self.home.as_ref();
        let fields = [
            ("home_module", home.map(|(module, _)| module.as_str())),
            ("home_area", home.map(|(_, area)| area.as_str())),
            ("active_module", self.active_module.as_deref()),
        ];
        let known = fields
            .into_iter()
            .filter_map(|(key, value)| Some((key, value?)));
        for (key, value) in known.chain(self.test_play.fields()) {
            out.push_str(&format!("{key} = {}\n", crate::quoted(value)));
        }
        for (kind, rows) in [("level", &self.levels), ("other", &self.others)] {
            for (module, area) in rows {
                out.push_str(&format!(
                    "\n[[{kind}]]\nmodule = {}\narea = {}\n",
                    crate::quoted(module),
                    crate::quoted(area)
                ));
            }
        }
        out
    }
}

/// The room brightness targets of the levels, by module and room
/// (`.kjk-studio/bake-levels.toml`).
struct BakeLevels(BTreeMap<String, BTreeMap<String, f32>>);

impl BakeLevels {
    fn parse(text: &str) -> Result<BakeLevels, String> {
        let doc: toml_edit::DocumentMut = text.parse().map_err(|err| format!("{err}"))?;
        let mut out = BTreeMap::new();
        let levels = doc.get("levels").and_then(toml_edit::Item::as_table);
        for (module, item) in levels.into_iter().flat_map(|levels| levels.iter()) {
            let rows =
                (item.as_table()).ok_or_else(|| format!("levels.{module} must be a table"))?;
            let mut rooms = BTreeMap::new();
            for (room, value) in rows.iter() {
                let number = value
                    .as_float()
                    .or_else(|| value.as_integer().map(|v| v as f64))
                    .map(|v| v as f32)
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| format!("levels.{module}.{room} must be a finite number"))?;
                rooms.insert(room.to_ascii_lowercase(), number);
            }
            out.insert(module.to_ascii_lowercase(), rooms);
        }
        Ok(BakeLevels(out))
    }
}

impl Text for BakeLevels {
    fn read(&self, text: &str) -> Result<BakeLevels, String> {
        BakeLevels::parse(text)
    }

    fn text(&self) -> String {
        let mut out = String::from("schema_version = 1\n");
        for (module, rooms) in &self.0 {
            out.push_str(&format!("\n[levels.{}]\n", crate::quoted(module)));
            for (room, level) in rooms {
                out.push_str(&format!("{} = {level:?}\n", crate::quoted(room)));
            }
        }
        out
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

fn find_file_unique_ci(
    folder: &Path,
    dir: &Path,
    stem: &str,
    ext: &str,
) -> Result<Option<PathBuf>, String> {
    let mut found: Option<PathBuf> = None;
    for path in mod_files::list(folder, dir) {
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

fn read_gff(known: &Known, path: &Path) -> Result<Gff, String> {
    Gff::parse(&known.read(path)?).map_err(|err| format!("{}: {err}", path.display()))
}

fn read_opt_gff_ci(
    known: &Known,
    dir: &Path,
    stem: &str,
    ext: &str,
) -> Result<Option<Gff>, String> {
    find_file_unique_ci(known.folder(), dir, stem, ext)?
        .map(|path| read_gff(known, &path))
        .transpose()
}

/// A file about one level, which names the level's module.
trait LevelFile: Sized {
    const KIND: &str;
    fn parsed(text: &str) -> Result<Self, String>;
    fn module(&self) -> &str;
}

impl LevelFile for AreaFile {
    const KIND: &str = "area";
    fn parsed(text: &str) -> Result<AreaFile, String> {
        AreaFile::parse(text)
    }
    fn module(&self) -> &str {
        &self.module
    }
}

impl LevelFile for MapFile {
    const KIND: &str = "map";
    fn parsed(text: &str) -> Result<MapFile, String> {
        MapFile::parse(text)
    }
    fn module(&self) -> &str {
        &self.module
    }
}

/// Reads the file about the level `module` in `dir`, if there is one.
fn read_opt_level<T: LevelFile>(
    known: &Known,
    dir: &Path,
    module: &str,
) -> Result<Option<T>, String> {
    let Some(path) = find_file_unique_ci(known.folder(), dir, module, "toml")? else {
        return Ok(None);
    };
    let file =
        T::parsed(&known.read_text(&path)?).map_err(|err| format!("{}: {err}", path.display()))?;
    if file.module() != module {
        return Err(format!(
            "{}: {} file names module {:?}, expected {module:?}",
            path.display(),
            T::KIND,
            file.module()
        ));
    }
    Ok(Some(file))
}

/// The files directly in `dir`, a folder of the mod in `folder`, in the order of
/// their names, with the name in lowercase and split at its last dot.
fn files_in(folder: &Path, dir: &Path) -> Vec<(PathBuf, String, String)> {
    (mod_files::list(folder, dir).into_iter())
        .filter_map(|path| {
            let part = |part: Option<&std::ffi::OsStr>| Some(part?.to_str()?.to_ascii_lowercase());
            let (stem, ext) = (part(path.file_stem())?, part(path.extension())?);
            path.is_file().then_some((path, stem, ext))
        })
        .collect()
}

/// Reads the templates in `override/`. The editor knows a template by its name
/// alone. When the mod has two kinds with one name, the editor shows the first
/// kind, and a note says that it leaves the other file alone.
fn read_templates(
    known: &Known,
    override_dir: &Path,
    notes: &mut Vec<String>,
) -> Result<BTreeMap<String, Template>, String> {
    let mut out: BTreeMap<String, Template> = BTreeMap::new();
    let files = files_in(known.folder(), override_dir);
    for &(restype, wanted) in &template::TYPES {
        for (path, stem, _) in files.iter().filter(|(_, _, ext)| ext == wanted) {
            // Studio changes the journal with records only.
            if restype == ResType::JRL {
                continue;
            }
            match out.get(stem) {
                Some(first) if first.restype == restype => {
                    return Err(format!(
                        "Duplicate template {stem:?} (case collision) in {}",
                        override_dir.display()
                    ));
                }
                Some(first) => {
                    let why = format!(
                        "kjk Studio shows only one kind of template with the name {stem}, which is {stem}.{}",
                        first.restype
                    );
                    notes.push(format!(
                        "kjk Studio does not show override/{stem}.{wanted}. {why}."
                    ));
                    known.skip(path, &why);
                    continue;
                }
                None => {}
            }
            out.insert(
                stem.clone(),
                Template {
                    restype,
                    from: stem.clone(),
                    gff: read_gff(known, path)?,
                },
            );
        }
    }
    Ok(out)
}

fn read_conversations(known: &Known, override_dir: &Path) -> Result<BTreeMap<String, Gff>, String> {
    let mut out = BTreeMap::new();
    for (path, stem, ext) in files_in(known.folder(), override_dir) {
        if ext != "dlg" {
            continue;
        }
        let gff = read_gff(known, &path)?;
        if out.insert(stem.clone(), gff).is_some() {
            return Err(format!(
                "Duplicate conversation {stem:?} (case collision) in {}",
                override_dir.display()
            ));
        }
    }
    Ok(out)
}

/// Reads the cuts of the mod in `folder`, by the name that Studio gives a file
/// for their level. A file with another name keeps it.
fn read_cuts(
    known: &Known,
    folder: &Path,
    notes: &mut Vec<String>,
) -> Result<BTreeMap<String, CutFile>, String> {
    let mut out: BTreeMap<String, CutFile> = BTreeMap::new();
    for (path, cuts) in cut_files(folder) {
        let cuts = cuts?;
        let stem = cut::file_stem(&cuts.level);
        if out.contains_key(&stem) {
            let why = format!(
                "Another file in the mod also defines cuts for {}",
                cuts.level
            );
            notes.push(format!(
                "kjk Studio does not show {}. {why}.",
                path.display()
            ));
            known.skip(&path, &why);
            continue;
        }
        known.read(&path)?;
        let usual = cuts_dir(folder).join(format!("{stem}.toml"));
        if path != usual {
            known.name(&usual, &path);
        }
        out.insert(stem, cuts);
    }
    Ok(out)
}

/// Checks whether `name` is a valid kind of GIT object for `Project`
/// helpers.
pub fn is_valid_kind(kind: Kind) -> bool {
    Kind::ALL.contains(&kind)
}
