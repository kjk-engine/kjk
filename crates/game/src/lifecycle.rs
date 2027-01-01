//! Module installs in `kjk` (I14): the `Installer` opens a module through
//! the install's resolver and plans it (`session::plan`: the sim's level)
//! with its scene (what the view draws), the loading screen's image and
//! title; the hosts (`sim_host`, `kjk move run`, the `kjk lifecycle`
//! verbs) commit what it prepared. Nothing here touches a running world.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use asset_odyssey::module::ModuleIr;
use asset_odyssey::texture::TextureIr;
use session::{Plan, Request};
use sim::Level;
use sim::motion::AnimTable;
use sim::script::Hints;
use sim_core::campaign::files_of_area;

use vfs::resolver::Resolver;
use vfs::{DirIndex, Discovery, Game};

use crate::installs::{self, Install};
use crate::modules::ResolverSource;
use crate::viewer::{self, LoadedScene};

/// How far a module's preparation has got (0 to 1, the loading screen's
/// bar) once its archives are open, and once its plan and scene are done.
/// The plan fills what lies between.
const OPENED: f32 = 0.25;
const PLANNED: f32 = 0.9;

/// Whether this process's plans open the ways the games keep sealed
/// (`data/links`, `session::Overrides::playtest_links`): set once at start
/// by `--playtest-links`, so every module a session goes to plans alike.
static PLAYTEST_LINKS: AtomicBool = AtomicBool::new(false);

/// Opens the sealed ways (`--playtest-links`) for every plan from now on.
pub fn open_playtest_links() {
    PLAYTEST_LINKS.store(true, Ordering::Relaxed);
}

/// Opens and plans the modules of one install.
pub struct Installer {
    pub game: Game,
    /// The install, opened once a process (`installs`): every module's
    /// resolver stacks on its base, and the loading screens' images and the
    /// bar are in it (`swpc_tex_gui.erf`), so the screen shows at once.
    install: Arc<Install>,
    pub anims: Arc<AnimTable>,
    /// The areas its plans built (D13's level cache): planning a module
    /// again (a host's own client, a module gone back to) takes them.
    areas: session::AreaCache,
    /// Its plans open the sealed ways whatever the process does
    /// (`playtest_links`).
    links: bool,
    /// Optional `--bake <folder>` override for module scenes.
    bake_folder: Option<std::path::PathBuf>,
    /// Native combat modes attached to every level planned by this installer.
    combat_modes: sim::CombatModeRegistry,
    /// Explicit stage plugins attached to every level planned by this
    /// installer, when set.
    stage_plugins: Option<Arc<[Arc<dyn sim::SimPlugin>]>>,
    /// The star systems of every planned level, when they are not those of the
    /// install (`with_stars`).
    stars: Option<Arc<space_api::UniverseCatalog>>,
    /// Whether ships fly in the world of the planned levels. The areas of the stations have
    /// airlocks then (`Install::level_data_in_space`).
    in_space: bool,
    /// Whether this session runs under a JA-free policy that locks
    /// Odyssey-native combat modes non-switchable on every planned level.
    odyssey_only: AtomicBool,
    /// The area with the tables of the ports of a server ([`Installer::port_tables`]).
    port_tables: OnceLock<Level>,
}

/// What a loading screen needs to pick its hint. It holds where the hints
/// stand in the world or save the module is loaded for. It also says whether
/// that world or save has been in the module before, which the original asks
/// as `GetModulePreviouslyVisited`. Showing a hint moves `hints` on.
#[derive(Debug, Clone, Copy)]
pub struct HintAsk {
    pub hints: sim::script::Hints,
    pub visited: bool,
}

/// What a loading screen shows: the module's image, the progress bar's
/// fill, a title.
#[derive(Clone, Default)]
pub struct LoadingScreen {
    pub image: Option<TextureIr>,
    /// The image's resref, for the game's own screen (`ui_view`).
    pub name: Option<String>,
    pub bar: Option<TextureIr>,
    pub title: Option<String>,
}

/// The resources of the module a scene is in, for the views that read what
/// a module may carry itself (its own templates, models and textures, as
/// the planner reads its objects'): the install's base layers under the
/// module's archives, opened by the first read that needs them (on any
/// thread: clones share it), else the base alone.
#[derive(Clone, Default)]
pub struct ModuleResolver {
    base: Option<Arc<Resolver>>,
    open: Option<Open>,
    module: Option<(String, Opened)>,
}

/// What opens a module's resolver by its name.
type Open = Arc<dyn Fn(&str) -> Option<Resolver> + Send + Sync>;

/// A module's resolver, opened by the first read that needs it (`None`:
/// its archives did not open).
type Opened = Arc<std::sync::OnceLock<Option<Arc<Resolver>>>>;

impl ModuleResolver {
    /// The base's resources, and `installer`'s modules'.
    pub fn new(base: Option<Arc<Resolver>>, installer: Option<Arc<Installer>>) -> ModuleResolver {
        let open = installer
            .map(|installer| Arc::new(move |name: &str| installer.resolver(name).ok()) as Open);
        ModuleResolver::opening(base, open)
    }

    /// The base's resources, and the modules' as `open` opens them.
    pub fn opening(base: Option<Arc<Resolver>>, open: Option<Open>) -> ModuleResolver {
        ModuleResolver {
            base,
            open,
            module: None,
        }
    }

