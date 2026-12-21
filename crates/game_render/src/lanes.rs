//! Two lanes for the render pipelines that stand-ins compile.
//!
//! Bevy hands every queued pipeline to the async compute threads at once,
//! and they take them in turn. A warm-up ahead of need, such as of the pairs
//! a module's creatures may need later, could then queue dozens of
//! pipelines that compile for seconds each on a cold driver cache. A
//! pipeline that a creature on screen waits for would come after all of
//! them.
//!
//! So a stand-in that warms a pair ahead of need is marked `Background`.
//! Each frame, after the meshes are specialized, the main pass pipeline of
//! each such stand-in goes into the pipeline cache's background lane
//! (`PipelineCache::set_background`), unless a mesh that is not such a
//! stand-in draws with it too. The cache starts a background pipeline only
//! after every urgent one has started, and creates 1 or 2 of them at once,
//! so the other async compute threads stay free. A pipeline that is in the
//! background lane holds back no warm-up and no picture
//! (`pipelines::watch`).

use bevy::pbr::SpecializedMaterialPipelineCache;
use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use bevy::render::render_resource::{CachedRenderPipelineId, PipelineCache};
use bevy::render::sync_world::{MainEntity, MainEntityHashMap, MainEntityHashSet};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};

/// On a stand-in that warms a pair ahead of need. Its main pass pipeline is
/// created in the background lane.
#[derive(Component)]
pub(crate) struct Background;

/// Adds the lanes to the render world.
pub(crate) fn add_to(app: &mut App) {
    let Some(render) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render
        .init_resource::<BackgroundStandIns>()
        .add_systems(ExtractSchedule, extract)
        .add_systems(Render, sort.in_set(RenderSystems::Queue));
}

/// The stand-ins marked `Background`, by their entities in the main world.
#[derive(Resource, Default)]
struct BackgroundStandIns(MainEntityHashSet);

fn extract(
    mut background: ResMut<BackgroundStandIns>,
    stand_ins: Extract<Query<Entity, With<Background>>>,
) {
    background.0.clear();
    background.0.extend(stand_ins.iter().map(MainEntity::from));
}

/// Puts the main pass pipeline of each background stand-in into the
/// background lane, unless another mesh draws with it too, and every other
/// pipeline into the urgent lane.
fn sort(
    background: Res<BackgroundStandIns>,
    main: Option<Res<SpecializedMaterialPipelineCache>>,
    mut cache: ResMut<PipelineCache>,
    mut sorted: Local<bool>,
) {
    if background.0.is_empty() {
        if std::mem::take(&mut *sorted) {
            cache.set_background(std::iter::empty());
        }
        return;
    }
    let Some(main) = main else {
        return;
    };
    cache.set_background(lane(&background.0, main.values().map(|view| &**view)));
    *sorted = true;
}

/// The pipelines of the background lane: the main pass pipelines that the
/// `background` stand-ins draw with in `views`, and no other mesh does.
fn lane<'a>(
    background: &MainEntityHashSet,
    views: impl Iterator<Item = &'a MainEntityHashMap<CachedRenderPipelineId>>,
) -> HashSet<CachedRenderPipelineId> {
    let mut lane = HashSet::new();
    let mut shared = HashSet::new();
    for view in views {
        for (entity, &id) in view {
            if background.contains(entity) {
                lane.insert(id);
            } else {
                shared.insert(id);
            }
        }
    }
    lane.retain(|id| !shared.contains(id));
    lane
}

/// A pipeline that only background stand-ins draw with is in the background
/// lane. One that a mesh on screen also draws with is urgent, in whichever
/// view that mesh is.
#[cfg(feature = "probes")]
pub(crate) fn lane_probe() -> Result<String, String> {
    let entity = |n: u32| {
        Entity::from_raw_u32(n)
            .map(MainEntity::from)
            .ok_or(format!("entity {n}"))
    };
    let [first, second, mesh, other] = [entity(1)?, entity(2)?, entity(3)?, entity(4)?];
    let id = CachedRenderPipelineId::new;
    let background: MainEntityHashSet = [first, second].into_iter().collect();
    let mut main_view = MainEntityHashMap::default();
    main_view.insert(first, id(10));
    main_view.insert(second, id(11));
    main_view.insert(mesh, id(12));
    let mut other_view = MainEntityHashMap::default();
    other_view.insert(other, id(11));
    let got = lane(&background, [&main_view, &other_view].into_iter());
    let want: HashSet<CachedRenderPipelineId> = [id(10)].into_iter().collect();
    if got == want {
        Ok("only the pipeline no mesh on screen draws with is in the background lane".into())
    } else {
        Err(format!("the background lane is {got:?}, not {want:?}"))
    }
}
