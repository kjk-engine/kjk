//! Client-side presentation view WASM host integration, discrete `ModNotice`
//! delivery queue, mod audio cache, and mod camera pose bridge.
//!
//! `ViewModPlugin` runs in `Update.before(crate::ui_view::Stepped)` so bus
//! writes from `[view_wasm]` mods are immediately visible to UI layout bindings
//! in the same frame. When zero `[view_wasm]` mods are mounted, `step_view_mods`
//! returns immediately without allocating.

use std::collections::BTreeMap;
#[cfg(feature = "wasm-mods")]
use std::collections::{BTreeSet, VecDeque};
#[cfg(feature = "wasm-mods")]
use std::path::{Path, PathBuf};
#[cfg(feature = "wasm-mods")]
use std::sync::atomic::AtomicU32;
#[cfg(feature = "wasm-mods")]
use std::sync::{Arc, Mutex, OnceLock, mpsc};

use bevy::prelude::*;
#[cfg(feature = "wasm-mods")]
use mod_abi::view::{
    MAX_AUDIO_CLIP_CACHE_BYTES, MAX_BURST_PARTICLES, MAX_LIGHT_PULSES_PER_FRAME, ViewEntity,
    ViewEntityExt, ViewFrameInfo, ViewInputState, entity_flags, frame_flags, is_safe_mod_rel_path,
};

pub use session::mod_hooks::{ModCameraPose, apply_mod_camera, mod_audio_clip_key};

/// One tick's batch of discrete mod notices tagged with its tick and scene epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModNoticeBatch {
    pub tick: u64,
    pub epoch: u16,
    pub notices: Vec<sim::notice::ModNotice>,
}

/// Maximum queued notice batches retained while waiting for the presented
/// snapshot to reach each batch's tick.
const MAX_QUEUED_NOTICE_BATCHES: usize = 256;

/// Maximum raw encoded file size read for one mod audio clip (4 MiB).
#[cfg(feature = "wasm-mods")]
pub const MAX_MOD_AUDIO_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Maximum failed or over-limit audio paths remembered per view mod.
#[cfg(feature = "wasm-mods")]
pub const MAX_FAILED_AUDIO_CLIPS: usize = 256;

/// Maximum concurrent background audio clip decodes per view mod.
#[cfg(feature = "wasm-mods")]
const MAX_PENDING_AUDIO_DECODES: usize = 8;

/// Maximum audio files preloaded from a mod's `audio/` folder at mount.
#[cfg(feature = "wasm-mods")]
const MAX_PRELOAD_AUDIO_FILES: usize = 16;

/// Discrete `ModNotice` batches delivered over the reliable stream (or solo
/// loopback) waiting for the presented snapshot of their tick.
#[derive(Resource, Default, Debug, Clone)]
pub struct IncomingModNotices {
    epoch: Option<u16>,
    batches: Vec<ModNoticeBatch>,
}

impl IncomingModNotices {
    /// Updates the active scene epoch and drops any queued batches from other epochs.
    pub fn set_epoch(&mut self, epoch: u16) {
        if self.epoch != Some(epoch) {
            self.epoch = Some(epoch);
            self.batches.retain(|batch| batch.epoch == epoch);
        }
    }

    /// Queues one tick's notice batch if it belongs to the active scene epoch.
    pub fn push_batch(&mut self, batch: ModNoticeBatch) {
        if batch.notices.is_empty() {
            return;
        }
        if let Some(active) = self.epoch {
            if batch.epoch != active {
                return;
            }
        } else {
            self.epoch = Some(batch.epoch);
        }
        self.batches.push(batch);
        if self.batches.len() > MAX_QUEUED_NOTICE_BATCHES {
            let overflow = self.batches.len() - MAX_QUEUED_NOTICE_BATCHES;
            self.batches.drain(..overflow);
        }
    }

    /// Drains all queued notices whose tick is at or before `shown_tick`,
    /// keeping notices for future ticks until their snapshot is presented.
    pub fn drain_through(&mut self, shown_tick: u64) -> Vec<sim::notice::ModNotice> {
        let mut ready = Vec::new();
        let mut kept = Vec::new();
        for batch in self.batches.drain(..) {
            if batch.tick <= shown_tick {
                ready.extend(batch.notices);
            } else {
                kept.push(batch);
            }
        }
        self.batches = kept;
        ready
    }

    /// Clears all queued batches without changing the active scene epoch.
    pub fn clear(&mut self) {
        self.batches.clear();
    }

    /// Returns whether no notice batches are queued.
    pub fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }
}

/// Active mod camera command for the current frame.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq)]
pub struct ModCameraCommand(pub Option<ModCameraPose>);

/// Dedicated flag indicating whether a `[view_wasm]` mod modified the camera
/// this frame. Never mutates [`crate::play_view::CameraTaken`].
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModCameraActive(pub bool);

/// Look-angle steering command requested by a `[view_wasm]` mod for this frame
/// (View ABI v2, `set_look_steer`). Applied via `sim_host::steer_look` before
/// `player_command`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModLookSteerPose {
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub blend: f32,
    pub flags: u32,
}

/// Active mod look-steering command for the current frame.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq)]
pub struct ModLookSteer(pub Option<ModLookSteerPose>);

/// Pending 3D world-space marker from a `[view_wasm]` mod (game-space metres)
/// to be projected through this frame's camera in `PostUpdate`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PendingWorldMarker {
    pub id: u32,
    pub entity_id: u32,
    pub pos: [f32; 3],
    pub color: [f32; 4],
    pub size_px: f32,
    pub style: u32,
    pub flags: u32,
}

/// Active 3D world-space markers emitted by `[view_wasm]` mods this frame.
#[derive(Resource, Default, Debug, Clone)]
pub struct ModWorldMarkers(pub Vec<PendingWorldMarker>);

/// Snapshot of the previous frame's active `SceneCamera` pose and viewport
/// size, captured in `PostUpdate` and exposed via `ViewInputState` in `Update`.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct LastSceneCamera {
    pub pos: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
    pub viewport_w: f32,
    pub viewport_h: f32,
}

impl Default for LastSceneCamera {
    fn default() -> Self {
        Self {
            pos: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            fov: 55.0,
            viewport_w: 0.0,
            viewport_h: 0.0,
        }
    }
}

/// Tracks previous-frame held tag bitmasks per view mod so `pressed_tags` is
/// exact edge-triggered even across rebinds or gamepad inputs.
#[derive(Resource, Default, Debug)]
pub struct ViewInputTracker {
    pub prev_held: BTreeMap<String, u64>,
}

#[cfg(feature = "wasm-mods")]
struct DecodedClipResult {
    rel_path: String,
    result: Option<(audio::Clip, usize)>,
}

/// Off-main-thread bounded audio clip cache for one mounted `[view_wasm]` mod.
///
/// Enforces relative path checks, canonical mod-folder containment, a per-file
/// raw size cap (`MAX_MOD_AUDIO_FILE_BYTES`), a pre-decode cache-space check
/// against `MAX_AUDIO_CLIP_CACHE_BYTES` (16 MiB), and a negative cache capped
/// at `MAX_FAILED_AUDIO_CLIPS` (256) paths so broken or oversized clips are not
/// retried every frame.
#[cfg(feature = "wasm-mods")]
pub struct ModAudioCache {
    mod_id: String,
    root_dir: PathBuf,
    loaded_clips: BTreeMap<String, usize>,
    cached_clip_bytes: usize,
    failed_clips: BTreeSet<String>,
    failed_order: VecDeque<String>,
    pending_clips: BTreeSet<String>,
    decode_tx: mpsc::Sender<DecodedClipResult>,
    decode_rx: Mutex<mpsc::Receiver<DecodedClipResult>>,
}

#[cfg(feature = "wasm-mods")]
impl ModAudioCache {
    pub fn new(mod_id: String, root_dir: PathBuf) -> Self {
        let (decode_tx, decode_rx) = mpsc::channel();
        Self {
            mod_id,
            root_dir,
            loaded_clips: BTreeMap::new(),
            cached_clip_bytes: 0,
            failed_clips: BTreeSet::new(),
            failed_order: VecDeque::new(),
            pending_clips: BTreeSet::new(),
            decode_tx,
            decode_rx: Mutex::new(decode_rx),
        }
    }

    /// Clears all loaded, failed, and in-flight clips for a new session.
    pub fn reset(&mut self) {
        self.loaded_clips.clear();
        self.cached_clip_bytes = 0;
        self.failed_clips.clear();
        self.failed_order.clear();
        self.pending_clips.clear();
        let (decode_tx, decode_rx) = mpsc::channel();
        self.decode_tx = decode_tx;
        self.decode_rx = Mutex::new(decode_rx);
    }