    /// Follows the scene into module `name`: whether it is another module
    /// than before (what was read before is then stale, as a model one
    /// module has may differ from another's of the name).
    pub fn enter(&mut self, name: &str) -> bool {
        if self.module.as_ref().is_some_and(|(at, _)| at == name) {
            return false;
        }
        self.module = Some((name.to_string(), Arc::default()));
        true
    }

    /// The current module's resolver, else the base's (`None`: no install).
    pub fn get(&self) -> Option<Arc<Resolver>> {
        let opened =
            self.open
                .as_ref()
                .zip(self.module.as_ref())
                .and_then(|(open, (name, opened))| {
                    opened.get_or_init(|| open(name).map(Arc::new)).clone()
                });
        opened.or_else(|| self.base.clone())
    }

    /// The resolver of the module whose own archives hold item `template`
    /// (`sim::inventory::own_template`), opened anew; `None` for any other
    /// template.
    pub fn owner(&self, template: &str) -> Option<Arc<Resolver>> {
        let module = sim::inventory::module_of(template)?;
        self.open.as_ref()?(module).map(Arc::new)
    }

    /// Whether there is anything to read from.
    pub fn is_some(&self) -> bool {
        self.base.is_some()
    }
}

/// The module resources' probes (`kjk sim probes --only "module
/// resources"`), on K1's data where this machine has the install: a robe
/// only the Endar Spire's archives carry is read there (its armour and
/// the body it dresses), not through the base, nor once the scene is in
/// another module.
#[cfg(feature = "probes")]
pub fn module_resolver_probes() -> sim::probe::Checks {
    use sim::probe::check;
    const ROBE: &str = "g_a_jedirobe002";
    // `appearance.2da`'s P_FEM_A_MED_01, a player's body.
    const PLAYER: u16 = 92;
    let Some(index) = crate::k1_index() else {
        return vec![("K1 install", check(true, "none on this machine".into()))];
    };
    let base = crate::k1_open(&index, None).ok().map(Arc::new);
    let open = Arc::new(move |name: &str| crate::k1_open(&index, Some(name)).ok()) as Open;
    let mut resources = ModuleResolver::opening(base.clone(), Some(open));
    let has = |resolver: Option<Arc<Resolver>>| {
        resolver.is_some_and(|resolver| resolver.read(ROBE, fmt_odyssey::ResType::UTI).is_some())
    };
    let in_base = has(base);
    let entered = resources.enter("end_m01aa");
    let again = resources.enter("end_m01aa");
    let in_module = has(resources.get());
    let dressed = resources.get().and_then(|resolver| {
        let mut tables = asset_odyssey::tables::Tables::default();
        let look = (
            PLAYER,
            Some(ROBE.into()),
            None,
            crate::alignment_look::neutral(false),
        );
        crate::persona::wear((&resolver, (None, None)), &mut tables, look)
    });
    let left = resources.enter("tar_m02aa");
    let elsewhere = has(resources.get());
    vec![
        (
            "a module's own armour read through its archives",
            check(
                !in_base && entered && !again && in_module && dressed.is_some(),
                format!(
                    "{ROBE}: base {in_base}, end_m01aa {in_module} (entered {entered}, \
                     again {again}), dressed as {:?}",
                    dressed.map(|wear| wear.body)
                ),
            ),
        ),
        (
            "another module reads its own",
            check(
                left && !elsewhere,
                format!("tar_m02aa: entered {left}, {ROBE} {elsewhere}"),
            ),
        ),
    ]
}

/// Campaign-independent static cell data prepared off-thread (`PR 4.2` / `B4`).
///
/// Reads zero `CampaignState`, allocates zero `SimId`s, and executes zero spawn
/// scripts, so it can be constructed in parallel on background loader workers and
/// handed straight to `UniverseSlot` for deterministic in-band activation.
pub struct PreparedCellData {
    pub plan: Plan,
    pub open_ms: f64,
    pub plan_ms: f64,
    /// Deterministic BLAKE3 digest of this prepared cell's static level identity.
    pub digest: [u8; 32],
}

impl PreparedCellData {
    pub fn from_plan(plan: Plan, open_ms: f64, plan_ms: f64) -> Self {
        let digest = server_port::files::digest(&plan.level);
        Self {
            plan,
            open_ms,
            plan_ms,
            digest,
        }
    }
}

/// Presentation-side prepared assets decoupled from [`PreparedCellData`] (`PR 4.2` / `B4`).
pub struct PreparedRender {
    pub scene: Option<LoadedScene>,
    pub resolver: Option<Arc<Resolver>>,
    pub scene_ms: f64,
}

/// A module planned, with its scene when the host draws one.
pub struct Prepared {
    pub plan: Plan,
    pub scene: Option<LoadedScene>,
    /// The module's archive resolver, already opened off-thread during
    /// `prepare_with_warm_scene`, handed straight into `SceneSwap` so
    /// `dialogue_view` never opens `.rim`/`.mod`/`.erf` archives on the main thread.
    pub resolver: Option<Arc<Resolver>>,
    /// Milliseconds: opening the module's archives, the plan, the scene.
    pub open_ms: f64,
    pub plan_ms: f64,
    pub scene_ms: f64,
}

