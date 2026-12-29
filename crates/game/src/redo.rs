//! Load-time work redone in the running program, without loading the area
//! again: the redo paths.
//!
//! A redo is asked by its kind (`RedoKind`), through `Redos::ask` or the
//! `Redo` message, by whatever wants it: kjk Studio's agent link and its
//! watcher of the area's remaster files today, a live number of the Rust
//! code later. `Redos` counts the redos asked and finished of each kind, so
//! a script waits for a count and not for a sleep.
//!
//! `RedoKind::Scene` spawns every entity of the loaded area again from the
//! scene already loaded (`scene::ActiveScenes`), as a draw does, with
//! nothing read from the install or the mods.
//!
//! `RedoKind::Walls` shapes the rock walls again (`wall_bake::bake_rooms`)
//! on a thread of the compute pool, from the room meshes the loaded scene
//! holds and the rock and ground files as they are now. The new shapes
//! then take the place of the old ones in the scene's walls, with the same
//! pictures, and the scene is spawned again. The shapes are kept in memory
//! only: no bake file is written. A redo of the walls asked while one
//! shapes waits for it, and the redos of the walls that wait start as one.
//!
//! `RedoKind::Materials` writes the area's shared shader data again: the
//! rock's numbers, read again from its file, and its pictures when their
//! files changed, the ground's numbers and pictures, and the built
//! materials' entries, pictures and wear maps. No entity is
//! spawned again, so the ray tracing structures stay as they are. The
//! materials each entity was spawned with stay as well.
//!
//! `RedoKind::Ground` makes the area's ground again (`viewer::GroundJob`)
//! on a thread of the compute pool, from its ground file as it is now, the
//! rooms' walk faces and the plants standing now. The new ground is
//! uploaded as `RedoKind::Materials` uploads, with nothing spawned again,
//! unless its list of textures changed: the spawn reads that list, so the
//! scene is then spawned again.
//!
//! A redo is finished on the first frame at which what it asked has run
//! and, when the rays are traced (`ray_structures`), the rooms' merged ray
//! tracing structures were built again after the spawn. Until then the
//! rooms cast no ray-traced shadow, so a picture would be wrong. A picture
//! asked while a redo runs waits for it (`picture`). A redo that cannot
//! run, or that waited `WAIT_LIMIT` for its structures, is finished with
//! why.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future};

use crate::scene::ActiveScenes;
use crate::viewer::LoadedScene;
use crate::vram_pool::StreamSlotAllocator;

/// What a redo does again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum RedoKind {
    /// Every entity of the loaded area spawned again from the loaded scene.
    Scene,
    /// The rock walls shaped again, then the scene spawned again.
    Walls,
    /// The area's shared shader data written again (`AreaUploads`).
    Materials,
    /// The area's ground made again, then uploaded.
    Ground,
}

/// Every kind, in a fixed order.
pub const KINDS: [RedoKind; 4] = [
    RedoKind::Scene,
    RedoKind::Walls,
    RedoKind::Materials,
    RedoKind::Ground,
];

impl RedoKind {
    /// Its name, as the agent link's `redo` takes it and `Redos::report`
    /// gives it.
    pub fn name(self) -> &'static str {
        match self {
            RedoKind::Scene => "scene",
            RedoKind::Walls => "walls",
            RedoKind::Materials => "materials",
            RedoKind::Ground => "ground",
        }
    }

    /// The kind named `name`.
    pub fn named(name: &str) -> Option<RedoKind> {
        KINDS.into_iter().find(|kind| kind.name() == name)
    }
}

/// Changed to have the area's shared shader data uploaded again: the
/// rock's and the ground's numbers, and their pictures when the scene
/// holds other pictures than the last upload.
#[derive(Resource, Default)]
pub struct AreaUploads(pub u64);

/// A redo asked by a message, for code that has no `Redos` at hand.
#[derive(Message, Clone, Copy, Debug)]
pub struct Redo(pub RedoKind);

/// How long a redo waits for its spawn, and then for the rooms' ray
/// tracing structures, before it is counted finished with a note. Each
/// wait counts from the start of its own stage.
const WAIT_LIMIT: Duration = Duration::from_secs(30);

