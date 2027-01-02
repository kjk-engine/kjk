//! The creatures made in play, drawn as a module's own are: those
//! `SpawnAvailableNPC` and `CreateObject` make, and the party's companions
//! carried into the next module (docs/WORLD-STATE.md, "Made in play"). One
//! is a creature instance play made (`Instances::made_from`: the module's
//! own came with its scene), of the template it was made from.
//!
//! The first presented snapshot that has one starts loading it off the
//! frame, on the task pool, as `viewer::module_scene` loads a module's
//! creature (`CreatureLoad::place`: its look, body, head, weapons and
//! clips, and their textures). A later frame finds the load done and spawns
//! it under the scene's root. Its models and view join the scene
//! (`ActiveScenes`, whose primary scene is updated in place without bumping
//! `PrimarySceneRev` so the scene is not spawned again), so
//! the views find it as they find a module's creature (`cast`, `combat_fx`,
//! a speaker's head in `dialogue_view`); its weapons go to `play_view`
//! (`Made::arrived`) to be held. When the snapshot no longer draws it
//! (destroyed and done departing, `sim::Departing`, or left in the module
//! the party left), its view leaves the
//! scene and `play_view` forgets its character and despawns its models
//! (`Made::left`); one still loading is dropped.
//!
//! A made placeable (`CreateObject`'s: a party's backpack) is drawn the
//! same way, simpler: its template's model (`placeables.2da` by its
//! appearance; the dead's remains by their `bodybag.2da` row's,
//! `sim::remains`) where it was made, turned to its facing
//! (`Spawned::yaw`); when the snapshot no longer draws it, its models leave
//! the scene and are despawned here.
//!
//! An item lying on the area's floor (`CreateItemOnFloor`: the snapshot's
//! `Goods::floor`) is drawn the same way: its base item's model at its
//! `ModelVariation` where it lies, turned as `rotateonground` lays it
//! (`asset_odyssey::item::ground_turn`), then to its facing; taken or
//! destroyed, it leaves.
//!
//! A trap whose dome the party sees (`sim::snapshot::trap::PARTY_SEES`: a
//! hostile trap the party detected, and every mine the party laid, on the
//! floor or on a lock) is drawn the same way: its `traps.2da` row's model
//! at the trap's middle, posed as its `detect` clip ends (`viewer::held`:
//! the dome over its trigger raised). KOTOR 2 plays that one clip for both
//! kinds, so the party's own mine has the same dome as a hostile one. The
//! model keys the dome's self-illumination red in `detect`, and blue only
//! in `deactivate`, the clip of a mine disarmed or recovered. The dome's
//! texture is added to what is behind it, and the dome is lit
//! (`material::OdysseyMaterial::mine_dome`, set on every self-lit mesh of
//! a mine once it stands: `light_mines`). The stealth field's
//! texture (`VFX_DUR_STEALTH_FIELD`'s glow, `script_fx::lasting_glow`) is
//! read here once for the stealth shell (`stealth_view`).
//!
//! A character wearing a disguise (an item's Disguise property: its
//! sheet's `Gear::disguise`, an `appearance.2da` row) is drawn as that
//! appearance while it wears it; a creature (a companion, any other) whose
//! body armour is no longer what its template put on it is drawn dressed
//! again, as KOTOR rebuilds a creature's body when its armour changes
//! (`guise`; the players' own bodies are `wardrobe`'s). The row's body (by
//! the item in its body slot, as a template's look is dressed) is read off
//! the frame as a made
//! creature's is (`CreatureLoad::place_appearance`), spawned hidden under
//! the scene's root, and the cast draws its wearer in it until it takes the
//! item off (`cast::Cast::disguise`). Each wearer's body is kept for the
//! scene, so putting it on again is a swap; a character the snapshot no
//! longer has takes its disguises' bodies with it.
//!
//! The creatures that play may make in a module are foreseen behind its
//! loading screen (`Forecast`). On a module whose pipelines the render host
//! has not predicted before, each creature template that the module's
//! encounters, scripts and conversations name, and each one it carries, is
//! read off the frame as a made creature is, one at a time. The creature
//! read is spawned out of sight under a `Foreseen` entity. The render host
//! warms the pipelines its meshes draw with and despawns it, so that a
//! creature made later in play finds its pipelines compiled.
//!
//! Cheap per frame: a made creature is loaded once, off the frame (a
//! companion carried into a new module, its archives opened for it, takes
//! up to half a second from a cold disk), and only spawned in one. What
//! loading reads stays for the scene (the module's resolver, opened once;
//! the looks, models and clips, `CreatureLoad`), so another of the same
//! template reads only its textures again.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use asset_odyssey::texture::TextureIr;
use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use console::{DumpDue, DumpFacts};
use sim::inventory::Lying;
use sim::module::ObjectKind;
use sim::{EntityState, Instances, Kind, SimId, Snapshot, Spawned};
use vfs::Game;
use vfs::resolver::Resolver;

use crate::active_scenes::{HiddenScene, RenderCell};
use crate::area_data::AreaData;
use crate::behind::Expected;
use crate::left_scenes::Left;
use crate::lifecycle::Installer;
use crate::model_spawn::{Batch, ModelsParam, RenderHub, SpawnModels};
use crate::scene::{ActiveScenes, LiveBlades, SceneRoot};
use crate::sim_host::{PresentedSnapshot, SceneSwap};
use crate::viewer::{self, BladeSpec, CreatureLoad, CreatureView, LoadedScene, Placed};
use crate::weapons::{self, Armed, Arms, Sabers};

/// What made creatures are loaded with.
pub struct Setup {
    /// The install's modules, the templates and models come from (`None`:
    /// a stage without one draws none).
    pub installer: Option<Arc<Installer>>,
    /// The JA sabers their lightsabers' blades take after, and the
    /// blades' shaders' textures (every colour's, as the armory's).
    pub sabers: Sabers,
    pub blade_textures: BTreeMap<String, TextureIr>,
}

/// A made creature come into the scene: its weapons, spawned, for its
/// character to hold when it is drawn.
pub struct Arrival {
    pub index: u32,
    pub id: SimId,
    pub arms: [Option<Armed>; 2],
}

/// A made creature gone: its character, and its body's root (its head and
/// weapons hang under it).
pub struct Departure {
    pub index: u32,
    pub id: SimId,
    pub root: Entity,
}

/// The creatures that play may make in the module just entered
/// (`session::Facts::made`). These are the creature templates that its
/// encounters make, that its scripts and conversations name, and that it
/// carries itself. The render host asks for them (`wanted`) unless it has
/// predicted the module's pairs on an earlier visit. The creatures are then
/// read off the frame one at a time, so that the reads never take more than
/// one of the task pool's threads from the pipeline compiles. Each creature
/// read is spawned out of sight under a `Foreseen` entity (`foresee`). The
/// render host takes the pairs its meshes draw with, warms them, and
/// despawns it (`warmup`).
///
/// A read starts while the loading screen is up. During play, a read starts
/// only while the render host allows it (`in_play`) and no creature of the
/// scene is being loaded, so the reads never hold up a real creature's load
/// for more than the one read under way. The render host notes how many
/// templates were read after each read, and a later visit goes on from
/// there (`start_at`).
#[derive(Resource, Default)]
pub struct Forecast {
    /// The module the templates are for, in lower case.
    pub module: String,
    pub templates: Vec<String>,
    /// Set by the render host when it wants the creatures read.
    pub wanted: bool,
    /// Whether the render host has looked up this forecast in its store
    /// yet, which sets `wanted`. Every forecast starts with this false, so
    /// the render host looks up each one that is set, also one that is set
    /// over an earlier one. Bevy's `is_added` cannot tell this, because a
    /// resource inserted over one of the same type keeps the old one's
    /// added tick.
    pub checked: bool,
    /// Set by the render host each frame: whether a read may start during
    /// play. It may not on macOS, nor while a fight goes on, the window is
    /// minimized, the graphics card is busy or the memory has no room.
    pub in_play: bool,
    /// How many of `templates` the render host has noted in its store as
    /// read.
    pub noted: usize,
    /// How many `Foreseen` entities the render host has taken the pairs of
    /// and despawned.
    pub taken: usize,
    /// How many of `templates` have been read or refused.
    read: usize,
    /// How many `Foreseen` entities have been spawned.
    spawned: usize,
    /// The read under way.
    reading: Option<Task<Result<Ready, String>>>,
}

impl Forecast {
    /// The creatures that play may make in `module`, not asked for yet.
    pub fn new(module: &str, templates: Vec<String>) -> Forecast {
        Forecast {
            module: module.to_ascii_lowercase(),
            templates,
            ..Forecast::default()
        }
    }

    /// Starts the reads at template `read`, as far as an earlier visit
    /// read them.
    pub fn start_at(&mut self, read: usize) {
        self.read = read.min(self.templates.len());
    }

    /// How many of `templates` have been read or refused.
    pub fn read(&self) -> usize {
        self.read
    }

    /// Whether no read is under way and the render host has taken every
    /// creature read, so that the pairs of the first `read` templates are
    /// remembered.
    pub fn settled(&self) -> bool {
        self.reading.is_none() && self.taken >= self.spawned
    }
}

/// The hidden entity that a foreseen creature (`Forecast`) is spawned
/// under, the module it was foreseen for, and how many frames it has stood
/// (`warmup`).
#[derive(Component, Default)]
pub struct Foreseen {
    pub frames: u32,
    /// `Forecast::module` of the forecast that read it.
    pub module: String,
}

/// What a disguised character's body is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Guise {
    /// The `appearance.2da` row its disguise makes it.
    pub appearance: u16,
    /// The item in its body slot (a row of model type `B` dresses its body
    /// by it).
    pub armour: Option<String>,
    /// Whether that item, or an empty slot, is what its template made it
    /// with (`creature::Dressing`).
    pub dressing: asset_odyssey::creature::Dressing,
    /// The head a script gave it (a `heads.2da` row; else the row's own).
    pub head: Option<u8>,
    /// The item in its head slot, drawn on its head unless hidden.
    pub headgear: Option<String>,
    /// The alignment it is dressed for (`alignment_look`).
    pub aligned: asset_odyssey::creature::Aligned,
}

