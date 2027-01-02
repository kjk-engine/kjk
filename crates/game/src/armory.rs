//! The characters' weapons in `kjk play`, kept to their sheets in the
//! presented snapshots. A scene is composed with every seat holding the
//! local sheet's weapons and every creature its template's (`play::compose`);
//! a character whose snapshot sheet names other weapons (a joined player,
//! who loads before it knows the host's sheets; later, a weapon equipped, or
//! a lightsaber's colour crystal changed; a creature's script drawing the
//! blade in its pack, as K1's AI has a gunner do with a foe within 3 m) is
//! armed again: its weapon models (the worn item's, read through the
//! current module's resources as its templates are, else each base item
//! at model variation 1, `weapons::sheet_models`) read and readied on a
//! thread (`weapons::arm`: a lightsaber's planes give
//! way to JA blades), then spawned under the scene's root
//! (`game_render::spawn::Spawner`) and handed to `play_view` (`Rearms`), which hangs
//! them in the hands (`cast::Cast::rearm`) and retires the old ones. What
//! a character holds is noted once its load is done; one that failed is
//! not tried again in that module.
//!
//! Render only: the sim reads the sheets, never these models.

use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::TextureIr;
use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use console::DumpFacts;
use sim::combat::sheet::Sheet;
use sim::{Instances, Kind, SimId};

use crate::active_scenes::{ActiveScenes, HiddenScene, RenderCell};
use crate::area_data::AreaData;
use crate::behind::Expected;
use crate::left_scenes::Left;
use crate::lifecycle::ModuleResolver;
use crate::model_spawn::{Batch, ModelsParam, RenderHub, SpawnModels};
use crate::scene::{LiveBlades, SceneRoot};
use crate::sim_host::{PresentedSnapshot, SceneSwap};
use crate::viewer::{self, BladeSpec, Placed};
use crate::weapons::{self, Armed, Arms, Owner, Sabers};

/// Which weapons a character holds: each slot's base item, and the
/// template of the item worn in that hand.
type Holding = [Option<(u16, Option<String>)>; 2];

fn holding(sheet: &Sheet, worn: &[Option<String>; 2]) -> Holding {
    std::array::from_fn(|slot| {
        sheet.weapons[slot].map(|weapon| (weapon.base_item, worn[slot].clone()))
    })
}

/// The templates worn in the right and left hands, of `worn` (each item's
/// slot and template).
fn in_hands<'a>(
    worn: impl Iterator<Item = (Option<u8>, &'a String)> + Clone,
) -> [Option<String>; 2] {
    use sim::inventory::slots::{LEFT_WEAPON, RIGHT_WEAPON};
    [RIGHT_WEAPON, LEFT_WEAPON].map(|slot| {
        worn.clone()
            .find(|(at, _)| *at == Some(slot))
            .map(|(_, template)| template.clone())
    })
}

/// The templates `body` wears in its right and left hands.
fn worn_in_hands(goods: &sim::inventory::Goods, body: u32) -> [Option<String>; 2] {
    in_hands(
        goods
            .items
            .iter()
            .filter(|(_, item)| item.holder == body)
            .map(|(_, item)| (item.slot, &item.template)),
    )
}

/// The templates a creature not of the party wears in its right and left
/// hands, as `sheet` has them (the snapshot's goods are the party's): of
/// the items it started with, the first of each hand's base item.
fn creature_worn(
    sheet: &Sheet,
    facts: &sim::module::ObjectData,
    catalog: &sim::inventory::Catalog,
) -> [Option<String>; 2] {
    std::array::from_fn(|slot| {
        let base = sheet.weapons[slot]?.base_item;
        facts
            .inventory
            .iter()
            .find(|held| {
                catalog
                    .get(&held.template)
                    .is_some_and(|item| item.base_item == base)
            })
            .map(|held| held.template.clone())
    })
}

/// The templates `entity` (its sheet `sheet`) wears in its right and left
/// hands in `snapshot`: the party's goods say, else, for a creature not of
/// the party, its own items (`creature_worn`).
pub(crate) fn worn(
    snapshot: &sim::Snapshot,
    objects: &Instances,
    catalog: Option<&sim::inventory::Catalog>,
    (entity, sheet): (&sim::EntityState, &Sheet),
) -> [Option<String>; 2] {
    let worn = worn_in_hands(&snapshot.goods, entity.id.0);
    if let (Kind::Object(_, index), [None, None]) = (entity.kind, &worn)
        && let (Some(facts), Some(catalog)) = (objects.get(index), catalog)
    {
        return creature_worn(sheet, facts, catalog);
    }
    worn
}

