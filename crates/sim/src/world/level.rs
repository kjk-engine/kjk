//! What the sim reads but never changes: the level (`Level`), its id and
//! digests.

use std::collections::BTreeMap;

use sim_core::{CellFrame, CellId, CellKind, GravityField, InternId, Medium};
use sim_world::object::{Adjustments, Repute, Standing};

use super::*;

/// What the sim reads but never changes: the level's collision, the
/// player skeleton's animation lengths and, for a KOTOR area, its
/// module's objects. Not in a snapshot: a world is rebuilt from a snapshot
/// in the same level (`digest` says which).
///
/// Its parts are set only by the constructors (`new`, `with_module`), so
/// the digests, computed once and kept, always describe them.
#[derive(Clone)]
pub struct Level {
    pub(super) collision: Arc<dyn CollisionWorld + Send + Sync>,
    pub anims: Arc<AnimTable>,
    /// The module this level is the entry area of.
    pub(super) module: Option<Arc<ModuleData>>,
    /// Its placements' facts, by number: the first instances of its area
    /// (`crate::instance`).
    pub(super) placed: Arc<[Arc<ObjectData>]>,
    /// Where characters can walk and how to get there (I27), baked from
    /// a module's walkable faces.
    pub(super) nav: Option<Arc<NavMesh>>,
    /// What the level is (`arena`, `course`, a module's name).
    pub(super) name: String,
    /// Who in the party may hurt whom (I22 C17, a session option).
    pub(super) friendly_fire: FriendlyFire,
    /// The module's compiled scripts (I16), run on the authority.
    pub(super) scripts: Option<Arc<crate::script::Library>>,
    /// The area's minigame, if it is one (`crate::minigame`).
    pub(super) minigame: Option<Arc<crate::minigame::Rules>>,
    /// A combat arena's rules, if it is one (`arena`).
    pub(super) arena: Option<arena::Rules>,
    /// The party table's companions' templates, by name (`with_companions`).
    /// They are not the module's, so they are not in its digest.
    pub(super) companions: Arc<BTreeMap<String, Arc<ObjectData>>>,
    /// The mod styles of its scripts' library, each bound to the number of
    /// its own stance set (`ModStyles::bind`). Empty without mod styles.
    pub(super) styles: Arc<[crate::combat::saber::styles::Bound]>,
    /// Feat-gated style unlocks resolved from `ModStyles` (works with or
    /// without Movie Duels stance sets, built identically on host and client).
    pub(super) style_unlocks: Arc<crate::combat::saber::styles::StyleUnlocks>,
    /// The mods of the profile the level was built with (`with_mods`). Not
    /// in its digest: a recording or a save compares the profile's digest
    /// on its own (`Recording::profile`).
    pub(super) mods: Option<Arc<dyn crate::hooks::ModHooks>>,
    /// The rules of the sessions in a level without mods (`with_session_rules`). They are not in
    /// the digest of the level, for the same reason as `mods`.
    pub(super) session: crate::SessionRules,
    /// Built-in and profile combat modes available to worlds built in this level
    /// (`with_combat_modes`).
    pub(super) combat_modes: combat_api::CombatModeRegistry,
    /// Explicit stage plugins for worlds built in this level
    /// (`with_stage_plugins`). When `None`, the world uses the process default
    /// set by `set_default_stage_plugins`.
    pub(super) stage_plugins: Option<Arc<[Arc<dyn sim_world::SimPlugin>]>>,
    /// The vehicles, their parts and the ways that they move
    /// (`with_vehicles`). It is not in the digest of the level, for the same
    /// reason as `mods`.
    pub(super) vehicles: Arc<vehicle_api::VehicleCatalog>,
    /// The records of the factions (`with_faction_records`). They are not in the digest of the
    /// level, for the same reason as `mods`.
    pub(super) faction_records: Arc<faction_api::FactionCatalog>,
    /// The animations of mods (`with_animations`). They are not in the digest of the level, for
    /// the same reason as `mods`.
    pub(super) animations: Arc<kjk_anim::AnimCatalog>,
    /// The star systems (`with_universe`). They are not in the digest of the
    /// level, for the same reason as `mods`.
    pub(super) universe: Arc<space_api::UniverseCatalog>,
    /// The crafts that a new world in this level starts with (`with_crafts`).
    pub(super) crafts: Arc<[LevelCraft]>,
    /// What kind of cell the level makes: an area to walk in, or a piece of
    /// space (`with_kind`). It says how things fall and whether there is air.
    pub(super) kind: CellKind,
    /// Which factions attack each other in a level without a module
    /// (`with_factions`). A level with a module takes the module's table.
    pub(super) factions: Option<Arc<Repute>>,
    /// What the scripts of open space read instead of a module
    /// (`script_module`). It has the tables of the area that the ship left,
    /// and none of its things. `None` when no game's module was there.
    pub(super) space: Option<Arc<ModuleData>>,
    /// Whether module installs skip creature placements while preserving every
    /// placement's original index (`without_creatures`).
    pub(super) skip_creatures: bool,
    /// Session-scoped JA-free policy: when true, Odyssey-native combat modes
    /// are locked non-switchable inside the simulation without altering
    /// `combat_modes` registry versions.
    pub(super) odyssey_only: bool,
    pub(super) digests: Arc<OnceLock<Digests>>,
}

/// A level's template sources (`Level::template_sources`). The pointers
/// are weak, so a table kept by them keeps no level's data alive, and an
/// address is not reused while one points at it.
#[derive(Clone)]
pub(crate) struct TemplateSources {
    placed: std::sync::Weak<[Arc<ObjectData>]>,
    scripts: Option<std::sync::Weak<crate::script::Library>>,
    module: Option<std::sync::Weak<ModuleData>>,
    companions: std::sync::Weak<BTreeMap<String, Arc<ObjectData>>>,
}

impl PartialEq for TemplateSources {
    fn eq(&self, other: &TemplateSources) -> bool {
        fn same<T: ?Sized>(a: &Option<std::sync::Weak<T>>, b: &Option<std::sync::Weak<T>>) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => a.ptr_eq(b),
                (None, None) => true,
                _ => false,
            }
        }
        self.placed.ptr_eq(&other.placed)
            && same(&self.scripts, &other.scripts)
            && same(&self.module, &other.module)
            && self.companions.ptr_eq(&other.companions)
    }
}

impl TemplateSources {
    pub(crate) fn are_of(&self, level: &Level) -> bool {
        fn same<T: ?Sized>(weak: &Option<std::sync::Weak<T>>, arc: &Option<Arc<T>>) -> bool {
            match (weak, arc) {
                (Some(weak), Some(arc)) => std::ptr::addr_eq(weak.as_ptr(), Arc::as_ptr(arc)),
                (None, None) => true,
                _ => false,
            }
        }
        std::ptr::addr_eq(self.placed.as_ptr(), Arc::as_ptr(&level.placed))
            && same(&self.scripts, &level.scripts)
            && same(&self.module, &level.module)
            && std::ptr::addr_eq(self.companions.as_ptr(), Arc::as_ptr(&level.companions))
    }
}

/// Which level a recording or a save was made in: its name, for reports,
/// and `Level::digest`, which a level must have to replay or load it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelId {
    pub name: String,
    pub digest: [u8; 32],
}

impl LevelId {
    pub(crate) fn write(&self, out: &mut crate::wire::Writer) {
        out.string(&self.name);
        out.bytes(&self.digest);
    }

    pub(crate) fn read(
        input: &mut crate::wire::Reader,
    ) -> Result<LevelId, crate::wire::DecodeError> {
        Ok(LevelId {
            name: input.string()?,
            digest: input.array()?,
        })
    }

    /// Whether `level` is this one.
    pub fn check(&self, level: &Level) -> Result<(), InstallError> {
        let here = level.id();
        if here == *self {
            Ok(())
        } else {
            Err(InstallError::WrongLevel {
                snapshot: self.name.clone(),
                level: here.name,
            })
        }
    }
}