    pub fn loaded_count(&self) -> usize {
        self.loaded_clips.len()
    }

    pub fn cached_bytes(&self) -> usize {
        self.cached_clip_bytes
    }

    pub fn failed_count(&self) -> usize {
        self.failed_clips.len()
    }

    pub fn is_failed(&self, rel_path: &str) -> bool {
        self.failed_clips.contains(rel_path)
    }

    pub fn is_loaded(&self, rel_path: &str) -> bool {
        let key = mod_audio_clip_key(&self.mod_id, rel_path);
        self.loaded_clips.contains_key(&key)
    }

    pub fn is_pending(&self, rel_path: &str) -> bool {
        self.pending_clips.contains(rel_path)
    }

    fn record_failure(&mut self, rel_path: &str) {
        if self.failed_clips.contains(rel_path) {
            return;
        }
        if self.failed_clips.len() >= MAX_FAILED_AUDIO_CLIPS
            && let Some(oldest) = self.failed_order.pop_front()
        {
            self.failed_clips.remove(&oldest);
        }
        let owned = rel_path.to_string();
        self.failed_clips.insert(owned.clone());
        self.failed_order.push_back(owned);
    }

    /// Preloads audio files inside `<mod_root>/audio/` on a background thread
    /// so clips shipped by the mod are ready before the first trigger.
    pub fn preload_audio_dir(&mut self) {
        let audio_dir = self.root_dir.join("audio");
        let Ok(entries) = std::fs::read_dir(&audio_dir) else {
            return;
        };
        let mut candidates = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !matches!(
                ext.to_ascii_lowercase().as_str(),
                "wav" | "mp3" | "ogg" | "flac"
            ) {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let rel = format!("audio/{name}");
            if is_safe_mod_rel_path(&rel) {
                candidates.push(rel);
            }
        }
        candidates.sort();
        candidates.truncate(MAX_PRELOAD_AUDIO_FILES);
        if candidates.is_empty() {
            return;
        }
        for rel in &candidates {
            self.pending_clips.insert(rel.clone());
        }
        let root_dir = self.root_dir.clone();
        let tx = self.decode_tx.clone();
        let remaining = MAX_AUDIO_CLIP_CACHE_BYTES.saturating_sub(self.cached_clip_bytes);
        let _ = std::thread::Builder::new()
            .name(format!("mod-audio-preload-{}", self.mod_id))
            .spawn(move || {
                let mut left = remaining;
                for rel_path in candidates {
                    let decoded = decode_mod_clip_bounded(&root_dir, &rel_path, left);
                    if let Some((_, byte_len)) = decoded.as_ref() {
                        left = left.saturating_sub(*byte_len);
                    }
                    if tx
                        .send(DecodedClipResult {
                            rel_path,
                            result: decoded,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
    }

    /// Drains finished background decodes and passes newly loaded clips to `on_ready`.
    pub fn poll_decoded(&mut self, mut on_ready: impl FnMut(String, audio::Clip)) {
        let mut drained = Vec::new();
        if let Ok(rx) = self.decode_rx.lock() {
            while let Ok(item) = rx.try_recv() {
                drained.push(item);
            }
        }
        for DecodedClipResult { rel_path, result } in drained {
            self.pending_clips.remove(&rel_path);
            let key = mod_audio_clip_key(&self.mod_id, &rel_path);
            if self.loaded_clips.contains_key(&key) {
                continue;
            }
            match result {
                Some((clip, byte_len))
                    if self.cached_clip_bytes.saturating_add(byte_len)
                        <= MAX_AUDIO_CLIP_CACHE_BYTES =>
                {
                    self.cached_clip_bytes += byte_len;
                    self.loaded_clips.insert(key.clone(), byte_len);
                    on_ready(key, clip);
                }
                _ => {
                    self.record_failure(&rel_path);
                }
            }
        }
    }

    /// Returns the audio bank key for `rel_path` if already decoded. Otherwise
    /// queues a bounded background decode without blocking the main thread.
    pub fn request_clip(&mut self, rel_path: &str) -> Option<String> {
        if !is_safe_mod_rel_path(rel_path) {
            return None;
        }
        let key = mod_audio_clip_key(&self.mod_id, rel_path);
        if self.loaded_clips.contains_key(&key) {
            return Some(key);
        }
        if self.failed_clips.contains(rel_path) {
            return None;
        }
        let remaining = MAX_AUDIO_CLIP_CACHE_BYTES.saturating_sub(self.cached_clip_bytes);
        if remaining == 0 {
            self.record_failure(rel_path);
            return None;
        }
        if self.pending_clips.contains(rel_path)
            || self.pending_clips.len() >= MAX_PENDING_AUDIO_DECODES
        {
            return None;
        }
        let rel_owned = rel_path.to_string();
        self.pending_clips.insert(rel_owned.clone());
        let root_dir = self.root_dir.clone();
        let tx = self.decode_tx.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("mod-audio-decode-{}", self.mod_id))
            .spawn(move || {
                let result = decode_mod_clip_bounded(&root_dir, &rel_owned, remaining);
                let _ = tx.send(DecodedClipResult {
                    rel_path: rel_owned,
                    result,
                });
            });
        if spawned.is_err() {
            self.pending_clips.remove(rel_path);
            self.record_failure(rel_path);
        }
        None
    }
}

/// Reads and decodes a mod audio clip within `MAX_MOD_AUDIO_FILE_BYTES` and
/// `remaining_cache_bytes`, checking remaining cache space before decoding.
#[cfg(feature = "wasm-mods")]
pub fn decode_mod_clip_bounded(
    root_dir: &Path,
    rel_path: &str,
    remaining_cache_bytes: usize,
) -> Option<(audio::Clip, usize)> {
    if remaining_cache_bytes == 0 {
        return None;
    }
    // Every supported audio format expands or stays close to raw size once
    // decoded to 32-bit floats, except for a tiny container header (~64 B).
    let max_read = MAX_MOD_AUDIO_FILE_BYTES.min((remaining_cache_bytes as u64).saturating_add(64));
    let bytes = record::read_mod_file_bounded(root_dir, rel_path, max_read).ok()?;
    if bytes.len().saturating_sub(64) > remaining_cache_bytes {
        return None;
    }
    let clip = audio::Clip::decode(&bytes).ok()?;
    let byte_len = clip.decoded_bytes();
    if byte_len > remaining_cache_bytes {
        return None;
    }
    Some((clip, byte_len))
}

#[cfg(feature = "wasm-mods")]
fn mod_audio_tag(mod_id: &str) -> u32 {
    let hash = blake3::hash(mod_id.as_bytes());
    let b = hash.as_bytes();
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

#[cfg(feature = "wasm-mods")]
struct MountedViewMod {
    mod_id: String,
    audio_tag: u32,
    guest: wasm_host::ViewGuest,
    audio_cache: ModAudioCache,
    reported_bus_rejects: BTreeSet<String>,
}

#[cfg(feature = "wasm-mods")]
fn view_profile_digest(loaded: &crate::profile::LoadedProfile) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-view-profile-v1\n");
    for &(sim_idx, pos) in &loaded.sim_mod_indices {
        hasher.update(&sim_idx.to_le_bytes());
        hasher.update(loaded.solved_mods[pos].manifest.id.as_bytes());
        hasher.update(&[0]);
    }
    let mut specs: Vec<(i32, usize, &record::SolvedMod, &record::ViewWasmSection)> = Vec::new();
    for (load_index, solved) in loaded.solved_mods.iter().enumerate() {
        if let Some(section) = solved.manifest.view_wasm.as_ref() {
            specs.push((section.priority, load_index, solved, section));
        }
    }
    specs.sort_by_key(|(priority, load_index, _, _)| (*priority, *load_index));
    for (priority, load_index, solved, section) in specs {
        hasher.update(solved.manifest.id.as_bytes());
        hasher.update(&[0]);
        hasher.update(&priority.to_le_bytes());
        hasher.update(&(load_index as u64).to_le_bytes());
        hasher.update(solved.root.to_string_lossy().as_bytes());
        hasher.update(&[0]);
        hasher.update(section.module.as_bytes());
        hasher.update(&[0]);
        for list in [&section.components, &section.targets, &section.notices] {
            hasher.update(&(list.len() as u32).to_le_bytes());
            for item in list {
                hasher.update(item.as_bytes());
                hasher.update(&[0]);
            }
        }
        match record::read_view_wasm_module(&solved.manifest.id, &solved.root, section) {
            Ok(bytes) => {
                hasher.update(&[1]);
                hasher.update(blake3::hash(&bytes).as_bytes());
            }
            Err(err) => {
                hasher.update(&[0]);
                hasher.update(err.as_bytes());
            }
        }
    }
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "wasm-mods")]
fn mount_one_view_mod(
    host: &wasm_host::Host,
    priority: i32,
    load_index: usize,
    solved: &record::SolvedMod,
    section: &record::ViewWasmSection,
) -> Result<MountedViewMod, String> {
    let bytes = record::read_view_wasm_module(&solved.manifest.id, &solved.root, section)?;
    let validated =
        wasm_host::validate_view(&solved.manifest.id, &bytes).map_err(|f| f.to_string())?;
    let compiled = wasm_host::CompiledView::compile(host, &validated).map_err(|f| f.to_string())?;
    let config = wasm_host::ViewGuestConfig {
        mod_id: solved.manifest.id.clone(),
        priority,
        load_index,
        components: section.components.clone(),
        targets: section.targets.clone(),
        notices: section.notices.clone(),
        allow_look_steer: solved.manifest.capabilities.view_look_steer,
    };
    let guest = wasm_host::ViewGuest::new(compiled, config).map_err(|f| f.to_string())?;
    let mut audio_cache = ModAudioCache::new(solved.manifest.id.clone(), solved.root.clone());
    audio_cache.preload_audio_dir();
    Ok(MountedViewMod {
        audio_tag: mod_audio_tag(&solved.manifest.id),
        mod_id: solved.manifest.id.clone(),
        guest,
        audio_cache,
        reported_bus_rejects: BTreeSet::new(),
    })
}

/// Live runtime holding all mounted `[view_wasm]` guests in `(priority, load_index)` order.
#[derive(Resource)]
pub struct ViewModRuntime {
    #[cfg(feature = "wasm-mods")]
    guests: Vec<MountedViewMod>,
    #[cfg(feature = "wasm-mods")]
    sim_mod_id_by_index: BTreeMap<u16, String>,
    #[cfg(feature = "wasm-mods")]
    last_scene_generation: u64,
    /// Content digest of the mounted view profile so edits or switches rebuild cleanly.
    mounted_digest: Option<[u8; 32]>,
    /// Whether client-only mods are permitted in the active session (host/solo policy).
    allow_client_mods: bool,
}

impl Default for ViewModRuntime {
    fn default() -> Self {
        Self {
            #[cfg(feature = "wasm-mods")]
            guests: Vec::new(),
            #[cfg(feature = "wasm-mods")]
            sim_mod_id_by_index: BTreeMap::new(),
            #[cfg(feature = "wasm-mods")]
            last_scene_generation: 0,
            mounted_digest: None,
            allow_client_mods: true,
        }
    }
}

impl ViewModRuntime {
    /// True when no `[view_wasm]` mods are mounted (enables the zero-alloc fast path).
    pub fn is_empty(&self) -> bool {
        #[cfg(feature = "wasm-mods")]
        {
            self.guests.is_empty()
        }
        #[cfg(not(feature = "wasm-mods"))]
        {
            true
        }
    }

    /// Returns the IDs of all currently mounted `[view_wasm]` mods in execution order.
    pub fn mounted_mod_ids(&self) -> Vec<String> {
        #[cfg(feature = "wasm-mods")]
        {
            self.guests.iter().map(|g| g.mod_id.clone()).collect()
        }
        #[cfg(not(feature = "wasm-mods"))]
        {
            Vec::new()
        }
    }

    /// Returns a mutable reference to one mounted mod's audio cache, if mounted.
    #[cfg(feature = "wasm-mods")]
    pub fn audio_cache_mut(&mut self, mod_id: &str) -> Option<&mut ModAudioCache> {
        self.guests
            .iter_mut()
            .find(|g| g.mod_id == mod_id)
            .map(|g| &mut g.audio_cache)
    }

    /// Unmounts all active `[view_wasm]` guests and clears session state.
    pub fn unmount(&mut self) {
        #[cfg(feature = "wasm-mods")]
        {
            self.guests.clear();
            self.sim_mod_id_by_index.clear();
            self.last_scene_generation = 0;
        }
        self.mounted_digest = None;
    }

    /// Resets every mounted guest and its clip cache for a fresh session
    /// without recompiling unchanged WASM modules.
    pub fn reset_session(&mut self) {
        #[cfg(feature = "wasm-mods")]
        {
            self.last_scene_generation = 0;
            for mounted in &mut self.guests {
                mounted.guest.reset_for_session();
                mounted.audio_cache.reset();
                mounted.audio_cache.preload_audio_dir();
                mounted.reported_bus_rejects.clear();
            }
        }
    }

    /// Applies the session's `allow_client_mods` policy for `profile`.
    /// Mounts or resets `profile`'s view mods only when `allow_client_mods` is
    /// true; unmounts any previously mounted view mods otherwise.
    pub fn apply_policy(
        &mut self,
        profile: Option<&crate::profile::LoadedProfile>,
        allow_client_mods: bool,
    ) -> Result<(), String> {
        self.allow_client_mods = allow_client_mods;
        if !allow_client_mods {
            self.unmount();
            return Ok(());
        }
        match profile {
            Some(loaded) => self.mount_profile(loaded),
            None => {
                self.unmount();
                Ok(())
            }
        }
    }

    /// Mounts all `[view_wasm]` mods declared in `loaded`, sorted in ascending
    /// `(priority, load_index)` order. Always resets guest state and clip caches
    /// for the new session, and skips any failing mod with a logged warning
    /// without leaving half-mounted state behind.
    pub fn mount_profile(&mut self, loaded: &crate::profile::LoadedProfile) -> Result<(), String> {
        #[cfg(feature = "wasm-mods")]
        {
            let digest = view_profile_digest(loaded);
            if self.mounted_digest == Some(digest) {
                self.reset_session();
                return Ok(());
            }

            let mut sim_mod_id_by_index = BTreeMap::new();
            for &(sim_idx, pos) in &loaded.sim_mod_indices {
                if let Ok(idx16) = u16::try_from(sim_idx) {
                    sim_mod_id_by_index.insert(idx16, loaded.solved_mods[pos].manifest.id.clone());
                }
            }

            let mut specs: Vec<(i32, usize, &record::SolvedMod, &record::ViewWasmSection)> =
                Vec::new();
            for (load_index, solved) in loaded.solved_mods.iter().enumerate() {
                if let Some(section) = solved.manifest.view_wasm.as_ref() {
                    specs.push((section.priority, load_index, solved, section));
                }
            }
            if specs.is_empty() {
                self.guests.clear();
                self.sim_mod_id_by_index = sim_mod_id_by_index;
                self.last_scene_generation = 0;
                self.mounted_digest = Some(digest);
                return Ok(());
            }

            specs.sort_by_key(|(priority, load_index, _, _)| (*priority, *load_index));
            let host = match session::mod_hooks::shared_host() {
                Ok(host) => host,
                Err(err) => {
                    self.unmount();
                    return Err(err);
                }
            };

            let mut new_guests = Vec::with_capacity(specs.len());
            for (priority, load_index, solved, section) in specs {
                match mount_one_view_mod(host, priority, load_index, solved, section) {
                    Ok(mounted) => new_guests.push(mounted),
                    Err(err) => {
                        warn!(
                            target: "mods",
                            mod_id = %solved.manifest.id,
                            "skipping view_wasm mod that failed to mount: {err}"
                        );
                    }
                }
            }
            self.guests = new_guests;
            self.sim_mod_id_by_index = sim_mod_id_by_index;
            self.last_scene_generation = 0;
            self.mounted_digest = Some(digest);
            Ok(())
        }
        #[cfg(not(feature = "wasm-mods"))]
        {
            let _ = loaded;
            self.mounted_digest = Some([0; 32]);
            Ok(())
        }
    }
}

/// Plugin wiring `ViewModRuntime`, `IncomingModNotices`, and `ModCameraCommand`
/// into `Update.before(crate::ui_view::Stepped)`.
pub struct ViewModPlugin;

impl Plugin for ViewModPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<IncomingModNotices>()
            .init_resource::<ViewModRuntime>()
            .init_resource::<ModCameraCommand>()
            .init_resource::<ModCameraActive>()
            .init_resource::<ModLookSteer>()
            .init_resource::<ModWorldMarkers>()
            .init_resource::<LastSceneCamera>()
            .init_resource::<ViewInputTracker>()
            .add_systems(Update, step_view_mods.before(crate::ui_view::Stepped))
            .add_systems(
                PostUpdate,
                project_world_markers
                    .after(bevy::transform::TransformSystems::Propagate)
                    .before(crate::ui_view::Floated),
            );
    }
}

/// Projects `[view_wasm]` world-space markers through this frame's scene camera
/// right before `ui_view::Floated`, giving zero-frame-lag screen reticles, and
/// records the camera pose + viewport for next frame's `ViewInputState`.
fn project_world_markers(
    markers: Res<ModWorldMarkers>,
    mut last_cam: ResMut<LastSceneCamera>,
    cameras: Query<(&GlobalTransform, &Camera, &Projection), crate::lifecycle_view::SceneCamera>,
    mut ui: Option<ResMut<crate::ui_view::Ui>>,
) {
    if let Ok((cam_tf, camera, projection)) = cameras.single() {
        let to_game = crate::scene::game_to_bevy().inverse();
        let pos = to_game * cam_tf.translation();
        let fwd = (to_game * cam_tf.forward().as_vec3()).normalize_or_zero();
        let yaw = fwd.y.atan2(fwd.x).to_degrees();
        let pitch = (-fwd.z).clamp(-1.0, 1.0).asin().to_degrees();
        let fov = match projection {
            Projection::Perspective(p) => p.fov.to_degrees(),
            _ => 55.0,
        };
        let vp = camera.logical_viewport_size().unwrap_or(Vec2::ZERO);
        *last_cam = LastSceneCamera {
            pos: pos.to_array(),
            yaw,
            pitch,
            fov,
            viewport_w: vp.x,
            viewport_h: vp.y,
        };
    }

    let Some(ui) = ui.as_deref_mut() else {
        return;
    };
    ui.vm.world_markers.clear();
    if markers.0.is_empty() {
        return;
    }
    let Ok((cam_tf, camera, _)) = cameras.single() else {
        return;
    };
    let mut projected: Vec<(f32, usize, ui::vm::WorldMarkerView)> =
        Vec::with_capacity(markers.0.len());
    for (order, m) in markers.0.iter().enumerate() {
        let world_bevy = crate::scene::game_to_bevy() * Vec3::from_array(m.pos);
        // Reject markers behind the camera plane.
        let in_cam = cam_tf.affine().inverse().transform_point3(world_bevy);
        if in_cam.z >= 0.0 {
            continue;
        }
        let Some(ndc) = camera.world_to_ndc(cam_tf, world_bevy) else {
            continue;
        };
        if !ndc.x.is_finite() || !ndc.y.is_finite() {
            continue;
        }
        let sx = (ndc.x + 1.0) * 0.5;
        let sy = (1.0 - ndc.y) * 0.5;
        if !(-0.1..=1.1).contains(&sx) || !(-0.1..=1.1).contains(&sy) {
            continue;
        }
        projected.push((
            in_cam.z,
            order,
            ui::vm::WorldMarkerView {
                id: m.id,
                screen: [sx, sy],
                color: m.color,
                size_px: m.size_px,
                style: m.style,
            },
        ));
    }
    // Sort back-to-front by camera depth (`in_cam.z` is negative in front of
    // camera, so smaller = farther), breaking ties stably by emission order.
    projected.sort_by(|(za, oa, _), (zb, ob, _)| za.total_cmp(zb).then_with(|| oa.cmp(ob)));
    ui.vm
        .world_markers
        .extend(projected.into_iter().map(|(_, _, view)| view));
}

/// Builds `count` colored sprite particles oriented in a hemisphere around
/// `normal`, expanding to `radius` metres over `life_ms`.
#[cfg(feature = "wasm-mods")]
pub fn burst_particles(
    pos: [f32; 3],
    normal: [f32; 3],
    color: [f32; 3],
    count: u32,
    radius: f32,
    now_ms: f32,
    life_ms: f32,
) -> Vec<asset_ja::fx::Spawned> {
    use asset_ja::fx::{Flags, sprite_particle};

    let n = count.clamp(1, MAX_BURST_PARTICLES) as usize;
    let dir = Vec3::from_array(normal).normalize_or_zero();
    let dir = if dir.length_squared() < 1e-6 {
        Vec3::Z
    } else {
        dir
    };
    let ref_axis = if dir.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let u = dir.cross(ref_axis).normalize_or_zero();
    let v = dir.cross(u).normalize_or_zero();

    let origin_units = Vec3::from_array(pos) / asset_ja::UNIT;
    let life_secs = (life_ms / 1000.0).max(0.016);
    let speed_units = (radius.max(0.05) / asset_ja::UNIT) / life_secs;
    let size_units = (radius.clamp(0.05, 16.0) * 0.25 / asset_ja::UNIT).clamp(2.0, 24.0);
    let rgb = Vec3::from_array(color);

    let mut out = Vec::with_capacity(n);
    let golden_angle = 2.399_963_2_f32;
    for i in 0..n {
        let frac = (i as f32 + 0.5) / (n as f32);
        // Cos(theta) in [0.25, 1.0] keeps every particle moving along `normal`.
        let cos_t = 0.25 + 0.75 * (1.0 - frac);
        let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
        let phi = (i as f32) * golden_angle;
        let ray = dir * cos_t + (u * phi.cos() + v * phi.sin()) * sin_t;
        let scale = 0.55 + 0.45 * ((i as f32 * 0.618_034) % 1.0);

        let mut p = sprite_particle(
            origin_units,
            (size_units, size_units * 0.2),
            (0.9, 0.0),
            now_ms,
            life_ms,
            crate::blade_fx::FLARE,
            Flags::USE_ALPHA,
        );
        p.velocity = ray * (speed_units * scale);
        p.rgb_start = rgb;
        p.rgb_end = rgb * 0.25;
        out.push(p);
    }
    out
}

/// Builds a 3D colored beam line from `from` to `to` (metres) with `width` (metres).
#[cfg(feature = "wasm-mods")]
pub fn beam_line(
    from: [f32; 3],
    to: [f32; 3],
    color: [f32; 3],
    width: f32,
    now_ms: f32,
    life_ms: f32,
) -> asset_ja::fx::Spawned {
    let start_units = Vec3::from_array(from) / asset_ja::UNIT;
    let end_units = Vec3::from_array(to) / asset_ja::UNIT;
    let width_units = (width.clamp(0.01, 2.0) / asset_ja::UNIT).max(0.5);
    let rgb = Vec3::from_array(color);
    let mut line = asset_ja::fx::added_line(
        (start_units, end_units),
        (width_units, width_units * 0.4),
        (1.0, 0.0),
        now_ms,
        life_ms,
        crate::blade_fx::FLARE,
    );
    line.rgb_start = rgb;
    line.rgb_end = rgb;
    line
}

/// Inputs used to construct one read-only [`wasm_host::ViewFrameInput`].
#[cfg(feature = "wasm-mods")]
pub struct FrameInputArgs<'a> {
    pub current: &'a sim::Snapshot,
    pub prev: &'a sim::Snapshot,
    pub alpha: f32,
    pub level: Option<&'a sim::Level>,
    pub own_seat: Option<sim::Seat>,
    pub targeted_object: Option<u32>,
    pub dt_secs: f32,
    pub camera_taken: bool,
    pub ui_open: bool,
    pub notices: Vec<sim::notice::ModNotice>,
    pub sim_mod_id_by_index: &'a BTreeMap<u16, String>,
    pub view_inputs: ViewInputState,
    pub view_inputs_by_mod: BTreeMap<String, ViewInputState>,
    pub allow_client_mods: bool,
}