#[derive(Clone, Copy)]
struct Worn<'s> {
    appearance: u16,
    armour: Option<&'s str>,
    dressing: asset_odyssey::creature::Dressing,
    head: Option<u8>,
    headgear: Option<&'s str>,
    aligned: asset_odyssey::creature::Aligned,
}

impl Worn<'_> {
    fn is(&self, guise: &Guise) -> bool {
        self.appearance == guise.appearance
            && same_item(self.armour, guise.armour.as_deref())
            && self.dressing == guise.dressing
            && self.head == guise.head
            && same_item(self.headgear, guise.headgear.as_deref())
            && self.aligned == guise.aligned
    }

    fn guise(&self) -> Guise {
        Guise {
            appearance: self.appearance,
            armour: self.armour.map(str::to_ascii_lowercase),
            dressing: self.dressing,
            head: self.head,
            headgear: self.headgear.map(str::to_ascii_lowercase),
            aligned: self.aligned,
        }
    }
}

fn same_item(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (a, b) => a.is_none() && b.is_none(),
    }
}

/// A disguise's body the scene has: its root and models, and how the views
/// animate it.
struct Guised {
    root: Entity,
    models: Range<usize>,
    view: CreatureView,
}

/// A made creature the scene has: its template, its character as last
/// seen, and its models (`None` when it could not be loaded: it is not
/// tried again).
struct Drawn {
    template: String,
    id: SimId,
    models: Option<(Entity, Range<usize>)>,
}

/// A module made creatures are read from: its resolver (opened by the
/// first load that needs it, the other loads not waiting on the map) and
/// what they read so far.
#[derive(Default)]
struct Module {
    resolver: OnceLock<Result<Resolver, String>>,
    load: Mutex<CreatureLoad>,
}

/// The modules opened for the scene's made creatures, by name (shared with
/// the loads' threads).
type Modules = Arc<Mutex<BTreeMap<String, Arc<Module>>>>;

/// A model that is being read.
type ReadProp = Task<Result<Prop, String>>;

/// A made creature read and readied off the frame: its models (their
/// indices, the view's and the hooks', count among themselves), how the
/// views animate it, its weapons and their blades, its textures.
struct Ready {
    models: Vec<Placed>,
    view: CreatureView,
    arms: Arms,
    blades: Vec<BladeSpec>,
    textures: BTreeMap<String, TextureIr>,
    notes: Vec<String>,
    ms: f64,
}

/// A made placeable read off the frame: its model placed and turned, its
/// textures, and what its own clips and emitters do (`own_fx`; its model
/// then the scene's model it is, filled as it is spawned).
struct Prop {
    models: Vec<Placed>,
    textures: BTreeMap<String, TextureIr>,
    own: Option<viewer::OwnFx>,
}

/// A made placeable the scene has: its template, and its model's root and
/// indices (`None`: not drawn; not tried again).
struct PropLoading {
    template: String,
    yaw: f32,
    task: ReadProp,
}

struct PropDrawn {
    template: String,
    yaw: f32,
    models: Option<(Entity, Range<usize>)>,
}

/// A made creature being loaded: of which template, since which tick and
/// when.
struct Loading {
    template: String,
    tick: u64,
    since: Instant,
    task: Task<Result<Ready, String>>,
}

/// What is made in play for one scene.
#[derive(Default)]
pub struct InScene {
    modules: Modules,
    /// By object index: those loading, those the scene has.
    loading: BTreeMap<u32, Loading>,
    drawn: BTreeMap<u32, Drawn>,
    /// Made placeables, by object index: loading (with their template and
    /// initial bearing), and those the scene has.
    props_loading: BTreeMap<u32, PropLoading>,
    props: BTreeMap<u32, PropDrawn>,
    /// Detected traps' models, by object index: loading (with their model's
    /// name and tint), and those the scene has.
    mines_loading: BTreeMap<u32, (String, ReadProp)>,
    mines: BTreeMap<u32, PropDrawn>,
    /// Items lying on the floor, by item id, each with its place: loading
    /// (with their template), and those the scene has.
    floor_loading: BTreeMap<u32, (String, Lying, ReadProp)>,
    floor: BTreeMap<u32, (Lying, PropDrawn)>,
    /// Disguises, by character: the guise each wears in the presented
    /// snapshot, the bodies loading (with their guise), and those the scene
    /// has by character and guise (`None`: not drawn; not tried again).
    worn: BTreeMap<SimId, Guise>,
    guises_loading: BTreeMap<SimId, (Guise, Task<Result<Ready, String>>)>,
    guises: BTreeMap<(SimId, Guise), Option<Guised>>,
    /// For `play_view`, since its last frame.
    pub arrived: Vec<Arrival>,
    pub left: Vec<Departure>,
}

#[derive(Resource)]
pub struct Made {
    setup: Setup,
    /// The scene swap the drawn creatures belong to.
    generation: u32,
    /// The modules the session has been in, the latest last: a companion
    /// carried on from one whose own template it is (a module's creatures
    /// are in its archives only) is read from there.
    visited: Vec<String>,
    /// For the scene that is shown.
    pub here: InScene,
    /// For the hidden scenes that the player left.
    elsewhere: Left<InScene>,
    present: Vec<(u32, (&'static EntityState, &'static str))>,
    wearing: Vec<SimId>,
    /// The shown level and those behind its doorways, while it has any. Whoever is
    /// seen there has a template of their own level.
    nearby: Vec<sim::Level>,
    /// The mods' files for the scene's area. The loads prepare the
    /// replacements that they hold (`viewer::drawn_textures`).
    area_data: Arc<AreaData>,
    /// The stealth field's texture and its flip-book's frames and rate,
    /// once read (`stealth_view`'s fallback look).
    pub stealth_field: Option<(TextureIr, crate::scene::Frames)>,
    stealth_loading: Option<Task<Option<TextureIr>>>,
    /// KOTOR 2's hologram filter texture (`HOLOGRAM_FILTER`), once read;
    /// none in a game without it.
    pub hologram_filter: Option<Handle<Image>>,
    hologram_loading: Option<Task<Option<TextureIr>>>,
    hologram_tried: bool,
    loads: usize,
    /// Milliseconds, the last load's: reading it (off the frame) and
    /// spawning it (in one).
    last_ms: f64,
    last_spawn_ms: f64,
    notes: Vec<String>,
}

/// The template of creature `index` when play made it.
pub fn template(objects: &Instances, index: u32) -> Option<&str> {
    let made = objects.made_from(index)?;
    (made.kind == ObjectKind::Creature).then_some(made.template.as_str())
}

impl Made {
    pub fn new(setup: Setup) -> Made {
        Made {
            setup,
            generation: 0,
            visited: Vec::new(),
            here: InScene::default(),
            elsewhere: Left::default(),
            present: Vec::new(),
            wearing: Vec::new(),
            nearby: Vec::new(),
            area_data: Arc::default(),
            stealth_field: None,
            stealth_loading: None,
            hologram_filter: None,
            hologram_loading: None,
            hologram_tried: false,
            loads: 0,
            last_ms: 0.0,
            last_spawn_ms: 0.0,
            notes: Vec::new(),
        }
    }

    /// Made placeable `index`'s model root, once it is spawned.
    pub fn prop_root(&self, index: u32) -> Option<Entity> {
        Some(self.here.props.get(&index)?.models.as_ref()?.0)
    }

    /// The same for the hidden scene of `cell`.
    pub fn prop_root_in(&self, cell: RenderCell, index: u32) -> Option<Entity> {
        let its = self.elsewhere.get(cell)?;
        Some(its.props.get(&index)?.models.as_ref()?.0)
    }

    /// Whether creature `index` is one made in play (loading or drawn):
    /// its leaving is this module's own.
    pub fn makes(&self, index: u32) -> bool {
        self.here.loading.contains_key(&index) || self.here.drawn.contains_key(&index)
    }

    /// The body character `id` is drawn in while it wears a disguise, once
    /// the scene has it: how the views animate it (its models the scene's).
    pub fn disguise(&self, id: SimId) -> Option<&CreatureView> {
        let guise = self.here.worn.get(&id)?.clone();
        Some(&self.here.guises.get(&(id, guise))?.as_ref()?.view)
    }

    /// Starts reading creature `index` (`entity`, made from `template`) on
    /// the task pool, from the scene's module (`level`'s) when it has the
    /// template, else the latest one before that has it (each one's
    /// resolver opened the first time it is asked). When none of them has
    /// it, the creature is drawn from what the party table keeps of it
    /// (`viewer::Kept`). That happens to a companion whose template is
    /// another module's own after a save is loaded, because the session has
    /// not been in that module.
    fn load(
        &self,
        (index, entity, template): (u32, &EntityState, &str),
        level: &sim::Level,
    ) -> Task<Result<Ready, String>> {
        // Where it stands and faces (game space, metres; the view places
        // it every frame from then on).
        let at = entity.player.map_or(([0.0; 3], 0.0), |player| {
            let soles = crate::cast::soles(player.origin).to_array();
            (soles, player.view[1].to_radians())
        });
        let kept = std::iter::once(level)
            .chain(&self.nearby)
            .find_map(|level| level.template(ObjectKind::Creature, template))
            .and_then(|facts| viewer::Kept::of(&facts));
        let installer = self.setup.installer.clone();
        let (has, template) = (template.to_string(), template.to_string());
        self.read(
            level,
            template.clone(),
            move |load, resolver| load.has(resolver, &has),
            move |load, source, models| match kept {
                Some(kept) if !load.has(source.0, &template) => {
                    let owners = kept
                        .items()
                        .map(|item| owner_of(installer.as_deref(), item));
                    let owners = owners.each_ref().map(Option::as_ref);
                    load.place_kept(source, (index, &template, &kept), owners, at, models)
                }
                _ => load.place(source, (index, &template), at, models),
            },
        )
    }

