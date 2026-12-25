//! Spawns a hidden cell (`kjk_game::active_scenes`) without a slow frame.
//!
//! Another thread makes the images, the materials and the meshes of the cell,
//! and the commands that spawn its entities (`spawn::build_cell`). The main
//! thread then puts them into the world in parts, over many frames. It uses at
//! most `HardwareBudget::spawn_slice` of each frame. The cell is
//! `ResidentHidden` from the frame with its last part.
//!
//! A cell that is shown before that gets all its remaining parts in one frame.
//! The loading screen is up then.
//!
//! **When video memory is short**, a hidden cell waits for [`WAITS_FOR_ROOM`]
//! frames, in which the game drops textures that nobody uses (`vram_pressure`).
//! When that is not enough, the cell is turned away with all its parts
//! (`ActiveScenes::turn_away`). A hidden cell never makes the scene that is shown
//! look worse, and it never waits half placed.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bevy::asset::Asset;
use bevy::ecs::entity::{EntityNotSpawnedError, RemoteAllocator};
use bevy::ecs::world::CommandQueue;
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};

use kjk_game::active_scenes::{ActiveScenes, CellRenderState, RenderCell};
use kjk_game::asset_shelf::{Group, Kept, Shelf};
use kjk_game::dangly::{Dangly, SwaySlots};
use kjk_game::hardware_budget::{HardwareBudget, Slice};
use kjk_game::video_memory::{self, Pressure};
use kjk_game::viewer::LoadedScene;
use kjk_game::vram_pool::{AssetTexturePool, image_vram_bytes, mesh_vram_bytes};

use crate::cell_streamer::AdoptedStage;
use crate::material::OdysseyMaterial;
use crate::saber_capsule::{CapsuleMaterial, Looks};
use crate::spawn::{
    BuiltCell, CellSite, LateSway, ModelAssets, Out, Stores, Sway, build_cell, fill_cutouts,
};

/// The most frames in a row for which a hidden cell waits for video memory.
/// `vram_pressure::enforce_vram_pressure` frees memory every eighth frame, and the
/// driver reports it a few frames later.
pub(crate) const WAITS_FOR_ROOM: usize = 32;

/// The hidden cell that is spawned in parts now. Without this resource, a
/// hidden cell is spawned in one frame.
#[derive(Resource)]
pub(crate) struct SpawnJobs {
    ids: RemoteAllocator,
    /// The ids of ended jobs (`Loan`).
    returned: Arc<Mutex<Vec<Entity>>>,
    job: Option<Job>,
    /// A cell that could not be made on another thread. It is spawned in one
    /// frame.
    at_once: Option<RenderCell>,
}

struct Job {
    cell: RenderCell,
    /// The lighting mode its materials are made for.
    enhanced: bool,
    work: Work,
}

enum Work {
    Making(Task<Option<Made>>),
    Placing(Box<Made>),
}

/// A cell as the other thread made it, without the parts that are in the world
/// already.
struct Made {
    built: BuiltCell,
    pool: AssetTexturePool,
    images: VecDeque<(Handle<Image>, Image)>,
    steps: VecDeque<Step>,
    parts: usize,
    /// The bytes that all its parts take on the graphics card.
    bytes: u64,
    frames: usize,
    /// For how many frames in a row there was no room for it.
    waited: usize,
    /// The most time that the parts of one frame took, and that one part took.
    longest: Duration,
    longest_part: Duration,
    _loan: Loan,
}

/// Entities and assets that come into the world in the same frame.
struct Step {
    meshes: Group<Mesh>,
    materials: Group<OdysseyMaterial>,
    bindposes: Group<SkinnedMeshInverseBindposes>,
    buffers: Group<ShaderBuffer>,
    capsules: Group<CapsuleMaterial>,
    sways: Vec<LateSway>,
    commands: CommandQueue,
}

impl FromWorld for SpawnJobs {
    fn from_world(world: &mut World) -> SpawnJobs {
        SpawnJobs {
            ids: world.entity_allocator().build_remote_allocator(),
            returned: Arc::default(),
            job: None,
            at_once: None,
        }
    }
}