/// Privacy predicate for exposing a fighter entity to `[view_wasm]` mods.
///
/// Always permits the local player's own entity. For any other fighter:
/// - Strips hidden or unseen invisible non-party / hostile fighters (including
///   PvP avatars in `FriendlyFire::Full` areas).
/// - Strips stealthed (`covert.stealth`) hostile fighters regardless of `Kind`
///   so client-only view mods cannot build stealth-radar cheats.
pub fn view_entity_visible(
    is_own: bool,
    in_party: bool,
    hostile: bool,
    hidden: bool,
    invisible: bool,
    sees_invisible: bool,
    stealth: bool,
) -> bool {
    mod_abi::view::view_entity_visible(
        is_own,
        in_party,
        hostile,
        hidden,
        invisible,
        sees_invisible,
        stealth,
    )
}

/// Whether View ABI v2 look steering (`set_look_steer` / `SUPPRESS_LOOK`) is
/// permitted for the current session and area.
///
/// Disabled whenever client mods are disallowed by the server or when area
/// friendly fire is `Full` (PvP arena).
pub fn look_steer_permitted(
    allow_client_mods: bool,
    friendly_fire: sim::combat::FriendlyFire,
) -> bool {
    mod_abi::view::look_steer_permitted(
        allow_client_mods,
        friendly_fire == sim::combat::FriendlyFire::Full,
    )
}