/// What names a level: two machines whose digests agree run the same one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Digests {
    /// `ModuleData::digest`; zeros without a module.
    pub module: [u8; 32],
    /// `collision::Level::digest`; empty for a world that is not a built
    /// level (the placeholder's boxes).
    pub collision: String,
    /// The animation lengths movement times holds by.
    pub anims: [u8; 32],
    /// `NavMesh::digest`, if the level has one.
    pub nav: Option<[u8; 32]>,
    /// The script library's digests, if the level has scripts. They are
    /// boxed so an announcement, which carries them, stays small.
    pub scripts: Option<Box<crate::script::LibraryDigests>>,
}

/// The name of every level that is the room inside of a ship begins with this.
const INSIDE: &str = "inside";
/// The record of the ship has so many digits in the name, because the name of a module
/// has at most 16 letters.
const INSIDE_DIGITS: usize = 10;

fn inside_name(ship: InternId) -> String {
    let digits = ship.0 & ((1 << (4 * INSIDE_DIGITS)) - 1);
    format!("{INSIDE}{digits:0INSIDE_DIGITS$x}")
}

/// Whether `level` is the name of the room inside of a ship ([`Level::inside_of`]).
pub fn is_inside(level: &str) -> bool {
    let digits = level.strip_prefix(INSIDE);
    digits.is_some_and(|digits| {
        digits.len() == INSIDE_DIGITS && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
    })
}

impl Level {
    pub fn new(
        name: &str,
        collision: Arc<dyn CollisionWorld + Send + Sync>,
        anims: Arc<AnimTable>,
    ) -> Level {
        Level {
            collision,
            anims,
            module: None,
            placed: Arc::new([]),
            nav: None,
            name: name.to_string(),
            friendly_fire: FriendlyFire::Off,
            scripts: None,
            minigame: None,
            arena: None,
            companions: Arc::default(),
            styles: Arc::new([]),
            style_unlocks: Arc::new(crate::combat::saber::styles::StyleUnlocks::new()),
            mods: None,
            session: crate::SessionRules::default(),
            combat_modes: combat_api::CombatModeRegistry::new(),
            stage_plugins: None,
            vehicles: Arc::default(),
            faction_records: Arc::default(),
            animations: Arc::default(),
            universe: Arc::default(),
            crafts: Arc::new([]),
            kind: CellKind::Module,
            factions: None,
            space: None,
            skip_creatures: false,
            odyssey_only: false,
            digests: Arc::new(OnceLock::new()),
        }
    }

    /// This level with the vehicles in `vehicles`. A level has none otherwise.
    pub fn with_vehicles(self, vehicles: Arc<vehicle_api::VehicleCatalog>) -> Level {
        Level { vehicles, ..self }
    }

    /// This level with the records of the factions in `faction_records`. A level has none
    /// otherwise, and mods can then change nothing about factions.
    pub fn with_faction_records(self, faction_records: Arc<faction_api::FactionCatalog>) -> Level {
        Level {
            faction_records,
            ..self
        }
    }

    /// The records of the factions that worlds built in this level know.
    pub fn faction_records(&self) -> &Arc<faction_api::FactionCatalog> {
        &self.faction_records
    }

    /// This level with the animations that mods add to characters. A level has none otherwise.
    pub fn with_animations(self, animations: Arc<kjk_anim::AnimCatalog>) -> Level {
        Level { animations, ..self }
    }

    /// The animations of mods that characters in this level can play.
    pub fn animations(&self) -> &Arc<kjk_anim::AnimCatalog> {
        &self.animations
    }

    /// This level with the star systems in `universe`. A level has none
    /// otherwise.
    pub fn with_universe(self, universe: Arc<space_api::UniverseCatalog>) -> Level {
        Level { universe, ..self }
    }

    /// The star systems that worlds built in this level know.
    pub fn universe(&self) -> &Arc<space_api::UniverseCatalog> {
        &self.universe
    }

    /// This level with `crafts` in it when a new world begins there. A level has
    /// none otherwise.
    pub fn with_crafts(self, crafts: Vec<LevelCraft>) -> Level {
        let crafts = crafts.into();
        Level { crafts, ..self }
    }

    /// The crafts that a new world in this level starts with.
    pub fn crafts(&self) -> &[LevelCraft] {
        &self.crafts
    }

    /// This level as a cell of the kind `kind`. A level is the area of a module
    /// otherwise.
    pub fn with_kind(self, kind: CellKind) -> Level {
        Level { kind, ..self }
    }

    /// What kind of cell the level makes. An area where ships fight is a piece of space.
    pub fn kind(&self) -> CellKind {
        match self.ship_fight() {
            Some(_) => CellKind::Space,
            None => self.kind,
        }
    }

    /// The fight between ships that a mod has put in the place of the area's turret
    /// fight.
    pub fn ship_fight(&self) -> Option<&vehicle_api::EncounterDef> {
        (self.minigame.as_ref()).filter(|rules| rules.kind == crate::minigame::Kind::Turret)?;
        self.vehicles.encounter_in(&self.module.as_ref()?.name)
    }

    /// The frame of the cell `id` that has this level, at the origin of the
    /// universe.
    pub fn frame(&self, id: CellId) -> CellFrame {
        self.fill(CellFrame::root(id).of_kind(self.kind))
    }

    /// How things fall in the level, and what it is filled with. The record of the site says
    /// it where the area is on a planet ([`space_api::records::SiteRecord`]).
    pub fn physics(&self) -> (GravityField, Medium) {
        let kind = self.kind();
        let site = match kind {
            CellKind::Module => self.universe.physics_in(&self.name),
            _ => None,
        };
        site.unwrap_or((kind.gravity(), kind.medium()))
    }

    /// `frame` as the frame of a cell with this level. The frame of an area gets the gravity
    /// and the medium of the level when they are not those of the KOTOR games.
    pub fn fill(&self, frame: CellFrame) -> CellFrame {
        let (gravity, medium) = self.physics();
        let usual = (CellKind::Module.gravity(), CellKind::Module.medium());
        if frame.kind != CellKind::Module || (gravity, medium) == usual {
            return frame;
        }
        CellFrame {
            gravity,
            medium,
            ..frame
        }
    }

    /// The vehicles that worlds built in this level know.
    pub fn vehicles(&self) -> &Arc<vehicle_api::VehicleCatalog> {
        &self.vehicles
    }

    /// Whether the character `who` steers a vehicle in `snapshot`. A passenger
    /// does not, and neither does a copilot beside a pilot.
    pub fn steers(&self, snapshot: &crate::Snapshot, who: SimId) -> bool {
        let craft = |id: SimId| {
            let at = snapshot.crafts.binary_search_by_key(&id, |(id, _)| *id);
            at.ok().map(|at| &snapshot.crafts[at].1)
        };
        let steered = craft(who)
            .and_then(|rider| craft(rider.attached?.parent))
            .and_then(|vehicle| {
                let def = self.vehicles.vehicle(vehicle.body?.class)?;
                let seats = vehicle.seats.as_ref()?;
                seats.0.get(def.steering(seats)?)?.occupant
            });
        steered == Some(who)
    }

    /// This level with `rules` for its sessions as long as it has no mods. Otherwise it has the
    /// rules of KOTOR then.
    pub fn with_session_rules(self, rules: crate::SessionRules) -> Level {
        Level {
            session: rules,
            ..self
        }
    }

    /// This level with the mods of the profile it was built with. Every
    /// world built in it starts with the hooks `mods` makes and any combat
    /// modes the profile provides.
    pub fn with_mods(self, mods: Option<Arc<dyn crate::hooks::ModHooks>>) -> Level {
        let base_modes = match &self.mods {
            Some(old) => self.combat_modes.without_entries_from(&old.combat_modes()),
            None => self.combat_modes,
        };
        let combat_modes = match &mods {
            Some(next) => base_modes.merged_with(&next.combat_modes()),
            None => base_modes,
        };
        Level {
            mods,
            combat_modes,
            ..self
        }
    }