impl SpawnJobs {
    /// Whether the hidden cell `cell` is spawned in parts.
    pub fn takes(&self, cell: RenderCell) -> bool {
        self.at_once != Some(cell)
    }

    pub fn is_busy(&self) -> bool {
        self.job.is_some()
    }

    /// Whether `cell` is made or placed now.
    pub fn works_on(&self, cell: RenderCell) -> bool {
        self.job.as_ref().is_some_and(|job| job.cell == cell)
    }

    /// Starts to make a cell on another thread. The images that `pool` and
    /// `adopted` have are used again.
    pub fn begin(
        &mut self,
        loaded: &Arc<LoadedScene>,
        site: CellSite,
        (assets, pool): (&mut ModelAssets, Option<&mut AssetTexturePool>),
        adopted: Option<AdoptedStage>,
    ) {
        let list = PartList::new(assets, self);
        let (images, _) = assets.split();
        let mut kept = Kept::of(images);
        let mut aside = AssetTexturePool::aside();
        if let Some(pool) = pool {
            for (name, texture) in &loaded.textures {
                for (key, handle, bytes) in
                    (loaded.images).find_in_pool((name, texture), images, pool)
                {
                    aside.register_live(key, handle.id(), bytes);
                    kept.lend(handle, bytes);
                }
            }
        }
        for staged in adopted.into_iter().flat_map(|adopted| adopted.handles) {
            kept.lend(staged.handle, staged.bytes);
        }
        let scene = loaded.clone();
        self.job = Some(Job {
            cell: site.cell,
            enhanced: site.enhanced,
            work: Work::Making(
                AsyncComputeTaskPool::get()
                    .spawn(async move { make(scene, site, (kept, aside), list) }),
            ),
        });
    }

    /// The cell, once all its parts are in the world. Its images that the
    /// texture pool may keep are in the second value.
    pub fn take_placed(&mut self, cell: RenderCell) -> Option<(BuiltCell, AssetTexturePool)> {
        let job = self.job.take_if(|job| {
            job.cell == cell && matches!(&job.work, Work::Placing(made) if made.is_placed())
        })?;
        let Work::Placing(mut made) = job.work else {
            return None;
        };
        made.built.note_parts(serde_json::json!({
            "parts": made.parts,
            "frames": made.frames,
            "longest_ms": made.longest.as_secs_f64() * 1000.0,
            "longest_part_ms": made.longest_part.as_secs_f64() * 1000.0,
        }));
        Some((made.built, made.pool))
    }

    fn place(&mut self, world: &mut World) {
        self.free_returned_ids(world);
        let Some(job) = &mut self.job else {
            return;
        };
        let enhanced = (world.get_resource::<kjk_game::rolloff::LightingMode>())
            .is_some_and(|mode| mode.enhanced());
        let mut scenes = world.resource_mut::<ActiveScenes>();
        let entry = scenes.entry_mut(job.cell);
        let hidden = match entry.as_ref().map(|entry| entry.state) {
            Some(CellRenderState::PendingSpawn { hidden }) if job.enhanced == enhanced => hidden,
            // The cell is gone, or its materials are for the other lighting
            // mode. In the second case it is made again.
            state => {
                let made_again = matches!(state, Some(CellRenderState::PendingSpawn { .. }));
                let root = (entry.filter(|_| made_again)).and_then(|entry| entry.root.take());
                self.job = None;
                if let Some(root) = root {
                    world.despawn(root);
                }
                return;
            }
        };
        if let Work::Making(task) = &mut job.work {
            let made = if hidden {
                let Some(made) = block_on(poll_once(task)) else {
                    return;
                };
                made
            } else {
                block_on(task)
            };
            let Some(made) = made else {
                warn!(
                    "cell {:?} needs more entities than another thread can make",
                    job.cell
                );
                self.at_once = Some(job.cell);
                self.job = None;
                return;
            };
            job.work = Work::Placing(Box::new(made));
        }
        let Work::Placing(made) = &mut job.work else {
            return;
        };
        if hidden && !made.has_room() {
            if made.waited > WAITS_FOR_ROOM {
                info!(
                    target: "video_memory",
                    "cell {:?} needs {} MiB and does not fit, {} of its {} parts were placed",
                    job.cell,
                    made.bytes >> 20,
                    made.parts - made.images.len() - made.steps.len(),
                    made.parts,
                );
                scenes.turn_away(job.cell, made.bytes);
                self.job = None;
            }
            return;
        }
        if let Some(entry) = entry {
            entry.root = Some(made.built.root);
        }
        made.place(world, hidden.then(HardwareBudget::current));
    }