/// Builds the read-only per-frame input passed to every mounted view guest.
#[cfg(feature = "wasm-mods")]
pub fn build_frame_input(args: FrameInputArgs<'_>) -> Arc<wasm_host::ViewFrameInput> {
    let FrameInputArgs {
        current,
        prev,
        alpha,
        level,
        own_seat,
        targeted_object,
        dt_secs,
        camera_taken,
        ui_open,
        notices,
        sim_mod_id_by_index,
        view_inputs,
        view_inputs_by_mod,
        allow_client_mods,
    } = args;
    let own_entity_state =
        own_seat.and_then(|seat| current.standing(seat).or_else(|| current.body(seat)));
    let own_entity = own_entity_state.map_or(mod_abi::NO_ID, |e| e.id.0);
    let target_entity = targeted_object
        .and_then(|num| sim::target::entity(current, num))
        .map_or(mod_abi::NO_ID, |e| e.id.0);
    let talking = !current.talk.conversations.is_empty();
    let full_ff = level.is_some_and(|lvl| lvl.friendly_fire() == sim::combat::FriendlyFire::Full);
    let mut flags = 0u32;
    if current.paused_by.is_some() {
        flags |= frame_flags::PAUSED;
    }
    if talking {
        flags |= frame_flags::TALKING;
    }
    if camera_taken {
        flags |= frame_flags::CAMERA_TAKEN;
    }
    if ui_open {
        flags |= frame_flags::UI_OPEN;
    }
    if mod_abi::view::look_steer_permitted(allow_client_mods, full_ff) {
        flags |= frame_flags::LOOK_STEER_ALLOWED;
    }

    let instances = level.map(|lvl| sim::Instances::in_snapshot(lvl, current));
    let standing = level.and_then(|lvl| lvl.module().map(|m| current.standings(m)));
    let own_side = sim::module::Side {
        id: own_entity,
        faction: sim::combat::sheet::factions::PLAYER,
        party: true,
    };

    // Privacy check (matches `duel_view.rs:309` and `sim::target::candidates`):
    // determine whether the local player sees invisible creatures.
    let sees_invisible = own_entity_state.is_some_and(|e| {
        e.fighter
            .is_some_and(|f| f.effects.sees_invisible(current.time_ms))
            || e.sheet
                .is_some_and(|s| s.gear.has(sim::combat::gear::traits::TRUE_SEEING))
            || instances
                .as_ref()
                .and_then(|inst| inst.of_entity(e))
                .and_then(|facts| facts.sheet)
                .is_some_and(|s| s.gear.has(sim::combat::gear::traits::TRUE_SEEING))
    });

    // O(N log N) target number -> entity ID index instead of O(N^2) scans.
    let number_to_id: BTreeMap<u32, u32> = current
        .entities
        .iter()
        .filter_map(|e| Some((sim::target::number(e)?, e.id.0)))
        .collect();
    let targetable_ids: BTreeSet<u32> = level
        .map(|lvl| {
            let me_id = (own_entity != mod_abi::NO_ID).then_some(sim::SimId(own_entity));
            sim::target::candidates(lvl, current, me_id)
                .into_iter()
                .filter_map(|c| number_to_id.get(&c.index).copied())
                .collect()
        })
        .unwrap_or_else(BTreeSet::new);

    let prev_pos: BTreeMap<u32, [f32; 3]> =
        prev.entities.iter().map(|e| (e.id.0, e.position)).collect();

    let mut paired: Vec<(ViewEntity, ViewEntityExt)> = Vec::with_capacity(current.entities.len());
    let mut visible_ids: BTreeSet<u32> = BTreeSet::new();
    if own_entity != mod_abi::NO_ID {
        visible_ids.insert(own_entity);
    }
    for e in &current.entities {
        // Privacy filter: strip undetected floor mines/triggers (`ObjectKind::Trigger`
        // without `trap::PARTY_SEES`) so view mods cannot build mine-radar cheats.
        if matches!(
            e.kind,
            sim::Kind::Object(sim::module::ObjectKind::Trigger, _)
        ) && e.object.is_none_or(|o| {
            o.trap & sim::trap::PARTY_SEES == 0 || o.trap & sim::trap::DISABLED != 0
        }) {
            continue;
        }
        let facts = instances.as_ref().and_then(|inst| inst.of_entity(e));
        let sheet = e.sheet.or_else(|| facts.and_then(|f| f.sheet));
        // In full friendly-fire (PvP) areas, other avatars are opponents rather
        // than party allies so entity privacy applies to them as hostiles.
        let in_party = (!full_ff && matches!(e.kind, sim::Kind::Avatar(_)))
            || e.fighter.is_some_and(|f| f.mind.leader.is_some());
        let faction = e
            .fighter
            .and_then(|f| f.faction.or_else(|| sheet.map(|s| s.faction)))
            .unwrap_or(0);
        let hostile = if e.id.0 == own_entity {
            false
        } else if full_ff && matches!(e.kind, sim::Kind::Avatar(_)) {
            true
        } else if e.fighter.is_some() {
            let side = sim::module::Side {
                id: e.id.0,
                faction,
                party: in_party,
            };
            match standing {
                Some(st) => {
                    sim::module::relation(Some(st), side, own_side)
                        == sim::combat::Relation::Hostile
                }
                None => {
                    !in_party
                        && matches!(
                            faction,
                            sim::combat::sheet::factions::HOSTILE_1
                                | sim::combat::sheet::factions::HOSTILE_2
                        )
                }
            }
        } else {
            false
        };
        // Entity privacy filter: never expose hidden, unseen invisible, or
        // stealthed hostile fighters (including PvP opponents) to client-only
        // `[view_wasm]` mods (prevents radar / stealth-reveal cheats).
        if let Some(f) = e.fighter.as_ref()
            && !view_entity_visible(
                e.id.0 == own_entity,
                in_party,
                hostile,
                f.hidden,
                f.effects.invisible(current.time_ms).0,
                sees_invisible,
                f.covert.stealth,
            )
        {
            continue;
        }
        visible_ids.insert(e.id.0);
        let pos = match prev_pos.get(&e.id.0) {
            Some(&p0) => [
                p0[0] + (e.position[0] - p0[0]) * alpha,
                p0[1] + (e.position[1] - p0[1]) * alpha,
                p0[2] + (e.position[2] - p0[2]) * alpha,
            ],
            None => e.position,
        };

        let mut eflags = 0u32;
        if let Some(f) = e.fighter.as_ref() {
            eflags |= entity_flags::FIGHTER;
            if f.hp > 0 {
                eflags |= entity_flags::ALIVE;
            }
            if f.covert.stealth {
                eflags |= entity_flags::STEALTH;
            }
            if hostile {
                eflags |= entity_flags::HOSTILE;
            }
            let targetable = if !targetable_ids.is_empty() {
                targetable_ids.contains(&e.id.0)
            } else {
                f.hp > 0 && hostile
            };
            if targetable {
                eflags |= entity_flags::TARGETABLE;
            }
        }
        if in_party {
            eflags |= entity_flags::PARTY;
        }
        let (hp, max_hp, fp, max_fp) = match e.fighter.as_ref() {
            Some(f) => {
                let (mhp, mfp) = sheet.map_or((f.hp, f.fp), |s| {
                    (i32::from(s.max_hp) * 100, i32::from(s.max_fp) * 100)
                });
                (f.hp, mhp, f.fp, mfp)
            }
            None => (0, 0, 0, 0),
        };
        let yaw = e
            .player
            .map(|p| p.view[1])
            .or_else(|| facts.map(|f| f.yaw))
            .unwrap_or(0.0);
        let anim_id = e.player.map_or(0, |p| p.torso.anim as u16);
        let entity = ViewEntity {
            id: e.id.0,
            flags: eflags,
            pos,
            yaw,
            hp,
            max_hp,
            fp,
            max_fp,
            anim_id,
            faction,
            pad0: 0,
            pad1: 0,
        };

        let aim_pos = e.player.map_or([pos[0], pos[1], pos[2] + 1.0], |p| {
            let chest_u = sim::combat::mind::chest(&p);
            [
                pos[0],
                pos[1],
                pos[2] + (chest_u[2] - p.origin[2]) * asset_ja::UNIT,
            ]
        });
        let velocity = e.player.map_or([0.0; 3], |p| {
            [
                p.velocity[0] * asset_ja::UNIT,
                p.velocity[1] * asset_ja::UNIT,
                p.velocity[2] * asset_ja::UNIT,
            ]
        });
        let saber_style = e.fighter.and_then(|f| f.saber.style).map_or(0, |s| s as u8);
        let saber_lit = u8::from(e.fighter.is_some_and(|f| f.saber.on));
        let grounded = u8::from(e.player.is_some_and(|p| p.ground.is_some()));
        let ext = ViewEntityExt {
            id: e.id.0,
            aim_pos,
            velocity,
            saber_style,
            saber_lit,
            grounded,
            pad0: 0,
            flags_ext: 0,
            pad1: 0,
        };
        paired.push((entity, ext));
    }
    // Sort by `id` once so `READ_ENTITY_BY_ID`, `READ_ENTITY_EXT`, and
    // `EntityGlow` all run in O(log N) with zero secondary index allocations.
    paired.sort_unstable_by_key(|(e, _)| e.id);
    let mut entities = Vec::with_capacity(paired.len());
    let mut entities_ext = Vec::with_capacity(paired.len());
    for (e, ext) in paired {
        entities.push(e);
        entities_ext.push(ext);
    }

    // Build a lazy, unremembered Arc LOS checker so frames that never call
    // `has_los` avoid `sight_states` allocation and `has_los` never contends
    // on or evicts the sim worker's memoized collision trace cache.
    let los_checker: Option<wasm_host::LosChecker> = level.map(|lvl| {
        let lvl = lvl.clone();
        let door_states = lvl.states_in(current);
        let sight_cell: OnceLock<Option<Vec<u8>>> = OnceLock::new();
        Arc::new(move |a: [f32; 3], b: [f32; 3]| {
            let sight = sight_cell.get_or_init(|| {
                lvl.sight_states(door_states.as_deref(), None)
                    .or_else(|| door_states.clone())
            });
            let trace = lvl.line_unremembered(sight.as_deref(), a, b);
            trace.fraction >= 1.0 && !trace.start_solid
        }) as wasm_host::LosChecker
    });

    // Public (`all_peers`) mod components ONLY — NEVER expose `authority_components`,
    // and filter rows to visible entities so hidden/stealthed fighters' rows never leak.
    let mut components: BTreeMap<String, Vec<(u32, Vec<u8>)>> = BTreeMap::new();
    for section in &current.mod_components {
        let full_name = format!("{}:{}", section.mod_id, section.component_id);
        let rows: Vec<(u32, Vec<u8>)> = section
            .rows
            .iter()
            .filter(|(eid, _)| visible_ids.contains(&eid.0))
            .map(|(eid, bytes)| (eid.0, bytes.clone()))
            .collect();
        if !rows.is_empty() {
            components.insert(full_name, rows);
        }
    }

    let packed_notices = notices
        .into_iter()
        .filter_map(|n| {
            let src_mod = sim_mod_id_by_index.get(&n.mod_index)?;
            Some((src_mod.clone(), n.tag, n.payload))
        })
        .collect();

    Arc::new(wasm_host::ViewFrameInput {
        sim_tick: current.tick,
        info: ViewFrameInfo {
            view_ms: current.time_ms,
            dt_secs,
            alpha,
            own_entity,
            target_entity,
            entity_count: entities.len() as u32,
            flags,
        },
        entities,
        entities_ext,
        view_inputs,
        view_inputs_by_mod,
        los_checker,
        global_los_used: Some(Arc::new(AtomicU32::new(0))),
        components,
        notices: packed_notices,
    })
}