/// What a creature was composed holding: its instance's sheet's weapons and
/// the items its template equips.
fn composed_creature(facts: &sim::module::ObjectData) -> Holding {
    let worn = in_hands(
        facts
            .inventory
            .iter()
            .map(|held| (held.slot, &held.template)),
    );
    holding(&facts.sheet.unwrap_or_else(Sheet::commoner), &worn)
}

/// What the armory needs from the run's load.
pub struct Setup {
    /// KOTOR 1's resources, where weapon models come from: the current
    /// module's (its own templates and models: a pack's vibroblade only one
    /// module has), else the base's (none: no K1, nothing armed again).
    pub resources: ModuleResolver,
    pub sabers: Sabers,
    /// The JA blade shaders' textures, for blades armed later.
    pub blade_textures: BTreeMap<String, TextureIr>,
    /// The sheet every seat's weapons were composed from.
    pub composed: Sheet,
}

/// A character's weapons, spawned, to hang in its hands: a seat's in its
/// body's then, a creature's in its own (`id`).
pub struct Rearm {
    pub owner: Owner,
    pub id: SimId,
    pub sheet: Sheet,
    pub arms: [Option<Armed>; 2],
    /// The scene swap they were spawned in.
    pub generation: u32,
    /// Whether its body plays its wield's draw (`acting::Once`): a
    /// creature's weapons changed as it stood in the scene, not as it was
    /// first seen there.
    pub draws: bool,
}

impl Rearm {
    /// Who takes them: the character whose sheet names them, even while its
    /// seat plays a companion (a save made so, or an item equipped so).
    pub fn holder(&self) -> (Owner, Option<SimId>) {
        (self.owner, Some(self.id))
    }
}

/// Characters armed this frame, for `play_view`.
#[derive(Resource, Default)]
pub struct Rearms(pub Vec<Rearm>);

/// A character's weapon models read and readied off the main thread: the
/// models, the arms (by index among them), their blades, and textures.
struct Ready {
    models: Vec<Placed>,
    arms: Arms,
    blades: Vec<BladeSpec>,
    textures: BTreeMap<String, TextureIr>,
    missing: Vec<String>,
    ms: f64,
}

/// A character being armed: for what, by which sheet, on which thread.
struct Underway {
    id: SimId,
    holding: Holding,
    sheet: Sheet,
    draws: bool,
    task: Task<Result<Ready, String>>,
}

/// The weapons of one scene.
#[derive(Default)]
struct InScene {
    /// What each character holds when it differs from what it was
    /// composed with.
    holds: BTreeMap<Owner, Holding>,
    /// What each character was last seen wanting to hold.
    seen: BTreeMap<Owner, Holding>,
    /// Characters being armed.
    loading: BTreeMap<Owner, Underway>,
    /// What a load failed to give each character, in the scene's module.
    failed: BTreeMap<Owner, Holding>,
}

#[derive(Resource)]
pub struct Armory {
    setup: Setup,
    /// Models read so far, by name (shared with the threads).
    cache: Arc<Mutex<BTreeMap<String, Option<ModelIr>>>>,
    generation: u32,
    /// For the scene that is shown.
    here: InScene,
    /// For the hidden scenes that the player left.
    elsewhere: Left<InScene>,
    /// The characters armed in the scenes behind the doorways, for `play_view`.
    pub behind: Vec<(RenderCell, Rearm)>,
    armed: usize,
    /// Characters armed again with a draw, and at which tick.
    drawn: Recent<(Owner, u64)>,
    last_ms: f64,
    notes: Recent<String>,
}

struct Recent<T> {
    kept: VecDeque<T>,
    dropped: usize,
}

const KEPT: usize = 64;

impl<T> Default for Recent<T> {
    fn default() -> Recent<T> {
        Recent {
            kept: VecDeque::new(),
            dropped: 0,
        }
    }
}