    /// Frees the ids of ended jobs that no entity got.
    fn free_returned_ids(&self, world: &mut World) {
        let returned = std::mem::take(&mut *lock(&self.returned));
        if returned.is_empty() {
            return;
        }
        let unused: Vec<Entity> = (returned.into_iter())
            .filter(|&id| {
                matches!(
                    world.entities().get_spawned(id),
                    Err(EntityNotSpawnedError::ValidButNotSpawned(_))
                )
            })
            .collect();
        world.entity_allocator_mut().free_many(&unused);
    }
}

/// Puts the parts of a hidden cell into the world for this frame. It runs
/// before `spawn_cells`, which then takes over a cell that is complete.
pub(crate) fn place_parts(world: &mut World) {
    world.resource_scope(|world, mut jobs: Mut<SpawnJobs>| jobs.place(world));
}

impl Made {
    fn is_placed(&self) -> bool {
        self.images.is_empty() && self.steps.is_empty()
    }

    /// Whether there is video memory for the hidden cell in this frame. All its
    /// parts must fit before the first one is placed.
    fn has_room(&mut self) -> bool {
        let has_room = match self.frames {
            0 => video_memory::fits_hidden(self.bytes),
            _ => video_memory::pressure() == Pressure::Normal,
        };
        self.waited = if has_room { 0 } else { self.waited + 1 };
        has_room
    }

    /// The bytes of the next part that go to the graphics card. None when no
    /// part is left.
    fn next_bytes(&self) -> Option<usize> {
        match self.images.front() {
            Some((_, image)) => Some(image_vram_bytes(image)),
            None => self.steps.front().map(Step::bytes),
        }
    }

    /// Puts parts into the world, up to the limits of `budget`. Without it, all
    /// of them. The images go first, because the materials need them.
    fn place(&mut self, world: &mut World, budget: Option<&HardwareBudget>) {
        let mut slice = Slice::new(budget.map_or(Duration::MAX, HardwareBudget::spawn_slice));
        let most_bytes = budget.map_or(usize::MAX, |budget| budget.upload_budget_bytes_normal);
        let mut bytes = 0;
        while let Some(next) = self.next_bytes() {
            if !slice.has_room() || (bytes > 0 && bytes + next > most_bytes) {
                break;
            }
            if let Some((handle, image)) = self.images.pop_front() {
                let mut images = world.resource_mut::<Assets<Image>>();
                images.put(&handle, image);
                video_memory::note_pending_image(&images, handle.id());
            } else if let Some(step) = self.steps.pop_front() {
                step.place(world);
            }
            bytes += next;
            slice.end_part();
        }
        self.frames += 1;
        self.longest = self.longest.max(slice.used());
        self.longest_part = self.longest_part.max(slice.longest_part());
    }
}

impl Step {
    /// Its bytes that go to the graphics card.
    fn bytes(&self) -> usize {
        self.meshes.iter().map(|(_, m)| mesh_vram_bytes(m)).sum()
    }

    fn place(mut self, world: &mut World) {
        let mut slots = world.resource_mut::<SwaySlots>();
        let mut danglies = Vec::with_capacity(self.sways.len());
        for late in &self.sways {
            let mesh = (self.meshes.iter_mut()).find(|(handle, _)| handle.id() == late.mesh);
            if let Some(mut slotted) =
                mesh.and_then(|(_, mesh)| kjk_game::dangly::slot(mesh, &mut slots))
            {
                slots.hold(late.mesh, &mut slotted);
                danglies.push((late.entity, Dangly::new(&late.dangly, slotted)));
            }
        }
        put_all(world, self.meshes);
        put_all(world, self.materials);
        put_all(world, self.bindposes);
        put_all(world, self.buffers);
        put_all(world, self.capsules);
        self.commands.apply(world);
        for (entity, dangly) in danglies {
            if let Ok(mut entity) = world.get_entity_mut(entity) {
                entity.insert(dangly);
            }
        }
    }
}