/// The scene a redo's work was made for: its light probes, which only a
/// draw makes, so a scene drawn again holds others. The walls' and the
/// materials' swaps check it, and not the walls they started from, so a
/// redo of the materials may swap the walls while a redo of the walls
/// shapes them.
fn drawn(scene: &LoadedScene) -> Weak<crate::light_probes::AreaProbes> {
    Arc::downgrade(&scene.probes)
}

/// Whether `scene` is the scene `token` was taken from (`drawn`).
fn same_scene(scene: &LoadedScene, token: &Weak<crate::light_probes::AreaProbes>) -> bool {
    std::ptr::eq(Arc::as_ptr(&scene.probes), token.as_ptr())
}

/// Why a scene cannot be spawned again (`ActiveScenes::respawn_primary`).
const NO_SPAWN: &str = "no area is loaded, or its textures left main memory after they reached \
     the graphics card. Load the area again to see the change, or make it in kjk Studio, which \
     keeps the textures";

/// How many outcomes `Redos` keeps.
const KEPT: usize = 20;

/// The frames a room list must stand still before its structures are built
/// (`ray_structures::STABLE_FRAMES`).
const STABLE_FRAMES: u32 = 30;

/// The rock walls' shapes made on another thread, or why not.
type Shaping = Task<Result<crate::wall_bake::WallShapes, String>>;

/// The rock walls made again from the rock's file on another thread, none
/// when the area's mods have no rock file now, or why not.
type Remaking = Task<Result<Option<crate::surface_walls::AreaWalls>, String>>;

/// The area's ground made again on another thread, none when no mod has a
/// ground file for it now, or why not.
type Grounding = Task<Result<Option<Arc<crate::ground::AreaGround>>, String>>;

/// How a running redo stands.
enum Stage {
    /// Making the ground again, for the area the scene drew then.
    Grounding {
        task: Grounding,
        area: Weak<asset_odyssey::module::AreaIr>,
    },
    /// Making the walls again from the rock's file, for the scene drawn
    /// then (`drawn`).
    Remaking {
        task: Remaking,
        scene: Weak<crate::light_probes::AreaProbes>,
    },
    /// The shared shader data asked to be uploaded again, this many frames
    /// ago.
    Upload { frames: u32 },
    /// Shaping the walls, for the scene drawn then (`drawn`).
    Shaping {
        task: Shaping,
        scene: Weak<crate::light_probes::AreaProbes>,
    },
    /// Asked, waiting for its spawn, which was asked when the scene count
    /// (`scene::spawns`) was this.
    Spawn { spawns: u64 },
    /// Spawned, waiting for the rooms' structures, which had been built
    /// this many times (`render_options::room_builds`), this many frames ago.
    Rays { builds: u64, frames: u32 },
}

/// A redo that runs.
struct Running {
    kind: RedoKind,
    /// The numbers of the redos of its kind it stands for: a redo asked
    /// while one of its kind waits for its spawn joins it.
    numbers: Vec<u32>,
    started: Instant,
    stage: Stage,
    /// When its stage began. `WAIT_LIMIT` counts from it, so a long shaping
    /// does not use up the wait for the spawn and the structures.
    since: Instant,
    /// The rooms' ray tracing structures' build it waited for, by its
    /// number since the run started, and how many frames it waited after
    /// the spawn (`render_options::room_builds`). None when the rays are
    /// not traced.
    waited: Option<(u64, u32)>,
}

/// What became of a redo.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub kind: RedoKind,
    /// Its number among the redos of its kind, from 1.
    pub number: u32,
    /// From its start to its finish, in milliseconds.
    pub ms: u64,
    /// Why it did not run, or what it waited for in vain.
    pub error: Option<String>,
    /// The rooms' ray tracing structures' build it waited for, and the
    /// frames it waited after the spawn, when the rays are traced.
    pub waited: Option<(u64, u32)>,
}

/// The redos asked, running and finished.
#[derive(Resource, Default)]
pub struct Redos {
    asked: BTreeMap<RedoKind, u32>,
    finished: BTreeMap<RedoKind, u32>,
    /// Asked and not started yet.
    waiting: Vec<(RedoKind, u32)>,
    running: Vec<Running>,
    last: VecDeque<Outcome>,
}