/// Applies one frame's bus removals and writes from a view mod, reporting each
/// rejected write once per key up to a per-mod cap of 256 keys. Returns the
/// newly rejected keys.
#[cfg(feature = "wasm-mods")]
pub fn apply_view_bus_updates(
    bus: &mut ui::bus::UiDataBus,
    mod_id: &str,
    removals: impl IntoIterator<Item = String>,
    writes: impl IntoIterator<Item = (String, wasm_host::ViewBusValue)>,
    reported_rejects: &mut BTreeSet<String>,
) -> Vec<String> {
    let mut newly_rejected = Vec::new();
    for key in removals {
        bus.remove_mod(mod_id, &key);
    }
    for (key, value) in writes {
        if !bus.set_mod(mod_id, &key, to_bus_value(value))
            && reported_rejects.len() < 256
            && reported_rejects.insert(key.clone())
        {
            warn!(
                target: "mods",
                mod_id = %mod_id,
                key = %key,
                "UI data bus rejected write from view_wasm mod (invalid key or 64-key limit reached)"
            );
            newly_rejected.push(key);
        }
    }
    newly_rejected
}

#[cfg(feature = "wasm-mods")]
fn to_bus_value(v: wasm_host::ViewBusValue) -> ui::bus::BusValue {
    match v {
        wasm_host::ViewBusValue::Bool(b) => ui::bus::BusValue::Bool(b),
        wasm_host::ViewBusValue::Int(i) => ui::bus::BusValue::Int(i),
        wasm_host::ViewBusValue::Float(f) => ui::bus::BusValue::Float(f),
        wasm_host::ViewBusValue::Ratio(c, m) => ui::bus::BusValue::Ratio(c, m),
        wasm_host::ViewBusValue::Text(s) => ui::bus::BusValue::Text(s),
        wasm_host::ViewBusValue::Color(c) => ui::bus::BusValue::Color(c),
    }
}