impl<T> Recent<T> {
    fn push(&mut self, entry: T) {
        if self.kept.len() == KEPT {
            self.kept.pop_front();
            self.dropped += 1;
        }
        self.kept.push_back(entry);
    }
}

impl Armory {
    pub fn new(setup: Setup) -> Armory {
        Armory {
            setup,
            cache: Arc::default(),
            generation: 0,
            here: InScene::default(),
            elsewhere: Left::default(),
            behind: Vec::new(),
            armed: 0,
            drawn: Recent::default(),
            last_ms: 0.0,
            notes: Recent::default(),
        }
    }

    fn held(&self, owner: Owner, composed: impl FnOnce() -> Holding) -> Cow<'_, Holding> {
        (self.here.holds.get(&owner)).map_or_else(|| Cow::Owned(composed()), Cow::Borrowed)
    }

    /// Follows the scene into module `name`: its resources are read from
    /// then on (a model one module has may differ from another's of the
    /// name, so none read before is kept), and what failed may load there.
    fn enter(&mut self, name: &str) {
        if !self.setup.resources.enter(name) {
            return;
        }
        self.here.failed.clear();
        if let Ok(mut cache) = self.cache.lock() {
            cache.clear();
        }
    }

    /// Reads and readies `sheet`'s weapon models (those `worn`) on a
    /// thread, through the current module's resources where it has them, with
    /// the replacements that the mods of `area_data` have for them.
    fn load(
        &self,
        sheet: Sheet,
        worn: [Option<String>; 2],
        area_data: Arc<AreaData>,
    ) -> Option<Task<Result<Ready, String>>> {
        let resources = self.setup.resources.clone();
        if !resources.is_some() {
            return None;
        }
        let cache = self.cache.clone();
        let sabers = self.setup.sabers.clone();
        let blade_textures = self.setup.blade_textures.clone();
        Some(AsyncComputeTaskPool::get().spawn(async move {
            let started = Instant::now();
            let resolver = resources.get().ok_or("no resources")?;
            let found = {
                let mut cache = cache.lock().map_err(|_| "the model cache lock")?;
                weapons::sheet_models(&resolver, &mut cache, &sheet, &worn)?
            };
            if found.iter().all(Option::is_none) && sheet.weapons.iter().any(Option::is_some) {
                return Err(format!("no weapon model ({worn:?})"));
            }
            let mut models: Vec<Placed> = Vec::new();
            let slots = found.map(|ir| {
                let ir = ir?;
                models.push(Placed::at(ir, [0.0; 3]));
                Some(models.len() - 1)
            });
            let mut blades = Vec::new();
            let arms = weapons::arm(
                &mut models,
                &mut blades,
                slots,
                weapons::sheet_lightsabers(&sheet),
                &sabers,
                &mut Vec::new(),
            );
            let (mut textures, missing) = viewer::drawn_textures(&resolver, &area_data, &models);
            textures.extend(blade_textures);
            Ok(Ready {
                models,
                arms,
                blades,
                textures,
                missing,
                ms: started.elapsed().as_secs_f64() * 1000.0,
            })
        }))
    }
}

/// Each frame: characters whose sheets name other weapons than they hold
/// start loading them; loads done are spawned and handed on (`Rearms`). A
/// creature is looked at only once its sheet is in the snapshot (its
/// equipment changed).
#[allow(clippy::too_many_arguments)]
pub fn arm<H: RenderHub>(
    armory: ResMut<Armory>,
    presented: Res<PresentedSnapshot>,
    scene: (Res<SceneSwap>, Option<ResMut<ActiveScenes>>),
    roots: Query<Entity, With<SceneRoot>>,
    held: (ResMut<Rearms>, ResMut<LiveBlades>),
    commands: Commands,
    mut models: StaticSystemParam<H::Models>,
    facts: ResMut<DumpFacts>,
    expected: Option<Res<Expected>>,
) {
    let models = H::Models::models(&mut models);
    arm_with(
        armory, presented, scene, roots, held, commands, models, facts, expected,
    );
}

