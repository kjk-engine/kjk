//! Client-side presentation view WASM host integration, discrete `ModNotice`
//! delivery queue, mod audio cache, and mod camera pose bridge.
//!
//! `ViewModPlugin` runs in `Update.before(crate::ui_view::Stepped)` so bus
//! writes from `[view_wasm]` mods are immediately visible to UI layout bindings
//! in the same frame. When zero `[view_wasm]` mods are mounted, `step_view_mods`
//! returns immediately without allocating.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
#[cfg(feature = "wasm-mods")]
use std::collections::VecDeque;
#[cfg(feature = "wasm-mods")]
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
#[cfg(feature = "wasm-mods")]
use std::sync::atomic::AtomicU32;
#[cfg(feature = "wasm-mods")]
use std::sync::{Arc, Mutex, mpsc};

use bevy::prelude::*;
#[cfg(feature = "wasm-mods")]
use mod_abi::view::{
    MAX_AUDIO_CLIP_CACHE_BYTES, MAX_BURST_PARTICLES, MAX_LIGHT_PULSES_PER_FRAME, ViewEntityExt,
    ViewFrameInfo, ViewInputState, frame_flags, is_safe_mod_rel_path,
};
use mod_abi::view::{ViewEntity, entity_flags};
use sim::combat::sheet::flags;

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
    drained: Vec<sim::notice::ModNotice>,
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
        self.drained.clear();
    }

    /// Returns whether no notice batches are queued.
    pub fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }

    /// Saves notices drained by `step_view_mods` this frame so native HUD
    /// systems running in the same `ViewModsStepped` set can read them too.
    #[cfg(feature = "wasm-mods")]
    pub(crate) fn set_drained(&mut self, notices: Vec<sim::notice::ModNotice>) {
        self.drained = notices;
    }

    /// Takes any notices drained earlier in the same frame by `step_view_mods`.
    pub fn take_drained(&mut self) -> Vec<sim::notice::ModNotice> {
        std::mem::take(&mut self.drained)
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

/// The HUD's pointer events this frame, from `ui_view` (UI Data Bus v2).
/// The view mods read `view` and `captured` on the next frame. The game
/// sends the built-in actions in `hud` (`combat_modes`).
#[derive(Resource, Default, Debug, Clone)]
pub struct HudEvents {
    /// Events of controls whose layout names `view:<input_id>:<arg>`: the
    /// `mod_abi::view::ui_event_kind`, the input id and the argument.
    pub view: Vec<(u16, String, i32)>,
    /// Built-in `@hud:*` actions for the game to send.
    pub hud: Vec<ui::bus::HudAction>,
    /// A HUD control is under the free pointer.
    pub captured: bool,
    /// A view mod is mounted, so the HUD tests the pointer each frame.
    pub wanted: bool,
}

impl HudEvents {
    /// Keeps a `view:` event of `kind` for the view mods. At most
    /// `MAX_UI_EVENTS_PER_FRAME` (16) events wait at once.
    pub fn push_view(&mut self, kind: ui::bus::UiEventKind, input_id: String, arg: i32) {
        use mod_abi::view::ui_event_kind;
        let kind = match kind {
            ui::bus::UiEventKind::Click => ui_event_kind::CLICK,
            ui::bus::UiEventKind::RightClick => ui_event_kind::RIGHT_CLICK,
            ui::bus::UiEventKind::WheelUp => ui_event_kind::WHEEL_UP,
            ui::bus::UiEventKind::WheelDown => ui_event_kind::WHEEL_DOWN,
        };
        if self.view.len() < mod_abi::view::MAX_UI_EVENTS_PER_FRAME {
            self.view.push((kind, input_id, arg));
        }
    }
}

/// The cursor a view mod asked for with `set_cursor_mode` this frame,
/// while its combat mode is active (View ABI v3). `sim_host::grab_cursor`
/// reads it through the cursor stack (`session::view_rig::cursor_owner`).
#[derive(Resource, Default, Debug, Clone, PartialEq)]
pub struct ModCursor {
    /// A `mod_abi::view::cursor_mode` value, or none when no mod asked.
    pub mode: Option<u32>,
    /// A KOTOR cursor texture name, or none for the default arrow.
    pub icon: Option<String>,
    /// Last free-cursor world pick while the pointer is over the 3D world and
    /// not captured by the HUD.
    pub pick: Option<mod_abi::view::WorldPickResult>,
    /// Logical window coordinates `[x, y]` of the cursor when `pick` was taken.
    pub pointer: Option<[f32; 2]>,
    /// True on the frame the player left-clicked over the 3D world (not
    /// dragging and not captured by the HUD).
    pub world_click: bool,
}

/// A view mod's camera override while its combat mode is active (View ABI
/// v3). `play_view` places it with `session::view_rig::apply_rig_camera`,
/// up to 12 metres from the controlled character, also while the game is
/// paused.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq)]
pub struct ModRigCamera(pub Option<session::mod_hooks::CameraShot>);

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
/// Whether a `[view_wasm]` mod is allowed to mount under `allow_client_mods`.
/// A mod with a `[sim]` section in the session's synced mod profile counts as
/// part of the game's rules and stays mounted even when client mods are off.
fn view_mod_allowed(
    loaded: &crate::profile::LoadedProfile,
    solved: &record::SolvedMod,
    allow_client_mods: bool,
) -> bool {
    allow_client_mods
        || (solved.manifest.sim.is_some()
            && loaded.sim_mod_index_map.contains_key(&solved.manifest.id))
}

#[cfg(feature = "wasm-mods")]
fn view_profile_digest(
    loaded: &crate::profile::LoadedProfile,
    allow_client_mods: bool,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-view-profile-v2\n");
    hasher.update(&[u8::from(allow_client_mods)]);
    for &(sim_idx, pos) in &loaded.sim_mod_indices {
        hasher.update(&sim_idx.to_le_bytes());
        hasher.update(loaded.solved_mods[pos].manifest.id.as_bytes());
        hasher.update(&[0]);
    }
    let mut specs: Vec<(i32, usize, &record::SolvedMod, &record::ViewWasmSection)> = Vec::new();
    for (load_index, solved) in loaded.solved_mods.iter().enumerate() {
        if let Some(section) = solved.manifest.view_wasm.as_ref()
            && view_mod_allowed(loaded, solved, allow_client_mods)
        {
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
    let requires = &solved.manifest.requires_interfaces;
    let validated = session::mod_hooks::validated_view(&solved.manifest.id, &bytes, requires)?;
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
    /// The view mods whose combat mode was on during the last frame.
    #[cfg(feature = "wasm-mods")]
    last_mode_active: BTreeSet<String>,
    /// Content digest of the mounted view profile so edits or switches rebuild cleanly.
    mounted_digest: Option<[u8; 32]>,
    /// Whether client-only mods are permitted in the active session (host/solo policy).
    allow_client_mods: bool,
    /// Number of times `reset_session()` was invoked (observability for probes/tests).
    session_resets: u64,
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
            #[cfg(feature = "wasm-mods")]
            last_mode_active: BTreeSet::new(),
            mounted_digest: None,
            allow_client_mods: true,
            session_resets: 0,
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

    /// Mounts a pre-instantiated [`wasm_host::ViewGuest`] directly (used by
    /// integration tests covering circuit-breaker lifecycle across scene swaps).
    #[cfg(feature = "wasm-mods")]
    pub fn mount_guest(&mut self, mod_id: impl Into<String>, guest: wasm_host::ViewGuest) {
        let mod_id = mod_id.into();
        let audio_tag = mod_audio_tag(&mod_id);
        let audio_cache = ModAudioCache::new(mod_id.clone(), std::path::PathBuf::new());
        self.guests.push(MountedViewMod {
            audio_tag,
            mod_id,
            guest,
            audio_cache,
            reported_bus_rejects: BTreeSet::new(),
        });
    }

    /// Returns whether `mod_id` is currently disabled by its per-session or
    /// per-scene-swap circuit breaker.
    #[cfg(feature = "wasm-mods")]
    pub fn is_mod_disabled(&self, mod_id: &str) -> bool {
        self.guests
            .iter()
            .find(|g| g.mod_id == mod_id)
            .is_some_and(|g| {
                g.guest.is_disabled_for_session() || g.guest.is_disabled_until_scene_swap()
            })
    }

    /// Unmounts all active `[view_wasm]` guests and clears session state.
    pub fn unmount(&mut self) {
        #[cfg(feature = "wasm-mods")]
        {
            self.guests.clear();
            self.sim_mod_id_by_index.clear();
            self.last_scene_generation = 0;
            self.last_mode_active.clear();
        }
        self.mounted_digest = None;
    }

    /// Resets every mounted guest and its clip cache for a fresh session
    /// without recompiling unchanged WASM modules.
    pub fn reset_session(&mut self) {
        self.session_resets = self.session_resets.wrapping_add(1);
        #[cfg(feature = "wasm-mods")]
        {
            self.last_scene_generation = 0;
            self.last_mode_active.clear();
            for mounted in &mut self.guests {
                mounted.guest.reset_for_session();
                mounted.audio_cache.reset();
                mounted.audio_cache.preload_audio_dir();
                mounted.reported_bus_rejects.clear();
            }
        }
    }

    /// Number of true session resets processed by this runtime.
    pub fn session_resets(&self) -> u64 {
        self.session_resets
    }

    /// Applies the session's `allow_client_mods` policy for `profile`.
    /// When `allow_client_mods` is false, client-only view mods (those without
    /// a `[sim]` section in the synced profile) are unmounted, while view
    /// modules belonging to `[sim]` mods in the session's profile stay mounted.
    pub fn apply_policy(
        &mut self,
        profile: Option<&crate::profile::LoadedProfile>,
        allow_client_mods: bool,
    ) -> Result<(), String> {
        self.allow_client_mods = allow_client_mods;
        match profile {
            Some(loaded) => self.mount_profile_with_policy(loaded, allow_client_mods),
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
        self.mount_profile_with_policy(loaded, true)
    }

    fn mount_profile_with_policy(
        &mut self,
        loaded: &crate::profile::LoadedProfile,
        allow_client_mods: bool,
    ) -> Result<(), String> {
        #[cfg(feature = "wasm-mods")]
        {
            let digest = view_profile_digest(loaded, allow_client_mods);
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
                if let Some(section) = solved.manifest.view_wasm.as_ref()
                    && view_mod_allowed(loaded, solved, allow_client_mods)
                {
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
            let _ = (loaded, allow_client_mods);
            self.mounted_digest = Some([0; 32]);
            Ok(())
        }
    }
}

/// System set containing `step_view_mods` so combat-mode target cycling can
/// order cleanly before view mods read `ViewFrameInfo`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ViewModsStepped;

/// System set containing only the core `step_view_mods` system inside
/// [`ViewModsStepped`], so native HUD systems can run directly after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ViewModsBaseStepped;

/// Returns the mod ID of an active mode that provides `ui.kotor_hud` natively
/// without mounting a `[view_wasm]` guest.
pub fn active_native_hud_mod<'a>(
    caps: Option<&'a crate::combat_modes::ActiveModeCapabilities>,
    view_runtime: Option<&ViewModRuntime>,
) -> Option<&'a str> {
    let mod_id = caps?.provider(sim::hooks::ModeCaps::KOTOR_HUD)?;
    let has_view_wasm = view_runtime.is_some_and(|rt| {
        rt.mounted_mod_ids()
            .iter()
            .any(|mounted| mounted.eq_ignore_ascii_case(mod_id))
    });
    (!has_view_wasm).then_some(mod_id)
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
            .init_resource::<HudEvents>()
            .init_resource::<ModCursor>()
            .init_resource::<ModRigCamera>()
            .add_systems(Update, show_cursor.after(ViewModsStepped))
            .add_systems(
                Update,
                step_view_mods
                    .in_set(ViewModsStepped)
                    .in_set(ViewModsBaseStepped)
                    .after(crate::combat_modes::ModesPublished)
                    .before(crate::ui_view::Stepped),
            )
            .add_systems(
                PostUpdate,
                project_world_markers
                    .after(bevy::transform::TransformSystems::Propagate)
                    .before(crate::ui_view::Floated),
            );
    }
}

/// The largest cursor picture the game shows, in pixels on each side.
const MAX_CURSOR_PX: u32 = 256;

/// The pressed form of KOTOR's arrow (`cursor_icon::DEFAULT`), whose ring
/// glows.
const DEFAULT_PRESSED: &str = "gui_mp_defaultd";

/// Shows KOTOR's own cursor, from the game whose menus show
/// (`ui::assets::GuiAssets::game`). KOTOR 1's arrow is blue and KOTOR 2's
/// is teal. While the left or the right mouse button is held, the arrow's
/// pressed form shows, whose ring glows. Both games draw these two from
/// their Windows executable (`fmt_odyssey::exe_cursor`), and so does kjk.
/// For an install without one, they are the textures `gui_mp_defaultu` and
/// `gui_mp_defaultd` (`cursor_picture`). While a view mod frees the cursor
/// and names one of KOTOR's cursors (`ModCursor::icon`), such as
/// `gui_mp_talku`, that texture shows instead. When a cursor is not found,
/// does not read or is too big, the window shows the system's arrow. Before
/// the menus' files are open, the system's arrow shows too.
#[allow(clippy::type_complexity)]
fn show_cursor(
    mod_cursor: Res<ModCursor>,
    (ui, mouse): (
        Option<Res<crate::ui_view::Ui>>,
        Option<Res<ButtonInput<MouseButton>>>,
    ),
    (screens, photo, overlay, replies, presented): (
        Option<Res<crate::ui_view::UiOpen>>,
        Option<Res<crate::photo_mode::PhotoMode>>,
        Option<Res<crate::reshade::Overlay>>,
        Option<Res<crate::dialogue_view::ReplyInput>>,
        Option<Res<crate::sim_host::PresentedSnapshot>>,
    ),
    mut images: Option<ResMut<Assets<Image>>>,
    windows: Query<(Entity, &bevy::window::CursorOptions), With<bevy::window::PrimaryWindow>>,
    mut commands: Commands,
    (mut loaded, mut shown): (Local<CursorCache>, Local<Option<(vfs::Game, String)>>),
) {
    let Some(game) = (ui.as_deref())
        .and_then(|ui| ui.assets.as_ref())
        .map(|assets| assets.game)
    else {
        return;
    };
    // Avoid redundant cursor updates while the pointer is hidden during 3D play.
    let any_visible = windows.iter().any(|(_, opts)| opts.visible);
    if !any_visible && shown.is_some() {
        return;
    }
    let context = session::view_rig::CursorContext {
        overlay: overlay.is_some_and(|overlay| overlay.0),
        ui_open: screens.is_some_and(|s| s.0) || ui.as_deref().is_some_and(|u| u.stack.is_open()),
        talking: replies.is_some_and(|input| input.active),
        photo: photo.is_some_and(|photo| photo.is_on()),
        minigame: presented.is_some_and(|p| p.0.current().minigame.is_some()),
        mod_mode: mod_cursor.mode,
        rmb_held: false,
    };
    // Let ReShade's overlay use the system cursor.
    let wanted = if context.overlay {
        None
    } else {
        let owns_cursor =
            session::view_rig::cursor_owner(context) == session::view_rig::CursorOwner::ViewMod;
        let held =
            mouse.is_some_and(|mouse| mouse.any_pressed([MouseButton::Left, MouseButton::Right]));
        let name = match mod_cursor.icon.clone().filter(|_| owns_cursor) {
            Some(name) => name,
            None if held => DEFAULT_PRESSED.to_string(),
            None => mod_abi::view::cursor_icon::DEFAULT.to_string(),
        };
        Some((game, name))
    };
    if *shown == wanted {
        return;
    }
    let picture = match (&wanted, images.as_deref_mut()) {
        (Some(key), Some(images)) => {
            if !loaded.contains_key(key) {
                if key
                    .1
                    .eq_ignore_ascii_case(mod_abi::view::cursor_icon::DEFAULT)
                    || key.1.eq_ignore_ascii_case(DEFAULT_PRESSED)
                {
                    // Read both arrow cursors from the executable in a single
                    // disk read so the first mouse press does not hitch.
                    preload_default_cursors(ui.as_deref(), images, game, &mut loaded);
                } else {
                    let entry =
                        cursor_image(ui.as_deref(), images, &key.1).map(|handle| (handle, (0, 0)));
                    loaded.insert(key.clone(), entry);
                }
            }
            loaded.get(key).cloned().flatten()
        }
        _ => None,
    };
    *shown = wanted;
    let icon = match picture {
        Some((handle, hotspot)) => bevy::window::CursorIcon::Custom(
            bevy::window::CustomCursor::Image(bevy::window::CustomCursorImage {
                handle,
                hotspot,
                ..Default::default()
            }),
        ),
        None => bevy::window::CursorIcon::System(bevy::window::SystemCursorIcon::Default),
    };
    for (window, _) in &windows {
        commands.entity(window).insert(icon.clone());
    }
}

/// Resolves cursor texture resref `name` against `resolver`, falling back
/// through [`mod_abi::view::cursor_icon::fallback`] when the active install
/// omits `name` (e.g. TSL ships `gui_mp_killu` instead of `gui_mp_attacku`).
/// Returns the resolved resref name and decoded texture result.
pub fn resolve_cursor_texture<'a>(
    resolver: &vfs::resolver::Resolver,
    name: &'a str,
) -> Option<(&'a str, Result<fmt_odyssey::texture::Texture, String>)> {
    if let Some(found) = resolver.read_texture(name) {
        return Some((name, found));
    }
    let alt = mod_abi::view::cursor_icon::fallback(name)?;
    resolver.read_texture(alt).map(|found| (alt, found))
}

type CursorCache = BTreeMap<(vfs::Game, String), Option<(Handle<Image>, (u16, u16))>>;

/// Reads both default arrow cursors (unpressed and pressed) for `game` in one
/// executable read, falling back to textures (`gui_mp_defaultu` / `gui_mp_defaultd`)
/// when the install has no executable or lacks a group.
#[allow(clippy::type_complexity)]
fn preload_default_cursors(
    ui: Option<&crate::ui_view::Ui>,
    images: &mut Assets<Image>,
    game: vfs::Game,
    loaded: &mut CursorCache,
) {
    use fmt_odyssey::exe_cursor::{ARROW, ARROW_PRESSED};
    let pair = [
        (mod_abi::view::cursor_icon::DEFAULT, ARROW),
        (DEFAULT_PRESSED, ARROW_PRESSED),
    ];
    let from_exe = ui
        .and_then(|ui| ui.assets.as_ref())
        .and_then(|assets| assets.executable())
        .and_then(|path| match std::fs::read(path) {
            Ok(bytes) => match fmt_odyssey::exe_cursor::cursors(&bytes, &[ARROW, ARROW_PRESSED]) {
                Ok(found) => Some(found),
                Err(why) => {
                    warn!(target: "mods", "the game's cursors do not read: {why}");
                    None
                }
            },
            Err(why) => {
                warn!(target: "mods", "the game's executable does not read: {why}");
                None
            }
        });
    for (at, (name, _)) in pair.into_iter().enumerate() {
        let exe_pic = from_exe
            .as_ref()
            .and_then(|list| list.get(at))
            .and_then(|cursor| cursor.as_ref())
            .and_then(|cursor| {
                let handle = rgba_image(images, cursor.width, cursor.height, cursor.rgba.clone())?;
                Some((handle, cursor.hotspot))
            });
        let pic = exe_pic.or_else(|| cursor_image(ui, images, name).map(|handle| (handle, (0, 0))));
        loaded.insert((game, name.to_string()), pic);
    }
}

/// A picture of `width` by `height` pixels from `rgba` (RGBA8, rows from the
/// top), or none when it is empty, larger than `MAX_CURSOR_PX`, or its
/// pixels do not fill it.
fn rgba_image(
    images: &mut Assets<Image>,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
) -> Option<Handle<Image>> {
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    if width == 0 || height == 0 || width > MAX_CURSOR_PX || height > MAX_CURSOR_PX {
        return None;
    }
    if rgba.len() != (width * height * 4) as usize {
        return None;
    }
    let image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::MAIN_WORLD | bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    Some(images.add(image))
}

/// The game's texture `name` as a cursor picture, or none when it is not
/// found, does not read, or is larger than `MAX_CURSOR_PX`.
fn cursor_image(
    ui: Option<&crate::ui_view::Ui>,
    images: &mut Assets<Image>,
    name: &str,
) -> Option<Handle<Image>> {
    let assets = ui?.assets.as_ref()?;
    let (resolved, result) = resolve_cursor_texture(assets.resolver(), name)?;
    let texture = match result {
        Ok(texture) => texture,
        Err(why) => {
            warn!(target: "mods", cursor = resolved, "the cursor texture does not read: {why}");
            return None;
        }
    };
    let (width, height) = (
        u32::try_from(texture.width()).ok()?,
        u32::try_from(texture.height()).ok()?,
    );
    if width == 0 || height == 0 || width > MAX_CURSOR_PX || height > MAX_CURSOR_PX {
        return None;
    }
    rgba_image(images, width, height, texture.rgba(0, 0)?)
}

/// Projects `[view_wasm]` world-space markers through this frame's scene camera
/// right before `ui_view::Floated`, giving zero-frame-lag screen reticles, and
/// records the camera pose + viewport for next frame's `ViewInputState`.
fn project_world_markers(
    markers: Res<ModWorldMarkers>,
    mut last_cam: ResMut<LastSceneCamera>,
    cameras: Query<(&GlobalTransform, &Camera, &Projection), crate::lifecycle_view::SceneCamera>,
    origin: Option<Res<crate::scene::RenderOrigin>>,
    mut ui: Option<ResMut<crate::ui_view::Ui>>,
) {
    if let Ok((cam_tf, camera, projection)) = cameras.single() {
        let to_game = crate::scene::game_to_bevy().inverse();
        let pos = crate::scene::to_game_world(cam_tf.translation(), origin.as_deref());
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
        let world_bevy = crate::scene::to_bevy_world(Vec3::from_array(m.pos), origin.as_deref());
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
    /// The mouse this frame (View ABI v3).
    pub pointer: mod_abi::view::ViewPointerState,
    /// The HUD's `view:` events for each view mod (View ABI v3).
    pub ui_events_by_mod: BTreeMap<String, Vec<mod_abi::view::ViewUiEvent>>,
    /// Where the scene camera stood on the last frame drawn, for
    /// projections and world picks (View ABI v3).
    pub camera: Option<session::view_rig::ViewCamera>,
    /// The view mods whose own switchable combat mode is on. Each of them
    /// reads `frame_flags::MODE_ACTIVE`.
    pub mode_active_mods: BTreeSet<String>,
    /// Whether the player's Click-to-Move option (`game.click_to_move`) is on
    /// (`frame_flags::CLICK_TO_MOVE`).
    pub click_to_move: bool,
    /// What the drawn models say about each object: where its reticle point
    /// stands over its model root, and how large the world pick takes a
    /// creature to be (View ABI v4). It is `None` when nothing is drawn.
    pub drawn: Option<&'a crate::target_view::DrawnTargets>,
    /// The object the cursor was over on the last frame. The world pick
    /// keeps it while the cursor is still over it. It is `None` unless the
    /// player's Steady Hover option is on.
    pub held_hover: Option<u32>,
}

/// How large a world pick takes each kind of object to be: its radius and
/// its height, in metres.
fn pick_size(object_kind: u32) -> (f32, f32) {
    use mod_abi::view::pick_object_kind;
    match object_kind {
        pick_object_kind::DOOR => (1.6, 2.8),
        pick_object_kind::PLACEABLE => (0.5, 1.2),
        pick_object_kind::TRIGGER => (0.75, 0.3),
        _ => (0.4, 1.8),
    }
}

/// The `mod_abi::view::pick_kind` and `pick_object_kind` of an entity a
/// world pick can hit, or none for one it never hits (a waypoint, a sound
/// or a bolt in flight).
fn pick_kinds(kind: &sim::Kind) -> Option<(u32, u32)> {
    use mod_abi::view::{pick_kind, pick_object_kind};
    use sim::module::ObjectKind;
    Some(match kind {
        sim::Kind::Avatar(_) | sim::Kind::Wanderer | sim::Kind::Object(ObjectKind::Creature, _) => {
            (pick_kind::ACTOR, pick_object_kind::CREATURE)
        }
        sim::Kind::Object(ObjectKind::Door, _) => (pick_kind::DOOR, pick_object_kind::DOOR),
        sim::Kind::Object(ObjectKind::Placeable, _) => {
            (pick_kind::PLACEABLE, pick_object_kind::PLACEABLE)
        }
        // KOTOR's traps lie on the floor as mines.
        sim::Kind::Object(ObjectKind::Trigger, _) => (pick_kind::MINE, pick_object_kind::TRIGGER),
        _ => return None,
    })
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

/// Inputs for building [`FrameWorld`], shared between the native Classic HUD
/// and `[view_wasm]` hosts.
pub struct FrameWorldArgs<'a> {
    pub current: &'a sim::Snapshot,
    pub prev: &'a sim::Snapshot,
    pub alpha: f32,
    pub level: Option<&'a sim::Level>,
    pub own_seat: Option<sim::Seat>,
    pub targeted_object: Option<u32>,
    pub camera: Option<session::view_rig::ViewCamera>,
    pub drawn: Option<&'a crate::target_view::DrawnTargets>,
    pub held_hover: Option<u32>,
    pub build_ext: bool,
}

/// Per-frame privacy-filtered world state, world picker, screen projector and
/// lazy LOS checker shared by the native Classic HUD and `[view_wasm]` mods.
pub struct FrameWorld {
    pub own_entity: u32,
    pub target_entity: u32,
    pub tsl: bool,
    #[cfg(feature = "wasm-mods")]
    full_ff: bool,
    entities: Vec<ViewEntity>,
    #[cfg(feature = "wasm-mods")]
    entities_ext: Vec<ViewEntityExt>,
    #[cfg(feature = "wasm-mods")]
    visible_ids: BTreeSet<u32>,
    reticle_points: BTreeMap<u32, [f32; 3]>,
    pick_targets: Vec<session::view_rig::PickTarget>,
    heads: Vec<(usize, [f32; 3])>,
    camera: Option<session::view_rig::ViewCamera>,
    level: Option<sim::Level>,
    door_states: Option<Vec<u8>>,
    sight_states: OnceLock<Option<Vec<u8>>>,
    held_hover: Option<u32>,
}

impl FrameWorld {
    pub fn entities(&self) -> &[ViewEntity] {
        &self.entities
    }

    pub fn entity(&self, id: u32) -> Option<ViewEntity> {
        let idx = self.entities.binary_search_by_key(&id, |e| e.id).ok()?;
        Some(self.entities[idx])
    }

    pub fn reticle_point(&self, id: u32) -> Option<[f32; 3]> {
        self.reticle_points.get(&id).copied()
    }

    pub fn project(&self, point: [f32; 3]) -> Option<mod_abi::view::ViewScreenPoint> {
        self.camera?.project(point)
    }

    pub fn has_los(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        let Some(lvl) = self.level.as_ref() else {
            return true;
        };
        let sight = self.sight_states.get_or_init(|| {
            lvl.sight_states(self.door_states.as_deref(), None)
                .or_else(|| self.door_states.clone())
        });
        let trace = lvl.line_unremembered(sight.as_deref(), a, b);
        trace.fraction >= 1.0 && !trace.start_solid
    }

    pub fn pick_world(&self, x: f32, y: f32, max_m: f32) -> Option<mod_abi::view::WorldPickResult> {
        let camera = self.camera?;
        Some(pick_world_with(
            camera,
            self.level.as_ref(),
            self.door_states.as_deref(),
            &self.pick_targets,
            &self.heads,
            self.held_hover,
            x,
            y,
            max_m,
        ))
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn pick_world_with(
    camera: session::view_rig::ViewCamera,
    level: Option<&sim::Level>,
    door_states: Option<&[u8]>,
    pick_targets: &[session::view_rig::PickTarget],
    heads: &[(usize, [f32; 3])],
    held_hover: Option<u32>,
    x: f32,
    y: f32,
    max_m: f32,
) -> mod_abi::view::WorldPickResult {
    let Some((origin, dir)) = camera.ray([x, y]) else {
        return mod_abi::view::WorldPickResult {
            entity_id: mod_abi::NO_ID,
            ..Default::default()
        };
    };
    let clear = |to: [f32; 3]| {
        let trace = level.map(|lvl| lvl.line_unremembered(door_states, origin, to));
        trace.is_none_or(|trace| trace.fraction >= 1.0 && !trace.start_solid)
    };
    let ground = level.and_then(|lvl| {
        let to: [f32; 3] = std::array::from_fn(|i| origin[i] + dir[i] * max_m);
        let trace = lvl.line_unremembered(door_states, origin, to);
        (trace.fraction < 1.0 && !trace.start_solid).then(|| session::view_rig::GroundHit {
            distance_m: trace.fraction * max_m,
            pos: trace.end,
            walkable: trace.plane.normal[2] >= 0.7,
        })
    });
    let pick =
        session::view_rig::pick_world_held((origin, dir), max_m, pick_targets, ground, held_hover);
    if pick.entity_id != mod_abi::NO_ID {
        return pick;
    }
    let on_window = heads.iter().filter_map(|&(at, point)| {
        let shown = camera.project(point)?;
        let in_front = shown.flags & mod_abi::view::screen_flags::IN_FRONT != 0;
        in_front.then_some(((at, point), [shown.x, shown.y]))
    });
    let near = session::view_rig::nearest_head([x, y], camera.viewport, on_window, |(_, point)| {
        clear(point)
    });
    let Some(target) = near.and_then(|(at, _)| pick_targets.get(at)) else {
        return pick;
    };
    let mut result = session::view_rig::pick_result(target, pick.world_pos, pick.distance_m);
    result.flags |= mod_abi::view::pick_flags::NEAREST;
    result.walkable = pick.walkable;
    result
}

/// Converts [`LastSceneCamera`] into a [`session::view_rig::ViewCamera`] when
/// its viewport has positive extent.
pub fn view_camera_of(last_cam: &LastSceneCamera) -> Option<session::view_rig::ViewCamera> {
    (last_cam.viewport_w >= 1.0 && last_cam.viewport_h >= 1.0).then_some(
        session::view_rig::ViewCamera {
            pos: last_cam.pos,
            yaw_deg: last_cam.yaw,
            pitch_deg: last_cam.pitch,
            fov_deg: last_cam.fov,
            viewport: [last_cam.viewport_w, last_cam.viewport_h],
        },
    )
}

/// Resolves the target object number from `classic_target` first, falling back
/// to `targeted`.
pub fn resolve_targeted_object(
    current: &sim::Snapshot,
    classic_target: Option<&crate::combat_modes::ClassicTarget>,
    targeted: Option<&crate::target_view::Targeted>,
) -> Option<u32> {
    classic_target
        .and_then(|ct| ct.entity_id)
        .and_then(|id| current.get(sim::SimId(id)))
        .and_then(sim::target::number)
        .or_else(|| targeted.and_then(|t| t.object))
}

/// Builds the privacy-filtered entities, pick targets, reticle points and LOS
/// context for one frame.
pub fn build_frame_world(args: FrameWorldArgs<'_>) -> FrameWorld {
    let FrameWorldArgs {
        current,
        prev,
        alpha,
        level,
        own_seat,
        targeted_object,
        camera,
        drawn,
        held_hover,
        build_ext,
    } = args;
    let own_entity_state =
        own_seat.and_then(|seat| current.standing(seat).or_else(|| current.body(seat)));
    let own_entity = own_entity_state.map_or(mod_abi::NO_ID, |e| e.id.0);
    let target_entity = targeted_object
        .and_then(|num| sim::target::entity(current, num))
        .map_or(mod_abi::NO_ID, |e| e.id.0);
    let tsl = level.is_some_and(|lvl| lvl.module().is_some_and(|m| m.game == "tsl"));
    let full_ff = level.is_some_and(|lvl| lvl.friendly_fire() == sim::combat::FriendlyFire::Full);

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

    let _ = build_ext;
    #[cfg(feature = "wasm-mods")]
    let mut paired: Vec<(ViewEntity, Option<ViewEntityExt>)> =
        Vec::with_capacity(current.entities.len());
    #[cfg(not(feature = "wasm-mods"))]
    let mut entities: Vec<ViewEntity> = Vec::with_capacity(current.entities.len());
    let mut visible_ids: BTreeSet<u32> = BTreeSet::new();
    let mut pick_targets: Vec<session::view_rig::PickTarget> = Vec::new();
    let mut reticle_points: BTreeMap<u32, [f32; 3]> = BTreeMap::new();
    if own_entity != mod_abi::NO_ID {
        visible_ids.insert(own_entity);
    }
    for e in &current.entities {
        let pos = match prev_pos.get(&e.id.0) {
            Some(&p0) => [
                p0[0] + (e.position[0] - p0[0]) * alpha,
                p0[1] + (e.position[1] - p0[1]) * alpha,
                p0[2] + (e.position[2] - p0[2]) * alpha,
            ],
            None => e.position,
        };
        let soles = session::view_rig::soles_at(e, pos);
        if let Some(offset) = drawn.and_then(|d| d.offsets.get(&e.id.0)) {
            reticle_points.insert(e.id.0, std::array::from_fn(|i| soles[i] + offset[i]));
        }
        let facts = instances.as_ref().and_then(|inst| inst.of_entity(e));
        let door_open_or_opening =
            matches!(e.kind, sim::Kind::Object(sim::module::ObjectKind::Door, _))
                && e.object.is_some_and(|o| o.state != 0 || o.opening_ms > 0)
                && facts.is_none_or(|f| f.exit().is_none());
        let dead_non_revivable = e.fighter.is_some_and(|f| f.hp <= 0) && !sim::target::revivable(e);
        let non_usable_prop = facts.is_some_and(|f| {
            f.kind == sim::module::ObjectKind::Placeable
                && !f.useable
                && !f.container
                && !sim::target::hostile_placeable(
                    f,
                    &e.object.unwrap_or_else(Default::default),
                    standing,
                )
        });
        // Somebody of another cell can only be looked at.
        let is_guest = drawn.is_some_and(|drawn| drawn.guests.contains(&e.id.0));
        let pick = if e.id.0 == own_entity
            || is_guest
            || door_open_or_opening
            || dead_non_revivable
            || non_usable_prop
        {
            None
        } else {
            pick_kinds(&e.kind).map(|(kind, object_kind)| {
                let (radius_m, height_m) = drawn
                    .and_then(|d| d.sizes.get(&e.id.0))
                    .copied()
                    .unwrap_or_else(|| pick_size(object_kind));
                let trap = e.object.map_or(0, |o| o.trap);
                session::view_rig::PickTarget {
                    entity_id: e.id.0,
                    candidate: mod_abi::view::PickCandidate {
                        kind,
                        is_own: false,
                        found_by_party: trap & sim::trap::PARTY_SEES != 0,
                        disarmed: trap & sim::trap::DISABLED != 0,
                        ..Default::default()
                    },
                    object_kind,
                    flags: 0,
                    feet_m: soles,
                    radius_m,
                    height_m,
                }
            })
        };
        if matches!(
            e.kind,
            sim::Kind::Object(sim::module::ObjectKind::Trigger, _)
        ) && e.object.is_none_or(|o| {
            o.trap & sim::trap::PARTY_SEES == 0 || o.trap & sim::trap::DISABLED != 0
        }) {
            pick_targets.extend(pick);
            continue;
        }
        let sheet = e.sheet.or_else(|| facts.and_then(|f| f.sheet));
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
            facts.is_some_and(|f| {
                sim::target::hostile_placeable(
                    f,
                    &e.object.unwrap_or_else(Default::default),
                    standing,
                )
            })
        };
        if let Some(mut target) = pick {
            let candidate = &mut target.candidate;
            candidate.in_party = in_party;
            candidate.hostile = hostile;
            candidate.sees_invisible = sees_invisible;
            if let Some(f) = e.fighter.as_ref() {
                candidate.hidden = f.hidden;
                candidate.invisible = f.effects.invisible(current.time_ms).0;
                candidate.stealth = f.covert.stealth;
            } else if e.object.is_some_and(|o| o.hidden) {
                candidate.hidden = true;
            }
            if hostile {
                target.flags |= mod_abi::view::pick_flags::HOSTILE;
            }
            if in_party {
                target.flags |= mod_abi::view::pick_flags::PARTY;
            }
            if !hostile && facts.is_some_and(|f| !f.conversation.is_empty()) {
                target.flags |= mod_abi::view::pick_flags::TALKABLE;
            }
            let placed = facts.map_or(sim::module::Opens::Yes, |f| f.opens);
            let locked = e.object.is_some_and(|o| o.locked(placed));
            if locked {
                target.flags |= mod_abi::view::pick_flags::LOCKED;
            }
            if facts.is_some_and(|f| {
                f.useable || f.container || f.kind == sim::module::ObjectKind::Door
            }) {
                target.flags |= mod_abi::view::pick_flags::USABLE;
            }
            pick_targets.push(target);
        }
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

        let mut eflags = 0u32;
        if hostile {
            eflags |= entity_flags::HOSTILE;
        }
        if let Some(f) = e.fighter.as_ref() {
            eflags |= entity_flags::FIGHTER;
            // An unconscious character lies on the ground and is no target.
            if f.hp > 0 && f.alive() {
                eflags |= entity_flags::ALIVE;
            }
            let of_sheet = sheet.map_or(0, |sheet| sheet.flags);
            let is_beast = facts.is_some_and(|facts| facts.has_creature_model());
            let more = [
                (f.covert.stealth, entity_flags::STEALTH),
                (f.unconscious(), entity_flags::UNCONSCIOUS),
                (f.lock.is_some(), entity_flags::HELD),
                (of_sheet & flags::KEPT != 0, entity_flags::PROTECTED),
                (of_sheet & flags::DROID != 0, entity_flags::DROID),
                (is_beast, entity_flags::BEAST),
            ];
            let more = more.iter().filter(|(is_so, _)| *is_so);
            eflags |= more.fold(0, |all, (_, bit)| all | bit);
            let targetable = if !targetable_ids.is_empty() {
                targetable_ids.contains(&e.id.0)
            } else {
                f.hp > 0 && f.alive() && hostile
            };
            if targetable && !is_guest {
                eflags |= entity_flags::TARGETABLE;
            }
        } else if targetable_ids.contains(&e.id.0) {
            eflags |= entity_flags::TARGETABLE;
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
        #[cfg(feature = "wasm-mods")]
        {
            let ext = build_ext.then(|| {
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
                ViewEntityExt {
                    id: e.id.0,
                    aim_pos,
                    velocity,
                    saber_style,
                    saber_lit,
                    grounded,
                    pad0: 0,
                    flags_ext: 0,
                    pad1: 0,
                }
            });
            paired.push((entity, ext));
        }
        #[cfg(not(feature = "wasm-mods"))]
        entities.push(entity);
    }
    #[cfg(feature = "wasm-mods")]
    let (entities, entities_ext) = {
        paired.sort_unstable_by_key(|(e, _)| e.id);
        let mut entities = Vec::with_capacity(paired.len());
        let mut entities_ext = Vec::with_capacity(if build_ext { paired.len() } else { 0 });
        for (e, ext) in paired {
            entities.push(e);
            if let Some(ext) = ext {
                entities_ext.push(ext);
            }
        }
        (entities, entities_ext)
    };
    #[cfg(not(feature = "wasm-mods"))]
    entities.sort_unstable_by_key(|e| e.id);

    let own_soles = own_entity_state.map(session::view_rig::soles_of);
    let heads: Vec<(usize, [f32; 3])> = (pick_targets.iter().enumerate())
        .filter(|(_, target)| mod_abi::view::view_pick_visible(target.candidate))
        .filter(|(_, target)| {
            let marked = matches!(
                target.candidate.kind,
                mod_abi::view::pick_kind::ACTOR | mod_abi::view::pick_kind::PLACEABLE
            ) && target.flags & mod_abi::view::pick_flags::HOSTILE != 0;
            own_soles.is_some_and(|own| {
                let away = sim::math::length(sim::math::sub(target.feet_m, own));
                session::view_rig::in_selection_range(tsl, marked, away)
            })
        })
        .map(|(at, target)| {
            let [x, y, z] = target.feet_m;
            let top = [x, y, z + target.height_m];
            (
                at,
                reticle_points
                    .get(&target.entity_id)
                    .copied()
                    .unwrap_or(top),
            )
        })
        .collect();

    let filtered_reticles: BTreeMap<u32, [f32; 3]> = reticle_points
        .into_iter()
        .filter(|(id, _)| visible_ids.contains(id))
        .collect();
    let level_owned = level.cloned();
    let door_states = level_owned.as_ref().and_then(|lvl| lvl.states_in(current));

    FrameWorld {
        own_entity,
        target_entity,
        tsl,
        #[cfg(feature = "wasm-mods")]
        full_ff,
        entities,
        #[cfg(feature = "wasm-mods")]
        entities_ext,
        #[cfg(feature = "wasm-mods")]
        visible_ids,
        reticle_points: filtered_reticles,
        pick_targets,
        heads,
        camera,
        level: level_owned,
        door_states,
        sight_states: OnceLock::new(),
        held_hover,
    }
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
        pointer,
        ui_events_by_mod,
        camera,
        mode_active_mods,
        click_to_move,
        drawn,
        held_hover,
    } = args;
    let world = build_frame_world(FrameWorldArgs {
        current,
        prev,
        alpha,
        level,
        own_seat,
        targeted_object,
        camera,
        drawn,
        held_hover,
        build_ext: true,
    });
    let talking = !current.talk.conversations.is_empty();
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
    if current.minigame.is_some() {
        flags |= frame_flags::MINIGAME;
    }
    if click_to_move {
        flags |= frame_flags::CLICK_TO_MOVE;
    }
    if current.in_combat {
        flags |= frame_flags::IN_COMBAT;
    }
    if mod_abi::view::look_steer_permitted(allow_client_mods, world.full_ff) {
        flags |= frame_flags::LOOK_STEER_ALLOWED;
    }
    if world.tsl {
        flags |= frame_flags::TSL;
    }

    let los_checker: Option<wasm_host::LosChecker> = world.level.clone().map(|lvl| {
        let door_states = world.door_states.clone();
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

    let world_picker: Option<wasm_host::WorldPicker> = world.camera.map(|camera| {
        let level = world.level.clone();
        let door_states = world.door_states.clone();
        let pick_targets = world.pick_targets;
        let heads = world.heads;
        let held_hover = world.held_hover;
        Arc::new(move |x: f32, y: f32, max_m: f32| {
            pick_world_with(
                camera,
                level.as_ref(),
                door_states.as_deref(),
                &pick_targets,
                &heads,
                held_hover,
                x,
                y,
                max_m,
            )
        }) as wasm_host::WorldPicker
    });
    let projector: Option<wasm_host::ScreenProjector> = world.camera.map(|camera| {
        Arc::new(move |point: [f32; 3]| camera.project(point)) as wasm_host::ScreenProjector
    });

    let mut components: BTreeMap<String, Vec<(u32, Vec<u8>)>> = BTreeMap::new();
    for section in &current.mod_components {
        let full_name = format!("{}:{}", section.mod_id, section.component_id);
        let rows: Vec<(u32, Vec<u8>)> = section
            .rows
            .iter()
            .filter(|(eid, _)| world.visible_ids.contains(&eid.0))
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
            own_entity: world.own_entity,
            target_entity: world.target_entity,
            entity_count: world.entities.len() as u32,
            flags,
        },
        entities: world.entities,
        entities_ext: world.entities_ext,
        view_inputs,
        view_inputs_by_mod,
        los_checker,
        global_los_used: Some(Arc::new(AtomicU32::new(0))),
        components,
        notices: packed_notices,
        pointer,
        ui_events_by_mod,
        world_picker,
        projector,
        mode_active_mods,
        reticle_points: world.reticle_points,
        vehicles: None,
        screens: None,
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
                "UI data bus rejected write from view_wasm mod (invalid key or 256-key limit reached)"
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
        wasm_host::ViewBusValue::Icon(icon) => ui::bus::BusValue::Icon(icon),
        wasm_host::ViewBusValue::Vec2 { x, y, visible } => {
            ui::bus::BusValue::Vec2 { x, y, visible }
        }
    }
}

/// How many pixels of a touchpad's scroll count as one notch of a mouse
/// wheel.
const PIXELS_PER_NOTCH: f32 = 100.0;

/// The mouse wheel's turn this frame in notches. Positive `y` turns away
/// from the player.
pub(crate) fn wheel_notches(scroll: &bevy::input::mouse::AccumulatedMouseScroll) -> Vec2 {
    match scroll.unit {
        bevy::input::mouse::MouseScrollUnit::Line => scroll.delta,
        bevy::input::mouse::MouseScrollUnit::Pixel => scroll.delta / PIXELS_PER_NOTCH,
    }
}

/// How far the cursor moves while a button is held, in pixels, before the
/// hold counts as a drag.
const DRAG_START_PX: f32 = 4.0;

/// The mouse this frame for the view mods and the Classic HUD. `ui_captured` is
/// true when a HUD control or an open screen is under the cursor.
/// `drag_from` keeps where the cursor was when the left or right button
/// went down.
pub fn pointer_state(
    window: Option<(&Window, &bevy::window::CursorOptions)>,
    scripted: Option<&crate::scripted_input::ScriptedPointer>,
    buttons: Option<&ButtonInput<MouseButton>>,
    scroll: Option<&bevy::input::mouse::AccumulatedMouseScroll>,
    ui_captured: bool,
    drag_from: &mut Option<[f32; 2]>,
) -> mod_abi::view::ViewPointerState {
    use mod_abi::view::{pointer_buttons, pointer_flags};
    let mut state = mod_abi::view::ViewPointerState::default();
    let cursor = if let Some(scripted) = scripted.filter(|s| s.resolved.is_some()) {
        state.window_w = scripted.window[0].max(1.0);
        state.window_h = scripted.window[1].max(1.0);
        state.scale_factor = 1.0;
        state.flags |= pointer_flags::CURSOR_VISIBLE;
        scripted.resolved.map(Vec2::from_array)
    } else if let Some((window, options)) = window {
        state.window_w = window.width();
        state.window_h = window.height();
        state.scale_factor = window.scale_factor();
        if options.visible {
            state.flags |= pointer_flags::CURSOR_VISIBLE;
        }
        window.cursor_position()
    } else {
        *drag_from = None;
        return state;
    };
    if let Some(at) = cursor {
        state.cursor_x = at.x;
        state.cursor_y = at.y;
        state.flags |= pointer_flags::IN_WINDOW;
    }
    if ui_captured {
        state.flags |= pointer_flags::UI_CAPTURED;
    }
    if let Some(scroll) = scroll {
        let notches = wheel_notches(scroll);
        state.wheel_x = notches.x;
        state.wheel_y = notches.y;
    }
    if let Some(buttons) = buttons {
        for (button, bit) in [
            (MouseButton::Left, pointer_buttons::LEFT),
            (MouseButton::Right, pointer_buttons::RIGHT),
            (MouseButton::Middle, pointer_buttons::MIDDLE),
        ] {
            if buttons.pressed(button) {
                state.buttons_held |= bit;
            }
            if buttons.just_pressed(button) {
                state.buttons_pressed |= bit;
            }
            if buttons.just_released(button) {
                state.buttons_released |= bit;
            }
        }
    }
    let dragging_buttons = pointer_buttons::LEFT | pointer_buttons::RIGHT;
    if state.buttons_held & dragging_buttons == 0 {
        *drag_from = None;
    } else if let Some(at) = cursor {
        let from = *drag_from.get_or_insert([at.x, at.y]);
        state.drag_dx = at.x - from[0];
        state.drag_dy = at.y - from[1];
        if state.drag_dx.hypot(state.drag_dy) > DRAG_START_PX {
            state.flags |= pointer_flags::DRAGGING;
        }
    }
    state
}

/// Samples all currently held `kind = "view"` input tag bitmasks per mod ID
/// across keyboard (`ModActions`) and gamepad (`ModPadMap` / default bindings).
pub fn sample_held_view_inputs(
    mod_keys: Option<&crate::settings::ModKeyMap>,
    mod_actions: Option<&crate::pad::ModActions>,
    mod_pads: Option<&crate::settings::ModPadMap>,
    mode_ids: Option<&crate::combat_modes::CombatModeIds>,
    active_modes: &crate::combat_modes::ActiveCombatModes,
    gamepads: &Query<&Gamepad>,
    allow_gamepad: bool,
) -> BTreeMap<String, u64> {
    let mut held_by_mod: BTreeMap<String, u64> = BTreeMap::new();
    let Some(map) = mod_keys else {
        return held_by_mod;
    };
    if let Some(actions) = mod_actions {
        for &idx in &actions.held {
            if let Some((entry, _)) = map.entries.get(idx)
                && let session::mod_hooks::ResolvedModInputKind::View { tag } = entry.kind
                && tag < 64
            {
                *held_by_mod.entry(entry.mod_id.clone()).or_insert(0) |= 1u64 << tag;
            }
        }
    }
    if allow_gamepad {
        if let Some(pad_map) = mod_pads {
            for (entry, chord) in &pad_map.entries {
                // `pad::sample` knows in which seat the player sits, so an input of a seat is
                // among the held ones already.
                if entry.channel.is_some()
                    || !crate::combat_modes::mod_input_active(
                        &entry.mod_id,
                        mode_ids,
                        Some(active_modes),
                    )
                {
                    continue;
                }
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
                if entry.channel.is_some()
                    || !crate::combat_modes::mod_input_active(
                        &entry.mod_id,
                        mode_ids,
                        Some(active_modes),
                    )
                {
                    continue;
                }
                if let session::mod_hooks::ResolvedModInputKind::View { tag } = entry.kind
                    && tag < 64
                    && let Some(btn_name) = entry.default_gamepad.as_deref()
                    && let Some(chord) = crate::settings::mod_pad_chord(btn_name)
                    && gamepads
                        .iter()
                        .any(|gp| crate::settings::ModPadMap::chord_held(chord, gp))
                {
                    *held_by_mod.entry(entry.mod_id.clone()).or_insert(0) |= 1u64 << tag;
                }
            }
        }
    }
    held_by_mod
}

#[cfg(feature = "wasm-mods")]
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn step_view_mods(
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
    (used, crafts, joined, rules): (
        Option<ResMut<crate::vehicle_use::VehicleUse>>,
        Option<Res<crate::vehicle_use::DrawnCrafts>>,
        Option<Res<crate::sim_host::OwnView>>,
        Option<Res<crate::profile::ActiveRules>>,
    ),
    (presented, own_seat, swap, camera_taken, targeted, drawn): (
        Option<Res<crate::sim_host::PresentedSnapshot>>,
        Option<Res<crate::sim_host::OwnSeat>>,
        Option<Res<crate::sim_host::SceneSwap>>,
        Option<Res<crate::play_view::CameraTaken>>,
        Option<Res<crate::target_view::Targeted>>,
        Option<Res<crate::target_view::DrawnTargets>>,
    ),
    mut ui: Option<ResMut<crate::ui_view::Ui>>,
    (mut hook_visuals, mut blaster_shots, mut combat_added): (
        Option<ResMut<crate::script_fx::HookVisuals>>,
        Option<ResMut<crate::blaster_view::BlasterShots>>,
        Option<ResMut<crate::fight_effects::Added>>,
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
    (windows, mouse_buttons, scroll, mode_ids, active_modes, mut drag_from): (
        Query<(&Window, &bevy::window::CursorOptions), With<bevy::window::PrimaryWindow>>,
        Option<Res<ButtonInput<MouseButton>>>,
        Option<Res<bevy::input::mouse::AccumulatedMouseScroll>>,
        Option<Res<crate::combat_modes::CombatModeIds>>,
        Res<crate::combat_modes::ActiveCombatModes>,
        Local<Option<[f32; 2]>>,
    ),
    (
        mut hud_events,
        mut mod_cursor,
        mut mod_rig,
        classic_target,
        rtwp_debug,
        scripted_ptr,
        mode_gen,
        active_caps,
        native_hud,
        mut mod_screens,
    ): (
        ResMut<HudEvents>,
        ResMut<ModCursor>,
        ResMut<ModRigCamera>,
        Option<Res<crate::combat_modes::ClassicTarget>>,
        Option<Res<crate::hud_api::RtwpDebugOverlayActive>>,
        Option<Res<crate::scripted_input::ScriptedPointer>>,
        Option<Res<crate::combat_modes::ModeGeneration>>,
        Option<Res<crate::combat_modes::ActiveModeCapabilities>>,
        Option<Res<crate::hud_api::NativeKotorHudRegistered>>,
        Option<ResMut<crate::mod_screens::ModScreens>>,
    ),
) {
    let mut used = used;
    if let Some(used) = used.as_deref_mut() {
        used.mod_camera = None;
    }
    mod_camera.0 = None;
    mod_look_steer.0 = None;
    mod_world_markers.0.clear();
    mod_rig.0 = None;
    let _ = notices.take_drained();
    let scene_changed = mode_gen.as_deref().is_some_and(|g| g.scene_changed);
    let mode_changed = mode_gen.as_deref().is_some_and(|g| g.mode_changed);
    if scene_changed || mode_changed {
        input_tracker.prev_held.clear();
        *drag_from = None;
    }
    let classic_active = native_hud.is_some()
        && active_native_hud_mod(active_caps.as_deref(), Some(&runtime)).is_some();
    hud_events.wanted = !runtime.guests.is_empty() || classic_active;
    // Zero-alloc fast path when no `[view_wasm]` mods are mounted.
    if runtime.guests.is_empty() {
        if !classic_active {
            hud_events.view.clear();
            if mod_cursor.mode.is_some() {
                *mod_cursor = ModCursor::default();
            }
            if !notices.is_empty() {
                notices.clear();
            }
        }
        return;
    }
    let ui_events = if classic_active {
        hud_events.view.clone()
    } else {
        std::mem::take(&mut hud_events.view)
    };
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
        *drag_from = None;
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
    if classic_active {
        notices.set_drained(drained.clone());
    }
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
    let held_by_mod = sample_held_view_inputs(
        mod_keys.as_deref(),
        mod_actions.as_deref(),
        mod_pads.as_deref(),
        mode_ids.as_deref(),
        &active_modes,
        &gamepads,
        !ui_open && !talking,
    );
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

    // The view mods whose own switchable combat mode is on. A mod whose
    // mode turned off since the last frame loses its bus keys, so its
    // combat HUD does not stay on screen. When `mode_changed` is set, rebuild
    // from the current modes and clear every previously active mod's bus keys
    // so an off+on switch between two frames still resets and notifies them.
    let mode_active_mods: BTreeSet<String> = (runtime.guests.iter())
        .filter(|mounted| active_modes.has(&mounted.mod_id))
        .map(|mounted| mounted.mod_id.clone())
        .collect();
    if let Some(ui) = ui.as_deref_mut() {
        if mode_changed {
            for prev_mod in &runtime.last_mode_active {
                ui.vm.bus.clear_mod(prev_mod);
            }
        } else {
            for ended in runtime.last_mode_active.difference(&mode_active_mods) {
                ui.vm.bus.clear_mod(ended);
            }
        }
    }
    runtime.last_mode_active.clone_from(&mode_active_mods);

    let win_opt = windows.iter().next();
    let cur_pt = scripted_ptr
        .as_deref()
        .and_then(|s| s.resolved)
        .or_else(|| {
            win_opt
                .filter(|(_, opts)| opts.visible)
                .and_then(|(w, _)| w.cursor_position())
                .map(|v| [v.x, v.y])
        });
    let live_hud_captured =
        cur_pt.is_some_and(|pt| ui.as_deref_mut().is_some_and(|u| u.captures_hud_point(pt)));
    let pointer = pointer_state(
        win_opt,
        scripted_ptr.as_deref(),
        mouse_buttons.as_deref(),
        scroll.as_deref(),
        live_hud_captured || ui_open,
        &mut drag_from,
    );
    let ui_events_by_mod: BTreeMap<String, Vec<mod_abi::view::ViewUiEvent>> =
        if ui_events.is_empty() {
            BTreeMap::new()
        } else {
            let events: Vec<_> = (ui_events.iter())
                .map(|(kind, input_id, arg)| mod_abi::view::ViewUiEvent::new(*kind, input_id, *arg))
                .collect();
            (runtime.guests.iter())
                .map(|mounted| (mounted.mod_id.clone(), events.clone()))
                .collect()
        };
    let camera = view_camera_of(&last_cam);

    let allow_client_mods = runtime.allow_client_mods;
    let click_to_move = ui
        .as_deref()
        .is_none_or(|ui| ui::screens::combat_options::click_to_move(&ui.vm));
    let hover_hold = ui
        .as_deref()
        .is_some_and(|ui| ui::screens::combat_options::hover_hold(&ui.vm));
    let held_hover = (mod_cursor.pick)
        .filter(|pick| hover_hold && pick.entity_id != mod_abi::NO_ID)
        .map(|pick| pick.entity_id);
    let targeted_object =
        resolve_targeted_object(current, classic_target.as_deref(), targeted.as_deref());
    let mut input_val = build_frame_input(FrameInputArgs {
        current,
        prev: presented.0.previous(),
        alpha: presented.0.alpha(),
        level: swap.as_deref().map(|s| &s.level),
        own_seat: own_seat.as_deref().map(|s| s.0),
        targeted_object,
        dt_secs: time.delta_secs(),
        camera_taken: cam_taken,
        ui_open,
        notices: drained,
        sim_mod_id_by_index: &runtime.sim_mod_id_by_index,
        view_inputs: base_view_inputs,
        view_inputs_by_mod,
        allow_client_mods,
        pointer,
        ui_events_by_mod,
        camera,
        mode_active_mods,
        click_to_move,
        drawn: drawn.as_deref(),
        held_hover,
    });
    if rtwp_debug.is_some_and(|d| d.0) {
        std::sync::Arc::make_mut(&mut input_val).info.flags |=
            mod_abi::view::frame_flags::DEBUG_OVERLAY;
    }
    if mode_changed {
        std::sync::Arc::make_mut(&mut input_val).info.flags |=
            mod_abi::view::frame_flags::MODE_CHANGED;
    }
    if let Some(id) = classic_target.as_deref().and_then(|ct| ct.entity_id)
        && input_val.info.target_entity == mod_abi::NO_ID
        && input_val.entities.iter().any(|e| e.id == id)
    {
        Arc::make_mut(&mut input_val).info.target_entity = id;
    }
    let reads_screens = |mounted: &MountedViewMod| mounted.guest.reads_screens();
    if runtime.guests.iter().any(reads_screens)
        && let (Some(screens), Some(ui)) = (mod_screens.as_deref(), ui.as_deref())
    {
        let seen = crate::mod_screens::seen(screens, ui);
        Arc::make_mut(&mut input_val).screens = Some(Arc::new(seen));
    }
    let reads_vehicles = |mounted: &MountedViewMod| mounted.guest.reads_vehicles();
    if runtime.guests.iter().any(reads_vehicles)
        && let (Some(swap), Some(seat), Some(crafts)) =
            (swap.as_deref(), own_seat.as_deref(), crafts.as_deref())
    {
        let rules = rules.as_deref().map(|rules| sim::part_rules(&rules.0));
        let seen = (
            crafts,
            joined.as_deref(),
            &rules.unwrap_or_else(Default::default),
        );
        let shown = crate::vehicle_use::shown(current, swap, seat.0, seen);
        let input = Arc::make_mut(&mut input_val);
        shown.add_rows(&mut input.components, current);
        input.vehicles = Some(Arc::new(shown));
    }
    let input = input_val;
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
    let mut cursor: Option<ModCursor> = None;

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
            if let Some(screens) = mod_screens
                .as_deref_mut()
                .filter(|_| !output.screens.is_empty())
            {
                crate::mod_screens::carry_out(output.screens, &mounted.mod_id, screens, ui);
            }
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
                if let Some(resolved) = inputs.0.resolve_action(&call.target_mod_id, &call.input_id)
                {
                    out.0.extend(session::mod_hooks::mod_input_actions(
                        resolved,
                        call.payload,
                        paused,
                    ));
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
                // An override while the mod's combat mode is active is the
                // camera rig's shot (`ModRigCamera`).
                wasm_host::ViewCameraOutput::Override {
                    pos, angles, fov, ..
                } if output.camera_rig => {
                    mod_rig.0 = Some((pos, angles, fov));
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

        if let (Some(camera), Some(used)) = (output.craft_camera, used.as_deref_mut()) {
            used.mod_camera = Some(camera);
        }

        // The cursor (View ABI v3; the last mod in order wins). The host
        // already refused a request while the mod's mode was off.
        if let Some(request) = output.cursor {
            cursor = Some(ModCursor {
                mode: Some(request.mode),
                icon: request.icon,
                pick: None,
                pointer: None,
                world_click: false,
            });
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

    let mut cursor = cursor.unwrap_or_else(Default::default);
    if cursor
        .mode
        .is_some_and(|mode| mode != mod_abi::view::cursor_mode::LOCKED)
        && input.pointer.flags & mod_abi::view::pointer_flags::IN_WINDOW != 0
        && !input.pointer.ui_captured_pointer()
        && let Some(picker) = input.world_picker.as_deref()
    {
        cursor.pick = Some(picker(input.pointer.cursor_x, input.pointer.cursor_y, 40.0));
        cursor.pointer = Some([input.pointer.cursor_x, input.pointer.cursor_y]);
        cursor.world_click = input.pointer.pressed(mod_abi::view::pointer_buttons::LEFT)
            && input.pointer.flags & mod_abi::view::pointer_flags::DRAGGING == 0;
    }
    if *mod_cursor != cursor {
        *mod_cursor = cursor;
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
#[allow(clippy::type_complexity)]
pub(crate) fn step_view_mods(
    mut notices: ResMut<IncomingModNotices>,
    mut mod_camera: ResMut<ModCameraCommand>,
    mut mod_look_steer: ResMut<ModLookSteer>,
    mut mod_world_markers: ResMut<ModWorldMarkers>,
    (
        mut mod_cursor,
        mut mod_rig,
        mut hud_events,
        mut input_tracker,
        mode_gen,
        active_caps,
        native_hud,
    ): (
        ResMut<ModCursor>,
        ResMut<ModRigCamera>,
        ResMut<HudEvents>,
        ResMut<ViewInputTracker>,
        Option<Res<crate::combat_modes::ModeGeneration>>,
        Option<Res<crate::combat_modes::ActiveModeCapabilities>>,
        Option<Res<crate::hud_api::NativeKotorHudRegistered>>,
    ),
) {
    mod_camera.0 = None;
    mod_look_steer.0 = None;
    mod_world_markers.0.clear();
    mod_rig.0 = None;
    let _ = notices.take_drained();
    if mode_gen
        .as_deref()
        .is_some_and(|g| g.scene_changed || g.mode_changed)
    {
        input_tracker.prev_held.clear();
    }
    let classic_active =
        native_hud.is_some() && active_native_hud_mod(active_caps.as_deref(), None).is_some();
    hud_events.wanted = classic_active;
    if !classic_active {
        if mod_cursor.mode.is_some() {
            *mod_cursor = ModCursor::default();
        }
        hud_events.view.clear();
        if !notices.is_empty() {
            notices.clear();
        }
    }
}