    /// This level with the combat modes in `combat_modes` plus any WASM combat
    /// modes from `self.mods`.
    pub fn with_combat_modes(self, combat_modes: combat_api::CombatModeRegistry) -> Level {
        let combat_modes = match &self.mods {
            Some(mods) => combat_modes.merged_with(&mods.combat_modes()),
            None => combat_modes,
        };
        Level {
            combat_modes,
            ..self
        }
    }

    /// Built-in and profile combat modes available to worlds built in this level.
    pub fn combat_modes(&self) -> &combat_api::CombatModeRegistry {
        &self.combat_modes
    }

    /// Locks Odyssey-native combat modes non-switchable in worlds built in this
    /// level (`odyssey_only == true`), for sessions running without Jedi Academy
    /// assets. Does not alter `combat_modes()` registry versions.
    pub fn with_odyssey_only(self, odyssey_only: bool) -> Level {
        Level {
            odyssey_only,
            ..self
        }
    }

    /// Whether this level runs under a JA-free session policy that locks
    /// Odyssey-native combat modes non-switchable.
    pub fn odyssey_only(&self) -> bool {
        self.odyssey_only
    }

    /// The same area under another name. A copy of an area has it
    /// ([`sim_core::campaign::copy_of_area`]).
    #[must_use]
    pub fn renamed(self, name: &str) -> Level {
        let module = self.module.map(|module| {
            let mut module = Arc::unwrap_or_clone(module);
            module.name = name.to_string();
            Arc::new(module)
        });
        Level {
            name: name.to_string(),
            module,
            digests: Arc::new(OnceLock::new()),
            ..self
        }
    }

    /// Attaches explicit stage plugins to this level, overriding the process
    /// default plugins. Passing an empty slice disables all stage plugins.
    pub fn with_stage_plugins(
        self,
        stage_plugins: impl Into<Arc<[Arc<dyn sim_world::SimPlugin>]>>,
    ) -> Level {
        Level {
            stage_plugins: Some(stage_plugins.into()),
            ..self
        }
    }

    /// Explicit stage plugins attached to this level, if any.
    pub fn explicit_stage_plugins(&self) -> Option<&Arc<[Arc<dyn sim_world::SimPlugin>]>> {
        self.stage_plugins.as_ref()
    }

    /// Effective stage plugins for worlds built in this level: the explicit
    /// list when set, otherwise the process default plugins.
    pub fn stage_plugins(&self) -> Arc<[Arc<dyn sim_world::SimPlugin>]> {
        match &self.stage_plugins {
            Some(plugins) => Arc::clone(plugins),
            None => default_stage_plugins(),
        }
    }

    /// Whether this level and `other` have the same combat mode list.
    pub fn same_combat_modes(&self, other: &Level) -> bool {
        self.combat_modes.same_as(&other.combat_modes)
    }

    /// Whether this level and `other` run the same stage plugins, in the same
    /// order, and so build the same tick schedule.
    pub fn same_stage_plugins(&self, other: &Level) -> bool {
        let (ours, theirs) = (self.stage_plugins(), other.stage_plugins());
        ours.len() == theirs.len()
            && ours
                .iter()
                .zip(theirs.iter())
                .all(|(a, b)| a.name() == b.name())
    }

    /// The mods of the profile the level was built with (`with_mods`).
    pub fn mods(&self) -> Option<&Arc<dyn crate::hooks::ModHooks>> {
        self.mods.as_ref()
    }

    /// New hooks for a world in this level. They are those of the mods, those of the crates in
    /// native code (`SimPlugin::hooks`) and the combat modes.
    pub(crate) fn make_hooks(&self) -> crate::hooks::Hooks {
        let without_mods = || crate::hooks::Hooks {
            session: self.session,
            ..Default::default()
        };
        let mut hooks = self.mods().map_or_else(without_mods, |mods| mods.hooks());
        for (nth, of) in (0..).zip(self.native_hooks()) {
            hooks.add_native(nth, of);
        }
        hooks.merge_combat_modes(self.combat_modes());
        hooks
    }

    /// New hooks of each crate in native code that has any.
    pub(crate) fn native_hooks(&self) -> Vec<sim_world::NativeHooks> {
        let plugins = self.stage_plugins();
        plugins.iter().filter_map(|plugin| plugin.hooks()).collect()
    }

    /// The mods whose versions a save of this level keeps, and the crates in native code that have
    /// a version of their own (`NativeHooks::schema_version`).
    pub(crate) fn saved_records(&self) -> Vec<sim_core::cold_cx::SavedModRecord> {
        let mut records = self
            .mods()
            .map_or_else(Vec::new, |mods| mods.mod_records().to_vec());
        let native = self.native_hooks().into_iter();
        let native = native.filter(|native| native.schema_version > 0);
        records.extend(
            native.map(|native| crate::hooks::native_record(&native.id, native.schema_version)),
        );
        records
    }

    /// Whether the mods of the level work with `most` active areas at once. The error names those
    /// that do not say so in their `mod.toml` (`[streaming].multi_cell`).
    pub fn check_areas(&self, most: u16) -> Result<(), InstallError> {
        let bound = self.mods().map_or(&[][..], |mods| mods.one_area());
        match most > 1 && !bound.is_empty() {
            true => Err(InstallError::OneArea {
                mods: bound.to_vec(),
            }),
            false => Ok(()),
        }
    }

    /// Returns every `[sim]` mode specification on this level from both profile
    /// mods and built-in combat modes in ascending `mod_index` order.
    #[inline]
    pub fn sim_mode_specs(&self) -> Vec<crate::hooks::SimModeSpec> {
        let mut specs = self
            .mods
            .as_ref()
            .map_or_else(Vec::new, |mods| mods.sim_modes().to_vec());
        let mut added = false;
        for entry in self.combat_modes.entries() {
            let Some(mod_index) = entry.mod_index_u16() else {
                continue;
            };
            if specs.iter().any(|existing| existing.mod_index == mod_index) {
                continue;
            }
            let desc = entry.description();
            specs.push(crate::hooks::SimModeSpec {
                mod_index,
                caps: desc.caps,
                ground_nav: desc.ground_nav,
                switchable: desc.switchable,
            });
            added = true;
        }
        if added {
            specs.sort_by_key(|spec| spec.mod_index);
        }
        specs
    }

    /// What the project of this level decides about its sessions. A level without mods has the
    /// rules of KOTOR, or those of `with_session_rules`.
    pub fn session_rules(&self) -> crate::SessionRules {
        let mods = self.mods.as_ref();
        mods.map_or(self.session, |mods| mods.session())
    }

    /// Returns every `(mod_index, tag)` action pair allowed to pass a tactical
    /// break from both profile mods and built-in combat modes.
    #[inline]
    pub fn pause_actions(&self) -> Vec<(u16, u16)> {
        let mut actions = self
            .mods
            .as_ref()
            .map_or_else(Vec::new, |mods| mods.pause_actions().to_vec());
        for entry in self.combat_modes.entries() {
            let Some(mod_index) = entry.mod_index_u16() else {
                continue;
            };
            for &tag in &entry.description().pause_action_tags {
                let pair = (mod_index, tag);
                if !actions.contains(&pair) {
                    actions.push(pair);
                }
            }
        }
        actions
    }

    /// Whether this level and `other` were built with the same mods: both
    /// with none, or both with the one loaded profile (the same
    /// `with_mods` value, not only an equal digest).
    pub fn same_mods(&self, other: &Level) -> bool {
        match (&self.mods, &other.mods) {
            (None, None) => true,
            (Some(mine), Some(theirs)) => std::ptr::addr_eq(Arc::as_ptr(mine), Arc::as_ptr(theirs)),
            _ => false,
        }
    }

    /// The digest of the profile the level was built with, or `None` when
    /// it was built without one.
    pub fn profile_digest(&self) -> Option<[u8; 32]> {
        self.mods.as_ref().map(|mods| mods.digest())
    }