#[allow(clippy::too_many_arguments)]
fn arm_with(
    mut armory: ResMut<Armory>,
    presented: Res<PresentedSnapshot>,
    (swap, mut scenes): (Res<SceneSwap>, Option<ResMut<ActiveScenes>>),
    roots: Query<Entity, With<SceneRoot>>,
    (mut rearms, mut lives): (ResMut<Rearms>, ResMut<LiveBlades>),
    mut commands: Commands,
    models: &mut dyn SpawnModels,
    mut facts: ResMut<DumpFacts>,
    expected: Option<Res<Expected>>,
) {
    // The weapons of a new area are read with the area's own files.
    if scenes.as_deref().is_some_and(ActiveScenes::is_emptying) {
        return;
    }
    let armory = &mut *armory;
    // A new scene holds the composed weapons again; loads under way are
    // dropped with it. In the same scene the seats hold what they held, and in
    // one that the player left and came back to as well.
    let is_new = swap.generation != armory.generation && swap.scene;
    armory.generation = swap.generation;
    armory
        .elsewhere
        .follow(&mut armory.here, scenes.as_deref(), is_new);
    if is_new {
        // A creature that took another weapon while nobody saw it does not draw
        // it when the player comes back.
        armory.here.seen.clear();
    }
    armory.enter(swap.level.resources());
    let root = roots.iter().next();
    let scene = scenes.as_deref().and_then(ActiveScenes::primary);
    let armed = arm_scene(
        armory,
        (presented.0.current(), &swap.level),
        (scene, root, None),
        (&mut lives, &mut *models, &mut commands),
    );
    rearms.0.extend(armed);
    if let (Some(expected), Some(scenes)) = (expected.as_deref(), scenes.as_deref_mut()) {
        for (cell, root, coming) in expected.scenes(scenes) {
            let hidden = scenes.entry_mut(cell).and_then(|entry| entry.to_prepare());
            let Some(mut hidden) = hidden else {
                continue;
            };
            let HiddenScene { scene, lives, .. } = &mut hidden;
            // The list of that scene is the one at hand meanwhile.
            std::mem::swap(&mut armory.here, armory.elsewhere.of(cell));
            let armed = arm_scene(
                armory,
                (&coming.snapshot, &coming.level),
                (Some(&**scene), Some(root), Some(cell)),
                (lives, &mut *models, &mut commands),
            );
            std::mem::swap(&mut armory.here, armory.elsewhere.of(cell));
            armory
                .behind
                .extend(armed.into_iter().map(|rearm| (cell, rearm)));
        }
    }
    if !facts.wanted() {
        return;
    }
    let mut fact = serde_json::json!({
            "armed": armory.armed,
            "drawn": armory.drawn.kept.iter().map(|(owner, ms)| format!("{owner:?} at tick {ms}")).collect::<Vec<_>>(),
            "loading": armory.here.loading.len(),
            "last_load_ms": armory.last_ms,
            "holds": armory
                .here
                .holds
                .iter()
                .map(|(owner, holding)| (format!("{owner:?}"), holding))
                .collect::<BTreeMap<_, _>>(),
            "notes": armory.notes.kept,
    });
    for (key, dropped) in [
        ("drawn_dropped", armory.drawn.dropped),
        ("notes_dropped", armory.notes.dropped),
    ] {
        if dropped > 0 {
            fact[key] = dropped.into();
        }
    }
    facts.0.insert("armory".into(), fact);
}