fn put_all<A: Asset>(world: &mut World, group: Group<A>) {
    if group.is_empty() {
        return;
    }
    let mut store = world.resource_mut::<Assets<A>>();
    for (handle, asset) in group {
        store.put(&handle, asset);
    }
}

/// Makes a cell on another thread. None when the ids for its entities ran out.
fn make(
    scene: Arc<LoadedScene>,
    site: CellSite,
    (mut images, mut pool): (Kept<Image>, AssetTexturePool),
    mut list: PartList,
) -> Option<Made> {
    let built = build_cell(
        &scene,
        site,
        (&mut images, Some(&mut pool)),
        None,
        &mut Out::Parts(&mut list),
    );
    fill_cutouts(&scene.images, &mut images);
    drop(scene);
    let (steps, loan) = list.into_steps()?;
    let images = VecDeque::from(images.into_assets());
    let bytes = images
        .iter()
        .map(|(_, i)| image_vram_bytes(i))
        .sum::<usize>()
        + steps.iter().map(Step::bytes).sum::<usize>();
    Some(Made {
        built,
        pool,
        parts: images.len() + steps.len(),
        bytes: bytes as u64,
        images,
        steps,
        frames: 0,
        waited: 0,
        longest: Duration::ZERO,
        longest_part: Duration::ZERO,
        _loan: loan,
    })
}

/// The parts of a cell, as another thread makes them.
pub(crate) struct PartList {
    ids: Ids,
    looks: Looks,
    meshes: Kept<Mesh>,
    materials: Kept<OdysseyMaterial>,
    bindposes: Kept<SkinnedMeshInverseBindposes>,
    buffers: Kept<ShaderBuffer>,
    capsules: Kept<CapsuleMaterial>,
    parts: Vec<(CommandQueue, Vec<LateSway>)>,
}

impl PartList {
    fn new(assets: &ModelAssets, jobs: &SpawnJobs) -> PartList {
        PartList {
            ids: Ids::new(jobs.ids.clone(), jobs.returned.clone()),
            looks: Looks::default(),
            meshes: Kept::of(&assets.meshes),
            materials: Kept::of(&assets.materials),
            bindposes: Kept::of(&assets.bindposes),
            buffers: Kept::of(&assets.buffers),
            capsules: Kept::of(&assets.capsules),
            parts: Vec::new(),
        }
    }

    /// Makes one part of the cell with `work`.
    pub fn part<T>(&mut self, work: impl FnOnce(&mut Commands, &mut Stores) -> T) -> T {
        self.ids.fill();
        let mut queue = CommandQueue::silent();
        let mut sways = Vec::new();
        let made = work(
            &mut Commands::new(&mut queue, &self.ids.world),
            &mut Stores {
                meshes: &mut self.meshes,
                materials: &mut self.materials,
                bindposes: &mut self.bindposes,
                buffers: &mut self.buffers,
                sway: Sway::Later(&mut sways),
                capsules: &mut self.capsules,
                looks: &mut self.looks,
            },
        );
        self.parts.push((queue, sways));
        self.meshes.end_group();
        self.materials.end_group();
        self.bindposes.end_group();
        self.buffers.end_group();
        self.capsules.end_group();
        made
    }

    fn into_steps(mut self) -> Option<(VecDeque<Step>, Loan)> {
        self.ids.count_used();
        if self.ids.ran_out {
            return None;
        }
        let mut meshes = self.meshes.into_groups();
        let mut materials = self.materials.into_groups();
        let mut bindposes = self.bindposes.into_groups();
        let mut buffers = self.buffers.into_groups();
        let mut capsules = self.capsules.into_groups();
        fn next<G: Default>(groups: &mut impl Iterator<Item = G>) -> G {
            groups.next().unwrap_or_else(G::default)
        }
        let steps = (self.parts.into_iter())
            .map(|(commands, sways)| Step {
                meshes: next(&mut meshes),
                materials: next(&mut materials),
                bindposes: next(&mut bindposes),
                buffers: next(&mut buffers),
                capsules: next(&mut capsules),
                sways,
                commands,
            })
            .collect();
        Some((steps, self.ids.loan))
    }
}