    /// Starts reading the body of `guise` on the task pool, from the
    /// scene's module (`appearance.2da` and the models are the game's).
    fn load_guise(&self, guise: Guise, level: &sim::Level) -> Task<Result<Ready, String>> {
        let installer = self.setup.installer.clone();
        self.read(
            level,
            format!("appearance {}", guise.appearance),
            |_, _| true,
            move |load, source, models| {
                // A module's own armour and headgear are read from that
                // module.
                let owners = (
                    owner_of(installer.as_deref(), guise.armour.as_deref()),
                    owner_of(installer.as_deref(), guise.headgear.as_deref()),
                );
                let at = ([0.0; 3], 0.0);
                let body = (
                    u32::from(guise.appearance),
                    (guise.armour.as_deref(), guise.dressing),
                    guise.head,
                    guise.headgear.as_deref(),
                );
                let owners = (owners.0.as_ref(), owners.1.as_ref());
                load.place_appearance(source.0, body, owners, guise.aligned, at, models)
            },
        )
    }

    /// Starts reading creature `name` on the task pool, from the first of
    /// the scene's module and those before it that `has` it, as `place`
    /// places it there: its models, weapons, their blades and textures.
    fn read(
        &self,
        level: &sim::Level,
        name: String,
        has: impl Fn(&mut CreatureLoad, &Resolver) -> bool + Send + 'static,
        place: impl FnOnce(
            &mut CreatureLoad,
            (&Resolver, Game),
            &mut Vec<Placed>,
        ) -> Result<Option<CreatureView>, String>
        + Send
        + 'static,
    ) -> Task<Result<Ready, String>> {
        let installer = self.setup.installer.clone();
        let modules = self.here.modules.clone();
        let sabers = self.setup.sabers.clone();
        let blade_textures = self.setup.blade_textures.clone();
        let names = self.names(level);
        let area_data = Arc::clone(&self.area_data);
        AsyncComputeTaskPool::get().spawn(async move {
            let started = Instant::now();
            let installer = installer.ok_or("no install to make creatures from")?;
            let module = module_with(&installer, &modules, &names, |module, resolver| {
                let mut load = module.load.lock().map_err(|_| "a module's load lock")?;
                Ok(has(&mut load, resolver))
            })?;
            let resolver = module
                .resolver
                .get()
                .ok_or("no resolver")?
                .as_ref()
                .map_err(Clone::clone)?;
            let mut models = Vec::new();
            let view = {
                let mut load = module.load.lock().map_err(|_| "a module's load lock")?;
                let noted = load.noted();
                place(&mut load, (resolver, installer.game), &mut models)?
                    .ok_or_else(|| format!("{name}: {}", load.why_not_drawn(noted)))?
            };
            let (mut blades, mut notes) = (Vec::new(), Vec::new());
            let arms = weapons::arm(
                &mut models,
                &mut blades,
                view.weapons,
                view.weapon_sabers,
                &sabers,
                &mut notes,
            );
            let (mut textures, missing) = viewer::drawn_textures(resolver, &area_data, &models);
            if !blades.is_empty() {
                textures.extend(blade_textures);
            }
            if let Some(fx) = &view.fx {
                crate::model_fx::add_textures(resolver, (&fx.fx, &fx.chunks), &mut textures);
            }
            notes.extend(
                missing
                    .iter()
                    .map(|texture| format!("{name}: no texture {texture}")),
            );
            Ok(Ready {
                models,
                view,
                arms,
                blades,
                textures,
                notes,
                ms: started.elapsed().as_secs_f64() * 1000.0,
            })
        })
    }

    /// Starts reading placeable `template`, object `index`, made at `at`
    /// (game space, metres) facing `yaw` (degrees), on the task pool, from
    /// the first of the scene's module and those before it that has its
    /// template (any, for remains: their appearance is their bag row's).
    fn load_prop(
        &self,
        (index, template, at, yaw): (u32, &str, [f32; 3], f32),
        level: &sim::Level,
    ) -> ReadProp {
        let installer = self.setup.installer.clone();
        let modules = self.here.modules.clone();
        let names = self.names(level);
        let template = template.to_string();
        let bag = level
            .module()
            .and_then(|module| sim::remains::bag_of(module, &template))
            .map(|row| row.placeable());
        let area_data = Arc::clone(&self.area_data);
        AsyncComputeTaskPool::get().spawn(async move {
            let installer = installer.ok_or("no install to make placeables from")?;
            let module = module_with(&installer, &modules, &names, |_, resolver| {
                Ok(bag.is_some()
                    || resolver
                        .find(&template, fmt_odyssey::ResType::UTP)
                        .is_some())
            })?;
            let resolver = module
                .resolver
                .get()
                .ok_or("no resolver")?
                .as_ref()
                .map_err(Clone::clone)?;
            let (model, placed) = match bag {
                Some(appearance) => (
                    appearance_model(resolver, usize::from(appearance))?,
                    sim::look::DEFAULT,
                ),
                None => prop_model(resolver, &template)?,
            };
            let parsed = viewer::parsed_arc(resolver, &model)?
                .ok_or(format!("{template}: no model {model}"))?;
            let ir = asset_odyssey::model::ModelIr::from_model(&parsed);
            let own = viewer::placeable_fx(
                (&mut BTreeMap::new(), resolver),
                &model,
                &parsed,
                &ir,
                (index, placed),
            );
            let models = vec![Placed {
                facing: yaw.to_radians(),
                ..Placed::at(ir, at)
            }];
            let (mut textures, _) = viewer::drawn_textures(resolver, &area_data, &models);
            if let Some(own) = &own {
                crate::model_fx::add_textures(resolver, (&own.fx, &own.chunks), &mut textures);
            }
            Ok(Prop {
                models,
                textures,
                own,
            })
        })
    }

    /// Starts reading a detected trap's model `model`, placed at `at`
    /// (game space, metres) and posed as its `detect` clip ends, on the
    /// task pool, from the first of the scene's module and those before it
    /// that has it.
    fn load_mine(&self, (model, at): (&str, [f32; 3]), level: &sim::Level) -> ReadProp {
        let installer = self.setup.installer.clone();
        let modules = self.here.modules.clone();
        let names = self.names(level);
        let model = model.to_string();
        let area_data = Arc::clone(&self.area_data);
        AsyncComputeTaskPool::get().spawn(async move {
            let installer = installer.ok_or("no install to draw mines from")?;
            let module = module_with(&installer, &modules, &names, |_, resolver| {
                Ok(resolver.find(&model, fmt_odyssey::ResType::MDL).is_some())
            })?;
            let resolver = module
                .resolver
                .get()
                .ok_or("no resolver")?
                .as_ref()
                .map_err(Clone::clone)?;
            let mut parsed =
                viewer::parsed(resolver, &model)?.ok_or(format!("no model {model}"))?;
            viewer::held(&mut parsed, "detect");
            let ir = asset_odyssey::model::ModelIr::from_model(&parsed);
            let models = vec![Placed::at(ir, at)];
            let (textures, _) = viewer::drawn_textures(resolver, &area_data, &models);
            Ok(Prop {
                models,
                textures,
                own: None,
            })
        })
    }

    /// Starts reading item `template` lying on the floor as `lying` says
    /// (game space, metres; its facing in degrees) on the task pool, from the
    /// first of the scene's module and those before it that has its
    /// template: its model (`floor_model`) turned as its base item lies
    /// (`item::ground_turn`), then to its facing.
    fn load_floor_item(&self, (template, lying): (&str, Lying), level: &sim::Level) -> ReadProp {
        let installer = self.setup.installer.clone();
        let modules = self.here.modules.clone();
        let names = self.names(level);
        let template = template.to_string();
        let area_data = Arc::clone(&self.area_data);
        AsyncComputeTaskPool::get().spawn(async move {
            let installer = installer.ok_or("no install to draw items from")?;
            let module = module_with(&installer, &modules, &names, |_, resolver| {
                Ok(resolver
                    .find(fmt_odyssey::resref_of(&template), fmt_odyssey::ResType::UTI)
                    .is_some())
            })?;
            let resolver = module
                .resolver
                .get()
                .ok_or("no resolver")?
                .as_ref()
                .map_err(Clone::clone)?;
            let (model, turn) =
                asset_odyssey::creature::floor_model(&viewer::ResolverSource(resolver), &template)
                    .ok_or(format!("{template}: no item model"))?;
            let parsed =
                viewer::parsed(resolver, &model)?.ok_or(format!("{template}: no model {model}"))?;
            let mut ir = asset_odyssey::model::ModelIr::from_model(&parsed);
            strip_floor_saber_planes(&mut ir);
            let models = vec![Placed {
                facing: lying.yaw.to_radians(),
                attach: Some(asset_odyssey::item::ground_turn(turn)),
                ..Placed::at(ir, lying.at)
            }];
            let (textures, _) = viewer::drawn_textures(resolver, &area_data, &models);
            Ok(Prop {
                models,
                textures,
                own: None,
            })
        })
    }

    /// Starts reading the stealth field's texture, once.
    fn load_stealth_texture(&mut self, level: &sim::Level) {
        if self.stealth_field.is_some() || self.stealth_loading.is_some() {
            return;
        }
        let Some(installer) = self.setup.installer.clone() else {
            return;
        };
        let modules = self.here.modules.clone();
        let names = self.names(level);
        self.stealth_loading = Some(AsyncComputeTaskPool::get().spawn(async move {
            let module = module_with(&installer, &modules, &names, |_, _| Ok(true)).ok()?;
            let resolver = module.resolver.get()?.as_ref().ok()?;
            let glow = crate::script_fx::lasting_glow(resolver, VFX_DUR_STEALTH_FIELD)?;
            viewer::texture(resolver, &glow)
        }));
    }

    /// Starts reading the hologram filter texture once a KOTOR 2 level runs.
    fn load_hologram_filter(&mut self, level: &sim::Level) {
        if self.hologram_tried || level.game() != sim::combat::passive::Game::Tsl {
            return;
        }
        let Some(installer) = self.setup.installer.clone() else {
            return;
        };
        self.hologram_tried = true;
        let modules = self.here.modules.clone();
        let names = self.names(level);
        self.hologram_loading = Some(AsyncComputeTaskPool::get().spawn(async move {
            let module = module_with(&installer, &modules, &names, |_, _| Ok(true)).ok()?;
            let resolver = module.resolver.get()?.as_ref().ok()?;
            viewer::texture(resolver, HOLOGRAM_FILTER)
        }));
    }