/// Loads and spawns the weapons for the characters of `current`, a snapshot of `level`, in one
/// scene under its `root`. `hidden` is the scene's cell when the player does not see it yet.
/// `armory.here` is the list of this scene. Returns the characters whose weapons are spawned now.
fn arm_scene(
    armory: &mut Armory,
    (current, level): (&sim::Snapshot, &sim::Level),
    (scene, root, hidden): (
        Option<&crate::viewer::LoadedScene>,
        Option<Entity>,
        Option<RenderCell>,
    ),
    (lives, models, commands): (&mut LiveBlades, &mut dyn SpawnModels, &mut Commands),
) -> Vec<Rearm> {
    let objects = Instances::in_snapshot(level, current);
    let catalog = level.scripts().map(|library| library.items());
    let mut armed = Vec::new();
    for entity in &current.entities {
        let Some(sheet) = entity.sheet.as_ref() else {
            continue;
        };
        let owner = match entity.kind {
            Kind::Avatar(seat) => Owner::Seat(seat.0),
            Kind::Object(_, index) => Owner::Creature(index),
            _ => continue,
        };
        let worn = worn(current, &objects, catalog, (entity, sheet));
        let wanted = holding(sheet, &worn);
        // The exe plays the new wield's draw as a slot's weapon changes
        // (its equip handler; players' characters draw as JA's do).
        let changed = matches!(owner, Owner::Creature(_))
            && match armory.here.seen.get(&owner) {
                Some(was) if *was == wanted => false,
                _ => armory.here.seen.insert(owner, wanted.clone()).is_some(),
            };
        let held = armory.held(owner, || match owner {
            Owner::Seat(_) => holding(&armory.setup.composed, &[None, None]),
            Owner::Creature(index) => objects.get(index).map_or([None, None], composed_creature),
        });
        let underway = armory
            .here
            .loading
            .get(&owner)
            .map(|underway| &underway.holding);
        if wanted == *underway.unwrap_or(&*held) {
            continue;
        }
        if wanted == *held {
            // Back to what it holds before the other load came in.
            armory.here.loading.remove(&owner);
            continue;
        }
        if armory.here.failed.get(&owner) == Some(&wanted) {
            continue;
        }
        let area_data = scene.map_or_else(Arc::default, |scene| Arc::clone(&scene.area_data));
        if let Some(task) = armory.load(*sheet, worn, area_data) {
            let draws = changed
                || armory
                    .here
                    .loading
                    .get(&owner)
                    .is_some_and(|underway| underway.draws);
            armory.here.loading.insert(
                owner,
                Underway {
                    id: entity.id,
                    holding: wanted,
                    sheet: *sheet,
                    draws,
                    task,
                },
            );
        }
    }
    let (Some(root), Some(scene)) = (root, scene) else {
        return armed;
    };
    let done: Vec<Owner> = armory
        .here
        .loading
        .iter_mut()
        .filter_map(|(owner, underway)| underway.task.is_finished().then_some(*owner))
        .collect();
    for owner in done {
        let Some(Underway {
            id,
            holding,
            sheet,
            draws,
            task,
        }) = armory.here.loading.remove(&owner)
        else {
            continue;
        };
        let ready = match block_on(poll_once(task)) {
            Some(Ok(ready)) => ready,
            Some(Err(error)) => {
                warn!(target: "armory", ?owner, ?holding, %error, "weapon arm load failed");
                armory.notes.push(format!("{owner:?}: {error}"));
                armory.here.failed.insert(owner, holding);
                continue;
            }
            None => continue,
        };
        armory.here.holds.insert(owner, holding);
        // Each weapon takes the number of the body it is hung on
        // (`light_probes::Unowned`), so it is lit as the hand that holds it.
        let batch = Batch {
            unowned: true,
            hidden,
            ..Batch::default()
        };
        let mut spawner = models.spawner(
            (&ready.textures, Some(&scene.images)),
            scene.area_light(),
            batch,
        );
        // Out of the scene's model indices: never a body's or a room's.
        let spawned: Vec<(Entity, Vec<Entity>)> = ready
            .models
            .iter()
            .map(|placed| {
                let at = (root, Transform::IDENTITY);
                let placed = (placed, usize::MAX, !scene.lit);
                let (model, nodes) = spawner.model(commands, placed, at);
                // Shown once hung in a hand (`weapons::Wielded::draw`).
                commands.entity(model).insert(Visibility::Hidden);
                (model, nodes)
            })
            .collect();
        let first = spawner.live_blades(commands, lives, &ready.blades, &|model| spawned[model].0);
        // Their flip-books cycle (a mod's glowing vibroblade edge, a shipped
        // blade's) and their scrolling textures move.
        spawner.animate();
        let arms = ready.arms.map(|held| {
            held.map(|held| {
                let (root, nodes) = &spawned[held.model];
                held.spawned((*root, nodes), first)
            })
        });
        armory.armed += 1;
        if draws {
            armory.drawn.push((owner, current.tick));
        }
        armory.last_ms = ready.ms;
        for name in &ready.missing {
            warn!(target: "armory", ?owner, texture = %name, "weapon texture missing");
            armory.notes.push(format!("{owner:?}: no texture {name}"));
        }
        armed.push(Rearm {
            owner,
            id,
            sheet,
            arms,
            generation: armory.generation,
            draws,
        });
    }
    armed
}
