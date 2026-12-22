//! Hitch-free pruning of render-world per-view GPU caches keyed by
//! [`RetainedViewEntity`].
//!
//! Full-screen menus temporarily set `SceneCamera`'s `Camera::is_active = false`,
//! which omits it from `ExtractedView` without despawning the camera. Pruning
//! caches against `ExtractedView` would therefore drop the scene camera's SSR,
//! volumetrics, exposure, and post-processing targets on every menu open and
//! cause reallocation hitches and visual pops on close.
//!
//! Instead, [`ViewCachePlugin`] extracts the set of all existing main-world
//! `Camera` entities (active or inactive) plus `RemovedComponents<Camera>` into
//! [`LiveViews`]. Per-view caches keep the entries whose `Camera` still
//! exists. A pass that keeps its cache in a `Local` prunes it the next time
//! the pass runs for any view, so the targets of a temporary camera (such as
//! a GUI preview's) are freed when the next camera is drawn, and an inactive
//! scene camera keeps its own.

use bevy::log::info;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::renderer::RenderDevice;
use bevy::render::sync_world::MainEntity;
use bevy::render::view::RetainedViewEntity;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};

const MIB: u64 = 1024 * 1024;

pub struct ViewCachePlugin;

impl Plugin for ViewCachePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, log_vram_on_module_transition);
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<LiveViews>()
            .add_systems(ExtractSchedule, extract_live_views)
            .add_systems(Render, prune_masks.in_set(RenderSystems::Cleanup));
    }
}

/// Render-world snapshot of all existing main-world `Camera` entities (both
/// active and inactive) and cameras despawned this frame.
#[derive(Resource, Default)]
pub struct LiveViews {
    live_cameras: Vec<MainEntity>,
    despawned: Vec<MainEntity>,
    ready: bool,
    frame: u64,
}

impl LiveViews {
    /// Current extract frame counter.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// True if `entity` still owns a live `Camera` component in the main world
    /// (whether `Camera::is_active` is true or false).
    pub fn is_live(&self, entity: MainEntity) -> bool {
        !self.despawned.contains(&entity) && self.live_cameras.contains(&entity)
    }
}

fn extract_live_views(
    cameras: Extract<Query<Entity, With<Camera>>>,
    mut removed: Extract<RemovedComponents<Camera>>,
    mut views: ResMut<LiveViews>,
) {
    views.live_cameras.clear();
    views
        .live_cameras
        .extend(cameras.iter().map(MainEntity::from));
    views.despawned.clear();
    views.despawned.extend(removed.read().map(MainEntity::from));
    views.ready = true;
    views.frame = views.frame.wrapping_add(1);
}

/// The published transparency masks are kept in a resource, which no pass
/// prunes as it does its own cache.
fn prune_masks(views: Res<LiveViews>, masks: Option<Res<crate::passes::LegacyTransparencyMasks>>) {
    if let Some(masks) = masks {
        masks.prune(&views);
    }
}

/// Any map keyed by [`RetainedViewEntity`] (`std::collections::HashMap`,
/// `bevy::platform::collections::HashMap`, or a `Local<...>` wrapping either).
pub trait ViewMap {
    fn retain_views(&mut self, keep: impl FnMut(&RetainedViewEntity) -> bool);
}

impl<V, S> ViewMap for std::collections::HashMap<RetainedViewEntity, V, S> {
    fn retain_views(&mut self, mut keep: impl FnMut(&RetainedViewEntity) -> bool) {
        if !self.is_empty() {
            self.retain(|key, _| keep(key));
        }
    }
}

impl<V, S> ViewMap for HashMap<RetainedViewEntity, V, S> {
    fn retain_views(&mut self, mut keep: impl FnMut(&RetainedViewEntity) -> bool) {
        if !self.is_empty() {
            self.retain(|key, _| keep(key));
        }
    }
}