impl Redos {
    /// Asks a redo of `kind`, and gives its number among the redos of its
    /// kind. It starts at the next frame.
    pub fn ask(&mut self, kind: RedoKind) -> u32 {
        let number = self.asked.entry(kind).or_insert(0);
        *number += 1;
        self.waiting.push((kind, *number));
        *number
    }

    /// How many redos of `kind` were asked.
    pub fn asked(&self, kind: RedoKind) -> u32 {
        self.asked.get(&kind).copied().unwrap_or(0)
    }

    /// How many redos of `kind` are finished, failed ones too.
    pub fn finished(&self, kind: RedoKind) -> u32 {
        self.finished.get(&kind).copied().unwrap_or(0)
    }

    /// How many redos of every kind have finished.
    pub fn finished_all(&self) -> u32 {
        self.finished.values().sum()
    }

    /// Whether a redo is asked or running.
    pub fn busy(&self) -> bool {
        !self.waiting.is_empty() || !self.running.is_empty()
    }

    /// The latest outcomes, oldest first.
    pub fn outcomes(&self) -> impl Iterator<Item = &Outcome> {
        self.last.iter()
    }

    /// The redos as kjk Studio's `live.json` shows them: the counts asked
    /// and finished by kind, the kinds running, and the latest outcomes.
    pub fn report(&self) -> serde_json::Value {
        let counts = |of: &BTreeMap<RedoKind, u32>| -> serde_json::Map<String, serde_json::Value> {
            of.iter()
                .map(|(kind, n)| (kind.name().to_string(), serde_json::json!(n)))
                .collect()
        };
        let running: Vec<&str> = (self.waiting.iter().map(|(kind, _)| kind.name()))
            .chain(self.running.iter().map(|running| running.kind.name()))
            .collect();
        serde_json::json!({
            "asked": counts(&self.asked),
            "finished": counts(&self.finished),
            "running": running,
            "last": self.last.iter().map(|outcome| serde_json::json!({
                "kind": outcome.kind.name(),
                "n": outcome.number,
                "ms": outcome.ms,
                "error": outcome.error,
                "rays": outcome.waited.map(|(build, frames)| serde_json::json!({"build": build, "frames": frames})),
            })).collect::<Vec<_>>(),
        })
    }

    fn finish(&mut self, running: &Running, error: Option<String>) {
        let ms = running.started.elapsed().as_millis() as u64;
        for &number in &running.numbers {
            *self.finished.entry(running.kind).or_insert(0) += 1;
            match (&error, running.waited) {
                (None, Some((build, frames))) => info!(
                    "redo {} {number} took {ms} ms, with the rooms' ray tracing structures built again (build {build}, {frames} frames after the spawn)",
                    running.kind.name()
                ),
                (None, None) => info!("redo {} {number} took {ms} ms", running.kind.name()),
                (Some(why), _) => warn!(
                    "redo {} {number} ended after {ms} ms: {why}",
                    running.kind.name()
                ),
            }
            self.last.push_back(Outcome {
                kind: running.kind,
                number,
                ms,
                error: error.clone(),
                waited: running.waited,
            });
        }
        while self.last.len() > KEPT {
            self.last.pop_front();
        }
    }
}

