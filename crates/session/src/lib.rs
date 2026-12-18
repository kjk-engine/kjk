//! Module installs as transactions: a `Plan` resolves everything a module
//! needs (its IR, its objects as the sim's facts, its collision, where a
//! player arrives) and fails with a typed `PlanError` before anything
//! running is touched; `Plan::commit` then swaps the sim's world in one
//! call and returns the `Announcement` a remote client installs the same
//! module from (I15 carries it). A client builds its own plan from the
//! announcement (`Request::of`), checks it matches (`Plan::check`), commits,
//! and checks it reached the host's state (`Announcement::check_after`).
//!
//! Files come through `asset_odyssey::module::Source` (the resolver opened
//! with the module), so this crate does no I/O of its own. The render
//! side (the scene, the loading screen) is the host's: it plans the scene
//! from `Plan::ir` alongside.
//!
//! See `docs/LIFECYCLE.md`.

pub mod area_additions;
pub mod classes;
pub mod codex;
pub mod combat_mode;
mod doors;
pub mod encounters;
pub mod imported;
mod items;
pub mod journal;
mod library;
pub mod links;
pub mod lobby;
mod minigame;
pub mod mod_hooks;
pub mod odyssey_anim;
pub use minigame::probes as minigame_probes;
mod objects;
mod parallel;
mod pazaak;
pub mod portraits;
pub mod rows;
mod sheets;
pub mod view_rig;
pub mod workshop;

pub use collision_odyssey::Collision;
use fmt_odyssey::ResType;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use asset_odyssey::module::{AreaIr, ModuleIr, ModuleRefusal, Source};
use sim::motion::AnimTable;
use sim::{Announcement, InstallError, Level, Mismatch, SimWorld, WorldConfig};

pub use area_additions::AreaAdditions;
pub use items::item_catalog;
pub use library::{
    clip_names, clip_probes, dialog_animations, gather_probes, health_regeneration,
    mod_power_shapes, regeneration, voice_resolution_probes,
};
pub use objects::{lock as lock_facts, module_data};
use parallel::Recent;
pub use parallel::{load_map, par_map, par_slices};
pub use sheets::{
    BulkRow, blade_probes, bulk_census, bulk_probes, force_cost_probes, placeable_facts,
    speed_probes, talents,
};

/// What to install: a module of a game, arriving at a door or waypoint (or
/// the module's entry), for a world of `seats` players.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// `k1` or `tsl`.
    pub game: String,
    pub module: String,
    pub arrival: Option<String>,
    /// The players the world has: the plan checks there is room for all of
    /// them where they arrive.
    pub seats: u8,
    /// The players driving a body when the module is planned (I30 P21):
    /// what its encounters scale by. 1 unless set (`with_players`); a
    /// running world's plan takes `Snapshot::players_for`.
    pub players: u8,
    /// The collision the area is built with: the session's (`collision`)
    /// unless set (`with_collision`).
    pub collision: Collision,
}

/// The session's collision (`collision_odyssey::Collision::code`): the
/// player's choice when the session started, or the host's for a joined
/// player. Every request made from then on takes it.
static COLLISION: AtomicU8 = AtomicU8::new(Collision::Limited as u8);

/// The collision this process's sessions build their areas with.
pub fn collision() -> Collision {
    Collision::from_code(COLLISION.load(Ordering::Relaxed)).unwrap_or(Collision::Limited)
}

/// Sets the collision for every request made from now on (`collision`):
/// at a session's start, before its first plan.
pub fn set_collision(mode: Collision) {
    COLLISION.store(mode.code(), Ordering::Relaxed);
}

/// Whether Initiative 6's load-time and frame-pacing optimizations are enabled
/// (`KJK_LOAD_PACE_OPT`, default on; `0`/`off`/`false` disables for A/B testing).
pub fn load_pace_opt_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("KJK_LOAD_PACE_OPT").map_or(true, |value| {
            !matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "0" | "off" | "false"
            )
        })
    })
}

/// Install-static script-library extras (`global.jrl`, XP tables, class tables,
/// workshop tables) shared across area plans for the same install fingerprint.
struct StaticExtras {
    quests: sim::script::journal::Quests,
    experience: sim::script::xp::Experience,
    classes: sim::levels::Classes,
    workshop: sim::inventory::workshop::Workshop,
}

/// The extras of the last 4 installs and games planned, by the install's
/// fingerprint and the game.
static STATIC_EXTRAS: Recent<([u8; 32], String), StaticExtras> = Recent::new(4);

fn load_static_extras(source: &dyn Source, bakes: Option<&Bakes>, game: &str) -> Arc<StaticExtras> {
    let cacheable = bakes.is_some()
        && source.own_names(ResType::TWO_DA).is_empty()
        && source.own_names(ResType::JRL).is_empty();
    let key = cacheable.then(|| (bakes.expect("checked above").world, game.to_string()));
    STATIC_EXTRAS
        .get_or_build(key, || {
            Some(std::thread::scope(|scope| {
                let quests = scope.spawn(|| journal::quests(source));
                let experience = scope.spawn(|| journal::experience(source));
                let classes = scope.spawn(|| classes::classes(source));
                let workshop = workshop::workshop(source);
                StaticExtras {
                    quests: quests.join().expect("quests thread does not panic"),
                    experience: experience.join().expect("experience thread does not panic"),
                    classes: classes.join().expect("classes thread does not panic"),
                    workshop,
                }
            }))
        })
        .expect("the extras are always built")
}

