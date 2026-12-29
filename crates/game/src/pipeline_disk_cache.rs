//! Persistent `wgpu::PipelineCache` (`VkPipelineCache`) backed by the shared
//! `store`: loaded when the render device is created, passed to Bevy's
//! `PipelineCache` and to FSR 3.1's `sp-fidelity-wgpu` backend, and written
//! back atomically once pipelines finish compiling and on exit.
//!
//! Disabled with `KJK_PIPELINE_CACHE=off` (or `0`) for cold-compile A/B runs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::render_resource::PipelineCache;
use bevy::render::renderer::{RenderAdapterInfo, RenderDevice};

const KIND: &str = "cache/wgpu-pipeline-cache";

/// The largest file that a game starts with, in bytes. Every version of kjk
/// adds its shaders to the file and none are ever taken out, and the graphics
/// driver keeps all of it in memory while the game runs. One area under one
/// set of options makes about 13 MB.
const LARGEST_FILE: u64 = 256 * 1024 * 1024;

fn enabled() -> bool {
    std::env::var("KJK_PIPELINE_CACHE").map_or(true, |value| {
        let trimmed = value.trim();
        !trimmed.eq_ignore_ascii_case("off") && trimmed != "0"
    })
}

/// Shared handle to the persistent `wgpu::PipelineCache` and its store key,
/// installed in both the main world and the render world when supported.
#[derive(Resource, Clone)]
pub struct SharedPipelineCache {
    inner: Arc<Inner>,
}

struct Inner {
    cache: Arc<wgpu::PipelineCache>,
    key: store::Key,
    last_hash: Mutex<Option<[u8; 32]>>,
    saving: AtomicBool,
    /// A save was asked for and waits for the load to end (`save_asked`).
    asked: AtomicBool,
}

impl SharedPipelineCache {
    #[cfg(feature = "fsr")]
    pub(crate) fn wgpu_cache(&self) -> Arc<wgpu::PipelineCache> {
        self.inner.cache.clone()
    }

    /// Asks for a save of the updated pipeline cache. It happens on a thread
    /// of its own once no area is loading (`save_asked`), because it holds
    /// the whole cache in memory while it writes, and a load needs the most
    /// memory of a session.
    pub fn save_async(&self) {
        self.inner.asked.store(true, Ordering::Release);
    }

    fn save_on_thread(&self) {
        if self.inner.saving.swap(true, Ordering::AcqRel) {
            return;
        }
        let inner = self.inner.clone();
        std::thread::Builder::new()
            .name("pipeline-cache-save".into())
            .spawn(move || {
                save_inner(&inner);
                inner.saving.store(false, Ordering::Release);
            })
            .ok();
    }

    /// Saves updated pipeline cache bytes synchronously (called on exit).
    pub(crate) fn save_sync(&self) {
        save_inner(&self.inner);
    }
}

/// The saved cache to start with. A file of more than `largest` bytes is left
/// out, so the game starts an empty cache. That file stays until the first
/// save takes its place, which happens in one step (`store::Store::put`), so a
/// game that ends before that leaves a cache that works.
fn saved(store: &store::Store, key: &store::Key, largest: u64) -> Option<Vec<u8>> {
    let bytes = std::fs::metadata(store.find(KIND, key)?).ok()?.len();
    if bytes > largest {
        info!(
            target: "pipelines",
            bytes,
            largest,
            "the wgpu pipeline cache file is too large, so a new one is started and takes its place at the first save"
        );
        return None;
    }
    store.get(KIND, key)
}

fn save_inner(inner: &Inner) {
    let Some(bytes) = inner.cache.get_data() else {
        return;
    };
    if bytes.is_empty() {
        return;
    }
    let hash = *blake3::hash(&bytes).as_bytes();
    {
        let last = inner
            .last_hash
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if *last == Some(hash) {
            return;
        }
    }
    let Some(store) = store::Store::open() else {
        return;
    };
    let started = Instant::now();
    if let Err(error) = store.put(KIND, &inner.key, &bytes) {
        warn!(target: "pipelines", %error, "failed to save wgpu pipeline cache");
        return;
    }
    *inner
        .last_hash
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(hash);
    info!(
        target: "pipelines",
        bytes = bytes.len(),
        ms = started.elapsed().as_millis(),
        "saved wgpu pipeline cache"
    );
}