    /// This level with `companions`, the party table's kept templates
    /// (`script::party::Npc::template_data`), which `template` reads before
    /// the scripts' library. A companion made available by another module's
    /// own template is made and carried in as itself, as KOTOR's table keeps
    /// the creature (`install::with_party_templates`).
    pub fn with_companions(self, companions: BTreeMap<String, Arc<ObjectData>>) -> Level {
        Level {
            companions: Arc::new(companions),
            ..self
        }
    }

    /// The arena's rules, if the level is one (`with_arena`).
    pub fn arena_rules(&self) -> Option<&arena::Rules> {
        self.arena.as_ref()
    }

    /// This level as a combat arena under `rules`.
    pub fn with_arena(self, rules: arena::Rules) -> Level {
        Level {
            arena: Some(rules),
            digests: Arc::new(OnceLock::new()),
            ..self
        }
    }

    /// The area's minigame, if it is one (`with_minigame`).
    pub fn minigame(&self) -> Option<&Arc<crate::minigame::Rules>> {
        self.minigame.as_ref()
    }

    /// This level with its area's minigame.
    pub fn with_minigame(self, rules: crate::minigame::Rules) -> Level {
        Level {
            minigame: Some(Arc::new(rules)),
            digests: Arc::new(OnceLock::new()),
            ..self
        }
    }

    /// The level's scripts, if it has any (`with_scripts`).
    pub fn scripts(&self) -> Option<&Arc<crate::script::Library>> {
        self.scripts.as_ref()
    }

    /// Replaces the script library's voice-duration table with the host's
    /// ordered durations and clears the cached digest `OnceLock` so digests
    /// recompute cleanly. Returns `None` if this level has no scripts or the
    /// table fails validation.
    pub fn with_adopted_voices(&self, durations: &[Option<u32>]) -> Option<Level> {
        let adopted = Arc::new(self.scripts.as_ref()?.with_adopted_voices(durations)?);
        let digests = Arc::new(OnceLock::new());
        if let Some(existing) = self.digests.get() {
            let mut updated = existing.clone();
            updated.scripts = Some(Box::new(adopted.digests()));
            let _ = digests.set(updated);
        }
        Some(Level {
            scripts: Some(adopted),
            digests,
            ..self.clone()
        })
    }

    /// This level with its module's compiled scripts (its own, or another
    /// level's shared), and with the mod styles of the library
    /// (`with_styles`).
    pub fn with_scripts(self, scripts: impl Into<Arc<crate::script::Library>>) -> Level {
        let scripts: Arc<crate::script::Library> = scripts.into();
        let level = self.with_styles(scripts.styles());
        Level {
            scripts: Some(scripts),
            digests: Arc::new(OnceLock::new()),
            ..level
        }
    }

    /// This level with the mod styles `styles`. Each style receives a
    /// stance set of its own in the level's animation table, and the level
    /// keeps the styles bound to those sets (`ModStyles::bind`, `styles`). A
    /// level without stance sets binds no style. A level given the same
    /// styles twice is the same as a level given them once. The level's digest covers
    /// the styles only through its script library (`Library::with_styles`).
    pub fn with_styles(self, styles: &crate::combat::saber::styles::ModStyles) -> Level {
        if styles.is_empty() {
            return self;
        }
        let style_unlocks = Arc::new(styles.unlocks());
        let Some(sets) = self.anims.stances() else {
            return Level {
                style_unlocks,
                ..self
            };
        };
        let (sets, bound) = styles.bind(sets);
        let anims = (*self.anims).clone().with_stances(Arc::new(sets));
        Level {
            anims: Arc::new(anims),
            styles: bound.into(),
            style_unlocks,
            ..self
        }
    }

    /// The mod styles bound to their stance sets (`with_scripts`).
    pub fn styles(&self) -> &[crate::combat::saber::styles::Bound] {
        &self.styles
    }

    /// Feat-gated mod style unlocks active in this level.
    pub fn style_unlocks(&self) -> &crate::combat::saber::styles::StyleUnlocks {
        &self.style_unlocks
    }

    /// This level with `globals` declared in its module's catalogue
    /// (`ModuleData::globals`) beside the game's: a test's own scripts'
    /// globals, kept as the game's are. A module with no catalogue keeps
    /// any already.
    pub fn declaring(self, globals: impl IntoIterator<Item = (String, Global)>) -> Level {
        let Some(module) = self
            .module
            .as_ref()
            .filter(|module| !module.globals.is_empty())
        else {
            return self;
        };
        let mut module = (**module).clone();
        module.globals.extend(globals);
        Level {
            module: Some(Arc::new(module)),
            digests: Arc::new(OnceLock::new()),
            ..self
        }
    }

    /// The globals the level's scripts set by a constant name that its
    /// module's catalogue (`globalcat.2da`) does not declare as that kind,
    /// sorted. Both executables refuse such a write and say so in their
    /// log ("Script var … not in catalogue!"), and the sim refuses it as
    /// they do, so a mod whose `globalcat.2da` changes are missing leaves
    /// its own story checks unmet. None without a catalogue or scripts.
    pub fn undeclared_globals(&self) -> Vec<(String, Global)> {
        let (Some(module), Some(scripts)) = (self.module.as_ref(), self.scripts.as_ref()) else {
            return Vec::new();
        };
        if module.globals.is_empty() {
            return Vec::new();
        }
        let written: BTreeMap<String, Global> = scripts
            .globals_written()
            .into_iter()
            .filter(|(name, kind)| module.globals.get(name) != Some(kind))
            .collect();
        written.into_iter().collect()
    }

    /// This level with no scripts: nothing runs its events (a measure of
    /// walking alone, `kjk collision walk`).
    pub fn without_scripts(self) -> Level {
        Level {
            scripts: None,
            digests: Arc::new(OnceLock::new()),
            ..self
        }
    }

    /// Whether module installs skip creature placements (`without_creatures`).
    pub fn skips_creatures(&self) -> bool {
        self.skip_creatures
    }

    /// This level with module creature placements skipped at install time.
    ///
    /// Keeping `ModuleData::placements` intact preserves every non-creature
    /// placement's index so it still matches the collision level and scene
    /// models.
    pub fn without_creatures(self) -> Level {
        Level {
            skip_creatures: true,
            digests: Arc::new(OnceLock::new()),
            ..self
        }
    }

    /// Who in the party may hurt whom: off (JA's and KOTOR's default)
    /// unless the session chose otherwise (`with_friendly_fire`).
    pub fn friendly_fire(&self) -> FriendlyFire {
        self.friendly_fire
    }