    fn names(&self, level: &sim::Level) -> Vec<String> {
        names(level, &self.visited, &self.nearby)
    }

    /// Placeable `prop`, read, into `scene` and spawned under `root`: its
    /// model's root and its models' indices. Its meshes whose diffuse moves
    /// (UVs that scroll, flip-books) join the scene's (`animated`), its own
    /// clips and emitters the scene's `own_fx`. `hidden` is the scene's cell when
    /// it is not the shown one.
    fn spawn_prop(
        prop: Prop,
        (scene, root, hidden): (&mut LoadedScene, Entity, Option<RenderCell>),
        (models, commands): (&mut dyn SpawnModels, &mut Commands),
    ) -> (Entity, Range<usize>) {
        let first = scene.models.len();
        scene.models.extend(prop.models);
        if let Some(own) = prop.own {
            scene.own_fx.push(viewer::OwnFx {
                model: first,
                ..own
            });
        }
        let mut spawner = models.spawner(
            (&prop.textures, Some(&scene.images)),
            scene.area_light(),
            Batch {
                hidden,
                ..Batch::default()
            },
        );
        let (mut roots, mut nodes) = (Vec::new(), Vec::new());
        for (n, placed) in scene.models[first..].iter().enumerate() {
            // It lies on the sand as it is drawn (`sand_rise`).
            let [x, y, z] = placed.offset;
            let rise = (scene.ground.as_ref()).map_or(0.0, |g| g.rise(Vec2::new(x, y)));
            let raised = (rise > 0.0).then(|| viewer::Placed {
                offset: [x, y, z + rise],
                ..placed.clone()
            });
            let placed = raised.as_ref().unwrap_or(placed);
            let (model, its) = spawner.placed(
                commands,
                (placed, first + n, !scene.lit),
                (root, &nodes, first),
            );
            roots.push(model);
            nodes.push(its);
        }
        spawner.animate();
        drop(spawner);
        scene.retain_runtime_textures(prop.textures);
        (roots[0], first..scene.models.len())
    }

    /// Placeable `index` is gone: its models leave `scene` and are
    /// despawned.
    fn depart_prop(&mut self, index: u32, scene: &mut LoadedScene, commands: &mut Commands) {
        leave(self.here.props.remove(&index), scene, commands);
    }

    /// Creature `index` (`entity`), read (`ready`), into `scene` and
    /// spawned under `root`: its body's root and its models' indices, its
    /// weapons handed on (`arrived`).
    fn spawn(
        &mut self,
        (index, entity, mut ready): (u32, &EntityState, Ready),
        (scene, root, hidden): (&mut LoadedScene, Entity, Option<RenderCell>),
        (lives, models, commands): (&mut LiveBlades, &mut dyn SpawnModels, &mut Commands),
    ) -> (Entity, Range<usize>) {
        self.notes.append(&mut ready.notes);
        let (view, arms, body, models) = spawned(
            ready,
            (&mut *scene, root, hidden),
            (lives, models, commands),
        );
        scene.creature_views.push(view);
        self.here.arrived.push(Arrival {
            index,
            id: entity.id,
            arms,
        });
        (body, models)
    }

    /// Creature `index` is gone: its view leaves `scene` (its models'
    /// meshes freed; their places stay, as other models are named by index)
    /// and `play_view` despawns it.
    fn depart(&mut self, index: u32, scene: &mut LoadedScene) {
        let Some(drawn) = self.here.drawn.remove(&index) else {
            return;
        };
        scene.creature_views.retain(|view| view.object != index);
        if let Some((root, models)) = drawn.models {
            for placed in &mut scene.models[models] {
                placed.ir.meshes = Vec::new();
                placed.clip = None;
            }
            self.here.left.push(Departure {
                index,
                id: drawn.id,
                root,
            });
        }
    }
}

/// Each frame, before `play_view` draws: made creatures the presented
/// snapshot has that the scene does not start loading, those loaded are
/// spawned, and those it no longer has go (see the module documentation).
/// Their facts, for a dump only.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn track<H: RenderHub>(
    made: ResMut<Made>,
    presented: Res<PresentedSnapshot>,
    scene: (Res<SceneSwap>, Option<ResMut<ActiveScenes>>),
    (roots, lives): (Query<Entity, With<SceneRoot>>, ResMut<LiveBlades>),
    mut models: StaticSystemParam<H::Models>,
    commands: Commands,
    (dump, domes): ((ResMut<DumpFacts>, Res<DumpDue>), ResMut<MineDomes>),
    hides: (
        Option<Res<crate::settings::Settings>>,
        Res<crate::headgear::TalkHides>,
    ),
    transforms: Query<&mut Transform>,
    (compiled, forecast, loading, expected): (
        Option<Res<crate::pipelines::Compiled>>,
        Option<ResMut<Forecast>>,
        Option<Res<crate::sim_host::Loading>>,
        Option<Res<Expected>>,
    ),
) {
    let models = H::Models::models(&mut models);
    let at = (roots, lives, domes);
    let hold = Hold(compiled.is_some());
    // Without a loading screen at all, as in a tool that plays without a
    // window, the reads are not held to one.
    let loading = loading.as_deref().is_none_or(|loading| loading.active);
    track_with(
        made,
        presented,
        scene,
        at,
        models,
        commands,
        dump,
        hides,
        transforms,
        (hold, forecast, loading, expected),
    );
}

/// Whether a creature made in play waits out of sight, for 150 milliseconds
/// at most, while the pipelines of its meshes compile
/// (`pipelines::ShowWhenCompiled`). It does when the game draws with a
/// renderer, whose warm-up shows it again.
#[derive(Clone, Copy)]
struct Hold(bool);