impl Prepared {
    /// Splits a combined [`Prepared`] bundle into campaign-independent sim data
    /// ([`PreparedCellData`]) and presentation assets ([`PreparedRender`]).
    pub fn split(self) -> (PreparedCellData, PreparedRender) {
        let cell = PreparedCellData::from_plan(self.plan, self.open_ms, self.plan_ms);
        let render = PreparedRender {
            scene: self.scene,
            resolver: self.resolver,
            scene_ms: self.scene_ms,
        };
        (cell, render)
    }

    /// Recombines [`PreparedCellData`] and [`PreparedRender`] into [`Prepared`].
    pub fn from_parts(cell: PreparedCellData, render: PreparedRender) -> Self {
        Self {
            plan: cell.plan,
            scene: render.scene,
            resolver: render.resolver,
            open_ms: cell.open_ms,
            plan_ms: cell.plan_ms,
            scene_ms: render.scene_ms,
        }
    }
    /// Its parts as launch phases under `under` (`launch_times`).
    pub fn record(&self, under: &str) {
        let facts = &self.plan.facts;
        let record =
            |phase: &str, ms: f64| crate::launch_times::record(&format!("{under}/{phase}"), ms);
        record("archives", self.open_ms);
        record("plan", self.plan_ms);
        record("plan/module and objects", facts.read_ms);
        record("plan/collision", facts.collision_ms);
        record("plan/templates", facts.items_ms);
        record("plan/scripts", facts.script_ms);
        record("scene", self.scene_ms);
    }
}

/// The item templates of the whole install by resref, for a story restore
/// (`saves::Story::restore`): an item that no module planned lacks is read
/// from the module whose archives hold it. The modules' archives are listed
/// once, at the first ask.
pub struct ItemSearch<'a> {
    installer: &'a Installer,
    owners: std::cell::OnceCell<std::collections::BTreeMap<String, String>>,
}

impl<'a> ItemSearch<'a> {
    pub fn new(installer: &'a Installer) -> Self {
        ItemSearch {
            installer,
            owners: std::cell::OnceCell::new(),
        }
    }

    /// The facts of item template `template`: a module's own from that
    /// module (`sim::inventory::own_template`), else the install's shared
    /// data's, else the first module's whose own archives hold it.
    pub fn facts(&self, template: &str) -> Option<sim::inventory::ItemFacts> {
        let name = template.to_ascii_lowercase();
        if let Some(module) = sim::inventory::module_of(&name) {
            let resolver = self.installer.resolver(module).ok()?;
            let resref = sim::inventory::resref_of(&name);
            let mut facts = session::item_facts(&ResolverSource(&resolver), resref)?;
            facts.template = name;
            return Some(facts);
        }
        let shared = self.installer.base_resolver().ok();
        if let Some(found) =
            shared.and_then(|base| session::item_facts(&ResolverSource(base), &name))
        {
            return Some(found);
        }
        let owners = self.owners.get_or_init(|| {
            self.installer.base_resolver().map_or_else(
                |_| Default::default(),
                |base| base.module_owners(&self.installer.install.index, fmt_odyssey::ResType::UTI),
            )
        });
        let resolver = self.installer.resolver(owners.get(&name)?).ok()?;
        session::item_facts(&ResolverSource(&resolver), &name)
    }
}

impl Installer {
    /// The install-refined loaded profile active on this installer, if any.
    pub fn loaded_profile(&self) -> Option<&crate::profile::LoadedProfile> {
        self.install.loaded_profile()
    }

    /// The installer of `game`'s install, its plans taking the import
    /// step's products when the install was imported (`kjk import`).
    pub fn new(discovery: &Discovery, game: Game, anims: Arc<AnimTable>) -> Result<Self, String> {
        Installer::open(discovery, game, anims, true)
    }

    /// The same, reading and building everything from the install itself
    /// for every plan (no store; for comparing).
    pub fn without_import(
        discovery: &Discovery,
        game: Game,
        anims: Arc<AnimTable>,
    ) -> Result<Self, String> {
        Installer::open(discovery, game, anims, false)
    }

    fn open(
        discovery: &Discovery,
        game: Game,
        anims: Arc<AnimTable>,
        imported: bool,
    ) -> Result<Self, String> {
        Self::open_with_profile(discovery, game, anims, imported, None)
    }

    /// Opens an installer for `game`, staging `profile` when provided and
    /// matching `game`.
    pub fn open_with_profile(
        discovery: &Discovery,
        game: Game,
        anims: Arc<AnimTable>,
        imported: bool,
        profile: Option<&crate::profile::LoadedProfile>,
    ) -> Result<Self, String> {
        let install = match profile.filter(|loaded| loaded.profile.game == game) {
            Some(loaded) => installs::open_with_profile(discovery, game, loaded, None)?,
            None => installs::open(discovery, game)?,
        };
        let areas = crate::import_verbs::area_cache(&install, imported);
        areas.set_max_bytes(crate::hardware_budget::HardwareBudget::current().area_cache_bytes);
        Ok(Installer {
            game,
            install,
            anims,
            areas,
            links: false,
            bake_folder: None,
            combat_modes: sim::CombatModeRegistry::new(),
            stage_plugins: None,
            stars: None,
            in_space: crate::campaign_host::flies(profile),
            odyssey_only: AtomicBool::new(false),
            port_tables: OnceLock::new(),
        })
    }