#[cfg(feature = "wasm-mods")]
fn parse_gamepad_button(name: &str) -> Option<GamepadButton> {
    match name.trim() {
        "South" | "A" | "Cross" => Some(GamepadButton::South),
        "East" | "B" | "Circle" => Some(GamepadButton::East),
        "West" | "X" | "Square" => Some(GamepadButton::West),
        "North" | "Y" | "Triangle" => Some(GamepadButton::North),
        "LeftTrigger" | "LB" | "L1" => Some(GamepadButton::LeftTrigger),
        "RightTrigger" | "RB" | "R1" => Some(GamepadButton::RightTrigger),
        "LeftThumb" | "LS" | "L3" => Some(GamepadButton::LeftThumb),
        "RightThumb" | "RS" | "R3" => Some(GamepadButton::RightThumb),
        "DPadUp" => Some(GamepadButton::DPadUp),
        "DPadDown" => Some(GamepadButton::DPadDown),
        "DPadLeft" => Some(GamepadButton::DPadLeft),
        "DPadRight" => Some(GamepadButton::DPadRight),
        _ => None,
    }
}

#[cfg(feature = "wasm-mods")]
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn step_view_mods(
    time: Res<Time>,
    mut runtime: ResMut<ViewModRuntime>,
    mut notices: ResMut<IncomingModNotices>,
    (mut mod_camera, mut mod_look_steer, mut mod_world_markers, mut input_tracker, last_cam): (
        ResMut<ModCameraCommand>,
        ResMut<ModLookSteer>,
        ResMut<ModWorldMarkers>,
        ResMut<ViewInputTracker>,
        Res<LastSceneCamera>,
    ),
    (presented, own_seat, swap, camera_taken, targeted): (
        Option<Res<crate::sim_host::PresentedSnapshot>>,
        Option<Res<crate::sim_host::OwnSeat>>,
        Option<Res<crate::sim_host::SceneSwap>>,
        Option<Res<crate::play_view::CameraTaken>>,
        Option<Res<crate::target_view::Targeted>>,
    ),
    mut ui: Option<ResMut<crate::ui_view::Ui>>,
    (mut hook_visuals, mut blaster_shots, mut combat_added): (
        Option<ResMut<crate::script_fx::HookVisuals>>,
        Option<ResMut<crate::blaster_view::BlasterShots>>,
        Option<ResMut<crate::combat_fx::Added>>,
    ),
    (mut sound_added, mut sound_now, mut sound_cues, mut sound_loops, mut sound_hush): (
        Option<ResMut<crate::sound::Added>>,
        Option<ResMut<crate::sound::Now>>,
        Option<ResMut<crate::sound::Cues>>,
        Option<ResMut<crate::sound::Loops>>,
        Option<ResMut<crate::sound::Hush>>,
    ),
    (mod_inputs, mut outgoing, mod_keys, mod_pads, mod_actions): (
        Option<Res<crate::settings::ActiveModInputs>>,
        Option<ResMut<crate::loot::Outgoing>>,
        Option<Res<crate::settings::ModKeyMap>>,
        Option<Res<crate::settings::ModPadMap>>,
        Option<Res<crate::pad::ModActions>>,
    ),
    (motion, gamepads): (
        Option<Res<bevy::input::mouse::AccumulatedMouseMotion>>,
        Query<&Gamepad>,
    ),
) {
    mod_camera.0 = None;
    mod_look_steer.0 = None;
    mod_world_markers.0.clear();
    // Zero-alloc fast path when no `[view_wasm]` mods are mounted.
    if runtime.guests.is_empty() {
        if !notices.is_empty() {
            notices.clear();
        }
        return;
    }
    let Some(presented) = presented.as_deref() else {
        notices.clear();
        return;
    };

    if let Some(swap_res) = swap.as_deref()
        && u64::from(swap_res.generation) != runtime.last_scene_generation
    {
        let generation = u64::from(swap_res.generation);
        runtime.last_scene_generation = generation;
        input_tracker.prev_held.clear();
        for mounted in &mut runtime.guests {
            mounted.guest.on_scene_swap(generation);
            mounted.reported_bus_rejects.clear();
        }
        if let Some(ui) = ui.as_deref_mut() {
            ui.vm.bus.clear_all_mods();
        }
    }

    let current = presented.0.current();
    let drained = notices.drain_through(current.tick);
    let ui_open = ui.as_deref().is_some_and(|u| u.stack.is_open());
    let cam_taken = camera_taken.as_deref().is_some_and(|c| c.0);

    // Sample shared pointer/stick deltas and per-mod `kind = "view"` inputs.
    let mouse_delta = motion
        .as_deref()
        .map_or([0.0, 0.0], |m| [m.delta.x, m.delta.y]);
    let mut stick_delta = [0.0f32; 2];
    for gp in gamepads.iter() {
        let sx = gp.get(GamepadAxis::RightStickX).unwrap_or(0.0);
        let sy = gp.get(GamepadAxis::RightStickY).unwrap_or(0.0);
        if sx.abs() + sy.abs() > stick_delta[0].abs() + stick_delta[1].abs() {
            stick_delta = [sx, sy];
        }
    }
    let base_view_inputs = ViewInputState {
        pressed_mask: 0,
        held_mask: 0,
        camera_pos: last_cam.pos,
        camera_yaw: last_cam.yaw,
        camera_pitch: last_cam.pitch,
        camera_fov: last_cam.fov,
        mouse_dx: mouse_delta[0],
        mouse_dy: mouse_delta[1],
        stick_rx: stick_delta[0],
        stick_ry: stick_delta[1],
        viewport_w: last_cam.viewport_w,
        viewport_h: last_cam.viewport_h,
    };
    let talking = !current.talk.conversations.is_empty();
    let mut held_by_mod: BTreeMap<String, u64> = BTreeMap::new();
    if let Some(map) = mod_keys.as_deref() {
        // Consume keyboard/mouse `kind = "view"` inputs through `pad::ModActions`
        // so UI/console/menu focus gating (`open_keys` / `kept_mods`) is honored.
        if let Some(actions) = mod_actions.as_deref() {
            for &idx in &actions.held {
                if let Some((entry, _)) = map.entries.get(idx)
                    && let session::mod_hooks::ResolvedModInputKind::View { tag } = entry.kind
                    && tag < 64
                {
                    *held_by_mod.entry(entry.mod_id.clone()).or_insert(0) |= 1u64 << tag;
                }
            }
        }
        // Check resolved `modpad.<mod>.<input>` (or `default_gamepad`) bindings
        // on `View` inputs when gameplay has focus (not in UI or dialogue).
        if !ui_open && !talking {
            if let Some(pad_map) = mod_pads.as_deref() {
                for (entry, chord) in &pad_map.entries {
                    if let session::mod_hooks::ResolvedModInputKind::View { tag } = entry.kind
                        && tag < 64
                        && let Some(chord) = *chord
                        && gamepads
                            .iter()
                            .any(|gp| crate::settings::ModPadMap::chord_held(chord, gp))
                    {
                        *held_by_mod.entry(entry.mod_id.clone()).or_insert(0) |= 1u64 << tag;
                    }
                }
            } else {
                for (entry, _) in &map.entries {
                    if let session::mod_hooks::ResolvedModInputKind::View { tag } = entry.kind
                        && tag < 64
                        && let Some(btn_name) = entry.default_gamepad.as_deref()
                        && let Some(btn) = parse_gamepad_button(btn_name)
                        && gamepads.iter().any(|gp| gp.pressed(btn))
                    {
                        *held_by_mod.entry(entry.mod_id.clone()).or_insert(0) |= 1u64 << tag;
                    }
                }
            }
        }
    }
    let mut view_inputs_by_mod: BTreeMap<String, ViewInputState> = BTreeMap::new();
    for mounted in &runtime.guests {
        let held = held_by_mod.get(&mounted.mod_id).copied().unwrap_or(0);
        let prev = input_tracker
            .prev_held
            .insert(mounted.mod_id.clone(), held)
            .unwrap_or(0);
        let pressed = held & !prev;
        view_inputs_by_mod.insert(
            mounted.mod_id.clone(),
            ViewInputState {
                pressed_mask: pressed,
                held_mask: held,
                ..base_view_inputs
            },
        );
    }

    let allow_client_mods = runtime.allow_client_mods;
    let input = build_frame_input(FrameInputArgs {
        current,
        prev: presented.0.previous(),
        alpha: presented.0.alpha(),
        level: swap.as_deref().map(|s| &s.level),
        own_seat: own_seat.as_deref().map(|s| s.0),
        targeted_object: targeted.as_deref().and_then(|t| t.object),
        dt_secs: time.delta_secs(),
        camera_taken: cam_taken,
        ui_open,
        notices: drained,
        sim_mod_id_by_index: &runtime.sim_mod_id_by_index,
        view_inputs: base_view_inputs,
        view_inputs_by_mod,
        allow_client_mods,
    });
    let now_ms = input.info.view_ms as f64;
    let paused = (input.info.flags & frame_flags::PAUSED) != 0;

    let full_ff = swap
        .as_deref()
        .is_some_and(|s| s.level.friendly_fire() == sim::combat::FriendlyFire::Full);

    // Accumulate all `Additive` camera commands across mods so multiple
    // additive mods (e.g. lock-on offset + hit shake) compose cleanly instead
    // of clobbering each other; an explicit `Override` still takes precedence.
    let mut additive_cam: Option<([f32; 3], [f32; 3], f32, f32, f32)> = None;
    let mut override_cam: Option<ModCameraPose> = None;

    for mounted in &mut runtime.guests {
        // Upload any audio clips whose off-main-thread decode completed.
        mounted.audio_cache.poll_decoded(|key, clip| {
            if let Some(added) = sound_added.as_deref_mut() {
                added.0.push((key, clip));
            }
        });

        let output = match mounted.guest.step(Arc::clone(&input)) {
            wasm_host::ViewStepResult::Ok(out) => out,
            wasm_host::ViewStepResult::Fault(fault) => {
                warn!(
                    target: "mods",
                    mod_id = %mounted.mod_id,
                    trips = mounted.guest.breaker_trips(),
                    disabled_for_session = mounted.guest.is_disabled_for_session(),
                    "view_wasm fault: {fault}"
                );
                if let Some(ui) = ui.as_deref_mut() {
                    ui.vm.bus.clear_mod(&mounted.mod_id);
                }
                continue;
            }
            wasm_host::ViewStepResult::Disabled => continue,
        };

        // 1. UiDataBus removals and writes (auto-prefixed `mod:<mod_id>:<key>`).
        if let Some(ui) = ui.as_deref_mut() {
            apply_view_bus_updates(
                &mut ui.vm.bus,
                &mounted.mod_id,
                output.bus_removals,
                output.bus_writes,
                &mut mounted.reported_bus_rejects,
            );
        }

        // 2. VFX outputs (point lights strictly capped at MAX_LIGHT_PULSES_PER_FRAME).
        let mut pulses_emitted = 0usize;
        for cmd in output.vfx {
            match cmd {
                wasm_host::ViewVfxCommand::Visual {
                    row,
                    entity_id,
                    pos,
                } => {
                    if let Some(visuals) = hook_visuals.as_deref_mut() {
                        let place = match entity_id {
                            Some(id) => crate::script_fx::Place::Hook {
                                on: sim::SimId(id),
                                hook: "impact",
                            },
                            None => crate::script_fx::Place::At(Vec3::from_array(pos)),
                        };
                        visuals.0.push(crate::script_fx::HookVisual { row, place });
                    }
                }
                wasm_host::ViewVfxCommand::LightPulse {
                    pos,
                    color,
                    strength,
                    radius,
                    life_ms,
                } => {
                    if pulses_emitted < MAX_LIGHT_PULSES_PER_FRAME
                        && let Some(shots) = blaster_shots.as_deref_mut()
                    {
                        pulses_emitted += 1;
                        shots.pulses.push(crate::blaster_view::Pulse {
                            at: Vec3::from_array(pos),
                            colour: Vec3::from_array(color),
                            strength,
                            radius,
                            ms: now_ms,
                            lasts: f64::from(life_ms),
                        });
                    }
                }
                wasm_host::ViewVfxCommand::Burst {
                    pos,
                    normal,
                    color,
                    count,
                    radius,
                    life_ms,
                } => {
                    if let Some(added) = combat_added.as_deref_mut() {
                        added.0.extend(burst_particles(
                            pos,
                            normal,
                            color,
                            count,
                            radius,
                            now_ms as f32,
                            life_ms as f32,
                        ));
                    }
                }
                wasm_host::ViewVfxCommand::Beam {
                    from,
                    to,
                    color,
                    width,
                    life_ms,
                } => {
                    if let Some(added) = combat_added.as_deref_mut() {
                        added.0.push(beam_line(
                            from,
                            to,
                            color,
                            width,
                            now_ms as f32,
                            life_ms as f32,
                        ));
                    }
                }
                wasm_host::ViewVfxCommand::EntityGlow {
                    entity_id,
                    color,
                    strength,
                    life_ms,
                } => {
                    let pos = input
                        .entities
                        .binary_search_by_key(&entity_id, |e| e.id)
                        .ok()
                        .map(|idx| input.entities[idx].pos);
                    if pulses_emitted < MAX_LIGHT_PULSES_PER_FRAME
                        && let (Some(shots), Some(pos)) = (blaster_shots.as_deref_mut(), pos)
                    {
                        pulses_emitted += 1;
                        shots.pulses.push(crate::blaster_view::Pulse {
                            at: Vec3::new(pos[0], pos[1], pos[2] + 1.0),
                            colour: Vec3::from_array(color),
                            strength,
                            radius: 1.8,
                            ms: now_ms,
                            lasts: f64::from(life_ms),
                        });
                    }
                }
            }
        }

        // 3. Audio outputs (off-main-thread bounded cache, isolated per-mod channels).
        let audio_tag = mounted.audio_tag;
        for trig in output.audio_triggers {
            match trig {
                wasm_host::ViewAudioTrigger::Audio2d { path, gain, rate } => {
                    if let Some(key) = mounted.audio_cache.request_clip(&path)
                        && let Some(now) = sound_now.as_deref_mut()
                    {
                        now.0.push(crate::sound::NowSound::with_gain_rate(
                            key,
                            gain,
                            f64::from(rate),
                        ));
                    }
                }
                wasm_host::ViewAudioTrigger::Audio3d {
                    path,
                    pos,
                    entity_id,
                    channel,
                    gain,
                    rate,
                } => {
                    if let Some(key) = mounted.audio_cache.request_clip(&path)
                        && let Some(cues) = sound_cues.as_deref_mut()
                    {
                        let mut cue = crate::sound::Cue::at(
                            key,
                            Vec3::from_array(pos) / asset_ja::UNIT,
                            now_ms as f32,
                        );
                        cue.entity = entity_id.map(sim::SimId);
                        cue.channel = audio::Channel::Mod(audio_tag, channel);
                        cue.follows = entity_id.is_some();
                        cue.gain = gain;
                        cue.rate = f64::from(rate);
                        cues.0.push(cue);
                    }
                }
            }
        }
        for lp in output.audio_loops {
            if let Some(key) = mounted.audio_cache.request_clip(&lp.path)
                && let Some(loops) = sound_loops.as_deref_mut()
            {
                let mut hold =
                    crate::sound::Hold::at(key, Vec3::from_array(lp.pos) / asset_ja::UNIT);
                hold.gain = lp.gain;
                hold.rate = f64::from(lp.rate);
                loops.0.push(hold);
            }
        }
        if let Some(hush) = sound_hush.as_deref_mut() {
            for (entity_id, channel) in output.audio_stops {
                hush.0.push((
                    sim::SimId(entity_id),
                    audio::Channel::Mod(audio_tag, channel),
                ));
            }
        }

        // 4. Declared sim mod actions (`send_mod_input`).
        if let (Some(inputs), Some(out)) = (mod_inputs.as_deref(), outgoing.as_deref_mut()) {
            for call in output.actions {
                if let Some((mod_index, tag, during_pause)) =
                    inputs.0.resolve_action(&call.target_mod_id, &call.input_id)
                {
                    if paused && !during_pause {
                        continue;
                    }
                    out.0.push(sim::action::Action::Mod {
                        mod_index,
                        tag,
                        payload: call.payload,
                    });
                } else {
                    warn!(
                        target: "mods",
                        mod_id = %mounted.mod_id,
                        target_mod = %call.target_mod_id,
                        input_id = %call.input_id,
                        "ignoring undeclared view_wasm send_mod_input"
                    );
                }
            }
        }

        // 5. Camera command: compose all `Additive` mods; last `Override` wins.
        if let Some(cam) = output.camera {
            match cam {
                wasm_host::ViewCameraOutput::Additive {
                    offset,
                    dangles,
                    dfov,
                    shake_amp,
                    shake_freq,
                } => {
                    let entry = additive_cam.get_or_insert(([0.0; 3], [0.0; 3], 0.0, 0.0, 0.0));
                    for i in 0..3 {
                        entry.0[i] = (entry.0[i] + offset[i]).clamp(
                            -mod_abi::view::MAX_CAMERA_OFFSET_M,
                            mod_abi::view::MAX_CAMERA_OFFSET_M,
                        );
                        entry.1[i] += dangles[i];
                    }
                    entry.2 = (entry.2 + dfov).clamp(
                        mod_abi::view::MIN_CAMERA_DFOV,
                        mod_abi::view::MAX_CAMERA_DFOV,
                    );
                    if shake_amp >= entry.3 {
                        entry.3 = shake_amp;
                        entry.4 = shake_freq;
                    }
                }
                wasm_host::ViewCameraOutput::Override {
                    pos,
                    angles,
                    fov,
                    blend,
                } => {
                    override_cam = Some(ModCameraPose::Override {
                        pos,
                        angles,
                        fov,
                        blend,
                    });
                }
            }
        }

        // 6. Look-angle steering (View ABI v2; last mod in order wins).
        // Disabled when client mods are disallowed or in full friendly-fire (PvP) areas.
        if mod_abi::view::look_steer_permitted(allow_client_mods, full_ff)
            && let Some(steer) = output.look_steer
        {
            mod_look_steer.0 = Some(ModLookSteerPose {
                yaw_deg: steer.yaw_deg,
                pitch_deg: steer.pitch_deg,
                blend: steer.blend,
                flags: steer.flags,
            });
        }

        // 7. 3D world-space markers (projected in PostUpdate before ui_view::Floated).
        for marker in output.world_markers {
            mod_world_markers.0.push(PendingWorldMarker {
                id: marker.id,
                entity_id: marker.entity_id,
                pos: marker.pos,
                color: marker.color,
                size_px: marker.size_px,
                style: marker.style,
                flags: marker.flags,
            });
        }
    }

    mod_camera.0 = override_cam.or_else(|| {
        additive_cam.map(
            |(offset, dangles, dfov, shake_amp, shake_freq)| ModCameraPose::Additive {
                offset,
                dangles,
                dfov,
                shake_amp,
                shake_freq,
            },
        )
    });
}

#[cfg(not(feature = "wasm-mods"))]
fn step_view_mods(
    mut notices: ResMut<IncomingModNotices>,
    mut mod_camera: ResMut<ModCameraCommand>,
    mut mod_look_steer: ResMut<ModLookSteer>,
    mut mod_world_markers: ResMut<ModWorldMarkers>,
) {
    mod_camera.0 = None;
    mod_look_steer.0 = None;
    mod_world_markers.0.clear();
    if !notices.is_empty() {
        notices.clear();
    }
}