impl<T: ViewMap + FromWorld + Send + 'static> ViewMap for Local<'_, T> {
    fn retain_views(&mut self, keep: impl FnMut(&RetainedViewEntity) -> bool) {
        (**self).retain_views(keep);
    }
}

/// Drops entries from `map` whose owning `Camera` entity has been despawned in
/// the main world. Merely inactive cameras (such as `SceneCamera` while a menu
/// is open) stay in [`LiveViews`] and keep their cached GPU textures and bind
/// groups intact.
pub fn prune<M: ViewMap>(map: &mut M, views: Option<&LiveViews>) {
    let Some(views) = views else {
        return;
    };
    if !views.ready {
        return;
    }
    map.retain_views(|key| views.is_live(key.main_entity));
}

/// Logs wgpu allocated/reserved GPU memory and live camera count on each module
/// transition so session VRAM trends are directly visible in `kjk.log`.
fn log_vram_on_module_transition(
    swap: Option<Res<crate::sim_host::SceneSwap>>,
    device: Option<Res<RenderDevice>>,
    cameras: Query<Entity, With<Camera>>,
    mut seen_generation: Local<Option<u32>>,
) {
    let Some(swap) = swap else {
        return;
    };
    if *seen_generation == Some(swap.generation) {
        return;
    }
    *seen_generation = Some(swap.generation);
    let Some(device) = device else {
        return;
    };
    if crate::crash::device_lost().is_some() {
        return;
    }
    if let Some(report) = device.wgpu_device().generate_allocator_report() {
        info!(
            target: "vram",
            "module transition: module={} generation={} wgpu_allocated={} MiB wgpu_reserved={} MiB live_cameras={}",
            swap.level.name(),
            swap.generation,
            report.total_allocated_bytes / MIB,
            report.total_reserved_bytes / MIB,
            cameras.iter().count(),
        );
    }
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    let view_key = |raw: u32| {
        let entity = Entity::from_raw_u32(raw).expect("valid entity");
        RetainedViewEntity::new(MainEntity::from(entity), None, 0)
    };

    let preview_pruning = || {
        let scene = view_key(1);
        let mut cache: HashMap<RetainedViewEntity, u32> = HashMap::new();
        cache.insert(scene, 42);
        let mut views = LiveViews {
            live_cameras: vec![scene.main_entity],
            despawned: Vec::new(),
            ready: true,
            frame: 1,
        };
        let mut max_after_close = 0usize;
        for idx in 2..22u32 {
            let preview = view_key(idx);
            views.live_cameras = vec![scene.main_entity, preview.main_entity];
            views.despawned.clear();
            views.frame += 1;
            cache.insert(preview, idx);
            prune(&mut cache, Some(&views));

            views.live_cameras = vec![scene.main_entity];
            views.despawned = vec![preview.main_entity];
            views.frame += 1;
            prune(&mut cache, Some(&views));
            max_after_close = max_after_close.max(cache.len());
        }
        views.despawned.clear();
        for _ in 0..1000 {
            views.frame += 1;
            prune(&mut cache, Some(&views));
        }
        let scene_kept = cache.get(&scene) == Some(&42);
        check(
            max_after_close == 1 && cache.len() == 1 && scene_kept,
            format!(
                "max_after_close={max_after_close}, len_after_1000_frames={}, scene_kept={scene_kept}",
                cache.len()
            ),
        )
    };

    let unready_noop = || {
        let key = view_key(7);
        let mut cache: HashMap<RetainedViewEntity, u32> = HashMap::new();
        cache.insert(key, 99);
        prune(&mut cache, None);
        let after_none = cache.len();
        let unready = LiveViews::default();
        prune(&mut cache, Some(&unready));
        let after_unready = cache.len();
        check(
            after_none == 1 && after_unready == 1,
            format!("after_none={after_none}, after_unready={after_unready}"),
        )
    };

    vec![
        (
            "despawned preview cameras pruned while inactive scene camera stays warm",
            preview_pruning(),
        ),
        (
            "missing or unready LiveViews is a safe no-op",
            unready_noop(),
        ),
    ]
}
