//! The players' bodies kept to what the presented snapshot says they are:
//! each seat's persona (`sim::persona`) in the body armour its character
//! wears, as `appearance.2da` dresses a creature (`persona::wear`). A seat
//! that puts on clothes or armour, or is given another persona (a joined
//! player, who loads before it knows the host's), is dressed again: its
//! body and head read on the task pool (`play::dress`), then added to the
//! scene and spawned under its root, and handed to `play_view` (`Redress`),
//! which hides the old body, hangs the seat's weapons in the new one's
//! hands and poses it from then on (`cast::Cast::redress`). What it now
//! wears goes to the run's bodies (`play::Redressed`), so the next
//! module's scene is composed with it.
//!
//! The rule is every character's (`made::guise` dresses any other creature
//! by it): its appearance's body by the item the snapshot says is in its
//! body slot (`Snapshot::worn`, `creature::resolve_appearance`); a seat's
//! body is dressed here because it carries the JA rig and the seat's gait.
//!
//! Render only: the sim decides who wears what, never these models.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::TextureIr;
use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use console::{DumpDue, DumpFacts};

use crate::active_scenes::RenderCell;
use crate::behind::Expected;
use crate::lifecycle::ModuleResolver;
use crate::model_spawn::{Batch, ModelsParam, RenderHub, SpawnModels};
use crate::net_join::Joined;
use crate::play::{Dressed, Redressed, Wear};
use crate::scene::{ActiveScenes, SceneRoot};
use crate::sim_host::{PresentedSnapshot, SceneSwap};
use crate::viewer::{LoadedScene, Placed};

/// What the wardrobe dresses with.
pub struct Setup {
    /// KOTOR 1's resources: the current module's (its own armour and
    /// bodies), else the base's (none: nothing dressed again).
    pub resources: ModuleResolver,
    /// The run's bodies, shared with its scenes' composing.
    pub dressed: Arc<Mutex<Redressed>>,
    /// The weapons every seat was composed holding.
    pub weapons: [Option<ModelIr>; 2],
    /// Whether each of those weapons is a lightsaber, `None` when that is
    /// not known (`weapons::arm`).
    pub weapon_sabers: [Option<bool>; 2],
    /// The bodies were named (`--body`): kept as named, never dressed.
    pub named: bool,
}

/// A seat dressed again, its body in the scene: for `play_view`.
pub struct Redress {
    pub seat: u8,
    /// The new body's model in the scene (its head after it).
    pub body: usize,
    /// Its fingers' hold (`cast::finger_hold`) and its clips out of a
    /// fight.
    pub hold: Vec<(String, [f32; 4])>,
    pub gait: crate::gait::GaitClips,
    /// What the engine plays on it (`acting::clips`).
    pub acted: Vec<(u16, std::sync::Arc<asset_odyssey::anim::AnimationIr>)>,
    /// The solver of its robe skirts and capes (`loose_parts::worn`).
    pub(crate) loose: Option<std::sync::Arc<crate::loose_parts::Model>>,
    pub head_arc_v: Option<f32>,
    pub head_rigid: crate::viewer::HeadRigid,
    /// The scene swap it was spawned in.
    pub generation: u32,
}

/// What a seat puts on, and the task that loads it.
type Underway = (Wear, Task<Result<Dressed, String>>);

#[derive(Resource)]
pub struct Wardrobe {
    setup: Setup,
    /// Each look's body, read once (`None`: it does not resolve).
    looks: BTreeMap<crate::headgear::SeatLook, Option<Wear>>,
    tables: asset_odyssey::tables::Tables,
    cache: Arc<Mutex<BTreeMap<String, Option<ModelIr>>>>,
    /// The robe and cape solvers made for those models.
    loose: Arc<Mutex<crate::loose_parts::Wearables>>,
    loading: BTreeMap<u8, Underway>,
    /// For `play_view`, until it hangs them.
    pub done: Vec<Redress>,
    /// The same for the scenes behind the doorways (`behind`), by their cells.
    loading_behind: BTreeMap<(RenderCell, u8), Underway>,
    pub done_behind: Vec<(RenderCell, Redress)>,
    dressings: usize,
    notes: Vec<String>,
}

