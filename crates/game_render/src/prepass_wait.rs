//! A mesh is kept out of a view's depth and motion prepass until the
//! pipeline of its main pass is compiled.
//!
//! Bevy compiles a mesh's pipelines on worker threads when the mesh is
//! first drawn, and each pass skips the mesh until that pass's pipeline is
//! ready. A prepass pipeline is small, so it is ready long before the main
//! pass's. A ray-traced character surface took 14 seconds on a cold driver
//! cache in one player's report, against 3 seconds for its prepass. In
//! between, the prepass wrote the mesh's depth and the main pass drew
//! nothing there. The mesh then hid everything behind it, and the clear
//! colour, which is the area's fog colour (`spawn::clear_to_fog`), showed in
//! its shape. This blacked out Mira's face in KOTOR 2's conversations on Nar
//! Shaddaa (issue 1287). A conversation makes her mid-play, and her head is
//! the one mesh of hers whose pipeline had not been compiled yet.
//!
//! A blended opaque surface (`Surface::OpaqueAlpha`) has no prepass of its
//! own. Its motion proxy (`motion_proxy`) writes its depth, and the proxy's
//! own main pass draws nothing. So a proxy waits for the main pass of the
//! mesh it stands for. Every other mesh waits for its own main pass.
//!
//! A mesh that waits is taken out of the prepass after Bevy queues it
//! (`hold`). It is queued again once the main pass's pipeline is compiled
//! (`release`), the way `kjk_game::prepasses` queues a mesh again after the
//! first-person view stops cutting it. While it waits, neither pass draws
//! it, so what is behind it shows.

use bevy::core_pipeline::prepass::{AlphaMask3dPrepass, Opaque3dPrepass};
use bevy::pbr::{PendingPrepassMeshMaterialQueues, SpecializedMaterialPipelineCache};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::render::camera::DirtySpecializations;
use bevy::render::render_phase::ViewBinnedRenderPhases;
use bevy::render::render_resource::{CachedRenderPipelineId, PipelineCache};
use bevy::render::sync_world::{MainEntity, MainEntityHashMap, MainEntityHashSet};
use bevy::render::view::{ExtractedView, RenderVisibleEntities, RetainedViewEntity};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};

use crate::motion_proxy::MotionProxy;

pub struct PrepassWaitPlugin;

impl Plugin for PrepassWaitPlugin {
    fn build(&self, app: &mut App) {
        let Some(render) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render
            .init_resource::<Stands>()
            .init_resource::<Held>()
            .add_systems(ExtractSchedule, extract_stands)
            .add_systems(
                Render,
                (
                    release.in_set(RenderSystems::PrepareAssets),
                    hold.in_set(RenderSystems::QueueMeshes)
                        .after(bevy::pbr::queue_prepass_material_meshes),
                ),
            );
    }
}

/// Each motion proxy and the mesh it stands for, by their entities in the
/// main world.
#[derive(Resource, Default)]
struct Stands(MainEntityHashMap<MainEntity>);

/// The meshes each view keeps out of its prepass for now.
#[derive(Resource, Default)]
struct Held(HashMap<RetainedViewEntity, MainEntityHashSet>);

fn extract_stands(mut stands: ResMut<Stands>, proxies: Extract<Query<(Entity, &MotionProxy)>>) {
    stands.0.clear();
    stands.0.extend(
        proxies
            .iter()
            .map(|(proxy, stand)| (MainEntity::from(proxy), MainEntity::from(stand.of()))),
    );
}

/// Whether `entity` waits out of the prepass: the main pass that it stands
/// for cannot draw yet. `main` is the view's main pass pipelines, by mesh,
/// and `compiled` says whether a pipeline is ready to draw. A motion proxy
/// stands for its mesh, and it also waits while its mesh has no main pass
/// pipeline at all. Any other mesh stands for itself. A mesh with no main
/// pass pipeline of its own is left as Bevy queued it.
fn waits(
    entity: MainEntity,
    stands: &MainEntityHashMap<MainEntity>,
    main: &MainEntityHashMap<CachedRenderPipelineId>,
    compiled: &impl Fn(CachedRenderPipelineId) -> bool,
) -> bool {
    let (drawn, proxy) = match stands.get(&entity) {
        Some(&of) => (of, true),
        None => (entity, false),
    };
    main.get(&drawn).map_or(proxy, |&id| !compiled(id))
}