impl Hold {
    /// The entity to spawn a creature's models under: the scene's `root`,
    /// or a hidden entity under it while the creature waits.
    fn parent(self, root: Entity, commands: &mut Commands) -> Entity {
        if self.0 {
            crate::pipelines::ShowWhenCompiled::spawn(commands, root)
        } else {
            root
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn track_with(
    mut made: ResMut<Made>,
    presented: Res<PresentedSnapshot>,
    (swap, mut scenes): (Res<SceneSwap>, Option<ResMut<ActiveScenes>>),
    (roots, mut lives, mut domes): (
        Query<Entity, With<SceneRoot>>,
        ResMut<LiveBlades>,
        ResMut<MineDomes>,
    ),
    models: &mut dyn SpawnModels,
    mut commands: Commands,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
    (settings, talk): (
        Option<Res<crate::settings::Settings>>,
        Res<crate::headgear::TalkHides>,
    ),
    mut transforms: Query<&mut Transform>,
    (hold, mut forecast, loading, expected): (
        Hold,
        Option<ResMut<Forecast>>,
        bool,
        Option<Res<Expected>>,
    ),
) {
    let made = &mut *made;
    let mut is_new = false;
    if swap.generation != made.generation {
        made.generation = swap.generation;
        is_new = swap.scene;
    }
    made.elsewhere
        .follow(&mut made.here, scenes.as_deref(), is_new);
    let snapshot = presented.0.current();
    let level = &swap.level;
    if made.visited.last().is_none_or(|name| name != level.name()) {
        made.visited.retain(|name| name != level.name());
        made.visited.push(level.name().to_string());
    }
    if let Some(expected) = expected.as_ref().filter(|expected| expected.is_changed()) {
        made.nearby = expected.levels(level);
    }
    let objects = Instances::in_snapshot(level, snapshot);
    // Noted by the views as they read it; never bumps `PrimarySceneRev`.
    let Some(scene) = scenes.as_deref_mut().and_then(ActiveScenes::primary_mut) else {
        return;
    };
    let root = roots.iter().next();
    track_creatures(
        made,
        (snapshot, &objects, level),
        (&mut *scene, root, hold, None),
        (&mut lives, &mut *models, &mut commands),
    );
    if let (Some(root), Some(forecast)) = (root, forecast.as_deref_mut()) {
        foresee(
            made,
            (forecast, level, loading),
            (&*scene, root),
            (&mut *models, &mut commands),
        );
    }
    if let Some(root) = root {
        track_things(
            made,
            (snapshot, &objects, level),
            (scene, root, None),
            (&mut *models, &mut commands, &mut transforms),
            &mut domes,
        );
        let hidden = |who: &str| hides(&settings, &talk, who);
        track_disguises(
            made,
            (snapshot, &objects, level, &hidden),
            (scene, root, hold, None),
            (&mut lives, &mut *models, &mut commands),
        );
    }
    if let (Some(expected), Some(scenes)) = (expected.as_deref(), scenes.as_deref_mut()) {
        prepare_expected(
            made,
            (expected, scenes),
            (&settings, &talk),
            (&mut *models, &mut commands, &mut transforms),
            &mut domes,
        );
    }
    made.load_stealth_texture(level);
    if let Some(task) = made.stealth_loading.as_mut()
        && task.is_finished()
    {
        let read = made
            .stealth_loading
            .take()
            .and_then(|task| block_on(poll_once(task)))
            .flatten();
        match read {
            Some(texture) => {
                let images = models.images();
                let frames = crate::scene::texture_frames(&texture, images);
                made.stealth_field = Some((texture, frames));
            }
            None => made.notes.push("no stealth field glow".into()),
        }
    }
    made.load_hologram_filter(level);
    if let Some(task) = made.hologram_loading.as_mut()
        && task.is_finished()
    {
        let read = made
            .hologram_loading
            .take()
            .and_then(|task| block_on(poll_once(task)))
            .flatten();
        if let Some(texture) = read {
            let images = models.images();
            made.hologram_filter = Some(images.add(crate::scene::material_image(&texture)));
        }
    }
    if !dump_due.0 {
        return;
    }
    facts.0.insert(
        "made".into(),
        serde_json::json!({
            "drawn": made.here.drawn.iter().map(|(index, drawn)| serde_json::json!({
                "index": index,
                "template": drawn.template,
                "id": drawn.id.0,
                "models": drawn.models.as_ref().map(|(_, models)| models.len()),
            })).collect::<Vec<_>>(),
            "loading": made.here.loading.keys().collect::<Vec<_>>(),
            "props": made.here.props.iter().map(|(index, drawn)| serde_json::json!({
                "index": index,
                "template": drawn.template,
                "drawn": drawn.models.is_some(),
            })).collect::<Vec<_>>(),
            "floor": made.here.floor.iter().map(|(id, (_, drawn))| serde_json::json!({
                "item": id,
                "template": drawn.template,
                "drawn": drawn.models.is_some(),
            })).collect::<Vec<_>>(),
            "disguises": made.here.worn.iter().map(|(id, guise)| serde_json::json!({
                "id": id.0,
                "appearance": guise.appearance,
                "armour": guise.armour,
                "head": guise.head,
                "headgear": guise.headgear,
                "drawn": made.disguise(*id).is_some(),
                "loading": made.here.guises_loading.contains_key(id),
            })).collect::<Vec<_>>(),
            "loads": made.loads,
            "last_load_ms": made.last_ms,
            "last_spawn_ms": made.last_spawn_ms,
            "visited": made.visited,
            "modules": read(&made.here.modules),
            "notes": made.notes,
        }),
    );
}

/// Whether the player's settings or a conversation hide the headgear of `who`.
fn hides(
    settings: &Option<Res<crate::settings::Settings>>,
    talk: &crate::headgear::TalkHides,
    who: &str,
) -> bool {
    (settings.as_ref()).is_some_and(|settings| crate::headgear::hidden_in(settings, who))
        || talk.hides(who)
}

/// Makes the scenes behind the doorways ready for those who are expected in them (`behind`), so
/// that everybody has a body there when the player steps through. The things that play made there
/// are seen through the doorway.
fn prepare_expected(
    made: &mut Made,
    (expected, scenes): (&Expected, &mut ActiveScenes),
    (settings, talk): (
        &Option<Res<crate::settings::Settings>>,
        &crate::headgear::TalkHides,
    ),
    (models, commands, transforms): (
        &mut dyn SpawnModels,
        &mut Commands,
        &mut Query<&mut Transform>,
    ),
    domes: &mut MineDomes,
) {
    for (cell, root, coming) in expected.scenes(scenes) {
        let Some(mut hidden) = scenes.entry_mut(cell).and_then(|entry| entry.to_prepare()) else {
            continue;
        };
        // The list of that scene is the one at hand meanwhile.
        std::mem::swap(&mut made.here, made.elsewhere.of(cell));
        let objects = Instances::in_snapshot(&coming.level, &coming.snapshot);
        // Nobody sees it, so nothing waits for its pipelines.
        let hold = Hold(false);
        let HiddenScene { scene, lives, .. } = &mut hidden;
        track_creatures(
            made,
            (&coming.snapshot, &objects, &coming.level),
            (&mut **scene, Some(root), hold, Some(cell)),
            (&mut *lives, &mut *models, &mut *commands),
        );
        track_disguises(
            made,
            (&coming.snapshot, &objects, &coming.level, &|who: &str| {
                hides(settings, talk, who)
            }),
            (&mut **scene, root, hold, Some(cell)),
            (&mut *lives, &mut *models, &mut *commands),
        );
        track_things(
            made,
            (&coming.snapshot, &objects, &coming.level),
            (&mut **scene, root, Some(cell)),
            (&mut *models, &mut *commands, &mut *transforms),
            domes,
        );
        std::mem::swap(&mut made.here, made.elsewhere.of(cell));
    }
}

/// The creatures made in play of one scene, for `snapshot` of `level`: those that the scene does
/// not have start loading, those loaded are spawned under its `root`, and those that the snapshot
/// no longer has go. `hidden` is the scene's cell when the player does not see it yet. `made.here`
/// is the list of this scene.
fn track_creatures(
    made: &mut Made,
    (snapshot, objects, level): (&Snapshot, &Instances, &sim::Level),
    (scene, root, hold, hidden): (&mut LoadedScene, Option<Entity>, Hold, Option<RenderCell>),
    (lives, spawning, commands): (&mut LiveBlades, &mut dyn SpawnModels, &mut Commands),
) {
    // If two creatures have the same number, the later one in the snapshot is
    // kept, as a map would keep it.
    let mut present: Vec<(u32, (&EntityState, &str))> = std::mem::take(&mut made.present);
    present.extend(snapshot.all_drawn().filter_map(|entity| {
        let Kind::Object(ObjectKind::Creature, index) = entity.kind else {
            return None;
        };
        Some((index, (entity, template(objects, index)?)))
    }));
    present.sort_by_key(|&(index, _)| index);
    present.dedup_by(|later, earlier| {
        let same = later.0 == earlier.0;
        if same {
            *earlier = *later;
        }
        same
    });
    let present_at = |index: &u32| {
        let at = present.binary_search_by_key(index, |&(index, _)| index);
        at.ok().map(|at| &present[at].1)
    };
    made.area_data = Arc::clone(&scene.area_data);
    let gone: Vec<u32> = made
        .here
        .drawn
        .iter()
        .filter(|(index, shown)| {
            present_at(index)
                .is_none_or(|(_, template)| !template.eq_ignore_ascii_case(&shown.template))
        })
        .map(|(&index, _)| index)
        .collect();
    for index in gone {
        made.depart(index, scene);
    }
    made.here.loading.retain(|index, loading| {
        present_at(index)
            .is_some_and(|(_, template)| template.eq_ignore_ascii_case(&loading.template))
    });
    for &(index, (entity, template)) in &present {
        if let Some(drawn) = made.here.drawn.get_mut(&index) {
            drawn.id = entity.id;
        } else if !made.here.loading.contains_key(&index) {
            let task = made.load((index, entity, template), level);
            let loading = Loading {
                template: template.to_string(),
                tick: snapshot.tick,
                since: Instant::now(),
                task,
            };
            made.here.loading.insert(index, loading);
        }
    }
    // Those read spawn once the scene has its root.
    let done: Vec<(u32, Entity)> = made
        .here
        .loading
        .iter()
        .filter(|(_, loading)| loading.task.is_finished())
        .filter_map(|(&index, _)| Some((index, root?)))
        .collect();
    for (index, root) in done {
        let (Some(loading), Some(&(entity, _))) =
            (made.here.loading.remove(&index), present_at(&index))
        else {
            continue;
        };
        let Some(read) = block_on(poll_once(loading.task)) else {
            continue;
        };
        let started = Instant::now();
        let (models, read_ms, drawn) = match read {
            Ok(ready) => {
                let ms = ready.ms;
                let parent = hold.parent(root, commands);
                let models = made.spawn(
                    (index, entity, ready),
                    (&mut *scene, parent, hidden),
                    (&mut *lives, &mut *spawning, &mut *commands),
                );
                (Some(models), ms, "drawn".to_string())
            }
            Err(error) => {
                made.notes.push(format!("#{index} {error}"));
                (None, 0.0, format!("not drawn ({error})"))
            }
        };
        made.loads += 1;
        made.last_ms = read_ms;
        made.last_spawn_ms = started.elapsed().as_secs_f64() * 1000.0;
        info!(
            "made creature #{index} ({}, tick {}): {drawn}, read in {read_ms:.1} ms off the frame, \
             spawned {:.0} ms after it came, in {:.1} ms",
            loading.template,
            loading.tick,
            loading.since.elapsed().as_secs_f64() * 1000.0,
            made.last_spawn_ms
        );
        made.here.drawn.insert(
            index,
            Drawn {
                template: loading.template,
                id: entity.id,
                models,
            },
        );
    }
    made.present = crate::emptied(present);
}

/// A creature read (`ready`) into `scene` and spawned under `root`: how the
/// views animate it and its weapons (their indices now the scene's), its
/// body's root and its models' indices. `hidden` is the scene's cell when the
/// player does not see it yet.
fn spawned(
    ready: Ready,
    (scene, root, hidden): (&mut LoadedScene, Entity, Option<RenderCell>),
    (lives, spawning, commands): (&mut LiveBlades, &mut dyn SpawnModels, &mut Commands),
) -> (CreatureView, [Option<Armed>; 2], Entity, Range<usize>) {
    let Ready {
        mut models,
        mut view,
        arms,
        blades,
        textures,
        ..
    } = ready;
    // Its indices from among its own models to the scene's.
    let first = scene.models.len();
    for placed in &mut models {
        if let Some((body, _)) = &mut placed.hook {
            *body += first;
        }
    }
    view.body += first;
    for weapon in view.weapons.iter_mut().flatten() {
        *weapon += first;
    }
    if let Some(fx) = &mut view.fx {
        fx.model = view.body;
        scene.own_fx.push(fx.clone());
    }
    scene.models.extend(models);
    let added = &scene.models[first..];
    let batch = Batch {
        bakes: true,
        hidden,
        ..Batch::default()
    };
    let mut spawner = spawning.spawner((&textures, Some(&scene.images)), scene.area_light(), batch);
    let (mut roots, mut nodes) = (Vec::new(), Vec::new());
    for (n, placed) in added.iter().enumerate() {
        let (model, its) = spawner.placed(
            commands,
            (placed, first + n, !scene.lit),
            (root, &nodes, first),
        );
        roots.push(model);
        nodes.push(its);
    }
    let first_blade = spawner.live_blades(commands, lives, &blades, &|model| roots[model]);
    let arms = arms.map(|held| {
        held.map(|held| held.spawned((roots[held.model], &nodes[held.model]), first_blade))
    });
    let body = roots[view.body - first];
    spawner.animate();
    drop(spawner);
    scene.retain_runtime_textures(textures);
    (view, arms, body, first..scene.models.len())
}

/// Reads the next foreseen creature (`Forecast`) once the one before it is
/// read, and spawns each creature read out of sight under the scene's
/// `root` (`spawn_foreseen`). A read starts while the loading screen is up
/// (`loading`), and during play only as `Forecast` says.
fn foresee(
    made: &Made,
    (forecast, level, loading): (&mut Forecast, &sim::Level, bool),
    (scene, root): (&LoadedScene, Entity),
    (models, commands): (&mut dyn SpawnModels, &mut Commands),
) {
    if !forecast.wanted || !forecast.module.eq_ignore_ascii_case(level.name()) {
        return;
    }
    if let Some(task) = forecast.reading.take_if(|task| task.is_finished()) {
        forecast.read += 1;
        match block_on(poll_once(task)) {
            Some(Ok(ready)) => {
                spawn_foreseen(ready, &forecast.module, (scene, root), (models, commands));
                forecast.spawned += 1;
            }
            Some(Err(error)) => {
                debug!(target: "pipelines", "a foreseen creature is not read: {error}")
            }
            None => {}
        }
    }
    if forecast.reading.is_some() {
        return;
    }
    // A creature of the scene being loaded would wait for the read, which
    // holds the module's creature load while it places the creature
    // (`Made::read`).
    if !loading && !(forecast.in_play && made.here.loading.is_empty()) {
        return;
    }
    let Some(template) = forecast.templates.get(forecast.read).cloned() else {
        return;
    };
    let has = template.clone();
    forecast.reading = Some(made.read(
        level,
        template.clone(),
        move |load, resolver| load.has(resolver, &has),
        move |load, source, models| {
            load.place(source, (u32::MAX, &template), ([0.0; 3], 0.0), models)
        },
    ));
}

/// Spawns foreseen creature `ready` of `module` under a new hidden
/// `Foreseen` entity under the scene's `root`. Its meshes get the same
/// materials that `spawned` gives a creature made in play. It stays
/// outside the scene's models, so no view places, animates or draws it.
fn spawn_foreseen(
    ready: Ready,
    module: &str,
    (scene, root): (&LoadedScene, Entity),
    (spawning, commands): (&mut dyn SpawnModels, &mut Commands),
) {
    let staging = commands
        .spawn((
            Transform::IDENTITY,
            Visibility::Hidden,
            Foreseen {
                frames: 0,
                module: module.to_string(),
            },
            Name::new("foreseen creature"),
        ))
        .id();
    commands.entity(root).add_child(staging);
    let batch = Batch {
        bakes: true,
        ..Batch::default()
    };
    let mut spawner = spawning.spawner(
        (&ready.textures, Some(&scene.images)),
        scene.area_light(),
        batch,
    );
    for placed in &ready.models {
        spawner.model(
            commands,
            (placed, usize::MAX, !scene.lit),
            (staging, Transform::IDENTITY),
        );
    }
}

/// The guise `entity` wears in `snapshot`, dressed by the item in its body
/// slot as KOTOR dresses any creature when its armour changes: a script's
/// disguise effect running on it, else its sheet's (a worn item's), else
/// the appearance a script changed it to for good (`ChangeObjectAppearance`;
/// with a head a script gave it, `DuplicateHeadAppearance`, its own
/// appearance too); else, for a creature, its own appearance once what it
/// wears on its body is not what its template put on it (the body the scene
/// drew it in), or what it is drawn wearing on its head is not
/// (`headgear::drawn`: another item, or one its player hid), or its
/// alignment's look is not the one its body was dressed for (`drawn`, by
/// its object index). None while it is drawn in its own body. Each guise
/// is dressed for the alignment the sim gives the character
/// (`alignment_look`).
fn guise<'s>(
    snapshot: &'s Snapshot,
    (objects, level): (&'s Instances, &sim::Level),
    entity: &EntityState,
    hidden: crate::headgear::Hidden,
    drawn: &dyn Fn(u32) -> Option<asset_odyssey::creature::Aligned>,
) -> Option<Worn<'s>> {
    let fighter = entity.fighter.as_ref();
    let look = fighter.map_or(sim::combat::Look::default(), |fighter| fighter.look);
    let facts = objects.of_entity(entity);
    let own = || facts?.body.map(|body| body.appearance);
    let body = snapshot.worn(entity.id.0, sim::inventory::slots::BODY);
    let headgear = crate::headgear::drawn(snapshot, entity, || {
        crate::headgear::who(Some(objects), entity).is_some_and(|who| hidden(&who))
    });
    let row = fighter
        .and_then(|fighter| fighter.effects.disguise(snapshot.time_ms))
        .or_else(|| crate::cast::sheet(entity, objects).gear.disguise)
        .or(look.appearance)
        .or_else(|| look.head.and_then(|_| own()));
    let aligned =
        crate::alignment_look::in_level(level, crate::cast::sheet(entity, objects).good_evil);
    let creature = match entity.kind {
        Kind::Object(ObjectKind::Creature, index) => Some(index),
        _ => None,
    };
    let composed = |slot| {
        facts?
            .inventory
            .iter()
            .find(|held| held.slot == Some(slot))
            .map(|held| held.template.as_str())
    };
    // A module's own template (`sim::inventory::own_template`) is its
    // template's item still.
    let worn = |item: Option<&'s str>| item.map(sim::inventory::resref_of);
    use sim::inventory::slots;
    // A creature made with nothing on its body that still wears nothing
    // there took nothing off (`creature::Dressing`).
    let dressing = if creature.is_some() && body.is_none() && composed(slots::BODY).is_none() {
        asset_odyssey::creature::Dressing::AsMade
    } else {
        asset_odyssey::creature::Dressing::Changed
    };
    let guise = |appearance, head| Worn {
        appearance,
        armour: body,
        dressing,
        head,
        headgear,
        aligned,
    };
    if let Some(row) = row {
        return Some(guise(row, look.head));
    }
    // A player's own body is the wardrobe's to dress (`wardrobe`).
    let index = creature?;
    // On the arrival frame or tick 0 before the scripts have gathered the new
    // module's creatures into `snapshot.goods`, `snapshot.worn` is still empty
    // for every non-party NPC. Skip comparing against `composed` until `goods`
    // reflects this module so we don't fire spurious `wearing None` disguise
    // reloads for every clothed NPC on module entry.
    let awaiting_goods = snapshot.world_fade_in == sim::WorldFadeIn::AfterArrival
        || (snapshot.tick == 0
            && !snapshot
                .goods
                .items
                .iter()
                .any(|(_, item)| item.holder == entity.id.0));
    if awaiting_goods {
        return None;
    }
    let redressed = !same_item(worn(body), composed(slots::BODY))
        || !same_item(worn(headgear), composed(slots::HEAD))
        || drawn(index).is_some_and(|was| was != aligned);
    redressed.then(|| Some(guise(own()?, None)))?
}

/// Disguises, each frame the scene has its root: the guise each character
/// wears in the snapshot; a body not read yet for one starts loading, those
/// read are spawned hidden (the cast shows their wearers in them), and the
/// bodies of characters the snapshot no longer has go.
fn track_disguises(
    made: &mut Made,
    (snapshot, objects, level, hidden): (
        &Snapshot,
        &Instances,
        &sim::Level,
        crate::headgear::Hidden,
    ),
    (scene, root, hold, hidden_cell): (&mut LoadedScene, Entity, Hold, Option<RenderCell>),
    (lives, models, commands): (&mut LiveBlades, &mut dyn SpawnModels, &mut Commands),
) {
    // The alignment each creature's own body was dressed for.
    let views = &scene.creature_views;
    let drawn = |index: u32| {
        views
            .iter()
            .find(|view| view.object == index)
            .and_then(|view| view.aligned)
    };
    made.wearing.clear();
    for entity in snapshot.all_drawn().filter(|entity| {
        matches!(
            entity.kind,
            Kind::Avatar(_) | Kind::Object(ObjectKind::Creature, _)
        )
    }) {
        // Departing creatures (`DestroyObject(..., bNoFade = FALSE)`) have
        // already left `snapshot.goods`, so skip re-evaluating `guise` and
        // keep any already-loaded guise until they finish fading out.
        if snapshot.get(entity.id).is_none() {
            if made.here.worn.contains_key(&entity.id) {
                made.wearing.push(entity.id);
            }
            continue;
        }
        let Some(worn) = guise(snapshot, (objects, level), entity, hidden, &drawn) else {
            continue;
        };
        made.wearing.push(entity.id);
        if !(made.here.worn)
            .get(&entity.id)
            .is_some_and(|guise| worn.is(guise))
        {
            made.here.worn.insert(entity.id, worn.guise());
        }
    }
    let wearing = &made.wearing;
    made.here.worn.retain(|id, _| wearing.contains(id));
    let gone: Vec<(SimId, Guise)> = made
        .here
        .guises
        .keys()
        .filter(|(id, _)| snapshot.drawn(*id).is_none())
        .cloned()
        .collect();
    for key in gone {
        if let Some(Some(guised)) = made.here.guises.remove(&key) {
            for placed in &mut scene.models[guised.models] {
                placed.ir.meshes = Vec::new();
                placed.clip = None;
            }
            commands.entity(guised.root).despawn();
        }
    }
    let worn = &made.here.worn;
    made.here
        .guises_loading
        .retain(|id, (guise, _)| worn.get(id) == Some(guise));
    for (&id, guise) in &made.here.worn {
        if !made.here.guises.contains_key(&(id, guise.clone()))
            && !made.here.guises_loading.contains_key(&id)
        {
            let task = made.load_guise(guise.clone(), level);
            made.here.guises_loading.insert(id, (guise.clone(), task));
        }
    }
    let done: Vec<SimId> = made
        .here
        .guises_loading
        .iter()
        .filter(|(_, (_, task))| task.is_finished())
        .map(|(&id, _)| id)
        .collect();
    for id in done {
        let Some((guise, task)) = made.here.guises_loading.remove(&id) else {
            continue;
        };
        let Some(read) = block_on(poll_once(task)) else {
            continue;
        };
        let (guised, drawn) = match read {
            Ok(mut ready) => {
                made.notes.append(&mut ready.notes);
                let parent = hold.parent(root, commands);
                let (view, _, body, models) = spawned(
                    ready,
                    (&mut *scene, parent, hidden_cell),
                    (&mut *lives, &mut *models, &mut *commands),
                );
                commands.entity(body).insert(Visibility::Hidden);
                let guised = Guised {
                    root: body,
                    models,
                    view,
                };
                (Some(guised), "drawn".to_string())
            }
            Err(error) => {
                made.notes.push(format!("#{} disguised: {error}", id.0));
                (None, format!("not drawn ({error})"))
            }
        };
        info!(
            "disguise of #{} (appearance {}, wearing {:?}): {drawn}",
            id.0, guise.appearance, guise.armour,
        );
        made.here.guises.insert((id, guise), guised);
    }
}

/// The archives of the module whose own template `item` is
/// (`sim::inventory::module_of`), opened from `installer`. There are none
/// for an item that is not a module's own, or for a module that does not
/// open.
fn owner_of(installer: Option<&Installer>, item: Option<&str>) -> Option<Resolver> {
    let module = sim::inventory::module_of(item?)?;
    installer?.resolver(module).ok()
}

/// Stands in a list of modules for the files that all areas of the game share.
const SHARED: &str = "";

/// The modules a made object's template is looked for in: the scene's,
/// then those before it (`visited`), the latest first; then the module whose data
/// the level runs on, where it is named otherwise (the arena's); then the same of
/// the levels behind the doorways (`nearby`). Open space and the room of a ship are
/// no modules, and a stage has none before them. So the files that all areas share
/// come last when one of these levels is no module.
fn names(level: &sim::Level, visited: &[String], nearby: &[sim::Level]) -> Vec<String> {
    let data = |level: &'_ sim::Level| {
        (level.module())
            .map(|module| module.name.to_string())
            .filter(|name| name.as_str() != level.name())
    };
    let behind = (nearby.iter())
        .flat_map(|level| std::iter::once(level.name().to_string()).chain(data(level)));
    let shared = std::iter::once(level)
        .chain(nearby)
        .any(|level| level.module().is_none());
    std::iter::once(level.name())
        .chain(visited.iter().rev().map(String::as_str))
        .map(str::to_string)
        .chain(data(level))
        .chain(behind)
        .chain(shared.then(|| SHARED.to_string()))
        .collect()
}

/// How many models creature `template` is drawn with when play makes it in `level` on a
/// stage. The error says why it is not drawn.
#[cfg(feature = "probes")]
pub fn models_of(
    installer: &Installer,
    level: &sim::Level,
    template: &str,
) -> Result<usize, String> {
    let names = names(level, &[], &[]);
    let module = module_with(
        installer,
        &Modules::default(),
        &names,
        |module, resolver| {
            let mut load = module.load.lock().map_err(|_| "a module's load lock")?;
            Ok(load.has(resolver, template))
        },
    )?;
    let resolver = module.resolver.get().ok_or("no resolver")?.as_ref();
    let mut load = module.load.lock().map_err(|_| "a module's load lock")?;
    let source = (resolver.map_err(Clone::clone)?, installer.game);
    let mut models = Vec::new();
    load.place(source, (0, template), ([0.0; 3], 0.0), &mut models)?
        .ok_or_else(|| format!("{template}: {:?}", load.refusals))?;
    Ok(models.len())
}

/// The first of `names`' modules (each one's resolver opened the first time
/// it is asked) that `has` the template, else the first (its refusal is
/// noted).
fn module_with(
    installer: &Installer,
    modules: &Modules,
    names: &[String],
    has: impl Fn(&Module, &Resolver) -> Result<bool, String>,
) -> Result<Arc<Module>, String> {
    let mut chosen = None;
    for name in names {
        let module = modules
            .lock()
            .map_err(|_| "the modules' lock")?
            .entry(name.clone())
            .or_default()
            .clone();
        let resolver = module.resolver.get_or_init(|| match name.as_str() {
            SHARED => installer.base_resolver().cloned(),
            _ => installer.resolver(name),
        });
        let found = match resolver {
            Ok(resolver) => has(&module, resolver)?,
            Err(_) => false,
        };
        if found || chosen.is_none() {
            chosen = Some(module);
        }
        if found {
            break;
        }
    }
    chosen.ok_or("no module".into())
}

/// Placeable `template`'s model: `placeables.2da`'s `modelname` by its UTP's
/// `Appearance`, as a module's own placeable is drawn; and the look its
/// `AnimationState` places it in (`sim::look`).
fn prop_model(resolver: &Resolver, template: &str) -> Result<(String, u8), String> {
    let utp = resolver
        .read(template, fmt_odyssey::ResType::UTP)
        .and_then(|bytes| fmt_odyssey::gff::Gff::parse(&bytes).ok())
        .ok_or(format!("{template}: no UTP"))?;
    let appearance = utp
        .root
        .int("Appearance")
        .and_then(|row| usize::try_from(row).ok())
        .ok_or(format!("{template}: no appearance"))?;
    let placed = utp
        .root
        .int("AnimationState")
        .and_then(|state| u32::try_from(state).ok())
        .map_or(sim::look::DEFAULT, sim::look::placed);
    let model =
        appearance_model(resolver, appearance).map_err(|error| format!("{template}: {error}"))?;
    Ok((model, placed))
}

/// `placeables.2da`'s `modelname` of row `appearance`.
fn appearance_model(resolver: &Resolver, appearance: usize) -> Result<String, String> {
    let table = resolver.two_da("placeables").ok_or("no placeables.2da")?;
    table
        .resref(appearance, "modelname")
        .or_else(|| table.resref(appearance, "model"))
        .ok_or(format!("appearance {appearance} has no model"))
}

/// What play made in one scene besides creatures, for `snapshot` of `level`: placeables, the
/// traps that the party sees, and the items on the floor. `hidden` is the scene's cell when it is
/// not the shown one. `made.here` is the list of this scene.
fn track_things(
    made: &mut Made,
    (snapshot, objects, level): (&Snapshot, &Instances, &sim::Level),
    (scene, root, hidden): (&mut LoadedScene, Entity, Option<RenderCell>),
    (models, commands, transforms): (
        &mut dyn SpawnModels,
        &mut Commands,
        &mut Query<&mut Transform>,
    ),
    domes: &mut MineDomes,
) {
    track_props(
        made,
        (snapshot, objects, level),
        (&mut *scene, root, hidden),
        (&mut *models, &mut *commands, transforms),
    );
    track_mines(
        made,
        (snapshot, objects, level),
        (&mut *scene, root, hidden),
        (&mut *models, &mut *commands),
        domes,
    );
    track_floor(
        made,
        (snapshot, level),
        (scene, root, hidden),
        (models, commands),
    );
}

/// Made placeables, each frame the scene has its root: those the snapshot
/// has start loading, those read are spawned, those gone leave.
fn track_props(
    made: &mut Made,
    (snapshot, objects, level): (&sim::Snapshot, &Instances, &sim::Level),
    (scene, root, hidden): (&mut LoadedScene, Entity, Option<RenderCell>),
    (models, commands, transforms): (
        &mut dyn SpawnModels,
        &mut Commands,
        &mut Query<&mut Transform>,
    ),
) {
    let present: BTreeMap<u32, (&EntityState, &Spawned)> = snapshot
        .all_drawn()
        .filter_map(|entity| {
            let Kind::Object(ObjectKind::Placeable, index) = entity.kind else {
                return None;
            };
            Some((index, (entity, objects.made_from(index)?)))
        })
        .collect();
    let same = |index: &u32, template: &str| {
        present
            .get(index)
            .is_some_and(|(_, spawned)| spawned.template.eq_ignore_ascii_case(template))
    };
    let gone: Vec<u32> = made
        .here
        .props
        .iter()
        .filter(|(index, drawn)| !same(index, &drawn.template))
        .map(|(&index, _)| index)
        .collect();
    for index in gone {
        made.depart_prop(index, scene, commands);
    }
    made.here
        .props_loading
        .retain(|index, loading| same(index, &loading.template));
    for (&index, &(entity, spawned)) in &present {
        if let Some(drawn) = made.here.props.get_mut(&index) {
            if (drawn.yaw - spawned.yaw).abs() > 1e-3 {
                drawn.yaw = spawned.yaw;
                let facing = spawned.yaw.to_radians();
                if let Some((prop_root, models)) = &drawn.models {
                    if let Some(placed) = scene.models.get_mut(models.start) {
                        placed.facing = facing;
                    }
                    if let Ok(mut transform) = transforms.get_mut(*prop_root) {
                        transform.rotation = Quat::from_rotation_z(facing);
                    }
                }
            }
        } else if !made.here.props_loading.contains_key(&index) {
            let task = made.load_prop(
                (index, &spawned.template, entity.position, spawned.yaw),
                level,
            );
            made.here.props_loading.insert(
                index,
                PropLoading {
                    template: spawned.template.clone(),
                    yaw: spawned.yaw,
                    task,
                },
            );
        }
    }
    let done: Vec<u32> = made
        .here
        .props_loading
        .iter()
        .filter(|(_, loading)| loading.task.is_finished())
        .map(|(&index, _)| index)
        .collect();
    for index in done {
        let Some(PropLoading {
            template,
            mut yaw,
            task,
        }) = made.here.props_loading.remove(&index)
        else {
            continue;
        };
        let Some(read) = block_on(poll_once(task)) else {
            continue;
        };
        let models = match read {
            Ok(mut prop) => {
                if let Some(&(_, spawned)) = present.get(&index)
                    && (spawned.yaw - yaw).abs() > 1e-3
                {
                    yaw = spawned.yaw;
                    if let Some(placed) = prop.models.first_mut() {
                        placed.facing = yaw.to_radians();
                    }
                }
                Some(Made::spawn_prop(
                    prop,
                    (scene, root, hidden),
                    (models, commands),
                ))
            }
            Err(error) => {
                made.notes.push(format!("#{index} {error}"));
                None
            }
        };
        info!(
            "made placeable #{index} ({template}): {}",
            if models.is_some() {
                "drawn"
            } else {
                "not drawn"
            }
        );
        made.here.props.insert(
            index,
            PropDrawn {
                template,
                yaw,
                models,
            },
        );
    }
}

/// A placeable, mine or item gone (`drawn`, if the scene had it): its
/// models leave `scene` (their places stay, as other models are named by
/// index) and are despawned.
fn leave(drawn: Option<PropDrawn>, scene: &mut LoadedScene, commands: &mut Commands) {
    let Some(PropDrawn {
        models: Some((root, models)),
        ..
    }) = drawn
    else {
        return;
    };
    for placed in &mut scene.models[models] {
        placed.ir.meshes = Vec::new();
    }
    commands.entity(root).despawn();
}

/// What each module read for the scene's made creatures; one a load
/// holds is "loading" (the frame does not wait for it).
fn read(modules: &Modules) -> BTreeMap<String, serde_json::Value> {
    let Ok(modules) = modules.try_lock() else {
        return BTreeMap::new();
    };
    let facts = |load: &CreatureLoad| {
        serde_json::json!({
            "creature_notes": load.notes,
            "refusals": load.refusals,
            "missing_clips": load.missing_clips,
            "missing_models": load.missing_models,
        })
    };
    modules
        .iter()
        .map(|(name, module)| {
            let read = module
                .load
                .try_lock()
                .map_or(serde_json::json!("loading"), |load| facts(&load));
            (name.clone(), read)
        })
        .collect()
}

/// The stealth field's visual effect (`nwscript.nss`).
const VFX_DUR_STEALTH_FIELD: u16 = 8002;

/// The filter texture TSL's executable draws holograms through (its scene
/// loads it by this name). KOTOR 1 has none.
const HOLOGRAM_FILTER: &str = "holotex";

/// Detected traps, each frame the scene has its root: those the party now
/// sees start loading their row's model, those read are spawned, those
/// disarmed, sprung or gone leave.
fn track_mines(
    made: &mut Made,
    (snapshot, objects, level): (&sim::Snapshot, &Instances, &sim::Level),
    (scene, root, hidden): (&mut LoadedScene, Entity, Option<RenderCell>),
    (models, commands): (&mut dyn SpawnModels, &mut Commands),
    domes: &mut MineDomes,
) {
    use sim::trap as bits;
    let Some(module) = level.module() else {
        return;
    };
    let present: BTreeMap<u32, (String, [f32; 3])> = snapshot
        .entities
        .iter()
        .filter_map(|entity| {
            let Kind::Object(ObjectKind::Trigger, index) = entity.kind else {
                return None;
            };
            let state = entity.object?;
            if state.trap & bits::PARTY_SEES == 0 || state.trap & bits::DISABLED != 0 {
                return None;
            }
            let facts = objects.of_entity(entity)?;
            let trap = facts.trap.as_ref()?;
            let row = module.traps.get(usize::from(trap.row))?;
            (!row.model.is_empty()).then_some(())?;
            let at = sim::traps::centre(&facts.geometry, entity.position);
            Some((index, (row.model.clone(), at)))
        })
        .collect();
    let same = |index: &u32, model: &str| {
        present
            .get(index)
            .is_some_and(|(wanted, ..)| wanted.eq_ignore_ascii_case(model))
    };
    let gone: Vec<u32> = made
        .here
        .mines
        .iter()
        .filter(|(index, drawn)| !same(index, &drawn.template))
        .map(|(&index, _)| index)
        .collect();
    for index in gone {
        leave(made.here.mines.remove(&index), scene, commands);
    }
    made.here
        .mines_loading
        .retain(|index, (model, ..)| same(index, model));
    for (&index, (model, at)) in &present {
        if !made.here.mines.contains_key(&index) && !made.here.mines_loading.contains_key(&index) {
            let task = made.load_mine((model, *at), level);
            made.here.mines_loading.insert(index, (model.clone(), task));
        }
    }
    let done: Vec<u32> = made
        .here
        .mines_loading
        .iter()
        .filter(|(_, (.., task))| task.is_finished())
        .map(|(&index, _)| index)
        .collect();
    for index in done {
        let Some((model, task)) = made.here.mines_loading.remove(&index) else {
            continue;
        };
        let Some(read) = block_on(poll_once(task)) else {
            continue;
        };
        let models = match read {
            Ok(prop) => {
                let spawned = Made::spawn_prop(prop, (scene, root, hidden), (models, commands));
                domes.0.push(spawned.0);
                Some(spawned)
            }
            Err(error) => {
                made.notes.push(format!("mine #{index} {error}"));
                None
            }
        };
        info!(
            "detected mine #{index} ({model}): {}",
            if models.is_some() {
                "drawn"
            } else {
                "not drawn"
            }
        );
        made.here.mines.insert(
            index,
            PropDrawn {
                template: model,
                yaw: 0.0,
                models,
            },
        );
    }
}

/// The mines that went off for this player (`sim::notice::Explosion`), to
/// be seen and heard once (`exploded`).
#[derive(Resource, Default)]
pub struct Exploded(pub Vec<sim::notice::Explosion>);

/// Every mine that went off is seen and heard once where it stood: a mine a
/// creature walked onto, a mine that blasted a lock (whether the lock opened
/// or not), and a mine a script detonated. The mine's `traps.2da` row gives
/// the model, whose `activate` clip plays (a gas mine's cloud, a frag mine's
/// burst), and the explosion sound, which plays at the mine. The sim says
/// which mine, of which row, and where (`world::traps::explode`).
pub fn exploded(
    presented: Res<PresentedSnapshot>,
    swap: Res<SceneSwap>,
    mut exploded: ResMut<Exploded>,
    mut heard: ResMut<crate::ambience::HeardAt>,
    mut shots: Option<ResMut<crate::blaster_view::BlasterShots>>,
    (primary, mut shakes): (
        crate::scene::PrimaryScene,
        ResMut<crate::ground_shake::GroundShakes>,
    ),
    (time, held): (Res<Time>, Res<console::AnimationTime>),
) {
    let explosions = std::mem::take(&mut exploded.0);
    if explosions.is_empty() {
        return;
    }
    let shaking = primary.get().map_or_else(Default::default, |scene| {
        crate::ground_shake::ShakeFile::read(scene.area_data.mods())
    });
    let Some(module) = swap.level.module() else {
        return;
    };
    let now = crate::sim_host::view_ms(&presented.0);
    for explosion in explosions {
        let Some(row) = module.traps.get(usize::from(explosion.row)) else {
            continue;
        };
        let at = explosion.at();
        if let Some(shake) = shaking.trap(u16::from(explosion.row), &row.label) {
            let seconds = crate::scene::animation_seconds(&time, &held);
            shakes.shake(shake.at(Vec3::from_array(at)), seconds);
        }
        if !row.sound.is_empty() {
            heard.0.push((row.sound.clone(), at));
        }
        let Some(shots) = shots.as_deref_mut().filter(|_| !row.model.is_empty()) else {
            continue;
        };
        shots.flashes.push(crate::blaster_view::Flash {
            by: SimId(explosion.mine),
            hand: 0,
            shows: crate::blaster_view::Flashed::Model(row.model.clone()),
            clip: crate::blaster_view::ACTIVATE,
            at: Vec3::from_array(at),
            way: Vec3::Y,
            ms: now,
            scale: 1.0,
            until: None,
            glow: 0.0,
            lasts: None,
            tint: Vec3::ONE,
        });
    }
}

/// Items lying on the floor (`Goods::floor`), each frame the scene has its
/// root: those the snapshot now has start loading their model, those read
/// are spawned, those taken or destroyed leave. An item that lies in another
/// place now leaves too, and is spawned there. A script can move it in one tick,
/// or while nobody sees the scene.
fn track_floor(
    made: &mut Made,
    (snapshot, level): (&sim::Snapshot, &sim::Level),
    (scene, root, hidden): (&mut LoadedScene, Entity, Option<RenderCell>),
    (models, commands): (&mut dyn SpawnModels, &mut Commands),
) {
    let goods = &snapshot.goods;
    let present: BTreeMap<u32, (&str, Lying)> = goods
        .floor
        .iter()
        .filter_map(|(id, lying)| {
            let (_, item) = goods.items.iter().find(|(of, _)| of == id)?;
            Some((*id, (item.template.as_str(), *lying)))
        })
        .collect();
    let same = |id: &u32, template: &str, was: &Lying| {
        present
            .get(id)
            .is_some_and(|(wanted, lying)| wanted.eq_ignore_ascii_case(template) && lying == was)
    };
    let gone: Vec<u32> = made
        .here
        .floor
        .iter()
        .filter(|(id, (was, drawn))| !same(id, &drawn.template, was))
        .map(|(&id, _)| id)
        .collect();
    for id in gone {
        let drawn = made.here.floor.remove(&id).map(|(_, drawn)| drawn);
        leave(drawn, scene, commands);
    }
    made.here
        .floor_loading
        .retain(|id, (template, was, _)| same(id, template, was));
    for (&id, &(template, lying)) in &present {
        if !made.here.floor.contains_key(&id) && !made.here.floor_loading.contains_key(&id) {
            let task = made.load_floor_item((template, lying), level);
            made.here
                .floor_loading
                .insert(id, (template.to_string(), lying, task));
        }
    }
    let done: Vec<u32> = made
        .here
        .floor_loading
        .iter()
        .filter(|(_, (_, _, task))| task.is_finished())
        .map(|(&id, _)| id)
        .collect();
    for id in done {
        let Some((template, lying, task)) = made.here.floor_loading.remove(&id) else {
            continue;
        };
        let Some(read) = block_on(poll_once(task)) else {
            continue;
        };
        let models = match read {
            Ok(prop) => Some(Made::spawn_prop(
                prop,
                (scene, root, hidden),
                (models, commands),
            )),
            Err(error) => {
                made.notes.push(format!("item #{id} {error}"));
                None
            }
        };
        info!(
            "item #{id} ({template}) on the floor: {}",
            if models.is_some() {
                "drawn"
            } else {
                "not drawn"
            }
        );
        made.here.floor.insert(
            id,
            (
                lying,
                PropDrawn {
                    template,
                    yaw: 0.0,
                    models,
                },
            ),
        );
    }
}

/// Drawn mines' model roots whose domes are still to be made lit.
#[derive(Resource, Default)]
pub struct MineDomes(pub Vec<Entity>);

/// Drops saber-textured blade/slash planes from a weapon placed on the floor
/// (`load_floor_item`) so dropped lightsabers and modded vibroweapons with
/// `FLAG_SABER` slash planes lie unlit on the ground.
fn strip_floor_saber_planes(ir: &mut asset_odyssey::model::ModelIr) {
    let textures: Vec<String> = ir.saber_textures().map(str::to_string).collect();
    if !textures.is_empty() {
        ir.meshes.retain(|mesh| {
            !mesh
                .texture
                .as_ref()
                .is_some_and(|texture| textures.contains(texture))
        });
    }
}