impl Wardrobe {
    pub fn new(setup: Setup) -> Wardrobe {
        Wardrobe {
            setup,
            looks: BTreeMap::new(),
            tables: asset_odyssey::tables::Tables::default(),
            cache: Arc::default(),
            loose: Arc::default(),
            loading: BTreeMap::new(),
            done: Vec::new(),
            loading_behind: BTreeMap::new(),
            done_behind: Vec::new(),
            dressings: 0,
            notes: Vec::new(),
        }
    }

    /// Follows the scene into module `name`: its resources are read from
    /// then on, and nothing read in another module is kept.
    fn enter(&mut self, name: &str) {
        if !self.setup.resources.enter(name) {
            return;
        }
        self.looks.clear();
        self.tables = asset_odyssey::tables::Tables::default();
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Seat `seat`'s body as `snapshot` has it, if it has a persona, its
    /// headgear none while `hidden` (`headgear`).
    fn wanted(
        &mut self,
        (snapshot, tsl): (&sim::Snapshot, bool),
        seat: u8,
        hidden: crate::headgear::Hidden,
    ) -> Option<Wear> {
        let worn = crate::headgear::seat_look(snapshot, (sim::Seat(seat), tsl), hidden)?;
        if let Some(look) = self.looks.get(&worn) {
            return look.clone();
        }
        let resolver = self.setup.resources.get()?;
        let owner = |item: Option<&str>| item.and_then(|item| self.setup.resources.owner(item));
        let (armour_owner, owner) = (owner(worn.1.as_deref()), owner(worn.2.as_deref()));
        let look = crate::persona::wear(
            (&resolver, (armour_owner.as_deref(), owner.as_deref())),
            &mut self.tables,
            worn.clone(),
        );
        self.looks.insert(worn, look.clone());
        look
    }

    /// `wear` dressed, in an area whose `DefaultEnvMap` is `area_envmap`.
    fn load(
        &self,
        wear: Wear,
        area_envmap: Option<String>,
    ) -> Option<Task<Result<Dressed, String>>> {
        let resources = self.setup.resources.clone();
        let cache = self.cache.clone();
        let loose = self.loose.clone();
        Some(AsyncComputeTaskPool::get().spawn(async move {
            let resolver = resources.get().ok_or("no resources")?;
            let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
            let mut loose = loose.lock().unwrap_or_else(PoisonError::into_inner);
            crate::play::dress(
                &resolver,
                (&mut cache, &mut loose),
                &wear,
                ([0.0; 3], area_envmap.as_deref()),
            )
        }))
    }
}

/// Each frame, before `play_view` draws: seats whose body is not the one
/// the snapshot gives them start loading it; those loaded are spawned (see
/// the module documentation).
#[allow(clippy::too_many_arguments)]
pub fn dress<H: RenderHub>(
    wardrobe: ResMut<Wardrobe>,
    presented: Res<PresentedSnapshot>,
    scene: (Res<SceneSwap>, Option<ResMut<ActiveScenes>>),
    roots: Query<Entity, With<SceneRoot>>,
    mut models: StaticSystemParam<H::Models>,
    commands: Commands,
    dump: (ResMut<DumpFacts>, Res<DumpDue>),
    hides: (
        Option<Res<crate::settings::Settings>>,
        Res<crate::headgear::TalkHides>,
    ),
    behind: (Option<Res<Expected>>, Option<ResMut<Joined>>),
) {
    let models = H::Models::models(&mut models);
    dress_with(
        wardrobe, presented, scene, roots, models, commands, dump, hides, behind,
    );
}

#[allow(clippy::too_many_arguments)]
fn dress_with(
    mut wardrobe: ResMut<Wardrobe>,
    presented: Res<PresentedSnapshot>,
    (swap, mut scenes): (Res<SceneSwap>, Option<ResMut<ActiveScenes>>),
    roots: Query<Entity, With<SceneRoot>>,
    models: &mut dyn SpawnModels,
    mut commands: Commands,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
    (settings, talk): (
        Option<Res<crate::settings::Settings>>,
        Res<crate::headgear::TalkHides>,
    ),
    (expected, joined): (Option<Res<Expected>>, Option<ResMut<Joined>>),
) {
    let wardrobe = &mut *wardrobe;
    if wardrobe.setup.named {
        return;
    }
    wardrobe.enter(swap.level.name());
    let snapshot = presented.0.current();
    let tsl = swap.level.game() == sim::combat::passive::Game::Tsl;
    let hidden = |who: &str| {
        (settings.as_ref()).is_some_and(|settings| crate::headgear::hidden_in(settings, who))
            || talk.hides(who)
    };
    let dressed = wardrobe.setup.dressed.clone();
    let worn: Vec<Wear> = dressed
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .wears
        .clone();
    for (seat, now) in worn.iter().enumerate() {
        let seat = seat as u8;
        let Some(wanted) = wardrobe.wanted((snapshot, tsl), seat, &hidden) else {
            continue;
        };
        if wanted == *now {
            wardrobe.loading.remove(&seat);
            continue;
        }
        if wardrobe
            .loading
            .get(&seat)
            .is_some_and(|(wear, _)| *wear == wanted)
        {
            continue;
        }
        let Some(default_envmap) = scenes
            .as_deref()
            .and_then(ActiveScenes::primary)
            .map(|scene| scene.default_envmap.clone())
        else {
            continue;
        };
        if let Some(task) = wardrobe.load(wanted.clone(), default_envmap) {
            wardrobe.loading.insert(seat, (wanted, task));
        }
    }
    if let Some(root) = roots.iter().next() {
        let finished: Vec<u8> = wardrobe
            .loading
            .iter()
            .filter(|(_, (_, task))| task.is_finished())
            .map(|(&seat, _)| seat)
            .collect();
        for seat in finished {
            let Some((wear, task)) = wardrobe.loading.remove(&seat) else {
                continue;
            };
            match block_on(poll_once(task)) {
                Some(Ok(read)) => {
                    let Some(scene) = scenes.as_deref_mut().and_then(ActiveScenes::primary_mut)
                    else {
                        continue;
                    };
                    let body = spawn(
                        (seat, &wear, read),
                        (&wardrobe.setup, scene, root),
                        (&mut *models, &mut commands),
                    );
                    wardrobe.dressings += 1;
                    wardrobe.done.push(Redress {
                        generation: swap.generation,
                        ..body
                    });
                }
                Some(Err(error)) => wardrobe.notes.push(format!("{}: {error}", wear.body)),
                None => {}
            }
        }
    }
    if let (Some(expected), Some(scenes), Some(mut joined)) = (expected, scenes, joined)
        && !(expected.0.is_empty() && wardrobe.loading_behind.is_empty())
    {
        dress_behind(
            wardrobe,
            (&expected, scenes.into_inner(), &mut joined),
            (tsl, &hidden),
            (&mut *models, &mut commands),
        );
    }
    if dump_due.0 {
        facts.0.insert(
            "wardrobe".into(),
            serde_json::json!({
                "wears": worn.iter().map(|wear| format!("{} {} {:?} {:?} {:?}", wear.body, wear.head, wear.head_texture, wear.texture, wear.headgear)).collect::<Vec<_>>(),
                "loading": wardrobe.loading.keys().collect::<Vec<_>>(),
                "dressings": wardrobe.dressings,
                "notes": wardrobe.notes,
            }),
        );
    }
}

/// Seat `seat`'s new body (`read`) added to `scene` and spawned under
/// `root`, and kept for the scenes composed from now on.
fn spawn(
    (seat, wear, read): (u8, &Wear, Dressed),
    (setup, scene, root): (&Setup, &mut LoadedScene, Entity),
    spawning: (&mut dyn SpawnModels, &mut Commands),
) -> Redress {
    let (body, mut models, textures) = add_body((seat, read), (scene, root, None), spawning);
    // As a scene composes a seat: the weapons in the new body's hands,
    // where its own models put them.
    let weapons = crate::play::hang(&mut models, &setup.weapons, None);
    let mut dressed = setup.dressed.lock().unwrap_or_else(PoisonError::into_inner);
    dressed.models.insert(
        seat,
        crate::play::SeatModels {
            models,
            weapons,
            weapon_sabers: setup.weapon_sabers,
        },
    );
    dressed.textures.extend(textures);
    if let Some(now) = dressed.wears.get_mut(usize::from(seat)) {
        *now = wear.clone();
    }
    body
}

/// Dresses the seats in the scenes behind the doorways as they are dressed now. The player who
/// steps through then has the same clothes in the scene that comes in.
fn dress_behind(
    wardrobe: &mut Wardrobe,
    (expected, scenes, joined): (&Expected, &mut ActiveScenes, &mut Joined),
    (tsl, hidden): (bool, crate::headgear::Hidden),
    (models, commands): (&mut dyn SpawnModels, &mut Commands),
) {
    let behind = expected.scenes(scenes);
    let is_there = |cell: &RenderCell| behind.iter().any(|(there, ..)| there == cell);
    wardrobe
        .loading_behind
        .retain(|(cell, _), _| is_there(cell));
    for (cell, root, coming) in behind {
        let Some(entry) = scenes.entry_mut(cell) else {
            continue;
        };
        let Some(wears) = entry.sim_cell.and_then(|cell| joined.cells.wears_in(cell)) else {
            continue;
        };
        for (seat, now) in wears.iter_mut().enumerate() {
            let seat = seat as u8;
            let Some(wanted) = wardrobe.wanted((&coming.snapshot, tsl), seat, hidden) else {
                continue;
            };
            if wanted == *now {
                wardrobe.loading_behind.remove(&(cell, seat));
                continue;
            }
            let underway = wardrobe.loading_behind.get(&(cell, seat));
            if underway.is_none_or(|(wear, _)| *wear != wanted) {
                let envmap = entry.scene.default_envmap.clone();
                if let Some(task) = wardrobe.load(wanted.clone(), envmap) {
                    (wardrobe.loading_behind).insert((cell, seat), (wanted, task));
                }
                continue;
            }
            if !underway.is_some_and(|(_, task)| task.is_finished()) {
                continue;
            }
            let Some(prepared) = entry.to_prepare() else {
                continue;
            };
            let Some((wear, task)) = wardrobe.loading_behind.remove(&(cell, seat)) else {
                continue;
            };
            match block_on(poll_once(task)) {
                Some(Ok(read)) => {
                    let at = (&mut *prepared.scene, root, Some(cell));
                    let (body, ..) = add_body((seat, read), at, (&mut *models, &mut *commands));
                    wardrobe.dressings += 1;
                    wardrobe.done_behind.push((cell, body));
                }
                Some(Err(error)) => wardrobe.notes.push(format!("{}: {error}", wear.body)),
                None => {}
            }
            // One that does not load is not tried again in this scene.
            *now = wear;
        }
    }
}

/// Seat `seat`'s new body (`read`) added to `scene` and spawned under `root`,
/// with its models and textures as they were read. `hidden` is the scene's cell
/// when the player does not see it yet.
fn add_body(
    (seat, read): (u8, Dressed),
    (scene, root, hidden): (&mut LoadedScene, Entity, Option<RenderCell>),
    (spawning, commands): (&mut dyn SpawnModels, &mut Commands),
) -> (Redress, Vec<Placed>, BTreeMap<String, TextureIr>) {
    let Dressed {
        models,
        textures,
        hold,
        gait,
        acted,
        loose,
        head_arc_v,
        head_rigid,
        ..
    } = read;
    let first = scene.models.len();
    scene
        .models
        .extend(models.iter().cloned().map(|mut placed| {
            if let Some((body, _)) = &mut placed.hook {
                *body += first;
            }
            placed
        }));
    let batch = Batch {
        bakes: true,
        hidden,
        ..Batch::default()
    };
    let mut spawner = spawning.spawner((&textures, Some(&scene.images)), scene.area_light(), batch);
    let mut nodes = Vec::new();
    for n in first..scene.models.len() {
        let (_, its) = spawner.placed(
            commands,
            (&scene.models[n], n, !scene.lit),
            (root, &nodes, first),
        );
        nodes.push(its);
    }
    drop(spawner);
    scene.retain_runtime_textures_ref(&textures);
    let body = Redress {
        seat,
        body: first,
        hold,
        gait,
        acted,
        loose,
        head_arc_v,
        head_rigid,
        generation: 0,
    };
    (body, models, textures)
}