/// Takes the meshes that wait (`waits`) out of each view's prepass. They
/// are the meshes Bevy queued this frame, and every motion proxy that the
/// view sees, because a proxy's mesh can take a new main pass pipeline
/// while the proxy keeps its own. A proxy the view does not see is not
/// drawn, and Bevy queues it again once the view sees it.
#[allow(clippy::too_many_arguments)]
fn hold(
    views: Query<(&ExtractedView, &RenderVisibleEntities)>,
    dirty: Res<DirtySpecializations>,
    pending: Option<Res<PendingPrepassMeshMaterialQueues>>,
    main: Option<Res<SpecializedMaterialPipelineCache>>,
    cache: Res<PipelineCache>,
    stands: Res<Stands>,
    mut held: ResMut<Held>,
    mut opaque: Option<ResMut<ViewBinnedRenderPhases<Opaque3dPrepass>>>,
    mut mask: Option<ResMut<ViewBinnedRenderPhases<AlphaMask3dPrepass>>>,
    (mut queued, mut candidates): (Local<MainEntityHashSet>, Local<Vec<MainEntity>>),
) {
    let (Some(pending), Some(main)) = (pending, main) else {
        return;
    };
    let compiled = |id| cache.get_render_pipeline(id).is_some();
    for (view, visible) in &views {
        let key = view.retained_view_entity;
        let (Some(main), Some(visible), Some(view_pending)) =
            (main.get(&key), visible.get::<Mesh3d>(), pending.get(&key))
        else {
            continue;
        };
        let mut opaque_phase = opaque.as_mut().and_then(|phases| phases.get_mut(&key));
        let mut mask_phase = mask.as_mut().and_then(|phases| phases.get_mut(&key));
        if opaque_phase.is_none() && mask_phase.is_none() {
            continue;
        }
        // The visible lists are sorted, and a mesh's render world entity is
        // always the placeholder, so they are sorted by the main world's.
        let seen = |proxy: &MainEntity| {
            visible
                .entities_cpu_culling
                .binary_search_by_key(proxy, |&(_, main)| main)
                .is_ok()
                || visible.entities_gpu_culling.contains_key(proxy)
        };
        candidates.clear();
        candidates.extend(
            dirty
                .iter_to_queue(key, visible, &view_pending.prev_frame, &mut queued)
                .map(|(_, entity)| *entity),
        );
        candidates.extend(stands.0.keys().filter(|proxy| seen(proxy)).copied());
        for &entity in candidates.iter() {
            if !waits(entity, &stands.0, main, &compiled) {
                continue;
            }
            if let Some(phase) = opaque_phase.as_mut() {
                phase.remove(entity);
            }
            if let Some(phase) = mask_phase.as_mut() {
                phase.remove(entity);
            }
            held.0.entry(key).or_default().insert(entity);
        }
    }
}

/// Queues again, in every view, each held mesh that no longer waits.
fn release(
    views: Query<&ExtractedView>,
    main: Option<Res<SpecializedMaterialPipelineCache>>,
    cache: Res<PipelineCache>,
    stands: Res<Stands>,
    mut held: ResMut<Held>,
    mut dirty: ResMut<DirtySpecializations>,
) {
    if held.0.is_empty() {
        return;
    }
    let Some(main) = main else {
        return;
    };
    let live: HashSet<RetainedViewEntity> =
        views.iter().map(|view| view.retained_view_entity).collect();
    let compiled = |id| cache.get_render_pipeline(id).is_some();
    released(
        &mut held.0,
        &live,
        |key| main.get(key).map(|view| &**view),
        &stands.0,
        &compiled,
        &mut dirty.changed_renderables,
    );
}