    /// This level with the session's friendly fire (C17): players' shots,
    /// blades and powers hurt each other at `Full` (a duel, I25).
    pub fn with_friendly_fire(self, friendly_fire: FriendlyFire) -> Level {
        Level {
            friendly_fire,
            digests: Arc::new(OnceLock::new()),
            ..self
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The module whose resources the level is read through: the one its
    /// data came from (the arena runs on another's), else its own name.
    pub fn resources(&self) -> &str {
        self.module
            .as_ref()
            .map_or(&self.name, |module| module.name.as_str())
    }

    pub fn collision(&self) -> &Arc<dyn CollisionWorld + Send + Sync> {
        &self.collision
    }

    pub fn anims(&self) -> &Arc<AnimTable> {
        &self.anims
    }

    /// The module this level is the entry area of, if it is one.
    pub fn module(&self) -> Option<&Arc<ModuleData>> {
        self.module.as_ref()
    }

    /// Whether nothing in this level has a place of its own, as in open space.
    /// Only then can the origin of its cell move (`Universe::rebase_frame`).
    pub fn is_open_space(&self) -> bool {
        self.collision.is_empty()
            && self.module.is_none()
            && self.nav.is_none()
            && self.minigame.is_none()
            && self.arena.is_none()
    }

    /// Open space with the vehicles, the star systems and the mods of this level. A ship
    /// that leaves the area of this level flies there. It keeps the script library, because
    /// the items, the powers, the feats and the classes of the characters aboard are in it.
    /// A level of open space is its own answer.
    pub fn as_open_space(&self) -> Level {
        if self.is_open_space() {
            return self.clone();
        }
        let of_area = (self.module.as_deref()).map(|module| Arc::new(module.of_space()));
        Level {
            // A room of a ship has no module, but it already has these tables.
            space: of_area.or_else(|| self.space.clone()),
            name: "space".to_string(),
            collision: Arc::new(collision::BoxWorld::new()),
            module: None,
            placed: Arc::new([]),
            nav: None,
            minigame: None,
            arena: None,
            crafts: Arc::new([]),
            kind: CellKind::Space,
            factions: self.repute().cloned().map(Arc::new),
            digests: Arc::new(OnceLock::new()),
            ..self.clone()
        }
    }

    /// This level with the items, the powers, the feats, the classes and the factions of the game
    /// that `area` is from. Nothing else of the area comes along, so none of its objects and
    /// scripts are here.
    #[must_use]
    pub fn with_tables_of(self, area: &Level) -> Level {
        let area = area.as_open_space();
        Level {
            space: area.space,
            scripts: area.scripts,
            companions: area.companions,
            factions: area.factions.or(self.factions),
            digests: Arc::new(OnceLock::new()),
            ..self
        }
    }

    /// The room inside of the ship with the record `ship`, with the vehicles, the star
    /// systems and the mods of this level. The middle of the room is the middle of the ship.
    /// There is none when the record describes no room, or when the inside is an area of the
    /// game.
    pub fn inside_of(&self, ship: InternId) -> Option<Level> {
        use collision::player::{HALF_WIDTH, SOLE_Z, STAND_HEIGHT, STEP_HEIGHT};
        let inside = self.vehicles.vehicle(ship)?.inside.as_ref()?;
        let solids = inside
            .solids()
            .map(|(from, to)| collision::Solid::level(from, to));
        let boxes = collision::BoxWorld {
            solids: solids.collect(),
        };
        let body = collision::Walks {
            half_width: HALF_WIDTH * collision::UNIT,
            height: (STAND_HEIGHT - SOLE_Z) * collision::UNIT,
            step: STEP_HEIGHT * collision::UNIT,
        };
        // Nobody walks on the furniture, which comes last.
        let floors = boxes.floors(inside.walls.len() + inside.windows.len(), body);
        // The floors already end where the side of a body meets a wall.
        let off = (crate::walk::CLEARANCE - HALF_WIDTH) * collision::UNIT;
        let nav = NavMesh::build_with_walk_radius(&floors, off, off);
        Some(Level {
            name: inside_name(ship),
            collision: Arc::new(boxes),
            nav: Some(Arc::new(nav)),
            kind: CellKind::Interior,
            crafts: Arc::new([]),
            digests: Arc::new(OnceLock::new()),
            ..self.as_open_space()
        })
    }

    /// The record of the ship around this level, when it is a room ([`Level::inside_of`]).
    pub fn ship_around(&self) -> Option<InternId> {
        self.ship_with_room(&self.name)
    }

    /// The record of the ship whose room has the name `name`.
    pub(crate) fn ship_with_room(&self, name: &str) -> Option<InternId> {
        if !is_inside(name) {
            return None;
        }
        let mut ships = self.vehicles.vehicles().map(|vehicle| vehicle.id);
        ships.find(|ship| inside_name(*ship) == name)
    }

    /// What the scripts and the rules read of the module: that of the level, or the
    /// tables that open space and the room of a ship have instead.
    pub fn script_module(&self) -> Option<&Arc<ModuleData>> {
        self.module.as_ref().or(self.space.as_ref())
    }

    /// The same where people walk, which is in an area and in the room of a ship. Nobody walks in
    /// open space.
    pub(crate) fn walked_module(&self) -> Option<&Arc<ModuleData>> {
        let is_walked = self.module.is_some() || self.nav.is_some();
        self.script_module().filter(|_| is_walked)
    }

    /// Which factions attack each other here, if the level knows.
    pub fn repute(&self) -> Option<&Repute> {
        let own = self.module.as_ref().map(|module| &module.repute);
        own.or(self.factions.as_deref())
    }

    /// The same after what the scripts `changed`. The rules of combat ask this and not the
    /// module, because open space and the room of a ship have no module.
    pub fn standing<'a>(&'a self, changed: &'a Adjustments) -> Option<Standing<'a>> {
        self.repute().map(|repute| repute.with(changed))
    }

    /// This level with the table that says which factions attack each other. Open space
    /// needs it, because it has no module.
    pub fn with_factions(self, repute: Repute) -> Level {
        let space = (self.space.as_deref()).map(|space| {
            Arc::new(ModuleData {
                repute: repute.clone(),
                ..space.clone()
            })
        });
        Level {
            factions: Some(Arc::new(repute)),
            space,
            digests: Arc::new(OnceLock::new()),
            ..self
        }
    }

    /// The level's name and digest.
    pub fn id(&self) -> LevelId {
        LevelId {
            name: self.name.clone(),
            digest: self.digest(),
        }
    }

    /// Where characters can walk, if the level knows (`with_nav`).
    pub fn nav(&self) -> Option<&Arc<NavMesh>> {
        self.nav.as_ref()
    }

    /// Whether a character at `body` (metres, its movement box's origin) is
    /// in `trigger`, over the floors of this level (`ObjectData::contains`).
    pub fn in_trigger(&self, trigger: &ObjectData, body: [f32; 3]) -> bool {
        trigger.contains(body, self.nav.as_deref())
    }

    /// Whether a standing character at `body` (metres, its movement box's
    /// origin) runs into door `index`: in its doorway, wherever along its
    /// shape, as a walk into a door that leads out asks to leave
    /// (`in_doorway`).
    pub fn at_door(&self, index: u32, body: [f32; 3]) -> bool {
        in_doorway(self, index, scale(body, 1.0 / UNIT), motion::STAND_HEIGHT)
    }

    /// This level with its navigation mesh.
    pub fn with_nav(self, nav: impl Into<Arc<NavMesh>>) -> Level {
        Level {
            nav: Some(nav.into()),
            digests: Arc::new(OnceLock::new()),
            ..self
        }
    }

    /// This level as `module`'s entry area.
    pub fn with_module(self, module: ModuleData) -> Level {
        Level {
            placed: module
                .objects()
                .map(|facts| Arc::new(facts.into_owned()))
                .collect(),
            module: Some(Arc::new(module)),
            digests: Arc::new(OnceLock::new()),
            ..self
        }
    }

    /// The module's placements' facts, by number (none without a module).
    pub fn placed(&self) -> &Arc<[Arc<ObjectData>]> {
        &self.placed
    }

    /// The facts an instance of `template` made in play has: a creature's
    /// from the party table's kept templates (`with_companions`), else from
    /// the script library's; a placeable's, a waypoint's and a store's from
    /// the script library's templates; the dead's
    /// remains (`remains::bag_template`) from their `bodybag.2da` row; a
    /// mine laid in play (`traps::laid_template`) from its `traps.2da` row:
    /// its row's script and trap, no outline (its area is the square round
    /// where it stands, `traps::LAID_HALF_M`); its DCs, creator and faction
    /// are the scripts' state's.
    pub fn template(&self, kind: ObjectKind, template: &str) -> Option<Arc<ObjectData>> {
        match kind {
            ObjectKind::Creature => (self.companions.get(template).cloned())
                .or_else(|| self.scripts()?.creature(template).cloned()),
            ObjectKind::Placeable if remains::bag_row(template).is_some() => {
                remains::bag_facts(self.script_module()?, template).map(Arc::new)
            }
            ObjectKind::Placeable => (self.scripts()?.placeable(template).cloned()).or_else(|| {
                let terminal = self.arena.as_ref()?.terminal.as_ref()?;
                (terminal.facts.template == template).then(|| terminal.facts.clone())
            }),
            ObjectKind::Waypoint => self.scripts()?.waypoint(template).cloned(),
            ObjectKind::Store => self.scripts()?.store(template).cloned(),
            ObjectKind::Trigger => {
                crate::traps::laid_facts(self.script_module()?, template).map(Arc::new)
            }
            _ => None,
        }
    }

    /// Where `template` and `placed` read from, by address. Two levels with
    /// the same sources answer every lookup alike (`Instances::of` keeps
    /// the tables it made by them).
    pub(crate) fn template_sources(&self) -> TemplateSources {
        TemplateSources {
            placed: Arc::downgrade(&self.placed),
            scripts: self.scripts.as_ref().map(Arc::downgrade),
            module: self.script_module().map(Arc::downgrade),
            companions: Arc::downgrade(&self.companions),
        }
    }

    /// The placeholder level: a 40 m square floor at z 0 walled in, with
    /// stairs to walk up and a ledge to fall from, and stand-in animation
    /// lengths.
    pub fn arena() -> Level {
        let solid = Solid::level;
        let mut world = BoxWorld::floor(ARENA, 0.0, 1.0)
            .with(solid([-ARENA - 1.0, -ARENA, 0.0], [-ARENA, ARENA, 3.0]))
            .with(solid([ARENA, -ARENA, 0.0], [ARENA + 1.0, ARENA, 3.0]))
            .with(solid([-ARENA, -ARENA - 1.0, 0.0], [ARENA, -ARENA, 3.0]))
            .with(solid([-ARENA, ARENA, 0.0], [ARENA, ARENA + 1.0, 3.0]));
        // Three steps of 8, 12 and 16 units, and a 1 m block.
        for (i, rise) in [8.0f32, 20.0, 36.0].into_iter().enumerate() {
            let x = 4.0 + i as f32 * 0.6;
            world = world.with(solid([x, -3.0, 0.0], [10.0, 3.0, rise * UNIT]));
        }
        world = world.with(solid([-10.0, -4.0, 0.0], [-6.0, 4.0, 1.0]));
        Level::new("arena", Arc::new(world), Arc::new(AnimTable::stand_in()))
    }

    /// Computed once per level (the collision's walks every brush).
    pub fn digests(&self) -> &Digests {
        self.digests.get_or_init(|| Digests {
            module: self
                .module
                .as_ref()
                .map_or([0; 32], |module| module.digest()),
            collision: self
                .collision
                .level()
                .map_or_else(String::new, collision::Level::digest),
            anims: self.anims.digest(),
            nav: self.nav.as_ref().map(|nav| nav.digest()),
            scripts: self
                .scripts
                .as_ref()
                .map(|scripts| Box::new(scripts.digests())),
        })
    }

    /// The digest's parts, each cut to 4 bytes, for the log: two machines
    /// whose `digest` differs tell by these which data they read
    /// differently (the module's, its collision or nav, the JA animations
    /// every level holds, the scripts). After the scripts come the two
    /// parts of them that a co-op join does not compare: the talk-table
    /// lines they may read (`text`) and their conversations' voiced lines'
    /// lengths (`voices`).
    pub fn digest_parts(&self) -> String {
        let short =
            |bytes: &[u8]| -> String { bytes.iter().take(4).map(|b| format!("{b:02x}")).collect() };
        let digests = self.digests();
        let nav = digests
            .nav
            .map_or_else(|| "-".to_string(), |nav| short(&nav));
        let scripts = digests.scripts.as_deref().map_or_else(
            || "-".to_string(),
            |scripts| {
                format!(
                    "{} text {} voices {}",
                    short(&scripts.whole),
                    short(&scripts.text),
                    short(&scripts.voices)
                )
            },
        );
        format!(
            "module {} collision {} anims {} nav {nav} scripts {scripts}",
            short(&digests.module),
            digests.collision.get(..8).unwrap_or("-"),
            short(&digests.anims),
        )
    }

    /// The name and the digests in one (the navigation mesh's only when
    /// there is one, so a level without one keeps its digest; the friendly
    /// fire only when it is not off).
    pub fn digest(&self) -> [u8; 32] {
        let digests = self.digests();
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"KJKL");
        hasher.update(&(self.name.len() as u32).to_le_bytes());
        hasher.update(self.name.as_bytes());
        hasher.update(&digests.module);
        hasher.update(digests.collision.as_bytes());
        hasher.update(&digests.anims);
        if let Some(nav) = &digests.nav {
            hasher.update(b"nav");
            hasher.update(nav);
        }
        // Only another mode than the default names itself, so a level's
        // digest stays what it was without one.
        if self.friendly_fire != FriendlyFire::Off {
            hasher.update(b"friendly fire");
            hasher.update(&[self.friendly_fire as u8]);
        }
        if let Some(scripts) = &digests.scripts {
            hasher.update(b"scripts");
            hasher.update(&scripts.whole);
        }
        if let Some(minigame) = &self.minigame {
            hasher.update(b"minigame");
            hasher.update(&minigame.digest());
        }
        if let Some(arena) = &self.arena {
            hasher.update(b"arena");
            arena.digest(&mut hasher);
        }
        if self.skip_creatures {
            hasher.update(b"no creatures");
        }
        if self.kind != CellKind::Module {
            hasher.update(b"kind");
            hasher.update(&[self.kind as u8]);
        }
        if let Some(repute) = self.factions.as_ref().filter(|_| self.module.is_none()) {
            hasher.update(b"factions");
            for row in &repute.rows {
                hasher.update(&(row.len() as u32).to_le_bytes());
                hasher.update(row);
            }
        }
        if !self.crafts.is_empty() {
            hasher.update(b"crafts");
            for craft in &*self.crafts {
                craft.digest(&mut hasher);
            }
        }
        *hasher.finalize().as_bytes()
    }

    /// The game whose rules its feats follow (`combat::passive`).
    pub fn game(&self) -> crate::combat::passive::Game {
        self.script_module()
            .map_or_else(Default::default, |module| {
                crate::combat::passive::Game::named(&module.game)
            })
    }

    /// `spells.2da` `(row, lowercase label)` pairs held by this level's scripts.
    pub fn power_labels(&self) -> Vec<(u16, String)> {
        self.scripts
            .as_ref()
            .map_or_else(Vec::new, |lib| lib.power_labels().to_vec())
    }

    /// `feat.2da` `(row, lowercase label)` pairs held by this level's scripts.
    pub fn feat_labels(&self) -> Vec<(u16, String)> {
        self.scripts
            .as_ref()
            .map_or_else(Vec::new, |lib| lib.feat_labels().to_vec())
    }

    /// The module this level is, as a snapshot names it.
    pub fn place(&self) -> Option<Place> {
        self.module.as_ref().map(|module| Place {
            game: module.game.clone(),
            module: module.name.clone(),
            digest: self.digest(),
            players: module.players,
            cell: crate::snapshot::CellId(0),
        })
    }

    /// The collision's entity states in `snapshot` (its doors' states), in
    /// the level's order, when the collision is a built level: what a view
    /// traces the level with (`with`) to see the doors the sim has.
    pub fn states_in(&self, snapshot: &Snapshot) -> Option<Vec<u8>> {
        self.states(snapshot.entities.iter().filter_map(|entity| {
            match (entity.kind, entity.object.as_ref()) {
                (Kind::Object(_, index), Some(object)) => Some((index, object)),
                _ => None,
            }
        }))
    }

    /// `states_in` with every door open: what a body's way would be if no
    /// door stood in it.
    pub fn states_open_in(&self, snapshot: &Snapshot) -> Option<Vec<u8>> {
        let open: Vec<(u32, ObjectState)> = snapshot
            .entities
            .iter()
            .filter_map(|entity| match (entity.kind, entity.object) {
                (Kind::Object(_, index), Some(mut object)) => {
                    if object.state != collision::GONE {
                        object.state = 1;
                        object.opening_ms = 0;
                    }
                    Some((index, object))
                }
                _ => None,
            })
            .collect();
        self.states(open.iter().map(|(index, object)| (*index, object)))
    }

    /// The collision's entity states for `objects` (a door's state; 0 for
    /// a placeable, whatever its look; `collision::GONE` for one no longer
    /// in play), in the
    /// level's order, when the collision is a built level.
    pub(crate) fn states<'a>(
        &self,
        objects: impl Iterator<Item = (u32, &'a ObjectState)>,
    ) -> Option<Vec<u8>> {
        let level = self.collision.level()?;
        let mut states = vec![collision::GONE; level.entities().count()];
        for (index, object) in objects {
            let Some(slot) = level.slot(index) else {
                continue;
            };
            // A placeable's walkmesh stands in every look it takes (open,
            // on, an animloop): only one gone from play lets bodies by.
            let placed = self.placed.get(index as usize);
            let placeable = placed.is_some_and(|facts| facts.kind == ObjectKind::Placeable);
            let blocking =
                !placeable && object.blocking_opening(placed.map_or(0, |facts| facts.open_ms));
            states[slot] = match object.state {
                collision::GONE => collision::GONE,
                _ if placeable || blocking => 0,
                state => state,
            };
        }
        Some(states)
    }

    /// Traces through the collision with `states` (from `states`) for the
    /// entities, or the collision as it is.
    pub fn with<R>(&self, states: Option<&[u8]>, run: impl FnOnce(&dyn CollisionWorld) -> R) -> R {
        match (self.collision.level(), states) {
            (Some(level), Some(states)) => run(&level.with_states(states)),
            _ => run(self.collision.as_ref()),
        }
    }

    /// Traces like `with` through what stops a craft and its shots. A fight between ships is in
    /// open space ([`Level::ship_fight`]). The area of the turret fight in whose place it is has a
    /// dome of stars around it and a wide floor that nobody sees. Neither of them stops a ship.
    pub(crate) fn with_for_crafts<R>(
        &self,
        states: Option<&[u8]>,
        run: impl FnOnce(&dyn CollisionWorld) -> R,
    ) -> R {
        match self.ship_fight() {
            Some(_) => run(&collision::BoxWorld::new()),
            None => self.with(states, run),
        }
    }

    /// Traces like `with`, but the level does not remember the answers
    /// (`collision::Stated::unremembered`). The view traces this way. The
    /// answers are the same as `with` gives.
    pub fn with_unremembered<R>(
        &self,
        states: Option<&[u8]>,
        run: impl FnOnce(&dyn CollisionWorld) -> R,
    ) -> R {
        match (self.collision.level(), states) {
            (Some(level), Some(states)) => run(&level.with_states(states).unremembered()),
            (Some(level), None) => run(&level.stated().unremembered()),
            (None, _) => run(self.collision.as_ref()),
        }
    }

    /// Whether a standing body fits with its origin at `at` (units): the
    /// body move_body moves (its box, round across), against the level as built, its middle not over a
    /// placeable's footprint (inside the walls that ring it, which a box
    /// standing there does not touch; KOTOR's walker never stands there).
    pub fn fits(&self, at: math::Vec3) -> bool {
        self.fits_lifted(at, &[0.0])
    }

    /// `fits`, the box also tried each of `lifts` (units) over `at`, as
    /// move_body's ground trace holds a body on the highest of the floor under
    /// its box; the footprint looked for under `at` itself.
    fn fits_lifted(&self, at: math::Vec3, lifts: &[f32]) -> bool {
        let extents = standing_box();
        let at = scale(at, UNIT);
        let below = [
            at[0],
            at[1],
            at[2] + (crate::motion::SOLE_Z - crate::motion::STEP_HEIGHT) * UNIT,
        ];
        self.with(None, |world| {
            let clear = lifts.iter().any(|lift| {
                let up = [at[0], at[1], at[2] + lift * UNIT];
                !world
                    .sweep(
                        up,
                        up,
                        &collision::Shape::Upright(extents),
                        Contents::PLAYER_SOLID,
                    )
                    .start_solid
            });
            let under = world.trace(at, below, &Extents::POINT, Contents::NONWALK);
            clear && !(under.fraction < 1.0 && under.entity.is_some())
        })
    }

    /// Whether a standing body at `at` (units) is held by the level's
    /// collision: its box starts clear of solid and a floor lies under it
    /// within a step (the ground trace move_body holds a body by), walkable
    /// as move_body takes it. A body in the air, or in a wall, is not.
    pub fn held_up(&self, at: math::Vec3) -> bool {
        self.held_up_with_rules(at, &rules::DEFAULTS)
    }

    /// [`Self::held_up`] reading a live [`rules::RuleBook`].
    pub fn held_up_with_rules(&self, at: math::Vec3, book: &rules::RuleBook) -> bool {
        let at = scale(at, UNIT);
        let from = [at[0], at[1], at[2] + book.walking.walker.floor_give * UNIT];
        let below = [at[0], at[1], at[2] - crate::motion::STEP_HEIGHT * UNIT];
        self.with(None, |world| {
            let floor = world.trace(from, below, &standing_box(), Contents::PLAYER_SOLID);
            !floor.start_solid
                && floor.fraction < 1.0
                && floor.plane.normal[2] >= crate::motion::WALKABLE_NORMAL_Z
        })
    }

    /// Whether a standing body put down at `at` (an origin over the
    /// navigation mesh's floor, units) fits (`fits`), its box also tried a
    /// little higher (`walking.walker.floor_give`), where the
    /// level's floor rises a few millimetres over the mesh's under a corner
    /// of the box. Beside Dantooine's Khoonda plaza, a floor 9 mm higher
    /// under one corner left no side of a citizen to go round by but the one
    /// behind a wall. Lifted too by how far the mesh's floor rises under the
    /// box: on a slope its box cuts the floor wherever it stands (Dantooine's
    /// enclave ramp left two walkers meeting there no side at all, where
    /// KOTOR's points on the walkmesh have one).
    pub fn fits_put_down(&self, at: math::Vec3) -> bool {
        self.fits_put_down_with_rules(at, &rules::DEFAULTS)
    }

    /// [`Self::fits_put_down`] reading a live [`rules::RuleBook`].
    pub fn fits_put_down_with_rules(&self, at: math::Vec3, book: &rules::RuleBook) -> bool {
        let give = book.walking.walker.floor_give;
        self.fits_lifted(
            at,
            &[
                0.0,
                give,
                crate::walk::floor_rise_with_rules(self, at, book) + give,
            ],
        )
    }

    /// Whether a placeable, as the level is built, leaves a standing body
    /// put down at `at` (an origin, units) no room. The body's middle is
    /// over the placeable's footprint, or its box starts inside the
    /// placeable. The box is also tried a little higher
    /// (`walking.walker.floor_give`), as `fits_put_down` tries it.
    /// A door in the way does not count.
    #[cfg_attr(not(feature = "probes"), allow(dead_code))]
    pub fn in_placeable(&self, at: math::Vec3) -> bool {
        self.in_placeable_with_rules(at, &rules::DEFAULTS)
    }

    /// [`Self::in_placeable`] reading a live [`rules::RuleBook`].
    pub fn in_placeable_with_rules(&self, at: math::Vec3, book: &rules::RuleBook) -> bool {
        let extents = standing_box();
        let at = scale(at, UNIT);
        let below = [
            at[0],
            at[1],
            at[2] + (crate::motion::SOLE_Z - crate::motion::STEP_HEIGHT) * UNIT,
        ];
        let placeable = |entity: Option<u32>| {
            entity.is_some_and(|index| {
                self.placed()
                    .get(index as usize)
                    .is_some_and(|object| object.kind == ObjectKind::Placeable)
            })
        };
        let give = book.walking.walker.floor_give;
        self.with(None, |world| {
            let under = world.trace(at, below, &Extents::POINT, Contents::NONWALK);
            let inside = [0.0, give].iter().all(|lift| {
                let up = [at[0], at[1], at[2] + lift * UNIT];
                let met = world.sweep(
                    up,
                    up,
                    &collision::Shape::Upright(extents),
                    Contents::PLAYER_SOLID,
                );
                met.start_solid && placeable(met.entity)
            });
            (under.fraction < 1.0 && placeable(under.entity)) || inside
        })
    }

    /// Whether a standing body fits at `at` (units) among the level's own
    /// solids, doors and placeables aside, lifted a step (a sloped floor
    /// under it is no obstacle): where a route may turn.
    pub fn fits_level(&self, at: math::Vec3) -> bool {
        let at = [at[0], at[1], at[2] + crate::motion::STEP_HEIGHT];
        let Some(level) = self.collision.level() else {
            return self.fits(at);
        };
        !level.level_overlaps(scale(at, UNIT), &standing_box(), true, Contents::SOLID)
    }

    /// Whether a standing body with its origin at `at` (units) has a solid or
    /// a placeable's shape under it within a step: a point on the top of a
    /// crate, which no navigation mesh covers.
    pub fn supports(&self, at: math::Vec3) -> bool {
        let step = crate::motion::STEP_HEIGHT;
        let [x, y, z] = at;
        let mask = Contents(Contents::SOLID.0 | Contents::SHAPE.0);
        self.with(None, |world| {
            let trace = world.sweep(
                scale([x, y, z + step], UNIT),
                scale([x, y, z - step], UNIT),
                &collision::Shape::Upright(standing_box()),
                mask,
            );
            !trace.start_solid && trace.fraction < 1.0
        })
    }

    /// Whether a standing body walks straight from `from` to `to` (origins,
    /// units) among the level's own solids and its placeables, doors aside
    /// (a walker opens them), lifted a step as `fits_level` lifts it: the
    /// box swept along the leg meets none. A doorway whose walkable floor
    /// runs on under the wall beside it lets a leg through that the box
    /// does not pass.
    pub fn leg_fits_level(&self, from: math::Vec3, to: math::Vec3) -> bool {
        let lift = |at: math::Vec3| scale([at[0], at[1], at[2] + crate::motion::STEP_HEIGHT], UNIT);
        let Some(level) = self.collision.level() else {
            return true;
        };
        let placeable = |entity: u32| {
            (self.placed().get(entity as usize))
                .is_some_and(|object| object.kind == ObjectKind::Placeable)
        };
        level.level_passes(
            (lift(from), lift(to)),
            (&standing_box(), true),
            Contents::SOLID,
            &placeable,
        )
    }

    /// Whether a standing body at `from` (its origin, units) can walk
    /// straight over to above `to` at its own height, lifted a step as
    /// move_body steps: its box swept there meets nothing solid. A body
    /// stepping down off a raised floor walks so and drops at the edge. It
    /// walks a planned route, so placeables' drawn shapes do not count
    /// (`Contents::ROUTED_SOLID`).
    pub fn passes(&self, from: math::Vec3, to: math::Vec3) -> bool {
        self.passes_lifted(from, to, crate::motion::STEP_HEIGHT)
    }

    /// `passes`, the box lifted `lift` units instead of a step: under a
    /// low ceiling a box lifted a step starts in it.
    pub fn passes_lifted(&self, from: math::Vec3, to: math::Vec3, lift: f32) -> bool {
        let start = scale([from[0], from[1], from[2] + lift], UNIT);
        let end = scale([to[0], to[1], from[2] + lift], UNIT);
        self.with(None, |world| {
            let shape = collision::Shape::Upright(standing_box());
            unobstructed(&world.sweep(start, end, &shape, Contents::ROUTED_SOLID))
        })
    }

    /// Whether a standing body at `at` (its origin, units) has a placeable's
    /// drawn shape (`Contents::SHAPE`) within `margin` units of its box on
    /// any side, while its box itself stands clear of every shape. A body
    /// steered by keys meets the shapes, and a route keeps only its middle
    /// off the footprints, so a shape that stands out past a footprint can
    /// hold such a walk up or push it off its route.
    pub fn beside_shape(&self, at: math::Vec3, margin: f32) -> bool {
        self.with(None, |world| {
            crate::motion::beside_shape(world, at, crate::motion::STAND_HEIGHT, margin)
        })
    }

    /// Where a standing body let go with its origin at `at` (units) comes
    /// to rest falling straight down at most `depth` units: its box swept
    /// down among the level's solids, placeables and doors as built. None
    /// when the box does not fit at `at`.
    pub fn falls_to(&self, at: math::Vec3, depth: f32) -> Option<math::Vec3> {
        let start = scale(at, UNIT);
        let end = scale([at[0], at[1], at[2] - depth], UNIT);
        let fall = self.with(None, |world| {
            let shape = collision::Shape::Upright(standing_box());
            world.sweep(start, end, &shape, Contents::PLAYER_SOLID)
        });
        (!fall.start_solid).then(|| scale(fall.end, 1.0 / UNIT))
    }

    /// Whether nothing solid stands between `from` and `to` (units), doors
    /// as `states` has them (`states_in`): what minds and perception see.
    pub fn sees(&self, states: Option<&[u8]>, from: math::Vec3, to: math::Vec3) -> bool {
        unobstructed(&self.line(states, scale(from, UNIT), scale(to, UNIT)))
    }

    /// A line from `from` to `to` (metres) through what is solid, doors as
    /// `states` has them (`sees`, `target::in_sight`).
    pub fn line(
        &self,
        states: Option<&[u8]>,
        from: math::Vec3,
        to: math::Vec3,
    ) -> collision::Trace {
        self.with(states, |world| {
            world.trace(from, to, &Extents::POINT, Contents::SOLID)
        })
    }

    /// Unremembered line trace from `from` to `to` (metres) for view-side
    /// callers (`has_los`, camera traces) so interpolated view queries never
    /// contend on or evict the sim worker's memoized collision cache.
    pub fn line_unremembered(
        &self,
        states: Option<&[u8]>,
        from: math::Vec3,
        to: math::Vec3,
    ) -> collision::Trace {
        self.with_unremembered(states, |world| {
            world.trace(from, to, &Extents::POINT, Contents::SOLID)
        })
    }

    /// The entity states a line of sight for targeting goes by: `states`
    /// (else the level's own) with every placeable gone, doors as they
    /// stand. KOTOR's test of whether the player sees an object, which its
    /// target selection asks, stops only at the rooms and at closed doors:
    /// it looks on past any placeable, so a placeable's walls never hide
    /// what stands behind or inside them (the Ithorian in the force cage of
    /// the Exchange on Telos). Entity `keep`, what is looked at, stays as
    /// it stands, so that a line ending on its own body still reaches it.
    /// `None` when the collision is not a built level.
    pub fn sight_states(&self, states: Option<&[u8]>, keep: Option<u32>) -> Option<Vec<u8>> {
        let level = self.collision.level()?;
        let placeable = |entity: u32| {
            Some(entity) != keep
                && self
                    .placed()
                    .get(entity as usize)
                    .is_some_and(|object| object.kind == ObjectKind::Placeable)
        };
        Some(
            level
                .entities()
                .enumerate()
                .map(|(slot, entity)| match (placeable(entity), states) {
                    (true, _) => collision::GONE,
                    (false, Some(states)) => states[slot],
                    (false, None) => level.state(entity).unwrap_or(0),
                })
                .collect(),
        )
    }
}

/// Whether `trace` went all the way, from a start in the open.
pub fn unobstructed(trace: &collision::Trace) -> bool {
    trace.fraction >= 1.0 && !trace.start_solid
}

/// The box move_body moves (metres, round its origin): across to its half
/// width, from the soles up to a standing body's height.
fn standing_box() -> Extents {
    let half = crate::motion::HALF_WIDTH * UNIT;
    Extents {
        mins: [-half, -half, crate::motion::SOLE_Z * UNIT],
        maxs: [half, half, crate::motion::STAND_HEIGHT * UNIT],
    }
}