/// Starts the redos asked: a scene redo asks for the primary cell's scene to
/// be spawned again (`ActiveScenes::respawn_primary`), which happens this
/// frame.
fn start(
    mut redos: ResMut<Redos>,
    mut messages: MessageReader<Redo>,
    (mut scenes, mut slots): (
        Option<ResMut<ActiveScenes>>,
        Option<ResMut<StreamSlotAllocator>>,
    ),
    mut uploads: ResMut<AreaUploads>,
) {
    for Redo(kind) in messages.read() {
        redos.ask(*kind);
    }
    if redos.waiting.is_empty() {
        return;
    }
    let shaping = (redos.running.iter()).any(|r| matches!(r.stage, Stage::Shaping { .. }));
    let mut walls = Vec::new();
    for (kind, number) in std::mem::take(&mut redos.waiting) {
        match kind {
            RedoKind::Scene => {
                let running = Running {
                    kind,
                    numbers: vec![number],
                    started: Instant::now(),
                    since: Instant::now(),
                    waited: None,
                    stage: Stage::Spawn {
                        spawns: crate::scene::spawns(),
                    },
                };
                ask_spawn(
                    &mut redos,
                    running,
                    scenes.as_deref_mut(),
                    slots.as_deref_mut(),
                );
            }
            RedoKind::Walls => walls.push(number),
            RedoKind::Ground => {
                let running = Running {
                    kind,
                    numbers: vec![number],
                    started: Instant::now(),
                    since: Instant::now(),
                    waited: None,
                    stage: Stage::Upload { frames: 0 },
                };
                let job = (scenes.as_deref().and_then(ActiveScenes::primary))
                    .ok_or_else(|| "no area is loaded".to_string())
                    .and_then(crate::viewer::GroundJob::new);
                match job {
                    Ok(job) => {
                        let area = job.area();
                        let task = AsyncComputeTaskPool::get().spawn(async move { job.run() });
                        redos.running.push(Running {
                            stage: Stage::Grounding { task, area },
                            ..running
                        });
                    }
                    Err(why) => redos.finish(&running, Some(why)),
                }
            }
            RedoKind::Materials => {
                let mut running = Running {
                    kind,
                    numbers: vec![number],
                    started: Instant::now(),
                    since: Instant::now(),
                    waited: None,
                    stage: Stage::Upload { frames: 0 },
                };
                match (scenes.as_deref().and_then(ActiveScenes::primary)).map(remake_walls) {
                    Some(Some(stage)) => {
                        running.stage = stage;
                        redos.running.push(running);
                    }
                    Some(None) => {
                        uploads.0 += 1;
                        redos.running.push(running);
                    }
                    None => redos.finish(&running, Some("no area is loaded".into())),
                }
            }
        }
    }
    if walls.is_empty() {
        return;
    }
    if shaping {
        // One shaping at a time: these start when it is done.
        (redos.waiting).extend(walls.into_iter().map(|number| (RedoKind::Walls, number)));
        return;
    }
    let mut running = Running {
        kind: RedoKind::Walls,
        numbers: walls,
        started: Instant::now(),
        since: Instant::now(),
        stage: Stage::Spawn { spawns: 0 },
        waited: None,
    };
    match (scenes.as_deref().and_then(ActiveScenes::primary)).map(shape_walls) {
        Some(Ok(stage)) => {
            running.stage = stage;
            redos.running.push(running);
        }
        Some(Err(why)) => redos.finish(&running, Some(why)),
        None => redos.finish(&running, Some("no area is loaded".into())),
    }
}

/// Puts `running` to wait for the scene spawned again, which it asks, or
/// joins it to a redo of its kind that waits for that already.
fn ask_spawn(
    redos: &mut Redos,
    mut running: Running,
    scenes: Option<&mut ActiveScenes>,
    slots: Option<&mut StreamSlotAllocator>,
) {
    let joined = (redos.running.iter_mut())
        .find(|r| r.kind == running.kind && matches!(r.stage, Stage::Spawn { .. }));
    if let Some(joined) = joined {
        joined.numbers.append(&mut running.numbers);
        return;
    }
    running.stage = Stage::Spawn {
        spawns: crate::scene::spawns(),
    };
    match scenes.and_then(|scenes| scenes.respawn_primary(slots)) {
        Some(_) => redos.running.push(running),
        None => redos.finish(&running, Some(NO_SPAWN.into())),
    }
}

/// Starts making the walls of `scene`'s area again from the rock's file on
/// a thread of the compute pool. Their pictures are read again only when
/// their files changed. None when the area has no rock walls.
fn remake_walls(scene: &LoadedScene) -> Option<Stage> {
    let loaded = scene;
    let walls = Arc::clone(loaded.walls.as_ref()?);
    let area_data = Arc::clone(&loaded.area_data);
    let token = drawn(scene);
    let task = AsyncComputeTaskPool::get().spawn(async move {
        let Some(rock) = area_data.rock()? else {
            return Ok(None);
        };
        let bark = area_data.bark()?;
        if let Some(mut fresh) = walls.with_rock(rock).and_then(|w| w.with_bark(bark)) {
            fresh.look = area_data.shading_logged();
            return Ok(Some(fresh));
        }
        let fresh = (area_data.walls())
            .ok_or("the rock's file or its pictures do not read, so the walls are kept")?;
        Ok(Some(crate::surface_walls::AreaWalls::clone(&fresh)))
    });
    Some(Stage::Remaking { task, scene: token })
}