/// The bookkeeping of `release`: each held mesh of a live view that no
/// longer waits goes into `requeue` and out of `held`. A view that is gone
/// takes its held meshes with it. A view whose main pass has no pipelines
/// (`main` gives none) lets all of its held meshes go back, because none
/// of them waits on anything then.
fn released<'a>(
    held: &mut HashMap<RetainedViewEntity, MainEntityHashSet>,
    live: &HashSet<RetainedViewEntity>,
    main: impl Fn(&RetainedViewEntity) -> Option<&'a MainEntityHashMap<CachedRenderPipelineId>>,
    stands: &MainEntityHashMap<MainEntity>,
    compiled: &impl Fn(CachedRenderPipelineId) -> bool,
    requeue: &mut MainEntityHashSet,
) {
    held.retain(|key, entities| {
        if !live.contains(key) {
            return false;
        }
        let main = main(key);
        entities.retain(|&entity| {
            let waiting = main.is_some_and(|main| waits(entity, stands, main, compiled));
            if !waiting {
                requeue.insert(entity);
            }
            waiting
        });
        !entities.is_empty()
    });
}

/// The prepass wait's probes (`kjk sim probes --only "skins and meshes"`).
#[cfg(feature = "probes")]
pub(crate) fn wait_probe() -> Result<String, String> {
    let mesh = MainEntity::from(Entity::from_raw_u32(1).ok_or("entity 1")?);
    let proxy = MainEntity::from(Entity::from_raw_u32(2).ok_or("entity 2")?);
    let plain = MainEntity::from(Entity::from_raw_u32(3).ok_or("entity 3")?);
    let unknown = MainEntity::from(Entity::from_raw_u32(4).ok_or("entity 4")?);
    let (slow, fast) = (
        CachedRenderPipelineId::new(7),
        CachedRenderPipelineId::new(8),
    );
    let stands: MainEntityHashMap<MainEntity> = [(proxy, mesh)].into_iter().collect();
    let mut main: MainEntityHashMap<CachedRenderPipelineId> =
        [(mesh, slow), (proxy, fast), (plain, slow)]
            .into_iter()
            .collect();
    let compiling = |id: CachedRenderPipelineId| id != slow;
    let ready = |_: CachedRenderPipelineId| true;
    let check = |what: &str, got: bool, want: bool| {
        (got == want)
            .then_some(())
            .ok_or_else(|| format!("{what}: waits {got}, should be {want}"))
    };
    // Mira's head (issue 1287): its main pass still compiles, while its
    // proxy's own pipelines are ready.
    check(
        "a proxy whose mesh's main pass compiles",
        waits(proxy, &stands, &main, &compiling),
        true,
    )?;
    check(
        "a mesh whose main pass compiles",
        waits(plain, &stands, &main, &compiling),
        true,
    )?;
    check(
        "a mesh with no main pass pipeline",
        waits(unknown, &stands, &main, &compiling),
        false,
    )?;
    check(
        "a proxy whose mesh's main pass is compiled",
        waits(proxy, &stands, &main, &ready),
        false,
    )?;
    main.remove(&mesh);
    check(
        "a proxy whose mesh has no main pass pipeline",
        waits(proxy, &stands, &main, &ready),
        true,
    )?;
    main.insert(mesh, slow);

    // Held meshes go back once their main pass is compiled, and only then.
    let view = RetainedViewEntity::new(mesh, None, 0);
    let gone = RetainedViewEntity::new(plain, None, 0);
    let live: HashSet<RetainedViewEntity> = [view].into_iter().collect();
    let mut held: HashMap<RetainedViewEntity, MainEntityHashSet> = HashMap::default();
    held.insert(view, [proxy, plain].into_iter().collect());
    held.insert(gone, [plain].into_iter().collect());
    let mut requeue = MainEntityHashSet::default();
    released(
        &mut held,
        &live,
        |_| Some(&main),
        &stands,
        &compiling,
        &mut requeue,
    );
    if !requeue.is_empty() || held.get(&view).map_or(0, |set| set.len()) != 2 {
        return Err(format!(
            "while compiling: {} went back, {} still held",
            requeue.len(),
            held.get(&view).map_or(0, |set| set.len())
        ));
    }
    if held.contains_key(&gone) {
        return Err("a view that is gone kept its held meshes".into());
    }
    released(
        &mut held,
        &live,
        |_| Some(&main),
        &stands,
        &ready,
        &mut requeue,
    );
    if requeue.len() != 2 || !held.is_empty() {
        return Err(format!(
            "once compiled: {} went back, {} views still hold meshes",
            requeue.len(),
            held.len()
        ));
    }
    Ok(
        "a proxy and a mesh wait out of the prepass while their main pass compiles, \
        and go back once it is compiled"
            .into(),
    )
}