impl Request {
    pub fn new(game: &str, module: &str, arrival: Option<&str>, seats: u8) -> Request {
        Request {
            game: game.to_ascii_lowercase(),
            module: module.to_ascii_lowercase(),
            arrival: arrival
                .filter(|tag| !tag.is_empty())
                .map(str::to_ascii_lowercase),
            seats,
            players: 1,
            collision: collision(),
        }
    }

    /// This request, built with `collision`.
    pub fn with_collision(self, collision: Collision) -> Request {
        Request { collision, ..self }
    }

    /// This request, planned for `players` (at least one).
    pub fn with_players(self, players: u8) -> Request {
        Request {
            players: players.max(1),
            ..self
        }
    }

    /// The install a host announced.
    pub fn of(announcement: &Announcement) -> Request {
        Request::new(
            &announcement.game,
            &announcement.module,
            announcement.arrival(),
            announcement.seats,
        )
        .with_players(announcement.players)
    }
}

/// Why a module cannot be installed. Nothing running was touched.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanError {
    /// The module's files do not make a module.
    Module(String, ModuleRefusal),
    /// It has no area.
    NoArea(String),
    /// `surfacemat.2da` does not resolve.
    NoSurfaces,
    /// A built-in clip or link file does not parse, or names what the
    /// module does not have.
    Data(String),
    /// Not every seat's player can stand where the module is entered (or
    /// the world would have more seats than it can hold).
    Arrival(InstallError),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanError::Module(module, refusal) => write!(f, "{module}: {refusal:?}"),
            PlanError::NoArea(module) => write!(f, "{module}: no area"),
            PlanError::NoSurfaces => f.write_str("surfacemat.2da does not resolve"),
            PlanError::Data(error) => f.write_str(error),
            PlanError::Arrival(error) => write!(f, "arrival: {error}"),
        }
    }
}

impl std::error::Error for PlanError {}

/// A module resolved and ready to commit.
pub struct Plan {
    pub request: Request,
    pub ir: ModuleIr,
    /// The entry area's index in `ir.areas`.
    pub area: usize,
    /// What the sim runs: the collision, the animation lengths and the
    /// module's objects.
    pub level: Level,
    pub facts: Facts,
}

/// What a plan found, for reports.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// Objects by kind.
    pub counts: Vec<(&'static str, usize)>,
    /// Doors and triggers leading to a module (their own included):
    /// (kind, tag, module, arrival).
    pub exits: Vec<(&'static str, String, String, String)>,
    /// Link overrides applied, and event scripts recorded (not run).
    pub overridden: usize,
    /// Creatures whose sheet was read (the rest fight as commoners).
    pub sheets: usize,
    /// The encounter overrides applied for the plan's players (I28).
    pub encounter: encounters::Applied,
    pub scripts: usize,
    /// Compiled scripts the level carries (`sim::script::Library`): those
    /// the hooks name and those they name in turn; and the time to read
    /// them (ms). None without the game's `nwscript.nss`.
    pub library: Option<usize>,
    pub script_ms: f64,
    /// Item templates scripts may make (`sim::inventory::Catalog`), and the
    /// time to read them (ms).
    pub items: usize,
    pub items_ms: f64,
    /// Creature templates the party and scripts may make.
    pub creatures: usize,
    pub brushes: usize,
    /// Milliseconds: the module IR and objects, the collision and its
    /// navigation mesh.
    pub read_ms: f64,
    pub collision_ms: f64,
    /// The collision and navigation mesh came from an `AreaCache`.
    pub cached: bool,
    /// The script library's gathering came from the store.
    pub gathered_stored: bool,
    /// The loading screen's image for the module (reone: `load_<module>`,
    /// else the area's `loadscreens.2da` row), if either exists.
    pub load_screen: Option<String>,
}

/// Areas built before: each one's collision and navigation mesh (the
/// costly part of a plan), by game and module, the `AREAS_KEPT` used last.
/// Plans made through one cache take the first build (a host's planner and
/// its own client's, a module just left and gone back to); one dropped is
/// taken from the store's bake again. A process's data does not change
/// under it, so the key needs no digest; the level made from it has its
/// own. It also carries the import step's products for the install, when
/// there are (`imported`): plans take them instead of reading the shared
/// data.
#[derive(Default)]
pub struct AreaCache {
    /// The least recently used first.
    areas: Mutex<Vec<(AreaKey, Area)>>,
    imported: Option<Arc<imported::Imported>>,
    bakes: Option<Bakes>,
}

/// Where areas' collision and navigation are kept between runs and across
/// worktrees: the store, and the install's world data they are built from
/// (`Fingerprint::world`'s digest) for their keys (`docs/IMPORT.md`).
pub struct Bakes {
    pub store: store::Store,
    pub world: [u8; 32],
}

/// Bump when what an area's bake holds changes (with the builders' own
/// hash, `collision_odyssey::BUILDER`, and the collision formats). It names
/// the bakes' folder too, so `kjk store gc` drops the older ones.
const AREA_FORMAT: &str = "area-v7";

/// The bytes a game's area bakes may take, the least recently used going
/// past it: every rulebook edition and data change bakes a whole new set
/// (about 2 GB for K1 or TSL) and nothing else removes the old ones, which
/// once grew to 59 GB. Three sets and more fit, for worktrees on different
/// editions.
const AREA_BAKES_KEPT: u64 = 8 << 30;

/// The scripts the game's own screens run, not named by any object: the
/// galaxy map's travel (`sim::script` runs it for the traveller).
const SCREEN_SCRIPTS: [&str; 1] = [sim::script::TRAVEL_SCRIPT];

/// Areas an `AreaCache` keeps in memory: the module played and the next
/// (or the one just left, gone back to). Each is tens of megabytes.
const AREAS_KEPT: usize = 8;

/// What an area kept in memory is built for: a game's module under a
/// collision mode.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AreaKey {
    game: String,
    module: String,
    collision: Collision,
}