/// Starts shaping the walls of `scene`'s area on a thread of the compute
/// pool, from a copy of its rooms' placed models.
fn shape_walls(scene: &LoadedScene) -> Result<Stage, String> {
    let loaded = scene;
    if loaded.walls.is_none() {
        return Err("the area has no rock walls".into());
    }
    let mut models = Vec::new();
    let rooms: Vec<crate::viewer::RoomView> = (loaded.rooms.iter())
        .map(|room| crate::viewer::RoomView {
            name: room.name.clone(),
            model: room.model.map(|index| {
                models.push(loaded.models[index].clone());
                models.len() - 1
            }),
            visible: Vec::new(),
            sees_all: room.sees_all,
            // The shaping cuts the rock by its distance to the walkable
            // ground (`wall_shape::AreaShape::walkable`).
            floor: room.floor.clone(),
            floor_error: None,
        })
        .collect();
    let area_data = Arc::clone(&loaded.area_data);
    let area = area_data.area().to_string();
    let task = AsyncComputeTaskPool::get().spawn(async move {
        let (bake, report) = crate::wall_bake::bake_rooms(&rooms, &models, &area_data)?;
        info!(
            "redo walls: shaped {} meshes and {} corners in {:.0} ms",
            report.meshes,
            report.corners,
            report.build_ms + report.shape_ms
        );
        let rock = area_data
            .rock()?
            .ok_or("no mod of the profile has a rock material file")?;
        Ok(crate::wall_bake::WallShapes::of_bake(
            &area,
            &rock.textures,
            &rock.except,
            bake,
        ))
    });
    Ok(Stage::Shaping {
        task,
        scene: drawn(scene),
    })
}