    /// Every level planned by this installer is one of a world with flights. The levels of a
    /// profile with a mod whose ships fly are so from the beginning. A server has flights for
    /// every player, also for one without such a mod.
    pub fn in_space(self) -> Self {
        Installer {
            in_space: true,
            ..self
        }
    }

    /// Whether the planned levels are those of a world with flights.
    pub fn is_in_space(&self) -> bool {
        self.in_space
    }

    /// Every level planned by this installer has the star systems `stars`. The areas of the
    /// game then know the ports and the stage that a world has beside them.
    pub fn with_stars(self, stars: Arc<space_api::UniverseCatalog>) -> Self {
        Installer {
            stars: Some(stars),
            ..self.in_space()
        }
    }

    fn stars(&self) -> Arc<space_api::UniverseCatalog> {
        let own = self.stars.as_ref().map(Arc::clone);
        own.unwrap_or_else(|| self.install.universe())
    }

    /// Attaches `combat_modes` to every level planned by this installer.
    pub fn with_combat_modes(self, combat_modes: sim::CombatModeRegistry) -> Self {
        Installer {
            combat_modes,
            ..self
        }
    }

    /// Attaches explicit stage plugins to every level planned by this
    /// installer.
    pub fn with_stage_plugins(
        self,
        stage_plugins: impl Into<Arc<[Arc<dyn sim::SimPlugin>]>>,
    ) -> Self {
        Installer {
            stage_plugins: Some(stage_plugins.into()),
            ..self
        }
    }

    /// Native combat modes attached to levels planned by this installer.
    pub fn combat_modes(&self) -> &sim::CombatModeRegistry {
        &self.combat_modes
    }

    /// The stage plugins of every level that this installer plans, when they are set.
    pub fn stage_plugins(&self) -> Option<&Arc<[Arc<dyn sim::SimPlugin>]>> {
        self.stage_plugins.as_ref()
    }

    /// Sets whether levels planned by this installer lock Odyssey-native
    /// combat modes non-switchable (for JA-free sessions).
    pub fn set_odyssey_only(&self, odyssey_only: bool) {
        self.odyssey_only.store(odyssey_only, Ordering::Relaxed);
    }

    /// Whether levels planned by this installer run under a JA-free policy.
    pub fn odyssey_only(&self) -> bool {
        self.odyssey_only.load(Ordering::Relaxed)
    }

    /// Sets an explicit `--bake <folder>` override for scenes loaded by this
    /// installer.
    pub fn with_bake_folder(self, bake_folder: Option<std::path::PathBuf>) -> Self {
        Installer {
            bake_folder,
            ..self
        }
    }

    /// The same, its plans opening the ways the games keep sealed
    /// (`data/links`) as `--playtest-links` opens them for a process: for
    /// a run that goes back through one (`kjk net session`'s Endar Spire
    /// players, back through the Starboard Section's door).
    pub fn with_playtest_links(self) -> Self {
        Installer {
            links: true,
            ..self
        }
    }

    /// What its plans apply over the module's own data.
    pub(crate) fn overrides(&self, encounters: bool) -> session::Overrides {
        session::Overrides {
            encounters,
            playtest_links: self.links || PLAYTEST_LINKS.load(Ordering::Relaxed),
        }
    }

    /// Whether its plans take the import step's products.
    pub fn imported(&self) -> bool {
        self.areas.imported().is_some()
    }

    /// Whether its plans keep and take areas in the store.
    pub fn bakes(&self) -> bool {
        self.areas.bakes()
    }

    /// The opened install this installer reads from.
    pub fn install(&self) -> &Arc<Install> {
        &self.install
    }

    /// The install's merged level data (`areas/`, `lighting/`, `bakes/`), for the world of this
    /// installer.
    pub fn level_data(&self) -> &Arc<crate::level_data::LevelData> {
        match self.in_space {
            true => self.install.level_data_in_space(),
            false => self.install.level_data(),
        }
    }

    /// The install's files.
    pub(crate) fn index(&self) -> &DirIndex {
        &self.install.index
    }

    /// The install's resolver without a module.
    pub fn base_resolver(&self) -> Result<&Resolver, String> {
        self.install.base()
    }