impl AreaKey {
    fn of(request: &Request) -> AreaKey {
        AreaKey {
            game: request.game.clone(),
            module: request.module.clone(),
            collision: request.collision,
        }
    }
}

#[derive(Clone)]
struct Area {
    collision: Arc<collision::Level>,
    nav: Arc<collision::nav::NavMesh>,
}

impl Area {
    /// The collision's bytes, then the mesh's, each with its length, in
    /// LZ4 (about 60% of the size; a few milliseconds to read back, where
    /// deflate took 50 and more for a large area, against a build's hundred
    /// and more).
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for part in [self.collision.encode(), self.nav.encode()] {
            out.extend((part.len() as u64).to_le_bytes());
            out.extend(part);
        }
        lz4_flex::compress_prepend_size(&out)
    }

    /// An area `encode` wrote; `None` if it does not read (it is built
    /// again).
    fn decode(bytes: &[u8]) -> Option<Area> {
        // LZ4 expands at most 255 times: a larger size is refused before
        // anything is allocated.
        let (size, _) = bytes.split_first_chunk::<4>()?;
        if u32::from_le_bytes(*size) as usize > bytes.len().saturating_mul(255) {
            return None;
        }
        let bytes = lz4_flex::decompress_size_prepended(bytes).ok()?;
        let (len, rest) = bytes.split_first_chunk::<8>()?;
        let (collision, rest) =
            rest.split_at_checked(usize::try_from(u64::from_le_bytes(*len)).ok()?)?;
        let (len, rest) = rest.split_first_chunk::<8>()?;
        let (nav, rest) = rest.split_at_checked(usize::try_from(u64::from_le_bytes(*len)).ok()?)?;
        if !rest.is_empty() {
            return None;
        }
        Some(Area {
            collision: Arc::new(collision::Level::decode(collision).ok()?),
            nav: Arc::new(collision::nav::NavMesh::decode(nav).ok()?),
        })
    }
}

impl AreaCache {
    /// A cache whose plans take `imported` (the import step's products for
    /// the install they read).
    pub fn with_imported(imported: Arc<imported::Imported>) -> AreaCache {
        AreaCache {
            imported: Some(imported),
            ..AreaCache::default()
        }
    }

    /// This cache keeping the areas it builds in `bakes` too, and taking
    /// them from there.
    pub fn with_bakes(self, bakes: Bakes) -> AreaCache {
        AreaCache {
            bakes: Some(bakes),
            ..self
        }
    }

    /// Whether it keeps areas in the store.
    pub fn bakes(&self) -> bool {
        self.bakes.is_some()
    }

    /// `request`'s area from the store, if baked there (the bake's kind and
    /// key with it, to put one built).
    fn baked(&self, request: &Request) -> (Option<Area>, Option<(String, store::Key)>) {
        let Some(bakes) = &self.bakes else {
            return (None, None);
        };
        let clearance = sim::walk::CLEARANCE.to_bits().to_le_bytes();
        // The rulebook's edition: the bodies' box, step and walkable slope
        // the area is built for, and its table changes, are the book's.
        let edition = rules::EDITION.to_le_bytes();
        let collision = [request.collision.code()];
        let key = store::Key::of(
            &format!("{AREA_FORMAT}/{}", collision_odyssey::BUILDER),
            &[
                &bakes.world,
                request.game.as_bytes(),
                request.module.as_bytes(),
                &clearance,
                &edition,
                &collision,
            ],
        );
        let kind = format!("bake/{}/{AREA_FORMAT}", request.game);
        let area = bakes
            .store
            .get(&kind, &key)
            .and_then(|bytes| Area::decode(&bytes));
        (area, Some((kind, key)))
    }