/// Ids of the game's world for commands that are made on another thread.
///
/// A `Commands` takes the ids of new entities from the world it is made for.
/// `world` is an empty world that is filled with ids of the game's world.
struct Ids {
    source: RemoteAllocator,
    world: World,
    /// The ids that `world` still has. The next one is last.
    left: Vec<Entity>,
    /// A part needed more ids than `world` had. The world then made its own,
    /// which are not ids of the game's world. They count up from 0, and the game
    /// has used those numbers since it started, so they are not in `left`.
    ran_out: bool,
    loan: Loan,
}

/// How many ids are ready before each part. `Ids::ran_out` tells when a part
/// needed more.
const IDS_FOR_A_PART: usize = 8192;

impl Ids {
    fn new(source: RemoteAllocator, back: Arc<Mutex<Vec<Entity>>>) -> Ids {
        let ids = Vec::new();
        Ids {
            source,
            world: World::new(),
            left: Vec::new(),
            ran_out: false,
            loan: Loan { ids, back },
        }
    }

    /// Makes sure that there are ids for the next part.
    fn fill(&mut self) {
        self.count_used();
        if self.left.len() >= IDS_FOR_A_PART {
            return;
        }
        let ids: Vec<Entity> = std::iter::repeat_with(|| self.source.alloc())
            .take(IDS_FOR_A_PART)
            .collect();
        self.world.entity_allocator_mut().free_many(&ids);
        self.left.extend_from_slice(&ids);
        self.loan.ids.extend(ids);
    }

    /// Finds out which ids the last part used. That uses up one id more.
    fn count_used(&mut self) {
        if self.left.is_empty() {
            return;
        }
        let next = self.world.entity_allocator().alloc();
        match self.left.iter().rposition(|&id| id == next) {
            Some(at) => self.left.truncate(at),
            None => self.ran_out = true,
        }
    }
}

/// Every part gets its own ids of the game's world. [`Ids`] relies on the order
/// in which Bevy's allocator returns freed ids, which Bevy does not promise. This
/// fails when an update of Bevy changes that order.
#[cfg(feature = "probes")]
pub(crate) fn ids_probe() -> Result<String, String> {
    use std::collections::HashSet;
    let mut game = World::new();
    for _ in 0..1000 {
        game.spawn_empty();
    }
    let source = game.entity_allocator().build_remote_allocator();
    let mut ids = Ids::new(source, Arc::default());
    let mut given = Vec::new();
    for count in [1, 100, IDS_FOR_A_PART - 1, 0, 3] {
        ids.fill();
        let allocator = ids.world.entity_allocator();
        given.extend(std::iter::repeat_with(|| allocator.alloc()).take(count));
    }
    ids.count_used();
    let once: HashSet<Entity> = given.iter().copied().collect();
    let taken: HashSet<Entity> = ids.loan.ids.iter().copied().collect();
    let again = ids.left.iter().filter(|id| once.contains(id)).count();
    let is_right = !ids.ran_out && once.len() == given.len() && once.is_subset(&taken);
    let ran_out = {
        ids.fill();
        let allocator = ids.world.entity_allocator();
        for _ in 0..=ids.left.len() {
            allocator.alloc();
        }
        ids.count_used();
        ids.ran_out
    };
    sim::probe::check(
        is_right && again == 0 && ran_out,
        format!(
            "{} ids for five parts, {} different ones, {again} would be given again; too few ids are noticed: {ran_out}",
            given.len(),
            once.len()
        ),
    )
}

/// Ids that were taken from the game's world. They are returned when this is
/// dropped, on any thread.
struct Loan {
    ids: Vec<Entity>,
    back: Arc<Mutex<Vec<Entity>>>,
}

impl Drop for Loan {
    fn drop(&mut self) {
        lock(&self.back).append(&mut self.ids);
    }
}

fn lock(ids: &Mutex<Vec<Entity>>) -> std::sync::MutexGuard<'_, Vec<Entity>> {
    ids.lock().unwrap_or_else(PoisonError::into_inner)
}