    pub fn key(&self) -> &'static str {
        self.game.key()
    }

    /// The install's resolver with `module` loaded: the module's archives
    /// on the install's base layers, which are opened once and shared.
    pub fn resolver(&self, module: &str) -> Result<Resolver, String> {
        self.install.resolver(Some(module))
    }

    /// The files that the place `name` is drawn with (`Install::resolver_of_place`), also when it
    /// is no module.
    pub fn resolver_of_place(&self, name: &str) -> Result<Resolver, String> {
        self.install.resolver_of_place(name)
    }

    /// A request for `module` of this installer's game, for a world of
    /// `seats` players.
    pub fn request(&self, module: &str, arrival: Option<&str>, seats: u8) -> Request {
        Request::new(self.key(), module, arrival, seats)
    }

    /// The request a running world (`snapshot`) makes for `module`: room
    /// for its seats, planned for `Snapshot::players_for` (I30 P21). That
    /// is the players driving a body now, or the count the module was
    /// planned for when the world has been there. Every plan made from a
    /// running world goes through it; `request` alone plans for one.
    pub fn request_from(
        &self,
        snapshot: &sim::Snapshot,
        module: &str,
        arrival: Option<&str>,
    ) -> Request {
        self.request(module, arrival, snapshot.seats())
            .with_players(snapshot.players_for(module))
    }

    /// Studio collision and navigation additions for `module` from this
    /// install's `LevelData`.
    pub(crate) fn area_additions(&self, module: &str) -> Option<session::AreaAdditions> {
        let level_data = self.level_data();
        let module = files_of_area(module);
        let area = level_data.area(module).cloned().map(Arc::new);
        let ja_prop_triangles = level_data.ja_prop_triangles(module).to_vec();
        if area.is_none() && ja_prop_triangles.is_empty() {
            None
        } else {
            Some(session::AreaAdditions {
                area,
                ja_prop_triangles,
            })
        }
    }

    /// Plans `request`, and builds its scene when `scene` is asked for.
    /// `request`'s plan without the module's encounter overrides (I28): the
    /// module as the game has it, for before-and-after reports.
    #[cfg(feature = "probes")]
    pub fn plan_without_encounters(&self, request: &Request) -> Result<session::Plan, String> {
        let resolver = self.resolver(&request.module)?;
        let additions = self.area_additions(&request.module);
        let mut plan = session::plan_with_additions(
            &ResolverSource(&resolver),
            request,
            self.anims.clone(),
            self.overrides(false),
            Some(&self.areas),
            additions.as_ref(),
            &|_| {},
        )
        .map_err(|error| error.to_string())?;
        plan.level = plan
            .level
            .clone()
            .with_mods(self.install.mods()?)
            .with_combat_modes(self.combat_modes.clone())
            .with_vehicles(self.install.vehicles())
            .with_universe(self.stars())
            .with_faction_records(self.install.factions())
            .with_animations(self.install.animations())
            .with_odyssey_only(self.odyssey_only());
        if let Some(plugins) = &self.stage_plugins {
            plan.level = plan.level.with_stage_plugins(Arc::clone(plugins));
        }
        Ok(plan)
    }

    /// `module` planned for one seat arriving at `arrive` (the module's
    /// entry without one).
    pub fn prepare_one(&self, module: &str, arrive: Option<&str>) -> Result<Prepared, String> {
        self.prepare(&self.request(module, arrive, 1), false)
    }

    pub fn prepare(&self, request: &Request, scene: bool) -> Result<Prepared, String> {
        self.prepare_with(request, scene, &|_| {})
    }

    /// The area whose tables the ports of a server with the files of a game have. It is planned
    /// once, because every flight into space makes such a level.
    pub fn port_tables(&self) -> Result<&Level, String> {
        if let Some(level) = self.port_tables.get() {
            return Ok(level);
        }
        let request = crate::net_join::planned(&server_port::files::tables(self.game));
        let level = self.prepare(&request, false)?.plan.level;
        Ok(self.port_tables.get_or_init(|| level))
    }

    /// Direct read-only access to the underlying `AreaCache` (for telemetry and
    /// battle-test spikes).
    pub fn area_cache(&self) -> &session::AreaCache {
        &self.areas
    }

    /// Optional `--bake <folder>` override for scenes loaded by this installer.
    pub fn bake_folder(&self) -> Option<&std::path::Path> {
        self.bake_folder.as_deref()
    }

    /// Stable pointer identity of the merged Studio `LevelData` snapshot.
    pub fn level_data_identity(&self) -> usize {
        Arc::as_ptr(self.level_data()) as usize
    }

    /// Cheap stamp of `override/` (directory mtimes + entry count, plus per-file
    /// `(len, mtime)` when `files.len() <= 2048` so in-place modder edits
    /// invalidate a parked `WarmScene` while 50k-file packs stay O(dirs), B2/N8).
    ///
    /// Explicit hot-reloads also bump `viewer::forget_generation()`.
    pub fn loose_override_stamp(&self) -> u64 {
        const MAX_INDIVIDUAL_STATS: usize = 2048;
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let files = self.install.index.files_in("override");
        hash = (hash ^ files.len() as u64).wrapping_mul(0x0100_0000_01b3);
        let mut dirs: std::collections::BTreeSet<&std::path::Path> =
            std::collections::BTreeSet::new();
        for (_, path) in &files {
            if let Some(parent) = path.parent() {
                dirs.insert(parent);
            }
        }
        for dir in dirs {
            if let Ok(meta) = std::fs::metadata(dir)
                && let Ok(mod_time) = meta.modified()
                && let Ok(since) = mod_time.duration_since(std::time::UNIX_EPOCH)
            {
                hash = (hash ^ since.as_nanos() as u64).wrapping_mul(0x0100_0000_01b3);
            }
        }
        if files.len() <= MAX_INDIVIDUAL_STATS {
            for (_, path) in files {
                if let Ok(meta) = std::fs::metadata(path) {
                    hash = (hash ^ meta.len()).wrapping_mul(0x0100_0000_01b3);
                    if let Ok(mod_time) = meta.modified()
                        && let Ok(since) = mod_time.duration_since(std::time::UNIX_EPOCH)
                    {
                        hash = (hash ^ since.as_nanos() as u64).wrapping_mul(0x0100_0000_01b3);
                    }
                }
            }
        }
        hash
    }

    /// Cheap O(1) stamp covering combat-mode and stage-plugin profile state (L4).
    pub fn profile_stamp(&self) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        hash = (hash ^ self.combat_modes.len() as u64).wrapping_mul(0x0100_0000_01b3);
        let plugins_ptr = self
            .stage_plugins
            .as_ref()
            .map_or(0usize, |p| Arc::as_ptr(p) as *const () as usize);
        hash = (hash ^ plugins_ptr as u64).wrapping_mul(0x0100_0000_01b3);
        hash
    }

    /// Schedules background cache-warming for `module` on the global
    /// `StreamLoader` at `priority`.
    pub fn plan_ahead(
        self: &Arc<Self>,
        module: &str,
        priority: crate::stream_loader::StreamPriority,
        want_scene: bool,
    ) -> crate::stream_loader::PlanTicket {
        crate::stream_loader::StreamLoader::global().plan_ahead(
            crate::stream_loader::PlanTarget {
                installer: Arc::clone(self),
                key: crate::stream_loader::CellKey::module(self.game, module),
                want_scene,
            },
            priority,
        )
    }

    /// Warms `AreaCache` (collision + nav) and `StaticExtras` on a fresh
    /// ticket-private `Resolver` (never shared across tickets).
    pub(crate) fn warm_area_with_resolver(
        &self,
        module: &str,
    ) -> Result<(Resolver, ModuleIr, usize, bool), session::PlanError> {
        let resolver = self.resolver(module).map_err(session::PlanError::Data)?;
        let request = self.request(module, None, 1);
        let additions = self.area_additions(module);
        let (ir, area, was_cached) =
            self.areas
                .warm_area(&ResolverSource(&resolver), &request, additions.as_ref())?;
        Ok((resolver, ir, area, was_cached))
    }

    /// Builds a `LoadedScene` + `ambience::Preread` from an already-parsed
    /// `ModuleIr`, honoring background `TaskBudget` thread limits.
    pub(crate) fn build_scene_from_ir(
        &self,
        resolver: &Resolver,
        ir: &ModuleIr,
        area: usize,
    ) -> Result<(LoadedScene, f64), String> {
        let started = Instant::now();
        let module = ir.name.as_str();
        let resref = &ir.areas[area].resref;
        let (scene, sound) = if rules::task_budget::is_background() {
            let helper = rules::task_budget::try_acquire_one_helper();
            if let Some(permit) = helper {
                let inherited = rules::task_budget::current();
                std::thread::scope(|scope| {
                    // N10: Move `permit` into the sound thread so the helper
                    // slot returns to WorkerSemaphore as soon as ambience::preread
                    // finishes instead of being held across the entire scene build.
                    let sound = scope.spawn(move || {
                        let _permit = permit;
                        let _g = inherited
                            .as_ref()
                            .map(rules::task_budget::TaskBudget::enter);
                        crate::launch_times::timed("kotor stage/sound", || {
                            crate::ambience::preread(resolver, module, resref)
                        })
                    });
                    let scene = viewer::module_scene_with(
                        resolver,
                        self.game,
                        ir,
                        area,
                        Arc::clone(self.level_data()),
                        self.bake_folder.as_deref(),
                    );
                    (
                        scene,
                        sound.join().expect("the sound's thread does not panic"),
                    )
                })
            } else {
                // Potato bg_workers == 1: run strictly on the calling worker thread.
                let scene = viewer::module_scene_with(
                    resolver,
                    self.game,
                    ir,
                    area,
                    Arc::clone(self.level_data()),
                    self.bake_folder.as_deref(),
                );
                let sound = if rules::task_budget::is_cancelled() {
                    None
                } else {
                    crate::launch_times::timed("kotor stage/sound", || {
                        crate::ambience::preread(resolver, module, resref)
                    })
                };
                (scene, sound)
            }
        } else {
            let inherited = rules::task_budget::current();
            std::thread::scope(|scope| {
                let sound = scope.spawn(move || {
                    let _g = inherited
                        .as_ref()
                        .map(rules::task_budget::TaskBudget::enter);
                    crate::launch_times::timed("kotor stage/sound", || {
                        crate::ambience::preread(resolver, module, resref)
                    })
                });
                let scene = viewer::module_scene_with(
                    resolver,
                    self.game,
                    ir,
                    area,
                    Arc::clone(self.level_data()),
                    self.bake_folder.as_deref(),
                );
                (
                    scene,
                    sound.join().expect("the sound's thread does not panic"),
                )
            })
        };
        let mut scene = scene?;
        scene.sound = sound;
        Ok((scene, started.elapsed().as_secs_f64() * 1000.0))
    }

    /// The same, saying how far it got (0 to 1) as it goes.
    pub fn prepare_with(
        &self,
        request: &Request,
        scene: bool,
        progress: &dyn Fn(f32),
    ) -> Result<Prepared, String> {
        self.prepare_with_warm_scene(request, scene, None, progress)
    }

    /// Like `prepare_with`, optionally consuming a pre-validated warm
    /// `(LoadedScene, scene_ms)` from `StreamLoader` while always running the
    /// exact normal `session::plan_with_additions` for `request`.
    pub(crate) fn prepare_with_warm_scene(
        &self,
        request: &Request,
        scene: bool,
        warm_scene: Option<(LoadedScene, f64)>,
        progress: &dyn Fn(f32),
    ) -> Result<Prepared, String> {
        let started = Instant::now();
        // A copy of an area is the same area under another name.
        let (area, files) = (&request.module, files_of_area(&request.module));
        let is_copy = files != area;
        let of_copy = is_copy.then(|| Request {
            module: files.to_string(),
            ..request.clone()
        });
        let request = of_copy.as_ref().unwrap_or(request);
        let resolver = self.resolver(files)?;
        let open_ms = started.elapsed().as_secs_f64() * 1000.0;
        progress(OPENED);
        let additions = self.area_additions(&request.module);
        let need_scene_build = scene && warm_scene.is_none();
        let inherited = rules::task_budget::current();
        let resolver_ref = &resolver;
        let ((plan, plan_ms), built_scene) = std::thread::scope(|scope| {
            let scene_handle = need_scene_build.then(|| {
                let inherited = inherited.clone();
                scope.spawn(move || {
                    let _g = inherited
                        .as_ref()
                        .map(rules::task_budget::TaskBudget::enter);
                    self.scene(resolver_ref, &request.module)
                })
            });
            let started = Instant::now();
            let plan = session::plan_with_additions(
                &ResolverSource(&resolver),
                request,
                self.anims.clone(),
                self.overrides(true),
                Some(&self.areas),
                additions.as_ref(),
                &|done| progress(OPENED + done * (PLANNED - OPENED)),
            );
            let plan_ms = started.elapsed().as_secs_f64() * 1000.0;
            let built_scene = scene_handle
                .map(|building| building.join().expect("the scene's thread does not panic"));
            ((plan, plan_ms), built_scene)
        });
        let mut plan = plan.map_err(|error| error.to_string())?;
        plan.level = plan
            .level
            .clone()
            .with_mods(self.install.mods()?)
            .with_combat_modes(self.combat_modes.clone())
            .with_vehicles(self.install.vehicles())
            .with_universe(self.stars())
            .with_faction_records(self.install.factions())
            .with_animations(self.install.animations())
            .with_odyssey_only(self.odyssey_only());
        if is_copy {
            plan.level = plan.level.renamed(area);
        }
        if let Some(plugins) = &self.stage_plugins {
            plan.level = plan.level.with_stage_plugins(Arc::clone(plugins));
        }
        let (scene, scene_ms) = if let Some((mut warm, ms)) = warm_scene {
            // Warm speculative scenes skipped `note_played` so cancelled
            // preloads never mutate global state; record it now on commit.
            crate::lighting_bakes::note_played(self.game);
            warm.cutscene_models = self.cutscene_models(&resolver, &plan.level);
            warm.stunt_placeables = self.stunt_placeables(&plan.level, &warm.instance_models);
            (Some(warm), ms)
        } else {
            match built_scene {
                Some(built) => {
                    let (mut scene, ms) = built?;
                    scene.cutscene_models = self.cutscene_models(&resolver, &plan.level);
                    scene.stunt_placeables =
                        self.stunt_placeables(&plan.level, &scene.instance_models);
                    (Some(scene), ms)
                }
                None => (None, 0.0),
            }
        };
        progress(PLANNED);
        Ok(Prepared {
            plan,
            scene,
            resolver: Some(Arc::new(resolver)),
            open_ms,
            plan_ms,
            scene_ms,
        })
    }

    /// The camera models the level's conversations name and their
    /// cutscenes' stunt models, by lowercase name (those the install has).
    fn cutscene_models(
        &self,
        resolver: &Resolver,
        level: &sim::Level,
    ) -> std::collections::BTreeMap<String, std::sync::Arc<asset_odyssey::model::ModelIr>> {
        let names: Vec<String> = level
            .scripts()
            .into_iter()
            .flat_map(|library| library.dialogues())
            .flat_map(|(_, dlg)| {
                let stunts = dlg.stunts.iter().filter(|_| dlg.staged());
                std::iter::once(&dlg.camera_model).chain(stunts.map(|(_, model)| model))
            })
            .map(|name| name.to_ascii_lowercase())
            .filter(|name| !name.is_empty())
            .collect::<std::collections::BTreeSet<String>>()
            .into_iter()
            .collect();
        viewer::par_map(&names, |name| {
            let model = viewer::model_arc(resolver, name).ok()??;
            Some((name.clone(), model))
        })
        .into_iter()
        .flatten()
        .collect()
    }

    /// Scene model indices for placed placeables named by any staged
    /// conversation's `StuntList`, even when the stunt model name is empty.
    fn stunt_placeables(
        &self,
        level: &sim::Level,
        instance_models: &std::collections::BTreeMap<u32, usize>,
    ) -> std::collections::BTreeSet<usize> {
        let tags: std::collections::BTreeSet<String> = level
            .scripts()
            .into_iter()
            .flat_map(|library| library.dialogues())
            .filter(|(_, dlg)| dlg.staged())
            .flat_map(|(_, dlg)| dlg.stunts.iter())
            .map(|(tag, _)| tag.to_ascii_lowercase())
            .filter(|tag| !tag.is_empty())
            .collect();
        if tags.is_empty() {
            return std::collections::BTreeSet::new();
        }
        level
            .module()
            .into_iter()
            .flat_map(|module| module.objects().enumerate())
            .filter(|(_, object)| {
                object.kind == sim::module::ObjectKind::Placeable
                    && tags.contains(&object.tag.to_ascii_lowercase())
            })
            .filter_map(|(index, _)| instance_models.get(&(index as u32)).copied())
            .collect()
    }

    /// `module`'s entry area as a scene, with its sound read, and how long
    /// it took (ms).
    fn scene(&self, resolver: &Resolver, module: &str) -> Result<(LoadedScene, f64), String> {
        let started = Instant::now();
        let ir = ModuleIr::build(module, &ResolverSource(resolver))
            .map_err(|refusal| format!("{module}: {refusal:?}"))?;
        // The plan's entry area (`session::plan_with`).
        let area = ir
            .areas
            .iter()
            .position(|area| area.resref == ir.entry_area)
            .or((!ir.areas.is_empty()).then_some(0))
            .ok_or(format!("{module}: no area"))?;
        let (scene, _) = self.build_scene_from_ir(resolver, &ir, area)?;
        Ok((scene, started.elapsed().as_secs_f64() * 1000.0))
    }

    /// The level an announcement names, built here and checked against it.
    pub fn level_for(&self, announcement: &sim::Announcement) -> Result<sim::Level, String> {
        let mut prepared = self.prepare(&Request::of(announcement), false)?;
        prepared.plan.adopt_voices(announcement);
        prepared
            .plan
            .check(announcement)
            .map_err(|mismatch| mismatch.to_string())?;
        Ok(prepared.plan.level)
    }

    /// A strref's text from `dialog.tlk`.
    pub fn text(&self, strref: u32) -> Option<String> {
        self.install
            .talk()?
            .text(strref)
            .map(fmt_odyssey::code_page)
    }

    /// The code page `dialog.tlk` is written in.
    pub fn code_page(&self) -> fmt_odyssey::CodePage {
        self.install
            .talk()
            .map_or(fmt_odyssey::CodePage::Western, |talk| {
                fmt_odyssey::CodePage::of(&talk)
            })
    }

    /// The hint the loading screen shows for `module`, and `ask` moved on.
    /// A module the party has been to shows a story hint and any other a
    /// gameplay hint. Each kind goes down its column one row for each
    /// loading screen, and starts over at the first row once the next row
    /// has no value. KOTOR 1 keeps one story counter and takes its hints
    /// from `loadscreenhints.2da`. KOTOR 2 keeps one for each planet, the
    /// digit its module's name starts with, and takes them from
    /// `loadstoryhints.2da`.
    fn hint(&self, module: &str, ask: &mut HintAsk) -> Option<String> {
        let base = self.install.base().ok()?;
        let strref = if !ask.visited {
            let table = base.two_da("loadscreenhints")?;
            let cell = |row| table.int(row, "gameplayhint");
            Hints::take_row(&mut ask.hints.gameplay, cell)
        } else if self.game == Game::Kotor1 {
            let table = base.two_da("loadscreenhints")?;
            let cell = |row| table.int(row, "storyhint");
            Hints::take_row(&mut ask.hints.story[0], cell)
        } else {
            let table = base.two_da("loadstoryhints")?;
            let planet = module.bytes().next()?.wrapping_sub(b'0');
            let area = |row| table.int(row, "areanumber");
            let hint = |row| table.int(row, "storyhint");
            let next = ask.hints.story.get_mut(usize::from(planet))?;
            Hints::take_planet_row(next, planet, table.cells.len(), area, hint)
        };
        self.text(u32::try_from(strref?).ok()?)
    }

    /// What the loading screen shows for `module`: its image (reone's
    /// `load_<module>`, else the area's `loadscreens.2da` row), the bar's
    /// fill (`loadscreen.gui`'s `bluefill`), and the hint under "Loading". A
    /// module with no `load_<module>` image and no hint shows the area's
    /// name there.
    pub fn loading_screen(&self, module: &str, ask: Option<&mut HintAsk>) -> LoadingScreen {
        let module = files_of_area(module);
        let global = self.install.base().ok();
        let bar = global.and_then(|resolver| viewer::texture(resolver, "bluefill"));
        let name = format!("load_{module}");
        if let Some(image) = global.and_then(|resolver| viewer::texture(resolver, &name)) {
            return LoadingScreen {
                image: Some(image),
                name: Some(name),
                bar,
                title: ask.and_then(|ask| self.hint(module, ask)),
            };
        }
        let Ok(resolver) = self.resolver(module) else {
            return LoadingScreen {
                image: None,
                name: None,
                bar: None,
                title: None,
            };
        };
        let source = ResolverSource(&resolver);
        let ir = asset_odyssey::module::ModuleIr::build(module, &source).ok();
        let area = ir
            .as_ref()
            .and_then(|ir| ir.areas.iter().find(|a| a.resref == ir.entry_area));
        let named = viewer::texture(&resolver, &name).map(|image| (image, name));
        let found = named.or_else(|| {
            let row = area.and_then(|area| area.load_screen).unwrap_or(0);
            let name = resolver
                .two_da("loadscreens")?
                .resref(row as usize, "bmpresref")?;
            Some((viewer::texture(&resolver, &name)?, name))
        });
        let title = ask.and_then(|ask| self.hint(module, ask)).or_else(|| {
            area.and_then(|area| area.name_strref)
                .and_then(|strref| self.text(strref))
        });
        let (image, name) = found.unzip();
        LoadingScreen {
            image,
            name,
            bar,
            title,
        }
    }
}