    fn bake(&self, place: Option<(String, store::Key)>, area: &Area) {
        if let (Some(bakes), Some((kind, key))) = (&self.bakes, place)
            && bakes.store.put(&kind, &key, &area.encode()).is_ok()
        {
            let _ = bakes.store.cap(&kind, AREA_BAKES_KEPT);
        }
    }

    /// The import step's products it carries, if any.
    pub fn imported(&self) -> Option<&imported::Imported> {
        self.imported.as_deref()
    }

    /// How many areas it holds.
    pub fn len(&self) -> usize {
        self.areas.lock().map_or(0, |areas| areas.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn get(&self, request: &Request) -> Option<Area> {
        let mut areas = self.areas.lock().ok()?;
        let key = AreaKey::of(request);
        let at = areas.iter().position(|(kept, _)| *kept == key)?;
        let used = areas.remove(at);
        let area = used.1.clone();
        areas.push(used);
        Some(area)
    }

    fn put(&self, request: &Request, area: Area) {
        if let Ok(mut areas) = self.areas.lock() {
            let key = AreaKey::of(request);
            areas.retain(|(kept, _)| *kept != key);
            areas.push((key, area));
            let over = areas.len().saturating_sub(AREAS_KEPT);
            areas.drain(..over);
        }
    }
}

/// The item template `name` as `source` has it, the facts a catalog holds;
/// none when it does not read.
pub fn item_facts(source: &dyn Source, name: &str) -> Option<sim::inventory::ItemFacts> {
    items::facts(&mut sheets::Tables::new(source), name)
}

/// The creature template `name` as `source` has it, with its sheet; none
/// when it does not read.
pub fn creature_facts(source: &dyn Source, name: &str) -> Option<sim::module::ObjectData> {
    sheets::creature_template(&mut sheets::Tables::new(source), name)
}

/// The global variables `source`'s `globalcat.2da` declares, by lowercase
/// name, as a plan gives them to the scripts
/// (`sim::module::ModuleData::globals`).
pub fn global_catalog(source: &dyn Source) -> BTreeMap<String, sim::module::Global> {
    sheets::globals(&mut sheets::Tables::new(source))
}

/// The item templates of the module `source` was opened with that lie in
/// the module's own archives, each named for its module
/// (`sim::inventory::own_template`), as a plan names them.
pub fn module_item_catalog(source: &dyn Source, module: &str) -> sim::inventory::Catalog {
    let mut tables = sheets::Tables::new(source);
    items::own_catalog(&mut tables, source.own_names(ResType::UTI), module)
}

/// The factions' table, `repute.2da`, as a plan gives it to the scripts.
pub fn faction_table(source: &dyn Source) -> sim::module::Repute {
    sheets::repute(&mut sheets::Tables::new(source))
}

/// Pazaak's opponent decks, and the card each of `items`' templates is, as
/// a plan gives them to the scripts.
pub fn pazaak_decks(source: &dyn Source, items: &sim::inventory::Catalog) -> sim::pazaak::Decks {
    pazaak::decks(&mut sheets::Tables::new(source), items)
}

/// The placements of `request`'s module, in the order a plan of it numbers
/// them (`Level::placed`), without the area's collision, its scripts or its
/// creatures' sheets. A plan's area takes a second or more to build, and
/// this list takes a few milliseconds. The list comes from the same steps
/// as the plan's own: the entry area's instances in GIT order
/// (`module_data`), the encounters' templates, and kjk's encounter
/// overrides, which can add a placement at the end or turn a creature into
/// a waypoint. The link overrides of playtests change no placement's place
/// and are left out, as play leaves them out.
///
/// The number returned with the list says how many of its placements come
/// from the module's own data. kjk's encounter overrides add the rest
/// after them, so the original games never had those.
pub fn placements(
    source: &dyn Source,
    request: &Request,
) -> Result<(sim::module::ModuleData, usize), PlanError> {
    let module = request.module.as_str();
    let ir = ModuleIr::build(module, source)
        .map_err(|refusal| PlanError::Module(module.to_string(), refusal))?;
    let area = entry_area(&ir, module)?;
    let talk = source.talk();
    let (mut data, _) = objects::module_data(&request.game, &ir, area, &[], talk.as_deref())
        .map_err(PlanError::Data)?;
    objects::encounters(&mut data, &ir.areas[area]);
    let own = data.placements.len();
    let changes = encounters::built_in(&request.game, module).map_err(PlanError::Data)?;
    encounters::apply(&mut data, &changes, request.players);
    Ok((data, own))
}

/// The index of `ir`'s entry area, else its first.
fn entry_area(ir: &ModuleIr, module: &str) -> Result<usize, PlanError> {
    ir.areas
        .iter()
        .position(|area| area.resref == ir.entry_area)
        .or((!ir.areas.is_empty()).then_some(0))
        .ok_or(PlanError::NoArea(module.to_string()))
}

/// The shared and module-local NPC templates in a resolver.
pub fn sandbox_creatures(
    source: &dyn Source,
    module: Option<&str>,
) -> std::collections::BTreeMap<String, Arc<sim::module::ObjectData>> {
    let mut tables = sheets::Tables::new(source);
    let names = match module {
        Some(_) => source.own_names(ResType::UTC),
        None => source.names(ResType::UTC),
    };
    names
        .into_iter()
        .filter_map(|name| {
            let mut facts = sheets::creature_template(&mut tables, &name)?;
            facts.scripts.clear();
            facts.conversation.clear();
            facts.will_not_render = false;
            if let Some(module) = module {
                facts.template = fmt_odyssey::own_template(&name, module);
            }
            Some((facts.template.clone(), Arc::new(facts)))
        })
        .collect()
}

/// Resolves `request` through `source` (a resolver opened with the
/// module), with the player skeleton's animation lengths.
pub fn plan(
    source: &dyn Source,
    request: &Request,
    anims: Arc<AnimTable>,
) -> Result<Plan, PlanError> {
    plan_with(source, request, anims, Overrides::PLAY, None, &|_| {})
}

/// Which of our own data files a plan applies over the module's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overrides {
    /// The module's encounter overrides (`data/encounters`): off only for
    /// comparing with the module as the game has it, never to play, as
    /// every machine must install the same.
    pub encounters: bool,
    /// The link overrides (`data/links`): ways the game keeps sealed,
    /// opened for playtests that go back through them. Off in play; every
    /// machine of a session must agree.
    pub playtest_links: bool,
}

impl Overrides {
    /// What play installs.
    pub const PLAY: Overrides = Overrides {
        encounters: true,
        playtest_links: false,
    };
}

/// `plan`, with `overrides`, its area taken from `cache` when built before
/// (and kept there when not). `progress` is told how far the plan has got
/// (0 to 1, never less than before) as it goes.
pub fn plan_with(
    source: &dyn Source,
    request: &Request,
    anims: Arc<AnimTable>,
    overrides: Overrides,
    cache: Option<&AreaCache>,
    progress: &dyn Fn(f32),
) -> Result<Plan, PlanError> {
    plan_with_additions(source, request, anims, overrides, cache, None, progress)
}

/// Like [`plan_with`], applying optional Studio [`AreaAdditions`] (boxes,
/// solid props and panels, and solid Jedi Academy prop triangles) from the
/// install's `LevelData` when building collision and navigation faces.
pub fn plan_with_additions(
    source: &dyn Source,
    request: &Request,
    anims: Arc<AnimTable>,
    overrides: Overrides,
    cache: Option<&AreaCache>,
    additions: Option<&AreaAdditions>,
    progress: &dyn Fn(f32),
) -> Result<Plan, PlanError> {
    let started = Instant::now();
    let module = request.module.as_str();
    let ir = ModuleIr::build(module, source)
        .map_err(|refusal| PlanError::Module(module.to_string(), refusal))?;
    let area = entry_area(&ir, module)?;
    let links = if overrides.playtest_links {
        links::built_in(&request.game, module).map_err(PlanError::Data)?
    } else {
        Vec::new()
    };
    let talk = source.talk();
    let (mut data, overridden) =
        objects::module_data(&request.game, &ir, area, &links, talk.as_deref())
            .map_err(PlanError::Data)?;
    doors::fill(source, &mut data, &ir.areas[area]);
    let mut tables = sheets::Tables::new(source);
    // The creature templates the module's creatures and the party and
    // scripts are made from. With the import step's products only the
    // module's own templates are read, and those that name an item the
    // module gives its own copy of; else every one the install lists.
    let started_templates = Instant::now();
    let imported = cache.and_then(AreaCache::imported);
    let own = |kind| source.own_names(kind);
    let creatures = match imported {
        Some(imported) => {
            let mut creatures = imported.templates.creatures.clone();
            let items: BTreeSet<String> = own(fmt_odyssey::ResType::UTI).into_iter().collect();
            let dressed = imported
                .templates
                .named_items
                .iter()
                .filter(|(_, named)| named.iter().any(|item| items.contains(item)))
                .map(|(name, _)| name.clone());
            let names: BTreeSet<String> = own(fmt_odyssey::ResType::UTC)
                .into_iter()
                .chain(dressed)
                .collect();
            for name in names {
                if let Some(facts) = sheets::creature_template(&mut tables, &name) {
                    creatures.insert(name, Arc::new(facts));
                }
            }
            creatures
        }
        None => sheets::creature_catalog(&mut tables, std::iter::empty()),
    };
    let templates_ms = started_templates.elapsed().as_secs_f64() * 1000.0;
    let sheets = sheets::fill(&mut tables, &mut data, &creatures);
    data.force.rooms = force_rooms(source, &ir.areas[area]);
    objects::encounters(&mut data, &ir.areas[area]);
    data.bags = sheets::bags(&mut tables, talk.as_deref());
    let changes = if overrides.encounters {
        encounters::built_in(&request.game, module).map_err(PlanError::Data)?
    } else {
        Vec::new()
    };
    let encounter = encounters::apply(&mut data, &changes, request.players);
    let read_ms = started.elapsed().as_secs_f64() * 1000.0 - templates_ms;

    progress(PLAN_READ);
    let exits = data
        .objects()
        .filter_map(|object| {
            let link = object.exit()?;
            Some((
                object.kind.name(),
                object.tag.clone(),
                link.module.clone(),
                link.tag.clone(),
            ))
        })
        .collect();
    let scripts = data.objects().map(|object| object.scripts.len()).sum();
    let bakes = cache.and_then(|cache| cache.bakes.as_ref());
    let voices = imported.and_then(|imported| imported.voices.as_ref());
    let area_ir = &ir.areas[area];
    // Collision/nav build and script/dialogue gathering touch disjoint state,
    // so run them side by side when either is cold.
    let opt = load_pace_opt_enabled();
    let ((built, cached, collision_ms), (placeables, minigame, library, script_ms), static_extras) =
        std::thread::scope(|scope| {
            let static_extras_handle =
                opt.then(|| scope.spawn(|| load_static_extras(source, bakes, &request.game)));
            let gathered_scripts = scope.spawn(|| {
                let started = Instant::now();
                // The placeable templates scripts may make: the module's own
                // (a party's backpack, Kashyyyk's lift basket); the install's
                // shared ones its scripts name join once the library says which.
                let placeables: BTreeMap<String, Arc<sim::module::ObjectData>> = source
                    .own_names(fmt_odyssey::ResType::UTP)
                    .into_iter()
                    .filter_map(|name| {
                        let facts = sheets::placeable_template(&mut tables, &name)?;
                        Some((name, Arc::new(facts)))
                    })
                    .collect();
                // Their hooks and conversations join the library as the
                // creatures' do; and the scripts the game's own screens run
                // (the galaxy map's travel), and the area's minigame's hooks.
                let minigame = area_ir.minigame.as_ref().map(|game| {
                    let per_player_hp = encounters::per_player_hp(&changes);
                    minigame::rules(source, game, per_player_hp)
                });
                let made = || creatures.iter().chain(placeables.iter());
                let hooked: Vec<String> = made()
                    .flat_map(|(_, facts)| &facts.scripts)
                    .map(|(_, script)| script.clone())
                    .chain(SCREEN_SCRIPTS.iter().map(|script| script.to_string()))
                    .chain(
                        minigame
                            .iter()
                            .flat_map(|rules| rules.scripts().map(str::to_string)),
                    )
                    .collect();
                let spoken: BTreeMap<String, String> = made()
                    .filter(|(_, facts)| !facts.conversation.is_empty())
                    .map(|(name, facts)| (name.clone(), facts.conversation.clone()))
                    .collect();
                // The conversations of the creature templates the module
                // carries in its own archives: a script may make any of them
                // under a name it puts together as it runs, which no string of
                // it holds whole (the Manaan pazaak tournament of K1 Restoration
                // makes "k1r_pazprelim_2" + "a").
                let carried: Vec<String> = source
                    .own_names(fmt_odyssey::ResType::UTC)
                    .into_iter()
                    .filter_map(|name| spoken.get(&name).cloned())
                    .collect();
                let gather = |hooked: Vec<String>| {
                    library::script_library(
                        source,
                        &data,
                        hooked,
                        (&spoken, &carried),
                        voices,
                        bakes.map(|bakes| (bakes, request)),
                    )
                };
                let mut library = gather(hooked.clone());
                // The install's shared placeable templates the gathered scripts
                // name (`CreateObject` takes a template its script holds) may
                // have hooks of their own: a Force power's aura that drains on
                // its heartbeat. When the library lacks one of those scripts,
                // it is gathered again with them.
                if let Some(first) = &library {
                    let missing: BTreeSet<String> = first
                        .strings
                        .iter()
                        .filter(|name| {
                            !placeables.contains_key(*name) && source.exists(name, ResType::UTP)
                        })
                        .filter_map(|name| sheets::placeable_template(&mut tables, name))
                        .flat_map(|facts| facts.scripts.into_iter().map(|(_, script)| script))
                        .filter(|script| {
                            !script.is_empty() && first.library.program(script).is_none()
                        })
                        .collect();
                    if !missing.is_empty() {
                        library = gather(hooked.into_iter().chain(missing).collect());
                    }
                }
                let script_ms = started.elapsed().as_secs_f64() * 1000.0;
                (placeables, minigame, library, script_ms)
            });

            let started = Instant::now();
            // This process's build, else the store's bake, else built (and kept).
            let area_result = (|| -> Result<(Area, bool), PlanError> {
                let (built, cached) = match cache.and_then(|cache| cache.get(request)) {
                    Some(built) => (built, true),
                    None => {
                        let (baked, place) =
                            cache.map_or((None, None), |cache| cache.baked(request));
                        let from_store = baked.is_some();
                        let built = match baked {
                            Some(baked) => baked,
                            None => build_area(source, request, area_ir, additions, progress)?,
                        };
                        if let Some(cache) = cache {
                            if !from_store {
                                cache.bake(place, &built);
                            }
                            cache.put(request, built.clone());
                        }
                        (built, from_store)
                    }
                };
                Ok((built, cached))
            })();
            let collision_ms = started.elapsed().as_secs_f64() * 1000.0;
            let scripts_out = gathered_scripts
                .join()
                .expect("the script library thread does not panic");
            let static_extras = static_extras_handle.map(|handle| {
                handle
                    .join()
                    .expect("the static extras thread does not panic")
            });
            let (built, cached) = area_result?;
            Ok::<_, PlanError>(((built, cached, collision_ms), scripts_out, static_extras))
        })?;
    progress(PLAN_BUILT);
    let brushes = built.collision.brush_count();

    // The creatures the party and scripts may make: their hooks' scripts
    // join the library (a companion's party AI).
    let started = Instant::now();
    let gathered_stored = library.as_ref().is_some_and(|library| library.stored);
    let library = library.map(
        |library::Library {
             library,
             strings: named,
             ..
         }| {
            let items = match imported {
                Some(imported) => {
                    let mine =
                        items::own_catalog(&mut tables, own(fmt_odyssey::ResType::UTI), module);
                    imported.templates.items.clone().with(mine)
                }
                None => items::catalog(
                    &mut tables,
                    (module, &data),
                    named.iter().map(String::as_str),
                ),
            };
            // The install's shared placeable templates its scripts name join
            // the module's own (`CreateObject` takes a template its script
            // holds); their hooks joined the library above.
            let shared: Vec<String> = named
                .iter()
                .filter(|name| !placeables.contains_key(*name) && source.exists(name, ResType::UTP))
                .cloned()
                .collect::<std::collections::BTreeSet<String>>()
                .into_iter()
                .collect();
            let mut placeables = placeables;
            for name in shared {
                if let Some(facts) = sheets::placeable_template(&mut tables, &name) {
                    placeables.insert(name, Arc::new(facts));
                }
            }
            // The waypoint and store templates scripts may make: the
            // module's own and the install's shared ones its scripts name
            // (TSLRCM's `tr_re_zb2` lies in the override folder; a mod's
            // merchant makes its store from a UTM in its module).
            let mut templates = |kind: ResType,
                                 read: fn(
                &mut sheets::Tables,
                &str,
            ) -> Option<sim::module::ObjectData>| {
                own(kind)
                    .into_iter()
                    .chain(
                        named
                            .iter()
                            .filter(|name| source.exists(name, kind))
                            .cloned(),
                    )
                    .collect::<std::collections::BTreeSet<String>>()
                    .into_iter()
                    .filter_map(|name| {
                        let facts = read(&mut tables, &name)?;
                        Some((name, Arc::new(facts)))
                    })
                    .collect::<BTreeMap<String, Arc<sim::module::ObjectData>>>()
            };
            let waypoints = templates(ResType::UTW, sheets::waypoint_template);
            let stores = templates(ResType::UTM, sheets::store_template);
            let decks = pazaak::decks(&mut tables, &items);
            let library = library
                .with_pazaak(decks)
                .with_items(items)
                .with_creatures(creatures)
                .with_placeables(placeables)
                .with_waypoints(waypoints)
                .with_stores(stores);
            let library = match static_extras {
                Some(extras) => library
                    .with_quests(extras.quests.clone())
                    .with_experience(extras.experience.clone())
                    .with_classes(extras.classes.clone())
                    .with_workshop(extras.workshop.clone()),
                None => library
                    .with_quests(journal::quests(source))
                    .with_experience(journal::experience(source))
                    .with_classes(classes::classes(source))
                    .with_workshop(workshop::workshop(source)),
            };
            match talk {
                Some(talk) => library.with_talk(talk),
                None => library,
            }
        },
    );
    let items_ms = templates_ms + started.elapsed().as_secs_f64() * 1000.0;
    let facts = Facts {
        counts: sim::counts(&data),
        exits,
        overridden,
        sheets,
        encounter,
        scripts,
        library: library.as_ref().map(|library| library.names().count()),
        script_ms,
        items: library.as_ref().map_or(0, |library| library.items().len()),
        creatures: library
            .as_ref()
            .map_or(0, |library| library.creature_count()),
        items_ms,
        brushes,
        read_ms,
        collision_ms,
        cached,
        gathered_stored,
        load_screen: load_screen(source, module, ir.areas[area].load_screen),
    };
    let mut level = Level::new(&request.module, built.collision, anims)
        .with_module(data)
        .with_nav(built.nav);
    if let Some(library) = library {
        level = level.with_scripts(library);
    }
    if let Some(rules) = minigame {
        level = level.with_minigame(rules);
    }
    // Every seat's player must be able to stand where the module is
    // entered: tried on a world of as many, before anything running is
    // touched.
    let config = WorldConfig {
        seed: 0,
        seats: request.seats,
        wanderers: 0,
        spawn: [0.0; 3],
        yaw: 0.0,
        sheet: sim::combat::Sheet::dev_soldier(),
        guests: sim::Guests::Avatars,
    };
    SimWorld::new(config, Level::arena())
        .and_then(|mut trial| trial.install(level.clone(), request.arrival.as_deref()))
        .map_err(PlanError::Arrival)?;
    Ok(Plan {
        request: request.clone(),
        ir,
        area,
        level,
        facts,
    })
}

/// How far a plan has got (0 to 1) when it has read the module's objects
/// and tables, built the area's collision, and built the navigation mesh.
/// An area that needs no building skips the last two. The shares follow
/// what each step costs on a first visit, so the loading screen's bar
/// does not wait long between two of them.
const PLAN_READ: f32 = 0.05;
const PLAN_COLLISION: f32 = 0.5;
const PLAN_NAV: f32 = 0.7;
/// How far it has got once the area is built and kept.
const PLAN_BUILT: f32 = 0.9;

/// An area's collision (with the module's built-in clip and any Studio
/// [`AreaAdditions`]) and its navigation mesh.
fn build_area(
    source: &dyn Source,
    request: &Request,
    area: &AreaIr,
    additions: Option<&AreaAdditions>,
    progress: &dyn Fn(f32),
) -> Result<Area, PlanError> {
    let clip = collision_odyssey::built_in_clip(&request.game, &request.module)
        .map_err(PlanError::Data)?;
    let clip = area_additions::apply_clip(clip, additions);
    let surfaces = collision_odyssey::Surfaces::read(source).ok_or(PlanError::NoSurfaces)?;
    let loader = collision_odyssey::Loader { source };
    let built = collision_odyssey::build_area(
        &loader,
        area,
        &surfaces,
        clip.as_ref(),
        &request.collision.options(),
    );
    progress(PLAN_COLLISION);
    let walkable = area_additions::edit_nav_faces(built.nav_faces(), additions);
    let mut nav = collision::nav::NavMesh::build_with_walk_radius(
        &walkable,
        sim::walk::CLEARANCE * collision::UNIT,
        rules::walking::walkmesh::RADIUS_M,
    );
    progress(PLAN_NAV);
    nav.mark(&built.level);
    nav.compute_clearance(&|idx| {
        area.instances
            .get(idx as usize)
            .is_some_and(|inst| inst.kind == asset_odyssey::module::Kind::Placeable)
    });
    nav.add_obstacles(&built.unwalkable_faces(&surfaces));
    area_additions::apply_nav_links(&mut nav, &built.level, additions);
    Ok(Area {
        collision: Arc::new(built.level),
        nav: Arc::new(nav),
    })
}

/// TSL's rooms with their Force ratings (`sim::module::ForceRoom`), where
/// any room of `area` has one: each room in the area's order up to the
/// last rated, its walkable floor seen from above. None elsewhere (every
/// K1 area, most of TSL's).
fn force_rooms(source: &dyn Source, area: &AreaIr) -> Vec<sim::module::ForceRoom> {
    let Some(last) = area.rooms.iter().rposition(|room| room.force_rating != 0) else {
        return Vec::new();
    };
    let Some(surfaces) = collision_odyssey::Surfaces::read(source) else {
        return Vec::new();
    };
    let loader = collision_odyssey::Loader { source };
    let floors = collision_odyssey::room_floors(&loader, area, &surfaces);
    area.rooms[..=last]
        .iter()
        .zip(floors)
        .map(|(room, faces)| {
            let faces = faces
                .iter()
                .map(|face| face.map(|corner| [corner[0], corner[1]]))
                .collect();
            sim::module::ForceRoom::new(room.force_rating, faces)
        })
        .collect()
}

/// reone shows `load_<module>`; a module without one gets its area's row of
/// `loadscreens.2da` (`BmpResRef`), as the game's own table names it.
fn load_screen(source: &dyn Source, module: &str, row: Option<u32>) -> Option<String> {
    let tpc = fmt_odyssey::ResType::TPC;
    let own = format!("load_{module}");
    if source.exists(&own, tpc) {
        return Some(own);
    }
    let table = source.read("loadscreens", fmt_odyssey::ResType::TWO_DA)?;
    let table = fmt_odyssey::twoda::TwoDa::parse(&table).ok()?;
    let column = table.column("bmpresref")?;
    table.named(row.unwrap_or(0) as usize, column)
}

impl Plan {
    /// The install's commit: `world` moves into the module in one call (it
    /// is unchanged on an error), and the announcement says what happened.
    pub fn commit(&self, world: &mut SimWorld) -> Result<Announcement, InstallError> {
        let after = world.install(self.level.clone(), self.request.arrival.as_deref())?;
        Ok(
            Announcement::new(&self.level, self.request.arrival.as_deref(), &after)
                .expect("a plan's level has its module"),
        )
    }

    /// Whether this plan (made here from `announcement`) is the host's.
    pub fn check(&self, announcement: &Announcement) -> Result<(), Mismatch> {
        announcement.check(&self.level)
    }
}