/// Moves the running redos on, and counts those whose frame is drawn.
fn follow(
    mut redos: ResMut<Redos>,
    (mut scenes, mut slots): (
        Option<ResMut<ActiveScenes>>,
        Option<ResMut<StreamSlotAllocator>>,
    ),
    mut uploads: ResMut<AreaUploads>,
) {
    if redos.running.is_empty() {
        return;
    }
    let traced = crate::render_options::traced_in_shaders();
    let builds = crate::render_options::room_builds();
    let mut done = Vec::new();
    let mut spawn = Vec::new();
    let mut scene = scenes
        .as_mut()
        .and_then(|scenes| scenes.bypass_change_detection().primary_mut());
    for (at, running) in redos.running.iter_mut().enumerate() {
        let late = running.since.elapsed() > WAIT_LIMIT;
        match &mut running.stage {
            Stage::Remaking { task, scene: token } => {
                let Some(made) = block_on(future::poll_once(task)) else {
                    continue;
                };
                let swapped = made.and_then(|fresh| {
                    let scene = scene.as_deref_mut().ok_or("no area is loaded")?;
                    if !same_scene(scene, token) {
                        return Err(
                            "the area was drawn again while its walls were made again".into()
                        );
                    }
                    let held = (scene.walls.as_ref()).ok_or("the area has no rock walls now")?;
                    let fresh = fresh.map(|mut fresh| {
                        // Kept from the scene, as a redo of the walls may have
                        // shaped them meanwhile.
                        fresh.shapes = held.shapes.clone();
                        fresh.floor_glow = held.floor_glow;
                        Arc::new(fresh)
                    });
                    // Not a change of the scene: nothing is spawned again.
                    scene.walls = fresh;
                    Ok(())
                });
                match swapped {
                    Ok(()) => {
                        uploads.0 += 1;
                        running.stage = Stage::Upload { frames: 0 };
                        running.since = Instant::now();
                    }
                    Err(why) => done.push((at, Some(why))),
                }
            }
            Stage::Grounding { task, area } => {
                let Some(made) = block_on(future::poll_once(task)) else {
                    continue;
                };
                let swapped = made.and_then(|fresh| {
                    let scene = scene.as_deref_mut().ok_or("no area is loaded")?;
                    let same = (scene.area_source.as_ref()).is_some_and(|source| {
                        std::ptr::eq(Arc::as_ptr(&source.area), area.as_ptr())
                    });
                    if !same {
                        return Err(
                            "the area was drawn again while its ground was made again".into()
                        );
                    }
                    let textures = |ground: Option<&Arc<crate::ground::AreaGround>>| {
                        ground.map(|g| g.ground.textures.clone())
                    };
                    let respawn = textures(scene.ground.as_ref()) != textures(fresh.as_ref());
                    // The spawn reads the ground's textures.
                    scene.ground = fresh;
                    Ok(respawn)
                });
                match swapped {
                    Ok(true) => spawn.push(at),
                    Ok(false) => {
                        uploads.0 += 1;
                        running.stage = Stage::Upload { frames: 0 };
                        running.since = Instant::now();
                    }
                    Err(why) => done.push((at, Some(why))),
                }
            }
            Stage::Upload { frames } => {
                // Finished once the frame that uploads has run.
                if *frames >= 1 {
                    done.push((at, None));
                }
                *frames += 1;
            }
            Stage::Shaping { task, scene: token } => {
                let Some(shaped) = block_on(future::poll_once(task)) else {
                    continue;
                };
                match shaped.and_then(|shapes| swap_walls(scene.as_deref_mut(), token, shapes)) {
                    Ok(()) => spawn.push(at),
                    Err(why) => done.push((at, Some(why))),
                }
            }
            Stage::Spawn { spawns } if crate::scene::spawns() > *spawns => {
                running.stage = Stage::Rays { builds, frames: 0 };
                running.since = Instant::now();
            }
            Stage::Spawn { .. } if late => done.push((
                at,
                Some(format!(
                    "the scene was not spawned again within {} s",
                    WAIT_LIMIT.as_secs()
                )),
            )),
            Stage::Spawn { .. } => {}
            Stage::Rays {
                builds: before,
                frames,
            } => {
                let built = builds > *before && *frames >= STABLE_FRAMES;
                if traced && built {
                    running.waited = Some((builds, *frames));
                }
                if !traced || built {
                    done.push((at, None));
                } else if late {
                    done.push((
                        at,
                        Some(format!(
                            "the rooms' ray tracing structures were not built again within {} s",
                            WAIT_LIMIT.as_secs()
                        )),
                    ));
                } else {
                    *frames += 1;
                }
            }
        }
    }
    // The walls and the ground swapped in wait for the scene spawned again.
    let respawned = spawn.is_empty()
        || (scenes.as_mut())
            .and_then(|scenes| scenes.respawn_primary(slots.as_deref_mut()))
            .is_some();
    for at in spawn {
        if !respawned {
            done.push((at, Some(NO_SPAWN.into())));
            continue;
        }
        redos.running[at].stage = Stage::Spawn {
            spawns: crate::scene::spawns(),
        };
        redos.running[at].since = Instant::now();
    }
    done.sort_by_key(|(at, _)| *at);
    for (at, error) in done.into_iter().rev() {
        let running = redos.running.remove(at);
        redos.finish(&running, error);
    }
}

/// Puts `shapes` in the place of the scene's walls' shapes, when the scene
/// is still the one they were shaped for (`token`). The caller then asks for
/// the scene to be spawned again.
fn swap_walls(
    scene: Option<&mut LoadedScene>,
    token: &Weak<crate::light_probes::AreaProbes>,
    shapes: crate::wall_bake::WallShapes,
) -> Result<(), String> {
    let scene = scene.ok_or("no area is loaded")?;
    if !same_scene(scene, token) {
        return Err("the area was drawn again while its walls were shaped".into());
    }
    let held = (scene.walls.as_ref()).ok_or("the area has no rock walls now")?;
    let mut fresh = (**held).clone();
    fresh.shapes = Some(Arc::new(shapes));
    scene.walls = Some(Arc::new(fresh));
    Ok(())
}

/// The redo paths' resource, message and systems, and the flora's two
/// resources that a redraw of the plants changes (`grass_load`).
pub struct RedoPlugin;

impl Plugin for RedoPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Redos>()
            .init_resource::<AreaUploads>()
            .init_resource::<crate::grass_load::FloraRedraw>()
            .init_resource::<crate::grass_load::FloraView>()
            .init_resource::<crate::hanging::HangingView>()
            .add_message::<Redo>()
            .add_systems(PreUpdate, start)
            .add_systems(Last, follow);
    }
}