/// Starts the save that was asked for (`save_async`), unless an area is
/// loading.
fn save_asked(cache: Res<SharedPipelineCache>, loading: Option<Res<crate::sim_host::Loading>>) {
    if loading.is_some_and(|loading| loading.active)
        || cache.inner.saving.load(Ordering::Acquire)
        || !cache.inner.asked.swap(false, Ordering::AcqRel)
    {
        return;
    }
    cache.save_on_thread();
}

/// Flushes the pipeline cache when the app exits so pipelines compiled after
/// warm-up (or in short runs) persist too.
#[derive(Resource)]
struct SaveOnDrop(SharedPipelineCache);

impl Drop for SaveOnDrop {
    fn drop(&mut self) {
        self.0.save_sync();
    }
}

pub struct PipelineDiskCachePlugin;

impl Plugin for PipelineDiskCachePlugin {
    fn build(&self, _app: &mut App) {}

    fn finish(&self, app: &mut App) {
        if !enabled() {
            info!(target: "pipelines", "wgpu pipeline disk cache disabled (KJK_PIPELINE_CACHE=off)");
            return;
        }
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        let device = render_app
            .world()
            .resource::<RenderDevice>()
            .wgpu_device()
            .clone();
        if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
            return;
        }
        let adapter_info = (**render_app.world().resource::<RenderAdapterInfo>()).clone();
        let Some(adapter_key) = wgpu::util::pipeline_cache_key(&adapter_info) else {
            return;
        };
        let key = store::Key::of("wgpu-pipeline-cache-v1", &[adapter_key.as_bytes()]);
        let started = Instant::now();
        let initial = store::Store::open().and_then(|store| saved(&store, &key, LARGEST_FILE));
        let initial_bytes = initial.as_ref().map_or(0, Vec::len);
        let initial_hash = initial.as_ref().map(|b| *blake3::hash(b).as_bytes());
        // SAFETY: `fallback: true` allows wgpu/Vulkan to safely ignore stale or
        // driver-incompatible cache bytes and start an empty cache instead.
        let cache = Arc::new(unsafe {
            device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                label: Some("kjk_pipeline_cache"),
                data: initial.as_deref(),
                fallback: true,
            })
        });
        render_app
            .world()
            .resource::<PipelineCache>()
            .set_wgpu_pipeline_cache(Some(cache.clone()));
        info!(
            target: "pipelines",
            adapter_key = %adapter_key,
            loaded_bytes = initial_bytes,
            ms = started.elapsed().as_millis(),
            "wgpu pipeline disk cache active"
        );
        let shared = SharedPipelineCache {
            inner: Arc::new(Inner {
                cache,
                key,
                last_hash: Mutex::new(initial_hash),
                saving: AtomicBool::new(false),
                asked: AtomicBool::new(false),
            }),
        };
        render_app.insert_resource(shared.clone());
        app.insert_resource(shared.clone())
            .insert_resource(SaveOnDrop(shared))
            .add_systems(Last, save_asked);
    }
}

/// A cache file up to the limit is read, one above it is not and stays on the
/// disk, and the next save takes its place.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    let folder = std::env::temp_dir().join(format!("kjk-pipeline-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let store = store::Store::at(&folder);
    let key = store::Key::of("probe", &[]);
    let put = |bytes: &[u8]| store.put(KIND, &key, bytes).is_ok();
    let none = saved(&store, &key, 4).is_none();
    let fits = put(&[1; 4]) && saved(&store, &key, 4).is_some_and(|bytes| bytes == [1; 4]);
    let too_large = put(&[2; 5]) && saved(&store, &key, 4).is_none();
    let stays = store.get(KIND, &key).is_some_and(|bytes| bytes == [2; 5]);
    let replaced = put(&[3; 2]) && saved(&store, &key, 4).is_some_and(|bytes| bytes == [3; 2]);
    let _ = std::fs::remove_dir_all(&folder);
    vec![(
        "pipeline_cache_file_has_a_limit",
        sim::probe::check(
            none && fits && too_large && stays && replaced,
            format!(
                "no file gives nothing {none}, a file at the limit is read {fits}, a larger one is not {too_large} and stays {stays}, a new one takes its place {replaced}"
            ),
        ),
    )]
}
